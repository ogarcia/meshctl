// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! A MeshCore radio's Wi-Fi, on firmware built with it: the network it
//! joins, to take apps by TCP as over Bluetooth. Saved apart from the rest
//! of its settings, as its console takes it, and so only once the radio
//! starts again, which saving has it do.

use crate::app::Live;
use crate::daemon::{self, Failure};
use crate::i18n::{t, t_string, use_i18n};
use crate::radios::Switch;
use crate::sections::SaveBar;
use leptos::prelude::*;
use leptos::task::spawn_local;
use meshctl_api::{ErrorCode, MeshcoreWifi, MeshcoreWifiChange};

const EYE: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/eye.svg");
const EYE_OFF: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/eye-off.svg");

/// What is being edited of it: each none while as the radio has it.
#[derive(Debug, Clone, Default, PartialEq)]
struct Edits {
    enabled: Option<bool>,
    ssid: Option<String>,
    password: Option<String>,
}

/// How reading it went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reading {
    /// Not yet said: the first time, still being asked.
    Asked,
    /// Said, whether it has one or not.
    Said,
    /// Not said: the radio did not answer, or is gone.
    Failed,
}

/// The radio's Wi-Fi, asked of it as the tab is opened, and again each
/// time the radio is read while it is open: back from starting again,
/// above all. On a radio with none, said so.
#[component]
pub fn MeshcoreWifiTab() -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let wifi = RwSignal::new(None::<MeshcoreWifi>);
    let reading = RwSignal::new(Reading::Asked);
    let edits = RwSignal::new(Edits::default());
    let busy = RwSignal::new(false);
    let notice = RwSignal::new(None::<Result<(), Failure>>);
    // The password, while shown: asked for then, and nowhere else.
    let shown = RwSignal::new(None::<String>);

    let read = move || {
        let Some(radio) = live.selected.get_untracked() else {
            return;
        };
        spawn_local(async move {
            let read = daemon::meshcore_wifi(radio).await;
            // The page perhaps gone, or another radio's, by then.
            if live.selected.get_untracked() != Some(radio) {
                return;
            }
            match read {
                Ok(read) => {
                    let _ = wifi.try_set(read);
                    let _ = reading.try_set(Reading::Said);
                }
                // What was read before stays, if anything was.
                Err(_) => {
                    let _ = reading.try_update(|r| {
                        if *r == Reading::Asked {
                            *r = Reading::Failed;
                        }
                    });
                }
            }
        });
    };
    Effect::new(move |_| {
        live.selected.track();
        live.synced.track();
        read();
    });

    let dirty = Signal::derive(move || edits.with(|e| *e != Edits::default()));
    let enabled = Signal::derive(move || {
        edits
            .with(|e| e.enabled)
            .or_else(|| wifi.with(|w| w.as_ref().map(|w| w.enabled)))
            .unwrap_or(false)
    });
    let ssid = Signal::derive(move || {
        edits
            .with(|e| e.ssid.clone())
            .or_else(|| wifi.with(|w| w.as_ref().and_then(|w| w.ssid.clone())))
            .unwrap_or_default()
    });

    let reveal = move |_| {
        if shown.with_untracked(Option::is_some) {
            shown.set(None);
            return;
        }
        let Some(radio) = live.selected.get_untracked() else {
            return;
        };
        spawn_local(async move {
            if let Ok(secret) = daemon::meshcore_wifi_password(radio).await {
                let _ = shown.try_set(Some(secret.password));
            }
        });
    };

    let save = move || {
        let Some(radio) = live.selected.get_untracked() else {
            return;
        };
        let wanted = edits.get_untracked();
        // Applied only once it starts again, which may leave meshctl out of
        // reach of it: said before.
        let sure = web_sys::window()
            .and_then(|w| {
                w.confirm_with_message(t_string!(i18n, mc_wifi_confirm))
                    .ok()
            })
            .unwrap_or(false);
        if !sure {
            return;
        }
        let change = MeshcoreWifiChange {
            enabled: wanted.enabled,
            ssid: wanted.ssid.map(|s| s.trim().to_owned()),
            password: wanted.password,
            reboot: true,
        };
        busy.set(true);
        notice.set(None);
        spawn_local(async move {
            let done = daemon::set_meshcore_wifi(radio, &change).await;
            if done.is_ok() {
                // As set, and joined by none yet, until it is read again: at
                // once, if it is still there, or once it is back.
                let _ = wifi.try_update(|w| {
                    if let Some(w) = w {
                        if let Some(on) = change.enabled {
                            w.enabled = on;
                        }
                        if let Some(ssid) = &change.ssid {
                            w.ssid = (!ssid.is_empty()).then(|| ssid.clone());
                        }
                        w.connected = false;
                        w.ip = None;
                    }
                });
                let _ = edits.try_set(Edits::default());
                let _ = shown.try_set(None);
                read();
            }
            let _ = notice.try_set(Some(done));
            let _ = busy.try_set(false);
        });
    };
    let undo = move || {
        edits.set(Edits::default());
        shown.set(None);
    };

    let now = move || {
        wifi.with(|w| {
            w.as_ref().map(|w| match (&w.ip, w.connected) {
                (Some(ip), true) => t!(i18n, mc_wifi_connected, address = ip.clone()).into_any(),
                _ => t!(i18n, mc_wifi_disconnected).into_any(),
            })
        })
    };
    let notice_view = move || {
        notice.get().map(|outcome| match outcome {
            Ok(()) => view! { <p class="card note">{t!(i18n, mc_wifi_saved)}</p> }.into_any(),
            Err(Failure::Rejected(ErrorCode::InvalidSettings)) => view! {
                <p class="card note bad">{t!(i18n, settings_invalid)}</p>
            }
            .into_any(),
            Err(Failure::Rejected(ErrorCode::RadioDidNotAnswer)) => view! {
                <p class="card note bad">{t!(i18n, settings_no_answer)}</p>
            }
            .into_any(),
            Err(_) => view! { <p class="card note bad">{t!(i18n, error_failed)}</p> }.into_any(),
        })
    };

    // Instead of it, until it is read or where there is none.
    let instead = move || match (reading.get(), wifi.with(Option::is_some)) {
        (_, true) => None,
        (Reading::Asked, false) => {
            Some(view! { <p class="card note">{t!(i18n, mc_wifi_reading)}</p> }.into_any())
        }
        (Reading::Said, false) => {
            Some(view! { <p class="card note">{t!(i18n, mc_wifi_none)}</p> }.into_any())
        }
        (Reading::Failed, false) => {
            Some(view! { <p class="card note bad">{t!(i18n, settings_no_answer)}</p> }.into_any())
        }
    };

    view! {
        {instead}
        <div class:gone=move || wifi.with(Option::is_none)>
            <form novalidate on:submit=|ev| ev.prevent_default()>
                <div class="preferences">
                    <div class="pref-row">
                        <div class="pref-what">
                            <span class="pref-title">{t!(i18n, mc_wifi_now)}</span>
                            <span class="dim">{t!(i18n, mc_wifi_about)}</span>
                        </div>
                        <div class="pref-control">
                            <span class=move || {
                                let connected = wifi.with(|w| w.as_ref().is_some_and(|w| w.connected));
                                if connected { "badge ready" } else { "badge disabled" }
                            }>
                                {now}
                            </span>
                        </div>
                    </div>
                    <div class="pref-row">
                        <div class="pref-what">
                            <span class="pref-title">{t!(i18n, mc_wifi_enabled)}</span>
                            <span class="dim">{t!(i18n, mc_wifi_enabled_hint)}</span>
                        </div>
                        <div class="pref-control switch-control">
                            <Switch
                                on=enabled
                                label=Signal::derive(move || t_string!(i18n, mc_wifi_enabled).to_owned())
                                flip=move |_| {
                                    let on = !enabled.get_untracked();
                                    let was = wifi.with_untracked(|w| w.as_ref().map(|w| w.enabled));
                                    edits.update(|e| e.enabled = (Some(on) != was).then_some(on));
                                }
                            />
                        </div>
                    </div>
                    <div class="pref-row">
                        <div class="pref-what">
                            <span class="pref-title">{t!(i18n, mc_wifi_ssid)}</span>
                            <span class="dim">{t!(i18n, mc_wifi_ssid_hint)}</span>
                        </div>
                        <input
                            class="pref-control"
                            maxlength="32"
                            autocomplete="off"
                            prop:value=move || ssid.get()
                            on:input=move |ev| {
                                let text = event_target_value(&ev);
                                let was = wifi.with_untracked(|w| {
                                    w.as_ref().and_then(|w| w.ssid.clone()).unwrap_or_default()
                                });
                                edits.update(|e| e.ssid = (text != was).then_some(text));
                            }
                        />
                    </div>
                    <div class="pref-row">
                        <div class="pref-what">
                            <span class="pref-title">{t!(i18n, mc_wifi_password)}</span>
                            <span class="dim">{t!(i18n, mc_wifi_password_hint)}</span>
                        </div>
                        <div class="pref-control secret-field">
                            <input
                                type=move || if shown.with(Option::is_some) { "text" } else { "password" }
                                maxlength="63"
                                autocomplete="new-password"
                                placeholder=move || t_string!(i18n, mc_wifi_password_keep)
                                prop:value=move || {
                                    edits
                                        .with(|e| e.password.clone())
                                        .or_else(|| shown.get())
                                        .unwrap_or_default()
                                }
                                on:input=move |ev| {
                                    let text = event_target_value(&ev);
                                    // Left as shown, or empty never touched,
                                    // it stays as it is.
                                    let same = shown.with_untracked(|s| s.as_deref() == Some(text.as_str()));
                                    let untouched = text.is_empty() && shown.with_untracked(Option::is_none);
                                    edits.update(|e| e.password = (!same && !untouched).then_some(text));
                                }
                            />
                            <button
                                type="button"
                                class="icon-button"
                                class:on=move || shown.with(Option::is_some)
                                title=move || t_string!(i18n, secret_show)
                                aria-label=move || t_string!(i18n, secret_show)
                                on:click=reveal
                                inner_html=move || if shown.with(Option::is_some) { EYE_OFF } else { EYE }
                            ></button>
                        </div>
                    </div>
                </div>
                {notice_view}
                <SaveBar dirty busy=Signal::derive(move || busy.get()) save undo />
            </form>
        </div>
    }
}
