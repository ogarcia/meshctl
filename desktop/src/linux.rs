// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! The app, as the daemon's host on Linux's desktops: whether closing the
//! window leaves it listening, or quits it; the notifications of messages,
//! through the XDG portal, as a Flatpak shows them, one for each
//! conversation, the newest in place of the one before (picked, the window
//! shows on its conversation; read anywhere, it goes); and the files the
//! panel saves, where the portal's *Save as* lets the person pick, which
//! needs no leave to the user's files.

use crate::notifying::{body, chat, id, notice_id, open, title};
use futures_util::StreamExt;
use meshctl_api::{Notification, Peer, RadioId};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::AppHandle;
use tokio::sync::OnceCell;

use ashpd::desktop::ResponseError;
use ashpd::desktop::file_chooser::SelectedFiles;
use ashpd::desktop::notification::{Category, Notification as Shown, NotificationProxy, Priority};
use meshctld::{FileToSave, Saved};

/// What opens a notification picked: the default, the only one.
const OPEN: &str = "open";

pub struct Host {
    app: AppHandle,
    /// Whether closing the window leaves the app running, as set.
    keep: Arc<AtomicBool>,
    /// The portal, reached once, when first needed.
    portal: OnceCell<Option<NotificationProxy>>,
    /// Each notification shown, by its id: its conversation, as the panel
    /// takes it, in JSON.
    shown: Mutex<HashMap<String, String>>,
}

impl Host {
    pub fn new(app: AppHandle, keep: Arc<AtomicBool>) -> Arc<Self> {
        Arc::new(Self {
            app,
            keep,
            portal: OnceCell::new(),
            shown: Mutex::new(HashMap::new()),
        })
    }

    /// The portal; none outside one, and then no notifications. Reached, a
    /// notification picked is followed from then on.
    async fn portal(self: &Arc<Self>) -> Option<&NotificationProxy> {
        self.portal
            .get_or_init(|| async {
                match NotificationProxy::new().await {
                    Ok(proxy) => {
                        self.follow();
                        Some(proxy)
                    }
                    Err(error) => {
                        tracing::info!("no notifications without their portal: {error}");
                        None
                    }
                }
            })
            .await
            .as_ref()
    }

    /// Opens the conversation of each notification picked, from then on:
    /// the window shown, on it. Through a portal's proxy of its own, which
    /// what it hears borrows for as long as it listens.
    fn follow(self: &Arc<Self>) {
        let host = Arc::clone(self);
        tauri::async_runtime::spawn(async move {
            let proxy = match NotificationProxy::new().await {
                Ok(proxy) => proxy,
                Err(error) => {
                    tracing::warn!("cannot follow the notifications picked: {error}");
                    return;
                }
            };
            let actions = match proxy.receive_action_invoked().await {
                Ok(actions) => actions,
                Err(error) => {
                    tracing::warn!("cannot follow the notifications picked: {error}");
                    return;
                }
            };
            let mut actions = std::pin::pin!(actions);
            while let Some(action) = actions.next().await {
                let chat = host
                    .shown
                    .lock()
                    .ok()
                    .and_then(|mut shown| shown.remove(action.id()));
                if let Some(chat) = chat {
                    open(&host.app, &chat);
                }
            }
        });
    }
}

/// The host's calls come from the daemon's tasks, and wait for nothing:
/// what they ask of the portal is done apart.
pub struct Shared(pub Arc<Host>);

impl meshctld::Host for Shared {
    fn keep_running(&self, on: bool) {
        self.0.keep.store(on, Ordering::Relaxed);
    }

    fn notify(&self, notification: &Notification, language: Option<meshctl_api::Language>) {
        let host = Arc::clone(&self.0);
        let notification = notification.clone();
        tauri::async_runtime::spawn(async move {
            let Some(portal) = host.portal().await else {
                return;
            };
            let id = notice_id(&notification);
            let shown = Shown::new(&title(&notification))
                .body(body(&notification, language).as_str())
                .category(Category::ImMessage)
                .priority(Priority::High)
                .default_action(OPEN);
            if let Ok(mut kept) = host.shown.lock() {
                kept.insert(id.clone(), chat(&notification));
            }
            if let Err(error) = portal.add_notification(&id, shown).await {
                tracing::warn!("cannot notify: {error}");
            }
        });
    }

    fn saves(&self) -> bool {
        true
    }

    fn save(&self, file: FileToSave, done: tokio::sync::oneshot::Sender<Saved>) {
        tauri::async_runtime::spawn(async move {
            let _ = done.send(save_as(file).await);
        });
    }

    fn read(&self, radio: RadioId, peer: Peer) {
        let host = Arc::clone(&self.0);
        let id = id(radio, peer);
        let was_shown = host
            .shown
            .lock()
            .is_ok_and(|mut shown| shown.remove(&id).is_some());
        if !was_shown {
            return;
        }
        tauri::async_runtime::spawn(async move {
            if let Some(portal) = host.portal().await {
                let _ = portal.remove_notification(&id).await;
            }
        });
    }
}

/// Asks the person where to save a file, through the portal's *Save as*,
/// and writes it there: the portal hands the app that file alone.
async fn save_as(file: FileToSave) -> Saved {
    let asked = SelectedFiles::save_file()
        .title(file.title.as_str())
        .current_name(file.name.as_str())
        .modal(true)
        .send()
        .await;
    let picked = match asked.and_then(|request| request.response()) {
        Ok(picked) => picked,
        Err(ashpd::Error::Response(ResponseError::Cancelled)) => return Saved::Cancelled,
        Err(error) => {
            tracing::warn!("cannot ask where to save: {error}");
            return Saved::Failed;
        }
    };
    let Some(path) = picked
        .uris()
        .first()
        .and_then(|uri| local_path(uri.as_str()))
    else {
        return Saved::Cancelled;
    };
    match tokio::fs::write(&path, &file.bytes).await {
        Ok(()) => Saved::Saved,
        Err(error) => {
            tracing::warn!("cannot save {}: {error}", path.display());
            Saved::Failed
        }
    }
}

/// The path a `file://` URI names, its escapes undone; none for another.
fn local_path(uri: &str) -> Option<std::path::PathBuf> {
    let escaped = uri.strip_prefix("file://")?;
    let mut bytes = Vec::with_capacity(escaped.len());
    let mut rest = escaped.as_bytes();
    while let Some((&byte, after)) = rest.split_first() {
        if byte == b'%'
            && let Some(hex) = after.get(..2)
            && let Ok(value) = u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16)
        {
            bytes.push(value);
            rest = &after[2..];
        } else {
            bytes.push(byte);
            rest = after;
        }
    }
    use std::os::unix::ffi::OsStringExt;
    Some(std::ffi::OsString::from_vec(bytes).into())
}

#[cfg(test)]
mod tests {
    use super::local_path;

    #[test]
    fn a_file_uri_is_its_path() {
        assert_eq!(
            local_path("file:///run/user/1000/doc/ab12/meshctl%20n%C3%B3do.zip"),
            Some("/run/user/1000/doc/ab12/meshctl nódo.zip".into())
        );
        assert_eq!(local_path("https://example.org/x"), None);
    }
}
