// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! MQTT 3.1.1 as little as a Meshtastic radio's link to its broker takes,
//! as the firmware's PubSubClient has it: CONNECT with a clean session,
//! SUBSCRIBE at QoS 0, PUBLISH sent at QoS 0 and received at QoS 0 or 1,
//! PINGREQ and DISCONNECT. Nothing kept for a session, nothing sent again:
//! what is lost is lost, as the firmware loses it. For meshctl's link of a
//! radio through its client, and the fake radio's own.

use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// The most a packet read may take: a mesh packet is a few hundred bytes,
/// and anything far larger is skipped, not held.
pub const MAX_PACKET: usize = 256 * 1024;

/// How long the broker has to answer a CONNECT.
const CONNACK_WAIT: Duration = Duration::from_secs(10);

/// PINGREQ, the client's word that it is there.
pub const PINGREQ: [u8; 2] = [0xc0, 0];

/// DISCONNECT, the client leaving.
pub const DISCONNECT: [u8; 2] = [0xe0, 0];

/// A packet's remaining length, as it is written.
fn length(mut n: usize) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let mut byte = u8::try_from(n % 128).unwrap_or(0);
        n /= 128;
        if n > 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if n == 0 {
            return out;
        }
    }
}

/// A string, as MQTT writes one: its length, then its bytes.
fn string(text: &str) -> Vec<u8> {
    let mut out = u16::try_from(text.len())
        .unwrap_or(u16::MAX)
        .to_be_bytes()
        .to_vec();
    out.extend(text.as_bytes());
    out
}

/// A packet, its first byte and the rest.
fn packet(first: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![first];
    out.extend(length(body.len()));
    out.extend(body);
    out
}

/// CONNECT: a clean session, its client id, the user and password given
/// (none if empty), and how long the broker may go without hearing from it.
#[must_use]
pub fn connect(client: &str, username: &str, password: &str, keep_alive: Duration) -> Vec<u8> {
    let mut flags = 0x02;
    let mut payload = string(client);
    if !username.is_empty() {
        flags |= 0x80;
        payload.extend(string(username));
        if !password.is_empty() {
            flags |= 0x40;
            payload.extend(string(password));
        }
    }
    let mut body = string("MQTT");
    body.extend([4, flags]);
    let keep_alive = u16::try_from(keep_alive.as_secs()).unwrap_or(u16::MAX);
    body.extend(keep_alive.to_be_bytes());
    body.extend(payload);
    packet(0x10, &body)
}

/// SUBSCRIBE to every topic, at QoS 0.
#[must_use]
pub fn subscribe(topics: &[String]) -> Vec<u8> {
    let mut body = 1u16.to_be_bytes().to_vec();
    for topic in topics {
        body.extend(string(topic));
        body.push(0);
    }
    packet(0x82, &body)
}

/// PUBLISH at QoS 0, its topic and payload, retained or not.
#[must_use]
pub fn publish(topic: &str, payload: &[u8], retain: bool) -> Vec<u8> {
    let mut body = string(topic);
    body.extend(payload);
    packet(0x30 | u8::from(retain), &body)
}

/// PUBACK, the answer to a PUBLISH received at QoS 1.
#[must_use]
pub fn puback(id: u16) -> [u8; 4] {
    let [high, low] = id.to_be_bytes();
    [0x40, 2, high, low]
}

/// Reads one packet: its first byte and the rest; the rest empty, skipped,
/// if larger than [`MAX_PACKET`].
///
/// # Errors
///
/// As reading fails, or the stream ends.
pub async fn read<R: AsyncRead + Unpin>(stream: &mut R) -> std::io::Result<(u8, Vec<u8>)> {
    let first = stream.read_u8().await?;
    let mut size = 0usize;
    for shift in (0..4).map(|i| 7 * i) {
        let byte = stream.read_u8().await?;
        size |= usize::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            break;
        }
    }
    if size > MAX_PACKET {
        let size = u64::try_from(size).unwrap_or(u64::MAX);
        tokio::io::copy(&mut (&mut *stream).take(size), &mut tokio::io::sink()).await?;
        return Ok((first, Vec::new()));
    }
    let mut body = vec![0; size];
    stream.read_exact(&mut body).await?;
    Ok((first, body))
}

/// A PUBLISH received.
#[derive(Debug, PartialEq, Eq)]
pub struct Publish<'a> {
    pub topic: String,
    /// Its packet id, if it wants a PUBACK.
    pub id: Option<u16>,
    pub retain: bool,
    pub payload: &'a [u8],
}

/// The PUBLISH a packet read is, if it is one, and whole.
#[must_use]
pub fn published(first: u8, body: &[u8]) -> Option<Publish<'_>> {
    if first >> 4 != 3 {
        return None;
    }
    let qos = (first >> 1) & 3;
    let len = usize::from(u16::from_be_bytes([*body.first()?, *body.get(1)?]));
    let topic = String::from_utf8_lossy(body.get(2..2 + len)?).into_owned();
    let mut at = 2 + len;
    let id = if qos > 0 {
        let id = u16::from_be_bytes([*body.get(at)?, *body.get(at + 1)?]);
        at += 2;
        Some(id)
    } else {
        None
    };
    Some(Publish {
        topic,
        id,
        retain: first & 1 == 1,
        payload: body.get(at..)?,
    })
}

/// Connects on a stream already open: CONNECT, its CONNACK awaited and
/// read, and SUBSCRIBE to the topics, if any.
///
/// # Errors
///
/// As the stream fails, the broker says nothing in time, or refuses,
/// in its own words.
pub async fn open<S: AsyncRead + AsyncWrite + Unpin>(
    stream: &mut S,
    connect: &[u8],
    topics: &[String],
) -> std::io::Result<()> {
    stream.write_all(connect).await?;
    stream.flush().await?;
    let (first, body) = tokio::time::timeout(CONNACK_WAIT, read(stream))
        .await
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::TimedOut, "no CONNACK"))??;
    if first >> 4 != 2 {
        return Err(std::io::Error::other("no CONNACK"));
    }
    match body.get(1).copied() {
        Some(0) => {}
        code => return Err(std::io::Error::other(refused(code))),
    }
    if !topics.is_empty() {
        stream.write_all(&subscribe(topics)).await?;
        stream.flush().await?;
    }
    Ok(())
}

/// Why a CONNACK refuses, as MQTT 3.1.1 names its codes.
fn refused(code: Option<u8>) -> String {
    match code {
        Some(1) => "refused: protocol version not taken".into(),
        Some(2) => "refused: client id not taken".into(),
        Some(3) => "refused: server unavailable".into(),
        Some(4) => "refused: bad user name or password".into(),
        Some(5) => "refused: not authorized".into(),
        Some(code) => format!("refused, code {code}"),
        None => "refused".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_packet_is_written_and_read_as_the_protocol_has_it() {
        assert_eq!(length(0), vec![0]);
        assert_eq!(length(127), vec![127]);
        assert_eq!(length(128), vec![0x80, 1]);
        assert_eq!(length(16_383), vec![0xff, 0x7f]);
        let mut body = string("msh/EU_868/2/e/LongFast/!abcd");
        body.extend(7u16.to_be_bytes());
        body.extend(b"payload");
        let publish = published(0x33, &body).unwrap();
        assert_eq!(publish.topic, "msh/EU_868/2/e/LongFast/!abcd");
        assert_eq!(publish.id, Some(7));
        assert!(publish.retain);
        assert_eq!(publish.payload, b"payload");
        assert!(published(0x20, &body).is_none());
        assert_eq!(puback(0x0102), [0x40, 2, 1, 2]);
    }

    #[tokio::test]
    async fn what_is_sent_is_read_back() {
        let sent = publish("a/b", b"hello", false);
        let (first, body) = read(&mut sent.as_slice()).await.unwrap();
        let publish = published(first, &body).unwrap();
        assert_eq!((publish.topic.as_str(), publish.id), ("a/b", None));
        assert_eq!(publish.payload, b"hello");
    }

    #[tokio::test]
    async fn a_packet_too_large_is_skipped_and_the_next_read() {
        let mut stream = publish("big", &vec![0; MAX_PACKET + 1], false);
        stream.extend(publish("small", b"x", false));
        let mut stream = stream.as_slice();
        assert_eq!(read(&mut stream).await.unwrap(), (0x30, Vec::new()));
        let (first, body) = read(&mut stream).await.unwrap();
        assert_eq!(published(first, &body).unwrap().topic, "small");
    }

    #[test]
    fn connect_says_who_and_with_what() {
        let packet = connect("me", "user", "", Duration::from_secs(60));
        // Clean session and a user, no password.
        assert_eq!(packet[9], 0x82);
        assert_eq!(&packet[10..12], &60u16.to_be_bytes());
        let anonymous = connect("me", "", "secret", Duration::from_secs(60));
        assert_eq!(anonymous[9], 0x02);
    }

    #[tokio::test]
    async fn a_refusal_is_told_in_words() {
        // A CONNACK refusing for the user, read from the other end.
        let (mut ours, mut theirs) = tokio::io::duplex(64);
        let broker = tokio::spawn(async move {
            let _ = read(&mut theirs).await.unwrap();
            theirs.write_all(&[0x20, 2, 0, 4]).await.unwrap();
        });
        let error = open(
            &mut ours,
            &connect("me", "", "", Duration::from_secs(60)),
            &[],
        )
        .await
        .unwrap_err();
        assert_eq!(error.to_string(), "refused: bad user name or password");
        broker.await.unwrap();
    }
}
