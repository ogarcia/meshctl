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
        .or_else(|| own(radio, command))
        .unwrap_or_else(|| "Unknown command".to_owned());
    format!("{prefix}{said}")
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
}
