// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! Stream framing of the Meshtastic client API, the same over serial and TCP
//! and in both directions: START1, START2, the payload length as a big endian
//! u16, then a `ToRadio` or `FromRadio` protobuf.

use bytes::{Buf, BytesMut};

pub const START1: u8 = 0x94;
pub const START2: u8 = 0xC3;
pub const HEADER_SIZE: usize = 4;
/// The firmware rejects anything longer; a header announcing more is garbage
/// that happened to contain START1 START2.
pub const MAX_PAYLOAD: usize = 512;

/// Frames a payload, or `None` if it is longer than the firmware accepts.
pub fn encode(payload: &[u8]) -> Option<Vec<u8>> {
    if payload.len() > MAX_PAYLOAD {
        return None;
    }
    let len = u16::try_from(payload.len()).ok()?;
    let mut buf = Vec::with_capacity(HEADER_SIZE + payload.len());
    buf.extend_from_slice(&[START1, START2]);
    buf.extend_from_slice(&len.to_be_bytes());
    buf.extend_from_slice(payload);
    Some(buf)
}

/// The longest line of text kept whole: the firmware's are shorter; past it,
/// what came is a line of its own.
pub const MAX_LINE: usize = 512;

/// Splits a byte stream into frame payloads. Bytes outside a frame are kept
/// aside, by lines, for [`FrameParser::lines`]: on serial the firmware prints
/// its log in plain text between frames until a client speaks to it, and
/// clients send a run of START2 to wake the device.
#[derive(Debug, Default)]
pub struct FrameParser {
    buffer: BytesMut,
    /// Text of a line not ended yet.
    text: Vec<u8>,
    /// Lines ended, not taken yet.
    lines: Vec<Vec<u8>>,
}

impl FrameParser {
    pub fn new() -> Self {
        Self::default()
    }

    /// Takes in whatever was read and returns every frame it completed.
    pub fn feed(&mut self, data: &[u8]) -> Vec<Vec<u8>> {
        self.buffer.extend_from_slice(data);
        let mut frames = Vec::new();

        loop {
            // Resynchronize on START1: what comes before is text.
            match self.buffer.iter().position(|&b| b == START1) {
                Some(i) => {
                    let text = self.buffer.split_to(i);
                    self.text(&text);
                }
                None => {
                    let text = self.buffer.split();
                    self.text(&text);
                    break;
                }
            }
            if self.buffer.len() < HEADER_SIZE {
                break;
            }
            if self.buffer[1] != START2 {
                let text = self.buffer.split_to(1);
                self.text(&text);
                continue;
            }
            let len = usize::from(u16::from_be_bytes([self.buffer[2], self.buffer[3]]));
            if len > MAX_PAYLOAD {
                tracing::trace!(len, "oversized frame header, resynchronizing");
                let text = self.buffer.split_to(1);
                self.text(&text);
                continue;
            }
            if self.buffer.len() < HEADER_SIZE + len {
                break;
            }
            self.buffer.advance(HEADER_SIZE);
            frames.push(self.buffer.split_to(len).to_vec());
        }

        frames
    }

    /// The lines of text ended between frames since last asked, without
    /// their line ends.
    pub fn lines(&mut self) -> Vec<Vec<u8>> {
        std::mem::take(&mut self.lines)
    }

    fn text(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            if byte == b'\n' {
                self.end_line();
            } else {
                self.text.push(byte);
                if self.text.len() >= MAX_LINE {
                    self.end_line();
                }
            }
        }
    }

    fn end_line(&mut self) {
        let mut line = std::mem::take(&mut self.text);
        if line.last() == Some(&b'\r') {
            line.pop();
        }
        self.lines.push(line);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn framed(payload: &[u8]) -> Vec<u8> {
        encode(payload).expect("the payload fits")
    }

    #[test]
    fn roundtrip() {
        let payload = vec![0x01, 0x02, 0x03];
        let mut parser = FrameParser::new();
        assert_eq!(parser.feed(&framed(&payload)), vec![payload]);
    }

    #[test]
    fn partial_feed() {
        let payload = vec![7u8; 300];
        let encoded = framed(&payload);
        let mut parser = FrameParser::new();
        assert!(parser.feed(&encoded[..1]).is_empty());
        assert!(parser.feed(&encoded[1..10]).is_empty());
        assert_eq!(parser.feed(&encoded[10..]), vec![payload]);
    }

    #[test]
    fn skips_debug_text_and_wake_bytes() {
        let mut stream = b"INFO | booting\r\n".to_vec();
        stream.extend_from_slice(&[START2; 32]);
        stream.extend_from_slice(&framed(&[1]));
        stream.extend_from_slice(b"DEBUG | \x94 stray\n");
        stream.extend_from_slice(&framed(&[2, 3]));
        let mut parser = FrameParser::new();
        assert_eq!(parser.feed(&stream), vec![vec![1], vec![2, 3]]);
    }

    #[test]
    fn the_text_between_frames_is_kept_by_lines() {
        let mut stream = b"INFO  | booting\r\nDEBUG | half".to_vec();
        stream.extend_from_slice(&framed(&[1]));
        stream.extend_from_slice(b" a line\r\n\x94 stray\n");
        let mut parser = FrameParser::new();
        assert_eq!(parser.feed(&stream[..20]), Vec::<Vec<u8>>::new());
        assert_eq!(parser.lines(), vec![b"INFO  | booting".to_vec()]);
        assert_eq!(parser.feed(&stream[20..]), vec![vec![1]]);
        assert_eq!(
            parser.lines(),
            vec![b"DEBUG | half a line".to_vec(), b"\x94 stray".to_vec()]
        );
        assert!(parser.lines().is_empty());
    }

    #[test]
    fn a_line_too_long_is_cut() {
        let mut parser = FrameParser::new();
        parser.feed(&[b'a'; MAX_LINE + 3]);
        assert_eq!(parser.lines(), vec![vec![b'a'; MAX_LINE]]);
        parser.feed(b"\n");
        assert_eq!(parser.lines(), vec![b"aaa".to_vec()]);
    }

    #[test]
    fn oversized_header_is_garbage() {
        let mut stream = vec![START1, START2, 0xFF, 0xFF];
        stream.extend_from_slice(&framed(&[9]));
        let mut parser = FrameParser::new();
        assert_eq!(parser.feed(&stream), vec![vec![9]]);
    }

    #[test]
    fn refuses_to_frame_what_the_firmware_would_reject() {
        assert!(encode(&[0; MAX_PAYLOAD]).is_some());
        assert!(encode(&[0; MAX_PAYLOAD + 1]).is_none());
    }
}
