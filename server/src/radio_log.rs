// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! Meshtastic radios' own logs, as meshctl takes them: by syslog, from a
//! radio reached over the network, whose API never sends it there; or on
//! its link, its debug logs on, from one plugged in by serial or USB.
//!
//! By syslog, a radio sends it where its `network.rsyslog_server` says, and
//! only one place: meshctl, asked to take it, sets it to itself, keeps
//! where it went before, passes on there what comes, and puts it back once
//! no longer asked. It listens only while some radio sends it its log. Each
//! line is told apart by the name the radio gives itself in it, its short
//! name and the last two bytes of its MAC address, which end its node
//! number: a radio behind a splitter sends it from an address meshctl does
//! not connect to. By where it comes from only when that says nothing.
//!
//! On its link, its `security.debug_log_api_enabled` turns them on, as it
//! was kept, and put back as it was: by cable, on its stream; by Bluetooth,
//! on a characteristic of its own, which the app passes on as the rest.
//! For now only, in an edit left open: saved, the firmware restarts for
//! it, and its link with it. Turned on again each time it comes back. By
//! cable, what it says as it starts comes too: it prints it on its console,
//! which its link reads as more of the same.
//!
//! A radio set otherwise since, to send it elsewhere or its debug logs off,
//! is said to be off at once, and forgotten a while later, left as it is.

use crate::radios::{Change, Radios, SettingsFailure, Whose};
use crate::store::KeptLog;
use meshctl_api::{LogLine, RadioId, RadioLog, RadioLogState, RadioLogWay};
use meshctl_core::link::Transport;
use meshctl_core::radio::Protocol;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};
use tokio::net::UdpSocket;

/// The port meshctl takes logs on first, unless given one: syslog's own,
/// 514, takes privileges to listen on.
pub const DEFAULT_PORT: u16 = 5514;

/// A port given that something else has: tried again after this long at
/// first, then twice as long each time, up to the longest.
const BUSY_FIRST: Duration = Duration::from_secs(60);
const BUSY_LONGEST: Duration = Duration::from_secs(15 * 60);

/// Syslog's own port, where a server given with none listens.
const SYSLOG_PORT: u16 = 514;

/// How many lines of each radio are kept, in memory only.
const KEPT: usize = 5_000;

/// How long a radio may say nothing before it is no longer said to be
/// sending: as long as it takes to start again, and then some.
const QUIET: Duration = Duration::from_secs(5 * 60);

/// How long a radio taken may be set to send its log elsewhere, or its
/// debug logs off, before meshctl forgets it was taken: longer than its
/// settings take to come in full as it starts again.
const ASTRAY: Duration = Duration::from_secs(2 * 60);

/// How often the radios taken are looked at for that.
const SWEEP: Duration = Duration::from_secs(30);

/// The longest datagram taken: the firmware's lines are far shorter.
const DATAGRAM: usize = 4_096;

/// How the ways are kept.
const SYSLOG: &str = "syslog";
const API: &str = "api";

/// Where meshctl takes logs by syslog.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Settings {
    /// The port it listens on, on every address, if given: kept to, as it
    /// is given to be reached at, as through a container's, even while
    /// something else has it. If not, the one the radios were told, else
    /// [`DEFAULT_PORT`], else any free.
    pub port: Option<u16>,
    /// The address radios are told to send to, `host` or `host:port`, if
    /// meshctl cannot tell it itself: behind a container's or a router's
    /// NAT, the one outside. Without a port, the one it listens on.
    pub host: Option<String>,
}

/// A port given that something else has.
#[derive(Debug, Clone, Copy)]
struct Busy {
    port: u16,
    /// How long it waits to try again.
    wait: Duration,
    /// Until when.
    until: Instant,
}

/// Why meshctl does not listen for logs.
#[derive(Debug)]
enum Unheard {
    /// The port it was given is something else's.
    Busy(u16),
    /// Nowhere at all.
    Failed(String),
}

/// The radios that send meshctl their log, and what each said.
#[derive(Default)]
pub struct Logs {
    settings: Mutex<Settings>,
    /// Where it listens, while it does, and what does.
    socket: tokio::sync::Mutex<Option<(Arc<UdpSocket>, tokio::task::AbortHandle)>>,
    /// The port, while it listens; 0 while not.
    port: AtomicU16,
    /// The port given, while something else has it.
    busy: Mutex<Option<Busy>>,
    taken: Mutex<HashMap<RadioId, Taken>>,
}

/// A radio that sends meshctl its log.
#[derive(Default)]
struct Taken {
    /// Whether by syslog.
    syslog: bool,
    /// By syslog, where it sent it before: passed on there. Empty if
    /// nowhere.
    before: String,
    /// The same, its address once looked up.
    relay: Option<SocketAddr>,
    /// By syslog, where meshctl had it send it: empty if not known.
    ours: String,
    lines: VecDeque<LogLine>,
    /// When it last said something.
    last: Option<Instant>,
    /// Since when it is set to send it elsewhere, or its debug logs off.
    astray: Option<Instant>,
}

impl Logs {
    fn settings(&self) -> Settings {
        self.settings
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn taken(&self) -> std::sync::MutexGuard<'_, HashMap<RadioId, Taken>> {
        self.taken.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn busy(&self) -> std::sync::MutexGuard<'_, Option<Busy>> {
        self.busy.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The port it listens on, if it does.
    fn port(&self) -> Option<u16> {
        Some(self.port.load(Ordering::Relaxed)).filter(|port| *port != 0)
    }

    /// Keeps a line of a radio's, if its log is taken that way: whether it was.
    fn keep(&self, radio: RadioId, syslog: bool, line: &LogLine) -> bool {
        let mut taken = self.taken();
        let Some(taken) = taken.get_mut(&radio).filter(|taken| taken.syslog == syslog) else {
            return false;
        };
        if taken.lines.len() == KEPT {
            taken.lines.pop_front();
        }
        taken.lines.push_back(line.clone());
        taken.last = Some(Instant::now());
        true
    }

    /// Whether a radio's log is taken on its link, by cable or Bluetooth.
    pub fn on_link(&self, radio: RadioId) -> bool {
        self.taken().get(&radio).is_some_and(|taken| !taken.syslog)
    }

    /// A line a radio's link brought, its debug logs on: kept if its log
    /// is taken, and then to be told.
    pub fn linked(&self, radio: RadioId, record: meshctl_core::mesh::LogRecord) -> Option<LogLine> {
        let level = match record.level.as_str() {
            "TRACE" => "DEBUG",
            "UNSET" => "INFO",
            level => level,
        };
        let line = LogLine {
            at: crate::store::now(),
            level: level.to_owned(),
            source: record.source,
            text: record.message.trim_end().to_owned(),
        };
        self.keep(radio, false, &line).then_some(line)
    }
}

/// A line as the firmware writes it, RFC 5424: `<pri>1 - host app - - -
/// BOM[uptime]: text`. Its level, the name the radio gives itself, the
/// thread that said it, and what it said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parsed {
    pub level: &'static str,
    pub host: String,
    pub source: String,
    pub text: String,
}

/// Reads a line, as the firmware writes it or near enough; none if it is no
/// syslog line.
pub fn parse(datagram: &str) -> Option<Parsed> {
    let rest = datagram.strip_prefix('<')?;
    let (priority, rest) = rest.split_once('>')?;
    let priority: u32 = priority.parse().ok()?;
    let level = match priority & 7 {
        0..=2 => "CRITICAL",
        3 => "ERROR",
        4 => "WARNING",
        5 | 6 => "INFO",
        _ => "DEBUG",
    };
    // Version, time, host, app, process, message id, data: the last three
    // the firmware leaves out, as `-`.
    let mut fields = rest.splitn(7, ' ');
    let _version = fields.next()?;
    let _time = fields.next()?;
    let host = fields.next()?.to_owned();
    let source = fields.next()?.to_owned();
    let _process = fields.next()?;
    let _id = fields.next()?;
    let rest = fields.next()?;
    let message = rest.strip_prefix("- ").unwrap_or(rest);
    let message = message.trim_start_matches('\u{feff}').trim_start();
    // How long it has been on, which is no use once it is known when it
    // came.
    let text = match message.strip_prefix('[').and_then(|m| m.split_once("]: ")) {
        Some((uptime, text)) if uptime.chars().all(|c| c.is_ascii_digit()) => text,
        _ => message,
    };
    Some(Parsed {
        level,
        host,
        source: if source == "-" { String::new() } else { source },
        text: text.trim_end().to_owned(),
    })
}

/// The last two bytes of a radio's number, as the name it gives itself
/// ends: `Shortname_abcd`, `Meshtastic_abcd`.
pub fn tail_of(host: &str) -> Option<u32> {
    let (_, tail) = host.rsplit_once('_')?;
    (tail.len() == 4)
        .then(|| u32::from_str_radix(tail, 16).ok())
        .flatten()
}

/// What a radio is set to send its log to: as written, `host` or
/// `host:port`.
fn rsyslog_server(settings: &meshctl_core::mesh::Settings) -> Option<String> {
    settings
        .config
        .network
        .as_ref()
        .map(|network| network.rsyslog_server.trim().to_owned())
}

/// Whether a radio's debug logs go to its clients.
fn debug_logs(settings: &meshctl_core::mesh::Settings) -> bool {
    settings
        .config
        .security
        .as_ref()
        .is_some_and(|security| security.debug_log_api_enabled)
}

/// How a radio would send its log, as meshctl reaches it.
fn way_of(address: &str) -> RadioLogWay {
    match address.parse::<Transport>() {
        Ok(Transport::Serial { .. } | Transport::Usb { .. }) => RadioLogWay::Api,
        Ok(Transport::Ble { .. }) => RadioLogWay::Bluetooth,
        _ => RadioLogWay::Syslog,
    }
}

/// A host and its port, if it has one: `host:port`, `[v6]:port`; a bare
/// IPv6 address has none.
fn host_and_port(address: &str) -> (&str, Option<u16>) {
    if let Some(rest) = address.strip_prefix('[') {
        return match rest.split_once("]:") {
            Some((host, port)) => (host, port.parse().ok()),
            None => (rest.trim_end_matches(']'), None),
        };
    }
    match address.split_once(':') {
        Some((host, port)) if !port.contains(':') => match port.parse() {
            Ok(port) => (host, Some(port)),
            Err(_) => (address, None),
        },
        _ => (address, None),
    }
}

/// A host and a port, as a radio takes them: an IPv6 address in brackets.
fn joined(host: &str, port: u16) -> String {
    if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

impl Radios {
    /// Takes the logs of the radios that send meshctl theirs, as kept: it
    /// listens for them if any does by syslog.
    pub async fn take_logs(&self, settings: Settings) -> anyhow::Result<()> {
        *self
            .logs
            .settings
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = settings;
        let kept = self.store.radio_logs().await?;
        let by_syslog = kept.iter().any(|(_, kept)| kept.way == SYSLOG);
        {
            let mut taken = self.logs.taken();
            for (radio, kept) in kept {
                let syslog = kept.way == SYSLOG;
                taken.insert(
                    radio,
                    Taken {
                        syslog,
                        before: if syslog { kept.before } else { String::new() },
                        ours: if syslog { kept.ours } else { String::new() },
                        ..Taken::default()
                    },
                );
            }
        }
        if by_syslog {
            let _ = self.listen_for_logs(false).await;
        }
        let radios = self.clone();
        tokio::spawn(async move {
            let mut every = tokio::time::interval(SWEEP);
            loop {
                tokio::select! {
                    _ = every.tick() => radios.sweep_logs().await,
                    () = radios.stopped() => return,
                }
            }
        });
        Ok(())
    }

    /// Forgets the logs of the radios set otherwise for a while: to send it
    /// elsewhere, or their debug logs off. Each is left as it is.
    async fn sweep_logs(&self) {
        let by_syslog = self.logs.taken().values().any(|taken| taken.syslog);
        if by_syslog && self.logs.port().is_none() {
            let _ = self.listen_for_logs(false).await;
        }
        let taken: Vec<(RadioId, bool)> = self
            .logs
            .taken()
            .iter()
            .map(|(radio, taken)| (*radio, taken.syslog))
            .collect();
        for (radio, syslog) in taken {
            let astray = self.log_astray(radio, syslog).await;
            let forget = {
                let mut taken = self.logs.taken();
                let Some(taken) = taken.get_mut(&radio) else {
                    continue;
                };
                match astray {
                    Some(true) => taken.astray.get_or_insert_with(Instant::now).elapsed() >= ASTRAY,
                    Some(false) => {
                        taken.astray = None;
                        false
                    }
                    // Not connected: as it was.
                    None => false,
                }
            };
            if forget && self.forget_log(radio).await.is_ok() {
                tracing::info!(radio, "radio set otherwise: its log no longer taken");
            }
        }
    }

    /// Whether a radio taken is set otherwise since: to send its log
    /// elsewhere by syslog, or its debug logs off. None if not connected,
    /// its settings not known. By syslog, one still sending it where
    /// meshctl had it, which is not where it is reached now, as on another
    /// port, is set anew.
    async fn log_astray(&self, radio: RadioId, syslog: bool) -> Option<bool> {
        if self.link(radio) != meshctl_api::LinkState::Ready {
            return None;
        }
        let mesh = self.mesh(radio)?;
        if !syslog {
            return Some(!mesh.read(|state| debug_logs(&state.settings)));
        }
        let ours = self.log_address(radio).await?;
        let sends_to = mesh
            .read(|state| rsyslog_server(&state.settings))
            .unwrap_or_default();
        if sends_to == ours {
            return Some(false);
        }
        let was = self.logs.taken().get(&radio)?.ours.clone();
        if was.is_empty() || sends_to != was {
            return Some(true);
        }
        match self.set_rsyslog_server(radio, &ours).await {
            Ok(()) => {
                tracing::info!(radio, from = %was, to = %ours, "meshctl reached elsewhere: radio set anew");
                self.keep_ours(radio, &ours).await;
            }
            Err(error) => tracing::warn!(radio, ?error, "cannot set the radio anew"),
        }
        Some(false)
    }

    /// Keeps where meshctl has a radio send its log now.
    async fn keep_ours(&self, radio: RadioId, ours: &str) {
        let kept = match self.store.radio_log(radio).await {
            Ok(Some(kept)) => kept,
            _ => return,
        };
        let kept = KeptLog {
            ours: ours.to_owned(),
            ..kept
        };
        if self.store.set_radio_log(radio, &kept).await.is_ok()
            && let Some(taken) = self.logs.taken().get_mut(&radio)
        {
            ours.clone_into(&mut taken.ours);
        }
    }

    /// Listens for logs, if it does not yet: on the port given, kept to,
    /// tried again only every so often while something else has it, unless
    /// `asked`; or on any. Its port.
    async fn listen_for_logs(&self, asked: bool) -> Result<u16, Unheard> {
        let mut socket = self.logs.socket.lock().await;
        if let Some(port) = self.logs.port().filter(|_| socket.is_some()) {
            return Ok(port);
        }
        let bound = match self.logs.settings().port {
            Some(port) => self.bind_given(port, asked).await?,
            None => self.bind_any().await.map_err(Unheard::Failed)?,
        };
        let port = bound
            .local_addr()
            .map_err(|err| Unheard::Failed(err.to_string()))?
            .port();
        let bound = Arc::new(bound);
        self.logs.port.store(port, Ordering::Relaxed);
        tracing::info!(port, "taking the radios' logs by syslog");
        let radios = self.clone();
        let listening = Arc::clone(&bound);
        let task = tokio::spawn(async move {
            let mut buffer = vec![0u8; DATAGRAM];
            loop {
                let (size, from) = tokio::select! {
                    got = listening.recv_from(&mut buffer) => match got {
                        Ok(got) => got,
                        // As when what it sent somewhere was refused.
                        Err(_) => continue,
                    },
                    () = radios.stopped() => return,
                };
                radios.log_heard(&listening, &buffer[..size], from).await;
            }
        });
        *socket = Some((bound, task.abort_handle()));
        Ok(port)
    }

    /// The port given, unless something else has it: then tried again
    /// later, each time later still.
    async fn bind_given(&self, port: u16, asked: bool) -> Result<UdpSocket, Unheard> {
        let waiting = (*self.logs.busy()).filter(|busy| busy.port == port);
        if !asked && waiting.is_some_and(|busy| Instant::now() < busy.until) {
            return Err(Unheard::Busy(port));
        }
        match UdpSocket::bind(("0.0.0.0", port)).await {
            Ok(bound) => {
                *self.logs.busy() = None;
                Ok(bound)
            }
            Err(err) => {
                let wait = waiting.map_or(BUSY_FIRST, |busy| (busy.wait * 2).min(BUSY_LONGEST));
                tracing::warn!(
                    port,
                    %err,
                    retry_in = wait.as_secs(),
                    "cannot take the radios' logs on the UDP port given"
                );
                *self.logs.busy() = Some(Busy {
                    port,
                    wait,
                    until: Instant::now() + wait,
                });
                Err(Unheard::Busy(port))
            }
        }
    }

    /// With no port given, the one the radios were told, so that they need
    /// not be set anew; else the first, else any the system has free.
    async fn bind_any(&self) -> Result<UdpSocket, String> {
        let mut ports: Vec<u16> = Vec::new();
        // Told a port of meshctl's host, given, that is not this one's.
        let told = self
            .logs
            .settings()
            .host
            .and_then(|host| host_and_port(&host).1);
        if told.is_none() {
            for taken in self.logs.taken().values().filter(|taken| taken.syslog) {
                if let Some(port) = host_and_port(&taken.ours).1
                    && !ports.contains(&port)
                {
                    ports.push(port);
                }
            }
        }
        if !ports.contains(&DEFAULT_PORT) {
            ports.push(DEFAULT_PORT);
        }
        for port in &ports {
            match UdpSocket::bind(("0.0.0.0", *port)).await {
                Ok(bound) => return Ok(bound),
                Err(err) => {
                    tracing::info!(port, %err, "cannot take the radios' logs on this UDP port")
                }
            }
        }
        let bound = UdpSocket::bind(("0.0.0.0", 0))
            .await
            .map_err(|err| format!("cannot listen on any UDP port: {err}"))?;
        tracing::info!(
            instead_of = ?ports,
            port = bound.local_addr().map(|here| here.port()).unwrap_or_default(),
            "taking the radios' logs on a UDP port the system had free"
        );
        Ok(bound)
    }

    /// Stops listening for logs, if no radio sends meshctl its by syslog.
    async fn stop_listening_unless_taken(&self) {
        let mut socket = self.logs.socket.lock().await;
        if self.logs.taken().values().any(|taken| taken.syslog) {
            return;
        }
        if let Some((_, task)) = socket.take() {
            task.abort();
            self.logs.port.store(0, Ordering::Relaxed);
            tracing::info!("no longer taking the radios' logs by syslog");
        }
        *self.logs.busy() = None;
    }

    /// A line come by syslog, kept as the radio's that sent it, if it is one
    /// taken, told, and passed on where it went before.
    async fn log_heard(&self, socket: &UdpSocket, datagram: &[u8], from: SocketAddr) {
        let Some(parsed) = std::str::from_utf8(datagram).ok().and_then(parse) else {
            return;
        };
        let Some(radio) = self.log_sender(&parsed.host, from.ip()).await else {
            return;
        };
        let line = LogLine {
            at: crate::store::now(),
            level: parsed.level.to_owned(),
            source: parsed.source,
            text: parsed.text,
        };
        if !self.logs.keep(radio, true, &line) {
            return;
        }
        let relay = self.logs.taken().get(&radio).and_then(|taken| {
            (!taken.before.is_empty()).then(|| (taken.before.clone(), taken.relay))
        });
        self.tell(Change::RadioLog(radio, line));
        if let Some((before, relay)) = relay {
            let to = match relay {
                Some(to) => Some(to),
                None => self.look_up_relay(radio, &before).await,
            };
            if let Some(to) = to.filter(|to| !self.is_ours(socket, *to)) {
                let _ = socket.send_to(datagram, to).await;
            }
        }
    }

    /// Where a radio sent its log before, looked up once.
    async fn look_up_relay(&self, radio: RadioId, before: &str) -> Option<SocketAddr> {
        let with_port = if before.contains(':') {
            before.to_owned()
        } else {
            format!("{before}:{SYSLOG_PORT}")
        };
        let found = tokio::net::lookup_host(with_port).await.ok()?.next()?;
        if let Some(taken) = self.logs.taken().get_mut(&radio) {
            taken.relay = Some(found);
        }
        Some(found)
    }

    /// Whether passing a line on there would send it back here.
    fn is_ours(&self, socket: &UdpSocket, to: SocketAddr) -> bool {
        let Ok(here) = socket.local_addr() else {
            return true;
        };
        to.port() == here.port()
            && (to.ip().is_loopback() || to.ip().is_unspecified() || to.ip() == here.ip())
    }

    /// The radio taken by syslog a line comes from: by the name it gives
    /// itself, and where it comes from when that is not enough.
    async fn log_sender(&self, host: &str, from: IpAddr) -> Option<RadioId> {
        let taken: Vec<RadioId> = self
            .logs
            .taken()
            .iter()
            .filter(|(_, taken)| taken.syslog)
            .map(|(radio, _)| *radio)
            .collect();
        let tail = tail_of(host);
        let mut named = Vec::new();
        for radio in &taken {
            let num = self
                .mesh(*radio)
                .and_then(|mesh| mesh.read(|state| state.local.as_ref().map(|l| l.num)));
            if tail.is_some() && num.map(|num| num & 0xffff) == tail {
                named.push(*radio);
            }
        }
        if named.len() == 1 {
            return named.first().copied();
        }
        let candidates = if named.is_empty() { &taken } else { &named };
        for radio in candidates {
            if self.radio_ip(*radio).await == Some(from) {
                return Some(*radio);
            }
        }
        // Named alike, and none from where meshctl reaches it: the first.
        named.first().copied()
    }

    /// Where meshctl reaches a radio on the network, if it does so by an
    /// address.
    async fn radio_ip(&self, radio: RadioId) -> Option<IpAddr> {
        let record = self.store.radio(radio).await.ok()??;
        match record.settings.address.parse::<Transport>().ok()? {
            Transport::Tcp { host, .. } => host.parse().ok(),
            _ => None,
        }
    }

    /// Where a radio is to send its log to reach meshctl, `host:port`: as
    /// given, or this machine's address on the way to the radio, or on the
    /// way out by default for a radio reached otherwise. Nothing is sent to
    /// find it.
    async fn log_address(&self, radio: RadioId) -> Option<String> {
        let settings = self.logs.settings();
        // The one it listens on; or that it will: the one given, else the
        // one the radio was told, else the first.
        let port = self.logs.port().or(settings.port).unwrap_or_else(|| {
            self.logs
                .taken()
                .get(&radio)
                .and_then(|taken| host_and_port(&taken.ours).1)
                .unwrap_or(DEFAULT_PORT)
        });
        if let Some(host) = settings.host {
            let (host, told) = host_and_port(&host);
            return Some(joined(host, told.unwrap_or(port)));
        }
        let record = self.store.radio(radio).await.ok()??;
        let toward = match record.settings.address.parse::<Transport>().ok()? {
            Transport::Tcp { host, port } => tokio::net::lookup_host((host.as_str(), port))
                .await
                .ok()?
                .next()?,
            _ => SocketAddr::from(([192, 0, 2, 1], 9)),
        };
        let probe = UdpSocket::bind(if toward.is_ipv4() {
            "0.0.0.0:0"
        } else {
            "[::]:0"
        })
        .await
        .ok()?;
        probe.connect(toward).await.ok()?;
        let here = probe.local_addr().ok()?.ip();
        Some(joined(&here.to_string(), port))
    }

    /// How a radio sends its log, as kept, or as it would.
    async fn log_way(&self, radio: RadioId, kept: Option<&KeptLog>) -> RadioLogWay {
        let by_address = match self.store.radio(radio).await {
            Ok(Some(record)) => way_of(&record.settings.address),
            _ => RadioLogWay::Syslog,
        };
        match kept.map(|kept| kept.way.as_str()) {
            Some(SYSLOG) => RadioLogWay::Syslog,
            // On its link: by cable, or by Bluetooth, as it is reached.
            Some(_) if by_address == RadioLogWay::Bluetooth => RadioLogWay::Bluetooth,
            Some(_) => RadioLogWay::Api,
            None => by_address,
        }
    }

    /// A Meshtastic radio's log, as meshctl takes it, and how the radio
    /// sends it.
    pub async fn radio_log(&self, radio: RadioId) -> Result<RadioLog, SettingsFailure> {
        let mesh = self.mesh(radio).ok_or(SettingsFailure::NoSuchRadio)?;
        if self.protocol(radio) != Some(Protocol::Meshtastic) {
            return Err(SettingsFailure::Unsupported);
        }
        let kept = self
            .store
            .radio_log(radio)
            .await
            .map_err(SettingsFailure::Failed)?;
        let way = self.log_way(radio, kept.as_ref()).await;
        let connected = self.link(radio) == meshctl_api::LinkState::Ready;
        let (sends_to, networked, debug) = mesh.read(|state| {
            let networked = state
                .settings
                .metadata
                .as_ref()
                .is_none_or(|m| m.has_wifi || m.has_ethernet);
            let sends_to = connected.then(|| rsyslog_server(&state.settings)).flatten();
            (sends_to, networked, debug_logs(&state.settings))
        });
        let (lines, last, was) = self
            .logs
            .taken()
            .get(&radio)
            .map(|taken| {
                (
                    taken.lines.iter().cloned().collect(),
                    taken.last,
                    taken.ours.clone(),
                )
            })
            .unwrap_or_default();
        let syslog = way == RadioLogWay::Syslog;
        let ours = if syslog {
            self.log_address(radio).await
        } else {
            None
        };
        let elsewhere = connected
            && if syslog {
                ours.is_some()
                    && sends_to.as_deref() != ours.as_deref()
                    && (was.is_empty() || sends_to.as_deref() != Some(was.as_str()))
            } else {
                !debug
            };
        let taken_by_syslog = kept.as_ref().is_some_and(|kept| kept.way == SYSLOG);
        let port_busy = if taken_by_syslog && self.logs.port().is_none() {
            (*self.logs.busy()).map(|busy| busy.port)
        } else {
            None
        };
        // Set otherwise since: off, as it will be once forgotten.
        let state = match &kept {
            None => RadioLogState::Off,
            Some(_) if elsewhere => RadioLogState::Off,
            Some(_) if last.is_some_and(|last| last.elapsed() < QUIET) => RadioLogState::Receiving,
            Some(_) => RadioLogState::Waiting,
        };
        let before = kept
            .filter(|kept| !elsewhere && kept.way == SYSLOG && !kept.before.is_empty())
            .map(|kept| kept.before);
        Ok(RadioLog {
            state,
            way,
            possible: match way {
                RadioLogWay::Syslog => networked,
                RadioLogWay::Api | RadioLogWay::Bluetooth => true,
            },
            sends_to: sends_to.filter(|s| syslog && !s.is_empty()),
            ours,
            before,
            lines,
            port_busy,
        })
    }

    /// Has a Meshtastic radio send meshctl its log, keeping what it had
    /// before, or puts that back: the radio starts again either way, if it
    /// is set anew.
    pub async fn change_radio_log(
        &self,
        radio: RadioId,
        enabled: bool,
    ) -> Result<(), SettingsFailure> {
        let mesh = self.configurable(radio)?;
        let kept = self
            .store
            .radio_log(radio)
            .await
            .map_err(SettingsFailure::Failed)?;
        match self.log_way(radio, kept.as_ref()).await {
            RadioLogWay::Syslog => self.change_syslog(radio, &mesh, kept, enabled).await,
            RadioLogWay::Api | RadioLogWay::Bluetooth => {
                self.change_debug_logs(radio, &mesh, kept, enabled).await
            }
        }
    }

    /// By syslog: the radio set to send it to meshctl, where it sent it
    /// before kept; or set back to send it there.
    async fn change_syslog(
        &self,
        radio: RadioId,
        mesh: &meshctl_core::radio::Mesh,
        kept: Option<KeptLog>,
        enabled: bool,
    ) -> Result<(), SettingsFailure> {
        let (current, networked) = mesh.read(|state| {
            let networked = state
                .settings
                .metadata
                .as_ref()
                .is_none_or(|m| m.has_wifi || m.has_ethernet);
            (
                rsyslog_server(&state.settings).unwrap_or_default(),
                networked,
            )
        });
        // Where meshctl had it send it, if it did, and knows.
        let was = kept
            .as_ref()
            .map(|kept| kept.ours.clone())
            .unwrap_or_default();
        if enabled {
            if !networked {
                return Err(SettingsFailure::Unsupported);
            }
            // Listening first: where the radio reaches meshctl is known only
            // then, its port with no port given.
            let port = self
                .listen_for_logs(true)
                .await
                .map_err(|unheard| match unheard {
                    Unheard::Busy(port) => SettingsFailure::PortBusy(port),
                    Unheard::Failed(why) => SettingsFailure::Refused(why),
                })?;
            let Some(ours) = self.log_address(radio).await else {
                self.stop_listening_unless_taken().await;
                return Err(SettingsFailure::Refused("NO_ADDRESS".into()));
            };
            // Where it sends it now, unless that is already meshctl: then
            // where it sent it before, as kept. Kept before meshctl knew where
            // it had it send it: by its port.
            let ours_before = kept.is_some()
                && if was.is_empty() {
                    current.ends_with(&format!(":{port}"))
                } else {
                    current == was
                };
            let before = if current == ours || ours_before {
                kept.as_ref()
                    .map(|kept| kept.before.clone())
                    .unwrap_or_default()
            } else {
                current.clone()
            };
            self.keep_log(radio, SYSLOG, &before, &ours).await?;
            if current != ours
                && let Err(failure) = self.set_rsyslog_server(radio, &ours).await
            {
                self.unkeep_log(radio, kept).await;
                return Err(failure);
            }
            tracing::info!(radio, to = %ours, before = %before, "radio sends its log to meshctl");
            return Ok(());
        }
        let Some(before) = kept.map(|kept| kept.before) else {
            return Ok(());
        };
        // Set elsewhere since: left as it is.
        let ours = self.log_address(radio).await;
        if ours.as_deref() == Some(current.as_str()) || (!was.is_empty() && current == was) {
            self.set_rsyslog_server(radio, &before).await?;
        }
        self.forget_log(radio).await?;
        tracing::info!(radio, back_to = %before, "radio no longer sends its log to meshctl");
        Ok(())
    }

    /// A radio whose log is taken on its link, back: its debug logs on
    /// again for now, if it started again with them off, as it saved them.
    pub(crate) async fn debug_logs_again(&self, radio: RadioId) {
        let off = self
            .mesh(radio)
            .is_some_and(|mesh| !mesh.read(|state| debug_logs(&state.settings)));
        if !off {
            return;
        }
        match self.set_debug_logs(radio, true).await {
            Ok(()) => tracing::info!(radio, "radio back: its debug logs on again, for now"),
            Err(error) => {
                tracing::warn!(radio, ?error, "cannot turn the radio's debug logs on again")
            }
        }
    }

    /// On its link: the radio's debug logs on, whether they were kept; or
    /// back as they were. For now only, neither saved nor restarted for.
    async fn change_debug_logs(
        &self,
        radio: RadioId,
        mesh: &meshctl_core::radio::Mesh,
        kept: Option<KeptLog>,
        enabled: bool,
    ) -> Result<(), SettingsFailure> {
        let on = mesh.read(|state| debug_logs(&state.settings));
        if enabled {
            let before = kept
                .as_ref()
                .map_or_else(|| on.to_string(), |kept| kept.before.clone());
            self.keep_log(radio, API, &before, "").await?;
            if !on && let Err(failure) = self.set_debug_logs(radio, true).await {
                self.unkeep_log(radio, kept).await;
                return Err(failure);
            }
            tracing::info!(radio, "radio sends its log to meshctl on its link");
            return Ok(());
        }
        let Some(before) = kept.map(|kept| kept.before) else {
            return Ok(());
        };
        if on && before == "false" {
            self.set_debug_logs(radio, false).await?;
        }
        self.forget_log(radio).await?;
        tracing::info!(
            radio,
            "radio no longer sends its log to meshctl on its link"
        );
        Ok(())
    }

    /// Keeps that a radio's log is taken, so, what it had before, and by
    /// syslog where meshctl had it send it.
    async fn keep_log(
        &self,
        radio: RadioId,
        way: &str,
        before: &str,
        ours: &str,
    ) -> Result<(), SettingsFailure> {
        let kept = KeptLog {
            way: way.to_owned(),
            before: before.to_owned(),
            ours: ours.to_owned(),
        };
        self.store
            .set_radio_log(radio, &kept)
            .await
            .map_err(SettingsFailure::Failed)?;
        let mut taken = self.logs.taken();
        let taken = taken.entry(radio).or_default();
        taken.syslog = way == SYSLOG;
        taken.before = if taken.syslog {
            before.to_owned()
        } else {
            String::new()
        };
        taken.relay = None;
        taken.astray = None;
        ours.clone_into(&mut taken.ours);
        Ok(())
    }

    /// Puts back what was kept before taking it failed.
    async fn unkeep_log(&self, radio: RadioId, kept: Option<KeptLog>) {
        let _ = match kept {
            Some(kept) => {
                self.keep_log(radio, &kept.way, &kept.before, &kept.ours)
                    .await
            }
            None => self.forget_log(radio).await,
        };
    }

    /// Forgets that a radio's log is taken, and what it said.
    async fn forget_log(&self, radio: RadioId) -> Result<(), SettingsFailure> {
        self.store
            .forget_radio_log(radio)
            .await
            .map_err(SettingsFailure::Failed)?;
        self.logs.taken().remove(&radio);
        self.stop_listening_unless_taken().await;
        Ok(())
    }

    async fn set_rsyslog_server(&self, radio: RadioId, to: &str) -> Result<(), SettingsFailure> {
        let values = BTreeMap::from([("rsyslog_server".to_owned(), serde_json::json!(to))]);
        self.change_section(radio, Whose::Radio, "config.network", &values, None)
            .await
            .map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Radios taking logs as given, none of them connected.
    async fn taking(settings: Settings) -> Radios {
        let radios = Radios::start(crate::store::Store::in_memory().await)
            .await
            .unwrap();
        radios.take_logs(settings).await.unwrap();
        radios
    }

    /// A UDP port something else has, any the system had free.
    fn something_else() -> (std::net::UdpSocket, u16) {
        let socket = std::net::UdpSocket::bind(("0.0.0.0", 0)).unwrap();
        let port = socket.local_addr().unwrap().port();
        (socket, port)
    }

    #[tokio::test]
    async fn a_port_given_is_kept_to_and_tried_again_later() {
        let (other, port) = something_else();
        let radios = taking(Settings {
            port: Some(port),
            host: None,
        })
        .await;
        assert!(matches!(radios.listen_for_logs(false).await, Err(Unheard::Busy(p)) if p == port));
        let busy = (*radios.logs.busy()).unwrap();
        assert_eq!(busy.wait, BUSY_FIRST);
        // Free now, but not tried again before its time, unless asked.
        drop(other);
        assert!(matches!(
            radios.listen_for_logs(false).await,
            Err(Unheard::Busy(_))
        ));
        assert_eq!(radios.listen_for_logs(true).await.unwrap(), port);
        assert!(radios.logs.busy().is_none());
        assert_eq!(radios.logs.port(), Some(port));
    }

    #[tokio::test]
    async fn a_port_given_is_waited_for_longer_each_time() {
        let (_other, port) = something_else();
        let radios = taking(Settings {
            port: Some(port),
            host: None,
        })
        .await;
        let mut waits = Vec::new();
        for _ in 0..6 {
            let _ = radios.listen_for_logs(true).await;
            waits.push((*radios.logs.busy()).unwrap().wait.as_secs());
        }
        assert_eq!(waits, [60, 120, 240, 480, 900, 900]);
    }

    #[tokio::test]
    async fn with_no_port_given_the_radios_own_is_taken_again() {
        let (other, port) = something_else();
        drop(other);
        let radios = taking(Settings::default()).await;
        radios.logs.taken().insert(
            7,
            Taken {
                syslog: true,
                ours: format!("192.168.1.66:{port}"),
                ..Taken::default()
            },
        );
        assert_eq!(radios.listen_for_logs(false).await.unwrap(), port);
    }

    #[test]
    fn a_line_is_read_as_the_firmware_writes_it() {
        let line =
            "<15>1 - ZERO_abcd Router - - - \u{feff}[1234]: Received routing from=0x1, id=0x2\n";
        assert_eq!(
            parse(line),
            Some(Parsed {
                level: "DEBUG",
                host: "ZERO_abcd".into(),
                source: "Router".into(),
                text: "Received routing from=0x1, id=0x2".into(),
            })
        );
        let warning = parse("<12>1 - Meshtastic_00ff Meshtastic - - -  [5]: Low battery").unwrap();
        assert_eq!(warning.level, "WARNING");
        assert_eq!(warning.text, "Low battery");
        assert_eq!(tail_of(&warning.host), Some(0x00ff));
        assert_eq!(parse("not a syslog line"), None);
    }

    #[test]
    fn a_host_is_told_with_its_port() {
        assert_eq!(host_and_port("192.168.1.10"), ("192.168.1.10", None));
        assert_eq!(
            host_and_port("192.168.1.10:6000"),
            ("192.168.1.10", Some(6000))
        );
        assert_eq!(host_and_port("logs.home:514"), ("logs.home", Some(514)));
        assert_eq!(host_and_port("fe80::1"), ("fe80::1", None));
        assert_eq!(host_and_port("[fe80::1]"), ("fe80::1", None));
        assert_eq!(host_and_port("[fe80::1]:6000"), ("fe80::1", Some(6000)));
        assert_eq!(host_and_port("host:port"), ("host:port", None));
        assert_eq!(host_and_port(""), ("", None));
        assert_eq!(joined("192.168.1.10", 5514), "192.168.1.10:5514");
        assert_eq!(joined("fe80::1", 5514), "[fe80::1]:5514");
    }

    #[test]
    fn a_name_ends_with_its_number() {
        assert_eq!(tail_of("ZERO_abcd"), Some(0xabcd));
        assert_eq!(tail_of("Short_name_0a0b"), Some(0x0a0b));
        assert_eq!(tail_of("ZERO"), None);
        assert_eq!(tail_of("ZERO_abc"), None);
    }

    #[test]
    fn the_way_follows_how_meshctl_reaches_it() {
        assert_eq!(way_of("192.168.1.10:4403"), RadioLogWay::Syslog);
        assert_eq!(way_of("/dev/ttyACM0"), RadioLogWay::Api);
        assert_eq!(way_of("usb://"), RadioLogWay::Api);
        assert_eq!(way_of("ble://AA:BB:CC:DD:EE:FF"), RadioLogWay::Bluetooth);
    }

    #[test]
    fn a_record_on_the_link_is_kept_only_if_taken() {
        let logs = Logs::default();
        let record = meshctl_core::mesh::LogRecord {
            level: "TRACE".into(),
            source: "Router".into(),
            message: "hello\n".into(),
            time: 0,
        };
        assert_eq!(logs.linked(1, record.clone()), None);
        // Taken by syslog, what its link brings is not its log.
        logs.taken().insert(
            1,
            Taken {
                syslog: true,
                ..Taken::default()
            },
        );
        assert_eq!(logs.linked(1, record.clone()), None);
        logs.taken().insert(1, Taken::default());
        let line = logs.linked(1, record).unwrap();
        assert_eq!(
            (line.level.as_str(), line.text.as_str()),
            ("DEBUG", "hello")
        );
    }
}
