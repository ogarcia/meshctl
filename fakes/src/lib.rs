// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! What both pretend radios share: how they are started, their clients and
//! control port served, the time, and chance. Each radio is a binary of its
//! own, in `src/bin`; see the README.

pub mod api;
pub mod chats;
pub mod commands;
pub mod names;
pub mod scenarios;
pub mod stories;

use serde::de::DeserializeOwned;
use std::collections::VecDeque;
use std::error::Error;
use std::future::Future;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, AtomicU64, AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::broadcast;

/// Something a radio said it did, or saw done to it: printed on its output
/// and told to whoever follows its events.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
pub struct Said {
    /// When, in seconds since the epoch.
    pub at: u32,
    pub text: String,
}

/// Something said, with its number: one after another, from 1.
pub type Numbered = (u64, Said);

/// How many of what it said are kept, for whoever comes to follow it late,
/// or follows it again: while it runs, and gone with it.
const KEPT: usize = 500;

/// What it said, each with its number, one after another: those kept, and
/// the next number.
struct Kept {
    next: u64,
    recent: VecDeque<Numbered>,
}

static SAID: LazyLock<broadcast::Sender<Numbered>> = LazyLock::new(|| broadcast::channel(256).0);
static RECENT: LazyLock<Mutex<Kept>> = LazyLock::new(|| {
    Mutex::new(Kept {
        next: 1,
        recent: VecDeque::with_capacity(KEPT),
    })
});

/// Says something the radio did, or saw done to it: printed, kept, and
/// told to whoever follows its events.
pub fn said(text: String) {
    println!("{text}");
    let mut kept = RECENT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let one = (kept.next, Said { at: now(), text });
    kept.next += 1;
    if kept.recent.len() == KEPT {
        kept.recent.pop_front();
    }
    kept.recent.push_back(one.clone());
    // Told while kept, so that whoever comes now gets it once, either way.
    let _ = SAID.send(one);
}

/// What the radio has said after the one numbered so, of those kept (all
/// of them if none is given), and what it says from now on.
pub fn following(after: Option<u64>) -> (Vec<Numbered>, broadcast::Receiver<Numbered>) {
    let kept = RECENT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let past = kept
        .recent
        .iter()
        .filter(|(n, _)| after.is_none_or(|after| *n > after))
        .cloned()
        .collect();
    (past, SAID.subscribe())
}

/// As `println!`, and told to whoever follows the radio's events.
#[macro_export]
macro_rules! say {
    ($($arg:tt)*) => {
        $crate::said(::std::format!($($arg)*))
    };
}

static CLIENTS: AtomicUsize = AtomicUsize::new(0);
static CONNECTED: LazyLock<broadcast::Sender<String>> = LazyLock::new(|| broadcast::channel(16).0);

/// The clients that connect from now on, by their address.
pub fn connecting() -> broadcast::Receiver<String> {
    CONNECTED.subscribe()
}

/// How many clients the radio has now.
pub fn clients() -> usize {
    CLIENTS.load(Ordering::Relaxed)
}

/// A number from 0 up to, not including, `below`: not for secrets, only so
/// that answers come at their own time.
pub fn random(below: u64) -> u64 {
    static STATE: AtomicU64 = AtomicU64::new(0);
    let mut x = STATE.load(Ordering::Relaxed);
    if x == 0 {
        x = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0x2545_f491, |d| d.as_nanos() as u64)
            | 1;
    }
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    STATE.store(x, Ordering::Relaxed);
    x % below.max(1)
}

/// Now, in seconds since the epoch.
pub fn now() -> u32 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u32::try_from(d.as_secs()).unwrap_or(u32::MAX))
}

/// When the radio began, in seconds since the epoch.
static BEGAN: LazyLock<u32> = LazyLock::new(now);

/// How many channel slots the radio has: eight on a Meshtastic radio, as
/// many as its firmware says on a MeshCore one. One radio a process.
static SLOTS: AtomicU8 = AtomicU8::new(8);

/// Sets how many channel slots the radio has, before it starts.
pub fn set_slots(slots: u8) {
    SLOTS.store(slots.max(1), Ordering::Relaxed);
}

/// How many channel slots the radio has.
pub fn slots() -> u8 {
    SLOTS.load(Ordering::Relaxed)
}

/// Its last slot, as the slots are said: `0 to 7`.
pub fn slot_range() -> String {
    format!("0 to {}", slots() - 1)
}

/// How long the radio has run, in seconds.
pub fn uptime() -> u32 {
    now().saturating_sub(*BEGAN)
}

/// What a radio is started with: `[--config <file>] [port [api port]]`.
/// The ports, given, win over its file's.
#[derive(Debug, Default)]
pub struct Started {
    /// The node's file, if any.
    pub config: Option<PathBuf>,
    /// The port its clients reach it on.
    pub port: Option<u16>,
    /// The port its API listens on.
    pub api: Option<u16>,
}

/// The radio's command line, as a client of one running: `do [--api
/// host:port] <line>`, a command, said to its API, what it did printed; or,
/// with no line, each line read in, as a script, `#` for what is not said.
/// Its API on this machine, its default port, if none is given. Whether it
/// was so started, and what it ends with: 0 if all was done, 1 if not.
pub fn command_line(default_api: u16) -> Option<i32> {
    let mut args = std::env::args().skip(1).peekable();
    if args.peek().map(String::as_str) != Some("do") {
        return None;
    }
    args.next();
    let mut api = format!("127.0.0.1:{default_api}");
    let mut words = Vec::new();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--api" => match args.next() {
                Some(address) => api = address,
                None => {
                    eprintln!("--api needs host:port");
                    return Some(1);
                }
            },
            _ => words.push(arg),
        }
    }
    let lines: Vec<String> = if words.is_empty() {
        std::io::stdin().lines().map_while(Result::ok).collect()
    } else {
        // As a shell left them: what had spaces, quoted again, but what
        // brings its own quotes.
        vec![
            words
                .iter()
                .map(|w| {
                    if w.contains(' ') && !w.contains('"') {
                        format!("\"{w}\"")
                    } else {
                        w.clone()
                    }
                })
                .collect::<Vec<_>>()
                .join(" "),
        ]
    };
    let mut code = 0;
    for line in lines
        .iter()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
    {
        match command(&api, line) {
            Ok(said) => println!("{said}"),
            Err(wrong) => {
                eprintln!("{line}: {wrong}");
                code = 1;
            }
        }
    }
    Some(code)
}

/// A line said to a radio's API, as `POST /command`: what it did, or why
/// not.
fn command(api: &str, line: &str) -> Result<String, String> {
    use std::io::{Read, Write};
    let body = serde_json::json!({ "line": line }).to_string();
    let mut stream = std::net::TcpStream::connect(api)
        .map_err(|error| format!("no radio's API at {api}: {error}"))?;
    write!(
        stream,
        "POST /command HTTP/1.1\r\nHost: {api}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .map_err(|error| error.to_string())?;
    let mut answer = String::new();
    stream
        .read_to_string(&mut answer)
        .map_err(|error| error.to_string())?;
    let (head, body) = answer.split_once("\r\n\r\n").unwrap_or((&answer, ""));
    let status = head.split_whitespace().nth(1).unwrap_or_default();
    let body: serde_json::Value = serde_json::from_str(body).unwrap_or_default();
    match (status, &body["said"], &body["error"]) {
        ("200", serde_json::Value::String(said), _) => Ok(said.clone()),
        (_, _, serde_json::Value::String(error)) => Err(error.clone()),
        (status, _, _) => Err(format!("the API answered {status}")),
    }
}

/// What this radio was started with.
pub fn started() -> Result<Started, Box<dyn Error>> {
    started_with(std::env::args().skip(1))
}

fn started_with(args: impl IntoIterator<Item = String>) -> Result<Started, Box<dyn Error>> {
    let mut started = Started::default();
    let mut ports = Vec::new();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        if arg == "--config" {
            started.config = Some(args.next().ok_or("--config needs a file")?.into());
        } else if let Some(file) = arg.strip_prefix("--config=") {
            started.config = Some(file.into());
        } else {
            ports.push(
                arg.parse::<u16>()
                    .map_err(|_| format!("not a port: {arg}"))?,
            );
        }
    }
    let mut ports = ports.into_iter();
    started.port = ports.next();
    started.api = ports.next();
    if ports.next().is_some() {
        return Err("usage: [--config <file>] [port [api port]]".into());
    }
    Ok(started)
}

/// The port a radio's API listens on: the one it was started with, or its
/// file's, or the one after its own; none if that is 0.
pub fn api_port(started: Option<u16>, file: Option<u16>, port: u16) -> Option<u16> {
    let api = started.or(file).unwrap_or(port.saturating_add(1));
    (api != 0).then_some(api)
}

/// A node's file, read: TOML, saying what is wrong with it and where if it
/// is not one.
pub fn read<T: DeserializeOwned>(file: &Path) -> Result<T, Box<dyn Error>> {
    let text =
        std::fs::read_to_string(file).map_err(|error| format!("{}: {error}", file.display()))?;
    toml::from_str(&text).map_err(|error| format!("{}: {error}", file.display()).into())
}

/// Where a radio's API listens, and what it is.
pub struct Api {
    pub port: u16,
    /// On this machine only, unless told otherwise.
    pub address: IpAddr,
    pub router: axum::Router,
}

/// A client counted while its link lives: let go of as it ends, or as it is
/// closed for a newer one.
struct Counted;

impl Drop for Counted {
    fn drop(&mut self) {
        CLIENTS.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Serves a radio: its clients on `port`, on every address, each handed to
/// `serve`; and, given, its API. `banner` says which radio it is, once it
/// listens. With `one_client`, as a real radio's TCP API does, a client
/// connecting closes the one before; without, as a splitter would, all are
/// served at once.
pub async fn run<S, F>(
    port: u16,
    api: Option<Api>,
    banner: &str,
    one_client: bool,
    serve: S,
) -> Result<(), Box<dyn Error>>
where
    S: Fn(TcpStream) -> F,
    F: Future<Output = std::io::Result<()>> + Send + 'static,
{
    // Its uptime counts from now.
    LazyLock::force(&BEGAN);
    let listener = TcpListener::bind(("0.0.0.0", port)).await?;
    say!("{banner}");
    if let Some(Api {
        port,
        address,
        router,
    }) = api
    {
        let api = TcpListener::bind((address, port)).await?;
        say!("API on http://{address}:{port}/, its reference at /docs");
        tokio::spawn(async move {
            let _ = axum::serve(api, router).await;
        });
    }
    let mut before: Option<tokio::task::JoinHandle<()>> = None;
    loop {
        let (stream, address) = listener.accept().await?;
        if one_client && let Some(before) = before.take().filter(|b| !b.is_finished()) {
            say!("client before closed, for {address}, as a radio's API does");
            before.abort();
        }
        say!("client {address}");
        CLIENTS.fetch_add(1, Ordering::Relaxed);
        let _ = CONNECTED.send(address.to_string());
        let serving = serve(stream);
        before = Some(tokio::spawn(async move {
            let _counted = Counted;
            if let Err(error) = serving.await {
                say!("client {address} gone: {error}");
            }
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn the_api_is_on_the_port_after_the_radios_unless_told() {
        assert_eq!(api_port(None, None, 4403), Some(4404));
        assert_eq!(api_port(None, Some(7435), 4403), Some(7435));
        assert_eq!(api_port(Some(9000), Some(7435), 4403), Some(9000));
        assert_eq!(api_port(None, Some(0), 4403), None);
        assert_eq!(api_port(Some(0), None, 4403), None);
    }

    #[test]
    fn a_radio_is_started_with_a_file_and_its_ports() {
        let started = started_with(args("--config lab.toml 4242 7435")).unwrap();
        assert_eq!(started.config, Some(PathBuf::from("lab.toml")));
        assert_eq!((started.port, started.api), (Some(4242), Some(7435)));
        let started = started_with(args("4242")).unwrap();
        assert_eq!(
            (started.config, started.port, started.api),
            (None, Some(4242), None)
        );
        assert!(
            started_with(args("--config=lab.toml"))
                .unwrap()
                .port
                .is_none()
        );
        assert!(started_with(args("--config")).is_err());
        assert!(started_with(args("lab")).is_err());
        assert!(started_with(args("1 2 3")).is_err());
    }
}
