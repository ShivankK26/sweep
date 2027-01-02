//! A list with checkboxes, grouped by tier, and inside a tier by rule if the rows say so: tier,
//! then rule, then its paths. Tiers 3 and 4 are shown, and can never be checked.

use ratatui::{
    Frame,
    layout::Rect,
    style::Style,
    text::{Line, Span},
    widgets::{Block, Paragraph},
};
use undust_core::Tier;

use super::Look;
use crate::table::size;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// What `jobs.rs` hands back to undust-core: a path or the id of a task.
    pub key: String,
    pub label: String,
    /// Why it stays, or what it is.
    pub detail: String,
    pub bytes: Option<u64>,
    /// `None` for what has no tier, such as a repair.
    pub tier: Option<Tier>,
    /// The rule it belongs to, to fold the rows of one rule into one line.
    pub group: Option<String>,
    checkable: bool,
    checked: bool,
    /// Always moves with the others, such as an app with its leftovers.
    fixed: bool,
}

impl Row {
    /// `offered` is what undust-core says may go. Even then, nothing of tier 3 or 4 can be
    /// checked.
    pub fn new(key: String, label: String, tier: Option<Tier>, offered: bool) -> Self {
        let checkable = offered && tier.is_none_or(Tier::is_actionable);
        Self {
            key,
            label,
            detail: String::new(),
            bytes: None,
            tier,
            group: None,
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

    pub fn group(mut self, group: impl Into<String>) -> Self {
        self.group = Some(group.into());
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

/// The rows of one rule.
#[derive(Clone, Debug)]
struct Group {
    name: String,
    tier: Option<Tier>,
    rows: Vec<usize>,
    open: bool,
}

/// A line the cursor can be on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    Group(usize),
    Row(usize),
}

#[derive(Clone, Debug)]
pub struct PickList {
    pub title: String,
    /// One line above the list.
    pub note: String,
    pub mode: Mode,
    rows: Vec<Row>,
    groups: Vec<Group>,
    /// Groups and rows in their order, without those of closed groups.
    order: Vec<Entry>,
    pub cursor: usize,
    /// Says why the last key did nothing.
    pub message: Option<String>,
}

/// What a header says about a tier.
pub fn tier_name(tier: Option<Tier>) -> String {
    match tier {
        Some(tier) if tier.is_actionable() => format!("Tier {}  {}", tier.number(), tier.label()),
        Some(tier) => format!("Tier {}  {}, never cleaned", tier.number(), tier.label()),
        None => String::new(),
    }
}

fn tier_key(tier: Option<Tier>) -> u8 {
    tier.map_or(0, Tier::number)
}

impl PickList {
    /// Sorted by tier, the largest rule and the largest row first.
    pub fn new(title: impl Into<String>, mode: Mode, rows: Vec<Row>) -> Self {
        let mut rows = rows;
        let group_bytes = |rows: &[Row], row: &Row| -> u64 {
            match &row.group {
                Some(group) => rows
                    .iter()
                    .filter(|other| other.group.as_ref() == Some(group) && other.tier == row.tier)
                    .filter_map(|other| other.bytes)
                    .sum(),
                None => row.bytes.unwrap_or(0),
            }
        };
        let totals: Vec<u64> = rows.iter().map(|row| group_bytes(&rows, row)).collect();
        let mut indexed: Vec<(u64, Row)> = totals.into_iter().zip(rows.drain(..)).collect();
        indexed.sort_by(|(a_total, a), (b_total, b)| {
            (tier_key(a.tier), std::cmp::Reverse(*a_total), &a.group, std::cmp::Reverse(a.bytes))
                .cmp(&(
                    tier_key(b.tier),
                    std::cmp::Reverse(*b_total),
                    &b.group,
                    std::cmp::Reverse(b.bytes),
                ))
        });
        let rows: Vec<Row> = indexed.into_iter().map(|(_, row)| row).collect();
        let mut groups: Vec<Group> = Vec::new();
        for (i, row) in rows.iter().enumerate() {
            let Some(name) = &row.group else { continue };
            match groups.last_mut() {
                Some(group) if group.name == *name && group.tier == row.tier => group.rows.push(i),
                _ => groups.push(Group {
                    name: name.clone(),
                    tier: row.tier,
                    rows: vec![i],
                    open: false,
                }),
            }
        }
        let mut list = Self {
            title: title.into(),
            note: String::new(),
            mode,
            rows,
            groups,
            order: Vec::new(),
            cursor: 0,
            message: None,
        };
        list.layout();
        list
    }

    pub fn note(mut self, note: impl Into<String>) -> Self {
        self.note = note.into();
        self
    }

    /// Which lines can be seen.
    fn layout(&mut self) {
        let mut order = Vec::new();
        let mut seen = vec![false; self.groups.len()];
        for (i, row) in self.rows.iter().enumerate() {
            match self.groups.iter().position(|g| g.rows.contains(&i)) {
                Some(g) => {
                    if !seen[g] {
                        seen[g] = true;
                        order.push(Entry::Group(g));
                    }
                    if self.groups[g].open {
                        order.push(Entry::Row(i));
                    }
                }
                None if row.group.is_none() => order.push(Entry::Row(i)),
                None => {}
            }
        }
        self.order = order;
        self.cursor = self.cursor.min(self.order.len().saturating_sub(1));
    }

    #[cfg(test)]
    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    pub fn entry(&self) -> Option<Entry> {
        self.order.get(self.cursor).copied()
    }

    /// The row under the cursor, if it is one.
    pub fn current(&self) -> Option<&Row> {
        match self.entry()? {
            Entry::Row(i) => self.rows.get(i),
            Entry::Group(_) => None,
        }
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
        self.cursor = self.cursor.saturating_add(by).min(self.order.len().saturating_sub(1));
        self.message = None;
    }

    /// Shows or hides the paths of the rule under the cursor. `None` opens a closed one and
    /// closes an open one. On a path, closing goes to its rule.
    pub fn fold(&mut self, open: Option<bool>) -> bool {
        self.message = None;
        let group = match self.entry() {
            Some(Entry::Group(g)) => g,
            Some(Entry::Row(i)) if open != Some(true) => {
                let Some(g) = self.groups.iter().position(|g| g.rows.contains(&i)) else {
                    return false;
                };
                g
            }
            _ => return false,
        };
        self.groups[group].open = open.unwrap_or(!self.groups[group].open);
        self.layout();
        if let Some(at) = self.order.iter().position(|e| *e == Entry::Group(group)) {
            self.cursor = at;
        }
        true
    }

    pub fn toggle(&mut self) {
        self.message = None;
        match self.entry() {
            Some(Entry::Group(g)) => {
                let members = self.groups[g].rows.clone();
                let open: Vec<usize> = members
                    .iter()
                    .copied()
                    .filter(|&i| self.rows[i].checkable && !self.rows[i].fixed)
                    .collect();
                if open.is_empty() {
                    self.message = Some(refusal(&self.rows[members[0]]));
                    return;
                }
                let all = open.iter().all(|&i| self.rows[i].checked);
                for i in open {
                    self.rows[i].checked = !all;
                }
            }
            Some(Entry::Row(i)) => {
                let row = &mut self.rows[i];
                if row.fixed {
                    self.message = Some("This always goes together with the rest.".into());
                } else if !row.checkable {
                    self.message = Some(refusal(row));
                } else {
                    row.checked = !row.checked;
                }
            }
            None => {}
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
        let width = usize::from(inner.width);
        let mut lines = Vec::new();
        if !self.note.is_empty() {
            lines.push(Line::from(Span::styled(cut(&self.note, width), look.dim())));
        }
        if self.rows.is_empty() {
            lines.push(Line::from("Nothing found."));
            frame.render_widget(Paragraph::new(lines), inner);
            return;
        }
        // Tier headers and entries together, and where the cursor is among them.
        let mut all = Vec::new();
        let mut cursor_line = 0;
        let mut tier = None;
        for (at, entry) in self.order.iter().enumerate() {
            let entry_tier = match *entry {
                Entry::Group(g) => self.groups[g].tier,
                Entry::Row(i) => self.rows[i].tier,
            };
            if entry_tier.is_some() && tier != Some(entry_tier) {
                tier = Some(entry_tier);
                let style = if entry_tier.is_some_and(Tier::is_actionable) {
                    look.title()
                } else {
                    look.dim()
                };
                let bytes: u64 =
                    self.rows.iter().filter(|r| r.tier == entry_tier).filter_map(|r| r.bytes).sum();
                let text = format!("{}  {}", tier_name(entry_tier), size(bytes));
                all.push(Line::from(Span::styled(cut(&text, width), style)));
            }
            if at == self.cursor {
                cursor_line = all.len();
            }
            let line = match *entry {
                Entry::Group(g) => self.group_line(&self.groups[g], width),
                Entry::Row(i) => self.row_line(&self.rows[i], width),
            };
            let row_style = match *entry {
                Entry::Row(i) if !self.rows[i].checkable => look.dim(),
                Entry::Group(g) if !self.groups[g].rows.iter().any(|&i| self.rows[i].checkable) => {
                    look.dim()
                }
                _ => Style::new(),
            };
            let style = if at == self.cursor { look.cursor() } else { row_style };
            all.push(Line::from(Span::styled(line, style)));
        }
        let room = height.saturating_sub(lines.len() + 1).max(1);
        let first = (cursor_line + 1).saturating_sub(room);
        lines.extend(all.into_iter().skip(first).take(room));
        let status = match &self.message {
            Some(message) => Line::from(Span::styled(cut(message, width), look.warn())),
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

    fn mark(&self, checkable: bool, checked: bool) -> &'static str {
        match (self.mode, checkable, checked) {
            (Mode::One, true, _) => "   ",
            (Mode::One, false, _) => " - ",
            (Mode::Many, false, _) => "[-]",
            (Mode::Many, true, true) => "[x]",
            (Mode::Many, true, false) => "[ ]",
        }
    }

    fn group_line(&self, group: &Group, width: usize) -> String {
        let rows: Vec<&Row> = group.rows.iter().map(|&i| &self.rows[i]).collect();
        let checkable = rows.iter().filter(|row| row.checkable).count();
        let checked = rows.iter().filter(|row| row.is_checked()).count();
        let mark = match (checkable, checked) {
            (0, _) => "[-]",
            (_, 0) => "[ ]",
            (all, some) if some < all => "[~]",
            _ => "[x]",
        };
        let bytes = size(rows.iter().filter_map(|row| row.bytes).sum());
        let arrow = if group.open { "▾" } else { "▸" };
        let count =
            if rows.len() == 1 { "1 item".to_string() } else { format!("{} items", rows.len()) };
        let detail = rows.first().map(|row| row.detail.as_str()).filter(|d| !d.is_empty());
        let mut text = format!("{mark} {bytes:>9}  {arrow} {}  {count}", group.name);
        if let Some(detail) = detail.filter(|_| rows.len() == 1) {
            text.push_str("  ");
            text.push_str(detail);
        }
        cut(&text, width)
    }

    fn row_line(&self, row: &Row, width: usize) -> String {
        let mark = self.mark(row.checkable, row.is_checked());
        let bytes = row.bytes.map_or_else(String::new, size);
        let indent = if row.group.is_some() { "    " } else { "" };
        let mut text = format!("{mark} {bytes:>9}  {indent}{}", row.label);
        if !row.detail.is_empty() {
            text.push_str("  ");
            text.push_str(&row.detail);
        }
        cut(&text, width)
    }
}

/// Why a row cannot be checked, in words.
fn refusal(row: &Row) -> String {
    match row.tier {
        Some(tier) if !tier.is_actionable() => {
            format!("Tier {} is never cleaned. It is shown so you know it is there.", tier.number())
        }
        _ if row.detail.is_empty() => "Undust cannot move this right now.".into(),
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
