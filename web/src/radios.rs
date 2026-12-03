// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! The radios: their list, in the rail's order, and the editor of each one,
//! its button included.

use crate::app::{LinkLabel, Live};
use crate::badge::{self, Face, PALETTE, initials};
use crate::daemon::{self, Failure};
use crate::emoji::EmojiPicker;
use crate::i18n::{t, t_string, use_i18n};
use leptos::prelude::*;
use leptos::task::spawn_local;
use meshctl_api::{
    Badge, BadgeContent, BadgeIcon, BatterySettings, BatteryShown, Chemistry, ErrorCode, Power,
    Radio, RadioId, RadioKind, RadioSettings,
};

const GRIP: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/grip-vertical.svg");
const UP: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/chevron-up.svg");
const DOWN: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/chevron-down.svg");
const EYE: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/eye.svg");
const CLOSE: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/x.svg");
const ADD: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/plus.svg");
const EYE_OFF: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/eye-off.svg");

/// What the radios' editor is open on, if anything, and in which of its
/// sections.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Editing {
    Closed,
    Adding,
    Radio(RadioId, Section),
}

/// The editor's two sections: what the radio is and how meshctl reaches it,
/// and how its button looks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Section {
    #[default]
    Connection,
    Button,
}

/// What a radio is set to, as it is changed.
pub(crate) fn settings_of(radio: &Radio) -> RadioSettings {
    RadioSettings {
        name: radio.name.clone(),
        kind: radio.kind,
        address: radio.address.clone(),
        enabled: radio.enabled,
        shown: radio.shown,
        badge: radio.badge.clone(),
    }
}

fn kind_name(kind: RadioKind) -> &'static str {
    match kind {
        RadioKind::Meshtastic => "Meshtastic",
        RadioKind::Meshcore => "MeshCore",
    }
}

/// Changes one thing of a radio at once, from its row.
pub fn quick(live: Live, radio: &Radio, change: impl FnOnce(&mut RadioSettings)) {
    let id = radio.id;
    let mut settings = settings_of(radio);
    change(&mut settings);
    spawn_local(async move {
        if daemon::save_radio(Some(id), &settings).await.is_ok() {
            let _ = live.refresh_radios().await;
        }
    });
}

/// Puts the radio at `from` where the one at `to` is, here at once and then
/// in the daemon.
fn reorder(live: Live, from: usize, to: usize) {
    let Some(mut radios) = live.radios.get_untracked() else {
        return;
    };
    if from == to || from >= radios.len() || to >= radios.len() {
        return;
    }
    let moved = radios.remove(from);
    radios.insert(to, moved);
    let order: Vec<RadioId> = radios.iter().map(|r| r.id).collect();
    live.radios.set(Some(radios));
    spawn_local(async move {
        let _ = daemon::order_radios(&order).await;
        let _ = live.refresh_radios().await;
    });
}

#[component]
pub fn RadiosView() -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let radios = move || {
        let radios = live.radios.get().unwrap_or_default();
        let count = radios.len();
        radios
            .into_iter()
            .enumerate()
            .map(|(at, radio)| (at, count, radio))
            .collect::<Vec<_>>()
    };
    // The rows as one is dragged to another place.
    let sortable = crate::sortable::Sortable::new();

    view! {
        <section
            class="radios"
            aria-label=move || t_string!(i18n, radios_title)
            class:sorting=move || sortable.sorting()
            on:dragover=move |ev| sortable.over(&ev)
            on:drop=move |ev| sortable.drop(&ev, move |from, to| reorder(live, from, to))
        >
            <AppListening />
            <For
                each=radios
                key=|(at, count, radio)| (*at, *count, radio.clone())
                let:((at, count, radio))
            >
                <RadioRow radio at count sortable />
            </For>
            <p class="hint dim">
                <span class="wide-only">{t!(i18n, radios_hint)}</span>
                <span class="phone-only">{t!(i18n, radios_hint_phone)}</span>
            </p>
        </section>
        {move || {
            // Over the list, on a radio picked or on one to add.
            match live.radio_editing.get() {
                Editing::Closed => ().into_any(),
                Editing::Adding => view! { <AddRadio /> }.into_any(),
                Editing::Radio(id, section) => {
                    view! { <RadioEditor id=Some(id) modal=true section /> }.into_any()
                }
            }
        }}
    }
}

#[component]
fn RadioRow(
    radio: Radio,
    at: usize,
    count: usize,
    sortable: crate::sortable::Sortable,
) -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let id = radio.id;
    let link = radio.link;
    let selected = move || matches!(live.radio_editing.get(), Editing::Radio(at, _) if at == id);

    let flip = {
        let radio = radio.clone();
        move |_| quick(live, &radio, |s| s.shown = !s.shown)
    };
    let toggle = {
        let radio = radio.clone();
        move |_| quick(live, &radio, |s| s.enabled = !s.enabled)
    };
    let eye_label = move || {
        if radio.shown {
            t_string!(i18n, radio_hide)
        } else {
            t_string!(i18n, radio_show)
        }
    };
    let detail = format!("{} · {}", kind_name(radio.kind), radio.address);
    let name = radio.name.clone();
    let badge = radio.badge.clone();

    view! {
        <div
            class="radio-row"
            class:selected=selected
            class:hidden=!radio.shown
            class:dragging=move || sortable.dragged(at)
            style=move || sortable.style(at)
            draggable="true"
            on:dragstart=move |ev| sortable.start(&ev, at)
            on:dragend=move |_| sortable.end()
        >
            <span class="grip" title=move || t_string!(i18n, radio_drag) inner_html=GRIP></span>
            <span class="moves">
                <button
                    type="button"
                    disabled={at == 0}
                    title=move || t_string!(i18n, radio_up)
                    aria-label=move || t_string!(i18n, radio_up)
                    on:click=move |_| reorder(live, at, at.saturating_sub(1))
                    inner_html=UP
                ></button>
                <button
                    type="button"
                    disabled={at + 1 >= count}
                    title=move || t_string!(i18n, radio_down)
                    aria-label=move || t_string!(i18n, radio_down)
                    on:click=move |_| reorder(live, at, at + 1)
                    inner_html=DOWN
                ></button>
            </span>
            // Its button opens how it looks; the rest of it, the rest.
            <button
                type="button"
                class="face-button"
                title=move || t_string!(i18n, radio_button_edit)
                aria-label=move || t_string!(i18n, radio_button_edit)
                on:click=move |_| live.radio_editing.set(Editing::Radio(id, Section::Button))
            >
                <span class=badge::class(&badge) style=badge::style(&badge)>
                    <Face name=name.clone() badge=badge.clone() short=radio.short_name.clone() />
                </span>
            </button>
            <button
                type="button"
                class="pick"
                on:click=move |_| live.radio_editing.set(Editing::Radio(id, Section::Connection))
            >
                <span class="who">
                    <span class="name">
                        <b>{name.clone()}</b>
                        {(!radio.shown)
                            .then(|| view! { <span class="tag">{t!(i18n, radio_hidden)}</span> })}
                        <span class=move || format!("badge {}", live.link_class(link))>
                            <LinkLabel link=Signal::stored(link) />
                        </span>
                    </span>
                    <span class="mono dim">{detail}</span>
                </span>
            </button>
            <button
                type="button"
                class="eye"
                class:off=!radio.shown
                aria-pressed=radio.shown.to_string()
                title=eye_label
                aria-label=eye_label
                on:click=flip
                inner_html=if radio.shown { EYE } else { EYE_OFF }
            ></button>
            <Switch
                on=Signal::stored(radio.enabled)
                label=Signal::derive(move || t_string!(i18n, radio_enabled).to_string())
                flip=toggle
            />
        </div>
    }
}

/// Within an app that lets it be set, as Android's: whether it goes on
/// listening to the radios with the app closed. Nothing elsewhere.
#[component]
fn AppListening() -> impl IntoView {
    let i18n = use_i18n();
    let settings = RwSignal::new(None::<meshctl_api::AppSettings>);
    spawn_local(async move {
        if let Ok(read) = daemon::app_settings().await {
            settings.try_set(Some(read));
        }
    });
    let on = move || settings.with(|s| s.and_then(|s| s.background));
    let flip = move |_| {
        let Some(now) = on() else {
            return;
        };
        let changed = meshctl_api::AppSettings {
            background: Some(!now),
            ..settings.get_untracked().unwrap_or_default()
        };
        settings.set(Some(changed));
        spawn_local(async move {
            if let Ok(saved) = daemon::save_app_settings(&changed).await {
                settings.try_set(Some(saved));
            }
        });
    };
    view! {
        <div class="preferences data app-listening" class:gone=move || on().is_none()>
            <h2>{t!(i18n, app_title)}</h2>
            <div class="pref-row">
                <div class="pref-what">
                    <span class="pref-title">{t!(i18n, app_background)}</span>
                    <span class="dim">{t!(i18n, app_background_hint)}</span>
                </div>
                <div class="pref-control switch-control">
                    <Switch
                        on=Signal::derive(move || on().unwrap_or(false))
                        label=Signal::derive(move || t_string!(i18n, app_background).to_string())
                        flip
                    />
                </div>
            </div>
            <h2>{t!(i18n, radios_title)}</h2>
        </div>
    }
}

/// On or off, for one thing.
#[component]
pub fn Switch(
    on: Signal<bool>,
    label: Signal<String>,
    flip: impl Fn(leptos::ev::MouseEvent) + 'static,
    /// Not to be flipped now, as while what it does is under way.
    #[prop(optional, into)]
    disabled: Option<Signal<bool>>,
) -> impl IntoView {
    view! {
        <button
            type="button"
            role="switch"
            class="switch"
            disabled=move || disabled.is_some_and(|d| d.get())
            class:on=move || on.get()
            aria-checked=move || on.get().to_string()
            title=move || label.get()
            aria-label=move || label.get()
            on:click=flip
        >
            <span></span>
        </button>
    }
}

/// What a button shows, as it is picked: each kind of content keeps what was
/// last picked of it, to go back to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Initials,
    Emoji,
    Icon,
}

#[derive(Debug, Clone, PartialEq)]
struct Look {
    mode: Mode,
    /// One to four characters; none for the initials.
    text: String,
    emoji: String,
    icon: BadgeIcon,
}

/// A radio's settings as the editor changes them.
#[derive(Debug, Clone, PartialEq)]
struct Draft {
    name: String,
    kind: RadioKind,
    address: String,
    enabled: bool,
    shown: bool,
    color: Option<String>,
    look: Look,
}

impl Draft {
    fn new(settings: &RadioSettings) -> Self {
        let mut look = Look {
            mode: Mode::Initials,
            text: String::new(),
            emoji: "📡".into(),
            icon: match settings.kind {
                RadioKind::Meshtastic => BadgeIcon::Meshtastic,
                RadioKind::Meshcore => BadgeIcon::Meshcore,
            },
        };
        match &settings.badge.content {
            BadgeContent::Initials => {}
            BadgeContent::Text { text } => text.clone_into(&mut look.text),
            BadgeContent::Emoji { emoji } => {
                look.mode = Mode::Emoji;
                emoji.clone_into(&mut look.emoji);
            }
            BadgeContent::Icon { icon } => {
                look.mode = Mode::Icon;
                look.icon = *icon;
            }
        }
        Self {
            name: settings.name.clone(),
            kind: settings.kind,
            address: settings.address.clone(),
            enabled: settings.enabled,
            shown: settings.shown,
            // A colour of the palette, as it was once kept, by its name.
            color: settings.badge.color.as_deref().map(|color| {
                badge::palette_name(color).map_or_else(|| color.to_owned(), str::to_owned)
            }),
            look,
        }
    }

    fn fresh() -> Self {
        Self::new(&RadioSettings {
            name: String::new(),
            kind: RadioKind::Meshtastic,
            address: String::new(),
            enabled: true,
            shown: true,
            badge: Badge::default(),
        })
    }

    fn badge(&self) -> Badge {
        let content = match self.look.mode {
            Mode::Initials if self.look.text.trim().is_empty() => BadgeContent::Initials,
            Mode::Initials => BadgeContent::Text {
                text: self.look.text.trim().to_owned(),
            },
            Mode::Emoji => BadgeContent::Emoji {
                emoji: self.look.emoji.clone(),
            },
            Mode::Icon => BadgeContent::Icon {
                icon: self.look.icon,
            },
        };
        Badge {
            color: self.color.clone(),
            content,
        }
    }

    fn settings(&self) -> RadioSettings {
        RadioSettings {
            name: self.name.clone(),
            kind: self.kind,
            address: self.address.clone(),
            enabled: self.enabled,
            shown: self.shown,
            badge: self.badge(),
        }
    }

    /// Takes what changed elsewhere, from `old` to `new`, and keeps what was
    /// changed here.
    fn merge(&mut self, old: &Self, new: &Self) {
        macro_rules! take {
            ($($field:ident),*) => {
                $(if self.$field == old.$field {
                    self.$field.clone_from(&new.$field);
                })*
            };
        }
        take!(name, kind, address, enabled, shown, color);
        if self.badge() == old.badge() {
            self.look.clone_from(&new.look);
        }
    }
}

/// Changes a radio, or adds one when given none. As a `modal`, over the list,
/// it is closed once done with, saved or not; when not, it is the only thing
/// on its page, which is left by adding the radio.
#[component]
pub fn RadioEditor(
    id: Option<RadioId>,
    #[prop(optional)] modal: bool,
    #[prop(optional)] section: Section,
) -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    // What the daemon has of it, which may change while it is edited.
    let stored = Memo::new(move |_| {
        let id = id?;
        live.radios.with(|radios| {
            radios
                .iter()
                .flatten()
                .find(|r| r.id == id)
                .map(settings_of)
        })
    });
    let start = stored
        .get_untracked()
        .map_or_else(Draft::fresh, |s| Draft::new(&s));
    let base = StoredValue::new(start.clone());
    let draft = RwSignal::new(start);
    let error = RwSignal::new(None::<Failure>);
    let busy = RwSignal::new(false);
    let section = RwSignal::new(section);
    // Its battery's settings, kept on their own as it is saved, with the
    // rest.
    let kept_battery = move || {
        id.and_then(|id| {
            live.radios.with_untracked(|radios| {
                radios
                    .iter()
                    .flatten()
                    .find(|r| r.id == id)
                    .map(|r| r.battery)
            })
        })
        .unwrap_or_default()
    };
    let battery = RwSignal::new(kept_battery());
    // Whether it is told where the device is, kept on its own as it is
    // saved, with the rest; offered where the app it runs within can tell
    // where the device is, a phone's.
    let kept_share = move || {
        id.and_then(|id| {
            live.radios.with_untracked(|radios| {
                radios
                    .iter()
                    .flatten()
                    .find(|r| r.id == id)
                    .map(|r| r.share_location)
            })
        })
        .unwrap_or_default()
    };
    let share = RwSignal::new(kept_share());
    // Whether its MQTT broker has its certificate checked, kept on its own
    // as it is saved, with the rest.
    let kept_verify = move || {
        id.and_then(|id| {
            live.radios.with_untracked(|radios| {
                radios
                    .iter()
                    .flatten()
                    .find(|r| r.id == id)
                    .map(|r| r.mqtt_verify)
            })
        })
        .unwrap_or(true)
    };
    let verify = RwSignal::new(kept_verify());
    let locates = RwSignal::new(false);
    if id.is_some() {
        spawn_local(async move {
            if let Ok(app) = daemon::app_settings().await {
                locates.try_set(app.locates);
            }
        });
    }
    let close = move || live.radio_editing.set(Editing::Closed);
    // Escape closes it, as its ✕ and Cancel do.
    if modal {
        let escape = window_event_listener(leptos::ev::keydown, move |ev| {
            if ev.key() == "Escape" {
                close();
            }
        });
        on_cleanup(move || escape.remove());
    }
    // A radio to add starts by its name.
    let name_input = NodeRef::<leptos::html::Input>::new();
    if id.is_none() && modal {
        Effect::new(move |_| {
            if let Some(input) = name_input.get() {
                let _ = input.focus();
            }
        });
    }

    Effect::new(move |_| {
        let Some(settings) = stored.get() else {
            return;
        };
        let new = Draft::new(&settings);
        let old = base.get_value();
        if new != old {
            draft.update(|draft| draft.merge(&old, &new));
            base.set_value(new);
        }
    });

    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let settings = draft.with_untracked(Draft::settings);
        busy.set(true);
        spawn_local(async move {
            // Answered after a wait: the window may be gone by then, closed
            // by hand, or by this once saved. Nothing of it is touched then.
            match daemon::save_radio(id, &settings).await {
                Ok(radio) => {
                    let wanted = battery.get_untracked();
                    if wanted != radio.battery
                        && let Err(failure) = daemon::set_battery(radio.id, wanted).await
                    {
                        error.try_set(Some(failure));
                        busy.try_set(false);
                        return;
                    }
                    let shared = share.get_untracked();
                    if shared != radio.share_location
                        && let Err(failure) = daemon::set_share_location(radio.id, shared).await
                    {
                        error.try_set(Some(failure));
                        busy.try_set(false);
                        return;
                    }
                    let verified = verify.get_untracked();
                    if verified != radio.mqtt_verify
                        && let Err(failure) = daemon::set_mqtt_verify(radio.id, verified).await
                    {
                        error.try_set(Some(failure));
                        busy.try_set(false);
                        return;
                    }
                    error.try_set(None);
                    let saved = Draft::new(&settings_of(&radio));
                    base.try_set_value(saved.clone());
                    draft.try_set(saved);
                    let _ = live.refresh_radios().await;
                    if modal {
                        close();
                        return;
                    }
                    live.select(radio.id);
                }
                Err(failure) => {
                    error.try_set(Some(failure));
                }
            }
            busy.try_set(false);
        });
    };
    let remove = move |_| {
        let Some(id) = id else {
            return;
        };
        let sure = web_sys::window()
            .and_then(|w| {
                w.confirm_with_message(t_string!(i18n, radio_remove_confirm))
                    .ok()
            })
            .unwrap_or(false);
        if sure {
            spawn_local(async move {
                if daemon::remove_radio(id).await.is_ok() {
                    close();
                    let _ = live.refresh_radios().await;
                }
            });
        }
    };

    let message = move || {
        error.get().map(|failure| match failure {
            Failure::Rejected(ErrorCode::InvalidName) => t!(i18n, error_invalid_name).into_any(),
            Failure::Rejected(ErrorCode::InvalidAddress) => {
                t!(i18n, error_invalid_address).into_any()
            }
            Failure::Rejected(ErrorCode::InvalidBadge) => t!(i18n, error_invalid_badge).into_any(),
            Failure::Rejected(ErrorCode::UnsupportedKind) => {
                t!(i18n, error_unsupported_kind).into_any()
            }
            _ => t!(i18n, error_failed).into_any(),
        })
    };
    let title = move || match id {
        Some(_) => {
            let name = stored.get().map(|s| s.name).unwrap_or_default();
            t!(i18n, radio_edit_title, name = name).into_any()
        }
        None => t!(i18n, radio_add_title).into_any(),
    };
    // What it is and where, as when it was added: from it, and into it.
    let place = untrack(|| draft.with(|d| crate::plugged::Place::of(d.kind, &d.address)));
    Effect::new(move |_| {
        let kind = place.kind.get();
        place.address.track();
        place.via.track();
        let address = place.address();
        draft.update(|d| {
            if d.kind != kind {
                d.kind = kind;
            }
            if d.address != address {
                d.address = address;
            }
        });
    });
    let name = Signal::derive(move || draft.with(|d| d.name.clone()));
    let look = Signal::derive(move || draft.with(Draft::badge));
    // Its node's short name, what it shows with nothing picked.
    let short = Signal::derive(move || {
        let id = id?;
        live.radios.with(|radios| {
            radios
                .iter()
                .flatten()
                .find(|r| r.id == id)
                .and_then(|r| r.short_name.clone())
        })
    });
    let detail = move || {
        draft.with(|d| match d.address.trim() {
            "" => kind_name(d.kind).to_owned(),
            address => format!("{} · {address}", kind_name(d.kind)),
        })
    };
    let tabs = [Section::Connection, Section::Button].map(|tab| {
        let on = move || section.get() == tab;
        let label = move || match tab {
            Section::Connection => t!(i18n, radio_connection).into_any(),
            Section::Button => t!(i18n, radio_button).into_any(),
        };
        view! {
            <button
                type="button"
                role="tab"
                class:on=on
                aria-selected=move || on().to_string()
                on:click=move |_| section.set(tab)
            >
                {label}
            </button>
        }
    });
    let at = move || match section.get() {
        Section::Connection => 0,
        Section::Button => 1,
    };

    let form = view! {
        <form
            class="card radio-editor"
            class:modal=modal
            role=modal.then_some("dialog")
            aria-modal=modal.then_some("true")
            on:submit=submit
        >
            <div class="dialog-top">
            <header class="editor-head">
                <span
                    class=move || look.with(badge::class)
                    style=move || look.with(badge::style)
                >
                    <Face name badge=look short />
                </span>
                <span class="who">
                    <h2>{title}</h2>
                    <span class="mono dim">{detail}</span>
                </span>
                {modal
                    .then(|| {
                        view! {
                            <button
                                type="button"
                                class="close"
                                title=move || t_string!(i18n, radio_cancel)
                                aria-label=move || t_string!(i18n, radio_cancel)
                                on:click=move |_| close()
                                inner_html=CLOSE
                            ></button>
                        }
                    })}
            </header>
            <div class="segmented" role="tablist" style=move || format!("--at: {}; --n: 2", at())>
                {tabs.into_iter().collect_view()}
            </div>

            <div class="editor-body">
                <div class="fields" class:gone=move || section.get() != Section::Connection>
                    <label>
                        <span class="dim">{t!(i18n, radio_name)}</span>
                        <input
                            required
                            maxlength="64"
                            node_ref=name_input
                            placeholder=move || t_string!(i18n, radio_name_hint)
                            prop:value=move || draft.with(|d| d.name.clone())
                            on:input=move |ev| {
                                let name = event_target_value(&ev);
                                draft.update(|d| d.name = name);
                            }
                        />
                    </label>
                    <crate::plugged::PlaceFields place />
                    <div class="toggle">
                        <Switch
                            on=Signal::derive(move || draft.with(|d| d.enabled))
                            label=Signal::derive(move || t_string!(i18n, radio_enabled).to_string())
                            flip=move |_| draft.update(|d| d.enabled = !d.enabled)
                        />
                        <span>
                            {t!(i18n, radio_enabled)}
                            <span class="dim">{t!(i18n, radio_enabled_hint)}</span>
                        </span>
                    </div>
                    // Where the phone is, told to it as it moves, where the
                    // app can tell it.
                    {move || {
                        (id.is_some() && locates.get()).then(|| {
                            let meshcore = draft.with(|d| d.kind) == RadioKind::Meshcore;
                            view! {
                                <div class="toggle">
                                    <Switch
                                        on=Signal::derive(move || share.get())
                                        label=Signal::derive(move || t_string!(i18n, radio_share_location).to_string())
                                        flip=move |_| {
                                            share.update(|s| *s = !*s);
                                            // Leave to know where the phone is, asked
                                            // now, and where it is, at once.
                                            if share.get_untracked() {
                                                crate::position::tell_where();
                                            }
                                        }
                                    />
                                    <span>
                                        {t!(i18n, radio_share_location)}
                                        <span class="dim">
                                            {if meshcore {
                                                t!(i18n, radio_share_location_meshcore).into_any()
                                            } else {
                                                t!(i18n, radio_share_location_meshtastic).into_any()
                                            }}
                                        </span>
                                    </span>
                                </div>
                            }
                        })
                    }}
                    // Its MQTT broker's certificate, as meshctl links a
                    // Meshtastic radio there for it.
                    {move || {
                        (id.is_some() && draft.with(|d| d.kind) == RadioKind::Meshtastic).then(|| {
                            view! {
                                <div class="toggle">
                                    <Switch
                                        on=Signal::derive(move || verify.get())
                                        label=Signal::derive(move || t_string!(i18n, radio_mqtt_verify).to_string())
                                        flip=move |_| verify.update(|v| *v = !*v)
                                    />
                                    <span>
                                        {t!(i18n, radio_mqtt_verify)}
                                        <span class="dim">{t!(i18n, radio_mqtt_verify_hint)}</span>
                                    </span>
                                </div>
                            }
                        })
                    }}
                    <div class="toggle">
                        <Switch
                            on=Signal::derive(move || draft.with(|d| d.shown))
                            label=Signal::derive(move || t_string!(i18n, radio_shown).to_string())
                            flip=move |_| draft.update(|d| d.shown = !d.shown)
                        />
                        <span>
                            {t!(i18n, radio_shown)}
                            <span class="dim">{t!(i18n, radio_shown_hint)}</span>
                        </span>
                    </div>
                    // Its battery, last: what it shows; then, if anything, how
                    // it is told whether it runs on it and, on MeshCore, what
                    // battery it is.
                    {move || id.is_some().then(|| view! { <BatteryFields draft battery /> })}
                </div>
                <div class="button-look" class:gone=move || section.get() != Section::Button>
                    <ColorPicker draft />
                    <ContentPicker draft short />
                </div>
            </div>

            <p class="error">{message}</p>
            </div>
            <div class="buttons">
                {id
                    .is_some()
                    .then(|| {
                        view! {
                            <button type="button" class="danger" on:click=remove>
                                {t!(i18n, radio_remove)}
                            </button>
                        }
                    })}
                {modal
                    .then(|| {
                        view! {
                            <button type="button" on:click=move |_| close()>
                                {t!(i18n, radio_cancel)}
                            </button>
                        }
                    })}
                <button type="submit" class="primary" disabled=move || busy.get()>
                    {move || match id {
                        Some(_) => t!(i18n, radio_save).into_any(),
                        None => t!(i18n, radio_add).into_any(),
                    }}
                </button>
            </div>
        </form>
    };

    if modal {
        // A click off it does not close it: it is too easy to make by mistake,
        // and what was changed would be lost.
        view! { <div class="modal-back">{form}</div> }.into_any()
    } else {
        form.into_any()
    }
}

/// Adds a radio: what it is, how meshctl reaches it and where, picked of
/// those plugged in if it is; its name, if given. Its button, if asked,
/// right after, in its editor.
#[component]
fn AddRadio() -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let place = crate::plugged::Place::new();
    let name = RwSignal::new(String::new());
    let customize = RwSignal::new(false);
    let error = RwSignal::new(None::<Failure>);
    let busy = RwSignal::new(false);
    let close = move || live.radio_editing.set(Editing::Closed);
    let escape = window_event_listener(leptos::ev::keydown, move |ev| {
        if ev.key() == "Escape" {
            close();
        }
    });
    on_cleanup(move || escape.remove());
    let save = move || {
        let customize = customize.get_untracked();
        let address = place.address();
        let given = name.get_untracked().trim().to_owned();
        let settings = RadioSettings {
            name: if given.is_empty() {
                place
                    .picked_name
                    .get_untracked()
                    .unwrap_or_else(|| address.clone())
            } else {
                given
            },
            kind: place.kind.get_untracked(),
            address,
            enabled: true,
            shown: true,
            badge: Badge::default(),
        };
        busy.set(true);
        spawn_local(async move {
            match daemon::save_radio(None, &settings).await {
                Ok(radio) => {
                    let _ = live.refresh_radios().await;
                    if customize {
                        live.radio_editing
                            .set(Editing::Radio(radio.id, Section::Button));
                    } else {
                        close();
                    }
                    return;
                }
                Err(failure) => {
                    error.try_set(Some(failure));
                }
            }
            busy.try_set(false);
        });
    };
    let message = move || {
        error.get().map(|failure| match failure {
            Failure::Rejected(ErrorCode::InvalidName) => t!(i18n, error_invalid_name).into_any(),
            Failure::Rejected(ErrorCode::InvalidAddress) => {
                t!(i18n, error_invalid_address).into_any()
            }
            Failure::Rejected(ErrorCode::UnsupportedKind) => {
                t!(i18n, error_unsupported_kind).into_any()
            }
            _ => t!(i18n, error_failed).into_any(),
        })
    };
    let empty = move || place.address.with(|a| a.trim().is_empty());
    view! {
        <div class="modal-back">
            <form
                class="card radio-editor modal add-radio"
                role="dialog"
                aria-modal="true"
                on:submit=move |ev| {
                    ev.prevent_default();
                    save();
                }
            >
                <div class="dialog-top">
                    <header class="editor-head">
                        <span class="reply-face" inner_html=ADD></span>
                        <span class="who">
                            <h2>{t!(i18n, radio_add_title)}</h2>
                        </span>
                        <button
                            type="button"
                            class="close"
                            title=move || t_string!(i18n, radio_cancel)
                            aria-label=move || t_string!(i18n, radio_cancel)
                            on:click=move |_| close()
                            inner_html=CLOSE
                        ></button>
                    </header>
                    <div class="modal-body fields">
                        <crate::plugged::PlaceFields place />
                        <label class="field">
                            <span class="label">
                                {t!(i18n, welcome_name)}
                                <span class="optional">
                                    " · " {t!(i18n, welcome_name_optional)}
                                </span>
                            </span>
                            <input
                                maxlength="64"
                                placeholder=move || {
                                    place
                                        .picked_name
                                        .get()
                                        .unwrap_or_else(|| {
                                            t_string!(i18n, welcome_name_placeholder).to_owned()
                                        })
                                }
                                prop:value=move || name.get()
                                on:input=move |ev| name.set(event_target_value(&ev))
                            />
                            <span class="hint">{t!(i18n, radio_add_name_hint)}</span>
                        </label>
                        <div class="toggle">
                            <Switch
                                on=Signal::derive(move || customize.get())
                                label=Signal::derive(move || {
                                    t_string!(i18n, radio_add_customize).to_string()
                                })
                                flip=move |_| customize.update(|c| *c = !*c)
                            />
                            <span>
                                {t!(i18n, radio_add_customize)}
                                <span class="dim">{t!(i18n, radio_add_customize_hint)}</span>
                            </span>
                        </div>
                    </div>
                    <p class="error">{message}</p>
                </div>
                <div class="buttons">
                    <button type="button" on:click=move |_| close()>
                        {t!(i18n, radio_cancel)}
                    </button>
                    <button type="submit" class="primary" disabled=move || busy.get() || empty()>
                        {t!(i18n, radio_add)}
                    </button>
                </div>
            </form>
        </div>
    }
}

/// The button's colour: the rail's own, one of the palette's, or any other.
#[component]
fn ColorPicker(draft: RwSignal<Draft>) -> impl IntoView {
    let i18n = use_i18n();
    let color = move || draft.with(|d| d.color.clone());
    let swatches = PALETTE.map(|name| {
        let on = move || color().as_deref() == Some(name);
        let label = move || badge::color_name(name);
        view! {
            <button
                type="button"
                role="radio"
                class="swatch split"
                class:on=on
                aria-checked=move || on().to_string()
                title=label
                aria-label=label
                style=format!(
                    "--swatch: var(--mc-badge-{name}-on); --swatch-rest: var(--mc-badge-{name})"
                )
                on:click=move |_| draft.update(|d| d.color = Some(name.to_owned()))
            ></button>
        }
    });
    let none = move || color().is_none();
    // Any other: the one it has when it is none of the palette's.
    let other = move || color().filter(|c| badge::palette_name(c).is_none());
    view! {
        <div class="field colors">
            <span class="dim">{t!(i18n, radio_color)}</span>
            <div class="swatches" role="radiogroup">
                <button
                    type="button"
                    role="radio"
                    class="swatch none"
                    class:on=none
                    aria-checked=move || none().to_string()
                    title=move || t_string!(i18n, radio_color_none)
                    aria-label=move || t_string!(i18n, radio_color_none)
                    on:click=move |_| draft.update(|d| d.color = None)
                ></button>
                {swatches.into_iter().collect_view()}
                // One more swatch: the colours' wheel, or the one picked there.
                <label
                    class="swatch other"
                    class:on=move || other().is_some()
                    class:split=move || other().is_some()
                    style=move || {
                        other()
                            .map(|c| {
                                format!(
                                    "--swatch: {c}; \
                                     --swatch-rest: color-mix(in srgb, {c} 50%, var(--mc-rail))"
                                )
                            })
                            .unwrap_or_default()
                    }
                    title=move || t_string!(i18n, radio_color_other)
                >
                    <input
                        type="color"
                        aria-label=move || t_string!(i18n, radio_color_other)
                        prop:value=move || other().unwrap_or_else(|| "#f0a63a".to_owned())
                        on:input=move |ev| {
                            let picked = event_target_value(&ev);
                            draft.update(|d| d.color = Some(picked));
                        }
                    />
                </label>
            </div>
        </div>
    }
}

/// What the button shows: initials or characters, an emoji, or an icon.
#[component]
fn ContentPicker(draft: RwSignal<Draft>, short: Signal<Option<String>>) -> impl IntoView {
    let i18n = use_i18n();
    let mode = move || draft.with(|d| d.look.mode);
    let tabs = [Mode::Initials, Mode::Emoji, Mode::Icon].map(|tab| {
        let on = move || mode() == tab;
        let label = move || match tab {
            Mode::Initials => t!(i18n, radio_look_initials).into_any(),
            Mode::Emoji => t!(i18n, radio_look_emoji).into_any(),
            Mode::Icon => t!(i18n, radio_look_icon).into_any(),
        };
        view! {
            <button
                type="button"
                role="tab"
                class:on=on
                aria-selected=move || on().to_string()
                on:click=move |_| draft.update(|d| d.look.mode = tab)
            >
                {label}
            </button>
        }
    });
    let icons = BadgeIcon::ALL.map(|icon| {
        let on = move || draft.with(|d| d.look.mode == Mode::Icon && d.look.icon == icon);
        let name = move || badge::icon_name(icon);
        view! {
            <button
                type="button"
                class:on=on
                title=name
                aria-label=name
                on:click=move |_| {
                    draft.update(|d| {
                        d.look.icon = icon;
                        d.look.mode = Mode::Icon;
                    });
                }
                inner_html=badge::svg(icon)
            ></button>
        }
    });
    let icons = icons.into_iter().collect_view();
    let picked = Signal::derive(move || {
        draft.with(|d| (d.look.mode == Mode::Emoji).then(|| d.look.emoji.clone()))
    });
    let pick = Callback::new(move |emoji: String| {
        draft.update(|d| {
            d.look.emoji = emoji;
            d.look.mode = Mode::Emoji;
        });
    });

    // Where the pill stands, under the option picked.
    let at = move || match mode() {
        Mode::Initials => 0,
        Mode::Emoji => 1,
        Mode::Icon => 2,
    };

    // One panel, the same size for the three: picking another changes what is
    // in it, and nothing around it moves.
    view! {
        <div class="field contents">
            <span class="dim">{t!(i18n, radio_look)}</span>
            <div class="segmented" role="tablist" style=move || format!("--at: {}", at())>
                {tabs.into_iter().collect_view()}
            </div>
            <div class="look-panel">
            <div class="look-text" class:gone=move || mode() != Mode::Initials>
                <input
                    maxlength="4"
                    placeholder=move || short.get().unwrap_or_else(|| draft.with(|d| initials(&d.name)))
                    prop:value=move || draft.with(|d| d.look.text.clone())
                    on:input=move |ev| {
                        let text = badge::fit(&event_target_value(&ev));
                        draft.update(|d| d.look.text = text);
                    }
                />
                <span class="dim">{t!(i18n, radio_look_text_hint)}</span>
            </div>
            <div class="look-emoji" class:gone=move || mode() != Mode::Emoji>
                <EmojiPicker picked pick start=7 />
            </div>
            <div class="icon-grid" class:gone=move || mode() != Mode::Icon>
                {icons}
            </div>
            </div>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home() -> RadioSettings {
        RadioSettings {
            name: "Casa".into(),
            kind: RadioKind::Meshtastic,
            address: "192.168.1.10".into(),
            enabled: true,
            shown: true,
            badge: Badge::default(),
        }
    }

    #[test]
    fn a_draft_gives_back_what_it_was_given() {
        let mut settings = home();
        for content in [
            BadgeContent::Initials,
            BadgeContent::Text { text: "TM".into() },
            BadgeContent::Emoji {
                emoji: "🧪".into()
            },
            BadgeContent::Icon {
                icon: BadgeIcon::Tent,
            },
        ] {
            settings.badge = Badge {
                color: Some("teal".into()),
                content,
            };
            assert_eq!(Draft::new(&settings).settings(), settings);
        }
        // A colour of the palette as it was once kept goes by its name.
        settings.badge.color = Some("#38D9A9".into());
        assert_eq!(Draft::new(&settings).color.as_deref(), Some("teal"));
        settings.badge.color = Some("#123456".into());
        assert_eq!(Draft::new(&settings).color.as_deref(), Some("#123456"));
        // Characters left blank are the initials.
        let mut draft = Draft::new(&home());
        draft.look.text = " ".into();
        assert_eq!(draft.badge().content, BadgeContent::Initials);
    }

    #[test]
    fn a_draft_takes_what_changed_elsewhere_and_keeps_its_own() {
        let old = Draft::new(&home());
        let mut draft = old.clone();
        draft.name = "Casa de campo".into();
        // Hidden from its row, while its name was being changed here.
        let mut elsewhere = home();
        elsewhere.shown = false;
        elsewhere.name = "Otra".into();
        let new = Draft::new(&elsewhere);
        draft.merge(&old, &new);
        assert!(!draft.shown);
        assert_eq!(draft.name, "Casa de campo");
    }
}

/// A radio's battery settings: what it shows; then, unless nothing, how it
/// is told whether it runs on it, and, for a MeshCore radio, which says
/// only its voltage, what battery it is.
#[component]
fn BatteryFields(draft: RwSignal<Draft>, battery: RwSignal<BatterySettings>) -> impl IntoView {
    let i18n = use_i18n();
    let meshcore = move || draft.with(|d| d.kind) == RadioKind::Meshcore;
    let shown = move || battery.with(|b| b.shown) != BatteryShown::Hidden;
    view! {
        <label>
            <span class="dim">{t!(i18n, radio_battery_shown)}</span>
            <select on:change=move |ev| {
                let shown = match event_target_value(&ev).as_str() {
                    "battery_only" => BatteryShown::BatteryOnly,
                    "hidden" => BatteryShown::Hidden,
                    _ => BatteryShown::BatteryAndPlug,
                };
                battery.update(|b| b.shown = shown);
            }>
                <option
                    value="battery_and_plug"
                    selected=move || battery.with(|b| b.shown) == BatteryShown::BatteryAndPlug
                >
                    {move || t_string!(i18n, radio_battery_shown_both)}
                </option>
                <option
                    value="battery_only"
                    selected=move || battery.with(|b| b.shown) == BatteryShown::BatteryOnly
                >
                    {move || t_string!(i18n, radio_battery_shown_battery)}
                </option>
                <option
                    value="hidden"
                    selected=move || battery.with(|b| b.shown) == BatteryShown::Hidden
                >
                    {move || t_string!(i18n, radio_battery_shown_none)}
                </option>
            </select>
        </label>
        <Show when=shown>
            <label>
                <span class="dim">{t!(i18n, radio_power)}</span>
                <select on:change=move |ev| {
                    let power = match event_target_value(&ev).as_str() {
                        "battery" => Power::Battery,
                        "plugged" => Power::Plugged,
                        _ => Power::Auto,
                    };
                    battery.update(|b| b.power = power);
                }>
                    <option value="auto" selected=move || battery.with(|b| b.power) == Power::Auto>
                        {move || t_string!(i18n, radio_power_auto)}
                    </option>
                    // Meshtastic says no level while on power: always on its
                    // battery would show none.
                    <Show when=meshcore>
                        <option
                            value="battery"
                            selected=move || battery.with(|b| b.power) == Power::Battery
                        >
                            {move || t_string!(i18n, radio_power_battery)}
                        </option>
                    </Show>
                    <option
                        value="plugged"
                        selected=move || battery.with(|b| b.power) == Power::Plugged
                    >
                        {move || t_string!(i18n, radio_power_plugged)}
                    </option>
                </select>
                <span class="dim hint">
                    {move || {
                        if meshcore() {
                            t_string!(i18n, radio_power_hint_meshcore)
                        } else {
                            t_string!(i18n, radio_power_hint_meshtastic)
                        }
                    }}
                </span>
            </label>
            <Show when=meshcore>
                <label>
                    <span class="dim">{t!(i18n, radio_battery_chemistry)}</span>
                    <select on:change=move |ev| {
                        let chemistry = match event_target_value(&ev).as_str() {
                            "lifepo4" => Chemistry::Lifepo4,
                            _ => Chemistry::Lithium,
                        };
                        battery.update(|b| b.chemistry = chemistry);
                    }>
                        <option
                            value="lithium"
                            selected=move || battery.with(|b| b.chemistry) == Chemistry::Lithium
                        >
                            {move || t_string!(i18n, radio_battery_lithium)}
                        </option>
                        <option
                            value="lifepo4"
                            selected=move || battery.with(|b| b.chemistry) == Chemistry::Lifepo4
                        >
                            {move || t_string!(i18n, radio_battery_lifepo4)}
                        </option>
                    </select>
                    <span class="dim hint">{t!(i18n, radio_battery_chemistry_hint)}</span>
                </label>
            </Show>
        </Show>
    }
}
