//! `sweep status`: processor, memory, disk, network, battery and the busiest processes, live.
//! The cards follow the layout of `mo status` in Mole V1.42.0 (MIT): bars of the same width,
//! sparklines for what changes, and the busiest processes in a card of their own.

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
use sweep_core::{
    Sampler, StatsSnapshot, SystemSampler,
    memory::{Pressure, ProcessMemory, format_memory},
    stats::{Battery, BatteryState, battery},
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

/// One look. The same as `sweep stats --json`, with the battery and the busiest processes.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Status {
    #[serde(flatten)]
    pub stats: StatsSnapshot,
    /// `None` without a battery.
    pub battery: Option<Battery>,
    /// By processor use, then by memory.
    pub top_processes: Vec<ProcessMemory>,
    /// The looks before, for the sparklines. Oldest first.
    #[serde(skip)]
    pub history: History,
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
    top: usize,
    history: History,
}

impl Looker {
    /// Takes the first look, which only the next one makes useful.
    pub fn new(top: usize) -> Self {
        let mut looker = Self {
            system: SystemSampler::new(),
            memory: Sampler::new(),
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
        Status { stats, battery: battery(), top_processes, history: self.history.clone() }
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
    title: &'static str,
    lines: Vec<Vec<(String, Style)>>,
}

impl Card {
    fn new(title: &'static str) -> Self {
        Self { title, lines: Vec::new() }
    }

    fn line(&mut self, pieces: Vec<(String, Style)>) {
        self.lines.push(pieces);
    }

    fn text(&mut self, text: impl Into<String>, style: Style) {
        self.lines.push(vec![(text.into(), style)]);
    }
}

fn percent(part: u64, whole: u64) -> f64 {
    if whole == 0 { 0.0 } else { part as f64 * 100.0 / whole as f64 }
}

/// Full and empty blocks, so that it reads without colours too.
fn bar(percent: f64, width: usize) -> String {
    let full = ((percent.clamp(0.0, 100.0) / 100.0) * width as f64).round() as usize;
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
    const LEVELS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
    let values: Vec<f64> = values.rev().take(width).collect::<Vec<_>>().into_iter().rev().collect();
    let max = values.iter().copied().fold(floor, f64::max);
    let mut out = " ".repeat(width - values.len());
    for value in values {
        let level = ((value / max) * 7.0).round().clamp(0.0, 7.0) as usize;
        out.push(LEVELS[level]);
    }
    out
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
    let gauge = |label: &str, value: f64, text: String| {
        vec![
            (format!("{label:<7}"), plain),
            (bar(value, BAR), look.level(value)),
            (format!("  {text}"), plain),
        ]
    };

    let mut cpu = Card::new("CPU");
    match &stats.cpu {
        Some(use_) => {
            cpu.line(gauge("Total", use_.percent, format!("{:5.1}%", use_.percent)));
            let mut cores: Vec<_> = use_.cores_percent.iter().copied().enumerate().collect();
            cores.sort_by(|a, b| b.1.total_cmp(&a.1));
            for (i, core) in cores.into_iter().take(3) {
                cpu.line(gauge(&format!("Core{}", i + 1), core, format!("{core:5.1}%")));
            }
            let cores = use_.cores_percent.len();
            cpu.line(vec![
                (format!("{:<7}", "Trend"), plain),
                (sparkline(status.history.cpu.iter().copied(), BAR, 100.0), look.accent()),
                (format!("  {cores} cores"), look.dim()),
            ]);
        }
        None => cpu.text("Measuring…", look.dim()),
    }

    let mut memory = Card::new("Memory");
    match &stats.memory {
        Some(m) => {
            // As in Activity Monitor: used, cached files and free add up to at most 100%.
            let used = percent(m.used_bytes, m.total_bytes);
            memory.line(gauge("Used", used, format!("{used:5.1}%")));
            let cached = percent(m.cached_bytes, m.total_bytes);
            // macOS gives it up as soon as something needs it, so it is no warning.
            memory.line(vec![
                (format!("{:<7}", "Cached"), plain),
                (bar(cached, BAR), look.accent()),
                (format!("  {cached:5.1}%"), plain),
            ]);
            if let Some(swap) = m.swap.filter(|swap| swap.total_bytes > 0 || swap.used_bytes > 0) {
                let share = percent(swap.used_bytes, swap.total_bytes);
                memory.line(gauge(
                    "Swap",
                    share,
                    format!(
                        "{} of {}",
                        format_memory(swap.used_bytes),
                        format_memory(swap.total_bytes)
                    ),
                ));
            }
            memory.text(
                format!(
                    "{:<7}{} of {}",
                    "Free",
                    format_memory(m.free_bytes),
                    format_memory(m.total_bytes)
                ),
                plain,
            );
            let (text, style) = pressure(m.pressure, look);
            memory.line(vec![(format!("{:<7}", "Status"), plain), (text, style)]);
        }
        None => memory.text("Unknown", look.dim()),
    }

    let mut disk = Card::new("Disk");
    match &stats.disk {
        Some(d) => {
            let used = d.total_bytes.saturating_sub(d.free_bytes);
            let share = percent(used, d.total_bytes);
            disk.line(gauge("Used", share, format!("{share:5.1}%")));
            disk.text(
                format!("{:<7}{} free of {}", "Free", size(d.free_bytes), size(d.total_bytes)),
                plain,
            );
            if let Some(purgeable) = d.purgeable_bytes.filter(|&bytes| bytes > 0) {
                disk.text(
                    format!("{:<7}{} more that macOS can free", "Purge", size(purgeable)),
                    look.dim(),
                );
            }
        }
        None => disk.text("Unknown", look.dim()),
    }

    let mut power = Card::new("Power");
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
                (format!("{:<7}", "Level"), plain),
                (bar(level, BAR), style),
                (format!("  {:5.1}%", level), plain),
            ]);
            let state = match b.state {
                BatteryState::Charging => "Charging",
                BatteryState::Discharging => "On battery",
                BatteryState::Full => "On power",
                BatteryState::Unknown => "Unknown",
            };
            let left = b.minutes_left.map_or_else(String::new, |m| {
                let until = if b.state == BatteryState::Charging { "until full" } else { "left" };
                format!(" · {}:{:02} {until}", m / 60, m % 60)
            });
            power.text(format!("{:<7}{state}{left}", "Status"), plain);
        }
        None => power.text("No battery", look.dim()),
    }

    let mut processes = Card::new("Processes");
    if status.top_processes.is_empty() {
        processes.text("No data", look.dim());
    }
    for p in status.top_processes.iter().take(CARD_PROCESSES) {
        let cpu = p.cpu_percent.unwrap_or(0.0);
        processes.line(vec![
            (format!("{:<14}", cut(&crate::table::printable(&p.name), 13)), plain),
            (mini_bar(cpu), look.level(cpu)),
            (format!("  {cpu:5.1}%  {:>8}", format_memory(p.footprint_bytes)), plain),
        ]);
    }

    let mut network = Card::new("Network");
    match stats.network {
        Some(n) => {
            let floor = 100_000.0;
            let history = |list: &VecDeque<u64>| list.iter().map(|&v| v as f64).collect::<Vec<_>>();
            network.line(vec![
                (format!("{:<7}", "Down"), plain),
                (
                    sparkline(history(&status.history.received).into_iter(), BAR, floor),
                    look.accent(),
                ),
                (format!("  {}", rate(n.received_per_second)), plain),
            ]);
            network.line(vec![
                (format!("{:<7}", "Up"), plain),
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
    let mut out = String::new();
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

/// One card, with a title line as in Mole.
fn draw_card(frame: &mut Frame, area: Rect, card: &Card, look: Look) {
    let width = usize::from(area.width);
    let rule = width.saturating_sub(card.title.chars().count() + 4);
    let mut lines = vec![Line::from(vec![
        Span::styled(format!("● {}", card.title), look.title()),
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
    let [header, body] = Layout::vertical([Constraint::Length(2), Constraint::Min(0)]).areas(area);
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
    let mut facts = Vec::new();
    if let Some(cpu) = &status.stats.cpu {
        facts.push(format!("{} cores", cpu.cores_percent.len()));
    }
    if let Some(memory) = &status.stats.memory {
        facts.push(format!("{} memory", format_memory(memory.total_bytes)));
    }
    if let Some(disk) = &status.stats.disk {
        facts.push(format!("{} disk", size(disk.total_bytes)));
    }
    facts.push("every second · q quits".into());
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("Status", look.title()),
            Span::styled(format!("  {}", facts.join(" · ")), look.dim()),
        ])),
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
