//! The screens of the menu and what each key does there. Nothing here touches the disk: it
//! only hands jobs to `jobs.rs`, and a job that moves something only after the user said yes
//! on the confirm screen.

use std::time::Instant;

use ratatui::{
    Frame,
    crossterm::event::{KeyCode, KeyEvent, KeyModifiers},
    layout::{Constraint, Layout, Rect},
    text::{Line, Span},
    widgets::{Block, Clear, Gauge, Paragraph, Wrap},
};
use undust_core::{StepProgress, Watch, progress::Phase};

use super::{
    Look,
    jobs::{Done, Held, Job, Kind, Msg},
    pick::{Entry, Mode, PickList, cut},
    status::{self, Looker, Status},
};
use crate::table::size;

/// What the menu offers, in order. The number is the key that opens it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    Clean,
    Purge,
    Uninstall,
    Installers,
    Optimize,
    Report,
    Lens,
    Memory,
    Status,
}

impl Item {
    pub const ALL: [Item; 9] = [
        Item::Clean,
        Item::Purge,
        Item::Uninstall,
        Item::Installers,
        Item::Optimize,
        Item::Report,
        Item::Lens,
        Item::Memory,
        Item::Status,
    ];

    fn name(self) -> &'static str {
        match self {
            Item::Clean => "Clean",
            Item::Purge => "Purge",
            Item::Uninstall => "Uninstall",
            Item::Installers => "Installers",
            Item::Optimize => "Optimize",
            Item::Report => "Report",
            Item::Lens => "Lens",
            Item::Memory => "Memory",
            Item::Status => "Status",
        }
    }

    fn about(self) -> &'static str {
        match self {
            Item::Clean => {
                "Caches and junk that the rules know, by tier. Choose what moves to the Trash."
            }
            Item::Purge => {
                "What build tools left in your projects, such as node_modules and target."
            }
            Item::Uninstall => "Move an app and the files it leaves behind to the Trash.",
            Item::Installers => {
                ".dmg, .pkg and the like in your download folders, and whether they are installed."
            }
            Item::Optimize => {
                "Repairs that macOS has commands for, such as the DNS cache. Cannot be undone."
            }
            Item::Report => {
                "The whole Mac at a glance, ranked by how safe it is to remove. Read-only."
            }
            Item::Lens => "What takes up space in your home folder, as a tree. Read-only.",
            Item::Memory => "What uses the memory, by app and process. Read-only.",
            Item::Status => {
                "Processor, memory, disk, network, battery and the busiest processes, live."
            }
        }
    }

    fn kind(self) -> Option<Kind> {
        Some(match self {
            Item::Clean => Kind::Clean,
            Item::Purge => Kind::Purge,
            Item::Uninstall => Kind::Uninstall,
            Item::Installers => Kind::Installers,
            Item::Optimize => Kind::Optimize,
            _ => return None,
        })
    }
}

pub enum Effect {
    None,
    Quit,
    /// In another thread, while the screens go on.
    Start(Job),
    /// With the plain terminal, because a command may ask for a password.
    InTerminal(Job),
}

pub enum Screen {
    Menu,
    Busy(Busy),
    Pick(PickList),
    /// What would happen, and the question.
    Confirm(PickList),
    Done(Done),
    Text(TextView),
    Status(Option<Box<Status>>),
    Failed(String),
}

pub struct Busy {
    pub title: String,
    pub what: String,
    pub progress: Option<StepProgress>,
    pub started: Instant,
    pub ticks: usize,
    /// Whether going back is fine: true while it only looks.
    pub may_leave: bool,
}

impl Busy {
    #[cfg(test)]
    pub fn new_for_test(title: &str, what: &str) -> Self {
        Self::new(title, what)
    }

    fn new(title: impl Into<String>, what: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            what: what.into(),
            progress: None,
            started: Instant::now(),
            ticks: 0,
            may_leave: true,
        }
    }
}

pub struct TextView {
    pub title: String,
    pub lines: Vec<String>,
    pub scroll: usize,
    /// Lines on the screen when it was last drawn.
    height: std::cell::Cell<usize>,
}

impl TextView {
    pub fn new(title: impl Into<String>, text: &str) -> Self {
        Self {
            title: title.into(),
            lines: strip_escapes(text).lines().map(String::from).collect(),
            scroll: 0,
            height: std::cell::Cell::new(1),
        }
    }
}

/// Colours of a report are for a terminal, not for a screen that draws itself.
fn strip_escapes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            if chars.next() == Some('[') {
                for c in chars.by_ref() {
                    if c.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

pub struct App {
    pub look: Look,
    pub screen: Screen,
    pub menu: usize,
    /// What the list on the screen was made from.
    held: Option<Held>,
    looker: Option<Looker>,
    last_look: Option<Instant>,
    /// Counts the jobs, so that the result of one the user left is dropped.
    pub generation: u64,
    /// A few facts about this Mac for the menu, such as free space.
    pub glance: Vec<String>,
}

impl App {
    pub fn new(look: Look) -> Self {
        Self {
            look,
            screen: Screen::Menu,
            menu: 0,
            held: None,
            looker: None,
            last_look: None,
            generation: 0,
            glance: Vec::new(),
        }
    }

    #[cfg(test)]
    pub fn with_list(look: Look, pick: PickList, held: Held) -> Self {
        Self { screen: Screen::Pick(pick), held: Some(held), ..Self::new(look) }
    }

    fn back_to_menu(&mut self) {
        self.screen = Screen::Menu;
        self.held = None;
        self.looker = None;
    }

    pub fn key(&mut self, key: KeyEvent) -> Effect {
        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
            return Effect::Quit;
        }
        let page = 10;
        match &mut self.screen {
            Screen::Menu => match key.code {
                KeyCode::Up | KeyCode::Char('k') => self.menu = self.menu.saturating_sub(1),
                KeyCode::Down | KeyCode::Char('j') => {
                    self.menu = (self.menu + 1).min(Item::ALL.len() - 1);
                }
                KeyCode::Char(c @ '1'..='9') => {
                    self.menu = usize::from(c as u8 - b'1');
                    return self.open(Item::ALL[self.menu]);
                }
                KeyCode::Enter | KeyCode::Right => return self.open(Item::ALL[self.menu]),
                KeyCode::Char('q') | KeyCode::Esc => return Effect::Quit,
                _ => {}
            },
            // A move is not stopped halfway, and its result is shown when it ends. A look can
            // be left, and its result is dropped.
            Screen::Busy(busy) => {
                if busy.may_leave && matches!(key.code, KeyCode::Esc | KeyCode::Left) {
                    self.generation += 1;
                    self.back_to_menu();
                }
            }
            Screen::Pick(pick) => match key.code {
                KeyCode::Up | KeyCode::Char('k') => pick.up(1),
                KeyCode::Down | KeyCode::Char('j') => pick.down(1),
                KeyCode::PageUp => pick.up(page),
                KeyCode::PageDown => pick.down(page),
                KeyCode::Home | KeyCode::Char('g') => pick.up(usize::MAX),
                KeyCode::End | KeyCode::Char('G') => pick.down(usize::MAX),
                KeyCode::Char(' ') if pick.mode == Mode::Many => pick.toggle(),
                KeyCode::Char('a') if pick.mode == Mode::Many => pick.toggle_all(),
                KeyCode::Enter if pick.mode == Mode::One => {
                    let Some(row) = pick.current() else { return Effect::None };
                    if !row.is_checkable() {
                        pick.toggle();
                        return Effect::None;
                    }
                    let index = row.key.parse().unwrap_or(usize::MAX);
                    let Some(Held::Apps(all)) = self.held.take() else { return Effect::None };
                    self.screen = Screen::Busy(Busy::new(
                        "Uninstall",
                        "Looking for what the app leaves behind",
                    ));
                    return Effect::Start(Job::Leftovers(all, index));
                }
                KeyCode::Right | KeyCode::Char('l') => {
                    pick.fold(Some(true));
                }
                KeyCode::Left | KeyCode::Char('h') => {
                    pick.fold(Some(false));
                }
                KeyCode::Enter if matches!(pick.entry(), Some(Entry::Group(_))) => {
                    pick.fold(None);
                }
                KeyCode::Enter | KeyCode::Char('r') => {
                    if pick.chosen().is_empty() {
                        pick.message =
                            Some("Nothing is checked. Check something with Space.".into());
                    } else {
                        let pick = pick.clone();
                        self.screen = Screen::Confirm(pick);
                    }
                }
                KeyCode::Esc | KeyCode::Char('q') => self.back_to_menu(),
                _ => {}
            },
            Screen::Confirm(pick) => match key.code {
                // The only way to anything that changes the Mac.
                KeyCode::Char('y' | 'Y') => {
                    let keys: Vec<String> =
                        pick.chosen().iter().map(|row| row.key.clone()).collect();
                    let Some(held) = self.held.take() else { return Effect::None };
                    let kind = held.kind();
                    let watch = Watch::default();
                    let mut busy = Busy::new(pick.title.clone(), "Moving to the Trash");
                    busy.may_leave = false;
                    busy.progress = Some(watch.progress.clone());
                    let job = Job::Apply(held, keys, watch);
                    if kind == Kind::Optimize {
                        busy.what = "Running in the terminal".into();
                        self.screen = Screen::Busy(busy);
                        return Effect::InTerminal(job);
                    }
                    self.screen = Screen::Busy(busy);
                    return Effect::Start(job);
                }
                KeyCode::Esc | KeyCode::Char('n' | 'N' | 'q') | KeyCode::Left => {
                    let pick = pick.clone();
                    self.screen = Screen::Pick(pick);
                }
                _ => {}
            },
            Screen::Text(view) => {
                match key.code {
                    KeyCode::Up | KeyCode::Char('k') => view.scroll = view.scroll.saturating_sub(1),
                    KeyCode::Down | KeyCode::Char('j') => view.scroll += 1,
                    KeyCode::PageUp => view.scroll = view.scroll.saturating_sub(page * 2),
                    KeyCode::PageDown | KeyCode::Char(' ') => view.scroll += page * 2,
                    KeyCode::Home | KeyCode::Char('g') => view.scroll = 0,
                    KeyCode::End | KeyCode::Char('G') => view.scroll = usize::MAX,
                    KeyCode::Esc | KeyCode::Left | KeyCode::Char('q') => {
                        self.back_to_menu();
                        return Effect::None;
                    }
                    _ => {}
                }
                view.scroll = view.scroll.min(view.lines.len().saturating_sub(view.height.get()));
            }
            Screen::Status(_) => match key.code {
                KeyCode::Char('q') => return Effect::Quit,
                KeyCode::Esc | KeyCode::Left => self.back_to_menu(),
                _ => {}
            },
            Screen::Done(_) | Screen::Failed(_) => match key.code {
                KeyCode::Char('q') => return Effect::Quit,
                KeyCode::Enter | KeyCode::Esc | KeyCode::Left => self.back_to_menu(),
                _ => {}
            },
        }
        Effect::None
    }

    fn open(&mut self, item: Item) -> Effect {
        if let Some(kind) = item.kind() {
            let progress = StepProgress::default();
            let mut busy = Busy::new(item.name(), "Looking");
            if kind == Kind::Clean {
                busy.progress = Some(progress.clone());
            }
            self.screen = Screen::Busy(busy);
            return Effect::Start(Job::List(kind, progress));
        }
        let job = match item {
            Item::Report => Job::Report,
            Item::Lens => Job::Lens,
            Item::Memory => Job::Memory,
            _ => {
                self.screen = Screen::Status(None);
                self.looker = Some(Looker::new(usize::from(16u8)));
                self.last_look = None;
                return Effect::None;
            }
        };
        self.screen = Screen::Busy(Busy::new(item.name(), "Looking"));
        Effect::Start(job)
    }

    pub fn receive(&mut self, generation: u64, msg: Msg) {
        if generation != self.generation || !matches!(self.screen, Screen::Busy(_)) {
            return;
        }
        self.screen = match msg {
            Msg::Listed(pick, held) => {
                self.held = Some(held);
                Screen::Pick(pick)
            }
            Msg::Done(done) => Screen::Done(done),
            Msg::Text(title, text) => Screen::Text(TextView::new(title, &text)),
            Msg::Failed(why) => {
                self.held = None;
                Screen::Failed(why)
            }
        };
    }

    pub fn tick(&mut self) {
        match &mut self.screen {
            Screen::Busy(busy) => busy.ticks += 1,
            Screen::Status(status) => {
                if let Some(looker) = &mut self.looker
                    && self.last_look.is_none_or(|at| at.elapsed() >= status::REFRESH)
                {
                    *status = Some(Box::new(looker.look()));
                    self.last_look = Some(Instant::now());
                }
            }
            _ => {}
        }
    }

    pub fn draw(&self, frame: &mut Frame) {
        let area = frame.area();
        let look = self.look;
        let [body, footer] =
            Layout::vertical([Constraint::Min(0), Constraint::Length(1)]).areas(area);
        let keys = match &self.screen {
            Screen::Menu => "↑↓ move · Enter or 1-9 open · q quit",
            Screen::Busy(busy) if busy.may_leave => "Please wait · Esc back · Ctrl-C quits",
            Screen::Busy(_) => "Please wait",
            Screen::Pick(pick) if pick.mode == Mode::One => "↑↓ move · Enter choose · Esc back",
            Screen::Pick(_) => "↑↓ move · → open · Space check · a all · Enter review · Esc back",
            Screen::Confirm(_) => "y yes, move them · n or Esc no, go back",
            Screen::Text(_) => "↑↓ PgUp PgDn scroll · Esc back",
            Screen::Status(_) => "Esc back · q quit",
            Screen::Done(_) | Screen::Failed(_) => "Enter back to the menu · q quit",
        };
        frame.render_widget(Paragraph::new(Span::styled(keys, look.dim())), footer);
        match &self.screen {
            Screen::Menu => self.draw_menu(frame, body),
            Screen::Busy(busy) => draw_busy(frame, body, busy, look),
            Screen::Pick(pick) => pick.draw(frame, body, look),
            Screen::Confirm(pick) => draw_confirm(frame, body, pick, look),
            Screen::Done(done) => draw_done(frame, body, done, look),
            Screen::Text(view) => draw_text(frame, body, view, look),
            Screen::Status(status) => status::draw(frame, body, status.as_deref(), look),
            Screen::Failed(why) => {
                let block =
                    Block::bordered().title(Span::styled(" Something went wrong ", look.warn()));
                let text = vec![
                    Line::from(why.clone()),
                    Line::default(),
                    Line::from("Nothing was changed by this screen."),
                ];
                frame.render_widget(
                    Paragraph::new(text).wrap(Wrap { trim: false }).block(block),
                    body,
                );
            }
        }
    }

    fn draw_menu(&self, frame: &mut Frame, area: Rect) {
        let look = self.look;
        let block = Block::bordered().title(Span::styled(" Undust ", look.title()));
        let inner = block.inner(area);
        frame.render_widget(block, area);
        let [list, about] =
            Layout::horizontal([Constraint::Length(18), Constraint::Min(0)]).areas(inner);
        let lines: Vec<Line> = Item::ALL
            .iter()
            .enumerate()
            .map(|(i, item)| {
                let text = format!(" {} {:<12}", i + 1, item.name());
                let style =
                    if i == self.menu { look.cursor() } else { ratatui::style::Style::new() };
                Line::from(Span::styled(text, style))
            })
            .collect();
        frame.render_widget(Paragraph::new(lines), list);
        let item = Item::ALL[self.menu];
        let mut text = vec![
            Line::from(Span::styled(item.name(), look.title())),
            Line::from(item.about()),
            Line::default(),
        ];
        if item.kind().is_some_and(|kind| kind != Kind::Optimize) {
            text.push(Line::from(Span::styled(
                "Nothing moves until you confirm. Tiers 3 and 4 are never cleaned.",
                look.dim(),
            )));
            text.push(Line::from(Span::styled(
                "Moved items go to the Trash; 'undust undo last' puts them back.",
                look.dim(),
            )));
        }
        if !self.glance.is_empty() {
            text.push(Line::default());
            text.push(Line::from(Span::styled("This Mac", look.title())));
            text.extend(self.glance.iter().map(|fact| Line::from(fact.clone())));
        }
        frame.render_widget(Paragraph::new(text).wrap(Wrap { trim: false }), about);
    }
}

const SPINNER: [&str; 4] = ["|", "/", "-", "\\"];

fn draw_busy(frame: &mut Frame, area: Rect, busy: &Busy, look: Look) {
    let block = Block::bordered().title(Span::styled(format!(" {} ", busy.title), look.title()));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let [text, gauge, current] =
        Layout::vertical([Constraint::Length(2), Constraint::Length(1), Constraint::Min(0)])
            .areas(inner);
    let step = busy.progress.as_ref().map(StepProgress::get);
    let what = match step.as_ref().map(|step| step.phase) {
        Some(Phase::Searching) => "Looking for what the rules describe",
        Some(Phase::Measuring) => "Measuring what was found",
        Some(Phase::Moving) => "Moving to the Trash",
        _ => busy.what.as_str(),
    };
    let line = format!(
        "{} {what}… {}s",
        SPINNER[busy.ticks % SPINNER.len()],
        busy.started.elapsed().as_secs()
    );
    frame.render_widget(Paragraph::new(line), text);
    if let Some(step) = step.filter(|step| step.total > 0) {
        let ratio = (step.done as f64 / step.total as f64).clamp(0.0, 1.0);
        let label = format!("{} of {}, {}", step.done, step.total, size(step.reclaimable_bytes));
        frame.render_widget(
            Gauge::default().gauge_style(look.accent()).ratio(ratio).label(label),
            gauge,
        );
        if let Some(now) = step.current {
            let now = cut(&crate::table::printable(&now), usize::from(current.width));
            frame.render_widget(Paragraph::new(Span::styled(now, look.dim())), current);
        }
    }
}

fn draw_confirm(frame: &mut Frame, area: Rect, pick: &PickList, look: Look) {
    let chosen = pick.chosen();
    let optimize = pick.title == "Optimize";
    let block =
        Block::bordered().title(Span::styled(format!(" {}: review ", pick.title), look.title()));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let [list, question] =
        Layout::vertical([Constraint::Min(0), Constraint::Length(4)]).areas(inner);
    let width = usize::from(list.width);
    let mut lines: Vec<Line> = chosen
        .iter()
        .take(usize::from(list.height).saturating_sub(1))
        .map(|row| {
            let bytes = row.bytes.map_or_else(String::new, size);
            Line::from(cut(&format!("{bytes:>9}  {}", row.label), width))
        })
        .collect();
    let hidden = chosen.len().saturating_sub(lines.len());
    if hidden > 0 {
        lines.pop();
        lines.push(Line::from(Span::styled(format!("… and {} more", hidden + 1), look.dim())));
    }
    frame.render_widget(Paragraph::new(lines), list);
    let total = chosen.iter().filter_map(|row| row.bytes).sum();
    let text = if optimize {
        vec![
            Line::from(Span::styled(format!("Run these {} task(s)?", chosen.len()), look.title())),
            Line::from("They cannot be undone. 'sudo' may ask for your password in the terminal."),
            Line::from("Press y to run them. n or Esc goes back, and nothing runs."),
        ]
    } else {
        vec![
            Line::from(Span::styled(
                format!("Move {} item(s), {}, to the Trash?", chosen.len(), size(total)),
                look.title(),
            )),
            Line::from(
                "Each one is checked again right before it moves. 'undust undo last' puts them back.",
            ),
            Line::from("Press y to move them. n or Esc goes back, and nothing moves."),
        ]
    };
    frame.render_widget(Paragraph::new(text).wrap(Wrap { trim: false }), question);
}

fn draw_done(frame: &mut Frame, area: Rect, done: &Done, look: Look) {
    let block =
        Block::bordered().title(Span::styled(format!(" {}: done ", done.title), look.title()));
    let mut lines = Vec::new();
    if done.to_trash {
        lines.push(Line::from(Span::styled(
            format!("Moved {} item(s), {}, to the Trash.", done.moved, size(done.moved_bytes)),
            look.good(),
        )));
        lines
            .push(Line::from("It waits 7 days in Undust's quarantine, then goes on to the Trash."));
        lines.push(Line::from("The space comes back once you empty the Trash, not before."));
        if done.moved > 0 {
            lines.push(Line::from("To put them back: undust undo last"));
        }
    }
    lines.extend(done.lines.iter().map(|line| Line::from(line.clone())));
    if !done.stayed.is_empty() {
        lines.push(Line::default());
        lines.push(Line::from(Span::styled(format!("{} stayed:", done.stayed.len()), look.warn())));
        lines.extend(done.stayed.iter().map(|line| Line::from(format!("  {line}"))));
    }
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }).block(block), area);
}

fn draw_text(frame: &mut Frame, area: Rect, view: &TextView, look: Look) {
    let block = Block::bordered().title(Span::styled(format!(" {} ", view.title), look.title()));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let height = usize::from(inner.height);
    view.height.set(height);
    let last = view.lines.len().saturating_sub(height);
    let first = view.scroll.min(last);
    let lines: Vec<Line> = view.lines[first..]
        .iter()
        .take(height)
        .map(|line| Line::from(cut(line, usize::from(inner.width))))
        .collect();
    frame.render_widget(Clear, inner);
    frame.render_widget(Paragraph::new(lines), inner);
}
