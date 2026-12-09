// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! Radios by Bluetooth on a desktop, reached by the app for the daemon
//! within it, as Android's app reaches them: by each firmware's service,
//! Meshtastic's to and from the radio, MeshCore's over Nordic's UART, their
//! payloads one by one. Through BlueZ on Linux and WinRT on Windows; the
//! radio paired by the system, which asks for its PIN.

use btleplug::api::{
    Central as _, CentralEvent, CentralState, CharPropFlags, Characteristic, Manager as _,
    Peripheral as _, ScanFilter, WriteType,
};
use btleplug::platform::{Adapter, Manager, Peripheral};
use futures_util::StreamExt;
use meshctl_core::link::Framing;
use meshctl_core::link::ble::{BleOpener, Looked, Nearby, Pipe};
use std::future::Future;
use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{Notify, mpsc};
use uuid::{Uuid, uuid};

const MESHTASTIC: Uuid = uuid!("6ba1b218-15a8-461f-9fa8-5dcae273eafd");
const TO_RADIO: Uuid = uuid!("f75c76d2-129e-4dad-a1dd-7866124401e7");
const FROM_RADIO: Uuid = uuid!("2c55e69e-4993-11ed-b878-0242ac120002");
const FROM_NUM: Uuid = uuid!("ed9da18c-a800-4f66-a670-aa7547e34453");
/// Its log, its debug logs on: [`meshctl_core::link::ble::MESHTASTIC_LOG`].
const LOG_RADIO: Uuid = uuid!("5a3d6e49-06e6-4423-9944-e9de8cdf9547");
const UART: Uuid = uuid!("6e400001-b5a3-f393-e0a9-e50e24dcca9e");
const UART_RX: Uuid = uuid!("6e400002-b5a3-f393-e0a9-e50e24dcca9e");
const UART_TX: Uuid = uuid!("6e400003-b5a3-f393-e0a9-e50e24dcca9e");

/// How long radios nearby are looked for: BlueZ hears a radio advertising
/// within a second or two; Windows, as it always had it.
#[cfg(not(target_os = "windows"))]
const LOOKING: Duration = Duration::from_secs(4);
#[cfg(target_os = "windows")]
const LOOKING: Duration = Duration::from_secs(8);
/// How often, looking for one radio, whether it was heard is asked.
const EVERY: Duration = Duration::from_millis(250);
/// How long a radio has to answer a connection, and to say what it has.
const CONNECTING: Duration = Duration::from_secs(20);

/// Reaches radios by Bluetooth for the daemon.
pub struct Desktop;

/// Every Bluetooth adapter that is on, as BlueZ lists them: a board's own
/// and a dongle may both be there, and only one of them hear the radio.
async fn adapters() -> io::Result<Vec<Adapter>> {
    let manager = Manager::new().await.map_err(io::Error::other)?;
    let all = manager.adapters().await.map_err(io::Error::other)?;
    if all.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "no Bluetooth adapter",
        ));
    }
    let mut on = Vec::new();
    for adapter in all {
        let info = adapter.adapter_info().await.unwrap_or_default();
        let state = adapter.adapter_state().await.ok();
        tracing::info!(adapter = %info, ?state, "Bluetooth adapter");
        if state != Some(CentralState::PoweredOff) {
            on.push(adapter);
        }
    }
    if on.is_empty() {
        return Err(io::Error::other("Bluetooth is off"));
    }
    Ok(on)
}

/// Looks for what is nearby for a while, with every adapter at once; for
/// a radio, only until one of them hears it.
async fn scan(adapters: &[Adapter], wanted: Option<&str>) -> io::Result<()> {
    let mut scanning: Vec<Adapter> = Vec::new();
    let mut failed = None;
    for adapter in adapters {
        match adapter.start_scan(ScanFilter::default()).await {
            Ok(()) => scanning.push(adapter.clone()),
            Err(error) => {
                let info = adapter.adapter_info().await.unwrap_or_default();
                tracing::warn!(adapter = %info, %error, "cannot look for radios with it");
                failed = Some(error);
            }
        }
    }
    if scanning.is_empty() {
        return Err(io::Error::other(failed.map_or_else(
            || "no adapter to look with".to_owned(),
            |e| e.to_string(),
        )));
    }
    let until = tokio::time::Instant::now() + LOOKING;
    while tokio::time::Instant::now() < until {
        tokio::time::sleep(EVERY).await;
        if let Some(wanted) = wanted
            && heard(&scanning, wanted)
                .await
                .iter()
                .any(|(_, _, rssi)| rssi.is_some())
        {
            break;
        }
    }
    for adapter in &scanning {
        let _ = adapter.stop_scan().await;
    }
    Ok(())
}

/// Which firmware a radio heard has, by the service it says it has, or
/// else by its name.
fn framing_of(services: &[Uuid], name: Option<&str>) -> Option<Framing> {
    if services.contains(&MESHTASTIC) {
        Some(Framing::Meshtastic)
    } else if services.contains(&UART) {
        Some(Framing::Meshcore)
    } else if name.is_some_and(|n| n.starts_with("Meshtastic")) {
        Some(Framing::Meshtastic)
    } else if name.is_some_and(|n| n.starts_with("MeshCore")) {
        Some(Framing::Meshcore)
    } else {
        None
    }
}

/// The radios heard nearby in a few seconds, by any adapter, the best
/// heard first; one heard by two, as the better heard.
async fn look() -> Vec<Nearby> {
    let adapters = match adapters().await {
        Ok(adapters) => adapters,
        Err(error) => {
            tracing::warn!(%error, "no Bluetooth to look for radios with");
            return Vec::new();
        }
    };
    if let Err(error) = scan(&adapters, None).await {
        tracing::warn!(%error, "cannot look for radios by Bluetooth");
        return Vec::new();
    }
    let mut heard: Vec<Nearby> = Vec::new();
    for adapter in &adapters {
        let info = adapter.adapter_info().await.unwrap_or_default();
        for peripheral in adapter.peripherals().await.unwrap_or_default() {
            let Ok(Some(properties)) = peripheral.properties().await else {
                continue;
            };
            let name = properties
                .local_name
                .clone()
                .or(properties.advertisement_name.clone())
                .filter(|n| !n.is_empty());
            // Each heard, radio or not, and by which adapter, to tell why
            // one is not listed.
            tracing::debug!(
                adapter = %info,
                address = %properties.address,
                name = name.as_deref().unwrap_or(""),
                rssi = ?properties.rssi,
                services = ?properties.services,
                "heard by Bluetooth"
            );
            let Some(framing) = framing_of(&properties.services, name.as_deref()) else {
                continue;
            };
            let address = properties.address.to_string().to_uppercase();
            let found = Nearby {
                address,
                name,
                rssi: properties.rssi,
                framing: Some(framing),
            };
            match heard.iter_mut().find(|n| n.address == found.address) {
                Some(known) if known.rssi.unwrap_or(i16::MIN) < found.rssi.unwrap_or(i16::MIN) => {
                    *known = found;
                }
                Some(_) => {}
                None => heard.push(found),
            }
        }
    }
    heard.sort_by_key(|n| std::cmp::Reverse(n.rssi.unwrap_or(i16::MIN)));
    heard
}

/// The adapters that have a radio, by its address, each with it and how
/// well it hears it now: those that hear it first, the best first; then
/// those that only know it, as one paired is, from before.
async fn heard(adapters: &[Adapter], wanted: &str) -> Vec<(Adapter, Peripheral, Option<i16>)> {
    let mut found = Vec::new();
    for adapter in adapters {
        let peripheral = adapter
            .peripherals()
            .await
            .unwrap_or_default()
            .into_iter()
            .find(|p| p.address().to_string().eq_ignore_ascii_case(wanted));
        if let Some(peripheral) = peripheral {
            let rssi = peripheral
                .properties()
                .await
                .ok()
                .flatten()
                .and_then(|p| p.rssi);
            found.push((adapter.clone(), peripheral, rssi));
        }
    }
    found.sort_by_key(|(_, _, rssi)| std::cmp::Reverse(rssi.map_or(i32::MIN, i32::from)));
    found
}

/// A radio by its address, and the adapters to reach it by, in turn:
/// looked for first unless one hears it already.
async fn find(address: &str) -> io::Result<Vec<(Adapter, Peripheral, Option<i16>)>> {
    let adapters = adapters().await?;
    let mut found = heard(&adapters, address).await;
    // Windows, with its one adapter, goes for one it knows straight away,
    // as it always did; BlueZ may know it by an adapter that cannot hear
    // it, so it looks unless one hears it now.
    let looked_for = if cfg!(target_os = "windows") {
        found.is_empty()
    } else {
        !found.iter().any(|(_, _, rssi)| rssi.is_some())
    };
    if looked_for {
        scan(&adapters, Some(address)).await?;
        found = heard(&adapters, address).await;
    }
    if found.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "the radio is not in reach",
        ));
    }
    Ok(found)
}

/// Connects to a radio by the first adapter it answers: what it has
/// found, and which adapter.
async fn connect(address: &str) -> io::Result<(Adapter, Peripheral)> {
    let candidates = find(address).await?;
    let count = candidates.len();
    let mut last = None;
    for (at, (adapter, peripheral, rssi)) in candidates.into_iter().enumerate() {
        let info = adapter.adapter_info().await.unwrap_or_default();
        tracing::info!(adapter = %info, address, ?rssi, "connecting by Bluetooth");
        let connected = tokio::time::timeout(CONNECTING, async {
            peripheral.connect().await?;
            peripheral.discover_services().await
        })
        .await;
        let error = match connected {
            Ok(Ok(())) => return Ok((adapter, peripheral)),
            Ok(Err(error)) => {
                tracing::warn!(adapter = %info, %error, "the radio did not connect by it");
                io::Error::other(error)
            }
            Err(_) => {
                tracing::warn!(adapter = %info, "the radio did not answer by it");
                io::Error::new(
                    io::ErrorKind::TimedOut,
                    "the radio by Bluetooth did not answer",
                )
            }
        };
        // Let go of before another adapter tries; with none left, as it
        // always was.
        if at + 1 < count {
            let _ = peripheral.disconnect().await;
        }
        last = Some(error);
    }
    Err(last.unwrap_or_else(|| io::Error::other("the radio is not in reach")))
}

/// One of a radio's characteristics, by its UUID.
fn characteristic(peripheral: &Peripheral, id: Uuid) -> io::Result<Characteristic> {
    peripheral
        .characteristics()
        .into_iter()
        .find(|c| c.uuid == id)
        .ok_or_else(|| io::Error::other("the radio does not have its firmware's service"))
}

/// How what goes to a radio is written: answered, where it takes that.
fn write_type(characteristic: &Characteristic) -> WriteType {
    if characteristic.properties.contains(CharPropFlags::WRITE) {
        WriteType::WithResponse
    } else {
        WriteType::WithoutResponse
    }
}

/// Windows lets a radio's connection go when it likes, a few seconds idle,
/// unless asked to keep it, which btleplug does not: as long as this lives,
/// it is kept.
#[cfg(target_os = "windows")]
struct Kept(#[allow(dead_code)] windows::Devices::Bluetooth::GenericAttributeProfile::GattSession);

#[cfg(target_os = "windows")]
async fn keep(address: &str) -> Option<Kept> {
    use windows::Devices::Bluetooth::BluetoothLEDevice;
    use windows::Devices::Bluetooth::GenericAttributeProfile::GattSession;
    let raw = u64::from_str_radix(&address.replace(':', ""), 16).ok()?;
    let kept = async {
        let device = BluetoothLEDevice::FromBluetoothAddressAsync(raw)?.await?;
        let session = GattSession::FromDeviceIdAsync(&device.BluetoothDeviceId()?)?.await?;
        session.SetMaintainConnection(true)?;
        windows::core::Result::Ok(session)
    }
    .await;
    match kept {
        Ok(session) => Some(Kept(session)),
        Err(error) => {
            tracing::warn!(%error, "cannot ask Windows to keep the radio's connection");
            None
        }
    }
}

/// Elsewhere the system keeps it while it is used.
#[cfg(not(target_os = "windows"))]
type Kept = ();

#[cfg(not(target_os = "windows"))]
async fn keep(_address: &str) -> Option<Kept> {
    None
}

/// Connects to a radio and passes its payloads both ways, until either
/// side goes.
async fn open(address: String, framing: Framing) -> io::Result<Pipe> {
    let kept = keep(&address).await;
    let (adapter, peripheral) = connect(&address).await?;

    let (to_radio, mut outgoing) = mpsc::unbounded_channel::<Vec<u8>>();
    let (incoming, from_radio) = mpsc::unbounded_channel::<Vec<u8>>();
    let mut notifications = peripheral.notifications().await.map_err(io::Error::other)?;
    let mut events = adapter.events().await.map_err(io::Error::other)?;
    let id = peripheral.id();

    match framing {
        // What it has for the client is read once it says so, and after
        // each thing written, until it has nothing more.
        Framing::Meshtastic => {
            let to = characteristic(&peripheral, TO_RADIO)?;
            let from = characteristic(&peripheral, FROM_RADIO)?;
            let number = characteristic(&peripheral, FROM_NUM)?;
            peripheral.subscribe(&number).await.map_err(unpaired)?;
            // Its log, if its firmware has it: only what it says with its
            // debug logs on.
            if let Ok(log) = characteristic(&peripheral, LOG_RADIO)
                && let Err(error) = peripheral.subscribe(&log).await
            {
                tracing::debug!(%error, "cannot listen to the radio's log by Bluetooth");
            }
            let ready = Arc::new(Notify::new());
            // Reading.
            tokio::spawn({
                let (peripheral, ready) = (peripheral.clone(), Arc::clone(&ready));
                async move {
                    // The adapter too: on Windows its events end with it.
                    let _kept = (kept, adapter);
                    loop {
                        loop {
                            match peripheral.read(&from).await {
                                Ok(payload) if payload.is_empty() => break,
                                Ok(payload) => {
                                    if incoming.send(payload).is_err() {
                                        return;
                                    }
                                }
                                Err(error) => {
                                    tracing::warn!(%error, "cannot read from the radio by Bluetooth");
                                    return;
                                }
                            }
                        }
                        // Until it has something for the client: its log
                        // goes as it comes, with nothing to read for it.
                        loop {
                            tokio::select! {
                                () = ready.notified() => break,
                                notified = notifications.next() => match notified {
                                    Some(line) if line.uuid == LOG_RADIO => {
                                        if let Some(payload) = meshctl_core::link::ble::logged(&line.value)
                                            && incoming.send(payload).is_err()
                                        {
                                            return;
                                        }
                                    }
                                    Some(_) => break,
                                    None => {
                                        tracing::warn!("the radio by Bluetooth stopped notifying");
                                        return;
                                    }
                                },
                                event = gone(&mut events, &id) => if event { return },
                            }
                        }
                    }
                }
            });
            // Writing.
            tokio::spawn(async move {
                let kind = write_type(&to);
                while let Some(payload) = outgoing.recv().await {
                    if let Err(error) = peripheral.write(&to, &payload, kind).await {
                        tracing::warn!(%error, "cannot write to the radio by Bluetooth");
                        break;
                    }
                    ready.notify_one();
                }
                let _ = peripheral.disconnect().await;
            });
        }
        // Each payload as its own write, and each it sends as it comes.
        Framing::Meshcore => {
            let rx = characteristic(&peripheral, UART_RX)?;
            let tx = characteristic(&peripheral, UART_TX)?;
            peripheral.subscribe(&tx).await.map_err(unpaired)?;
            tokio::spawn(async move {
                // The adapter too: on Windows its events end with it.
                let _kept = (kept, adapter);
                loop {
                    tokio::select! {
                        notified = notifications.next() => match notified {
                            Some(notified) if notified.uuid == UART_TX => {
                                if incoming.send(notified.value).is_err() {
                                    return;
                                }
                            }
                            Some(_) => {}
                            None => {
                                tracing::warn!("the radio by Bluetooth stopped notifying");
                                return;
                            }
                        },
                        event = gone(&mut events, &id) => if event { return },
                    }
                }
            });
            tokio::spawn(async move {
                let kind = write_type(&rx);
                while let Some(payload) = outgoing.recv().await {
                    if let Err(error) = peripheral.write(&rx, &payload, kind).await {
                        tracing::warn!(%error, "cannot write to the radio by Bluetooth");
                        break;
                    }
                }
                let _ = peripheral.disconnect().await;
            });
        }
    }
    Ok((to_radio, from_radio))
}

/// Waits for the next of the adapter's events: true once it says the
/// radio went, or it has no more to say.
async fn gone(
    events: &mut Pin<Box<dyn futures_util::Stream<Item = CentralEvent> + Send>>,
    id: &btleplug::platform::PeripheralId,
) -> bool {
    match events.next().await {
        Some(CentralEvent::DeviceDisconnected(went)) if &went == id => {
            tracing::warn!("the system says the radio by Bluetooth went");
            true
        }
        Some(_) => false,
        None => {
            tracing::warn!("the system's Bluetooth stopped telling");
            true
        }
    }
}

/// A radio that would not let its service be listened to: most likely not
/// paired, which the system does, asking for its PIN.
fn unpaired(error: btleplug::Error) -> io::Error {
    io::Error::other(format!(
        "the radio was not paired: pair it in the system's Bluetooth settings first ({error})"
    ))
}

impl BleOpener for Desktop {
    fn open(
        &self,
        address: String,
        framing: Framing,
    ) -> Pin<Box<dyn Future<Output = io::Result<Pipe>> + Send>> {
        Box::pin(open(address, framing))
    }

    fn look(&self) -> Pin<Box<dyn Future<Output = Looked> + Send>> {
        Box::pin(async { Looked::Heard(look().await) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_radio_is_told_by_its_service_or_its_name() {
        assert_eq!(framing_of(&[MESHTASTIC], None), Some(Framing::Meshtastic));
        assert_eq!(framing_of(&[UART], Some("Phone")), Some(Framing::Meshcore));
        assert_eq!(
            framing_of(&[], Some("Meshtastic_1a2b")),
            Some(Framing::Meshtastic)
        );
        assert_eq!(
            framing_of(&[], Some("MeshCore-Casa")),
            Some(Framing::Meshcore)
        );
        assert_eq!(framing_of(&[], Some("Auriculares")), None);
    }

    #[test]
    fn its_log_is_listened_to_where_the_firmware_says_it() {
        assert_eq!(
            LOG_RADIO.to_string(),
            meshctl_core::link::ble::MESHTASTIC_LOG
        );
    }
}
