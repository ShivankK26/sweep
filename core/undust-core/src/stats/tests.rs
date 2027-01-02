use std::time::Duration;

use super::{
    rate::{Adapter, CoreTicks, Counters, Rates},
    *,
};

fn core(user: u32, system: u32, nice: u32, idle: u32) -> CoreTicks {
    CoreTicks { busy: [user, system, nice], idle }
}

fn cpu(old: &[CoreTicks], new: &[CoreTicks]) -> Option<CpuUse> {
    let counters =
        |cpu: &[CoreTicks]| Counters { cpu: Some(cpu.to_vec()), network: None, disk: None };
    Rates::between(&counters(old), &counters(new), Duration::from_secs(1)).cpu
}

fn adapter(name: &str, received: u64, sent: u64) -> Adapter {
    Adapter { name: name.into(), received, sent }
}

fn network(old: &[Adapter], new: &[Adapter], interval: Duration) -> Option<(u64, u64)> {
    let counters =
        |network: &[Adapter]| Counters { cpu: None, network: Some(network.to_vec()), disk: None };
    Rates::between(&counters(old), &counters(new), interval)
        .network
        .map(|n| (n.received_per_second, n.sent_per_second))
}

#[test]
fn processor_use_is_the_busy_share_of_the_new_ticks() {
    let old = [core(1000, 500, 10, 9000), core(0, 0, 0, 0)];
    let new = [core(1020, 505, 15, 9070), core(100, 0, 0, 0)];
    let cpu = cpu(&old, &new).unwrap();
    assert_eq!(cpu.cores_percent, [30.0, 100.0]);
    assert_eq!(cpu.percent, 65.0);
}

#[test]
fn processor_counters_may_start_again() {
    let old = [core(u32::MAX - 9, 5, 0, u32::MAX)];
    let new = [core(15, 5, 0, 74)];
    // 25 busy and 75 idle ticks, both across the end.
    assert_eq!(cpu(&old, &new).unwrap().percent, 25.0);
}

#[test]
fn a_counter_that_steps_back_does_not_count() {
    let use_of = cpu(&[core(100, 0, 0, 1000)], &[core(150, 0, 0, 990)]).unwrap();
    assert_eq!(use_of.percent, 100.0);
}

#[test]
fn processor_use_is_unknown_without_ticks_or_with_other_cores() {
    let ticks = core(1, 2, 3, 4);
    assert_eq!(cpu(&[ticks], &[ticks]), None);
    assert_eq!(cpu(&[ticks], &[ticks, ticks]), None);
    assert_eq!(cpu(&[], &[]), None);
    // One core that is switched off is fine.
    let cpu = cpu(&[ticks, ticks], &[ticks, core(2, 2, 3, 5)]).unwrap();
    assert_eq!((cpu.percent, cpu.cores_percent), (50.0, vec![0.0, 50.0]));
}

#[test]
fn network_use_is_per_second_and_over_all_adapters() {
    let old = [adapter("en0", 1000, 100), adapter("en1", 0, 0)];
    let new = [adapter("en0", 5000, 200), adapter("en1", 1000, 0)];
    assert_eq!(network(&old, &new, Duration::from_secs(2)), Some((2500, 50)));
    assert_eq!(network(&old, &new, Duration::from_millis(500)), Some((10_000, 200)));
    assert_eq!(network(&old, &old, Duration::from_secs(1)), Some((0, 0)));
    assert_eq!(network(&old, &new, Duration::ZERO), None);
}

#[test]
fn an_adapter_that_appears_or_disappears_does_not_count() {
    let en0 = adapter("en0", 1000, 1000);
    let phone = adapter("en5", 9_000_000, 9_000_000);
    let second = Duration::from_secs(1);
    let both = [en0.clone(), phone];
    assert_eq!(network(std::slice::from_ref(&en0), &both, second), Some((0, 0)));
    assert_eq!(network(&both, &[en0], second), Some((0, 0)));
}

#[test]
fn network_counters_may_start_again() {
    let second = Duration::from_secs(1);
    let limit = u64::from(u32::MAX) + 1;
    let at = |bytes| [adapter("en0", bytes, 0)];
    // Only the lower 32 bits: across the end.
    assert_eq!(network(&at(limit - 100), &at(400), second), Some((500, 0)));
    // All 64 bits: nothing special there.
    assert_eq!(network(&at(limit - 100), &at(limit + 400), second), Some((500, 0)));
    // Started again, which is not almost 4 GB in a second.
    assert_eq!(network(&at(5_000_000), &at(20), second), Some((0, 0)));
    assert_eq!(network(&at(limit * 3), &at(20), second), Some((0, 0)));
}

#[test]
fn a_part_that_cannot_be_read_does_not_take_the_others_along() {
    let old = Counters { cpu: None, network: Some(vec![adapter("en0", 0, 0)]), disk: None };
    let new = Counters { cpu: Some(vec![core(1, 1, 1, 1)]), ..old.clone() };
    let rates = Rates::between(&old, &new, Duration::from_secs(1));
    assert_eq!(rates.cpu, None);
    assert_eq!(rates.network, Some(NetworkUse::default()));
}

#[test]
fn this_machine_can_be_sampled() {
    let mut sampler = SystemSampler::new();
    let first = sampler.sample();
    assert_eq!((first.interval_ms, &first.cpu, first.network), (None, &None, None));
    let memory = first.memory.unwrap();
    assert!(memory.total_bytes > 0 && memory.used_bytes <= memory.total_bytes, "{memory:?}");
    let disk = first.disk.unwrap();
    assert!(disk.total_bytes > disk.free_bytes, "{disk:?}");
    assert!(
        disk.purgeable_bytes.is_none_or(|n| n <= disk.total_bytes - disk.free_bytes),
        "{disk:?}"
    );

    // Too soon to say anything new.
    assert_eq!(sampler.sample().interval_ms, None);
    std::thread::sleep(Duration::from_millis(400));
    let later = sampler.sample();
    assert!(later.interval_ms.unwrap() >= 400);
    let cpu = later.cpu.unwrap();
    assert!((0.0..=100.0).contains(&cpu.percent), "{cpu:?}");
    assert!(!cpu.cores_percent.is_empty());
    assert!(cpu.cores_percent.iter().all(|core| (0.0..=100.0).contains(core)), "{cpu:?}");
    assert!(later.network.is_some());
    // And right after that, the same again.
    let again = sampler.sample();
    assert_eq!((again.interval_ms, again.network), (later.interval_ms, later.network));
}

#[test]
fn disk_use_is_bytes_per_second_and_never_goes_back() {
    let rates = |old, new, ms| {
        let counters = |disk| Counters { cpu: None, network: None, disk: Some(disk) };
        Rates::between(&counters(old), &counters(new), Duration::from_millis(ms)).disk
    };
    assert_eq!(
        rates((1_000, 5_000), (3_000, 5_500), 500),
        Some(DiskIo { read_per_second: 4_000, written_per_second: 1_000 })
    );
    assert_eq!(rates((1_000, 5_000), (900, 6_000), 1_000), None);
    assert_eq!(rates((0, 0), (10, 10), 0), None);
}
