// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! A node's page as a file to keep: a ZIP with all of it as JSON, as the API
//! has it, and a CSV of each table for a spreadsheet, with a word on what is
//! in each. The ZIP is stored, not compressed, and both it and the CSV are
//! written here: a few lines each, rather than more crates.

use crate::radios::Radios;
use anyhow::Result;
use meshctl_api::{Node, RadioId, Request, RequestId, RequestReply};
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
    lang: &str,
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
        ("README.txt", readme(&node, window, now, lang).into_bytes()),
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

/// What is in the ZIP, in the interface's language: English, Spanish or
/// Galician.
fn readme(node: &Node, window: i64, now: i64, lang: &str) -> String {
    let name = node.long_name.clone().unwrap_or_else(|| node.id.clone());
    let (id, at, hours) = (&node.id, time(now), window / 3600);
    if lang == "gl" {
        return format!(
            "{name} ({id}), tal como o amosaba meshctl o {at}, nas últimas {hours} horas.\n\
             \n\
             node.json        Todo, tal como o ten a API de meshctl: o nodo, o último\n\
             \x20                que dixo de cada tipo, a súa telemetría e o que se lle\n\
             \x20                pediu, co que respondeu.\n\
             telemetry.csv    A súa telemetría, un punto por fila: hora, métrica, valor.\n\
             \x20                En períodos longos os puntos fanse media, como nas\n\
             \x20                gráficas. Baterías en %, tensións en V, temperaturas en\n\
             \x20                °C, humidade en %, presión en hPa, SNR en dB, RSSI en dBm.\n\
             requests.csv     O que se lle pediu, o máis antigo primeiro: cando, que, en\n\
             \x20                que canle, como rematou, por que se fallou e cando\n\
             \x20                respondeu.\n\
             traceroutes.csv  As rutas trazadas ata el, un salto por fila: de ida e de\n\
             \x20                volta, cada unha desde o seu primeiro nodo; a SNR coa\n\
             \x20                que cada nodo oíu o anterior, en dB; en MeshCore, o hash\n\
             \x20                dun repetidor e se o seu nodo é unha suposición.\n\
             \n\
             As horas van en UTC, en ISO 8601. Os nomes das columnas e das métricas\n\
             van en inglés, como na API.\n"
        );
    }
    if lang == "es" {
        return format!(
            "{name} ({id}), tal como lo mostraba meshctl el {at}, en las últimas {hours} horas.\n\
             \n\
             node.json        Todo, tal como lo tiene la API de meshctl: el nodo, lo\n\
             \x20                último que dijo de cada tipo, su telemetría y lo que se\n\
             \x20                le pidió, con lo que respondió.\n\
             telemetry.csv    Su telemetría, un punto por fila: hora, métrica, valor. En\n\
             \x20                periodos largos los puntos se promedian, como en las\n\
             \x20                gráficas. Baterías en %, tensiones en V, temperaturas en\n\
             \x20                °C, humedad en %, presión en hPa, SNR en dB, RSSI en dBm.\n\
             requests.csv     Lo que se le pidió, lo más antiguo primero: cuándo, qué, en\n\
             \x20                qué canal, cómo terminó, por qué si falló y cuándo\n\
             \x20                respondió.\n\
             traceroutes.csv  Las rutas trazadas hasta él, un salto por fila: de ida y de\n\
             \x20                vuelta, cada una desde su primer nodo; la SNR con la que\n\
             \x20                cada nodo oyó al anterior, en dB; en MeshCore, el hash de\n\
             \x20                un repetidor y si su nodo es una suposición.\n\
             \n\
             Las horas van en UTC, en ISO 8601. Los nombres de las columnas y de las\n\
             métricas van en inglés, como en la API.\n"
        );
    }
    format!(
        "{name} ({id}), as meshctl showed it on {at}, over the latest {hours} hours.\n\
         \n\
         node.json        All of it, as meshctl's API has it: the node, the latest\n\
         \x20                of each kind it told, its telemetry, and what it was\n\
         \x20                asked, with what it answered.\n\
         telemetry.csv    Its telemetry, one point a row: time, metric, value. Over\n\
         \x20                a long while, points are averaged, as the charts show\n\
         \x20                them. Batteries in %, voltages in V, temperatures in °C,\n\
         \x20                humidity in %, pressure in hPa, SNR in dB, RSSI in dBm.\n\
         requests.csv     What it was asked, the oldest first: when, what, on which\n\
         \x20                channel, how it ended, why not if it failed, and when it\n\
         \x20                answered.\n\
         traceroutes.csv  The routes traced to it, one hop a row: towards it and\n\
         \x20                back, each from its first node; the SNR each node heard\n\
         \x20                the one before it at, in dB; on MeshCore, a relay's hash\n\
         \x20                and whether its node is guessed.\n\
         \n\
         Times are in UTC, ISO 8601.\n"
    )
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
