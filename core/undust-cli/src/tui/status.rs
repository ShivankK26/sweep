//! `undust status`: processor, memory, disk, network, battery and the busiest processes, live.
//! The cards follow the layout of `mo status` in Mole V1.42.0 (MIT): bars of the same width,
//! sparklines for what changes, and the busiest processes in a card of their own.
//!
//! Every size is in GB. Disks count as Finder does (1 GB = 1000³ bytes), memory as
//! Activity Monitor does (1 GB = 1024³ bytes, so that a Mac with 18 GB shows 18.0 GB).

use std::{collections::VecDeque, error::Error, thread, time::Instant};

use clap::Args;
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::Style,
    text::{Line, Span},
    widgets::Paragraph,
};
use serde::Serialize;
use undust_core::{
    Sampler, StatsSnapshot, SystemSampler,
    memory::{Pressure, ProcessMemory, format_memory},
    stats::{Battery, BatteryState, Machine, battery, machine},
};

use super::{Look, can_draw, pick::cut};
use crate::{FIRST_LOOK, json, table::size};

#[derive(Args)]
pub struct StatusArgs {
    /// Print one look and stop, instead of the live screen
    #[arg(long)]
    once: bool,
    /// Print one look as JSON
    #[arg(long)]
    json: bool,
    /// Busiest processes to list in --json
    #[arg(long, value_name = "N", default_value_t = TOP,
          value_parser = clap::value_parser!(u16).range(0..=100))]
    top: u16,
}

const TOP: u16 = 8;
/// Processes in the card.
const CARD_PROCESSES: usize = 5;
/// Looks kept for the sparklines, one a second.
const HISTORY: usize = 60;
/// Characters of a bar, as in Mole.
const BAR: usize = 16;

/// One look. The same as `undust stats --json`, with the battery and the busiest processes.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Status {
    #[serde(flatten)]
    pub stats: StatsSnapshot,
    pub machine: Machine,
    /// 0 to 100, and what costs the most points. See [`health`].
    pub health: Health,
    /// `None` without a battery.
    pub battery: Option<Battery>,
    /// By processor use, then by memory.
    pub top_processes: Vec<ProcessMemory>,
    /// The looks before, for the sparklines. Oldest first.
    #[serde(skip)]
    pub history: History,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Health {
    pub score: u8,
    /// What costs the most points, or "all good".
    pub reason: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct History {
    pub cpu: VecDeque<f64>,
    pub received: VecDeque<u64>,
    pub sent: VecDeque<u64>,
}

impl History {
    fn add(&mut self, stats: &StatsSnapshot) {
        fn push<T>(list: &mut VecDeque<T>, value: T) {
            if list.len() == HISTORY {
                list.pop_front();
            }
            list.push_back(value);
        }
        if let Some(cpu) = &stats.cpu {
            push(&mut self.cpu, cpu.percent);
        }
        if let Some(network) = stats.network {
            push(&mut self.received, network.received_per_second);
            push(&mut self.sent, network.sent_per_second);
        }
    }
}

/// Keeps what is needed to measure use between two looks.
pub struct Looker {
    system: SystemSampler,
    memory: Sampler,
    machine: Machine,
    top: usize,
    history: History,
}

impl Looker {
    /// Takes the first look, which only the next one makes useful.
    pub fn new(top: usize) -> Self {
        let mut looker = Self {
            system: SystemSampler::new(),
            memory: Sampler::new(),
            machine: machine(),
            top,
            history: History::default(),
        };
        looker.system.sample();
        let _ = looker.memory.sample();
        looker
    }

    pub fn look(&mut self) -> Status {
        let stats = self.system.sample();
        let mut top_processes = self.memory.sample().map(|m| m.processes).unwrap_or_default();
        top_processes.sort_by(|a, b| {
            let cpu = |p: &ProcessMemory| p.cpu_percent.unwrap_or(0.0);
            cpu(b).total_cmp(&cpu(a)).then(b.footprint_bytes.cmp(&a.footprint_bytes))
        });
        top_processes.truncate(self.top.max(CARD_PROCESSES));
        self.history.add(&stats);
        let battery = battery();
        let health = health(&stats, battery.as_ref(), &top_processes);
        Status {
            stats,
            machine: self.machine.clone(),
            health,
            battery,
            top_processes,
            history: self.history.clone(),
        }
    }
}

pub fn run(args: &StatusArgs) -> Result<String, Box<dyn Error>> {
    let mut looker = Looker::new(args.top.into());
    if args.json || args.once || !can_draw() {
        thread::sleep(FIRST_LOOK);
        let mut status = looker.look();
        if args.json {
            status.top_processes.truncate(args.top.into());
            return json(&status);
        }
        return Ok(plain(&status));
    }
    let look = Look::from_env();
    super::with_terminal(|terminal| {
        use ratatui::crossterm::event::{self, Event, KeyEventKind};
        let mut status = None;
        let mut last = Instant::now();
        loop {
            if status.is_none() || last.elapsed() >= REFRESH {
                status = Some(looker.look());
                last = Instant::now();
            }
            terminal.draw(|frame| draw(frame, frame.area(), status.as_ref(), look))?;
            if event::poll(super::TICK)?
                && let Event::Key(key) = event::read()?
                && key.kind != KeyEventKind::Release
                && is_quit(key)
            {
                return Ok(());
            }
        }
    })?;
    Ok(String::new())
}

pub fn is_quit(key: ratatui::crossterm::event::KeyEvent) -> bool {
    use ratatui::crossterm::event::{KeyCode, KeyModifiers};
    matches!(key.code, KeyCode::Char('q') | KeyCode::Esc)
        || (key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL))
}

/// How often the live screen looks again. Calm, and often enough for the sparklines.
pub const REFRESH: std::time::Duration = std::time::Duration::from_secs(1);

/// A card: a title and its lines, each a list of pieces with a style.
pub struct Card {
    icon: &'static str,
    title: &'static str,
    lines: Vec<Vec<(String, Style)>>,
}

impl Card {
    fn new(icon: &'static str, title: &'static str) -> Self {
        Self { icon, title, lines: Vec::new() }
    }

    fn line(&mut self, pieces: Vec<(String, Style)>) {
        self.lines.push(pieces);
    }

    fn text(&mut self, text: impl Into<String>, style: Style) {
        self.lines.push(vec![(text.into(), style)]);
    }
}

/// A simple score, so that one number says if the Mac is fine. It starts at 100 and
/// loses points for:
///
/// - processor use above 50%: up to 30 points at 100%;
/// - memory pressure: 20 points when macOS says "warning", 40 when "critical";
/// - swap: up to 10 points, all of them once swap reaches a quarter of the memory;
/// - disk: up to 20 points as free space falls from 20% to 0%;
/// - battery health below 80%: up to 10 points at 50%.
///
/// The reason is what costs the most, if that is at least one point.
pub fn health(
    stats: &StatsSnapshot,
    battery: Option<&Battery>,
    busiest: &[ProcessMemory],
) -> Health {
    let mut costs: Vec<(f64, String)> = Vec::new();
    if let Some(cpu) = &stats.cpu {
        let busy = by_name(busiest)
            .into_iter()
            .next()
            .filter(|p| p.cpu >= 50.0)
            .map(|p| format!("{} high CPU", crate::table::printable(&p.name)));
        costs.push((
            30.0 * ((cpu.percent - 50.0) / 50.0).clamp(0.0, 1.0),
            busy.unwrap_or_else(|| "high CPU".into()),
        ));
    }
    if let Some(memory) = &stats.memory {
        match memory.pressure {
            Some(Pressure::Warning) => costs.push((20.0, "memory pressure".into())),
            Some(Pressure::Critical) => costs.push((40.0, "memory pressure critical".into())),
            _ => {}
        }
        if let Some(swap) = memory.swap.filter(|_| memory.total_bytes > 0) {
            let share = swap.used_bytes as f64 / (memory.total_bytes as f64 / 4.0);
            costs.push((10.0 * share.clamp(0.0, 1.0), "heavy swap use".into()));
        }
    }
    if let Some(disk) = stats.disk.filter(|d| d.total_bytes > 0) {
        let free = percent(disk.free_bytes, disk.total_bytes);
        costs.push((20.0 * ((20.0 - free) / 20.0).clamp(0.0, 1.0), "disk almost full".into()));
    }
    if let Some(health) = battery.and_then(|b| b.health_percent) {
        let worn = (80.0 - f64::from(health)) / 30.0;
        costs.push((10.0 * worn.clamp(0.0, 1.0), "battery worn".into()));
    }
    let lost: f64 = costs.iter().map(|(cost, _)| cost).sum();
    let worst =
        costs.into_iter().filter(|(cost, _)| *cost >= 1.0).max_by(|a, b| a.0.total_cmp(&b.0));
    Health {
        score: (100.0 - lost).round().clamp(0.0, 100.0) as u8,
        reason: worst.map_or_else(|| "all good".into(), |(_, reason)| reason),
    }
}

/// Memory in GB as Activity Monitor counts it, in tenths, so that parts that add up
/// also add up on screen.
fn memory_tenths(bytes: u64) -> u64 {
    (bytes as f64 / f64::from(1u32 << 30) * 10.0).round() as u64
}

fn tenths(tenths: u64) -> String {
    format!("{}.{} GB", tenths / 10, tenths % 10)
}

fn memory_gb(bytes: u64) -> String {
    tenths(memory_tenths(bytes))
}

/// A disk size in GB, as Finder counts it.
fn disk_gb(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / 1e9)
}

fn percent(part: u64, whole: u64) -> f64 {
    if whole == 0 { 0.0 } else { part as f64 * 100.0 / whole as f64 }
}

/// Full and empty blocks, so that it reads without colours too. Rounded down, so that
/// only 100% fills the whole bar.
fn bar(percent: f64, width: usize) -> String {
    let full = ((percent.clamp(0.0, 100.0) / 100.0) * width as f64).floor() as usize;
    let full = full.min(width);
    "█".repeat(full) + &"░".repeat(width - full)
}

/// Five steps, for a process.
fn mini_bar(percent: f64) -> String {
    let full = ((percent / 20.0) as usize).min(5);
    "▮".repeat(full) + &"▯".repeat(5 - full)
}

/// The last `width` values, scaled to the largest of them. Older ones are blank.
fn sparkline(
    values: impl DoubleEndedIterator<Item = f64> + ExactSizeIterator,
    width: usize,
    floor: f64,
) -> String {
    // Without the full block, so that a line that stays high still reads as a line
    // and not as a bar.
    const LEVELS: [char; 7] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇'];
    let values: Vec<f64> = values.rev().take(width).collect::<Vec<_>>().into_iter().rev().collect();
    let max = values.iter().copied().fold(floor, f64::max);
    let mut out = " ".repeat(width - values.len());
    for value in values {
        let level = ((value / max) * 6.0).round().clamp(0.0, 6.0) as usize;
        out.push(LEVELS[level]);
    }
    out
}

/// The words of System Settings: below 80% it recommends a service.
fn condition(health: f64) -> &'static str {
    if health >= 80.0 { "Normal" } else { "Service recommended" }
}

/// Processes of the same name, such as the helpers of one app, as one row.
pub struct Group {
    pub name: String,
    pub count: usize,
    pub cpu: f64,
    pub bytes: u64,
}

/// Busiest first, as the processes are.
pub fn by_name(processes: &[ProcessMemory]) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    for p in processes {
        let cpu = p.cpu_percent.unwrap_or(0.0);
        match groups.iter_mut().find(|g| g.name == p.name) {
            Some(group) => {
                group.count += 1;
                group.cpu += cpu;
                group.bytes += p.footprint_bytes;
            }
            None => {
                groups.push(Group { name: p.name.clone(), count: 1, cpu, bytes: p.footprint_bytes })
            }
        }
    }
    groups.sort_by(|a, b| b.cpu.total_cmp(&a.cpu).then(b.bytes.cmp(&a.bytes)));
    groups
}

fn pressure(pressure: Option<Pressure>, look: Look) -> (String, Style) {
    match pressure {
        Some(Pressure::Normal) => ("normal".into(), look.good()),
        Some(Pressure::Warning) => ("high".into(), look.warn()),
        Some(Pressure::Critical) => ("critical".into(), look.level(100.0)),
        None => ("unknown".into(), look.dim()),
    }
}

fn rate(bytes: u64) -> String {
    format!("{}/s", size(bytes))
}

/// What every card says, in the order of the screen.
pub fn cards(status: &Status, look: Look) -> Vec<Card> {
    let stats = &status.stats;
    let plain = Style::new();
    let label = |label: &str| (format!("{label:<7}"), plain);
    let gauge = |name: &str, value: f64, text: String| {
        vec![label(name), (bar(value, BAR), look.level(value)), (format!("  {text}"), plain)]
    };

    let mut cpu = Card::new("◆", "CPU");
    match &stats.cpu {
        Some(use_) => {
            cpu.line(gauge("Total", use_.percent, format!("{:5.1}%", use_.percent)));
            let mut cores: Vec<_> = use_.cores_percent.iter().copied().enumerate().collect();
            cores.sort_by(|a, b| b.1.total_cmp(&a.1));
            for (i, core) in cores.into_iter().take(3) {
                cpu.line(gauge(&format!("Core{}", i + 1), core, format!("{core:5.1}%")));
            }
            let mut kinds = format!("{} cores", use_.cores_percent.len());
            if let (Some(fast), Some(efficient)) =
                (status.machine.performance_cores, status.machine.efficiency_cores)
            {
                kinds = format!("{fast}P+{efficient}E");
            }
            match stats.load {
                Some(load) => cpu.line(vec![
                    label("Load"),
                    (format!("{:.2} / {:.2} / {:.2}", load.one, load.five, load.fifteen), plain),
                    (format!(" · {kinds}"), look.dim()),
                ]),
                None => cpu.line(vec![label("Cores"), (kinds, plain)]),
            }
            cpu.line(vec![
                label("Trend"),
                (sparkline(status.history.cpu.iter().copied(), BAR, 100.0), look.accent()),
                ("  last minute".into(), look.dim()),
            ]);
        }
        None => cpu.text("Measuring…", look.dim()),
    }

    let mut memory = Card::new("▦", "Memory");
    match &stats.memory {
        Some(m) => {
            // Used, as Activity Monitor counts it, and the rest, which programs can still
            // get. Rounded once, so that both add up to the total on screen too.
            let (total, used) = (memory_tenths(m.total_bytes), memory_tenths(m.used_bytes));
            let available = total.saturating_sub(used);
            let available_share = percent(available, total);
            let style = if !look.color {
                plain
            } else if available_share < 10.0 {
                look.level(100.0)
            } else if available_share < 25.0 {
                look.warn()
            } else {
                look.good()
            };
            memory.line(vec![
                label("Avail"),
                (bar(available_share, BAR), style),
                (
                    format!("  {} of {}", tenths(available).trim_end_matches(" GB"), tenths(total)),
                    plain,
                ),
            ]);
            let used_share = percent(used, total);
            memory.line(gauge("Used", used_share, format!("{} · {used_share:.0}%", tenths(used))));
            // Copies of files, which macOS gives up as soon as something needs the room.
            let cached = percent(m.cached_bytes, m.total_bytes);
            memory.line(vec![
                label("Cached"),
                (bar(cached, BAR), look.accent()),
                (format!("  {} · {cached:.0}%", memory_gb(m.cached_bytes)), plain),
            ]);
            if let Some(swap) = m.swap.filter(|swap| swap.total_bytes > 0 || swap.used_bytes > 0) {
                let share = percent(swap.used_bytes, swap.total_bytes);
                memory.line(gauge(
                    "Swap",
                    share,
                    format!(
                        "{} of {}",
                        memory_gb(swap.used_bytes).trim_end_matches(" GB"),
                        memory_gb(swap.total_bytes)
                    ),
                ));
            }
            let (text, style) = pressure(m.pressure, look);
            memory.line(vec![label("Status"), ("pressure ".into(), look.dim()), (text, style)]);
        }
        None => memory.text("Unknown", look.dim()),
    }

    let mut disk = Card::new("▤", "Disk");
    match &stats.disk {
        Some(d) => {
            let used = d.total_bytes.saturating_sub(d.free_bytes);
            let share = percent(used, d.total_bytes);
            disk.line(gauge("Used", share, format!("{share:.0}% · {}", disk_gb(used))));
            let filesystem =
                status.machine.filesystem.as_ref().map_or_else(String::new, |f| format!(" · {f}"));
            disk.text(
                format!(
                    "{:<7}{} of {}{filesystem}",
                    "Free",
                    disk_gb(d.free_bytes),
                    disk_gb(d.total_bytes)
                ),
                plain,
            );
            if let Some(purgeable) = d.purgeable_bytes.filter(|&bytes| bytes > 0) {
                disk.text(
                    format!("{:<7}{} more that macOS can free", "Purge", disk_gb(purgeable)),
                    look.dim(),
                );
            }
            if let Some(io) = stats.disk_io {
                disk.text(
                    format!(
                        "{:<7}R {} · W {}",
                        "I/O",
                        rate(io.read_per_second),
                        rate(io.written_per_second)
                    ),
                    plain,
                );
            }
        }
        None => disk.text("Unknown", look.dim()),
    }

    let mut power = Card::new("▮", "Power");
    match &status.battery {
        Some(b) => {
            let level = f64::from(b.percent);
            let style = if !look.color {
                plain
            } else if level < 20.0 {
                look.level(100.0)
            } else if level < 50.0 {
                look.warn()
            } else {
                look.good()
            };
            power.line(vec![
                label("Level"),
                (bar(level, BAR), style),
                (format!("  {:5.1}%", level), plain),
            ]);
            match b.health_percent.map(f64::from) {
                Some(health) => {
                    let style = if !look.color {
                        plain
                    } else if health < 80.0 {
                        look.warn()
                    } else {
                        look.good()
                    };
                    power.line(vec![
                        label("Health"),
                        (bar(health, BAR), style),
                        (format!("  {health:.0}% · {}", condition(health)), plain),
                    ]);
                    if let Some(count) = b.cycle_count {
                        power.text(format!("{:<7}{count}", "Cycles"), plain);
                    }
                }
                None => {
                    let cycles =
                        b.cycle_count.map_or_else(String::new, |c| format!(" · {c} cycles"));
                    power.text(format!("{:<7}unknown{cycles}", "Health"), look.dim());
                }
            }
            let state = match b.state {
                BatteryState::Charging => "Charging",
                BatteryState::Discharging => "On battery",
                BatteryState::Full => "On power",
                BatteryState::Unknown => "Unknown",
            };
            let left = b.minutes_left.map_or_else(String::new, |m| {
                let until = if b.state == BatteryState::Charging { "to full" } else { "left" };
                format!(" · {}:{:02} {until}", m / 60, m % 60)
            });
            // Short enough for one card at 80 columns: "Charging · 12:34 to full · 140 W".
            let adapter = b.adapter_watts.map_or_else(String::new, |w| format!(" · {w} W"));
            power.text(format!("{:<7}{state}{left}{adapter}", "Status"), plain);
        }
        None => power.text("No battery", look.dim()),
    }

    let mut processes = Card::new("≡", "Processes");
    if status.top_processes.is_empty() {
        processes.text("No data", look.dim());
    }
    for (i, p) in by_name(&status.top_processes).iter().take(CARD_PROCESSES).enumerate() {
        let cpu = p.cpu;
        let name = crate::table::printable(&p.name);
        let name = if p.count > 1 { format!("{} ×{}", cut(&name, 9), p.count) } else { name };
        processes.line(vec![
            (format!("#{:<2}", i + 1), look.dim()),
            (format!("{:<14}", cut(&name, 13)), plain),
            (mini_bar(cpu), look.level(cpu)),
            (format!(" {cpu:6.1}% {:>8}", format_memory(p.bytes)), plain),
        ]);
    }

    let mut network = Card::new("⇅", "Network");
    match stats.network {
        Some(n) => {
            let floor = 100_000.0;
            let history = |list: &VecDeque<u64>| list.iter().map(|&v| v as f64).collect::<Vec<_>>();
            network.line(vec![
                label("Down"),
                (
                    sparkline(history(&status.history.received).into_iter(), BAR, floor),
                    look.accent(),
                ),
                (format!("  {}", rate(n.received_per_second)), plain),
            ]);
            network.line(vec![
                label("Up"),
                (sparkline(history(&status.history.sent).into_iter(), BAR, floor), look.accent()),
                (format!("  {}", rate(n.sent_per_second)), plain),
            ]);
        }
        None => network.text("Measuring…", look.dim()),
    }

    vec![cpu, memory, disk, power, processes, network]
}

/// For a file, a pipe or a terminal that cannot draw: the cards one after the other.
pub fn plain(status: &Status) -> String {
    let mut out =
        format!("Health {} · {}\n{}\n", status.health.score, status.health.reason, facts(status));
    for card in cards(status, Look { color: false }) {
        out.push_str(card.title);
        out.push('\n');
        for line in &card.lines {
            let text: String = line.iter().map(|(text, _)| text.as_str()).collect();
            out.push_str("  ");
            out.push_str(text.trim_end());
            out.push('\n');
        }
    }
    out
}

/// The model, cores, memory and disk, for the header.
fn facts(status: &Status) -> String {
    let mut facts = Vec::new();
    if let Some(model) = &status.machine.model {
        facts.push(crate::table::printable(model));
    }
    if let Some(cpu) = &status.stats.cpu {
        let mut cores = format!("{} cores", cpu.cores_percent.len());
        if let (Some(fast), Some(efficient)) =
            (status.machine.performance_cores, status.machine.efficiency_cores)
        {
            cores.push_str(&format!(" ({fast}P+{efficient}E)"));
        }
        facts.push(cores);
    }
    if let Some(memory) = &status.stats.memory {
        facts.push(format!("RAM {}", memory_gb(memory.total_bytes)));
    }
    if let Some(disk) = &status.stats.disk {
        facts.push(format!("Disk {}", disk_gb(disk.total_bytes)));
    }
    facts.join(" · ")
}

/// One card, with a title line as in Mole.
fn draw_card(frame: &mut Frame, area: Rect, card: &Card, look: Look) {
    let width = usize::from(area.width);
    let rule = width.saturating_sub(card.title.chars().count() + 4);
    let mut lines = vec![Line::from(vec![
        Span::styled(format!("{} {}", card.icon, card.title), look.title()),
        Span::styled(format!("  {}", "╌".repeat(rule)), look.dim()),
    ])];
    for pieces in &card.lines {
        let mut left = width;
        let spans: Vec<Span> = pieces
            .iter()
            .map(|(text, style)| {
                let text = cut(text, left);
                left = left.saturating_sub(text.chars().count());
                Span::styled(text, *style)
            })
            .collect();
        lines.push(Line::from(spans));
    }
    frame.render_widget(Paragraph::new(lines), area);
}

/// The dashboard: a header, then the cards in two columns, or one if the screen is narrow.
pub fn draw(frame: &mut Frame, area: Rect, status: Option<&Status>, look: Look) {
    let [header, body] = Layout::vertical([Constraint::Length(3), Constraint::Min(0)]).areas(area);
    let Some(status) = status else {
        frame.render_widget(
            Paragraph::new(vec![
                Line::from(Span::styled("Status", look.title())),
                Line::from(Span::styled("Looking…", look.dim())),
            ]),
            area,
        );
        return;
    };
    let score = f64::from(status.health.score);
    let score_style = if !look.color {
        Style::new()
    } else if score >= 80.0 {
        look.good()
    } else if score >= 60.0 {
        look.warn()
    } else {
        look.level(100.0)
    };
    frame.render_widget(
        Paragraph::new(vec![
            Line::from(vec![
                Span::styled("Status", look.title()),
                Span::styled("  Health ", look.dim()),
                Span::styled(format!("● {}", status.health.score), score_style),
                Span::styled(format!(" · {}", status.health.reason), look.dim()),
            ]),
            Line::from(Span::styled(format!("{} · q quits", facts(status)), look.dim())),
        ]),
        header,
    );

    let cards = cards(status, look);
    let two = body.width >= 2 * 38 + 2;
    let per_row = if two { 2 } else { 1 };
    let rows: Vec<&[Card]> = cards.chunks(per_row).collect();
    let heights: Vec<Constraint> = rows
        .iter()
        .map(|row| {
            Constraint::Length(row.iter().map(|c| c.lines.len() as u16 + 2).max().unwrap_or(1))
        })
        .collect();
    let areas = Layout::vertical(heights).split(body);
    for (row, area) in rows.iter().zip(areas.iter()) {
        if two {
            let [left, _, right] = Layout::horizontal([
                Constraint::Fill(1),
                Constraint::Length(2),
                Constraint::Fill(1),
            ])
            .areas(*area);
            draw_card(frame, left, &row[0], look);
            if let Some(card) = row.get(1) {
                draw_card(frame, right, card, look);
            }
        } else {
            draw_card(frame, *area, &row[0], look);
        }
    }
}
