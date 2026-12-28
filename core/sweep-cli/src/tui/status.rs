//! `sweep status`: processor, memory, disk, network, battery and the busiest processes, live.

use std::{error::Error, fmt::Write, thread, time::Instant};

use clap::Args;
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    text::{Line, Span},
    widgets::{Block, Paragraph},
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
    /// Busiest processes to show
    #[arg(long, value_name = "N", default_value_t = TOP,
          value_parser = clap::value_parser!(u16).range(0..=100))]
    top: u16,
}

const TOP: u16 = 8;

/// One look. The same as `sweep stats --json`, with the battery and the busiest processes.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Status {
    #[serde(flatten)]
    pub stats: StatsSnapshot,
    /// `None` without a battery.
    pub battery: Option<Battery>,
    /// By processor use, then by memory.
    pub top_processes: Vec<ProcessMemory>,
}

/// Keeps what is needed to measure use between two looks.
pub struct Looker {
    system: SystemSampler,
    memory: Sampler,
    top: usize,
}

impl Looker {
    /// Takes the first look, which only the next one makes useful.
    pub fn new(top: usize) -> Self {
        let mut looker = Self { system: SystemSampler::new(), memory: Sampler::new(), top };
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
        top_processes.truncate(self.top);
        Status { stats, battery: battery(), top_processes }
    }
}

pub fn run(args: &StatusArgs) -> Result<String, Box<dyn Error>> {
    let mut looker = Looker::new(args.top.into());
    if args.json || args.once || !can_draw() {
        thread::sleep(FIRST_LOOK);
        let status = looker.look();
        return if args.json { json(&status) } else { Ok(plain(&status)) };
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
            terminal.draw(|frame| draw(frame, frame.area(), status.as_ref(), look, true))?;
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

/// How often the live screen looks again.
pub const REFRESH: std::time::Duration = std::time::Duration::from_secs(2);

fn percent(part: u64, whole: u64) -> f64 {
    if whole == 0 { 0.0 } else { part as f64 * 100.0 / whole as f64 }
}

fn pressure(memory: &sweep_core::memory::SystemMemory) -> &'static str {
    match memory.pressure {
        Some(Pressure::Normal) => "normal",
        Some(Pressure::Warning) => "high",
        Some(Pressure::Critical) => "critical",
        None => "unknown",
    }
}

fn battery_text(battery: Option<&Battery>) -> String {
    let Some(battery) = battery else { return "none".into() };
    let state = match battery.state {
        BatteryState::Charging => "charging",
        BatteryState::Discharging => "on battery",
        BatteryState::Full => "on power",
        BatteryState::Unknown => "unknown",
    };
    let left = battery.minutes_left.map_or_else(String::new, |minutes| {
        let until = if battery.state == BatteryState::Charging { "until full" } else { "left" };
        format!(", {}:{:02} {until}", minutes / 60, minutes % 60)
    });
    format!("{}%, {state}{left}", battery.percent)
}

fn network_text(stats: &StatsSnapshot) -> String {
    stats.network.map_or_else(
        || "measuring".into(),
        |n| format!("in {}/s, out {}/s", size(n.received_per_second), size(n.sent_per_second)),
    )
}

fn cpu_text(process: &ProcessMemory) -> String {
    process.cpu_percent.map_or_else(|| "-".into(), |cpu| format!("{cpu:.1}%"))
}

/// Full and empty blocks, so that it reads without colours too.
fn bar(percent: f64, width: usize) -> String {
    let full = ((percent / 100.0) * width as f64).round() as usize;
    let full = full.min(width);
    "█".repeat(full) + &"░".repeat(width - full)
}

/// For a file, a pipe or a terminal that cannot draw.
pub fn plain(status: &Status) -> String {
    let stats = &status.stats;
    let mut out = String::new();
    let cpu =
        stats.cpu.as_ref().map_or_else(|| "measuring".into(), |cpu| format!("{:.1}%", cpu.percent));
    let _ = writeln!(out, "CPU       {cpu}");
    if let Some(memory) = &stats.memory {
        let _ = writeln!(
            out,
            "Memory    {} of {} used, pressure {}",
            format_memory(memory.used_bytes),
            format_memory(memory.total_bytes),
            pressure(memory)
        );
    } else {
        out.push_str("Memory    unknown\n");
    }
    if let Some(disk) = &stats.disk {
        let _ =
            writeln!(out, "Disk      {} free of {}", size(disk.free_bytes), size(disk.total_bytes));
    } else {
        out.push_str("Disk      unknown\n");
    }
    let _ = writeln!(out, "Network   {}", network_text(stats));
    let _ = writeln!(out, "Battery   {}", battery_text(status.battery.as_ref()));
    if !status.top_processes.is_empty() {
        out.push_str("\nPID      CPU      MEMORY  NAME\n");
        for p in &status.top_processes {
            let _ = writeln!(
                out,
                "{:<7} {:>6} {:>10}  {}",
                p.pid,
                cpu_text(p),
                format_memory(p.footprint_bytes),
                crate::table::printable(&p.name)
            );
        }
    }
    out
}

/// The dashboard. `alone` when it is the whole program, and not a screen of the menu.
pub fn draw(frame: &mut Frame, area: Rect, status: Option<&Status>, look: Look, alone: bool) {
    let mut block = Block::bordered().title(Span::styled(" Status ", look.title()));
    if alone {
        block = block.title_bottom(Span::styled(" q quit ", look.dim()));
    }
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let Some(status) = status else {
        frame.render_widget(Paragraph::new("Looking…"), inner);
        return;
    };
    let stats = &status.stats;
    let [gauges, facts, processes] =
        Layout::vertical([Constraint::Length(3), Constraint::Length(5), Constraint::Min(0)])
            .areas(inner);

    let cpu = stats.cpu.as_ref().map(|cpu| cpu.percent);
    let memory = stats.memory.as_ref().map(|m| percent(m.used_bytes, m.total_bytes));
    let disk = stats
        .disk
        .as_ref()
        .map(|d| percent(d.total_bytes - d.free_bytes.min(d.total_bytes), d.total_bytes));
    let columns = Layout::horizontal([Constraint::Ratio(1, 3); 3]).split(gauges);
    for ((name, value), area) in
        [("CPU", cpu), ("Memory", memory), ("Disk", disk)].into_iter().zip(columns.iter())
    {
        let title = value.map_or_else(|| format!("{name} …"), |p| format!("{name} {p:.0}%"));
        let block = Block::bordered().title(title);
        let inner = block.inner(*area);
        let value = value.unwrap_or(0.0).clamp(0.0, 100.0);
        frame.render_widget(
            Paragraph::new(bar(value, usize::from(inner.width)))
                .style(look.level(value))
                .block(block),
            *area,
        );
    }

    let mut lines = vec![];
    lines.push(Line::from(match &stats.memory {
        Some(m) => format!(
            "Memory    {} of {} used, pressure {}",
            format_memory(m.used_bytes),
            format_memory(m.total_bytes),
            pressure(m)
        ),
        None => "Memory    unknown".into(),
    }));
    lines.push(Line::from(match &stats.disk {
        Some(d) => format!("Disk      {} free of {}", size(d.free_bytes), size(d.total_bytes)),
        None => "Disk      unknown".into(),
    }));
    lines.push(Line::from(format!("Network   {}", network_text(stats))));
    lines.push(Line::from(format!("Battery   {}", battery_text(status.battery.as_ref()))));
    frame.render_widget(Paragraph::new(lines), facts);

    let width = usize::from(processes.width);
    let mut lines =
        vec![Line::from(Span::styled(cut("PID      CPU      MEMORY  NAME", width), look.title()))];
    for p in &status.top_processes {
        lines.push(Line::from(cut(
            &format!(
                "{:<7} {:>6} {:>10}  {}",
                p.pid,
                cpu_text(p),
                format_memory(p.footprint_bytes),
                crate::table::printable(&p.name)
            ),
            width,
        )));
    }
    frame.render_widget(Paragraph::new(lines), processes);
}
