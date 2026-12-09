// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! The daemon's API, as the command line asks it: plainly, a request at a
//! time, and its event stream read on a thread of its own.

use crate::config::Settings;
use crate::i18n::{t, tf};
use anyhow::{Context, Result, anyhow};
use meshctl_api::events::{CLOSE_UNAUTHORIZED, EVENTS_PATH, Hello, ServerMessage};
use meshctl_api::{API_V1, ErrorCode, TOKEN_HEADER};
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::sync::mpsc;
use std::time::Duration;
use tungstenite::Message;
use tungstenite::protocol::frame::coding::CloseCode;

/// How long a request may take, whole.
const TIMEOUT: Duration = Duration::from_secs(30);

/// What the daemon refused, and why.
#[derive(Debug)]
pub struct Refused {
    pub status: u16,
    pub code: Option<ErrorCode>,
    /// How long to wait, in seconds, when it says.
    pub retry_after: Option<u64>,
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let text = match self.code {
            Some(ErrorCode::Unauthorized) => t("error.unauthorized"),
            Some(ErrorCode::NotFound) => t("error.not_found"),
            Some(ErrorCode::RadioNotConnected) => t("error.radio_not_connected"),
            Some(ErrorCode::InvalidMessage) => t("error.invalid_message"),
            Some(ErrorCode::InvalidNode) => t("error.invalid_node"),
            Some(ErrorCode::InvalidChannel) => t("error.invalid_channel"),
            Some(ErrorCode::UnsupportedKind) => t("error.unsupported_kind"),
            Some(ErrorCode::NoPath) => t("error.no_path"),
            Some(ErrorCode::TooSoon) => match self.retry_after {
                Some(wait) => tf("error.too_soon_wait", &[("seconds", &wait.to_string())]),
                None => t("error.too_soon"),
            },
            Some(code) => {
                let code = serde_json::to_value(code)
                    .ok()
                    .and_then(|v| v.as_str().map(str::to_owned))
                    .unwrap_or_default();
                tf("error.refused_code", &[("code", &code)])
            }
            None => tf(
                "error.refused_status",
                &[("status", &self.status.to_string())],
            ),
        };
        f.write_str(&text)
    }
}

impl std::error::Error for Refused {}

/// The daemon, as the settings say where.
pub struct Client {
    agent: ureq::Agent,
    url: String,
    token: Option<String>,
}

impl Client {
    pub fn new(settings: &Settings) -> Self {
        let agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(TIMEOUT))
            .build()
            .into();
        Self {
            agent,
            url: settings.url.clone(),
            token: settings.token.clone(),
        }
    }

    fn address(&self, path: &str) -> String {
        format!("{}{API_V1}{path}", self.url)
    }

    fn unreachable(&self) -> String {
        tf("error.unreachable", &[("url", &self.url)])
    }

    /// What the API answers at a path.
    ///
    /// # Errors
    ///
    /// If the daemon cannot be reached, refuses, or answers what is not that.
    pub fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        let mut request = self.agent.get(self.address(path));
        if let Some(token) = &self.token {
            request = request.header(TOKEN_HEADER, token);
        }
        let response = request.call().with_context(|| self.unreachable())?;
        read(response)
    }

    /// What the API answers at a path asked with a query, its values
    /// encoded as a URL needs them.
    ///
    /// # Errors
    ///
    /// As [`Client::get`].
    pub fn get_query<T: DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, String)],
    ) -> Result<T> {
        let mut request = self
            .agent
            .get(self.address(path))
            .query_pairs(query.iter().map(|(k, v)| (*k, v.as_str())));
        if let Some(token) = &self.token {
            request = request.header(TOKEN_HEADER, token);
        }
        let response = request.call().with_context(|| self.unreachable())?;
        read(response)
    }

    /// What the API answers to what is sent to a path.
    ///
    /// # Errors
    ///
    /// As [`Client::get`].
    pub fn post<B: Serialize, T: DeserializeOwned>(&self, path: &str, body: &B) -> Result<T> {
        let mut request = self.agent.post(self.address(path));
        if let Some(token) = &self.token {
            request = request.header(TOKEN_HEADER, token);
        }
        let response = request
            .send_json(body)
            .with_context(|| self.unreachable())?;
        read(response)
    }

    /// The event stream, from when the daemon lets the client in: what it
    /// sends, as it sends it, read on a thread of its own; an error last,
    /// when it ends.
    ///
    /// # Errors
    ///
    /// If the daemon cannot be reached, or does not let the client in.
    pub fn events(&self) -> Result<mpsc::Receiver<Result<ServerMessage>>> {
        let url = self.address(EVENTS_PATH).replacen("http", "ws", 1);
        let (mut socket, _) = tungstenite::connect(&url).with_context(|| self.unreachable())?;
        let hello = Hello {
            token: self.token.clone(),
        };
        socket.send(Message::text(serde_json::to_string(&hello)?))?;
        // Nothing passes before it is let in.
        loop {
            match socket.read() {
                Ok(Message::Text(text)) => match serde_json::from_str(&text) {
                    Ok(ServerMessage::Ready) => break,
                    Ok(ServerMessage::Error { error }) => {
                        return Err(Refused {
                            status: 401,
                            code: Some(error),
                            retry_after: None,
                        }
                        .into());
                    }
                    _ => {}
                },
                Ok(Message::Close(Some(frame)))
                    if frame.code == CloseCode::from(CLOSE_UNAUTHORIZED) =>
                {
                    return Err(Refused {
                        status: 401,
                        code: Some(ErrorCode::Unauthorized),
                        retry_after: None,
                    }
                    .into());
                }
                Ok(Message::Close(_)) => return Err(anyhow!(t("error.events_closed"))),
                Ok(_) => {}
                Err(err) => return Err(err).with_context(|| self.unreachable()),
            }
        }
        let (tell, told) = mpsc::channel();
        std::thread::spawn(move || {
            loop {
                let said = match socket.read() {
                    Ok(Message::Text(text)) => match serde_json::from_str(&text) {
                        Ok(message) => Ok(message),
                        // One a newer daemon sends, that this does not know.
                        Err(_) => continue,
                    },
                    Ok(Message::Close(_)) => Err(anyhow!(t("error.events_closed"))),
                    Ok(_) => continue,
                    Err(err) => Err(anyhow!(err).context(t("error.events_closed"))),
                };
                let ended = said.is_err();
                if tell.send(said).is_err() || ended {
                    return;
                }
            }
        });
        Ok(told)
    }
}

/// An answer read as what it should be, or as the refusal it is.
fn read<T: DeserializeOwned>(mut response: ureq::http::Response<ureq::Body>) -> Result<T> {
    let status = response.status();
    if status.is_success() {
        return response
            .body_mut()
            .read_json()
            .context(t("error.unexpected_answer"));
    }
    let retry_after = response
        .headers()
        .get("retry-after")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse().ok());
    let code = response
        .body_mut()
        .read_json::<meshctl_api::Error>()
        .ok()
        .map(|e| e.error);
    Err(Refused {
        status: status.as_u16(),
        code,
        retry_after,
    }
    .into())
}
