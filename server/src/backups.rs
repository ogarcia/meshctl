// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! Copies of a radio's own settings, to keep and to put back. A Meshtastic
//! radio's as its apps and its CLI make them, a `DeviceProfile` (`.cfg`):
//! its names, its whole configuration and its modules', its channels as a
//! link, where it is if fixed. A MeshCore radio's, which has no such thing,
//! as JSON of meshctl's own: its private key if its firmware lets it out,
//! its settings, its channels and its favourite contacts, whole. Both hold
//! keys and passwords: whoever has one can be the radio.

use meshctl_api::{
    BackupIdentity, BackupPreview, ChannelDifference, FieldKind, KeptBackup, MeshcoreSettings,
    RadioKind, SettingDifference,
};
use meshctl_core::mesh::Settings;
use meshctl_core::meshcore::protocol::Contact;
use meshctl_core::radio::{FixedPosition, SettingsChange};
use meshctl_proto::meshtastic::{self as pb, channel};
use prost::Message;
use prost_reflect::{DynamicMessage, ReflectMessage, Value};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The version of meshctl's own copies, of a MeshCore radio's.
const FORMAT: u32 = 1;

/// The slots a Meshtastic radio has for channels.
const CHANNEL_SLOTS: u32 = 8;

/// Parts of a Meshtastic radio's configuration a copy does not carry back:
/// bookkeeping, and the device UI's own state.
const NOT_PUT_BACK: &[&str] = &["version", "sessionkey", "device_ui"];

/// A copy read from a file.
#[derive(Debug, Clone, PartialEq)]
pub enum Copy {
    Meshtastic(Box<pb::DeviceProfile>),
    Meshcore(Box<MeshcoreCopy>),
}

/// Reads a copy for a radio of a kind: none if it is not one, or one of
/// the other mesh's.
pub fn read(kind: RadioKind, bytes: &[u8]) -> Option<Copy> {
    match kind {
        RadioKind::Meshcore => {
            let copy: MeshcoreCopy = serde_json::from_slice(bytes).ok()?;
            (copy.meshctl_backup >= 1 && copy.kind == RadioKind::Meshcore)
                .then(|| Copy::Meshcore(Box::new(copy)))
        }
        RadioKind::Meshtastic => {
            // JSON, as meshctl's own, is not one, though it may decode.
            if bytes.trim_ascii_start().starts_with(b"{") {
                return None;
            }
            let profile = pb::DeviceProfile::decode(bytes).ok()?;
            let any = profile.config.is_some()
                || profile.module_config.is_some()
                || profile.channel_url.is_some()
                || profile.long_name.is_some();
            any.then(|| Copy::Meshtastic(Box::new(profile)))
        }
    }
}

/// The name to save a copy as: meshctl's, the node's name as far as a file
/// name takes it, when it was made, and the extension of its kind.
pub fn file_name(name: &str, kind: RadioKind, at: i64) -> String {
    let name: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let name = name.trim_matches('_');
    let stamp = jiff::Timestamp::from_second(at)
        .map(|t| t.strftime("%Y%m%d-%H%M%S").to_string())
        .unwrap_or_default();
    let extension = match kind {
        RadioKind::Meshtastic => "cfg",
        RadioKind::Meshcore => "json",
    };
    if name.is_empty() {
        format!("meshctl-{stamp}.{extension}")
    } else {
        format!("meshctl-{name}-{stamp}.{extension}")
    }
}

// ---- Meshtastic ----

/// A Meshtastic radio's copy, as its apps make it: where it is, in ten
/// millionths of a degree and metres, only if fixed.
pub fn meshtastic(
    settings: &Settings,
    fixed: Option<(i32, i32, Option<i32>)>,
) -> pb::DeviceProfile {
    let owner = settings.owner.as_ref();
    let is_fixed = settings
        .config
        .position
        .as_ref()
        .is_some_and(|p| p.fixed_position);
    pb::DeviceProfile {
        long_name: owner.map(|o| o.long_name.clone()),
        short_name: owner.map(|o| o.short_name.clone()),
        channel_url: channel_url(settings),
        config: Some(settings.config.clone()),
        module_config: Some(local_modules(settings)),
        fixed_position: fixed
            .filter(|_| is_fixed)
            .map(|(latitude, longitude, altitude)| pb::Position {
                latitude_i: Some(latitude),
                longitude_i: Some(longitude),
                altitude,
                ..Default::default()
            }),
        ringtone: None,
        canned_messages: None,
        is_unmessagable: owner.and_then(|o| o.is_unmessagable),
        is_licensed: owner.map(|o| o.is_licensed),
    }
}

/// Every channel the radio has on, in order, with its LoRa, as the apps
/// share a whole configuration: after `meshtastic.org/e/#`.
fn channel_url(settings: &Settings) -> Option<String> {
    use base64::Engine;
    let channels: Vec<pb::ChannelSettings> = settings
        .channels
        .values()
        .filter(|c| c.role != channel::Role::Disabled as i32)
        .filter_map(|c| c.settings.clone())
        .collect();
    if channels.is_empty() {
        return None;
    }
    let set = pb::ChannelSet {
        settings: channels,
        lora_config: settings.config.lora.clone(),
    };
    Some(format!(
        "https://meshtastic.org/e/#{}",
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(set.encode_to_vec())
    ))
}

fn descriptor(name: &str) -> prost_reflect::MessageDescriptor {
    meshctl_proto::descriptors()
        .get_message_by_name(name)
        .expect("the protobufs describe their own messages")
}

/// Each module's configuration the radio sent, together, as a copy keeps
/// them: by the same names.
fn local_modules(settings: &Settings) -> pb::LocalModuleConfig {
    let mut local = DynamicMessage::new(descriptor("meshtastic.LocalModuleConfig"));
    for (name, module) in &settings.modules {
        let Ok(whole) = DynamicMessage::decode(
            descriptor("meshtastic.ModuleConfig"),
            module.encode_to_vec().as_slice(),
        ) else {
            continue;
        };
        let (Some(part), Some(field)) = (
            whole.get_field_by_name(name),
            local.descriptor().get_field_by_name(name),
        ) else {
            continue;
        };
        local.set_field(&field, part.into_owned());
    }
    pb::LocalModuleConfig::decode(local.encode_to_vec().as_slice()).unwrap_or_default()
}

/// Each part a message holds, set, as another message with a part of the
/// same name: a configuration's as one `Config`, a module's as one
/// `ModuleConfig`. Those `left` out, and those the other has not, aside.
fn parts<T: Message + Default>(
    message: &impl Message,
    from: &str,
    to: &str,
    left: &[&str],
) -> Vec<T> {
    let Ok(whole) = DynamicMessage::decode(descriptor(from), message.encode_to_vec().as_slice())
    else {
        return Vec::new();
    };
    let into = descriptor(to);
    whole
        .fields()
        .filter(|(field, _)| !left.contains(&field.name()))
        .filter_map(|(field, value)| {
            let Value::Message(_) = value else {
                return None;
            };
            let target = into.get_field_by_name(field.name())?;
            let mut part = DynamicMessage::new(into.clone());
            part.set_field(&target, value.clone());
            T::decode(part.encode_to_vec().as_slice()).ok()
        })
        .collect()
}

/// What a Meshtastic radio is told to put a copy back: its names, each
/// part of its configuration the copy has, and each module's, its channels
/// if the copy has them, all eight slots, and where it is if fixed. Without
/// `identity` its keys stay as they are.
pub fn meshtastic_change(
    now: &Settings,
    profile: &pb::DeviceProfile,
    identity: bool,
) -> SettingsChange {
    let mut change = SettingsChange::default();
    if profile.long_name.is_some() || profile.short_name.is_some() {
        let mut owner = now.owner.clone().unwrap_or_default();
        if let Some(name) = &profile.long_name {
            owner.long_name.clone_from(name);
        }
        if let Some(name) = &profile.short_name {
            owner.short_name.clone_from(name);
        }
        if let Some(licensed) = profile.is_licensed {
            owner.is_licensed = licensed;
        }
        if let Some(unmessagable) = profile.is_unmessagable {
            owner.is_unmessagable = Some(unmessagable);
        }
        change.owner = Some(owner);
    }
    if let Some(config) = &profile.config {
        let mut config = config.clone();
        if !identity && let Some(security) = &mut config.security {
            let own = now.config.security.clone().unwrap_or_default();
            security.private_key = own.private_key;
            security.public_key = own.public_key;
        }
        change.configs = parts(
            &config,
            "meshtastic.LocalConfig",
            "meshtastic.Config",
            NOT_PUT_BACK,
        );
    }
    if let Some(modules) = &profile.module_config {
        change.module_configs = parts(
            modules,
            "meshtastic.LocalModuleConfig",
            "meshtastic.ModuleConfig",
            &["version"],
        );
    }
    if let Some(crate::links::Parsed::Channels(set, _)) =
        profile.channel_url.as_deref().and_then(crate::links::parse)
    {
        change.channels = (0..CHANNEL_SLOTS)
            .map(|index| {
                let settings = set.settings.get(index as usize).cloned();
                let role = match (index, &settings) {
                    (_, None) => channel::Role::Disabled,
                    (0, Some(_)) => channel::Role::Primary,
                    (_, Some(_)) => channel::Role::Secondary,
                };
                pb::Channel {
                    index: index as i32,
                    settings,
                    role: role as i32,
                }
            })
            .collect();
    }
    let fixed = change
        .configs
        .iter()
        .find_map(|c| match &c.payload_variant {
            Some(pb::config::PayloadVariant::Position(p)) => Some(p.fixed_position),
            _ => None,
        })
        .unwrap_or(false);
    if fixed && let Some(position) = &profile.fixed_position {
        change.fixed_position = Some(FixedPosition::Set(*position));
    }
    change
}

/// A radio's settings as they would be once a change is made.
fn changed(now: &Settings, change: &SettingsChange) -> Settings {
    let mut then = now.clone();
    if let Some(owner) = &change.owner {
        then.owner = Some(owner.clone());
    }
    for config in &change.configs {
        then.keep(config);
    }
    for module in &change.module_configs {
        then.keep_module(module);
    }
    for channel in &change.channels {
        then.channels.insert(channel.index as u32, channel.clone());
    }
    then
}

/// What putting a Meshtastic radio's copy back would change.
pub fn meshtastic_preview(now: &Settings, profile: &pb::DeviceProfile) -> BackupPreview {
    let change = meshtastic_change(now, profile, true);
    let then = changed(now, &change);
    let mut settings = Vec::new();
    let owner = |s: &Settings| s.owner.clone().unwrap_or_default();
    let (was, will) = (owner(now), owner(&then));
    for (field, before, after) in [
        ("long_name", &was.long_name, &will.long_name),
        ("short_name", &was.short_name, &will.short_name),
    ] {
        if before != after {
            settings.push(SettingDifference {
                section: "owner".to_owned(),
                field: field.to_owned(),
                label: None,
                kind: FieldKind::Text,
                secret: false,
                now: Some(before.clone().into()),
                then: Some(after.clone().into()),
            });
        }
    }
    settings.extend(crate::sections::differences(now, &then));
    let key = |s: &Settings| s.config.security.as_ref().map(|s| s.private_key.clone());
    let identity = match (key(now), key(&then)) {
        (_, None) => BackupIdentity::Absent,
        (_, Some(k)) if k.is_empty() => BackupIdentity::Absent,
        (a, b) if a == b => BackupIdentity::Same,
        _ => BackupIdentity::Other,
    };
    let slot = |s: &Settings, index: u32| {
        s.channels
            .get(&index)
            .filter(|c| c.role != channel::Role::Disabled as i32)
            .and_then(|c| c.settings.as_ref())
            .map(|c| (c.name.clone(), c.psk.clone()))
    };
    let channels = (0..CHANNEL_SLOTS)
        .filter_map(|index| {
            let (before, after) = (slot(now, index), slot(&then, index));
            (before != after).then(|| ChannelDifference {
                slot: index,
                key: before.as_ref().map(|c| &c.1) != after.as_ref().map(|c| &c.1),
                now: before.map(|c| c.0),
                then: after.map(|c| c.0),
            })
        })
        .collect();
    BackupPreview {
        kind: RadioKind::Meshtastic,
        made_at: None,
        name: profile.long_name.clone(),
        identity,
        settings,
        channels,
        favorites: 0,
    }
}

// ---- MeshCore ----

/// A MeshCore radio's copy, as meshctl keeps it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MeshcoreCopy {
    /// The version of the format, 1 so far.
    pub meshctl_backup: u32,
    pub kind: RadioKind,
    /// When it was made, in seconds since 1970.
    pub made_at: i64,
    pub name: String,
    /// The public key of the node it is a copy of, in hex.
    pub public_key: String,
    /// Its private key, 64 bytes in hex, as the firmware lets it out; none
    /// from firmware built without letting it.
    #[serde(default)]
    pub private_key: Option<String>,
    /// Its settings, as this API has them.
    pub settings: MeshcoreSettings,
    #[serde(default)]
    pub channels: Vec<CopiedChannel>,
    /// Its favourite contacts, as the radio keeps them.
    #[serde(default)]
    pub favorites: Vec<CopiedContact>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CopiedChannel {
    pub slot: u8,
    pub name: String,
    /// Its 128-bit secret, in hex.
    pub secret: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CopiedContact {
    pub public_key: String,
    /// 1 chat, 2 repeater, 3 room, 4 sensor.
    pub kind: u8,
    pub flags: u8,
    /// Its path's length byte, as the firmware keeps it, negative for none.
    pub path_len: i8,
    /// Its path's hashes, in hex.
    pub path: String,
    pub name: String,
    pub last_advert: u32,
    pub lat: i32,
    pub lon: i32,
    pub last_modified: u32,
}

/// A MeshCore radio's copy, from what was read of it.
pub fn meshcore(
    backup: &meshctl_core::meshcore::Backup,
    public_key: &[u8; 32],
    at: i64,
) -> MeshcoreCopy {
    use crate::meshcore::hex;
    MeshcoreCopy {
        meshctl_backup: FORMAT,
        kind: RadioKind::Meshcore,
        made_at: at,
        name: backup.settings.name.clone(),
        public_key: hex(public_key),
        private_key: backup.private_key.as_ref().map(|k| hex(k)),
        settings: crate::meshcore::view(&backup.settings),
        channels: backup
            .channels
            .iter()
            .map(|(slot, name, secret)| CopiedChannel {
                slot: *slot,
                name: name.clone(),
                secret: hex(secret),
            })
            .collect(),
        favorites: backup
            .favorites
            .iter()
            .map(|c| CopiedContact {
                public_key: hex(&c.public_key),
                kind: c.kind,
                flags: c.flags,
                path_len: c.path_len,
                path: hex(&c.path),
                name: c.name.clone(),
                last_advert: c.last_advert,
                lat: c.lat,
                lon: c.lon,
                last_modified: c.last_modified,
            })
            .collect(),
    }
}

/// Bytes from hex, as many as there are.
fn bytes(text: &str) -> Option<Vec<u8>> {
    let text = text.trim();
    if !text.len().is_multiple_of(2) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(text.get(i..i + 2)?, 16).ok())
        .collect()
}

/// What a MeshCore radio is told to put a copy back, its settings checked
/// as any change of them and kept where the radio has not them; none, and
/// why, if the copy holds what no radio takes.
pub fn meshcore_backup(
    current: &meshctl_core::meshcore::Settings,
    copy: &MeshcoreCopy,
) -> Result<meshctl_core::meshcore::Backup, String> {
    use crate::meshcore::unhex;
    let settings = crate::meshcore::change(current, &copy.settings)?;
    let private_key = match &copy.private_key {
        None => None,
        Some(key) => Some(unhex::<64>(key).ok_or("private_key")?),
    };
    let channels = copy
        .channels
        .iter()
        .map(|c| {
            let secret = unhex::<16>(&c.secret).ok_or("channel secret")?;
            let fits = !c.name.is_empty() && c.name.len() <= 31;
            fits.then(|| (c.slot, c.name.clone(), secret))
                .ok_or("channel name")
        })
        .collect::<Result<_, _>>()?;
    let favorites = copy
        .favorites
        .iter()
        .map(|c| {
            let path = bytes(&c.path).filter(|p| p.len() <= 64).ok_or("path")?;
            Ok::<_, &str>(Contact {
                public_key: unhex::<32>(&c.public_key).ok_or("contact key")?,
                kind: c.kind,
                flags: c.flags,
                path_len: c.path_len,
                path,
                name: c.name.clone(),
                last_advert: c.last_advert,
                lat: c.lat,
                lon: c.lon,
                last_modified: c.last_modified,
            })
        })
        .collect::<Result<_, _>>()?;
    Ok(meshctl_core::meshcore::Backup {
        private_key,
        settings,
        channels,
        favorites,
    })
}

/// What putting a MeshCore radio's copy back would change: none, and why,
/// if it holds what no radio takes.
pub fn meshcore_preview(
    current: &meshctl_core::meshcore::Settings,
    channels: &[(u8, String, [u8; 16])],
    public_key: &[u8; 32],
    copy: &MeshcoreCopy,
) -> Result<BackupPreview, String> {
    let backup = meshcore_backup(current, copy)?;
    let object = |settings: &meshctl_core::meshcore::Settings| match serde_json::to_value(
        crate::meshcore::view(settings),
    ) {
        Ok(serde_json::Value::Object(map)) => map,
        _ => serde_json::Map::new(),
    };
    let (before, after) = (object(current), object(&backup.settings));
    let settings = after
        .iter()
        .filter(|(key, value)| before.get(*key) != Some(value))
        .map(|(key, value)| SettingDifference {
            section: "meshcore".to_owned(),
            field: key.clone(),
            label: None,
            kind: FieldKind::Text,
            secret: false,
            now: before.get(key).cloned(),
            then: Some(value.clone()),
        })
        .collect();
    let identity = match &copy.private_key {
        None => BackupIdentity::Absent,
        Some(_)
            if copy
                .public_key
                .eq_ignore_ascii_case(&crate::meshcore::hex(public_key)) =>
        {
            BackupIdentity::Same
        }
        Some(_) => BackupIdentity::Other,
    };
    let slots = channels
        .iter()
        .chain(&backup.channels)
        .map(|(slot, _, _)| *slot)
        .collect::<std::collections::BTreeSet<_>>();
    let find = |list: &[(u8, String, [u8; 16])], slot: u8| {
        list.iter()
            .find(|(at, _, _)| *at == slot)
            .map(|(_, name, secret)| (name.clone(), *secret))
    };
    let channels = slots
        .into_iter()
        .filter_map(|slot| {
            let (was, will) = (find(channels, slot), find(&backup.channels, slot));
            (was != will).then(|| ChannelDifference {
                slot: u32::from(slot),
                key: was.as_ref().map(|c| c.1) != will.as_ref().map(|c| c.1),
                now: was.map(|c| c.0),
                then: will.map(|c| c.0),
            })
        })
        .collect();
    Ok(BackupPreview {
        kind: RadioKind::Meshcore,
        made_at: Some(copy.made_at),
        name: Some(copy.name.clone()),
        identity,
        settings,
        channels,
        favorites: u32::try_from(backup.favorites.len()).unwrap_or(u32::MAX),
    })
}

// ---- Kept copies ----

/// Where those made on their own are kept, within a radio's folder.
const SCHEDULED: &str = "scheduled";

/// Where a radio's copies are kept: those made when asked, and in
/// [`SCHEDULED`] those made on their own.
pub fn folder(data: &Path, radio: meshctl_api::RadioId) -> PathBuf {
    data.join("backups").join(radio.to_string())
}

/// Whether a name is one of a copy's, as meshctl names them: nothing that
/// could reach out of its folder.
fn named(name: &str) -> bool {
    !name.starts_with('.')
        && (name.ends_with(".cfg") || name.ends_with(".json"))
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// A copy kept, as its file says it.
fn kept_one(path: &Path, scheduled: bool) -> Option<KeptBackup> {
    let name = path.file_name()?.to_str()?;
    if !named(name) {
        return None;
    }
    let meta = std::fs::metadata(path)
        .ok()
        .filter(std::fs::Metadata::is_file)?;
    let made_at = meta
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs();
    Some(KeptBackup {
        name: name.to_owned(),
        made_at: i64::try_from(made_at).unwrap_or(i64::MAX),
        size: meta.len(),
        scheduled,
    })
}

/// Every copy kept in a radio's folder, the newest first.
pub fn kept(folder: &Path) -> Vec<KeptBackup> {
    let mut all = Vec::new();
    for (dir, scheduled) in [(folder.to_owned(), false), (folder.join(SCHEDULED), true)] {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        all.extend(
            entries
                .filter_map(Result::ok)
                .filter_map(|entry| kept_one(&entry.path(), scheduled)),
        );
    }
    all.sort_by(|a, b| b.made_at.cmp(&a.made_at).then(b.name.cmp(&a.name)));
    all
}

/// A copy kept in a radio's folder, by its name: where it is, if it is.
pub fn find(folder: &Path, name: &str) -> Option<PathBuf> {
    if !named(name) {
        return None;
    }
    [folder.join(name), folder.join(SCHEDULED).join(name)]
        .into_iter()
        .find(|path| path.is_file())
}

/// Keeps a copy in a radio's folder, which only its owner may read, as it
/// holds keys: under its name, or the next free after it.
pub fn keep(
    folder: &Path,
    name: &str,
    bytes: &[u8],
    scheduled: bool,
) -> std::io::Result<KeptBackup> {
    use std::io::Write;
    let dir = if scheduled {
        folder.join(SCHEDULED)
    } else {
        folder.to_owned()
    };
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(&dir)?;
    let (stem, extension) = name.rsplit_once('.').unwrap_or((name, ""));
    for n in 1..100 {
        let candidate = if n == 1 {
            name.to_owned()
        } else {
            format!("{stem}-{n}.{extension}")
        };
        let path = dir.join(&candidate);
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = match options.open(&path) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        };
        file.write_all(bytes)?;
        file.sync_all()?;
        return kept_one(&path, scheduled).ok_or_else(|| std::io::Error::other("unreadable"));
    }
    Err(std::io::Error::other("no free name"))
}

/// Lets go of the oldest copies made on their own, past the `keep` newest.
/// Returns how many went.
pub fn prune(folder: &Path, keep: u32) -> std::io::Result<usize> {
    let scheduled: Vec<KeptBackup> = kept(folder).into_iter().filter(|k| k.scheduled).collect();
    let mut gone = 0;
    for old in scheduled.iter().skip(keep as usize) {
        std::fs::remove_file(folder.join(SCHEDULED).join(&old.name))?;
        gone += 1;
    }
    Ok(gone)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn radio() -> Settings {
        let mut settings = Settings {
            owner: Some(pb::User {
                long_name: "Casa".into(),
                short_name: "CASA".into(),
                ..Default::default()
            }),
            ..Default::default()
        };
        settings.config.lora = Some(pb::config::LoRaConfig {
            region: pb::config::lo_ra_config::RegionCode::Eu868 as i32,
            hop_limit: 3,
            ..Default::default()
        });
        settings.config.security = Some(pb::config::SecurityConfig {
            private_key: vec![1; 32],
            public_key: vec![2; 32],
            ..Default::default()
        });
        settings.config.position = Some(pb::config::PositionConfig {
            fixed_position: true,
            ..Default::default()
        });
        settings.keep_module(&pb::ModuleConfig {
            payload_variant: Some(pb::module_config::PayloadVariant::Mqtt(
                pb::module_config::MqttConfig {
                    enabled: true,
                    address: "mqtt.example".into(),
                    ..Default::default()
                },
            )),
        });
        settings.channels.insert(
            0,
            pb::Channel {
                index: 0,
                settings: Some(pb::ChannelSettings {
                    name: "Casa".into(),
                    psk: vec![1],
                    ..Default::default()
                }),
                role: channel::Role::Primary as i32,
            },
        );
        for index in 1..CHANNEL_SLOTS {
            settings.channels.insert(
                index,
                pb::Channel {
                    index: index as i32,
                    settings: None,
                    role: channel::Role::Disabled as i32,
                },
            );
        }
        settings
    }

    #[test]
    fn a_meshtastic_copy_put_back_changes_nothing() {
        let now = radio();
        let profile = meshtastic(&now, Some((432_000_000, -80_000_000, Some(20))));
        let bytes = profile.encode_to_vec();
        let Some(Copy::Meshtastic(read)) = read(RadioKind::Meshtastic, &bytes) else {
            panic!("its own copy is read");
        };
        assert_eq!(*read, profile);
        assert_eq!(read.long_name.as_deref(), Some("Casa"));
        assert!(
            read.channel_url
                .as_deref()
                .unwrap()
                .starts_with("https://meshtastic.org/e/#")
        );
        assert_eq!(
            read.module_config
                .as_ref()
                .unwrap()
                .mqtt
                .as_ref()
                .unwrap()
                .address,
            "mqtt.example"
        );
        assert_eq!(
            read.fixed_position.as_ref().unwrap().latitude_i,
            Some(432_000_000)
        );
        let preview = meshtastic_preview(&now, &read);
        assert_eq!(preview.identity, BackupIdentity::Same);
        assert_eq!(preview.settings, Vec::new());
        assert_eq!(preview.channels, Vec::new());
        let change = meshtastic_change(&now, &read, true);
        assert!(change.configs.len() >= 3);
        assert_eq!(change.module_configs.len(), 1);
        assert_eq!(change.channels.len(), CHANNEL_SLOTS as usize);
        assert!(matches!(change.fixed_position, Some(FixedPosition::Set(_))));
    }

    #[test]
    fn a_meshtastic_copy_of_another_says_what_it_changes_keys_unsaid() {
        let now = radio();
        let mut other = radio();
        other.owner.as_mut().unwrap().long_name = "Monte".into();
        other.config.lora.as_mut().unwrap().hop_limit = 5;
        other.config.security.as_mut().unwrap().private_key = vec![9; 32];
        other
            .channels
            .get_mut(&0)
            .unwrap()
            .settings
            .as_mut()
            .unwrap()
            .psk = vec![7; 16];
        let profile = meshtastic(&other, None);
        let preview = meshtastic_preview(&now, &profile);
        assert_eq!(preview.identity, BackupIdentity::Other);
        let fields: Vec<_> = preview
            .settings
            .iter()
            .map(|d| format!("{}.{}", d.section, d.field))
            .collect();
        assert_eq!(fields, ["owner.long_name", "config.lora.hop_limit"]);
        assert_eq!(preview.channels.len(), 1);
        assert!(preview.channels[0].key);
        assert_eq!(preview.channels[0].now.as_deref(), Some("Casa"));
        // Its identity left as it is, its keys stay.
        let change = meshtastic_change(&now, &profile, false);
        let security = change
            .configs
            .iter()
            .find_map(|c| match &c.payload_variant {
                Some(pb::config::PayloadVariant::Security(s)) => Some(s.clone()),
                _ => None,
            });
        assert_eq!(security.unwrap().private_key, vec![1; 32]);
    }

    #[test]
    fn neither_kind_reads_the_others_copy_nor_anything_else() {
        let profile = meshtastic(&radio(), None).encode_to_vec();
        assert!(read(RadioKind::Meshcore, &profile).is_none());
        assert!(read(RadioKind::Meshtastic, b"{\"meshctl_backup\": 1}").is_none());
        assert!(read(RadioKind::Meshtastic, b"").is_none());
        assert!(read(RadioKind::Meshcore, b"[]").is_none());
    }

    #[test]
    fn copies_are_kept_found_and_let_go_only_if_scheduled() {
        let folder = std::env::temp_dir().join(format!("meshctl-backups-{}", std::process::id()));
        let asked = keep(&folder, "meshctl-Casa-1.cfg", b"one", false).unwrap();
        assert!(!asked.scheduled);
        // The same name again, the next free one.
        let again = keep(&folder, "meshctl-Casa-1.cfg", b"two", false).unwrap();
        assert_eq!(again.name, "meshctl-Casa-1-2.cfg");
        for n in 0..4 {
            keep(&folder, &format!("meshctl-Casa-s{n}.cfg"), b"s", true).unwrap();
        }
        assert_eq!(kept(&folder).len(), 6);
        assert!(find(&folder, "meshctl-Casa-s0.cfg").is_some());
        assert!(find(&folder, "../meshctl-Casa-1.cfg").is_none());
        assert!(find(&folder, "meshctl.db").is_none());
        assert_eq!(prune(&folder, 1).unwrap(), 3);
        let left = kept(&folder);
        assert_eq!(left.iter().filter(|k| k.scheduled).count(), 1);
        assert_eq!(left.iter().filter(|k| !k.scheduled).count(), 2);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(folder.join("meshctl-Casa-1.cfg"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_file_is_named_after_the_node_and_the_time() {
        assert_eq!(
            file_name("Casa ñ/1", RadioKind::Meshtastic, 1_765_000_000),
            "meshctl-Casa___1-20251206-054640.cfg"
        );
        assert_eq!(
            file_name("", RadioKind::Meshcore, 0),
            "meshctl-19700101-000000.json"
        );
    }
}
