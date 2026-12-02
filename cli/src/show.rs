// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! How things read on a terminal: names, times and tables, in colour, for
//! people; `--json` is for programs. The colour is left out where the
//! output is no terminal, or `NO_COLOR` says so (anstream).

use crate::i18n::{t, tf};
use anstyle::{AnsiColor, Style};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use meshctl_api::{Channel, Node};
use std::collections::HashMap;
use unicode_width::UnicodeWidthStr;

/// What each kind of thing is shown in.
pub mod style {
    use anstyle::{AnsiColor, Style};

    pub const PLAIN: Style = Style::new();
    pub const HEADING: Style = Style::new().bold().underline();
    pub const DIM: Style = Style::new().dimmed();
    pub const RADIO: Style = Style::new().bold();
    pub const CHANNEL: Style = AnsiColor::Cyan.on_default().bold();
    pub const ME: Style = AnsiColor::Green.on_default().bold();
    pub const GOOD: Style = AnsiColor::Green.on_default();
    pub const WAITING: Style = AnsiColor::Yellow.on_default();
    pub const BAD: Style = AnsiColor::Red.on_default();
    pub const UNREAD: Style = AnsiColor::Yellow.on_default().bold();
    pub const MARK: Style = AnsiColor::Yellow.on_default();
}

/// Text in a style, as a terminal shows it.
pub fn paint(text: &str, style: Style) -> String {
    if text.is_empty() || style == Style::new() {
        return text.to_owned();
    }
    format!("{style}{text}{style:#}")
}

/// What a node's name is shown in, the same for it every time, as the
/// panel tells senders apart: not green or red, which say how a message
/// went, nor cyan, which is a channel.
pub fn node_style(num: u32) -> Style {
    const COLOURS: [AnsiColor; 5] = [
        AnsiColor::Blue,
        AnsiColor::Magenta,
        AnsiColor::Yellow,
        AnsiColor::BrightBlue,
        AnsiColor::BrightMagenta,
    ];
    COLOURS[num as usize % COLOURS.len()].on_default().bold()
}

/// A table's cell: its text, and what it is shown in.
pub struct Cell {
    pub text: String,
    pub style: Style,
}

impl Cell {
    pub fn new(text: impl Into<String>, style: Style) -> Self {
        Self {
            text: text.into(),
            style,
        }
    }
}

impl From<String> for Cell {
    fn from(text: String) -> Self {
        Self::new(text, Style::new())
    }
}

/// The nodes a radio knows, by number, to name them.
pub struct Names {
    nodes: HashMap<u32, Node>,
    channels: HashMap<u32, String>,
}

impl Names {
    pub fn new(nodes: Vec<Node>, channels: &[Channel]) -> Self {
        Self {
            nodes: nodes.into_iter().map(|n| (n.num, n)).collect(),
            channels: channels.iter().map(|c| (c.index, c.name.clone())).collect(),
        }
    }

    /// A node heard again, or changed.
    pub fn learn(&mut self, node: Node) {
        self.nodes.insert(node.num, node);
    }

    /// A node, by its long name, else its short one, else its id.
    pub fn node(&self, num: u32) -> String {
        self.nodes
            .get(&num)
            .and_then(|n| n.long_name.clone().or_else(|| n.short_name.clone()))
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| format!("!{num:08x}"))
    }

    /// A channel, by its slot and its name.
    pub fn channel(&self, slot: u32) -> String {
        match self.channels.get(&slot).filter(|name| !name.is_empty()) {
            Some(name) => format!("{slot}: {name}"),
            None => tf("show.channel", &[("slot", &slot.to_string())]),
        }
    }
}

/// How long ago something was, shortly: `now`, `5m`, `3h`, `2d`.
pub fn ago(seconds_since_epoch: i64, now: i64) -> String {
    let gone = (now - seconds_since_epoch).max(0);
    match gone {
        0..60 => t("show.now"),
        60..3_600 => format!("{}m", gone / 60),
        3_600..86_400 => format!("{}h", gone / 3_600),
        _ => format!("{}d", gone / 86_400),
    }
}

/// Now, in seconds since the epoch.
pub fn now() -> i64 {
    Timestamp::now().as_second()
}

/// When something was, by this machine's clock: the time alone if today,
/// the day too otherwise.
pub fn when(seconds_since_epoch: i64) -> String {
    when_in(seconds_since_epoch, now(), &TimeZone::system())
}

fn when_in(at: i64, now: i64, zone: &TimeZone) -> String {
    let Ok(at) = Timestamp::from_second(at) else {
        return String::new();
    };
    let at = zone.to_datetime(at);
    let today = Timestamp::from_second(now)
        .map(|n| zone.to_datetime(n).date())
        .ok();
    if Some(at.date()) == today {
        at.strftime("%H:%M").to_string()
    } else {
        at.strftime("%Y-%m-%d %H:%M").to_string()
    }
}

/// Its heading, and rows in columns under it, each as wide as its widest
/// cell, as the letters take on a terminal.
pub fn table(heading: &[String], rows: &[Vec<Cell>]) -> String {
    let widths: Vec<usize> = (0..heading.len())
        .map(|c| {
            rows.iter()
                .filter_map(|row| row.get(c))
                .map(|cell| cell.text.width())
                .chain([heading[c].width()])
                .max()
                .unwrap_or(0)
        })
        .collect();
    let heading: Vec<Cell> = heading
        .iter()
        .map(|h| Cell::new(h.clone(), style::HEADING))
        .collect();
    let mut out = String::new();
    for row in std::iter::once(&heading).chain(rows) {
        // The last cells with nothing in them, left out, as no spaces.
        let used = row
            .iter()
            .rposition(|cell| !cell.text.is_empty())
            .map_or(0, |last| last + 1);
        for (c, cell) in row[..used].iter().enumerate() {
            out.push_str(&paint(&cell.text, cell.style));
            if c + 1 < used {
                out.push_str(&" ".repeat(widths[c] - cell.text.width() + 2));
            }
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a terminal would show, its colours aside.
    fn plain(text: &str) -> String {
        let mut out = String::new();
        let mut chars = text.chars();
        while let Some(c) = chars.next() {
            if c == '\x1b' {
                chars.by_ref().find(|c| *c == 'm');
            } else {
                out.push(c);
            }
        }
        out
    }

    #[test]
    fn a_table_lines_up_whatever_its_letters_and_colours() {
        let heading = ["name".to_owned(), "hops".to_owned()];
        let rows = vec![
            vec![Cell::new("Óscar 🚲", node_style(1)), "1".to_owned().into()],
            vec![Cell::new("Lab", style::DIM), String::new().into()],
        ];
        let shown = table(&heading, &rows);
        assert_eq!(plain(&shown), "name      hops\nÓscar 🚲  1\nLab\n");
        assert!(shown.contains('\x1b'));
    }

    #[test]
    fn times_read_shortly() {
        assert_eq!(ago(1_000, 1_030), t("show.now"));
        assert_eq!(ago(1_000, 1_000 + 5 * 60), "5m");
        assert_eq!(ago(0, 2 * 86_400 + 5), "2d");
        let zone = TimeZone::UTC;
        let noon = 1_764_590_400; // 2025-12-01 12:00 UTC
        assert_eq!(when_in(noon, noon + 60, &zone), "12:00");
        assert_eq!(when_in(noon, noon + 86_400, &zone), "2025-12-01 12:00");
    }
}
