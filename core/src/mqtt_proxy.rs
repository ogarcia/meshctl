// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! A Meshtastic radio's MQTT through meshctl, as through any client: with
//! its MQTT module's `proxy_to_client_enabled` on, the radio never reaches
//! its broker itself, network or not (MQTT.cpp). What it would publish it
//! hands its client instead, as a `MqttClientProxyMessage`, and takes from
//! it, the same way, what the broker sends.
//!
//! So meshctl connects to the broker its MQTT module names, with its user
//! and password, or the firmware's defaults when it names none; publishes
//! what the radio hands it; subscribes to what the radio would, linked
//! itself (`sendSubscriptions`): `{root}/2/e/{channel}/+` for each channel
//! with its downlink on, and `{root}/2/e/PKI/+` then; and hands the radio
//! whatever comes. Nothing of it is opened or read here: the radio does
//! that, and drops what it would drop.
//!
//! It is linked while the radio is, and set so; again when how it is set
//! changes, as it is read again; and again a while after a failure.

use crate::mesh::{Event, LinkState, MeshState, MqttProxy, MqttProxyState};
use crate::mqtt;
use crate::radio::Mesh;
use meshctl_proto::meshtastic::{
    self as pb, MqttClientProxyMessage, ToRadio, config, module_config, mqtt_client_proxy_message,
    to_radio,
};
use prost::Message;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::mpsc;
use tokio::time::{Instant, timeout};

/// The broker the firmware uses unless told, its user and password, and
/// its root.
const DEFAULT_SERVER: &str = "mqtt.meshtastic.org";
const DEFAULT_USERNAME: &str = "meshdev";
const DEFAULT_PASSWORD: &str = "large4cats";
const DEFAULT_ROOT: &str = "msh";

/// The ports the firmware takes when the address says none.
const PORT: u16 = 1883;
const PORT_TLS: u16 = 8883;

/// How long the broker may go without hearing from meshctl: it pings twice
/// in that while, and takes the broker for gone after half as long again
/// without a word from it.
const KEEP_ALIVE: Duration = Duration::from_secs(60);

/// How long reaching the broker may take, TLS and all.
const CONNECT_WAIT: Duration = Duration::from_secs(15);

/// How many messages from the radio may wait to be published, while the
/// broker is being reached: those after are dropped, as the firmware drops
/// the oldest of its own queue.
const WAITING: usize = 64;

/// The first wait before trying a failed broker again, doubled on each
/// failure up to the last.
const RETRY_MIN: Duration = Duration::from_secs(5);
const RETRY_MAX: Duration = Duration::from_secs(300);

/// How often how the radio is set is looked at again, besides on every
/// sync: a change seen late is still seen.
const LOOK: Duration = Duration::from_secs(30);

/// The broker and what to subscribe to, as the radio is set: what a link
/// is made for, and made again for when it changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Broker {
    host: String,
    port: u16,
    tls: bool,
    /// Whether the broker's certificate is checked, over TLS.
    checked: bool,
    username: String,
    password: String,
    /// Who meshctl is to the broker: the radio's id, as the firmware's
    /// own link, said to be meshctl, so that neither takes the other's
    /// place on a broker that has both. Each link adds a few characters
    /// of its own, as two meshctl may link the same radio, through a
    /// splitter, and would take each other's place otherwise.
    client_id: String,
    topics: Vec<String>,
}

impl Broker {
    fn name(&self) -> String {
        format!("{}:{}", self.host, self.port)
    }
}

/// The broker a radio would reach through its client, as its settings say:
/// none unless its MQTT module is on and set to go through it, and some
/// channel has its uplink or downlink on, or it reports to the map.
pub(crate) fn wanted(state: &MeshState) -> Option<Broker> {
    let local = state.local.as_ref()?;
    let Some(module_config::PayloadVariant::Mqtt(mqtt)) = state
        .settings
        .modules
        .get("mqtt")
        .and_then(|m| m.payload_variant.as_ref())
    else {
        return None;
    };
    if !mqtt.enabled || !mqtt.proxy_to_client_enabled {
        return None;
    }
    let channels: Vec<&pb::ChannelSettings> = state
        .settings
        .channels
        .values()
        .filter(|c| c.role != pb::channel::Role::Disabled as i32)
        .filter_map(|c| c.settings.as_ref())
        .collect();
    if !mqtt.map_reporting_enabled
        && !channels
            .iter()
            .any(|c| c.uplink_enabled || c.downlink_enabled)
    {
        return None;
    }
    // Its user and password only with an address of its own, as the
    // firmware's PubSubConfig.
    let (address, username, password) = if mqtt.address.is_empty() {
        (DEFAULT_SERVER, DEFAULT_USERNAME, DEFAULT_PASSWORD)
    } else {
        (
            mqtt.address.as_str(),
            mqtt.username.as_str(),
            mqtt.password.as_str(),
        )
    };
    let port = if mqtt.tls_enabled { PORT_TLS } else { PORT };
    let (host, port) = host_and_port(address, port);
    let root = if mqtt.root.is_empty() {
        DEFAULT_ROOT
    } else {
        &mqtt.root
    };
    let lora = state.settings.config.lora.as_ref();
    let mut topics: Vec<String> = channels
        .iter()
        .filter(|c| c.downlink_enabled)
        .map(|c| {
            let name = if c.name.is_empty() {
                preset_name(lora)
            } else {
                &c.name
            };
            format!("{root}/2/e/{name}/+")
        })
        .collect();
    if !topics.is_empty() {
        topics.push(format!("{root}/2/e/PKI/+"));
    }
    Some(Broker {
        host,
        port,
        tls: mqtt.tls_enabled,
        // Only over TLS: a link without is not made again for it.
        checked: !mqtt.tls_enabled || !state.mqtt_unchecked,
        username: username.to_owned(),
        password: password.to_owned(),
        client_id: format!("!{:08x}-meshctl", local.num),
        topics,
    })
}

/// `host[:port]`, as the firmware's parseHostAndPort: the port after the
/// first colon, if there is one and it is a port; `port` otherwise.
fn host_and_port(address: &str, port: u16) -> (String, u16) {
    match address.split_once(':') {
        Some((host, given)) if !host.is_empty() => (
            host.to_owned(),
            given.parse().ok().filter(|&p| p > 0).unwrap_or(port),
        ),
        _ => (address.to_owned(), port),
    }
}

/// A channel with no name goes by its preset's, as the firmware names it
/// (DisplayFormatters): `Custom` without one.
#[allow(deprecated)]
fn preset_name(lora: Option<&config::LoRaConfig>) -> &'static str {
    use config::lo_ra_config::ModemPreset as P;
    let Some(lora) = lora.filter(|l| l.use_preset) else {
        return "Custom";
    };
    match P::try_from(lora.modem_preset) {
        Ok(P::LongFast) => "LongFast",
        Ok(P::LongSlow) => "LongSlow",
        Ok(P::LongModerate) => "LongMod",
        Ok(P::LongTurbo) => "LongTurbo",
        Ok(P::MediumSlow) => "MediumSlow",
        Ok(P::MediumFast) => "MediumFast",
        Ok(P::MediumTurbo) => "MediumTurbo",
        Ok(P::ShortSlow) => "ShortSlow",
        Ok(P::ShortFast) => "ShortFast",
        Ok(P::ShortTurbo) => "ShortTurbo",
        Ok(P::LiteFast) => "LiteFast",
        Ok(P::LiteSlow) => "LiteSlow",
        Ok(P::NarrowFast) => "NarrowFast",
        Ok(P::NarrowSlow) => "NarrowSlow",
        Ok(P::TinyFast) => "TinyFast",
        Ok(P::TinySlow) => "TinySlow",
        _ => "Invalid",
    }
}

/// What a link's task tells: connected and subscribed, a message from the
/// broker, or failed, and ended.
#[derive(Debug)]
enum Happened {
    Connected,
    Message {
        topic: String,
        retain: bool,
        payload: Vec<u8>,
    },
    Failed {
        error: String,
        /// Refused for the broker's certificate.
        untrusted: bool,
    },
}

/// A link to the broker, made and kept by a task of its own: what to
/// publish goes to it, already written, and what happens comes from it.
/// Dropped, the task leaves the broker.
struct Task {
    out: mpsc::Sender<Vec<u8>>,
    happened: mpsc::Receiver<Happened>,
}

impl Task {
    fn start(broker: &Broker) -> Self {
        // Within the 23 characters every broker takes.
        let client = format!(
            "{}-{:04x}",
            broker.client_id,
            crate::radio::nonce() & 0xffff
        );
        let (out, outgoing) = mpsc::channel(WAITING);
        let (told, happened) = mpsc::channel(WAITING);
        tokio::spawn(link(broker.clone(), client, outgoing, told));
        Self { out, happened }
    }
}

/// The link to a broker, wanted as the radio is set; its task while it
/// runs, and when to start it again, after a failure.
struct Linked {
    broker: Broker,
    task: Option<Task>,
    retry_at: Option<Instant>,
    retry: Duration,
}

impl Linked {
    fn new(broker: Broker) -> Self {
        Self {
            broker,
            task: None,
            retry_at: None,
            retry: RETRY_MIN,
        }
    }

    /// What the link does next, started if it is not; nothing while
    /// waiting to try again.
    async fn next(&mut self) -> Happened {
        if let Some(at) = self.retry_at {
            tokio::time::sleep_until(at).await;
            self.retry_at = None;
        }
        let task = self.task.get_or_insert_with(|| Task::start(&self.broker));
        task.happened.recv().await.unwrap_or(Happened::Failed {
            error: "the link ended".into(),
            untrusted: false,
        })
    }
}

/// A link's task: reaches the broker, over TLS if set, and talks to it
/// until it fails, telling how; or until its [`Task`] is dropped.
async fn link(
    broker: Broker,
    client: String,
    mut outgoing: mpsc::Receiver<Vec<u8>>,
    told: mpsc::Sender<Happened>,
) {
    let served = tokio::select! {
        biased;
        served = serve(&broker, &client, &mut outgoing, &told) => served,
        () = told.closed() => return,
    };
    if let Err(error) = served {
        let _ = told.send(failed(&error)).await;
    }
}

/// How a link failed, telling a certificate not trusted apart.
fn failed(error: &std::io::Error) -> Happened {
    let untrusted = error
        .get_ref()
        .and_then(|e| e.downcast_ref::<rustls::Error>())
        .is_some_and(|e| matches!(e, rustls::Error::InvalidCertificate(_)));
    Happened::Failed {
        error: error.to_string(),
        untrusted,
    }
}

/// Reaches the broker, over TLS if set, and talks to it.
async fn serve(
    broker: &Broker,
    client: &str,
    outgoing: &mut mpsc::Receiver<Vec<u8>>,
    told: &mpsc::Sender<Happened>,
) -> std::io::Result<()> {
    let late = || std::io::Error::new(std::io::ErrorKind::TimedOut, "no answer");
    let tcp = timeout(
        CONNECT_WAIT,
        TcpStream::connect((broker.host.as_str(), broker.port)),
    )
    .await
    .map_err(|_| late())??;
    if !broker.tls {
        return talk(tcp, broker, client, outgoing, told).await;
    }
    let name = rustls::pki_types::ServerName::try_from(broker.host.clone())
        .map_err(std::io::Error::other)?;
    let tls = tokio_rustls::TlsConnector::from(tls_config(broker.checked));
    let stream = timeout(CONNECT_WAIT, tls.connect(name, tcp))
        .await
        .map_err(|_| late())??;
    talk(stream, broker, client, outgoing, told).await
}

/// Connects and subscribes on a stream open to the broker, then publishes
/// what comes to publish, tells what comes from the broker, and pings it;
/// until either fails, the broker says nothing for too long, or there is
/// nothing more to publish, as the link is dropped.
async fn talk<S: AsyncRead + AsyncWrite + Unpin>(
    mut stream: S,
    broker: &Broker,
    client: &str,
    outgoing: &mut mpsc::Receiver<Vec<u8>>,
    told: &mpsc::Sender<Happened>,
) -> std::io::Result<()> {
    let login = mqtt::connect(client, &broker.username, &broker.password, KEEP_ALIVE);
    mqtt::open(&mut stream, &login, &broker.topics).await?;
    if told.send(Happened::Connected).await.is_err() {
        return Ok(());
    }
    let (mut reader, mut writer) = tokio::io::split(stream);
    let (ack, mut acks) = mpsc::unbounded_channel();
    let reading = async {
        loop {
            let (first, body) = timeout(KEEP_ALIVE * 3 / 2, mqtt::read(&mut reader))
                .await
                .map_err(|_| {
                    std::io::Error::new(std::io::ErrorKind::TimedOut, "the broker said nothing")
                })??;
            let Some(publish) = mqtt::published(first, &body) else {
                continue;
            };
            if let Some(id) = publish.id {
                let _ = ack.send(id);
            }
            let message = Happened::Message {
                topic: publish.topic,
                retain: publish.retain,
                payload: publish.payload.to_vec(),
            };
            if told.send(message).await.is_err() {
                return Ok::<(), std::io::Error>(());
            }
        }
    };
    let writing = async {
        let mut ping = tokio::time::interval_at(Instant::now() + KEEP_ALIVE / 2, KEEP_ALIVE / 2);
        loop {
            let packet = tokio::select! {
                packet = outgoing.recv() => match packet {
                    Some(packet) => packet,
                    None => {
                        let _ = writer.write_all(&mqtt::DISCONNECT).await;
                        let _ = writer.flush().await;
                        return Ok::<(), std::io::Error>(());
                    }
                },
                Some(id) = acks.recv() => mqtt::puback(id).to_vec(),
                _ = ping.tick() => mqtt::PINGREQ.to_vec(),
            };
            writer.write_all(&packet).await?;
            writer.flush().await?;
        }
    };
    tokio::select! {
        read = reading => read,
        written = writing => written,
    }
}

/// TLS as a browser has it: the server's certificate checked against the
/// roots everyone trusts, with ring, as the rest of meshctl; or, as asked,
/// whatever certificate it is shown, as the firmware takes it linked
/// itself. Encrypted all the same, but anyone in the way could pass for
/// the broker then.
fn tls_config(checked: bool) -> Arc<rustls::ClientConfig> {
    // ring on purpose, though rustls 0.23.48 deprecates its provider: ring
    // has no post-quantum key exchange, nor plans one (its ML-KEM issue,
    // briansmith/ring#1685, closed as not planned). Decided December 2026:
    // it is still maintained, what meshctl encrypts (a radio's MQTT to its
    // broker, the command line to the daemon) is not worth harvesting now
    // to break later, ureq's `rustls` feature brings ring anyway, and the
    // other provider, aws-lc-rs, would build C (aws-lc-sys) for every
    // target released: static musl, Android, Windows, macOS.
    //
    // Should rustls drop ring, the provider changes here, in the command
    // line's main, in core's and the command line's rustls features, and
    // ureq goes to `rustls-no-provider` (daemon and command line) with the
    // provider given; one in pure Rust, if there is one by then, rather
    // than aws-lc-rs.
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ClientConfig::builder_with_provider(Arc::clone(&provider))
        .with_safe_default_protocol_versions()
        .map(|builder| {
            if checked {
                let roots = rustls::RootCertStore {
                    roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
                };
                builder.with_root_certificates(roots).with_no_client_auth()
            } else {
                builder
                    .dangerous()
                    .with_custom_certificate_verifier(Arc::new(Unchecked(provider)))
                    .with_no_client_auth()
            }
        });
    // The provider's defaults are always good ones.
    Arc::new(config.unwrap_or_else(|_| unreachable!("ring supports the safe defaults")))
}

/// Takes any certificate as the broker's, and its signatures with it, as
/// the firmware does linked itself: a certificate not trusted proves
/// nothing, signed or not, and some, of X.509's first version, rustls
/// cannot even read to check one.
#[derive(Debug)]
struct Unchecked(Arc<rustls::crypto::CryptoProvider>);

impl rustls::client::danger::ServerCertVerifier for Unchecked {
    fn verify_server_cert(
        &self,
        _end_entity: &rustls::pki_types::CertificateDer<'_>,
        _intermediates: &[rustls::pki_types::CertificateDer<'_>],
        _server_name: &rustls::pki_types::ServerName<'_>,
        _ocsp_response: &[u8],
        _now: rustls::pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &rustls::pki_types::CertificateDer<'_>,
        _dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        Ok(rustls::client::danger::HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        _message: &[u8],
        _cert: &rustls::pki_types::CertificateDer<'_>,
        _dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        Ok(rustls::client::danger::HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

impl Mesh {
    /// Whether the link to the radio's MQTT broker, over TLS, takes the
    /// broker's certificate unchecked: linked again at once, as it changes.
    pub fn set_mqtt_unchecked(&self, unchecked: bool) {
        self.update(|state| {
            state.mqtt_unchecked = unchecked;
            Vec::new()
        });
        self.proxy_wake.notify_one();
    }
}

/// Links the radio to its broker as it is set to, for as long as the radio
/// task runs: until `from_radio` closes, as it does when that task ends.
pub(crate) async fn run(
    mesh: Mesh,
    mut from_radio: mpsc::UnboundedReceiver<MqttClientProxyMessage>,
) {
    let mut events = mesh.subscribe();
    let mut linked: Option<Linked> = None;
    let mut look = tokio::time::interval(LOOK);
    loop {
        tokio::select! {
            message = from_radio.recv() => {
                let Some(message) = message else { break };
                publish(linked.as_ref(), message);
            }
            event = events.recv() => match event {
                Ok(Event::Synced | Event::Link(_)) | Err(RecvError::Lagged(_)) => {
                    reconsider(&mesh, &mut linked);
                }
                Ok(_) => {}
                Err(RecvError::Closed) => break,
            },
            _ = look.tick() => reconsider(&mesh, &mut linked),
            () = mesh.proxy_wake.notified() => reconsider(&mesh, &mut linked),
            done = next(&mut linked) => {
                if let Some(linked) = linked.as_mut() {
                    handle(&mesh, linked, done);
                }
            }
        }
    }
    // Dropped, its task leaves the broker.
    drop(linked);
    set_state(&mesh, None);
}

/// What the link, if any, does next.
async fn next(linked: &mut Option<Linked>) -> Happened {
    match linked {
        Some(linked) => linked.next().await,
        None => std::future::pending().await,
    }
}

/// Links, or links again, or stops, as the radio is set now: dropped with
/// the radio's link; left as it is while the radio is read, its settings
/// being half read.
fn reconsider(mesh: &Mesh, linked: &mut Option<Linked>) {
    let wanted = match mesh.read(|state| state.link) {
        LinkState::Syncing => return,
        LinkState::Ready => mesh.read(wanted),
        LinkState::Connecting | LinkState::Disconnected => None,
    };
    if linked.as_ref().map(|l| &l.broker) == wanted.as_ref() {
        return;
    }
    if let Some(old) = linked.take() {
        tracing::info!(broker = %old.broker.name(), "MQTT through meshctl: left");
    }
    let Some(broker) = wanted else {
        set_state(mesh, None);
        return;
    };
    tracing::info!(broker = %broker.name(), "MQTT through meshctl: connecting");
    set_state(
        mesh,
        Some(MqttProxy {
            broker: broker.name(),
            state: MqttProxyState::Connecting,
        }),
    );
    *linked = Some(Linked::new(broker));
}

/// What the link did: connected and subscribed; a message, to the radio;
/// or failed, to be tried again a while later.
fn handle(mesh: &Mesh, linked: &mut Linked, happened: Happened) {
    let state = |state| {
        Some(MqttProxy {
            broker: linked.broker.name(),
            state,
        })
    };
    match happened {
        Happened::Connected => {
            tracing::info!(broker = %linked.broker.name(), "MQTT through meshctl: connected");
            linked.retry = RETRY_MIN;
            set_state(mesh, state(MqttProxyState::Connected));
        }
        Happened::Message {
            topic,
            retain,
            payload,
        } => to_radio(mesh, topic, retain, payload),
        Happened::Failed { error, untrusted } => {
            tracing::warn!(
                broker = %linked.broker.name(),
                %error,
                retry_in = linked.retry.as_secs(),
                "MQTT through meshctl: failed"
            );
            linked.task = None;
            linked.retry_at = Some(Instant::now() + linked.retry);
            linked.retry = (linked.retry * 2).min(RETRY_MAX);
            let failed = if untrusted {
                MqttProxyState::Untrusted(error)
            } else {
                MqttProxyState::Failed(error)
            };
            set_state(mesh, state(failed));
        }
    }
}

/// What the radio publishes, to its broker: dropped if there is none, or
/// too much waits already.
fn publish(linked: Option<&Linked>, message: MqttClientProxyMessage) {
    let Some(task) = linked.and_then(|l| l.task.as_ref()) else {
        tracing::debug!(topic = %message.topic, "MQTT through meshctl: no broker, dropped");
        return;
    };
    let payload = match message.payload_variant {
        Some(mqtt_client_proxy_message::PayloadVariant::Data(data)) => data,
        Some(mqtt_client_proxy_message::PayloadVariant::Text(text)) => text.into_bytes(),
        None => return,
    };
    let packet = mqtt::publish(&message.topic, &payload, message.retained);
    if task.out.try_send(packet).is_err() {
        tracing::debug!(topic = %message.topic, "MQTT through meshctl: dropped");
    }
}

/// What came from the broker, to the radio, as it was; only once it is in
/// sync, as it drops it while it is read.
fn to_radio(mesh: &Mesh, topic: String, retained: bool, payload: Vec<u8>) {
    if mesh.read(|state| state.link) != LinkState::Ready {
        return;
    }
    let message = ToRadio {
        payload_variant: Some(to_radio::PayloadVariant::MqttClientProxyMessage(
            MqttClientProxyMessage {
                topic,
                retained,
                payload_variant: Some(mqtt_client_proxy_message::PayloadVariant::Data(payload)),
            },
        )),
    };
    if mesh.send_raw(message.encode_to_vec()).is_err() {
        tracing::debug!("MQTT through meshctl: the radio is gone, dropped");
    }
}

/// Says how the link is, if it changed.
fn set_state(mesh: &Mesh, proxy: Option<MqttProxy>) {
    mesh.update(|state| {
        if state.mqtt_proxy == proxy {
            return Vec::new();
        }
        state.mqtt_proxy.clone_from(&proxy);
        vec![Event::MqttProxy(proxy)]
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::LocalNode;

    fn set(mqtt: pb::module_config::MqttConfig, channels: &[pb::ChannelSettings]) -> MeshState {
        let mut state = MeshState {
            local: Some(LocalNode {
                num: 0x1234_abcd,
                ..LocalNode::default()
            }),
            ..MeshState::default()
        };
        state.settings.keep_module(&pb::ModuleConfig {
            payload_variant: Some(module_config::PayloadVariant::Mqtt(mqtt)),
        });
        state.settings.config.lora = Some(config::LoRaConfig {
            use_preset: true,
            modem_preset: config::lo_ra_config::ModemPreset::MediumFast as i32,
            ..Default::default()
        });
        for (index, settings) in channels.iter().enumerate() {
            state.settings.channels.insert(
                u32::try_from(index).unwrap(),
                pb::Channel {
                    index: i32::try_from(index).unwrap(),
                    role: if index == 0 {
                        pb::channel::Role::Primary
                    } else {
                        pb::channel::Role::Secondary
                    } as i32,
                    settings: Some(settings.clone()),
                },
            );
        }
        state
    }

    fn through_client() -> pb::module_config::MqttConfig {
        pb::module_config::MqttConfig {
            enabled: true,
            proxy_to_client_enabled: true,
            ..Default::default()
        }
    }

    fn down(name: &str) -> pb::ChannelSettings {
        pb::ChannelSettings {
            name: name.into(),
            downlink_enabled: true,
            ..Default::default()
        }
    }

    #[test]
    fn the_firmware_defaults_and_its_subscriptions() {
        let state = set(through_client(), &[down(""), down("Galicia")]);
        let broker = wanted(&state).unwrap();
        assert_eq!(broker.name(), "mqtt.meshtastic.org:1883");
        assert_eq!(
            (broker.username.as_str(), broker.password.as_str()),
            ("meshdev", "large4cats")
        );
        assert_eq!(broker.client_id, "!1234abcd-meshctl");
        assert_eq!(
            broker.topics,
            ["msh/2/e/MediumFast/+", "msh/2/e/Galicia/+", "msh/2/e/PKI/+"]
        );
    }

    #[test]
    fn its_own_broker_with_its_user_its_port_and_its_root() {
        let mqtt = pb::module_config::MqttConfig {
            address: "mqtt.example.org:1884".into(),
            username: "someone".into(),
            password: "secret".into(),
            root: "msh/EU_868".into(),
            tls_enabled: true,
            ..through_client()
        };
        let up = pb::ChannelSettings {
            uplink_enabled: true,
            ..Default::default()
        };
        let broker = wanted(&set(mqtt.clone(), std::slice::from_ref(&up))).unwrap();
        assert_eq!(broker.name(), "mqtt.example.org:1884");
        assert!(broker.tls);
        assert_eq!(broker.username, "someone");
        // Uplink alone: nothing to read.
        assert!(broker.topics.is_empty());
        let mqtt = pb::module_config::MqttConfig {
            address: "mqtt.example.org".into(),
            ..mqtt
        };
        assert_eq!(wanted(&set(mqtt, &[up])).unwrap().port, 8883);
    }

    #[test]
    fn nothing_unless_set_to_go_through_its_client_with_some_use() {
        let direct = pb::module_config::MqttConfig {
            proxy_to_client_enabled: false,
            ..through_client()
        };
        assert!(wanted(&set(direct, &[down("")])).is_none());
        let off = pb::module_config::MqttConfig {
            enabled: false,
            ..through_client()
        };
        assert!(wanted(&set(off, &[down("")])).is_none());
        assert!(wanted(&set(through_client(), &[pb::ChannelSettings::default()])).is_none());
        let map = pb::module_config::MqttConfig {
            map_reporting_enabled: true,
            ..through_client()
        };
        assert!(wanted(&set(map, &[pb::ChannelSettings::default()])).is_some());
    }

    #[test]
    fn the_certificate_goes_unchecked_only_over_tls_and_as_asked() {
        let tls = pb::module_config::MqttConfig {
            tls_enabled: true,
            ..through_client()
        };
        let mut state = set(tls, &[down("")]);
        assert!(wanted(&state).unwrap().checked);
        state.mqtt_unchecked = true;
        assert!(!wanted(&state).unwrap().checked);
        // Without TLS there is nothing to check, nor to link again for.
        let mut plain = set(through_client(), &[down("")]);
        plain.mqtt_unchecked = true;
        assert!(wanted(&plain).unwrap().checked);
    }

    #[test]
    fn a_host_and_its_port_as_the_firmware_parses_them() {
        assert_eq!(host_and_port("broker", 1883), ("broker".into(), 1883));
        assert_eq!(host_and_port("broker:1999", 1883), ("broker".into(), 1999));
        assert_eq!(host_and_port("broker:nope", 8883), ("broker".into(), 8883));
    }

    #[test]
    fn tls_is_set_up() {
        let _ = tls_config(true);
        let _ = tls_config(false);
    }
}
