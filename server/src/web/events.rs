// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! The event stream: a WebSocket that carries every change as it happens. How
//! a client talks to it is in [`meshctl_api::events`].

use super::{AppState, convert};
use axum::extract::State;
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::http::HeaderMap;
use axum::response::Response;
use meshctl_api::events::{CLOSE_UNAUTHORIZED, ClientMessage, Hello, ServerMessage};
use meshctl_api::{ErrorCode, TOKEN_HEADER};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tokio::sync::broadcast::error::RecvError;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

/// How long a client has to say hello before it is hung up on.
const HELLO_TIMEOUT: Duration = Duration::from_secs(10);

/// The close code for a first message that is not a hello: policy violation.
const CLOSE_BAD_HELLO: u16 = 1008;

/// The close code for a daemon that is stopping.
const CLOSE_GOING_AWAY: u16 = 1001;

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new().routes(routes!(events))
}

/// Event stream
///
/// A WebSocket. Send `{}`, or `{"token": "…"}` when the daemon asks for one, as
/// the first message; the daemon answers `{"type": "ready"}` and from then on
/// sends a `ServerMessage` for every change. With the wrong token it answers
/// `{"type": "error", "error": "unauthorized"}` and closes with code 4401.
///
/// The token may come instead in the `X-Meshctl-Token` header of the request
/// that opens it, as a proxy in front puts it on every request: then the
/// hello needs none.
#[utoipa::path(
    get,
    path = "/events",
    tag = "events",
    responses(
        (status = 101, description = "Switching to the WebSocket; messages are `ServerMessage`"),
        (status = 400, description = "Not a WebSocket request"),
    )
)]
async fn events(
    ws: WebSocketUpgrade,
    headers: HeaderMap,
    State(state): State<AppState>,
) -> Response {
    // Let in already, by a token in the request that opens it.
    let let_in = headers
        .get(TOKEN_HEADER)
        .is_some_and(|given| state.auth.allows(Some(given.as_bytes())));
    ws.on_upgrade(move |socket| stream(socket, state, let_in))
}

async fn stream(mut socket: WebSocket, state: AppState, let_in: bool) {
    let hello = tokio::time::timeout(HELLO_TIMEOUT, first_text(&mut socket))
        .await
        .ok()
        .flatten()
        .and_then(|text| serde_json::from_str::<Hello>(&text).ok());

    let Some(hello) = hello else {
        refuse(socket, ErrorCode::BadRequest, CLOSE_BAD_HELLO).await;
        return;
    };
    if !let_in && !state.auth.allows(hello.token.as_deref().map(str::as_bytes)) {
        refuse(socket, ErrorCode::Unauthorized, CLOSE_UNAUTHORIZED).await;
        return;
    }

    // Subscribed before saying ready, so that whatever the client reads after
    // `ready` is either already in what it reads or still to come as an event.
    let mut events = state.radios.subscribe();
    if send(&mut socket, &ServerMessage::Ready).await.is_err() {
        return;
    }
    // Which interface is served, for a page left open across an update.
    if let Some(build) = super::assets::build()
        && send(&mut socket, &ServerMessage::Interface { build })
            .await
            .is_err()
    {
        return;
    }
    // Whether the maps' sources are reached, for a panel that was told
    // otherwise by a daemon since gone: it is told only as it changes.
    if let Some(tiles) = state.radios.map_tiles()
        && send(
            &mut socket,
            &ServerMessage::MapsReachable {
                reachable: tiles.reachable(),
            },
        )
        .await
        .is_err()
    {
        return;
    }

    // Its number, for the conversation it says it shows; forgotten as it
    // goes, however it goes.
    static CLIENTS: AtomicU64 = AtomicU64::new(0);
    let client = CLIENTS.fetch_add(1, Ordering::Relaxed);
    let _gone = Gone(state.radios.clone(), client);

    loop {
        tokio::select! {
            () = state.radios.stopped() => {
                let _ = socket.send(Message::Close(Some(CloseFrame {
                    code: CLOSE_GOING_AWAY,
                    reason: "".into(),
                }))).await;
                return;
            }
            event = events.recv() => {
                let message = match event {
                    Ok(change) => match convert::change(change) {
                        Some(message) => message,
                        None => continue,
                    },
                    Err(RecvError::Lagged(_)) => ServerMessage::Lagged,
                    Err(RecvError::Closed) => return,
                };
                if send(&mut socket, &message).await.is_err() {
                    return;
                }
            }
            incoming = socket.recv() => match incoming {
                Some(Ok(Message::Close(_)) | Err(_)) | None => return,
                Some(Ok(Message::Text(text))) => {
                    // What it does not understand, it is not told of.
                    if let Ok(ClientMessage::Viewing { viewing }) = serde_json::from_str(&text) {
                        state.radios.set_viewing(client, viewing);
                    }
                }
                Some(Ok(_)) => {}
            },
        }
    }
}

/// A client of the event stream gone: it shows nothing any longer.
struct Gone(crate::radios::Radios, u64);

impl Drop for Gone {
    fn drop(&mut self) {
        self.0.set_viewing(self.1, None);
    }
}

/// The first text message, skipping pings; `None` if the client goes first.
async fn first_text(socket: &mut WebSocket) -> Option<String> {
    loop {
        match socket.recv().await? {
            Ok(Message::Text(text)) => return Some(text.to_string()),
            Ok(Message::Ping(_) | Message::Pong(_)) => {}
            _ => return None,
        }
    }
}

async fn send(socket: &mut WebSocket, message: &ServerMessage) -> Result<(), axum::Error> {
    let text = serde_json::to_string(message).expect("server messages serialize");
    socket.send(Message::Text(text.into())).await
}

async fn refuse(mut socket: WebSocket, error: ErrorCode, code: u16) {
    let _ = send(&mut socket, &ServerMessage::Error { error }).await;
    let _ = socket
        .send(Message::Close(Some(CloseFrame {
            code,
            reason: "".into(),
        })))
        .await;
}

#[cfg(test)]
mod tests {
    use crate::web::tests::app;
    use futures_util::{SinkExt, StreamExt};
    use meshctl_api::events::{CLOSE_UNAUTHORIZED, ServerMessage};
    use meshctl_api::{ErrorCode, LinkState};
    use std::time::Duration;
    use tokio_tungstenite::tungstenite::Message;

    type Client = tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >;

    /// A daemon on a port of its own, and a WebSocket to its event stream.
    async fn connect(token: Option<&str>) -> Client {
        connect_to(app(token).await).await
    }

    async fn connect_to(router: axum::Router) -> Client {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let (client, _) = tokio_tungstenite::connect_async(format!("ws://{address}/api/v1/events"))
            .await
            .unwrap();
        client
    }

    #[tokio::test]
    async fn the_stream_ends_when_the_daemon_stops() {
        let radios = crate::web::tests::radios().await;
        let router = crate::web::router(crate::web::AppState {
            auth: crate::web::Auth::new(None),
            radios: radios.clone(),
        });
        let mut client = connect_to(router).await;
        client.send(Message::text("{}")).await.unwrap();
        assert_eq!(message(receive(&mut client).await), ServerMessage::Ready);

        radios.stop().await;
        // Past which interface is served, if this build has one.
        let mut next = receive(&mut client).await;
        if matches!(&next, Some(Message::Text(text)) if text.contains("\"interface\"")) {
            next = receive(&mut client).await;
        }
        let Some(Message::Close(Some(frame))) = next else {
            panic!("a close frame");
        };
        assert_eq!(u16::from(frame.code), 1001);
    }

    #[tokio::test]
    async fn a_client_tells_what_it_shows_until_it_goes() {
        use meshctl_api::Peer;
        use meshctl_api::events::{ClientMessage, Viewing};

        let radios = crate::web::tests::radios().await;
        let router = crate::web::router(crate::web::AppState {
            auth: crate::web::Auth::new(None),
            radios: radios.clone(),
        });
        let mut client = connect_to(router).await;
        client.send(Message::text("{}")).await.unwrap();
        assert_eq!(message(receive(&mut client).await), ServerMessage::Ready);

        let peer = Peer::Channel { channel: 1 };
        let say = |viewing| {
            Message::text(serde_json::to_string(&ClientMessage::Viewing { viewing }).unwrap())
        };
        client
            .send(say(Some(Viewing { radio: 4, peer })))
            .await
            .unwrap();
        let viewed = || async {
            for _ in 0..50 {
                if radios.viewed(4, peer) {
                    return true;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            false
        };
        assert!(viewed().await);
        assert!(!radios.viewed(4, Peer::Channel { channel: 2 }));

        // Gone: it shows nothing.
        client.close(None).await.unwrap();
        for _ in 0..50 {
            if !radios.viewed(4, peer) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("still viewed after the client went");
    }

    async fn receive(client: &mut Client) -> Option<Message> {
        tokio::time::timeout(Duration::from_secs(5), client.next())
            .await
            .expect("an answer in time")
            .map(Result::unwrap)
    }

    fn message(raw: Option<Message>) -> ServerMessage {
        let Some(Message::Text(text)) = raw else {
            panic!("a text message, not {raw:?}");
        };
        serde_json::from_str(&text).unwrap()
    }

    #[tokio::test]
    async fn hello_then_ready() {
        let mut client = connect(None).await;
        client.send(Message::text("{}")).await.unwrap();
        assert_eq!(message(receive(&mut client).await), ServerMessage::Ready);
        // Then which interface is served, when there is one.
        if let Some(build) = crate::web::assets::build() {
            assert_eq!(
                message(receive(&mut client).await),
                ServerMessage::Interface { build }
            );
        }
    }

    #[tokio::test]
    async fn the_token_goes_in_the_hello() {
        let mut client = connect(Some("s3cret")).await;
        client
            .send(Message::text(r#"{"token":"s3cret"}"#))
            .await
            .unwrap();
        assert_eq!(message(receive(&mut client).await), ServerMessage::Ready);
    }

    /// A daemon on a port of its own, and a WebSocket to its event stream
    /// opened with a token in its header, as a proxy puts it.
    async fn connect_with_header(token: &str, header: &str) -> Client {
        use tokio_tungstenite::tungstenite::client::IntoClientRequest;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let router = app(Some(token)).await;
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let mut request = format!("ws://{address}/api/v1/events")
            .into_client_request()
            .unwrap();
        request
            .headers_mut()
            .insert(meshctl_api::TOKEN_HEADER, header.parse().unwrap());
        let (client, _) = tokio_tungstenite::connect_async(request).await.unwrap();
        client
    }

    #[tokio::test]
    async fn or_in_the_header_that_opens_it() {
        let mut client = connect_with_header("s3cret", "s3cret").await;
        client.send(Message::text("{}")).await.unwrap();
        assert_eq!(message(receive(&mut client).await), ServerMessage::Ready);
        // A wrong one there lets nothing in by itself.
        let mut client = connect_with_header("s3cret", "guess").await;
        client.send(Message::text("{}")).await.unwrap();
        assert_eq!(
            message(receive(&mut client).await),
            ServerMessage::Error {
                error: ErrorCode::Unauthorized
            }
        );
    }

    #[tokio::test]
    async fn without_it_the_stream_closes() {
        let mut client = connect(Some("s3cret")).await;
        client.send(Message::text("{}")).await.unwrap();
        assert_eq!(
            message(receive(&mut client).await),
            ServerMessage::Error {
                error: ErrorCode::Unauthorized
            }
        );
        let Some(Message::Close(Some(frame))) = receive(&mut client).await else {
            panic!("a close frame");
        };
        assert_eq!(u16::from(frame.code), CLOSE_UNAUTHORIZED);
    }

    #[tokio::test]
    async fn a_bad_hello_is_refused() {
        let mut client = connect(None).await;
        client.send(Message::text("hola")).await.unwrap();
        assert_eq!(
            message(receive(&mut client).await),
            ServerMessage::Error {
                error: ErrorCode::BadRequest
            }
        );
    }

    #[test]
    fn link_changes_reach_the_stream_as_codes() {
        let message = super::convert::change(crate::radios::Change::Mesh(
            7,
            meshctl_core::mesh::Event::Link(meshctl_core::mesh::LinkState::Syncing),
        ));
        assert_eq!(
            message.unwrap(),
            ServerMessage::Link {
                radio: 7,
                link: LinkState::Syncing
            }
        );
    }
}
