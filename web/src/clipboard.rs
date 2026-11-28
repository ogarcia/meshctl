// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! Copying a text to the clipboard, and the buttons that do it: each says
//! it did, its icon a tick, and takes no other click for a moment.

use crate::i18n::{t_string, use_i18n};
use leptos::prelude::*;
use std::time::Duration;
use wasm_bindgen::JsCast;

/// What a button to copy shows, and what it shows once it did.
pub const COPY: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/copy.svg");
pub const COPIED: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/check.svg");

/// How long a button says it copied, and takes no other click.
const SAID: Duration = Duration::from_millis(1500);

/// Whether a button just copied: for a moment after it did, to say so, its
/// icon a tick, and to take no other click meanwhile.
#[derive(Debug, Clone, Copy)]
pub struct Copied(RwSignal<bool>);

impl Copied {
    pub fn new() -> Self {
        Self(RwSignal::new(false))
    }

    /// Copies a text, and says so for a moment.
    pub fn copy(self, text: &str) {
        copy(text);
        self.0.set(true);
        let said = self.0;
        set_timeout(
            move || {
                // The button may be gone by then, and this with it.
                let _ = said.try_set(false);
            },
            SAID,
        );
    }

    /// Whether it just copied, as it changes.
    pub fn get(self) -> bool {
        self.0.get()
    }

    /// Its icon, as it changes: to copy, or the tick once it did.
    pub fn icon(self) -> &'static str {
        if self.get() { COPIED } else { COPY }
    }
}

/// A button with an icon that copies what `text` gives, as it is clicked,
/// which `label` says it does: once it did, its icon a tick, and its words
/// that it copied, taking no other click for a moment. `class`, beside its
/// own.
#[component]
pub fn CopyButton(
    #[prop(into)] text: Callback<(), String>,
    #[prop(into)] label: Signal<String>,
    #[prop(optional)] class: &'static str,
) -> impl IntoView {
    let i18n = use_i18n();
    let copied = Copied::new();
    let said = move || {
        if copied.get() {
            t_string!(i18n, copied).to_owned()
        } else {
            label.get()
        }
    };
    view! {
        <button
            type="button"
            class=format!("icon-button copy-button {class}")
            class:done=move || copied.get()
            title=said
            aria-label=said
            disabled=move || copied.get()
            inner_html=move || copied.icon()
            on:click=move |_| copied.copy(&text.run(()))
        ></button>
    }
}

/// Puts a text on the clipboard: by the clipboard's own API where the page
/// may use it, which is only over HTTPS or on this machine; otherwise by
/// copying it from a text area put on the page for a moment.
pub fn copy(text: &str) {
    let Some(window) = web_sys::window() else {
        return;
    };
    if window.is_secure_context() {
        let _ = window.navigator().clipboard().write_text(text);
        return;
    }
    let Some(document) = window.document() else {
        return;
    };
    let Some(area) = document
        .create_element("textarea")
        .ok()
        .and_then(|e| e.dyn_into::<web_sys::HtmlTextAreaElement>().ok())
    else {
        return;
    };
    area.set_value(text);
    let _ = area.set_attribute("readonly", "");
    let _ = area.set_attribute("style", "position: fixed; top: -1000px; opacity: 0");
    let Some(body) = document.body() else {
        return;
    };
    let _ = body.append_child(&area);
    area.select();
    if let Ok(document) = document.dyn_into::<web_sys::HtmlDocument>() {
        let _ = document.exec_command("copy");
    }
    area.remove();
}
