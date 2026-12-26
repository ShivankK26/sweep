//! Looks at the memory again and again, and remembers just enough to see trends.

use std::{
    collections::{HashMap, VecDeque},
    io,
    time::{Duration, Instant},
};

use super::{
    AppMemory, MemorySnapshot, ProcessMemory, SystemMemory, os,
    process::{App, Reading, Table, Usage},
    suspects,
};

/// Points of the history are at least this far apart, however often the caller
/// takes a sample.
pub const SPACING: Duration = Duration::from_secs(30);
/// How far back the history goes. With [`SPACING`] that is up to 120 points, or
/// about 5 kB, per process.
const KEEP: Duration = Duration::from_secs(60 * 60);

/// Reads the memory of this machine. Keep one and call [`Sampler::sample`] every
/// few seconds: processor use needs two samples, growth and idleness need
/// minutes.
#[derive(Debug)]
pub struct Sampler {
    started: Instant,
    history: Histories,
}

impl Default for Sampler {
    fn default() -> Self {
        Self { started: Instant::now(), history: Histories::default() }
    }
}

impl Sampler {
    pub fn new() -> Self {
        Self::default()
    }

    /// Takes a few milliseconds. Changes nothing outside this sampler.
    pub fn sample(&mut self) -> io::Result<MemorySnapshot> {
        Ok(self.look()?.snapshot)
    }

    /// Like [`Sampler::sample`], with what [`crate::free`] needs to decide.
    pub fn look(&mut self) -> io::Result<Look> {
        let system = os::system()?;
        let readings = os::processes()?;
        // macOS stops this clock while the Mac sleeps, so sleeping is not idling.
        let snapshot = self.history.record(self.started.elapsed(), system, &readings);
        Ok(Look { snapshot, readings })
    }
}

/// One look at the memory, together with the processes behind it.
#[derive(Clone, Debug)]
pub struct Look {
    pub snapshot: MemorySnapshot,
    pub(crate) readings: Vec<Reading>,
}

#[derive(Clone, Copy, Debug)]
pub struct Point {
    pub at: Duration,
    pub usage: Usage,
}

#[derive(Debug)]
pub struct History {
    /// Oldest first, at least [`SPACING`] apart.
    points: VecDeque<Point>,
    pub latest: Point,
}

impl History {
    fn new(point: Point) -> Self {
        Self { points: VecDeque::from([point]), latest: point }
    }

    /// Returns the processor use since the previous sample in percent of a core.
    fn push(&mut self, point: Point) -> Option<f64> {
        let wall = point.at.saturating_sub(self.latest.at);
        let cpu = point.usage.cpu.saturating_sub(self.latest.usage.cpu);
        self.latest = point;
        if self.points.back().is_none_or(|last| point.at.saturating_sub(last.at) >= SPACING) {
            self.points.push_back(point);
        }
        while self.points.front().is_some_and(|p| point.at.saturating_sub(p.at) > KEEP) {
            self.points.pop_front();
        }
        (!wall.is_zero()).then_some(cpu.as_secs_f64() / wall.as_secs_f64() * 100.0)
    }

    pub fn points(&self) -> impl DoubleEndedIterator<Item = Point> {
        self.points.iter().copied()
    }
}

/// The memory of a [`Sampler`], without the system calls so that tests can make
/// up time and processes.
#[derive(Debug, Default)]
pub struct Histories {
    first: Option<Duration>,
    by_process: HashMap<(i32, u64), History>,
}

impl Histories {
    pub fn get(&self, reading: &Reading) -> Option<&History> {
        self.by_process.get(&(reading.pid, reading.started))
    }

    pub fn record(
        &mut self,
        at: Duration,
        system: SystemMemory,
        readings: &[Reading],
    ) -> MemorySnapshot {
        let first = *self.first.get_or_insert(at);
        let table = Table::new(readings);

        let mut previous = std::mem::take(&mut self.by_process);
        let mut processes = Vec::new();
        let mut apps: HashMap<App, AppMemory> = HashMap::new();
        for r in table.readings() {
            let Some(usage) = r.usage else { continue };
            let point = Point { at, usage };
            let key = (r.pid, r.started);
            let (history, cpu_percent) = match previous.remove(&key) {
                Some(mut history) => {
                    let cpu = history.push(point);
                    (history, cpu)
                }
                None => (History::new(point), None),
            };
            self.by_process.insert(key, history);

            let app = table.app(r);
            let name = app.name();
            let total = apps.entry(app).or_insert_with_key(|app| AppMemory {
                name: name.clone(),
                bundle_path: match app {
                    App::Bundle(path) => Some(path.clone()),
                    _ => None,
                },
                processes: 0,
                footprint_bytes: 0,
                cpu_percent: None,
            });
            total.processes += 1;
            total.footprint_bytes += usage.footprint;
            if let Some(cpu) = cpu_percent {
                *total.cpu_percent.get_or_insert(0.0) += cpu;
            }
            processes.push(ProcessMemory {
                pid: r.pid,
                parent_pid: r.parent,
                name: r.name.clone(),
                app: name,
                footprint_bytes: usage.footprint,
                cpu_percent,
            });
        }
        // The second key keeps the order stable between samples.
        processes.sort_by_key(|p| (std::cmp::Reverse(p.footprint_bytes), p.pid));
        let mut apps: Vec<_> = apps.into_values().collect();
        apps.sort_by(|a, b| {
            let key = |app: &AppMemory| (app.name.clone(), app.bundle_path.clone());
            b.footprint_bytes.cmp(&a.footprint_bytes).then_with(|| key(a).cmp(&key(b)))
        });

        MemorySnapshot {
            report_version: 1,
            system,
            apps,
            unreadable_processes: readings.iter().filter(|r| r.usage.is_none()).count(),
            processes,
            watched_secs: at.saturating_sub(first).as_secs(),
            suspects: suspects::find(&table, self),
        }
    }
}
