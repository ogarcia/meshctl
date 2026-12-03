// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! A connection to a radio, carrying frame payloads: `FromRadio` protobufs in,
//! `ToRadio` protobufs out. What they mean is somebody else's business.

pub mod ble;
pub mod console;
pub mod plugged;
mod serial;
mod tcp;
pub mod usb;

use meshctl_proto::frame;
use std::io;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

/// The port a Meshtastic radio serves its client API on over the network.
pub const DEFAULT_TCP_PORT: u16 = 4403;

/// The speed the Meshtastic firmware talks at over USB serial.
pub const DEFAULT_BAUD: u32 = 115_200;

/// Where the radio is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Transport {
    /// A radio on the network, or a tasticsplitter in front of one.
    Tcp { host: String, port: u16 },
    /// A radio plugged in, by the path of its serial device.
    Serial { path: String, baud: u32 },
    /// A radio plugged in where the system gives no serial device for it,
    /// as on Android, opened by the app: by its vendor's and product's ids,
    /// `vvvv:pppp`, or the first there is.
    Usb { device: Option<String>, baud: u32 },
    /// A radio by Bluetooth, reached by the app, as on Android: by its
    /// address, `AA:BB:CC:DD:EE:FF`.
    Ble { address: String },
}

impl std::fmt::Display for Transport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Tcp { host, port } => write!(f, "tcp://{host}:{port}"),
            Self::Serial { path, baud } => write!(f, "serial://{path}@{baud}"),
            Self::Usb { device, baud } => {
                write!(f, "usb://{}@{baud}", device.as_deref().unwrap_or(""))
            }
            Self::Ble { address } => write!(f, "ble://{address}"),
        }
    }
}

/// Reads where the radio is, the way it is written in the configuration:
///
/// - `tcp://host`, `tcp://host:port`, or just `host` or `host:port`;
/// - `serial:///dev/ttyACM0`, `serial:///dev/ttyACM0@115200`, or just the
///   device's path; on Windows, its port, as `COM3`;
/// - `usb`, `usb://`, `usb://1a86:55d4`, any with `@115200`: by USB, where
///   an app opens it.
impl std::str::FromStr for Transport {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s, DEFAULT_TCP_PORT)
    }
}

impl Transport {
    /// Reads where the radio is, as [`str::parse`] does, with the port to take
    /// for a host given without one: each kind of radio serves on its own.
    pub fn parse(s: &str, default_port: u16) -> Result<Self, String> {
        if s == "usb" || s.starts_with("usb@") || s.starts_with("usb://") {
            return usb_from(s.trim_start_matches("usb").trim_start_matches("://"));
        }
        if let Some(address) = s.strip_prefix("ble://") {
            let address = address.trim_end_matches('/').to_ascii_uppercase();
            if !ble::is_address(&address) {
                return Err(format!("{address:?} is not a Bluetooth address"));
            }
            return Ok(Self::Ble { address });
        }
        if let Some(rest) = s.strip_prefix("serial://") {
            return serial_from(rest);
        }
        if s.starts_with('/') || is_windows_port(s) {
            return serial_from(s);
        }
        let rest = s.strip_prefix("tcp://").unwrap_or(s);
        let rest = rest.trim_end_matches('/');
        let (host, port) = match rest.rsplit_once(':') {
            // An IPv6 address without a port has colons of its own.
            Some((host, port)) if !host.contains(':') || host.ends_with(']') => {
                let port = port
                    .parse()
                    .map_err(|_| format!("{port:?} is not a port"))?;
                (host, port)
            }
            _ => (rest, default_port),
        };
        let host = host.trim_start_matches('[').trim_end_matches(']');
        if host.is_empty() {
            return Err(format!("{s:?} names no host"));
        }
        Ok(Self::Tcp {
            host: host.to_owned(),
            port,
        })
    }
}

/// Whether it names a Windows serial port, as `COM3` or `\\.\COM12`, with
/// or without its speed after an `@`.
fn is_windows_port(s: &str) -> bool {
    let name = s.split('@').next().unwrap_or(s);
    let name = name.strip_prefix(r"\\.\").unwrap_or(name);
    name.len() > 3
        && name[..3].eq_ignore_ascii_case("com")
        && name[3..].chars().all(|c| c.is_ascii_digit())
}

fn serial_from(s: &str) -> Result<Transport, String> {
    let (path, baud) = match s.rsplit_once('@') {
        Some((path, baud)) => (
            path,
            baud.parse()
                .map_err(|_| format!("{baud:?} is not a speed"))?,
        ),
        None => (s, DEFAULT_BAUD),
    };
    if path.is_empty() {
        return Err("no serial device given".into());
    }
    Ok(Transport::Serial {
        path: path.to_owned(),
        baud,
    })
}

fn usb_from(s: &str) -> Result<Transport, String> {
    let (device, baud) = match s.rsplit_once('@') {
        Some((device, baud)) => (
            device,
            baud.parse()
                .map_err(|_| format!("{baud:?} is not a speed"))?,
        ),
        None => (s, DEFAULT_BAUD),
    };
    let device = device.trim_matches('/');
    if device.is_empty() {
        return Ok(Transport::Usb { device: None, baud });
    }
    // A vendor's and a product's ids, each four hexadecimal digits.
    let ids = device.split_once(':').filter(|(vendor, product)| {
        [vendor, product]
            .iter()
            .all(|id| id.len() == 4 && id.chars().all(|c| c.is_ascii_hexdigit()))
    });
    if ids.is_none() {
        return Err(format!("{device:?} is not a USB device's vvvv:pppp"));
    }
    Ok(Transport::Usb {
        device: Some(device.to_ascii_lowercase()),
        baud,
    })
}

/// A connected radio. Payloads arrive on `rx`, which closes when the link
/// drops, and leave through `tx`. Dropping the link closes the connection.
pub struct Link {
    pub tx: mpsc::UnboundedSender<Vec<u8>>,
    pub rx: mpsc::UnboundedReceiver<Vec<u8>>,
    task: JoinHandle<()>,
}

impl Link {
    /// A link from a radio's payloads as they come and go already, as by
    /// Bluetooth: it ends as they do.
    pub fn from_pipe(
        tx: mpsc::UnboundedSender<Vec<u8>>,
        rx: mpsc::UnboundedReceiver<Vec<u8>>,
    ) -> Self {
        Self {
            tx,
            rx,
            task: tokio::spawn(std::future::pending()),
        }
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// How payloads are wrapped on the stream: each protocol has its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Framing {
    Meshtastic,
    Meshcore,
}

/// A frame splitter for either framing.
enum Parser {
    Meshtastic(frame::FrameParser),
    Meshcore(crate::meshcore::protocol::FrameParser),
}

impl Parser {
    fn new(framing: Framing) -> Self {
        match framing {
            Framing::Meshtastic => Self::Meshtastic(frame::FrameParser::new()),
            Framing::Meshcore => Self::Meshcore(crate::meshcore::protocol::FrameParser::new()),
        }
    }

    /// The payloads it completed; a Meshtastic radio's console lines among
    /// them, first, as its log records.
    fn feed(&mut self, data: &[u8]) -> Vec<Vec<u8>> {
        match self {
            Self::Meshtastic(parser) => {
                let frames = parser.feed(data);
                let mut payloads: Vec<Vec<u8>> = parser
                    .lines()
                    .iter()
                    .filter_map(|line| console::logged(line))
                    .collect();
                payloads.extend(frames);
                payloads
            }
            Self::Meshcore(parser) => parser.feed(data),
        }
    }
}

fn encode(framing: Framing, payload: &[u8]) -> Option<Vec<u8>> {
    match framing {
        Framing::Meshtastic => frame::encode(payload),
        Framing::Meshcore => crate::meshcore::protocol::encode(payload),
    }
}

/// Connects to a Meshtastic radio.
pub async fn connect(transport: &Transport) -> io::Result<Link> {
    connect_framed(transport, Framing::Meshtastic).await
}

/// Connects to a radio that wraps its payloads as `framing` says.
pub async fn connect_framed(transport: &Transport, framing: Framing) -> io::Result<Link> {
    match transport {
        Transport::Tcp { host, port } => tcp::connect(host, *port, framing).await,
        Transport::Serial { path, baud } => serial::connect(path, *baud, framing).await,
        Transport::Usb { device, baud } => usb::connect(device.as_deref(), *baud, framing).await,
        Transport::Ble { address } => ble::connect(address, framing).await,
    }
}

/// Runs both halves of a byte stream until either fails.
fn spawn<S>(stream: S, name: &'static str, framing: Framing) -> Link
where
    S: AsyncRead + AsyncWrite + Send + 'static,
{
    let (tx, mut outgoing) = mpsc::unbounded_channel::<Vec<u8>>();
    let (incoming, rx) = mpsc::unbounded_channel::<Vec<u8>>();

    let task = tokio::spawn(async move {
        let (mut reader, mut writer) = tokio::io::split(stream);

        let read = async move {
            let mut buf = vec![0u8; 4096];
            let mut parser = Parser::new(framing);
            loop {
                match reader.read(&mut buf).await {
                    Ok(0) => {
                        tracing::warn!("{name}: connection closed");
                        break;
                    }
                    Ok(n) => {
                        for payload in parser.feed(&buf[..n]) {
                            tracing::trace!(len = payload.len(), "{name}: received frame");
                            if incoming.send(payload).is_err() {
                                return;
                            }
                        }
                    }
                    Err(error) => {
                        tracing::error!(%error, "{name}: read error");
                        break;
                    }
                }
            }
        };

        let write = async move {
            while let Some(payload) = outgoing.recv().await {
                let Some(framed) = encode(framing, &payload) else {
                    tracing::error!(len = payload.len(), "{name}: payload too long, dropped");
                    continue;
                };
                if let Err(error) = writer.write_all(&framed).await {
                    tracing::error!(%error, "{name}: write error");
                    break;
                }
                if let Err(error) = writer.flush().await {
                    tracing::error!(%error, "{name}: flush error");
                    break;
                }
                tracing::trace!(len = payload.len(), "{name}: sent frame");
            }
        };

        // Whichever half ends first takes the link down; dropping the other
        // closes `incoming`, which is how the owner sees the disconnect.
        tokio::select! {
            () = read => {},
            () = write => {},
        }
    });

    Link { tx, rx, task }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn payloads_cross_in_both_directions() {
        let (ours, mut radio) = tokio::io::duplex(1024);
        let mut link = spawn(ours, "test", Framing::Meshtastic);

        radio
            .write_all(&frame::encode(b"from radio").unwrap())
            .await
            .unwrap();
        assert_eq!(link.rx.recv().await.unwrap(), b"from radio");

        link.tx.send(b"to radio".to_vec()).unwrap();
        let mut buf = vec![0u8; frame::HEADER_SIZE + 8];
        radio.read_exact(&mut buf).await.unwrap();
        assert_eq!(buf, frame::encode(b"to radio").unwrap());
    }

    #[tokio::test]
    async fn its_console_comes_as_its_log() {
        use meshctl_proto::meshtastic::{FromRadio, from_radio::PayloadVariant};
        use prost::Message;

        let (ours, mut radio) = tokio::io::duplex(1024);
        let mut link = spawn(ours, "test", Framing::Meshtastic);
        radio
            .write_all(b"\x1b[32mINFO  \x1b[0m| ??:??:?? 0 [Main] booting\r\n")
            .await
            .unwrap();
        let payload = link.rx.recv().await.unwrap();
        let Some(PayloadVariant::LogRecord(record)) = FromRadio::decode(payload.as_slice())
            .unwrap()
            .payload_variant
        else {
            panic!("not a log record");
        };
        assert_eq!(
            (record.source.as_str(), record.message.as_str()),
            ("Main", "booting")
        );
    }

    fn tcp(host: &str, port: u16) -> Transport {
        Transport::Tcp {
            host: host.into(),
            port,
        }
    }

    fn serial(path: &str, baud: u32) -> Transport {
        Transport::Serial {
            path: path.into(),
            baud,
        }
    }

    fn usb(device: Option<&str>, baud: u32) -> Transport {
        Transport::Usb {
            device: device.map(str::to_owned),
            baud,
        }
    }

    #[test]
    fn where_the_radio_is_reads_as_written() {
        let cases = [
            ("192.168.1.10", tcp("192.168.1.10", 4403)),
            ("192.168.1.10:4404", tcp("192.168.1.10", 4404)),
            ("tcp://radio.lan", tcp("radio.lan", 4403)),
            ("tcp://radio.lan:5000/", tcp("radio.lan", 5000)),
            ("[::1]:4403", tcp("::1", 4403)),
            ("fe80::1", tcp("fe80::1", 4403)),
            ("/dev/ttyACM0", serial("/dev/ttyACM0", 115_200)),
            ("COM3", serial("COM3", 115_200)),
            ("com12@921600", serial("com12", 921_600)),
            (r"\\.\COM12", serial(r"\\.\COM12", 115_200)),
            ("serial://COM4", serial("COM4", 115_200)),
            (
                "serial:///dev/ttyUSB1@921600",
                serial("/dev/ttyUSB1", 921_600),
            ),
            ("usb", usb(None, 115_200)),
            ("usb://", usb(None, 115_200)),
            ("usb@921600", usb(None, 921_600)),
            ("usb://1A86:55D4", usb(Some("1a86:55d4"), 115_200)),
            ("usb://239a:8029@115200", usb(Some("239a:8029"), 115_200)),
            (
                "ble://aa:bb:cc:dd:ee:0f",
                Transport::Ble {
                    address: "AA:BB:CC:DD:EE:0F".into(),
                },
            ),
        ];
        for (written, expected) in cases {
            assert_eq!(written.parse::<Transport>().unwrap(), expected, "{written}");
        }
        for wrong in [
            "",
            "tcp://",
            "host:port",
            "serial://",
            "/dev/tty@fast",
            "COM3@fast",
            "usb://radio",
            "usb://1a86:55d",
            "usb@fast",
            "ble://radio",
            "ble://AA:BB:CC:DD:EE",
        ] {
            assert!(wrong.parse::<Transport>().is_err(), "{wrong}");
        }
    }

    #[test]
    fn it_reads_back_what_it_writes() {
        for transport in [
            tcp("radio.lan", 4403),
            serial("/dev/ttyACM0", 115_200),
            serial("COM3", 115_200),
            usb(None, 115_200),
            usb(Some("1a86:55d4"), 921_600),
            Transport::Ble {
                address: "AA:BB:CC:DD:EE:0F".into(),
            },
        ] {
            assert_eq!(
                transport.to_string().parse::<Transport>().unwrap(),
                transport
            );
        }
    }

    #[tokio::test]
    async fn the_link_closes_when_the_radio_goes() {
        let (ours, radio) = tokio::io::duplex(1024);
        let mut link = spawn(ours, "test", Framing::Meshtastic);
        drop(radio);
        assert!(link.rx.recv().await.is_none());
    }
}
