// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! A file handed to be saved: what the page made or fetched, kept nowhere
//! else. Where the page runs in an app, the app asks where, as the system
//! does, for its webview saves nothing of a page's itself: the Android app
//! through what it gives the page, a desktop's through the daemon it runs.
//! In a browser, the browser saves it as what it downloads.

use crate::daemon::{self, Failure};
use wasm_bindgen::{JsCast, JsValue};

/// Saves bytes as a file of this name and kind, the window asking where
/// saying `title`, where one asks. Done, too, if the person picked nowhere.
pub async fn save(name: &str, kind: &str, title: &str, bytes: &[u8]) -> Result<(), Failure> {
    if let Some(handed) = through_app(name, kind, bytes) {
        return if handed {
            Ok(())
        } else {
            Err(Failure::Unreachable)
        };
    }
    if daemon::app_settings().await.is_ok_and(|app| app.saves) {
        return daemon::save_in_app(name, kind, title, bytes)
            .await
            .map(|_| ());
    }
    if download(name, kind, bytes) {
        Ok(())
    } else {
        Err(Failure::Unreachable)
    }
}

/// Hands the file to the Android app's `meshctlApp.save`, its bytes in
/// base64: None where there is no such app.
fn through_app(name: &str, kind: &str, bytes: &[u8]) -> Option<bool> {
    let window = web_sys::window()?;
    let app = js_sys::Reflect::get(&window, &JsValue::from_str("meshctlApp")).ok()?;
    let save = js_sys::Reflect::get(&app, &JsValue::from_str("save"))
        .ok()?
        .dyn_into::<js_sys::Function>()
        .ok()?;
    // btoa takes a string of bytes, one character each.
    let binary: String = bytes.iter().map(|&b| char::from(b)).collect();
    let base64 = window.btoa(&binary).ok()?;
    let handed = save
        .call3(
            &app,
            &JsValue::from_str(name),
            &JsValue::from_str(kind),
            &JsValue::from_str(&base64),
        )
        .ok()?;
    Some(handed.as_bool().unwrap_or(false))
}

/// Saves bytes as the browser saves what it downloads, a link clicked.
fn download(name: &str, kind: &str, bytes: &[u8]) -> bool {
    let parts = js_sys::Array::of1(&js_sys::Uint8Array::from(bytes));
    let options = web_sys::BlobPropertyBag::new();
    options.set_type(kind);
    let Ok(blob) = web_sys::Blob::new_with_u8_array_sequence_and_options(&parts, &options) else {
        return false;
    };
    let Ok(url) = web_sys::Url::create_object_url_with_blob(&blob) else {
        return false;
    };
    let Some(document) = web_sys::window().and_then(|w| w.document()) else {
        return false;
    };
    let Some(link) = document
        .create_element("a")
        .ok()
        .and_then(|e| e.dyn_into::<web_sys::HtmlAnchorElement>().ok())
    else {
        return false;
    };
    link.set_href(&url);
    link.set_download(name);
    link.click();
    // Let go of it once the browser has taken it.
    leptos::prelude::set_timeout(
        move || {
            let _ = web_sys::Url::revoke_object_url(&url);
        },
        std::time::Duration::from_secs(60),
    );
    true
}
