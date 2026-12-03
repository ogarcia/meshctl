// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! A Meshtastic radio's serial console: from starting until a client speaks
//! to it, it prints its log there in plain text, between frames, in colour,
//! as `DEBUG | 12:34:56 15 [Thread] what it says`; then, its debug logs on,
//! as `LogRecord`s. Each line read is taken as one of those, as the radio
//! would send it, so that both come the same way.

use meshctl_proto::meshtastic::{FromRadio, LogRecord, from_radio::PayloadVariant, log_record};
use prost::Message;

/// What the firmware says first as it starts, its hardware and version.
pub const STARTED: &str = "S:B:";

/// A line of its console as a `FromRadio` with its `LogRecord`; none if it
/// says nothing.
pub fn logged(line: &[u8]) -> Option<Vec<u8>> {
    let line = plain(&String::from_utf8_lossy(line));
    let line = line.trim_end();
    let record = record(line);
    // What it says can start on a line of its own, its header left alone.
    if record.message.trim().is_empty() {
        return None;
    }
    Some(
        FromRadio {
            payload_variant: Some(PayloadVariant::LogRecord(record)),
            ..Default::default()
        }
        .encode_to_vec(),
    )
}

/// The line read as the firmware writes it, or near enough: else the whole
/// of it, with no level, as what the radio's bootloader prints.
fn record(line: &str) -> LogRecord {
    let unread = || LogRecord {
        message: line.to_owned(),
        ..Default::default()
    };
    let Some((level, rest)) = line.split_once("| ") else {
        return unread();
    };
    let level = match level.trim() {
        "DEBUG" | "HEAP" => log_record::Level::Debug,
        "INFO" => log_record::Level::Info,
        "WARN" => log_record::Level::Warning,
        "ERROR" => log_record::Level::Error,
        "CRIT" => log_record::Level::Critical,
        "TRACE" => log_record::Level::Trace,
        _ => return unread(),
    };
    // Its time of day, or ??:??:?? if it knows not, then its uptime.
    let mut words = rest.splitn(3, ' ');
    let (Some(_time), Some(_uptime)) = (words.next(), words.next()) else {
        return unread();
    };
    let mut rest = words.next().unwrap_or_default();
    if let Some(after) = rest.strip_prefix("[heap ")
        && let Some((_, after)) = after.split_once("] ")
    {
        rest = after;
    }
    let mut source = "";
    if let Some(after) = rest.strip_prefix('[')
        && let Some((thread, after)) = after.split_once("] ")
        && !thread.contains(' ')
    {
        source = thread;
        rest = after;
    }
    LogRecord {
        message: rest.to_owned(),
        source: source.to_owned(),
        level: level as i32,
        ..Default::default()
    }
}

/// Without its colours: ANSI escapes, `ESC [ … letter`.
fn plain(line: &str) -> String {
    let mut plain = String::with_capacity(line.len());
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            plain.push(c);
            continue;
        }
        if chars.next() == Some('[') {
            for c in chars.by_ref() {
                if c.is_ascii_alphabetic() {
                    break;
                }
            }
        }
    }
    plain
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(line: &[u8]) -> LogRecord {
        let payload = logged(line).expect("it says something");
        match FromRadio::decode(payload.as_slice())
            .unwrap()
            .payload_variant
        {
            Some(PayloadVariant::LogRecord(record)) => record,
            other => panic!("not a log record: {other:?}"),
        }
    }

    #[test]
    fn a_line_reads_as_the_radio_would_send_it() {
        let record = read(b"\x1b[34mDEBUG \x1b[0m| 12:34:56 15 [Router] \x1b[34mrx packet\x1b[0m");
        assert_eq!(record.level, log_record::Level::Debug as i32);
        assert_eq!(record.source, "Router");
        assert_eq!(record.message, "rx packet");

        let record =
            read(b"\x1b[32mINFO  \x1b[0m| ??:??:?? 0 \x1b[32mS:B:43,2.7.15,heltec-v3\x1b[0m");
        assert_eq!(record.level, log_record::Level::Info as i32);
        assert_eq!(record.source, "");
        assert!(record.message.starts_with(STARTED));

        let record = read(b"WARN  | 08:00:01 7.250 [heap 81234] [Power] low battery");
        assert_eq!(record.level, log_record::Level::Warning as i32);
        assert_eq!(record.source, "Power");
        assert_eq!(record.message, "low battery");

        let record = read(b"CRIT  | ??:??:?? 3 [Main] [a tag with spaces] no thread");
        assert_eq!(record.level, log_record::Level::Critical as i32);
        assert_eq!(record.source, "Main");
        assert_eq!(record.message, "[a tag with spaces] no thread");
    }

    #[test]
    fn what_it_cannot_read_goes_whole() {
        let record = read(b"ESP-ROM:esp32s3-20210327");
        assert_eq!(record.level, log_record::Level::Unset as i32);
        assert_eq!(record.message, "ESP-ROM:esp32s3-20210327");
        let record = read(b"//\\ E S H T /\\ S T / C");
        assert_eq!(record.message, "//\\ E S H T /\\ S T / C");
        assert!(logged(b"").is_none());
        assert!(logged(b"\x1b[0m   ").is_none());
        assert!(logged(b"\x1b[32mINFO  \x1b[0m| ??:??:?? 0 ").is_none());
    }
}
