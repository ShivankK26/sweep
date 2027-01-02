//! The screens of `undust` without arguments, and `undust status`. Keyboard only, so they work
//! over SSH. They add no cleaning of their own: every list comes from the same calls as the
//! commands, and every move goes through them, see `jobs.rs`.

mod app;
mod jobs;
mod pick;
mod status;
#[cfg(test)]
mod tests;

use std::{
    env,
    error::Error,
    io::{self, IsTerminal, Write},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use ratatui::{
    Terminal,
    backend::{Backend, CrosstermBackend},
    crossterm::{
        cursor,
        event::{self, Event, KeyEventKind},
        execute,
        terminal::{self, EnterAlternateScreen, LeaveAlternateScreen},
    },
    style::{Color, Modifier, Style},
};

pub use self::status::{StatusArgs, run as status};
use self::{
    app::{App, Effect},
    jobs::Msg,
};

/// How the screens look. Without colours they still show everything: what is selected is
/// shown in reverse, and the rest by its words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    pub color: bool,
}

impl Look {
    /// <https://no-color.org>.
    fn from_env() -> Self {
        Self { color: env::var_os("NO_COLOR").is_none_or(|value| value.is_empty()) }
    }

    fn accent(self) -> Style {
        if self.color { Style::new().fg(Color::Cyan) } else { Style::new() }
    }

    fn title(self) -> Style {
        self.accent().add_modifier(Modifier::BOLD)
    }

    fn cursor(self) -> Style {
        if self.color {
            Style::new().fg(Color::Black).bg(Color::Cyan)
        } else {
            Style::new().add_modifier(Modifier::REVERSED)
        }
    }

    fn dim(self) -> Style {
        if self.color { Style::new().fg(Color::DarkGray) } else { Style::new() }
    }

    fn warn(self) -> Style {
        if self.color { Style::new().fg(Color::Yellow) } else { Style::new() }
    }

    fn good(self) -> Style {
        if self.color { Style::new().fg(Color::Green) } else { Style::new() }
    }

    /// Green to red, for how full something is.
    fn level(self, percent: f64) -> Style {
        if !self.color {
            Style::new()
        } else if percent >= 90.0 {
            Style::new().fg(Color::Red)
        } else if percent >= 70.0 {
            Style::new().fg(Color::Yellow)
        } else {
            Style::new().fg(Color::Green)
        }
    }
}

/// Whether the screens can be used here: a person at a terminal that can draw them.
pub fn can_draw() -> bool {
    io::stdout().is_terminal()
        && io::stdin().is_terminal()
        && env::var_os("TERM").is_none_or(|term| term != "dumb")
}

/// `undust` without arguments.
pub fn menu() -> Result<(), Box<dyn Error>> {
    let look = Look::from_env();
    let mut app = App::new(look);
    app.glance = glance();
    with_terminal(|terminal| run(terminal, app))
}

/// What the menu shows about this Mac. Cheap, and only reads.
fn glance() -> Vec<String> {
    let mut facts = Vec::new();
    if let Ok(disk) = undust_core::stats::disk_space() {
        facts.push(format!(
            "Disk: {} free of {}",
            crate::table::size(disk.free_bytes),
            crate::table::size(disk.total_bytes)
        ));
    }
    if let Some(home) = crate::home() {
        let access = match undust_core::full_disk_access(&home) {
            undust_core::FullDiskAccess::Granted => "granted",
            undust_core::FullDiskAccess::NotGranted => {
                "off, some places are skipped (undust doctor)"
            }
            undust_core::FullDiskAccess::Unknown => "unknown",
        };
        facts.push(format!("Full Disk Access: {access}"));
    }
    facts
}

/// Takes over the terminal, and gives it back as it was, also after an error or a panic.
fn with_terminal(
    body: impl FnOnce(&mut Terminal<CrosstermBackend<io::Stdout>>) -> Result<(), Box<dyn Error>>,
) -> Result<(), Box<dyn Error>> {
    enter()?;
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        leave();
        previous(info);
    }));
    let result = Terminal::new(CrosstermBackend::new(io::stdout()))
        .map_err(Box::<dyn Error>::from)
        .and_then(|mut terminal| body(&mut terminal));
    leave();
    let _ = std::panic::take_hook();
    result
}

fn enter() -> io::Result<()> {
    terminal::enable_raw_mode()?;
    if let Err(e) = execute!(io::stdout(), EnterAlternateScreen, cursor::Hide) {
        leave();
        return Err(e);
    }
    Ok(())
}

fn leave() {
    let _ = execute!(io::stdout(), LeaveAlternateScreen, cursor::Show);
    let _ = terminal::disable_raw_mode();
}

/// Often enough for the spinner and a live dashboard, rarely enough to cost nothing.
const TICK: Duration = Duration::from_millis(150);

fn run<B: Backend>(terminal: &mut Terminal<B>, mut app: App) -> Result<(), Box<dyn Error>>
where
    B::Error: 'static,
{
    let (sender, receiver) = mpsc::channel::<(u64, Msg)>();
    let mut last_tick = Instant::now();
    loop {
        terminal.draw(|frame| app.draw(frame))?;
        let effect = if event::poll(TICK)? {
            match event::read()? {
                Event::Key(key) if key.kind != KeyEventKind::Release => app.key(key),
                _ => Effect::None,
            }
        } else {
            Effect::None
        };
        while let Ok((generation, msg)) = receiver.try_recv() {
            app.receive(generation, msg);
        }
        if last_tick.elapsed() >= TICK {
            app.tick();
            last_tick = Instant::now();
        }
        match effect {
            Effect::None => {}
            Effect::Quit => return Ok(()),
            Effect::Start(job) => {
                let sender = sender.clone();
                let generation = app.generation;
                thread::spawn(move || {
                    let _ = sender.send((generation, job.run()));
                });
            }
            // Owner commands may ask for a password, so they get the plain terminal.
            Effect::InTerminal(job) => {
                leave();
                let msg = job.run();
                println!("\nPress Enter to go back to Undust.");
                let _ = io::stdout().flush();
                let mut line = String::new();
                let _ = io::stdin().read_line(&mut line);
                enter()?;
                terminal.clear()?;
                let generation = app.generation;
                app.receive(generation, msg);
            }
        }
    }
}

/// For tests: what a key does, without a terminal.
#[cfg(test)]
fn press(app: &mut App, key: ratatui::crossterm::event::KeyCode) -> Effect {
    app.key(ratatui::crossterm::event::KeyEvent::from(key))
}
