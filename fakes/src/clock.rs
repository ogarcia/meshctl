// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! A radio's clock, which need not be right: so many seconds off the
//! host's, as one whose battery-backed clock drifted or was set wrong; or
//! none of its own, as a board without one, which knows the time only once
//! a client tells it, and forgets it as it reboots.

use serde_json::Value;

/// A radio's clock.
#[derive(Debug, Clone, Default)]
pub struct Clock {
    /// So many seconds off the host's, kept across reboots, as a clock
    /// with a battery keeps it; none, the board has no clock of its own.
    kept: Option<i64>,
    /// So many seconds off, as a client last told it, and when, by the
    /// host's clock: on a board with no clock of its own, until it reboots.
    told: Option<(i64, u32)>,
    /// Where a board with no clock of its own starts counting as it boots:
    /// a date of its firmware's, as MeshCore's; none, it knows no time at
    /// all, as Meshtastic's.
    boots_at: Option<u32>,
    /// Where it started counting as it last rebooted, instead, as MeshCore's
    /// firmware has it on its contacts: from the newest of them.
    rebooted_at: Option<u32>,
}

impl Clock {
    /// A clock so many seconds off the host's, or none of its own; one
    /// with none starting as it boots at `boots_at`, if its firmware does.
    pub fn new(offset: Option<i64>, boots_at: Option<u32>) -> Self {
        Self {
            kept: offset,
            told: None,
            boots_at,
            rebooted_at: None,
        }
    }

    /// Has it be so many seconds off the host's, or have none of its own,
    /// as on another board: what a client told it, gone. Nothing if it is
    /// so already, as a form that gives every field again has it.
    pub fn set(&mut self, offset: Option<i64>) {
        if offset == self.kept {
            return;
        }
        self.kept = offset;
        self.told = None;
        self.rebooted_at = None;
    }

    /// How it was set, for the radio's state: so many seconds off the
    /// host's, by its clock of its own, as a client may have moved it; none,
    /// no clock of its own.
    pub fn kept(&self) -> Option<i64> {
        self.kept
    }

    /// The time now by it, in seconds since the epoch; none if it knows
    /// none.
    pub fn now(&self) -> Option<u32> {
        self.at(crate::now())
    }

    /// What it reads, or read, when the host's clock reads `host`.
    pub fn at(&self, host: u32) -> Option<u32> {
        self.at_since(host, crate::began())
    }

    fn at_since(&self, host: u32, began: u32) -> Option<u32> {
        match self.offset_since(began) {
            Some(offset) => u32::try_from(i64::from(host) + offset).ok(),
            None => self
                .rebooted_at
                .or(self.boots_at)
                .map(|boots| boots.saturating_add(host.saturating_sub(began))),
        }
    }

    /// How many seconds off the host's it is now; none if it counts from
    /// its boot, or knows no time.
    pub fn offset(&self) -> Option<i64> {
        self.offset_since(crate::began())
    }

    fn offset_since(&self, began: u32) -> Option<i64> {
        match (self.kept, self.told) {
            // A clock of its own keeps what it was told.
            (Some(kept), _) => Some(kept),
            // Without one, what it was told, until it reboots.
            (None, Some((told, at))) if at >= began => Some(told),
            (None, _) => None,
        }
    }

    /// Whether it knows the time: a clock of its own, or told since it
    /// booted.
    pub fn known(&self) -> bool {
        self.offset().is_some()
    }

    /// Set by a client to `secs`: by its clock of its own, or, without
    /// one, until it reboots.
    pub fn tell(&mut self, secs: u32) {
        let host = crate::now();
        let offset = i64::from(secs) - i64::from(host);
        if self.kept.is_some() {
            self.kept = Some(offset);
        }
        self.told = Some((offset, host));
    }

    /// Reboots reading `secs`, as its firmware sets it as it starts, when
    /// it does, the host's clock reading `host` by then: a clock of its own
    /// moved to it, back too; one with none counting from it, not from its
    /// firmware's date.
    pub fn reboot_at(&mut self, secs: u32, host: u32) {
        match self.kept {
            Some(_) => self.kept = Some(i64::from(secs) - i64::from(host)),
            None => self.rebooted_at = Some(secs),
        }
    }

    /// When a client last told it the time, by the host's clock, if since
    /// it booted.
    pub fn told_at(&self) -> Option<u32> {
        self.told
            .map(|(_, at)| at)
            .filter(|at| *at >= crate::began())
    }

    /// Its part of the radio's state: `clock`, as it was set; `time`, by
    /// it now, none if it knows none; `clock_offset`, how far off the host's
    /// now, none if it counts from its boot or knows no time.
    pub fn state(&self) -> [(&'static str, Value); 3] {
        [
            ("clock", self.kept.into()),
            ("time", self.now().into()),
            ("clock_offset", self.offset().into()),
        ]
    }
}

/// The radio's state field that sets its clock, as `radio_schema` lists
/// them, as it starts unless told.
pub fn field(default: Option<i64>) -> Value {
    serde_json::json!({
        "key": "clock", "label": "Clock, so far off the host's", "type": "string",
        "default": default, "secret": false, "repeated": false,
        "help": "seconds, or so long, behind with a minus: -7200, -2h, +3d; empty or null, a board with no clock of its own, which knows the time only once a client sets it, and forgets it as it reboots"
    })
}

/// How far off the host's a clock is given: seconds, ahead, or behind with
/// a minus, as `-7200`; or so long, as `-2h`, `+3d` or `90m`; or `null`,
/// `none` or `unset`, no clock of its own.
pub fn offset(given: &Value) -> Result<Option<i64>, String> {
    const WRONG: &str = "clock: seconds off the host's, as -7200 or -2h, or null for none";
    // Further off than a century would leave the epoch's seconds.
    const LIMIT: i64 = 100 * 365 * 86_400;
    let offset = match given {
        Value::Null => return Ok(None),
        Value::Number(number) => number.as_i64().ok_or(WRONG)?,
        Value::String(text) => {
            let text = text.trim();
            if matches!(text, "" | "null" | "none" | "unset") {
                return Ok(None);
            }
            let (sign, magnitude) = match text.strip_prefix('-') {
                Some(rest) => (-1, rest),
                None => (1, text.strip_prefix('+').unwrap_or(text)),
            };
            let span = crate::stories::duration(magnitude).map_err(|_| WRONG)?;
            sign * i64::try_from(span.as_secs()).map_err(|_| WRONG)?
        }
        _ => return Err(WRONG.into()),
    };
    if offset.abs() > LIMIT {
        return Err(WRONG.into());
    }
    Ok(Some(offset))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_offset_is_given_in_seconds_or_so_long() {
        assert_eq!(offset(&json!(-7200)), Ok(Some(-7200)));
        assert_eq!(offset(&json!("-2h")), Ok(Some(-7200)));
        assert_eq!(offset(&json!("+3d")), Ok(Some(259_200)));
        assert_eq!(offset(&json!("90m")), Ok(Some(5400)));
        assert_eq!(offset(&json!("-30")), Ok(Some(-30)));
        assert_eq!(offset(&json!(null)), Ok(None));
        assert_eq!(offset(&json!("unset")), Ok(None));
        assert!(offset(&json!("later")).is_err());
        assert!(offset(&json!(true)).is_err());
        assert!(offset(&json!("-200y")).is_err());
    }

    #[test]
    fn a_clock_of_its_own_is_off_and_keeps_what_it_is_told() {
        let mut clock = Clock::new(Some(-3600), None);
        assert_eq!(clock.at_since(10_000, 9_000), Some(6_400));
        clock.tell(crate::now() + 60);
        // Kept as it reboots, whenever.
        assert_eq!(clock.offset_since(u32::MAX), Some(60));
    }

    #[test]
    fn without_a_clock_it_knows_no_time_until_told_and_until_it_reboots() {
        let mut clock = Clock::new(None, None);
        assert_eq!(clock.at_since(10_000, 9_000), None);
        let host = crate::now();
        clock.tell(host - 120);
        assert_eq!(clock.offset_since(host), Some(-120));
        // Rebooted since it was told.
        assert_eq!(clock.offset_since(host + 1), None);
        assert_eq!(clock.at_since(host + 10, host + 1), None);
    }

    #[test]
    fn without_a_clock_meshcores_counts_from_its_firmwares_date() {
        let clock = Clock::new(None, Some(1_715_770_351));
        assert_eq!(clock.at_since(10_100, 10_000), Some(1_715_770_451));
    }

    #[test]
    fn rebooted_by_its_contacts_meshcores_starts_from_the_newest() {
        // With none of its own, it counts from it, not from its date.
        let mut clock = Clock::new(None, Some(1_715_770_351));
        clock.reboot_at(1_790_000_001, 10_000);
        assert_eq!(clock.at_since(10_100, 10_000), Some(1_790_000_101));
        // With one, it is moved to it, back too.
        let mut clock = Clock::new(Some(0), Some(1_715_770_351));
        clock.reboot_at(1_790_000_001, 1_790_003_601);
        assert_eq!(clock.offset_since(0), Some(-3600));
        // Set again, it forgets it.
        let mut clock = Clock::new(None, Some(1_715_770_351));
        clock.reboot_at(1_790_000_001, 10_000);
        clock.set(Some(0));
        clock.set(None);
        assert_eq!(clock.at_since(10_100, 10_000), Some(1_715_770_451));
    }

    #[test]
    fn set_again_it_forgets_what_it_was_told() {
        let mut clock = Clock::new(None, None);
        clock.tell(crate::now());
        clock.set(Some(-60));
        assert_eq!(clock.offset_since(0), Some(-60));
        clock.set(None);
        assert_eq!(clock.offset_since(0), None);
    }
}
