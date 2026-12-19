// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! What both pretend radios share: how they are started, their clients and
//! control port served, the time, and chance. Each radio is a binary of its
//! own, in `src/bin`; see the README.

pub mod api;
pub mod chats;
pub mod clock;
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
use std::sync::atomic::{AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{broadcast, watch};

/// What kind of thing a radio said: a closed list, for whoever inspects
/// it, a test among them, to pick what it waits for by.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Anything else it says, for people: only its `text`.
    Note,
    /// It listens: `port`, its clients'; `api`, its API's, if any.
    Ready,
    /// A client connected: `address`.
    Connected,
    /// A client's link ended: `reason`, `gone` (it closed it, or failed),
    /// `taken_over` (another connected, as a radio's own API closes the
    /// one before) or `radio_down` (it rebooted or powered off).
    Closed,
    /// A client asked for the configuration: `nonce`.
    ConfigAsked,
    /// What a client sent, whatever it was: `message`, as the radio's own
    /// format reads it, and `raw`, its bytes in hex.
    Received,
    /// A packet a client sent, taken: `of`, the `received` it was.
    Accepted,
    /// A packet a client sent, not taken: `of`, the `received` it was, and
    /// `reason`.
    Refused,
    /// What the radio answered a client about something it sent: `message`
    /// and `raw`, as for `received`.
    Answered,
    /// A packet the radio passes on to a client, heard: `message` and
    /// `raw`.
    Heard,
    /// The radio's queue to the air has room again, told to its clients:
    /// `free`.
    QueueFreed,
    /// The radio was changed through its API or a command.
    StateChanged,
    /// The radio went down or came back: `power`, `rebooting` (back by
    /// itself, after `seconds`), `off` (until turned on) or `on`.
    Power,
    /// A packet the radio published to its MQTT broker, its uplink on:
    /// `topic`, `packet_id`, `port`, and `raw`, the envelope in hex.
    Uplinked,
    /// Only over the stream: some were missed, from `from` to `to`, too
    /// many behind to be kept.
    Lagged,
}

/// Something a radio said it did, or saw done to it: printed on its output
/// and told to whoever follows its events.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
pub struct Said {
    /// Its number: one after another, from 1.
    pub n: u64,
    /// When, in seconds since the epoch.
    pub at: u32,
    /// When, in milliseconds since the radio started, steadily, whatever
    /// the clock does: to tell how long between two.
    pub t_ms: u64,
    pub kind: Kind,
    /// The client it is about, by the number its connection was given,
    /// from 1, if about one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client: Option<u64>,
    /// As it is printed, for people.
    pub text: String,
    /// What its kind says it has besides.
    #[serde(flatten)]
    #[schema(value_type = Object)]
    pub detail: serde_json::Map<String, serde_json::Value>,
}

/// How many of what it said are kept, for whoever comes to follow it late,
/// or follows it again, or asks for them: while it runs, and gone with it.
const KEPT: usize = 5_000;

/// What it said, one after another: those kept, and the next number.
struct Kept {
    next: u64,
    recent: VecDeque<Said>,
}

static SAID: LazyLock<broadcast::Sender<Said>> = LazyLock::new(|| broadcast::channel(1_024).0);
static RECENT: LazyLock<Mutex<Kept>> = LazyLock::new(|| {
    Mutex::new(Kept {
        next: 1,
        recent: VecDeque::with_capacity(KEPT),
    })
});

/// When the radio began, steadily: what `t_ms` counts from.
static STARTED: LazyLock<Instant> = LazyLock::new(Instant::now);

tokio::task_local! {
    /// The client a task serves, by its number: what it says is about it.
    static CLIENT: u64;
}

/// Says something the radio did, or saw done to it, for people.
pub fn said(text: String) {
    let _ = told(Kind::Note, serde_json::Value::Null, text);
}

/// Says something the radio did, or saw done to it, of its kind and with
/// what that kind has besides, an object: printed, kept, and told to
/// whoever follows its events. About the client the task serves, if any.
/// Its number, for what is said of it after.
pub fn told(kind: Kind, detail: serde_json::Value, text: String) -> u64 {
    println!("{text}");
    let detail = match detail {
        serde_json::Value::Object(detail) => detail,
        _ => serde_json::Map::new(),
    };
    let mut kept = RECENT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let one = Said {
        n: kept.next,
        at: now(),
        t_ms: u64::try_from(STARTED.elapsed().as_millis()).unwrap_or(u64::MAX),
        kind,
        client: CLIENT.try_with(|client| *client).ok(),
        text,
        detail,
    };
    let n = one.n;
    kept.next += 1;
    if kept.recent.len() == KEPT {
        kept.recent.pop_front();
    }
    kept.recent.push_back(one.clone());
    // Told while kept, so that whoever comes now gets it once, either way.
    let _ = SAID.send(one);
    n
}

/// Asked for what was said after one no longer kept: the first kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Forgotten {
    pub oldest: u64,
}

/// What the radio has said after the one numbered so, of those kept (all
/// of them if none is given), and what it says from now on; or, if some
/// after it are no longer kept, the first that is.
pub fn following(after: Option<u64>) -> Result<(Vec<Said>, broadcast::Receiver<Said>), Forgotten> {
    let kept = RECENT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let oldest = kept.recent.front().map_or(kept.next, |one| one.n);
    if let Some(after) = after
        && after.saturating_add(1) < oldest
    {
        return Err(Forgotten { oldest });
    }
    let past = kept
        .recent
        .iter()
        .filter(|one| after.is_none_or(|after| one.n > after))
        .cloned()
        .collect();
    Ok((past, SAID.subscribe()))
}

/// What the stream of events says when its follower fell so far behind
/// that some, from `from` to `to`, are no longer kept: numbered as the last
/// missed, to go on from it. Neither kept nor printed.
pub fn lagged(from: u64, to: u64) -> Said {
    let mut detail = serde_json::Map::new();
    detail.insert("from".into(), from.into());
    detail.insert("to".into(), to.into());
    Said {
        n: to,
        at: now(),
        t_ms: u64::try_from(STARTED.elapsed().as_millis()).unwrap_or(u64::MAX),
        kind: Kind::Lagged,
        client: None,
        text: format!("missed {from} to {to}, too far behind"),
        detail,
    }
}

/// As `println!`, and told to whoever follows the radio's events, for
/// people.
#[macro_export]
macro_rules! say {
    ($($arg:tt)*) => {
        $crate::said(::std::format!($($arg)*))
    };
}

/// As `say!`, of a kind and with what it has besides, as `json!` takes an
/// object: `tell!(ConfigAsked, {"nonce": nonce}, "asked, nonce {nonce}")`.
#[macro_export]
macro_rules! tell {
    ($kind:ident, $detail:tt, $($arg:tt)*) => {
        $crate::told(
            $crate::Kind::$kind,
            ::serde_json::json!($detail),
            ::std::format!($($arg)*),
        )
    };
}

/// Bytes as hex, as `raw` has them.
pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        })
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

/// When the radio began, in seconds since the epoch: as it started, or
/// last came back on; 0 before.
static BEGAN: AtomicU32 = AtomicU32::new(0);

/// Whether the radio is on, its clients' port open: off as it reboots or
/// is powered off.
static POWER: LazyLock<watch::Sender<bool>> = LazyLock::new(|| watch::channel(true).0);

/// How many times it has been taken down, so that a reboot's coming back
/// is only its own, not one from an earlier.
static DOWNS: AtomicU64 = AtomicU64::new(0);

/// Whether the radio is on.
pub fn powered() -> bool {
    *POWER.borrow()
}

/// Reboots the radio as a real one does: every client's link drops, its
/// port is closed, and after `down` it is back, its uptime from then.
pub fn reboot(down: Duration) {
    let down_at = DOWNS.fetch_add(1, Ordering::Relaxed) + 1;
    POWER.send_replace(false);
    tell!(
        Power,
        {"power": "rebooting", "seconds": down.as_secs_f64()},
        "rebooting, back in {:.1} s",
        down.as_secs_f64()
    );
    tokio::spawn(async move {
        tokio::time::sleep(down).await;
        // Unless taken down again meanwhile.
        if DOWNS.load(Ordering::Relaxed) == down_at {
            power_on();
        }
    });
}

/// What it is set to do after a while, by its turn: none pending if it is
/// not the last one set.
static PENDING: AtomicU64 = AtomicU64::new(0);

/// Reboots it after `seconds`, or powers it off (`down` none), as a
/// firmware's admin asks: a negative number calls off what was pending. A
/// later one takes the place of the one before.
pub fn later(seconds: i32, down: Option<Duration>) {
    let turn = PENDING.fetch_add(1, Ordering::Relaxed) + 1;
    let Ok(seconds) = u64::try_from(seconds) else {
        say!("what was pending, called off");
        return;
    };
    // None to run it after a while, as in a test: not done.
    let Ok(runtime) = tokio::runtime::Handle::try_current() else {
        return;
    };
    runtime.spawn(async move {
        tokio::time::sleep(Duration::from_secs(seconds)).await;
        if PENDING.load(Ordering::Relaxed) == turn {
            match down {
                Some(down) => reboot(down),
                None => power_off(),
            }
        }
    });
}

/// Powers the radio off: every client's link drops, its port is closed,
/// until it is turned on again.
pub fn power_off() {
    DOWNS.fetch_add(1, Ordering::Relaxed);
    POWER.send_replace(false);
    tell!(Power, {"power": "off"}, "powered off");
}

/// Turns the radio on, if it was off or rebooting: its port open again,
/// its uptime from now. Whether it was off.
pub fn power_on() -> bool {
    if powered() {
        return false;
    }
    BEGAN.store(now(), Ordering::Relaxed);
    POWER.send_replace(true);
    tell!(Power, {"power": "on"}, "on again");
    true
}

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
    let began = BEGAN.load(Ordering::Relaxed);
    now().saturating_sub(if began == 0 { now() } else { began })
}

/// When the radio last came on, in seconds since the epoch; 0 before it
/// first did.
pub fn began() -> u32 {
    BEGAN.load(Ordering::Relaxed)
}

/// What a radio is started with: `[--config <file>] [--ready-file <file>]
/// [--stable] [--clock <offset>] [port [api port]]`. The ports, given, win
/// over its file's. `--stable`, or `MESHCTL_FAKE_STABLE=1`, has it the same
/// radio every time on the same port, unless its file says who it is.
/// `--clock`, its clock so far off the host's, as its `clock` state says.
#[derive(Debug, Default)]
pub struct Started {
    /// The node's file, if any.
    pub config: Option<PathBuf>,
    /// Where to write the ports it listens on, as JSON, once it does: for
    /// whoever started it, a test, to know when it is ready, and where,
    /// when it was given port 0.
    pub ready_file: Option<PathBuf>,
    /// The port its clients reach it on.
    pub port: Option<u16>,
    /// The port its API listens on.
    pub api: Option<u16>,
    /// Whether it is the same radio every time on the same port, not one
    /// at random.
    pub stable: bool,
    /// How its clock starts, if told: so many seconds off the host's, or
    /// none of its own.
    pub clock: Option<Option<i64>>,
}

impl Started {
    /// The port it is the same radio on, if stable: the one it listens on.
    pub fn stable_on(&self, port: u16) -> Option<u16> {
        self.stable.then_some(port)
    }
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
    let mut started = started_with(std::env::args().skip(1))?;
    started.stable |= std::env::var("MESHCTL_FAKE_STABLE")
        .is_ok_and(|value| !matches!(value.as_str(), "" | "0" | "false" | "no"));
    Ok(started)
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
        } else if arg == "--ready-file" {
            started.ready_file = Some(args.next().ok_or("--ready-file needs a file")?.into());
        } else if let Some(file) = arg.strip_prefix("--ready-file=") {
            started.ready_file = Some(file.into());
        } else if arg == "--stable" {
            started.stable = true;
        } else if arg == "--clock" || arg.starts_with("--clock=") {
            let given = match arg.strip_prefix("--clock=") {
                Some(given) => given.to_owned(),
                None => args
                    .next()
                    .ok_or("--clock needs an offset, as -2h, or unset")?,
            };
            started.clock = Some(clock::offset(&serde_json::Value::String(given))?);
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
        return Err(
            "usage: [--config <file>] [--ready-file <file>] [--stable] [--clock <offset>] [port [api port]]".into(),
        );
    }
    Ok(started)
}

/// The port a radio's API listens on: the one it was started with, or its
/// file's, or the one after its own; none if the one given is 0. A radio
/// on port 0, any free port, has its API on any free one too, unless told.
pub fn api_port(started: Option<u16>, file: Option<u16>, port: u16) -> Option<u16> {
    match started.or(file) {
        Some(0) => None,
        Some(api) => Some(api),
        None if port == 0 => Some(0),
        None => Some(port.saturating_add(1)),
    }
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

/// A client's link, said closed as it ends, however it ends: by its
/// number, and why, unless said otherwise before.
struct Link {
    client: u64,
    address: std::net::SocketAddr,
    reason: Arc<Mutex<&'static str>>,
}

impl Drop for Link {
    fn drop(&mut self) {
        let (client, address) = (self.client, self.address);
        let reason = *self
            .reason
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // As about the client, though its task is over.
        CLIENT.sync_scope(client, || {
            tell!(
                Closed,
                {"address": address.to_string(), "reason": reason},
                "client {address} closed: {}",
                reason.replace('_', " ")
            );
        });
    }
}

/// Serves a radio: its clients on `port`, on every address (any free one if
/// 0), each handed to `serve`; and, given, its API. `banner` says which
/// radio it is, once it listens, and `ready_file`, given, gets the ports it
/// listens on then. With `one_client`, as a real radio's TCP API does, a
/// client connecting closes the one before; without, as a splitter would,
/// all are served at once. Each client has a number, from 1, which what is
/// said while serving it carries.
pub async fn run<S, F>(
    port: u16,
    api: Option<Api>,
    banner: &str,
    one_client: bool,
    ready_file: Option<&Path>,
    serve: S,
) -> Result<(), Box<dyn Error>>
where
    S: Fn(TcpStream) -> F,
    F: Future<Output = std::io::Result<()>> + Send + 'static,
{
    // Its uptime counts from now, and what it says too.
    BEGAN.store(now(), Ordering::Relaxed);
    LazyLock::force(&STARTED);
    let mut listener = TcpListener::bind(("0.0.0.0", port)).await?;
    let port = listener.local_addr()?.port();
    let mut power = POWER.subscribe();
    let api = match api {
        Some(Api {
            port,
            address,
            router,
        }) => {
            let api = TcpListener::bind((address, port)).await?;
            let port = api.local_addr()?.port();
            tokio::spawn(async move {
                let _ = axum::serve(api, router).await;
            });
            Some((address, port))
        }
        None => None,
    };
    let ports = serde_json::json!({"port": port, "api": api.map(|(_, port)| port)});
    if let Some(file) = ready_file {
        // Whole or not at all, for whoever waits for it to appear.
        let part = file.with_extension("part");
        std::fs::write(&part, ports.to_string())?;
        std::fs::rename(&part, file)?;
    }
    tell!(Ready, ports, "{banner} on port {port}");
    if let Some((address, port)) = api {
        say!("API on http://{address}:{port}/, its reference at /docs");
    }
    static NUMBERS: AtomicU64 = AtomicU64::new(1);
    let mut before: Option<(tokio::task::JoinHandle<()>, Arc<Mutex<&'static str>>)> = None;
    loop {
        let accepted = tokio::select! {
            accepted = listener.accept() => Some(accepted?),
            _ = power.wait_for(|on| !on) => None,
        };
        let Some((stream, address)) = accepted else {
            // Down: its port closed, as a radio rebooting or off has none,
            // until it is on again.
            drop(listener);
            let _ = power.wait_for(|on| *on).await;
            listener = TcpListener::bind(("0.0.0.0", port)).await?;
            continue;
        };
        if one_client
            && let Some((before, reason)) = before.take().filter(|(b, _)| !b.is_finished())
        {
            *reason
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = "taken_over";
            say!("client before closed, for {address}, as a radio's API does");
            before.abort();
        }
        let client = NUMBERS.fetch_add(1, Ordering::Relaxed);
        CLIENT.sync_scope(client, || {
            tell!(Connected, {"address": address.to_string()}, "client {address}");
        });
        CLIENTS.fetch_add(1, Ordering::Relaxed);
        let _ = CONNECTED.send(address.to_string());
        let reason = Arc::new(Mutex::new("gone"));
        let link = Link {
            client,
            address,
            reason: Arc::clone(&reason),
        };
        let serving = CLIENT.scope(client, serve(stream));
        let mut down = POWER.subscribe();
        let dropped = Arc::clone(&reason);
        let task = tokio::spawn(async move {
            let _counted = Counted;
            let _link = link;
            tokio::select! {
                served = serving => {
                    if let Err(error) = served {
                        say!("client {address} gone: {error}");
                    }
                }
                // Its link drops as the radio goes down.
                _ = down.wait_for(|on| !on) => {
                    *dropped
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner) = "radio_down";
                }
            }
        });
        before = Some((task, reason));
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
        // Any free port, the API too, unless told.
        assert_eq!(api_port(None, None, 0), Some(0));
        assert_eq!(api_port(Some(0), None, 0), None);
        assert_eq!(api_port(Some(7435), None, 0), Some(7435));
    }

    #[test]
    fn what_is_no_longer_kept_is_said_so_not_left_out() {
        let first = told(Kind::Note, serde_json::Value::Null, "first".into());
        // As many more as are kept, and one: the first and the one after it
        // gone, whether other tests say something meanwhile or not.
        for i in 0..=KEPT {
            tell!(StateChanged, {"i": i}, "one more");
        }
        // After one evicted: not those kept, as if nothing were missed.
        let Err(Forgotten { oldest }) = following(Some(first)) else {
            panic!("some after the first are no longer kept");
        };
        assert!(oldest > first + 1);
        // From the first kept on, all there.
        let (kept, _) = following(Some(oldest - 1)).expect("kept");
        assert_eq!(kept.first().map(|one| one.n), Some(oldest));
        assert!(kept.windows(2).all(|two| two[1].n == two[0].n + 1));
        // What a kind has besides goes with it.
        let one = kept
            .iter()
            .find(|one| one.kind == Kind::StateChanged)
            .unwrap();
        assert!(one.detail.contains_key("i"));
        assert_eq!(lagged(3, 9).n, 9);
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
        let started = started_with(args("--ready-file ready.json 0")).unwrap();
        assert_eq!(started.ready_file, Some(PathBuf::from("ready.json")));
        assert_eq!(started.port, Some(0));
        assert!(started_with(args("--ready-file")).is_err());
        let started = started_with(args("--stable 4242")).unwrap();
        assert!(started.stable);
        assert_eq!(started.stable_on(4242), Some(4242));
        assert_eq!(started_with(args("4242")).unwrap().stable_on(4242), None);
    }

    #[test]
    fn a_radio_is_started_with_its_clock_off() {
        assert_eq!(started_with(args("4242")).unwrap().clock, None);
        let started = started_with(args("--clock -2h 4242")).unwrap();
        assert_eq!(
            (started.clock, started.port),
            (Some(Some(-7200)), Some(4242))
        );
        assert_eq!(
            started_with(args("--clock=unset")).unwrap().clock,
            Some(None)
        );
        assert_eq!(
            started_with(args("--clock=+90")).unwrap().clock,
            Some(Some(90))
        );
        assert!(started_with(args("--clock")).is_err());
        assert!(started_with(args("--clock soon")).is_err());
    }
}
