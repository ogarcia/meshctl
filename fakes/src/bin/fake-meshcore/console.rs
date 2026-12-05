// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! The radio's own console, RUN_CLI_COMMAND, as firmware 1.19's companion
//! answers it (MyMesh::handleCommand, CommonRadioPrefs, CommonGpsPrefs):
//! the same lines, checked as it checks them, its answers word for word.
//! What it changes is what the protocol's own commands change.

use crate::radio::{GPS_AT, Radio};

/// Where the firmware says a BLE name starts, if none is set.
const BLE_NAME_PREFIX: &str = "MeshCore-";

/// The answer to a line, as the firmware writes it: `xx|` before it, if the
/// line came so, said back. "Unknown command" if it knows none.
pub fn answer(radio: &mut Radio, line: &str) -> String {
    let line = line.trim_start_matches(' ');
    // An optional prefix, as a client may tag its lines, said back.
    let (prefix, command) = match line.as_bytes() {
        [_, _, b'|', _, _, ..] if line.is_char_boundary(3) => line.split_at(3),
        _ => ("", line),
    };
    let said = radio_prefs(radio, command)
        .or_else(|| gps(radio, command))
        .or_else(|| board(radio, command))
        .or_else(|| own(radio, command))
        .or_else(|| ui(&mut radio.ui, command))
        .unwrap_or_else(|| "Unknown command".to_owned());
    format!("{prefix}{said}")
}

/// Its screen's settings, as a companion built with a display keeps them
/// (`ui.*`), with a Heltec V4's defaults.
#[derive(Debug, Clone)]
pub struct Ui {
    pub show_clock: i64,
    pub auto_off_delay: i64,
    pub backlight_delay: i64,
    pub backlight_on_keys: i64,
    pub backlight_on_msgs: i64,
    pub auto_off_blank: i64,
    pub auto_off_keep_msgs: i64,
    pub max_partial: i64,
    pub nd_name: i64,
    pub gps_once: bool,
}

impl Default for Ui {
    fn default() -> Self {
        Self {
            show_clock: 0,
            auto_off_delay: 15,
            backlight_delay: 5,
            backlight_on_keys: 1,
            backlight_on_msgs: 0,
            auto_off_blank: 0,
            auto_off_keep_msgs: 1,
            max_partial: 0,
            nd_name: 1,
            gps_once: false,
        }
    }
}

/// A count of seconds as the firmware's `formatDuration` writes it: one
/// unit, rounded down.
fn duration(seconds: u64) -> String {
    match seconds {
        0..60 => format!("{seconds}s"),
        60..3600 => format!("{}m", seconds / 60),
        _ => format!("{}h", seconds / 3600),
    }
}

/// A duration as the firmware's `parseDuration` reads it: `<n>[s|m|h|d]`,
/// seconds by default, nothing after it.
fn parse_duration(text: &str) -> Option<u64> {
    let digits = text
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(text.len());
    let value: u64 = if digits == 0 {
        0
    } else {
        text[..digits].parse().ok()?
    };
    let (mult, rest) = match &text[digits..] {
        "" => (1, ""),
        rest => match rest.as_bytes()[0] {
            b's' => (1, &rest[1..]),
            b'm' => (60, &rest[1..]),
            b'h' => (3600, &rest[1..]),
            b'd' => (86_400, &rest[1..]),
            _ => return None,
        },
    };
    (!text.is_empty() && rest.is_empty()).then(|| value * mult)
}

/// The Heltec V4's own lines (HeltecV4Board::handleCommand), its FEM's RX
/// gain, and the companion's ADC multiplier, which its board takes.
fn board(radio: &mut Radio, command: &str) -> Option<String> {
    let said = match command {
        "get radio.fem.rxgain" => format!("> {}", if radio.fem_rx_gain { "on" } else { "off" }),
        "get adc.multiplier" => format!("> {:.3}", radio.adc_multiplier),
        _ => {
            if let Some(state) = command.strip_prefix("set radio.fem.rxgain ") {
                return Some(if state.starts_with("on") {
                    radio.fem_rx_gain = true;
                    "OK - LoRa FEM RX gain on".to_owned()
                } else if state.starts_with("off") {
                    radio.fem_rx_gain = false;
                    "OK - LoRa FEM RX gain off".to_owned()
                } else {
                    "Error: state must be on or off".to_owned()
                });
            }
            if let Some(given) = command.strip_prefix("set adc.multiplier ") {
                let mult = atof(given);
                return Some(if !(0.0..=10.0).contains(&mult) {
                    "Error, must be from 0 to 10".to_owned()
                } else if mult == 0.0 {
                    radio.adc_multiplier = crate::radio::ADC_MULTIPLIER;
                    "OK - using default board multiplier".to_owned()
                } else {
                    radio.adc_multiplier = mult;
                    format!("OK - multiplier set to {mult:.3}")
                });
            }
            return None;
        }
    };
    Some(said)
}

/// Its screen's lines, as the companion answers them, built with a display.
fn ui(ui: &mut Ui, command: &str) -> Option<String> {
    // The firmware compares only so many bytes: what comes after the name,
    // spaces and all, is the value, read by `atoi`.
    let set = |name: &str| {
        command
            .strip_prefix("set ui.")
            .and_then(|r| r.strip_prefix(name))
    };
    let get = |name: &str| {
        command
            .strip_prefix("get ui.")
            .is_some_and(|r| r.starts_with(name))
    };
    let backlight = |delay: i64| match delay {
        0.. => format!("{delay} seconds"),
        -1 => "always on (-1)".to_owned(),
        _ => "disabled (<-1)".to_owned(),
    };
    let fields: [(&str, &mut i64); 8] = [
        ("show_clock", &mut ui.show_clock),
        ("backlight_on_keys", &mut ui.backlight_on_keys),
        ("backlight_on_msgs", &mut ui.backlight_on_msgs),
        ("auto_off_blank", &mut ui.auto_off_blank),
        ("auto_off_keep_msgs", &mut ui.auto_off_keep_msgs),
        ("max_partial", &mut ui.max_partial),
        ("nd_name", &mut ui.nd_name),
        ("auto_off_delay", &mut ui.auto_off_delay),
    ];
    for (name, value) in fields {
        let delay = name == "auto_off_delay";
        if let Some(given) = set(name) {
            *value = atoi(given);
            return Some(match name {
                "auto_off_delay" => format!("> now {value} seconds"),
                "max_partial" => format!("> now {value} (applied at next screen wakeup)"),
                "nd_name" => format!("> ui.nd_name is now {value}"),
                _ => format!("> now {value}"),
            });
        }
        if get(name) {
            return Some(if delay {
                format!("> {value} seconds")
            } else {
                format!("> {value}")
            });
        }
    }
    if let Some(given) = set("backlight_delay") {
        ui.backlight_delay = atoi(given);
        return Some(format!("> now {}", backlight(ui.backlight_delay)));
    }
    if get("backlight_delay") {
        return Some(format!("> {}", backlight(ui.backlight_delay)));
    }
    if let Some(given) = set("gps_action") {
        let given = given.trim_start_matches(' ');
        ui.gps_once =
            given.starts_with("once") || given.starts_with("trigger") || given.starts_with('1');
    } else if !get("gps_action") {
        return None;
    }
    let action = if ui.gps_once { "once" } else { "toggle" };
    Some(if command.starts_with("set") {
        format!("> now {action}")
    } else {
        format!("> {action}")
    })
}

/// A float as the firmware's `StrHelper::ftoa` writes it: seven decimals,
/// worked out from its bits, the zeros at the end left out but one.
pub fn ftoa(f: f32) -> String {
    if f == 0.0 {
        return "0.0".to_owned();
    }
    let bits = f.to_bits();
    let exp2 = i32::from(((bits >> 23) & 0xff) as u8) - 127;
    let mantissa = i64::from((bits & 0x00ff_ffff) | 0x0080_0000);
    if !(-23..31).contains(&exp2) {
        return "0".to_owned();
    }
    let (int_part, mut frac_part) = if exp2 >= 23 {
        (mantissa << (exp2 - 23), 0)
    } else if exp2 >= 0 {
        (
            mantissa >> (23 - exp2),
            (mantissa << (exp2 + 1)) & 0x00ff_ffff,
        )
    } else {
        (0, (mantissa & 0x00ff_ffff) >> -(exp2 + 1))
    };
    let mut out = String::new();
    if f.is_sign_negative() {
        out.push('-');
    }
    out.push_str(&int_part.to_string());
    out.push('.');
    if frac_part == 0 {
        out.push('0');
        return out;
    }
    let mut digits = String::new();
    for _ in 0..7 {
        frac_part = (frac_part << 3) + (frac_part << 1);
        digits.push(char::from(
            b'0' + u8::try_from(frac_part >> 24).unwrap_or(0),
        ));
        frac_part &= 0x00ff_ffff;
    }
    let kept = digits.trim_end_matches('0');
    out.push_str(if kept.is_empty() { "0" } else { kept });
    out
}

/// A float as `StrHelper::ftoa3` writes it: three decimals at most, the
/// zeros at the end left out, and the point with them.
fn ftoa3(f: f32) -> String {
    #[allow(clippy::cast_possible_truncation)]
    let v = (f * 1000.0 + if f >= 0.0 { 0.5 } else { -0.5 }) as i32;
    let text = format!("{}.{:03}", v / 1000, (v % 1000).abs());
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// A number as C's `atoi` reads it: what digits start it, 0 if none.
fn atoi(text: &str) -> i64 {
    let text = text.trim_start();
    let (sign, digits) = match text.as_bytes().first() {
        Some(b'-') => (-1, &text[1..]),
        Some(b'+') => (1, &text[1..]),
        _ => (1, text),
    };
    let end = digits
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(digits.len());
    sign * digits[..end].parse::<i64>().unwrap_or(0)
}

/// A number as C's `atof` reads it: what starts it as one, 0 if none.
fn atof(text: &str) -> f32 {
    let text = text.trim_start();
    let end = text
        .char_indices()
        .take_while(|&(at, c)| {
            c.is_ascii_digit() || c == '.' || ((c == '-' || c == '+') && at == 0)
        })
        .last()
        .map_or(0, |(at, c)| at + c.len_utf8());
    text[..end].parse().unwrap_or(0.0)
}

/// Whether a text starts as a number does, as the firmware checks before
/// it reads one: a digit or a point, after a sign if any.
fn looks_like_a_number(text: &str) -> bool {
    let text = text.trim_start();
    let text = text.strip_prefix(['+', '-']).unwrap_or(text);
    text.starts_with(|c: char| c.is_ascii_digit() || c == '.')
}

/// Whether a name is one the firmware takes: none of `[]\:,?*`.
fn valid_name(name: &str) -> bool {
    !name.contains(['[', ']', '\\', ':', ',', '?', '*'])
}

/// Up to so many bytes of a text, as the firmware's buffers keep it.
fn cut(text: &str, bytes: usize) -> String {
    let mut end = text.len().min(bytes);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_owned()
}

/// Its radio's settings, as CommonRadioPrefs answers them.
fn radio_prefs(radio: &mut Radio, command: &str) -> Option<String> {
    #[allow(clippy::cast_precision_loss)]
    let mhz = radio.frequency as f32 / 1000.0;
    #[allow(clippy::cast_precision_loss)]
    let af = radio.tuning.1 as f32 / 1000.0;
    #[allow(clippy::cast_precision_loss)]
    let rx_delay = radio.tuning.0 as f32 / 1000.0;
    let said = match command {
        "get radio" => {
            #[allow(clippy::cast_precision_loss)]
            let bw = radio.bandwidth as f32 / 1000.0;
            format!(
                "> {},{},{},{}",
                ftoa(mhz),
                ftoa3(bw),
                radio.spreading_factor,
                radio.coding_rate
            )
        }
        "get freq" => format!("> {}", ftoa(mhz)),
        "get af" => format!("> {}", ftoa(af)),
        "get dutycycle" => {
            let dc = 100.0 / (af + 1.0);
            #[allow(clippy::cast_possible_truncation)]
            let (whole, tenth) = (dc as i32, ((dc - dc.trunc()) * 10.0 + 0.5) as i32);
            format!("> {whole}.{tenth}%")
        }
        "get int.thresh" => format!("> {}", radio.int_thresh),
        "get cad" => format!("> {}", if radio.cad { "on" } else { "off" }),
        "get radio.rxgain" => format!("> {}", if radio.rx_gain { "on" } else { "off" }),
        "get tx" => format!("> {}", radio.tx_power),
        "get rxdelay" => format!("> {}", ftoa(rx_delay)),
        "get agc.reset.interval" => format!("> {}", u32::from(radio.agc_reset) * 4),
        "get path.hash.mode" => format!("> {}", radio.path_hash_mode),
        "get multi.acks" => format!("> {}", radio.multi_acks),
        "get txdelay" => format!("> {}", ftoa(radio.tx_delay)),
        "get direct.txdelay" => format!("> {}", ftoa(radio.direct_tx_delay)),
        _ => return set_radio_prefs(radio, command),
    };
    Some(said)
}

/// Its radio's settings set, as CommonRadioPrefs sets them.
fn set_radio_prefs(radio: &mut Radio, command: &str) -> Option<String> {
    let thousandths = |f: f32| {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let n = (f * 1000.0).round() as u32;
        n
    };
    if let Some(given) = command.strip_prefix("set radio ") {
        let parts: Vec<&str> = given.split(',').map(str::trim).collect();
        let part = |at: usize| parts.get(at).copied().unwrap_or("");
        let (freq, bw) = (atof(part(0)), atof(part(1)));
        let (sf, cr) = (atoi(part(2)), atoi(part(3)));
        let ok = (150.0..=2500.0).contains(&freq)
            && (5..=12).contains(&sf)
            && (5..=8).contains(&cr)
            && (7.0..=500.0).contains(&bw);
        if !ok {
            return Some("Error, invalid radio params".into());
        }
        radio.frequency = thousandths(freq);
        radio.bandwidth = thousandths(bw);
        radio.spreading_factor = u8::try_from(sf).unwrap_or(radio.spreading_factor);
        radio.coding_rate = u8::try_from(cr).unwrap_or(radio.coding_rate);
        meshctl_fakes::say!("console: radio {freq} MHz, {bw} kHz, SF{sf}, CR{cr}");
        return Some("OK - reboot to apply".into());
    }
    if let Some(given) = command.strip_prefix("set af ") {
        let af = atof(given);
        if !looks_like_a_number(given) || !(0.0..=9.0).contains(&af) {
            return Some("ERROR: af must be 0-9".into());
        }
        radio.tuning.1 = thousandths(af);
        return Some("OK".into());
    }
    if let Some(given) = command.strip_prefix("set dutycycle ") {
        let dc = atof(given);
        if !looks_like_a_number(given) || !(1.0..=100.0).contains(&dc) {
            return Some("ERROR: dutycycle must be 1-100".into());
        }
        radio.tuning.1 = thousandths(100.0 / dc - 1.0);
        #[allow(clippy::cast_precision_loss)]
        let actual = 100.0 / (radio.tuning.1 as f32 / 1000.0 + 1.0);
        #[allow(clippy::cast_possible_truncation)]
        let (whole, tenth) = (
            actual as i32,
            ((actual - actual.trunc()) * 10.0 + 0.5) as i32,
        );
        return Some(format!("OK - {whole}.{tenth}%"));
    }
    if let Some(given) = command.strip_prefix("set int.thresh ") {
        // As a byte, what the firmware keeps.
        radio.int_thresh = (atoi(given) & 0xff) as u8;
        return Some("OK".into());
    }
    if let Some(given) = command.strip_prefix("set cad ") {
        radio.cad = given.starts_with("on");
        return Some("OK".into());
    }
    if let Some(given) = command.strip_prefix("set radio.rxgain ") {
        radio.rx_gain = given.starts_with("on");
        return Some("OK".into());
    }
    if let Some(given) = command.strip_prefix("set tx ") {
        // As a signed byte, unchecked, as the firmware takes it.
        radio.tx_power = (atoi(given) & 0xff) as u8 as i8;
        return Some("OK".into());
    }
    if let Some(given) = command.strip_prefix("set rxdelay ") {
        let delay = atof(given);
        if !(0.0..=20.0).contains(&delay) {
            return Some("Error, must be 0-20".into());
        }
        radio.tuning.0 = thousandths(delay);
        return Some("OK".into());
    }
    if let Some(given) = command.strip_prefix("set agc.reset.interval ") {
        let secs = atoi(given).clamp(0, 255 * 4);
        radio.agc_reset = u8::try_from(secs / 4).unwrap_or(u8::MAX);
        return Some(format!(
            "OK - interval rounded to {}",
            u32::from(radio.agc_reset) * 4
        ));
    }
    if let Some(given) = command.strip_prefix("set path.hash.mode ") {
        let mode = (atoi(given) & 0xff) as u8;
        if mode >= 3 {
            return Some("Error, must be 0,1, or 2".into());
        }
        radio.path_hash_mode = mode;
        return Some("OK".into());
    }
    if let Some(given) = command.strip_prefix("set multi.acks ") {
        radio.multi_acks = (atoi(given) & 0xff) as u8;
        return Some("OK".into());
    }
    for (key, delay) in [
        ("set txdelay ", &mut radio.tx_delay),
        ("set direct.txdelay ", &mut radio.direct_tx_delay),
    ] {
        if let Some(given) = command.strip_prefix(key) {
            let f = atof(given);
            if !(0.0..=2.0).contains(&f) {
                return Some("Error, must be 0-2".into());
            }
            *delay = f;
            return Some("OK".into());
        }
    }
    None
}

/// Its GPS, as CommonGpsPrefs answers: on, it says it is at the Tower of
/// Hercules, with a fix; as the protocol's own `gps` variable turns it.
fn gps(radio: &mut Radio, command: &str) -> Option<String> {
    let mode = if radio.gps_period == 0 {
        "continuous".to_owned()
    } else {
        format!("periodic ({}s)", radio.gps_period)
    };
    let said = match command {
        "gps" if radio.told.is_some() => format!("> on, active, 9 sats 1s ago, {mode}"),
        "gps" => format!("> off, {mode}"),
        "gps fix" if radio.told.is_some() => format!(
            "> Fix (9 sat): {:.6}, {:.6}",
            f64::from(radio.lat) / 1e6,
            f64::from(radio.lon) / 1e6
        ),
        "gps fix" => "> No fix".to_owned(),
        "gps period" if radio.gps_period == 0 => "> 0 (continuous)".to_owned(),
        "gps period" => format!("> {}", radio.gps_period),
        "gps firstfix" if radio.gps_first_fix == 0 => "> 0 (no limit)".to_owned(),
        "gps firstfix" => format!("> {}", radio.gps_first_fix),
        // Its first fix 32 seconds after it was turned on, every fix since.
        "gps fix_stats" if radio.gps_fixes == 0 => "> ttf:-/- ok:0 miss:0".to_owned(),
        "gps fix_stats" => format!("> ttf:{0}/{0} ok:{1} miss:0", duration(32), radio.gps_fixes),
        "gps diag" if radio.told.is_some() => format!(
            "> req:1 en:1 ub:{} ua:12 ok:{} bad:0 na:12 sat:9 fix:1 fa:850 bc:1 sc:0 fm:3",
            radio.gps_fixes * 412,
            radio.gps_fixes * 6
        ),
        "gps diag" => {
            "> req:0 en:0 ub:0 ua:never ok:0 bad:0 na:never sat:0 fix:0 fa:never bc:0 sc:0 fm:0"
                .to_owned()
        }
        _ if command.starts_with("gps once") => {
            let state = if radio.told.is_some() {
                "gps already on"
            } else {
                gps_on(radio, true);
                "turning on and acquiring"
            };
            format!("OK - {state}")
        }
        _ if command.starts_with("gps sync") => "OK".to_owned(),
        // Its period set turns it on, as the firmware does.
        _ if command.starts_with("gps period ") => match parse_duration(&command[11..]) {
            Some(seconds) => {
                radio.gps_period = u32::try_from(seconds).unwrap_or(u32::MAX);
                gps_on(radio, true);
                "OK".to_owned()
            }
            None => "Error, invalid gps period".to_owned(),
        },
        _ if command.starts_with("gps firstfix ") => match parse_duration(&command[13..]) {
            Some(seconds) if seconds <= 86_400 => {
                radio.gps_first_fix = u32::try_from(seconds).unwrap_or(0);
                "OK".to_owned()
            }
            _ => "Error, invalid first fix timeout".to_owned(),
        },
        _ if command.starts_with("gps on") => {
            gps_on(radio, true);
            "OK".to_owned()
        }
        _ if command.starts_with("gps off") => {
            gps_on(radio, false);
            "OK".to_owned()
        }
        _ => return None,
    };
    Some(said)
}

/// Turns its GPS on or off, as SET_CUSTOM_VAR `gps` does: on, it is where
/// the GPS says, what it was told kept for when it is off again.
pub fn gps_on(radio: &mut Radio, on: bool) {
    if on {
        if radio.told.is_none() {
            radio.told = Some((radio.lat, radio.lon));
            (radio.lat, radio.lon) = GPS_AT;
        }
        radio.gps_fixes = radio.gps_fixes.max(1);
        meshctl_fakes::say!("GPS on: at {}, {}", radio.lat, radio.lon);
    } else {
        if let Some(told) = radio.told.take() {
            (radio.lat, radio.lon) = told;
        }
        meshctl_fakes::say!("GPS off: at {}, {}", radio.lat, radio.lon);
    }
}

/// The companion's own lines: its name, its BLE pin and name, what board
/// and firmware it is, its time zone.
fn own(radio: &mut Radio, command: &str) -> Option<String> {
    let said = match command {
        "get name" => format!("> {}", radio.name),
        "get ble.name" if radio.ble_name.is_empty() => format!("> {BLE_NAME_PREFIX}{}", radio.name),
        "get ble.name" => format!("> {}", radio.ble_name),
        "set ble.name" => {
            radio.ble_name.clear();
            format!(
                "> BLE name reset to {BLE_NAME_PREFIX}{} (reboot to apply)",
                radio.name
            )
        }
        "board" => radio.model.clone(),
        "ver" => format!("{} (Build: 3-Dec-2026)", radio.firmware),
        "get tz.offset" => {
            let quarters = radio.tz_offset * 4.0;
            #[allow(clippy::cast_possible_truncation)]
            let odd = quarters == quarters.trunc() && (quarters as i32) & 1 == 1;
            if odd {
                format!("> {:.2}", radio.tz_offset)
            } else {
                format!("> {:.1}", radio.tz_offset)
            }
        }
        _ => {
            if let Some(name) = command.strip_prefix("set name ") {
                if !valid_name(name) {
                    return Some("Error, bad chars".into());
                }
                radio.name = cut(name, 31);
                meshctl_fakes::say!("console: named {:?}", radio.name);
                return Some("OK".into());
            }
            if let Some(pin) = command.strip_prefix("set pin ") {
                radio.ble_pin = u32::try_from(atoi(pin) & 0xffff_ffff).unwrap_or(0);
                return Some(format!("> pin is now {:06}", radio.ble_pin));
            }
            if let Some(name) = command.strip_prefix("set ble.name ") {
                if !valid_name(name) {
                    return Some("Error, bad chars".into());
                }
                radio.ble_name = cut(name, 31);
                return Some(format!(
                    "> BLE name is now {} (reboot to apply)",
                    radio.ble_name
                ));
            }
            if let Some(tz) = command.strip_prefix("set tz.offset ") {
                let tz = atof(tz);
                if !(-12.0..=14.0).contains(&tz) {
                    return Some("Error, must be from -12 to +14".into());
                }
                radio.tz_offset = tz;
                return Some("OK".into());
            }
            return None;
        }
    };
    Some(said)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floats_are_written_as_the_firmware_writes_them() {
        assert_eq!(ftoa(0.0), "0.0");
        assert_eq!(ftoa(1.0), "1.0");
        assert_eq!(ftoa(0.5), "0.5");
        assert_eq!(ftoa(869.618), "869.6179809");
        assert_eq!(ftoa3(62.5), "62.5");
        assert_eq!(ftoa3(250.0), "250");
        assert_eq!(ftoa3(7.8125), "7.813");
    }

    #[test]
    fn its_console_sets_what_the_protocol_does_checked_as_the_firmware_checks() {
        let mut radio = Radio::new();
        assert_eq!(answer(&mut radio, "set name Ana"), "OK");
        assert_eq!(radio.name, "Ana");
        assert_eq!(answer(&mut radio, "set name A:B"), "Error, bad chars");
        assert_eq!(answer(&mut radio, "get ble.name"), "> MeshCore-Ana");
        assert_eq!(
            answer(&mut radio, "set radio 869.525,250,11,5"),
            "OK - reboot to apply"
        );
        assert_eq!(radio.frequency, 869_525);
        assert_eq!(radio.bandwidth, 250_000);
        assert_eq!((radio.spreading_factor, radio.coding_rate), (11, 5));
        assert_eq!(
            answer(&mut radio, "set radio 100,250,11,5"),
            "Error, invalid radio params"
        );
        assert_eq!(answer(&mut radio, "set tx 20"), "OK");
        assert_eq!(answer(&mut radio, "get tx"), "> 20");
        assert_eq!(answer(&mut radio, "set af nan"), "ERROR: af must be 0-9");
        assert_eq!(answer(&mut radio, "set dutycycle 50"), "OK - 50.0%");
        assert_eq!(answer(&mut radio, "get af"), "> 1.0");
        assert_eq!(
            answer(&mut radio, "set agc.reset.interval 10"),
            "OK - interval rounded to 8"
        );
        assert_eq!(
            answer(&mut radio, "set path.hash.mode 3"),
            "Error, must be 0,1, or 2"
        );
        assert_eq!(answer(&mut radio, "set pin 42"), "> pin is now 000042");
        assert_eq!(answer(&mut radio, "set tz.offset 5.75"), "OK");
        assert_eq!(answer(&mut radio, "get tz.offset"), "> 5.75");
        // A client's prefix, said back, as on an unknown line.
        assert_eq!(answer(&mut radio, "ab|get tx"), "ab|> 20");
        assert_eq!(answer(&mut radio, "ab|clock"), "ab|Unknown command");
        assert_eq!(answer(&mut radio, "gps"), "> off, continuous");
        assert_eq!(answer(&mut radio, "gps on"), "OK");
        assert!(answer(&mut radio, "gps fix").starts_with("> Fix (9 sat): 43.385833"));
    }

    #[test]
    fn the_rest_of_a_heltec_v4_companions_lines_are_known() {
        let mut radio = Radio::new();
        // Its GPS's: once, first fix, sync, stats and diagnostics.
        assert_eq!(answer(&mut radio, "gps fix_stats"), "> ttf:-/- ok:0 miss:0");
        assert!(answer(&mut radio, "gps diag").starts_with("> req:0 en:0"));
        assert_eq!(
            answer(&mut radio, "gps once"),
            "OK - turning on and acquiring"
        );
        assert_eq!(answer(&mut radio, "gps once -s"), "OK - gps already on");
        assert_eq!(
            answer(&mut radio, "gps fix_stats"),
            "> ttf:32s/32s ok:1 miss:0"
        );
        assert_eq!(answer(&mut radio, "gps firstfix"), "> 3600");
        assert_eq!(answer(&mut radio, "gps firstfix 2m"), "OK");
        assert_eq!(answer(&mut radio, "gps firstfix"), "> 120");
        assert_eq!(
            answer(&mut radio, "gps firstfix 2x"),
            "Error, invalid first fix timeout"
        );
        assert_eq!(
            answer(&mut radio, "gps firstfix 2d"),
            "Error, invalid first fix timeout"
        );
        assert_eq!(answer(&mut radio, "gps sync"), "OK");
        assert_eq!(answer(&mut radio, "gps period 5m"), "OK");
        assert_eq!(answer(&mut radio, "gps period"), "> 300");
        assert_eq!(
            answer(&mut radio, "gps period x"),
            "Error, invalid gps period"
        );
        // Its board's, and the ADC multiplier.
        assert_eq!(answer(&mut radio, "get radio.fem.rxgain"), "> on");
        assert_eq!(
            answer(&mut radio, "set radio.fem.rxgain off"),
            "OK - LoRa FEM RX gain off"
        );
        assert_eq!(
            answer(&mut radio, "set radio.fem.rxgain x"),
            "Error: state must be on or off"
        );
        assert_eq!(answer(&mut radio, "get adc.multiplier"), "> 5.420");
        assert_eq!(
            answer(&mut radio, "set adc.multiplier 5.5"),
            "OK - multiplier set to 5.500"
        );
        assert_eq!(
            answer(&mut radio, "set adc.multiplier 11"),
            "Error, must be from 0 to 10"
        );
        assert_eq!(
            answer(&mut radio, "set adc.multiplier 0"),
            "OK - using default board multiplier"
        );
        // Its screen's.
        assert_eq!(answer(&mut radio, "get ui.auto_off_delay"), "> 15 seconds");
        assert_eq!(
            answer(&mut radio, "set ui.auto_off_delay 30"),
            "> now 30 seconds"
        );
        assert_eq!(
            answer(&mut radio, "set ui.backlight_delay -1"),
            "> now always on (-1)"
        );
        assert_eq!(
            answer(&mut radio, "get ui.backlight_delay"),
            "> always on (-1)"
        );
        assert_eq!(
            answer(&mut radio, "set ui.nd_name 0"),
            "> ui.nd_name is now 0"
        );
        assert_eq!(answer(&mut radio, "get ui.gps_action"), "> toggle");
        assert_eq!(answer(&mut radio, "set ui.gps_action once"), "> now once");
        // Not built in a V4, as in the firmware.
        assert_eq!(answer(&mut radio, "gps guard"), "Unknown command");
        assert_eq!(answer(&mut radio, "get buzzer"), "Unknown command");
    }
}
