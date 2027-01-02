//! The look of plain-text output in a terminal, shared by `scan`, `clean`, `undo` and
//! `purge`: sizes in GB, a calm palette, bars, and columns that fit the window and never wrap.
//! In a file, in a pipe, with `NO_COLOR` or `TERM=dumb` it is plain text.

use std::{
    env,
    io::{self, IsTerminal},
};

use undust_core::Tier;

/// Columns when nobody can tell how wide the window is.
pub const DEFAULT_WIDTH: usize = 80;

/// How output looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Style {
    pub colors: bool,
    /// Columns of the window.
    pub width: usize,
}

impl Style {
    /// For stdout: colours only in a terminal and not if the user does not want any,
    /// <https://no-color.org>.
    pub fn from_env() -> Self {
        let is_set = |name: &str| env::var_os(name).is_some_and(|value| !value.is_empty());
        let terminal = io::stdout().is_terminal();
        let dumb = env::var_os("TERM").is_some_and(|term| term == "dumb");
        let columns = env::var("COLUMNS").ok().and_then(|c| c.trim().parse::<usize>().ok());
        let window = || {
            terminal
                .then(ratatui::crossterm::terminal::size)
                .and_then(Result::ok)
                .map(|(width, _)| usize::from(width))
        };
        let width = columns.filter(|&c| c > 0).or_else(window).unwrap_or(DEFAULT_WIDTH);
        Self { colors: terminal && !dumb && !is_set("NO_COLOR"), width: width.clamp(40, 200) }
    }

    /// Plain text of this width.
    #[cfg(test)]
    pub fn plain(width: usize) -> Self {
        Self { colors: false, width }
    }

    pub fn paint(self, code: &str, text: &str) -> String {
        if self.colors && !text.is_empty() {
            format!("\x1b[{code}m{text}\x1b[0m")
        } else {
            text.into()
        }
    }

    pub fn bold(self, text: &str) -> String {
        self.paint("1", text)
    }

    pub fn dim(self, text: &str) -> String {
        self.paint("2", text)
    }

    pub fn good(self, text: &str) -> String {
        self.paint("32", text)
    }

    pub fn warn(self, text: &str) -> String {
        self.paint("33", text)
    }

    /// The colour of a tier: green can go, yellow needs a look, the rest stays.
    pub fn tier_color(tier: Tier) -> &'static str {
        match tier {
            Tier::Safest => "32",
            Tier::CheckFirst => "33",
            Tier::Personal => "35",
            Tier::Keep => "34",
        }
    }

    pub fn tier(self, tier: Tier, text: &str) -> String {
        self.paint(Self::tier_color(tier), text)
    }

    /// A bar of `cells` characters, filled by `part` of `whole`. Without colours the empty
    /// part is dots, so that the bar still reads in a file.
    pub fn bar(self, part: u64, whole: u64, cells: usize, color: &str) -> String {
        let filled = if whole == 0 {
            0
        } else {
            let exact = part.min(whole) as f64 / whole as f64 * cells as f64;
            // Something is never shown as nothing.
            (exact.round() as usize).max(usize::from(part > 0)).min(cells)
        };
        let track = if self.colors { "░" } else { "·" };
        let full = "█".repeat(filled);
        format!("{}{}", self.paint(color, &full), self.dim(&track.repeat(cells - filled)))
    }
}

/// Decimal GB, like Finder: two decimals, so that the columns line up.
pub fn gb(bytes: u64) -> String {
    match bytes {
        0 => "0 GB".into(),
        1..5_000_000 => "< 0.01 GB".into(),
        _ => format!("{:.2} GB", bytes as f64 / 1e9),
    }
}

/// `gb` with what is uncertain about it: "up to" if the action may free less, "at least" if
/// parts were unreadable.
pub fn hedged_gb(bytes: u64, complete: bool, upper_bound: bool) -> String {
    if (1..5_000_000).contains(&bytes) {
        // "≤ < 0.01 GB" says nothing more than "< 0.01 GB".
        return if complete { gb(bytes) } else { "~ 0.01 GB".into() };
    }
    let size = gb(bytes);
    match (complete, upper_bound) {
        (true, false) => size,
        (true, true) => format!("≤ {size}"),
        (false, false) => format!("≥ {size}"),
        (false, true) => format!("~ {size}"),
    }
}

/// Characters as the terminal shows them, without colours. Text that is cut to fit has no
/// colours in it.
pub fn visible_width(text: &str) -> usize {
    let mut width = 0;
    let mut escape = false;
    for c in text.chars() {
        match (escape, c) {
            (false, '\x1b') => escape = true,
            (true, 'm') => escape = false,
            (true, _) => {}
            (false, _) => width += 1,
        }
    }
    width
}

/// At most `width` characters: the middle gives way to "…", since the start and the end of a
/// path or a name say the most.
pub fn fit(text: &str, width: usize) -> String {
    let count = text.chars().count();
    if count <= width {
        return text.into();
    }
    if width <= 1 {
        return "…".repeat(width);
    }
    let tail = (width - 1) * 3 / 5;
    let head = width - 1 - tail;
    let start: String = text.chars().take(head).collect();
    let end: String = text.chars().skip(count - tail).collect();
    format!("{start}…{end}")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Right,
}

/// One column of a [`Table`].
#[derive(Clone, Copy, Debug)]
pub struct Column {
    pub title: &'static str,
    pub align: Align,
    /// Gives way when the window is too narrow. At most one column should.
    pub flexible: bool,
}

impl Column {
    pub const fn left(title: &'static str) -> Self {
        Self { title, align: Align::Left, flexible: false }
    }

    pub const fn right(title: &'static str) -> Self {
        Self { title, align: Align::Right, flexible: false }
    }

    pub const fn flexible(title: &'static str) -> Self {
        Self { title, align: Align::Left, flexible: true }
    }
}

/// A cell, and the colour it is painted in once it has its width.
#[derive(Clone, Debug, Default)]
pub struct Cell {
    pub text: String,
    pub color: Option<&'static str>,
}

impl Cell {
    pub fn painted(text: impl Into<String>, color: &'static str) -> Self {
        Self { text: text.into(), color: Some(color) }
    }
}

impl<T: Into<String>> From<T> for Cell {
    fn from(text: T) -> Self {
        Self { text: text.into(), color: None }
    }
}

/// Fixed columns that fit the window. The flexible column is cut in the middle so that no line
/// wraps; the last column only takes what it needs.
pub struct Table {
    pub columns: Vec<Column>,
    pub rows: Vec<Vec<Cell>>,
    /// Spaces before every line.
    pub indent: usize,
    pub header: bool,
    /// Columns at least this wide, so that tables one below the other line up.
    pub min_widths: Vec<usize>,
}

/// Space between two columns.
const GAP: usize = 2;

/// The narrowest a flexible column gets.
const MIN_FLEXIBLE: usize = 12;

impl Table {
    pub fn new(columns: Vec<Column>) -> Self {
        Self { columns, rows: Vec::new(), indent: 2, header: true, min_widths: Vec::new() }
    }

    pub fn row(&mut self, cells: Vec<Cell>) {
        self.rows.push(cells);
    }

    pub fn render(&self, style: Style) -> String {
        let count = self.columns.len();
        let mut widths: Vec<usize> = (0..count)
            .map(|c| {
                let cells = self.rows.iter().filter_map(|row| row.get(c));
                let longest = cells.map(|cell| visible_width(&cell.text)).max().unwrap_or(0);
                let title = if self.header { self.columns[c].title.chars().count() } else { 0 };
                longest.max(title).max(self.min_widths.get(c).copied().unwrap_or(0))
            })
            .collect();
        let total = self.indent + widths.iter().sum::<usize>() + GAP * count.saturating_sub(1);
        if let Some(flexible) = self.columns.iter().position(|c| c.flexible)
            && total > style.width
        {
            let over = total - style.width;
            widths[flexible] = widths[flexible].saturating_sub(over).max(MIN_FLEXIBLE);
        }
        let mut out = String::new();
        let mut line = |cells: Vec<(String, Option<&'static str>)>, header: bool| {
            let mut text = " ".repeat(self.indent);
            // Nothing after the last cell with something in it, not even colours.
            let last = cells.iter().rposition(|(cell, _)| !cell.is_empty()).unwrap_or(0);
            for (c, (cell, color)) in cells.into_iter().enumerate().take(last + 1) {
                let width = widths[c];
                let cell = if visible_width(&cell) > width { fit(&cell, width) } else { cell };
                let pad = " ".repeat(width - visible_width(&cell));
                let padded = match self.columns[c].align {
                    Align::Right => format!("{pad}{cell}"),
                    Align::Left if c == last => cell,
                    Align::Left => format!("{cell}{pad}"),
                };
                let painted = match (header, color) {
                    (true, _) => style.dim(&padded),
                    (false, Some(color)) => style.paint(color, &padded),
                    (false, None) => padded,
                };
                text.push_str(&painted);
                if c < last {
                    text.push_str(&" ".repeat(GAP));
                }
            }
            out.push_str(text.trim_end());
            out.push('\n');
        };
        if self.header {
            line(self.columns.iter().map(|c| (c.title.to_string(), None)).collect(), true);
        }
        for row in &self.rows {
            let cells = (0..count).map(|c| {
                row.get(c)
                    .map_or_else(|| (String::new(), None), |cell| (cell.text.clone(), cell.color))
            });
            line(cells.collect(), false);
        }
        out
    }
}

/// Compares text with \`src/snapshots/<name>.txt\`. To accept a change, run the tests with
/// \`UNDUST_UPDATE_SNAPSHOTS=1\` and read the diff.
#[cfg(test)]
#[allow(clippy::disallowed_methods)] // Writes the snapshot only when asked to.
pub fn snapshot(name: &str, text: &str) {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join(format!("src/snapshots/{name}.txt"));
    if env::var_os("UNDUST_UPDATE_SNAPSHOTS").is_some() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
    }
    let expected = std::fs::read_to_string(&path)
        .unwrap_or_else(|_| panic!("no {}, run with UNDUST_UPDATE_SNAPSHOTS=1", path.display()));
    assert_eq!(text, expected, "{name} changed");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_are_in_gb_with_two_decimals() {
        assert_eq!(gb(0), "0 GB");
        assert_eq!(gb(1_000), "< 0.01 GB");
        assert_eq!(gb(800_300_000), "0.80 GB");
        assert_eq!(gb(7_512_000_000), "7.51 GB");
        assert_eq!(gb(494_384_000_000), "494.38 GB");
        assert_eq!(hedged_gb(2_000_000_000, true, true), "≤ 2.00 GB");
        assert_eq!(hedged_gb(3_000, true, true), "< 0.01 GB");
    }

    #[test]
    fn long_text_gives_way_in_the_middle() {
        assert_eq!(fit("short", 10), "short");
        let cut = fit("~/Library/Application Support/Example/Cache", 20);
        assert_eq!(cut.chars().count(), 20);
        assert!(cut.starts_with("~/Lib") && cut.ends_with("ple/Cache") && cut.contains('…'));
    }

    #[test]
    fn a_table_never_gets_wider_than_the_window() {
        let mut table =
            Table::new(vec![Column::flexible("NAME"), Column::right("SIZE"), Column::left("NOTE")]);
        table.row(vec!["x".repeat(200).into(), gb(1_000_000_000).into(), "in use".into()]);
        table.row(vec!["short".into(), gb(0).into(), Cell::default()]);
        for width in [40, 80, 120] {
            for colors in [false, true] {
                let text = table.render(Style { colors, width });
                for line in text.lines() {
                    assert!(visible_width(line) <= width, "{width}: {line:?}");
                }
            }
        }
        let plain = table.render(Style::plain(120));
        assert!(plain.starts_with("  NAME") && !plain.contains('\x1b'), "{plain}");
    }

    #[test]
    fn bars_show_something_as_something() {
        let style = Style::plain(80);
        assert_eq!(style.bar(0, 100, 4, "32"), "····");
        assert_eq!(style.bar(1, 1_000, 4, "32"), "█···");
        assert_eq!(style.bar(100, 100, 4, "32"), "████");
        assert_eq!(style.bar(5, 0, 4, "32"), "····");
    }
}
