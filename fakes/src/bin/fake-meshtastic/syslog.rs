// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! Its log, sent by syslog where its network settings say, as a radio on
//! Wi-Fi or Ethernet sends its own: by UDP, a line of RFC 5424 each, as the
//! firmware's `Syslog::_sendLog` writes it. What it says, of whatever
//! kind, and every so often how its power is, as a radio says too. A real
//! radio starts sending only once it starts again; this one, at once.

use crate::radio::{Radio, me};
use meshctl_fakes::{Kind, Said};
use meshctl_proto::meshtastic as pb;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::net::UdpSocket;
use tokio::sync::broadcast::error::RecvError;

/// How often it says how its power is, as a radio's power thread does.
const POWER_EVERY: Duration = Duration::from_secs(20);

/// The firmware's syslog levels.
const ERROR: u8 = 3;
const WARNING: u8 = 4;
const INFO: u8 = 6;
const DEBUG: u8 = 7;

/// Sends what it says while it runs, where its settings say then.
pub async fn run(radio: Arc<Mutex<Radio>>) {
    let Ok(socket) = UdpSocket::bind(("0.0.0.0", 0)).await else {
        meshctl_fakes::say!("syslog: no socket to send it from");
        return;
    };
    let Ok((_, mut said)) = meshctl_fakes::following(None) else {
        return;
    };
    let mut power = tokio::time::interval(POWER_EVERY);
    loop {
        let (level, thread, text) = tokio::select! {
            one = said.recv() => match one {
                Ok(one) => line(&one),
                Err(RecvError::Lagged(_)) => continue,
                Err(RecvError::Closed) => return,
            },
            _ = power.tick() => (DEBUG, "Power", power_line(&radio)),
        };
        let (server, name) = {
            let radio = radio
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            (server(&radio), radio.owner.short_name.clone())
        };
        let Some(server) = server else { continue };
        let datagram = datagram(level, &host_name(&name), thread, &text);
        // Nowhere to send it, or no one there: lost, as by UDP.
        let _ = socket.send_to(datagram.as_bytes(), &server).await;
    }
}

/// Where its settings say to send it, `host:port`, the port 514 if none.
fn server(radio: &Radio) -> Option<String> {
    use meshctl_proto::meshtastic::config::PayloadVariant;
    let network = radio.configs.get("network")?;
    let Some(PayloadVariant::Network(network)) = &network.payload_variant else {
        return None;
    };
    let server = network.rsyslog_server.trim();
    match server {
        "" => None,
        server if server.contains(':') => Some(server.to_owned()),
        server => Some(format!("{server}:514")),
    }
}

/// The name it gives itself, as the firmware's `getDeviceName`: its short
/// name and the last two bytes of its MAC address, which end its number.
pub fn host_name(short_name: &str) -> String {
    let tail = me() & 0xffff;
    if short_name.is_empty() || short_name == format!("{tail:04x}") {
        format!("Meshtastic_{tail:04x}")
    } else {
        format!("{short_name}_{tail:04x}")
    }
}

/// A line as the firmware sends it: its priority, a user-level message of
/// that level; its host and the thread it came from; the time it has been
/// on, and what it says.
pub fn datagram(level: u8, host: &str, thread: &str, text: &str) -> String {
    let priority = (1 << 3) | u32::from(level);
    format!(
        "<{priority}>1 - {host} {thread} - - - \u{feff}[{}]: {text}",
        meshctl_fakes::uptime()
    )
}

/// What it said, as a radio's log would have it: of a level, by a thread.
pub fn line(said: &Said) -> (u8, &'static str, String) {
    let (level, thread) = match said.kind {
        Kind::Refused => (WARNING, "PhoneAPI"),
        Kind::Closed | Kind::Connected | Kind::ConfigAsked => (INFO, "PhoneAPI"),
        Kind::Received | Kind::Answered | Kind::Accepted => (DEBUG, "PhoneAPI"),
        Kind::Heard => (DEBUG, "Router"),
        Kind::QueueFreed => (DEBUG, "Router"),
        Kind::Uplinked => (INFO, "mqtt"),
        Kind::Lagged => (ERROR, "Main"),
        Kind::Note | Kind::Ready | Kind::StateChanged | Kind::Power => (INFO, "Main"),
    };
    (level, thread, said.text.clone())
}

/// Its log as a record on its API's stream, as its serial console sends
/// it with debug logs on: of a level, by a thread, and when.
pub fn record(said: &Said) -> pb::LogRecord {
    use pb::log_record::Level;
    let (level, source, text) = line(said);
    let level = match level {
        ERROR => Level::Error,
        WARNING => Level::Warning,
        INFO => Level::Info,
        _ => Level::Debug,
    };
    pb::LogRecord {
        message: text,
        time: said.at,
        source: source.to_owned(),
        level: level as i32,
    }
}

/// Whether its debug logs go to its clients on their stream, as its
/// security settings say.
pub fn to_clients(radio: &Radio) -> bool {
    use meshctl_proto::meshtastic::config::PayloadVariant;
    radio.configs.get("security").is_some_and(|security| {
        matches!(
            &security.payload_variant,
            Some(PayloadVariant::Security(security)) if security.debug_log_api_enabled
        )
    })
}

/// How its power is, as a radio says it.
fn power_line(radio: &Arc<Mutex<Radio>>) -> String {
    let device = radio
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .metrics
        .device(meshctl_fakes::uptime());
    let level = device.battery_level.unwrap_or_default();
    let millivolts = (device.voltage.unwrap_or_default() * 1000.0).round();
    format!(
        "Battery: usbPower={}, isCharging=0, batMv={millivolts}, batPct={level}",
        u8::from(level > 100)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_as_the_firmware_writes_it() {
        let line = datagram(INFO, "Fake_abcd", "Main", "Hello");
        assert!(line.starts_with("<14>1 - Fake_abcd Main - - - \u{feff}["));
        assert!(line.ends_with("]: Hello"));
    }

    #[test]
    fn it_names_itself_as_the_firmware_does() {
        let tail = me() & 0xffff;
        assert_eq!(host_name("ZERO"), format!("ZERO_{tail:04x}"));
        assert_eq!(host_name(""), format!("Meshtastic_{tail:04x}"));
    }
}
