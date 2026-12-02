// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! How things read on a terminal: names, times and tables, plainly, for
//! people; `--json` is for programs.

use crate::i18n::{t, tf};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use meshctl_api::{Channel, Node};
use std::collections::HashMap;
use unicode_width::UnicodeWidthStr;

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

/// Rows in columns, each as wide as its widest cell, the first row its
/// heading.
pub fn table(rows: &[Vec<String>]) -> String {
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    let widths: Vec<usize> = (0..columns)
        .map(|c| {
            rows.iter()
                .filter_map(|row| row.get(c))
                .map(|cell| cell.width())
                .max()
                .unwrap_or(0)
        })
        .collect();
    let mut out = String::new();
    for row in rows {
        let mut line = String::new();
        for (c, cell) in row.iter().enumerate() {
            line.push_str(cell);
            if c + 1 < row.len() {
                line.push_str(&" ".repeat(widths[c] - cell.width() + 2));
            }
        }
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_table_lines_up_whatever_its_letters() {
        let rows = vec![
            vec!["name".into(), "hops".into()],
            vec!["Óscar 🚲".into(), "1".into()],
            vec!["Lab".into(), "".into()],
        ];
        assert_eq!(table(&rows), "name      hops\nÓscar 🚲  1\nLab\n");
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
