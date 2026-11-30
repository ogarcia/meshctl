// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! The radio's clients, each on a TCP link of its own, its frames framed as
//! the firmware frames them.

use crate::commands::{Listing, answer, listing};
use crate::radio::{Event, Radio};
use meshctl_core::meshcore::protocol::{FROM_CLIENT, FROM_RADIO};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::broadcast;

/// What a client sends, by its first byte, as the firmware's companion
/// radio names it (examples/companion_radio, MeshCore 75b04ef).
const COMMANDS: &[(u8, &str)] = &[
    (0x01, "CMD_APP_START"),
    (0x02, "CMD_SEND_TXT_MSG"),
    (0x03, "CMD_SEND_CHANNEL_TXT_MSG"),
    (0x04, "CMD_GET_CONTACTS"),
    (0x05, "CMD_GET_DEVICE_TIME"),
    (0x06, "CMD_SET_DEVICE_TIME"),
    (0x07, "CMD_SEND_SELF_ADVERT"),
    (0x08, "CMD_SET_ADVERT_NAME"),
    (0x09, "CMD_ADD_UPDATE_CONTACT"),
    (0x0a, "CMD_SYNC_NEXT_MESSAGE"),
    (0x0b, "CMD_SET_RADIO_PARAMS"),
    (0x0c, "CMD_SET_RADIO_TX_POWER"),
    (0x0d, "CMD_RESET_PATH"),
    (0x0e, "CMD_SET_ADVERT_LATLON"),
    (0x0f, "CMD_REMOVE_CONTACT"),
    (0x10, "CMD_SHARE_CONTACT"),
    (0x11, "CMD_EXPORT_CONTACT"),
    (0x12, "CMD_IMPORT_CONTACT"),
    (0x13, "CMD_REBOOT"),
    (0x14, "CMD_GET_BATT_AND_STORAGE"),
    (0x15, "CMD_SET_TUNING_PARAMS"),
    (0x16, "CMD_DEVICE_QUERY"),
    (0x17, "CMD_EXPORT_PRIVATE_KEY"),
    (0x18, "CMD_IMPORT_PRIVATE_KEY"),
    (0x19, "CMD_SEND_RAW_DATA"),
    (0x1a, "CMD_SEND_LOGIN"),
    (0x1b, "CMD_SEND_STATUS_REQ"),
    (0x1c, "CMD_HAS_CONNECTION"),
    (0x1d, "CMD_LOGOUT"),
    (0x1e, "CMD_GET_CONTACT_BY_KEY"),
    (0x1f, "CMD_GET_CHANNEL"),
    (0x20, "CMD_SET_CHANNEL"),
    (0x21, "CMD_SIGN_START"),
    (0x22, "CMD_SIGN_DATA"),
    (0x23, "CMD_SIGN_FINISH"),
    (0x24, "CMD_SEND_TRACE_PATH"),
    (0x25, "CMD_SET_DEVICE_PIN"),
    (0x26, "CMD_SET_OTHER_PARAMS"),
    (0x27, "CMD_SEND_TELEMETRY_REQ"),
    (0x28, "CMD_GET_CUSTOM_VARS"),
    (0x29, "CMD_SET_CUSTOM_VAR"),
    (0x2a, "CMD_GET_ADVERT_PATH"),
    (0x2b, "CMD_GET_TUNING_PARAMS"),
    (0x32, "CMD_SEND_BINARY_REQ"),
    (0x33, "CMD_FACTORY_RESET"),
    (0x34, "CMD_SEND_PATH_DISCOVERY_REQ"),
    (0x36, "CMD_SET_FLOOD_SCOPE_KEY"),
    (0x37, "CMD_SEND_CONTROL_DATA"),
    (0x38, "CMD_GET_STATS"),
    (0x39, "CMD_SEND_ANON_REQ"),
    (0x3a, "CMD_SET_AUTOADD_CONFIG"),
    (0x3b, "CMD_GET_AUTOADD_CONFIG"),
    (0x3c, "CMD_GET_ALLOWED_REPEAT_FREQ"),
    (0x3d, "CMD_SET_PATH_HASH_MODE"),
    (0x3e, "CMD_SEND_CHANNEL_DATA"),
    (0x3f, "CMD_SET_DEFAULT_FLOOD_SCOPE"),
    (0x40, "CMD_GET_DEFAULT_FLOOD_SCOPE"),
    (0x41, "CMD_SEND_RAW_PACKET"),
    (0x42, "CMD_RUN_CLI_COMMAND"),
];

/// What the radio answers or pushes, by its first byte, as the firmware
/// names it.
const REPLIES: &[(u8, &str)] = &[
    (0x00, "RESP_CODE_OK"),
    (0x01, "RESP_CODE_ERR"),
    (0x02, "RESP_CODE_CONTACTS_START"),
    (0x03, "RESP_CODE_CONTACT"),
    (0x04, "RESP_CODE_END_OF_CONTACTS"),
    (0x05, "RESP_CODE_SELF_INFO"),
    (0x06, "RESP_CODE_SENT"),
    (0x07, "RESP_CODE_CONTACT_MSG_RECV"),
    (0x08, "RESP_CODE_CHANNEL_MSG_RECV"),
    (0x09, "RESP_CODE_CURR_TIME"),
    (0x0a, "RESP_CODE_NO_MORE_MESSAGES"),
    (0x0b, "RESP_CODE_EXPORT_CONTACT"),
    (0x0c, "RESP_CODE_BATT_AND_STORAGE"),
    (0x0d, "RESP_CODE_DEVICE_INFO"),
    (0x0e, "RESP_CODE_PRIVATE_KEY"),
    (0x0f, "RESP_CODE_DISABLED"),
    (0x10, "RESP_CODE_CONTACT_MSG_RECV_V3"),
    (0x11, "RESP_CODE_CHANNEL_MSG_RECV_V3"),
    (0x12, "RESP_CODE_CHANNEL_INFO"),
    (0x13, "RESP_CODE_SIGN_START"),
    (0x14, "RESP_CODE_SIGNATURE"),
    (0x15, "RESP_CODE_CUSTOM_VARS"),
    (0x16, "RESP_CODE_ADVERT_PATH"),
    (0x17, "RESP_CODE_TUNING_PARAMS"),
    (0x18, "RESP_CODE_STATS"),
    (0x19, "RESP_CODE_AUTOADD_CONFIG"),
    (0x1b, "RESP_CODE_CHANNEL_DATA_RECV"),
    (0x1c, "RESP_CODE_DEFAULT_FLOOD_SCOPE"),
    (0x1d, "RESP_CODE_CLI_REPLY"),
    (0x80, "PUSH_CODE_ADVERT"),
    (0x81, "PUSH_CODE_PATH_UPDATED"),
    (0x82, "PUSH_CODE_SEND_CONFIRMED"),
    (0x83, "PUSH_CODE_MSG_WAITING"),
    (0x84, "PUSH_CODE_RAW_DATA"),
    (0x85, "PUSH_CODE_LOGIN_SUCCESS"),
    (0x86, "PUSH_CODE_LOGIN_FAIL"),
    (0x87, "PUSH_CODE_STATUS_RESPONSE"),
    (0x88, "PUSH_CODE_LOG_RX_DATA"),
    (0x89, "PUSH_CODE_TRACE_DATA"),
    (0x8a, "PUSH_CODE_NEW_ADVERT"),
    (0x8b, "PUSH_CODE_TELEMETRY_RESPONSE"),
    (0x8c, "PUSH_CODE_BINARY_RESPONSE"),
    (0x8d, "PUSH_CODE_PATH_DISCOVERY_RESPONSE"),
    (0x8e, "PUSH_CODE_CONTROL_DATA"),
    (0x8f, "PUSH_CODE_CONTACT_DELETED"),
    (0x90, "PUSH_CODE_CONTACTS_FULL"),
];

/// A command's name, as the firmware gives it, or its number in hex.
pub fn command_name(code: u8) -> String {
    named(COMMANDS, &[code])
}

/// A command's code, by the firmware's name for it.
pub fn command_code(name: &str) -> Option<u8> {
    COMMANDS
        .iter()
        .find(|(_, n)| *n == name)
        .map(|(code, _)| *code)
}

/// A frame's name, by its first byte, from a table; its number in hex if
/// the table has none.
fn named(table: &[(u8, &str)], payload: &[u8]) -> String {
    let Some(&code) = payload.first() else {
        return "EMPTY".into();
    };
    table
        .iter()
        .find(|(c, _)| *c == code)
        .map_or_else(|| format!("0x{code:02x}"), |(_, name)| (*name).to_owned())
}

/// What is said of a frame on the wire: its `code`, by name and number,
/// and its `raw` bytes, in hex, its code among them.
fn wire(table: &[(u8, &str)], payload: &[u8]) -> serde_json::Value {
    serde_json::json!({
        "message": {"code": named(table, payload), "number": payload.first()},
        "raw": meshctl_fakes::hex(payload),
    })
}

/// Sends a client a frame, said of its kind.
async fn write(
    writer: &mut tokio::net::tcp::OwnedWriteHalf,
    payload: &[u8],
    kind: meshctl_fakes::Kind,
) -> std::io::Result<()> {
    let what = if kind == meshctl_fakes::Kind::Heard {
        "pushed"
    } else {
        "answered"
    };
    meshctl_fakes::told(
        kind,
        wire(REPLIES, payload),
        format!("{what} {}", named(REPLIES, payload)),
    );
    writer.write_all(&frame(payload)).await
}

/// How long between two contacts listed, as a radio's loop takes, its link
/// not to be written too fast.
const LISTING_PACE: std::time::Duration = std::time::Duration::from_millis(2);

pub fn frame(payload: &[u8]) -> Vec<u8> {
    let mut framed = vec![FROM_RADIO];
    framed.extend(u16::try_from(payload.len()).unwrap_or(0).to_le_bytes());
    framed.extend(payload);
    framed
}

/// One client, from connecting until it goes.
pub async fn serve(
    stream: TcpStream,
    radio: Arc<Mutex<Radio>>,
    events: broadcast::Sender<Event>,
) -> std::io::Result<()> {
    let (mut reader, mut writer) = stream.into_split();
    let mut pushed = events.subscribe();
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 1024];
    // Its contacts being listed, one at a time, as the firmware's loop
    // sends them, a command come meanwhile answered first.
    let mut listed: Option<Listing> = None;
    loop {
        tokio::select! {
            biased;
            read = reader.read(&mut chunk) => {
                let n = read?;
                if n == 0 {
                    return Ok(());
                }
                buffer.extend_from_slice(&chunk[..n]);
                // Every whole command in what came, each answered in turn.
                loop {
                    let Some(start) = buffer.iter().position(|&b| b == FROM_CLIENT) else {
                        buffer.clear();
                        break;
                    };
                    buffer.drain(..start);
                    if buffer.len() < 3 {
                        break;
                    }
                    let len = usize::from(u16::from_le_bytes([buffer[1], buffer[2]]));
                    if buffer.len() < 3 + len {
                        break;
                    }
                    let command: Vec<u8> = buffer.drain(..3 + len).skip(3).collect();
                    let received = meshctl_fakes::told(
                        meshctl_fakes::Kind::Received,
                        wire(COMMANDS, &command),
                        format!("received {}", named(COMMANDS, &command)),
                    );
                    // A session opened or asked about: its configuration,
                    // as a Meshtastic client's want_config.
                    if matches!(command.first(), Some(0x01 | 0x16)) {
                        meshctl_fakes::tell!(
                            ConfigAsked,
                            {"of": received, "code": named(COMMANDS, &command)},
                            "{} asked for",
                            named(COMMANDS, &command)
                        );
                    }
                    // Held, as a stall says, nothing else done meanwhile.
                    let held = radio.lock().unwrap().stall_for(&command);
                    if let Some(ms) = held {
                        meshctl_fakes::say!("{} held {ms} ms", named(COMMANDS, &command));
                        tokio::time::sleep(std::time::Duration::from_millis(ms)).await;
                    }
                    // GET_CONTACTS: begun here, refused while one is.
                    let answers = if command.first() == Some(&0x04) {
                        if listed.is_some() {
                            vec![vec![0x01, 4]]
                        } else {
                            let begun = listing(&radio.lock().unwrap(), &command[1..]);
                            let start = begun.start();
                            listed = Some(begun);
                            start
                        }
                    } else {
                        answer(&command, &radio, &events)
                    };
                    for answer in answers {
                        write(&mut writer, &answer, meshctl_fakes::Kind::Answered).await?;
                    }
                }
            }
            event = pushed.recv() => match event {
                Ok(Event::Push(payload)) => {
                    write(&mut writer, &payload, meshctl_fakes::Kind::Heard).await?;
                }
                Ok(Event::Drop) => return Ok(()),
                Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(broadcast::error::RecvError::Closed) => return Ok(()),
            },
            // The next contact listed, or its end.
            () = tokio::time::sleep(LISTING_PACE), if listed.is_some() => {
                let Some(listing) = listed.as_mut() else { continue };
                match listing.contacts.pop_front() {
                    Some(contact) => write(&mut writer, &contact, meshctl_fakes::Kind::Answered).await?,
                    None => {
                        let end = listing.end();
                        listed = None;
                        write(&mut writer, &end, meshctl_fakes::Kind::Answered).await?;
                    }
                }
            }
        }
    }
}
