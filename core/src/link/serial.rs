// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

use super::{Framing, Link};
use meshctl_proto::frame;
use std::io;
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio_serial::{SerialPort, SerialPortBuilderExt};

pub async fn connect(path: &str, baud: u32, framing: Framing) -> io::Result<Link> {
    let mut port = tokio_serial::new(path, baud).open_native_async()?;
    // Someone at the other end, as Linux and browsers say on opening and
    // Windows does not: a radio with USB of its own (nRF52, ESP32-S3) sends
    // nothing until told so. DTR first: RTS alone would reset an ESP32
    // wired to be flashed through them.
    if let Err(error) = port
        .write_data_terminal_ready(true)
        .and_then(|()| port.write_request_to_send(true))
    {
        tracing::debug!(%error, path, "cannot raise the serial port's DTR and RTS");
    }

    if framing == Framing::Meshtastic {
        // Like the official clients: a run of START2 wakes a sleeping device
        // and gets the firmware out of the middle of a half-read frame.
        port.write_all(&[frame::START2; 32]).await?;
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    Ok(super::spawn(port, "serial", framing))
}
