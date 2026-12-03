// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! A node's page as a file to keep: a ZIP with all of it as JSON, as the API
//! has it, and a CSV of each table for a spreadsheet, with a word on what is
//! in each. The ZIP is stored, not compressed, and both it and the CSV are
//! written here: a few lines each, rather than more crates.

use crate::radios::Radios;
use anyhow::Result;
use meshctl_api::{Language, Node, RadioId, Request, RequestId, RequestReply};
use serde_json::json;

/// How many of a node's requests are read at a time, going back.
const REQUESTS_PAGE: u32 = 500;

/// A node's page, over the latest `window` seconds, as a ZIP: its name to
/// save it as, and its bytes. None if there is no such radio.
pub async fn node(
    radios: &Radios,
    radio: RadioId,
    node: Node,
    window: i64,
    language: Language,
) -> Result<Option<(String, Vec<u8>)>> {
    let num = node.num;
    let Some(latest) = radios.latest(radio, num).await? else {
        return Ok(None);
    };
    let Some(telemetry) = radios.telemetry(radio, num, window).await? else {
        return Ok(None);
    };
    let now = crate::store::now();
    let since = now - window;
    // What it was asked over the while, the newest first, a page at a time.
    let mut requests: Vec<Request> = Vec::new();
    let mut before: Option<RequestId> = None;
    loop {
        let Some(page) = radios
            .requests(radio, Some(num), None, before, REQUESTS_PAGE)
            .await?
        else {
            return Ok(None);
        };
        let full = page.len() == REQUESTS_PAGE as usize;
        before = page.last().map(|r| r.id);
        let within = page.iter().take_while(|r| r.at >= since).count();
        let more = within == page.len() && full;
        requests.extend(page.into_iter().take(within));
        if !more {
            break;
        }
    }
    let name = radios.radio_name(radio).await;

    let whole = json!({
        "exported_at": time(now),
        "window_seconds": window,
        "radio": { "id": radio, "name": name },
        "node": node,
        "latest": latest,
        "telemetry": telemetry,
        "requests": requests,
    });

    let mut points = Csv::new(&["time", "metric", "value"]);
    // A metric after another, each in time, the same each time.
    let mut series: Vec<_> = telemetry.series.iter().collect();
    series.sort_by(|a, b| a.metric.cmp(&b.metric));
    for series in series {
        for point in &series.points {
            points.row(&[time(point.at), series.metric.clone(), number(point.value)]);
        }
    }
    let mut asked = Csv::new(&[
        "id", "time", "kind", "channel", "status", "error", "answered",
    ]);
    let mut hops = Csv::new(&[
        "traceroute",
        "time",
        "status",
        "direction",
        "hop",
        "node",
        "snr",
        "hash",
        "guess",
    ]);
    for request in requests.iter().rev() {
        asked.row(&[
            request.id.to_string(),
            time(request.at),
            word(&request.kind),
            request.channel.to_string(),
            word(&request.status),
            request.error.clone().unwrap_or_default(),
            request.answered_at.map(time).unwrap_or_default(),
        ]);
        if let Some(RequestReply::Traceroute { towards, back }) = &request.reply {
            for (direction, route) in [("towards", towards), ("back", back)] {
                for (at, hop) in route.iter().enumerate() {
                    hops.row(&[
                        request.id.to_string(),
                        time(request.at),
                        word(&request.status),
                        direction.to_owned(),
                        at.to_string(),
                        hop.node.map(|n| format!("!{n:08x}")).unwrap_or_default(),
                        hop.snr.map(|s| number(f64::from(s))).unwrap_or_default(),
                        hop.hash.clone().unwrap_or_default(),
                        hop.guess.to_string(),
                    ]);
                }
            }
        }
    }

    let files = [
        (
            "README.txt",
            readme(
                node.long_name.as_deref().unwrap_or(&node.id),
                &node.id,
                window,
                now,
                language,
            )
            .into_bytes(),
        ),
        ("node.json", serde_json::to_vec_pretty(&whole)?),
        ("telemetry.csv", points.done()),
        ("requests.csv", asked.done()),
        ("traceroutes.csv", hops.done()),
    ];
    let stamp = jiff::Timestamp::from_second(now)
        .map(|t| t.strftime("%Y%m%d-%H%M").to_string())
        .unwrap_or_default();
    let file = format!("meshctl-{:08x}-{stamp}.zip", num);
    Ok(Some((file, zip(&files, now))))
}

/// A time as a spreadsheet reads it, ISO 8601, in UTC.
fn time(at: i64) -> String {
    jiff::Timestamp::from_second(at).map_or_else(|_| at.to_string(), |t| t.to_string())
}

/// A measure as a spreadsheet takes it: to four decimals at most, none
/// left over, rather than all a float carries from the radio's (3.79, not
/// 3.7899999618530273).
fn number(value: f64) -> String {
    let fixed = format!("{value:.4}");
    let fixed = fixed.trim_end_matches('0').trim_end_matches('.');
    if fixed == "-0" {
        "0".to_owned()
    } else {
        fixed.to_owned()
    }
}

/// What the API calls something, as a word: `device_telemetry`.
fn word(what: &impl serde::Serialize) -> String {
    match serde_json::to_value(what) {
        Ok(serde_json::Value::String(word)) => word,
        _ => String::new(),
    }
}

/// The files the README tells of, in the order it does, each with the key
/// of what it says of it.
const DESCRIBED: [(&str, &str); 4] = [
    ("node.json", "export.readme.node_json"),
    ("telemetry.csv", "export.readme.telemetry_csv"),
    ("requests.csv", "export.readme.requests_csv"),
    ("traceroutes.csv", "export.readme.traceroutes_csv"),
];

/// How wide the README is, in characters, its title aside.
const README_WIDTH: usize = 74;

/// What is in the ZIP, in a language the interface speaks: its sentences
/// translated, laid out here, each file's name in a column of its own and
/// what it holds beside it, so that no translation has to.
fn readme(name: &str, id: &str, window: i64, now: i64, language: Language) -> String {
    let said = |key: &str| {
        meshctl_locales::system()
            .said(language, key)
            .unwrap_or_default()
    };
    let title = meshctl_locales::fill(
        said("export.readme.title"),
        &[
            ("name", name),
            ("id", id),
            ("at", &time(now)),
            ("hours", &(window / 3600).to_string()),
        ],
    );
    let column = DESCRIBED
        .iter()
        .map(|(file, _)| file.len())
        .max()
        .unwrap_or_default()
        + 2;
    let mut text = format!("{title}\n\n");
    for (file, key) in DESCRIBED {
        for (at, line) in wrapped(said(key), README_WIDTH - column).iter().enumerate() {
            let first = if at == 0 { file } else { "" };
            text.push_str(&format!("{first:column$}{line}\n"));
        }
    }
    text.push('\n');
    for line in wrapped(said("export.readme.end"), README_WIDTH) {
        text.push_str(&line);
        text.push('\n');
    }
    text
}

/// A paragraph in lines of up to so many characters, broken between words;
/// a word longer than that, on a line of its own.
fn wrapped(paragraph: &str, width: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut line = String::new();
    for word in paragraph.split_whitespace() {
        let wanted = line.chars().count() + 1 + word.chars().count();
        if !line.is_empty() && wanted > width {
            lines.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

/// A CSV being written: commas, and quotes around a field that has a comma,
/// a quote or a line in it, its quotes doubled; lines ended with CRLF, as
/// spreadsheets expect, and UTF-8 marked as such for them.
struct Csv(String);

impl Csv {
    fn new(header: &[&str]) -> Self {
        let mut csv = Self("\u{feff}".to_owned());
        csv.row(&header.iter().map(|h| (*h).to_owned()).collect::<Vec<_>>());
        csv
    }

    fn row(&mut self, fields: &[String]) {
        for (at, field) in fields.iter().enumerate() {
            if at > 0 {
                self.0.push(',');
            }
            if field.contains([',', '"', '\n', '\r']) {
                self.0.push('"');
                self.0.push_str(&field.replace('"', "\"\""));
                self.0.push('"');
            } else {
                self.0.push_str(field);
            }
        }
        self.0.push_str("\r\n");
    }

    fn done(self) -> Vec<u8> {
        self.0.into_bytes()
    }
}

/// Files as a ZIP, stored as they are: each with its local header and
/// contents, then the central directory naming them all, and its end. Names
/// in UTF-8, as bit 11 says; the time each was made, `at`.
fn zip(files: &[(&str, Vec<u8>)], at: i64) -> Vec<u8> {
    let (time, date) = dos_time(at);
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in files {
        let offset = u32::try_from(out.len()).unwrap_or(u32::MAX);
        let crc = crc32(data);
        let size = u32::try_from(data.len()).unwrap_or(u32::MAX);
        let name_len = u16::try_from(name.len()).unwrap_or(u16::MAX);
        // What both headers say alike: version 2.0, UTF-8 names, stored.
        let mut common = Vec::new();
        common.extend_from_slice(&20u16.to_le_bytes());
        common.extend_from_slice(&0x0800u16.to_le_bytes());
        common.extend_from_slice(&0u16.to_le_bytes());
        common.extend_from_slice(&time.to_le_bytes());
        common.extend_from_slice(&date.to_le_bytes());
        common.extend_from_slice(&crc.to_le_bytes());
        common.extend_from_slice(&size.to_le_bytes());
        common.extend_from_slice(&size.to_le_bytes());
        common.extend_from_slice(&name_len.to_le_bytes());
        common.extend_from_slice(&0u16.to_le_bytes());

        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&common);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(data);

        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        // Made by: version 2.0, on Unix, for its permissions to be read.
        central.extend_from_slice(&0x0314u16.to_le_bytes());
        central.extend_from_slice(&common);
        central.extend_from_slice(&0u16.to_le_bytes()); // comment
        central.extend_from_slice(&0u16.to_le_bytes()); // disk
        central.extend_from_slice(&0u16.to_le_bytes()); // internal attributes
        central.extend_from_slice(&(0o100_644u32 << 16).to_le_bytes());
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
    }
    let central_at = u32::try_from(out.len()).unwrap_or(u32::MAX);
    let central_len = u32::try_from(central.len()).unwrap_or(u32::MAX);
    let count = u16::try_from(files.len()).unwrap_or(u16::MAX);
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&central_len.to_le_bytes());
    out.extend_from_slice(&central_at.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

/// A time as a ZIP keeps it, MS-DOS's: to two seconds, from 1980, in UTC.
fn dos_time(at: i64) -> (u16, u16) {
    let Ok(when) = jiff::Timestamp::from_second(at) else {
        return (0, 0x21);
    };
    let when = jiff::tz::TimeZone::UTC.to_datetime(when);
    let year = u16::try_from(when.year().clamp(1980, 2107) - 1980).unwrap_or(0);
    let time = (u16::try_from(when.hour()).unwrap_or(0) << 11)
        | (u16::try_from(when.minute()).unwrap_or(0) << 5)
        | (u16::try_from(when.second()).unwrap_or(0) / 2);
    let date = (year << 9)
        | (u16::try_from(when.month()).unwrap_or(1) << 5)
        | u16::try_from(when.day()).unwrap_or(1);
    (time, date)
}

/// The CRC-32 a ZIP checks each file by (IEEE 802.3, reflected).
fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for byte in data {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_readme_is_laid_out_whatever_its_language() {
        let english = readme("Home", "!0000beef", 24 * 3600, 1_796_300_000, Language::En);
        assert!(english.starts_with("Home (!0000beef), as meshctl showed it on "));
        assert!(english.contains(
            "\n\nnode.json        All of it, as meshctl's API has it: the node, the latest\n                 of each kind it told,"
        ));
        assert!(english.ends_with("\n\nTimes are in UTC, ISO 8601.\n"));
        for info in meshctl_locales::LANGUAGES {
            let text = readme("Home", "!0000beef", 3600, 1_796_300_000, info.language);
            let lines: Vec<&str> = text.lines().collect();
            for line in &lines[1..] {
                assert!(
                    line.chars().count() <= README_WIDTH,
                    "{}: {line}",
                    info.code
                );
            }
            for (file, _) in DESCRIBED {
                assert!(
                    lines
                        .iter()
                        .any(|line| line.starts_with(&format!("{file}  "))),
                    "{}: {file}",
                    info.code
                );
            }
            // What follows a file's name, its own lines, under it.
            for line in lines.iter().filter(|line| line.starts_with(' ')) {
                assert!(line.starts_with(&" ".repeat(17)) && !line.starts_with(&" ".repeat(18)));
            }
        }
    }

    #[test]
    fn a_paragraph_is_broken_between_words() {
        assert_eq!(
            wrapped("one two three four", 9),
            ["one two", "three", "four"]
        );
        assert_eq!(wrapped("a unbreakable b", 5), ["a", "unbreakable", "b"]);
        assert_eq!(wrapped("  ", 5), Vec::<String>::new());
        assert_eq!(wrapped("ñandú ñandú", 11), ["ñandú ñandú"]);
    }

    #[test]
    fn measures_lose_what_a_float_carries() {
        assert_eq!(number(3.789_999_961_853_027_3), "3.79");
        assert_eq!(number(1.200_000_047_683_715_8), "1.2");
        assert_eq!(number(77_636.0), "77636");
        assert_eq!(number(-7.25), "-7.25");
        assert_eq!(number(-0.000_01), "0");
    }

    #[test]
    fn the_crc_is_zips() {
        assert_eq!(crc32(b""), 0);
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
    }

    #[test]
    fn a_field_with_a_comma_or_quotes_is_quoted() {
        let mut csv = Csv::new(&["a", "b"]);
        csv.row(&["plain".into(), "with, \"quotes\"".into()]);
        let text = String::from_utf8(csv.done()).unwrap();
        assert_eq!(text, "\u{feff}a,b\r\nplain,\"with, \"\"quotes\"\"\"\r\n");
    }

    #[test]
    fn a_zip_holds_its_files_as_they_are() {
        let zip = zip(
            &[("a.txt", b"hello".to_vec()), ("ñ.csv", b"x,y\r\n".to_vec())],
            1_795_000_000,
        );
        // The local header, then the file as it is.
        assert_eq!(&zip[..4], b"PK\x03\x04");
        assert_eq!(&zip[30..35], b"a.txt");
        assert_eq!(&zip[35..40], b"hello");
        // The end says two files, and where the directory is.
        let end = zip.len() - 22;
        assert_eq!(&zip[end..end + 4], b"PK\x05\x06");
        assert_eq!(u16::from_le_bytes([zip[end + 10], zip[end + 11]]), 2);
        let at = u32::from_le_bytes(zip[end + 16..end + 20].try_into().unwrap()) as usize;
        assert_eq!(&zip[at..at + 4], b"PK\x01\x02");
    }

    #[test]
    fn a_dos_time_counts_from_1980() {
        // 2026-11-29 21:00:00 UTC.
        let (time, date) = dos_time(1_795_986_000);
        assert_eq!(date >> 9, 46);
        assert_eq!((date >> 5) & 0xf, 11);
        assert_eq!(date & 0x1f, 29);
        assert_eq!(time >> 11, 21);
    }
}
