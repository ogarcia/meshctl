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
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};
use tokio::net::UdpSocket;

/// The port meshctl takes logs on, unless told another: syslog's own, 514,
/// takes privileges to listen on.
pub const DEFAULT_PORT: u16 = 5514;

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
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// The port it listens on, on every address: the radios have to reach
    /// it.
    pub port: u16,
    /// The address radios are told to send to, if meshctl cannot tell it
    /// itself: behind a container's or a router's NAT, the one outside.
    pub host: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            port: DEFAULT_PORT,
            host: None,
        }
    }
}

/// The radios that send meshctl their log, and what each said.
#[derive(Default)]
pub struct Logs {
    settings: Mutex<Settings>,
    /// Where it listens, while it does, and what does.
    socket: tokio::sync::Mutex<Option<(Arc<UdpSocket>, tokio::task::AbortHandle)>>,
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
                        ..Taken::default()
                    },
                );
            }
        }
        if by_syslog && let Err(why) = self.listen_for_logs().await {
            tracing::warn!(%why, "cannot take the radios' logs");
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
    /// its settings not known.
    async fn log_astray(&self, radio: RadioId, syslog: bool) -> Option<bool> {
        if self.link(radio) != meshctl_api::LinkState::Ready {
            return None;
        }
        let mesh = self.mesh(radio)?;
        if !syslog {
            return Some(!mesh.read(|state| debug_logs(&state.settings)));
        }
        let ours = self.log_address(radio).await?;
        let sends_to = mesh.read(|state| rsyslog_server(&state.settings));
        Some(sends_to.as_deref() != Some(ours.as_str()))
    }

    /// Listens for logs, if it does not yet.
    async fn listen_for_logs(&self) -> Result<(), String> {
        let mut socket = self.logs.socket.lock().await;
        if socket.is_some() {
            return Ok(());
        }
        let port = self.logs.settings().port;
        let bound = UdpSocket::bind(("0.0.0.0", port))
            .await
            .map_err(|err| format!("cannot listen on UDP port {port}: {err}"))?;
        let bound = Arc::new(bound);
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
        Ok(())
    }

    /// Stops listening for logs, if no radio sends meshctl its by syslog.
    async fn stop_listening_unless_taken(&self) {
        let mut socket = self.logs.socket.lock().await;
        if self.logs.taken().values().any(|taken| taken.syslog) {
            return;
        }
        if let Some((_, task)) = socket.take() {
            task.abort();
            tracing::info!("no longer taking the radios' logs by syslog");
        }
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
        if let Some(host) = settings.host {
            return Some(format!("{host}:{}", settings.port));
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
        Some(match here {
            IpAddr::V6(ip) => format!("[{ip}]:{}", settings.port),
            IpAddr::V4(ip) => format!("{ip}:{}", settings.port),
        })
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
        let (lines, last) = self
            .logs
            .taken()
            .get(&radio)
            .map(|taken| (taken.lines.iter().cloned().collect(), taken.last))
            .unwrap_or_default();
        let syslog = way == RadioLogWay::Syslog;
        let ours = if syslog {
            self.log_address(radio).await
        } else {
            None
        };
        let elsewhere = connected
            && if syslog {
                ours.is_some() && sends_to.as_deref() != ours.as_deref()
            } else {
                !debug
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
        let ours = self.log_address(radio).await;
        let kept = kept.map(|kept| kept.before);
        if enabled {
            if !networked {
                return Err(SettingsFailure::Unsupported);
            }
            let ours = ours.ok_or_else(|| SettingsFailure::Refused("NO_ADDRESS".into()))?;
            self.listen_for_logs()
                .await
                .map_err(SettingsFailure::Refused)?;
            // Where it sends it now, unless that is already meshctl: then
            // where it sent it before, as kept.
            let port = format!(":{}", self.logs.settings().port);
            let before = if current == ours || (kept.is_some() && current.ends_with(&port)) {
                kept.clone().unwrap_or_default()
            } else {
                current.clone()
            };
            self.keep_log(radio, SYSLOG, &before).await?;
            if current != ours
                && let Err(failure) = self.set_rsyslog_server(radio, &ours).await
            {
                self.unkeep_log(radio, SYSLOG, kept.as_deref()).await;
                return Err(failure);
            }
            tracing::info!(radio, to = %ours, before = %before, "radio sends its log to meshctl");
            return Ok(());
        }
        let Some(before) = kept else {
            return Ok(());
        };
        // Set elsewhere since: left as it is.
        if ours.as_deref() == Some(current.as_str()) {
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
        let kept = kept.map(|kept| kept.before);
        if enabled {
            let before = kept.clone().unwrap_or_else(|| on.to_string());
            self.keep_log(radio, API, &before).await?;
            if !on && let Err(failure) = self.set_debug_logs(radio, true).await {
                self.unkeep_log(radio, API, kept.as_deref()).await;
                return Err(failure);
            }
            tracing::info!(radio, "radio sends its log to meshctl on its link");
            return Ok(());
        }
        let Some(before) = kept else {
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

    /// Keeps that a radio's log is taken, so, and what it had before.
    async fn keep_log(
        &self,
        radio: RadioId,
        way: &str,
        before: &str,
    ) -> Result<(), SettingsFailure> {
        let kept = KeptLog {
            way: way.to_owned(),
            before: before.to_owned(),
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
        Ok(())
    }

    /// Puts back what was kept before taking it failed.
    async fn unkeep_log(&self, radio: RadioId, way: &str, kept: Option<&str>) {
        let _ = match kept {
            Some(before) => self.keep_log(radio, way, before).await,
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
