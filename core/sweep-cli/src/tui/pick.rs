//! A list with checkboxes, grouped by tier. Tiers 3 and 4 are shown, and can never be checked.

use ratatui::{
    Frame,
    layout::Rect,
    text::{Line, Span},
    widgets::{Block, Paragraph},
};
use sweep_core::Tier;

use super::Look;
use crate::table::size;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// What `jobs.rs` hands back to sweep-core: a path or the id of a task.
    pub key: String,
    pub label: String,
    /// Why it stays, or what it is.
    pub detail: String,
    pub bytes: Option<u64>,
    /// `None` for what has no tier, such as a repair.
    pub tier: Option<Tier>,
    checkable: bool,
    checked: bool,
    /// Always moves with the others, such as an app with its leftovers.
    fixed: bool,
}

impl Row {
    /// `offered` is what sweep-core says may go. Even then, nothing of tier 3 or 4 can be
    /// checked.
    pub fn new(key: String, label: String, tier: Option<Tier>, offered: bool) -> Self {
        let checkable = offered && tier.is_none_or(Tier::is_actionable);
        Self {
            key,
            label,
            detail: String::new(),
            bytes: None,
            tier,
            checkable,
            checked: false,
            fixed: false,
        }
    }

    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = detail.into();
        self
    }

    pub fn bytes(mut self, bytes: Option<u64>) -> Self {
        self.bytes = bytes;
        self
    }

    /// Checked from the start, if it can be.
    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked && self.checkable;
        self
    }

    /// Checked, and stays so.
    pub fn fixed(mut self) -> Self {
        self.fixed = self.checkable;
        self.checked = self.checkable;
        self
    }

    pub fn is_checkable(&self) -> bool {
        self.checkable
    }

    pub fn is_checked(&self) -> bool {
        self.checked && self.checkable
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Check any number.
    Many,
    /// Choose one with Enter, such as the app to uninstall.
    One,
}

#[derive(Clone, Debug)]
pub struct PickList {
    pub title: String,
    /// One line above the list.
    pub note: String,
    pub mode: Mode,
    rows: Vec<Row>,
    pub cursor: usize,
    /// Says why the last key did nothing.
    pub message: Option<String>,
}

/// What a header says about a group.
pub fn group_name(tier: Option<Tier>) -> String {
    match tier {
        Some(tier) if tier.is_actionable() => format!("Tier {}  {}", tier.number(), tier.label()),
        Some(tier) => format!("Tier {}  {}, never cleaned", tier.number(), tier.label()),
        None => String::new(),
    }
}

impl PickList {
    /// Sorted by tier, the largest first in each.
    pub fn new(title: impl Into<String>, mode: Mode, mut rows: Vec<Row>) -> Self {
        rows.sort_by_key(|row| {
            (row.tier.map_or(0, Tier::number), std::cmp::Reverse(row.bytes.unwrap_or(0)))
        });
        Self { title: title.into(), note: String::new(), mode, rows, cursor: 0, message: None }
    }

    pub fn note(mut self, note: impl Into<String>) -> Self {
        self.note = note.into();
        self
    }

    #[cfg(test)]
    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    pub fn current(&self) -> Option<&Row> {
        self.rows.get(self.cursor)
    }

    /// Only what can be checked, whatever happened before.
    pub fn chosen(&self) -> Vec<&Row> {
        self.rows.iter().filter(|row| row.is_checked()).collect()
    }

    pub fn up(&mut self, by: usize) {
        self.cursor = self.cursor.saturating_sub(by);
        self.message = None;
    }

    pub fn down(&mut self, by: usize) {
        self.cursor = (self.cursor + by).min(self.rows.len().saturating_sub(1));
        self.message = None;
    }

    pub fn toggle(&mut self) {
        self.message = None;
        let Some(row) = self.rows.get_mut(self.cursor) else { return };
        if row.fixed {
            self.message = Some("This always goes together with the rest.".into());
        } else if !row.checkable {
            self.message = Some(refusal(row));
        } else {
            row.checked = !row.checked;
        }
    }

    /// Checks everything that can be checked, or nothing if all of that is checked.
    pub fn toggle_all(&mut self) {
        let all = self.rows.iter().filter(|row| row.checkable).all(|row| row.checked);
        for row in self.rows.iter_mut().filter(|row| row.checkable && !row.fixed) {
            row.checked = !all;
        }
        self.message = None;
    }

    pub fn draw(&self, frame: &mut Frame, area: Rect, look: Look) {
        let block =
            Block::bordered().title(Span::styled(format!(" {} ", self.title), look.title()));
        let inner = block.inner(area);
        frame.render_widget(block, area);
        let height = usize::from(inner.height);
        let mut lines = Vec::new();
        if !self.note.is_empty() {
            lines.push(Line::from(Span::styled(self.note.clone(), look.dim())));
        }
        if self.rows.is_empty() {
            lines.push(Line::from("Nothing found."));
            frame.render_widget(Paragraph::new(lines), inner);
            return;
        }
        // Headers and rows together, and where the cursor is among them.
        let mut all = Vec::new();
        let mut cursor_line = 0;
        let mut group = None;
        for (i, row) in self.rows.iter().enumerate() {
            if row.tier.is_some() && group != Some(row.tier) {
                group = Some(row.tier);
                let style = if row.tier.is_some_and(Tier::is_actionable) {
                    look.title()
                } else {
                    look.dim()
                };
                all.push(Line::from(Span::styled(group_name(row.tier), style)));
            }
            if i == self.cursor {
                cursor_line = all.len();
            }
            all.push(self.line(row, i == self.cursor, usize::from(inner.width), look));
        }
        let room = height.saturating_sub(lines.len() + 1).max(1);
        let first = (cursor_line + 1).saturating_sub(room);
        lines.extend(all.into_iter().skip(first).take(room));
        let status = match &self.message {
            Some(message) => Line::from(Span::styled(message.clone(), look.warn())),
            None if self.mode == Mode::Many => {
                let chosen = self.chosen();
                Line::from(format!(
                    "{} checked, {}",
                    chosen.len(),
                    size(chosen.iter().filter_map(|row| row.bytes).sum())
                ))
            }
            None => Line::default(),
        };
        while lines.len() + 1 < height {
            lines.push(Line::default());
        }
        lines.push(status);
        frame.render_widget(Paragraph::new(lines), inner);
    }

    fn line(&self, row: &Row, at_cursor: bool, width: usize, look: Look) -> Line<'static> {
        let mark = match (self.mode, row.checkable, row.is_checked()) {
            (Mode::One, true, _) => "   ",
            (Mode::One, false, _) => " - ",
            (Mode::Many, false, _) => "[-]",
            (Mode::Many, true, true) => "[x]",
            (Mode::Many, true, false) => "[ ]",
        };
        let bytes = row.bytes.map_or_else(String::new, size);
        let mut text = format!("{mark} {bytes:>9}  {}", row.label);
        if !row.detail.is_empty() {
            text.push_str("  ");
            text.push_str(&row.detail);
        }
        let text = cut(&text, width);
        let style = if at_cursor {
            look.cursor()
        } else if row.checkable {
            ratatui::style::Style::new()
        } else {
            look.dim()
        };
        Line::from(Span::styled(text, style))
    }
}

/// Why a row cannot be checked, in words.
fn refusal(row: &Row) -> String {
    match row.tier {
        Some(tier) if !tier.is_actionable() => {
            format!("Tier {} is never cleaned. It is shown so you know it is there.", tier.number())
        }
        _ if row.detail.is_empty() => "Sweep cannot move this right now.".into(),
        _ => format!("This stays: {}", row.detail),
    }
}

/// At most `width` characters, with "…" if something was left out.
pub fn cut(text: &str, width: usize) -> String {
    if text.chars().count() <= width {
        return text.into();
    }
    let mut out: String = text.chars().take(width.saturating_sub(1)).collect();
    out.push('…');
    out
}
