// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! Where notifications go besides this app or browser: services on the
//! web, as a list under the notifications, each with its switch, opened
//! on a click into a dialog of its own, in tabs: the service and how to
//! reach it, tried there; a custom one's fields; what it is told of; and
//! of which radios.

use crate::daemon::{self, Failure};
use crate::i18n::{t, t_string, use_i18n};
use crate::radios::Switch;
use leptos::prelude::*;
use leptos::task::spawn_local;
use meshctl_api::targets::{
    Auth, Field, FieldName, Fixed, Header, Method, NTFY_SH, Secret, Service, Target, TelegramChat,
    TelegramChatsRequest,
};
use meshctl_api::{ErrorCode, RadioId};

const GENERIC: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/webhook.svg");
const DISCORD: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/brand-discord.svg");
const SLACK: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/brand-slack.svg");
const TELEGRAM: &str =
    include_str!("../vendor/tabler-icons-3.51.0/icons/outline/brand-telegram.svg");
const NTFY: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/bell.svg");
const CUSTOM: &str =
    include_str!("../vendor/tabler-icons-3.51.0/icons/outline/adjustments-horizontal.svg");
const SEND: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/send.svg");
const PLUS: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/plus.svg");
const TRASH: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/trash.svg");
const CLOSE: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/x.svg");
const CHECK: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/circle-check.svg");
const WARNING: &str =
    include_str!("../vendor/tabler-icons-3.51.0/icons/outline/alert-triangle.svg");

/// The services, in the order they are offered.
const KINDS: [&str; 6] = ["generic", "discord", "slack", "telegram", "ntfy", "custom"];

fn kind_of(service: &Service) -> &'static str {
    match service {
        Service::Generic { .. } => "generic",
        Service::Discord { .. } => "discord",
        Service::Slack { .. } => "slack",
        Service::Telegram { .. } => "telegram",
        Service::Ntfy { .. } => "ntfy",
        Service::Custom { .. } => "custom",
    }
}

fn icon(kind: &str) -> &'static str {
    match kind {
        "discord" => DISCORD,
        "slack" => SLACK,
        "telegram" => TELEGRAM,
        "ntfy" => NTFY,
        "custom" => CUSTOM,
        _ => GENERIC,
    }
}

fn kind_name(i18n: leptos_i18n::I18nContext<crate::i18n::Locale>, kind: &str) -> String {
    match kind {
        "discord" => "Discord".to_owned(),
        "slack" => "Slack".to_owned(),
        "telegram" => "Telegram".to_owned(),
        "ntfy" => "ntfy".to_owned(),
        "custom" => t_string!(i18n, targets_custom).to_owned(),
        _ => t_string!(i18n, targets_generic).to_owned(),
    }
}

/// A service of a kind, new: its address kept, if both have one.
fn fresh(kind: &str, from: &Service) -> Service {
    let url = url_of(from);
    match kind {
        "discord" => Service::Discord { url },
        "slack" => Service::Slack { url },
        "telegram" => Service::Telegram {
            token: Secret::default(),
            chat: String::new(),
        },
        "ntfy" => Service::Ntfy {
            server: NTFY_SH.to_owned(),
            topic: String::new(),
            token: Secret::default(),
        },
        "custom" => Service::Custom {
            url,
            method: Method::Post,
            auth: auth_of(from),
            headers: Vec::new(),
            fields: [FieldName::Title, FieldName::Body]
                .into_iter()
                .map(|field| Field {
                    field,
                    key: field.key().to_owned(),
                })
                .collect(),
            fixed: Vec::new(),
        },
        _ => Service::Generic {
            url,
            auth: auth_of(from),
        },
    }
}

fn url_of(service: &Service) -> String {
    match service {
        Service::Generic { url, .. }
        | Service::Discord { url }
        | Service::Slack { url }
        | Service::Custom { url, .. } => url.clone(),
        Service::Telegram { .. } | Service::Ntfy { .. } => String::new(),
    }
}

fn set_url(service: &mut Service, value: String) {
    if let Service::Generic { url, .. }
    | Service::Discord { url }
    | Service::Slack { url }
    | Service::Custom { url, .. } = service
    {
        *url = value;
    }
}

/// What a destination reaches, in a few words, under its name.
fn reaches(service: &Service) -> String {
    let host = |url: &str| {
        url.split("://")
            .nth(1)
            .unwrap_or(url)
            .split('/')
            .next()
            .unwrap_or_default()
            .to_owned()
    };
    match service {
        Service::Generic { url, .. } | Service::Custom { url, .. } => host(url),
        Service::Discord { .. } | Service::Slack { .. } => String::new(),
        Service::Telegram { chat, .. } => chat.clone(),
        Service::Ntfy { server, topic, .. } => format!("{}/{topic}", host(server)),
    }
}

fn blank() -> Target {
    Target {
        id: 0,
        name: String::new(),
        enabled: true,
        service: fresh("telegram", &Service::Slack { url: String::new() }),
        messages: true,
        waypoints: true,
        system: true,
        show_text: true,
        radios: None,
        failed: None,
    }
}

/// The destinations, under the notifications: a row each, opened on a
/// click, and the dialog it opens.
#[component]
pub fn Targets(
    radios: Vec<(RadioId, String)>,
    targets: RwSignal<Option<Vec<Target>>>,
) -> impl IntoView {
    let i18n = use_i18n();
    let editing = RwSignal::new(None::<Target>);
    let reload = move || {
        spawn_local(async move {
            if let Ok(read) = daemon::targets().await {
                targets.try_set(Some(read));
            }
        });
    };
    reload();
    let radios = StoredValue::new(radios);

    let list = move || {
        targets.get().map(|all| {
            if all.is_empty() {
                return view! { <p class="hint dim">{t!(i18n, targets_none)}</p> }.into_any();
            }
            all.into_iter()
                .map(|target| view! { <TargetRow target editing /> })
                .collect_view()
                .into_any()
        })
    };
    let editor = move || {
        editing.get().map(|target| {
            view! {
                <TargetEditor
                    target
                    radios=radios.get_value()
                    close=Callback::new(move |saved: bool| {
                        editing.set(None);
                        if saved {
                            reload();
                        }
                    })
                />
            }
        })
    };

    view! {
        <header class="notify-where targets-head">
            <h2>{t!(i18n, targets_title)}</h2>
            <span class="dim">{t!(i18n, targets_hint)}</span>
        </header>
        <div class="targets">
            {list}
            <button type="button" class="target-add" on:click=move |_| editing.set(Some(blank()))>
                <span class="icon" inner_html=PLUS></span>
                {t!(i18n, targets_add)}
            </button>
        </div>
        {editor}
    }
}

/// A destination in the list: its service's face, its name, what it
/// reaches and how it last failed, opened on a click; its switch aside.
#[component]
fn TargetRow(target: Target, editing: RwSignal<Option<Target>>) -> impl IntoView {
    let i18n = use_i18n();
    let kind = kind_of(&target.service);
    let on = RwSignal::new(target.enabled);
    let kept = StoredValue::new(target.clone());
    let flip = move |_| {
        let mut changed = kept.get_value();
        changed.enabled = !on.get_untracked();
        on.set(changed.enabled);
        spawn_local(async move {
            if let Ok(saved) = daemon::save_target(&changed).await {
                kept.set_value(saved);
            } else {
                on.try_set(!changed.enabled);
            }
        });
    };
    let reach = reaches(&target.service);
    let name = target.name.clone();
    let what = move || {
        let mut said = kind_name(i18n, kind);
        if !reach.is_empty() {
            said.push_str(" · ");
            said.push_str(&reach);
        }
        said
    };
    let failed = target.failed.clone().map(|failed| {
        view! {
            <span class="target-failed">
                <span class="icon" inner_html=WARNING></span>
                <span>{t!(i18n, targets_failed, error = failed.error)}</span>
            </span>
        }
    });
    view! {
        <div class="radio-row target-row" class:hidden=move || !on.get()>
            <button type="button" class="pick" on:click=move |_| editing.set(Some(kept.get_value()))>
                <span class="reply-face" inner_html=icon(kind)></span>
                <span class="who">
                    <b>{name.clone()}</b>
                    <span class="dim">{what}</span>
                    {failed}
                </span>
            </button>
            <Switch
                on=Signal::derive(move || on.get())
                label=Signal::derive(move || name.clone())
                flip
            />
        </div>
    }
}

/// A text field of the draft, by how it is read and written.
fn text_field(
    draft: RwSignal<Target>,
    read: fn(&Target) -> String,
    write: fn(&mut Target, String),
    kind: &'static str,
    placeholder: Signal<String>,
) -> impl IntoView {
    view! {
        <input
            type=kind
            autocomplete="off"
            spellcheck="false"
            placeholder=move || placeholder.get()
            prop:value=move || draft.with(read)
            on:input=move |ev| {
                let value = event_target_value(&ev);
                draft.update(|d| write(d, value));
            }
        />
    }
}

/// A secret of the draft: blank, written anew; set, said so.
fn secret_field(
    draft: RwSignal<Target>,
    read: fn(&Target) -> Option<Secret>,
    write: fn(&mut Target, Secret),
    placeholder: Signal<String>,
) -> impl IntoView {
    let i18n = use_i18n();
    let set = move || draft.with(|d| read(d).is_some_and(|s| s.set && s.value.is_none()));
    view! {
        <input
            type="password"
            autocomplete="new-password"
            spellcheck="false"
            placeholder=move || {
                if set() {
                    t_string!(i18n, targets_secret_set).to_owned()
                } else {
                    placeholder.get()
                }
            }
            prop:value=move || draft.with(|d| read(d).and_then(|s| s.value).unwrap_or_default())
            on:input=move |ev| {
                let value = event_target_value(&ev);
                draft.update(|d| {
                    let was_set = read(d).is_some_and(|s| s.set);
                    let secret = if value.is_empty() {
                        Secret { value: None, set: was_set }
                    } else {
                        Secret::new(value)
                    };
                    write(d, secret);
                });
            }
        />
    }
}

fn plain(text: &'static str) -> Signal<String> {
    Signal::derive(move || text.to_owned())
}

/// The dialog's tabs; the fields only for a custom destination.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Service,
    Fields,
    Notices,
    Radios,
}

/// How trying a destination went.
#[derive(Debug, Clone, PartialEq)]
enum Tried {
    Trying,
    Took,
    Not(String),
}

/// Tells the destination as written of a notification made up, and keeps
/// how it went.
#[component]
fn TryButton(draft: RwSignal<Target>, tried: RwSignal<Option<Tried>>) -> impl IntoView {
    let i18n = use_i18n();
    let try_it = move |_| {
        let target = draft.get_untracked();
        tried.set(Some(Tried::Trying));
        spawn_local(async move {
            let said = match daemon::test_target(&target).await {
                Ok(Ok(())) => Tried::Took,
                Ok(Err(error)) => Tried::Not(error),
                Err(Failure::Rejected(ErrorCode::InvalidTarget)) => {
                    Tried::Not(t_string!(i18n, targets_invalid).to_owned())
                }
                Err(_) => Tried::Not(t_string!(i18n, error_failed).to_owned()),
            };
            tried.try_set(Some(said));
        });
    };
    view! {
        <button
            type="button"
            class="target-try"
            disabled=move || tried.get() == Some(Tried::Trying)
            on:click=try_it
        >
            <span class="icon" inner_html=SEND></span>
            {t!(i18n, targets_test)}
        </button>
    }
}

/// Words, and what they mean under them, dim; their switch on the right.
fn toggle(
    on: Signal<bool>,
    flip: impl Fn(leptos::ev::MouseEvent) + 'static,
    label: Signal<String>,
    hint: Option<Signal<String>>,
) -> impl IntoView {
    view! {
        <div class="target-toggle">
            <span class="target-words">
                <span>{move || label.get()}</span>
                {hint.map(|hint| view! { <span class="dim">{move || hint.get()}</span> })}
            </span>
            <Switch on label flip />
        </div>
    }
}

/// The dialog a destination is set in.
#[component]
fn TargetEditor(
    target: Target,
    radios: Vec<(RadioId, String)>,
    close: Callback<bool>,
) -> impl IntoView {
    let i18n = use_i18n();
    let id = target.id;
    let failed = target.failed.clone();
    let draft = RwSignal::new(target);
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let tab = RwSignal::new(Tab::Service);
    let tried = RwSignal::new(None::<Tried>);
    let kind = move || draft.with(|d| kind_of(&d.service));
    let custom = move || kind() == "custom";
    // A try says how what was written then went: changed, it is unsaid.
    Effect::new(move |seen: Option<Service>| {
        let now = draft.with(|d| d.service.clone());
        if seen.is_some_and(|seen| seen != now) {
            tried.set(None);
        }
        now
    });

    let escape = window_event_listener(leptos::ev::keydown, move |ev| {
        if ev.key() == "Escape" {
            close.run(false);
        }
    });
    on_cleanup(move || escape.remove());

    // The tabs there are: the fields too for a custom one; off one gone,
    // back to the first.
    let tabs = move || {
        if custom() {
            vec![Tab::Service, Tab::Fields, Tab::Notices, Tab::Radios]
        } else {
            vec![Tab::Service, Tab::Notices, Tab::Radios]
        }
    };
    Effect::new(move |_| {
        if !tabs().contains(&tab.get()) {
            tab.set(Tab::Service);
        }
    });
    let tab_buttons = move || {
        tabs()
            .into_iter()
            .map(|which| {
                let on = move || tab.get() == which;
                view! {
                    <button
                        type="button"
                        role="tab"
                        class:on=on
                        aria-selected=move || on().to_string()
                        on:click=move |_| tab.set(which)
                    >
                        {move || match which {
                            Tab::Service => t!(i18n, targets_service).into_any(),
                            Tab::Fields => t!(i18n, targets_fields).into_any(),
                            Tab::Notices => t!(i18n, targets_kinds).into_any(),
                            Tab::Radios => t!(i18n, targets_radios).into_any(),
                        }}
                    </button>
                }
            })
            .collect_view()
    };
    let tabs_style = move || {
        let all = tabs();
        let at = all.iter().position(|t| *t == tab.get()).unwrap_or(0);
        format!("--n: {}; --at: {at}", all.len())
    };

    let services = KINDS
        .into_iter()
        .map(|k| {
            view! {
                <button
                    type="button"
                    class="target-service"
                    class:on=move || kind() == k
                    aria-pressed=move || (kind() == k).to_string()
                    on:click=move |_| {
                        if kind() != k {
                            draft.update(|d| d.service = fresh(k, &d.service));
                            tried.set(None);
                        }
                    }
                >
                    <span class="icon" inner_html=icon(k)></span>
                    <span>{move || kind_name(i18n, k)}</span>
                </button>
            }
        })
        .collect_view();

    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let target = draft.get_untracked();
        busy.set(true);
        error.set(None);
        spawn_local(async move {
            match daemon::save_target(&target).await {
                Ok(_) => close.run(true),
                Err(Failure::Rejected(ErrorCode::InvalidTarget)) => {
                    error.try_set(Some(t_string!(i18n, targets_invalid).to_owned()));
                    tab.try_set(Tab::Service);
                }
                Err(_) => {
                    error.try_set(Some(t_string!(i18n, error_failed).to_owned()));
                }
            }
            busy.try_set(false);
        });
    };
    let remove = move |_| {
        let name = draft.with_untracked(|d| d.name.clone());
        let asked = t_string!(i18n, targets_delete_confirm).replace("{name}", &name);
        let sure = web_sys::window()
            .and_then(|w| w.confirm_with_message(&asked).ok())
            .unwrap_or(false);
        if sure {
            spawn_local(async move {
                if daemon::delete_target(id).await.is_ok() {
                    close.run(true);
                }
            });
        }
    };
    // How the last try went, or, before any, how it last failed telling.
    let outcome = move || match tried.get() {
        Some(Tried::Trying) => view! {
            <p class="target-note dim">
                <span class="icon" inner_html=SEND></span>
                <span>{t!(i18n, targets_testing)}</span>
            </p>
        }
        .into_any(),
        Some(Tried::Took) => view! {
            <p class="target-note ok">
                <span class="icon" inner_html=CHECK></span>
                <span>{t!(i18n, targets_test_ok)}</span>
            </p>
        }
        .into_any(),
        Some(Tried::Not(error)) => view! {
            <p class="target-note bad">
                <span class="icon" inner_html=WARNING></span>
                <span>{t!(i18n, targets_test_failed, error = error)}</span>
            </p>
        }
        .into_any(),
        None => failed
            .clone()
            .map(|failed| {
                view! {
                    <p class="target-note bad">
                        <span class="icon" inner_html=WARNING></span>
                        <span>{t!(i18n, targets_failed, error = failed.error)}</span>
                    </p>
                }
            })
            .into_any(),
    };

    let service = move || {
        match kind() {
        "telegram" => view! { <TelegramFields draft id tried /> }.into_any(),
        "ntfy" => view! {
            <div class="field">
                <div class="target-label">
                    <span class="dim">{t!(i18n, targets_server)}</span>
                    <TryButton draft tried />
                </div>
                {text_field(
                    draft,
                    |d| match &d.service { Service::Ntfy { server, .. } => server.clone(), _ => String::new() },
                    |d, v| if let Service::Ntfy { server, .. } = &mut d.service { *server = v },
                    "url",
                    plain(NTFY_SH),
                )}
            </div>
            <label>
                <span class="dim">{t!(i18n, targets_topic)}</span>
                {text_field(
                    draft,
                    |d| match &d.service { Service::Ntfy { topic, .. } => topic.clone(), _ => String::new() },
                    |d, v| if let Service::Ntfy { topic, .. } = &mut d.service { *topic = v },
                    "text",
                    plain("meshctl-casa"),
                )}
            </label>
            <label>
                <span class="dim">{t!(i18n, targets_ntfy_token)}</span>
                {secret_field(
                    draft,
                    |d| match &d.service { Service::Ntfy { token, .. } => Some(token.clone()), _ => None },
                    |d, s| if let Service::Ntfy { token, .. } = &mut d.service { *token = s },
                    plain("tk_…"),
                )}
            </label>
        }
        .into_any(),
        k => {
            let placeholder = match k {
                "discord" => "https://discord.com/api/webhooks/…",
                "slack" => "https://hooks.slack.com/services/…",
                _ => "https://…",
            };
            let hint = move || match k {
                "discord" => t!(i18n, targets_discord_hint).into_any(),
                "slack" => t!(i18n, targets_slack_hint).into_any(),
                "custom" => t!(i18n, targets_custom_hint).into_any(),
                _ => t!(i18n, targets_generic_hint).into_any(),
            };
            let url = text_field(
                draft,
                |d| url_of(&d.service),
                |d, v| set_url(&mut d.service, v),
                "url",
                plain(placeholder),
            );
            view! {
                <div class="field">
                    <div class="target-label">
                        <span class="dim">{t!(i18n, targets_url)}</span>
                        <TryButton draft tried />
                    </div>
                    {if k == "custom" {
                        view! { <div class="target-url"><MethodPicker draft />{url}</div> }
                            .into_any()
                    } else {
                        url.into_any()
                    }}
                    <span class="hint dim">{hint}</span>
                </div>
                {(k == "generic" || k == "custom").then(|| view! { <AuthFields draft /> })}
            }
            .into_any()
        }
    }
    };

    let flag = |read: fn(&Target) -> bool, write: fn(&mut Target)| {
        (
            Signal::derive(move || draft.with(read)),
            move |_: leptos::ev::MouseEvent| draft.update(write),
        )
    };
    let (messages, flip_messages) = flag(|d| d.messages, |d| d.messages = !d.messages);
    let (show_text, flip_text) = flag(|d| d.show_text, |d| d.show_text = !d.show_text);
    let (waypoints, flip_waypoints) = flag(|d| d.waypoints, |d| d.waypoints = !d.waypoints);
    let (system, flip_system) = flag(|d| d.system, |d| d.system = !d.system);
    // Off, every radio there is picked, to leave out those not wanted.
    let all: Vec<RadioId> = radios.iter().map(|(radio, _)| *radio).collect();
    let every = Signal::derive(move || draft.with(|d| d.radios.is_none()));
    let flip_every = move |_| {
        draft.update(|d| {
            d.radios = if d.radios.is_some() {
                None
            } else {
                Some(all.clone())
            };
        });
    };
    let words = |text: fn(leptos_i18n::I18nContext<crate::i18n::Locale>) -> &'static str| {
        Signal::derive(move || text(i18n).to_owned())
    };

    let picked = radios
        .into_iter()
        .map(|(radio, name)| {
            let on = Signal::derive(move || {
                draft.with(|d| d.radios.as_ref().is_none_or(|r| r.contains(&radio)))
            });
            let flip = move |_| {
                draft.update(|d| {
                    let radios = d.radios.get_or_insert_with(Vec::new);
                    if radios.contains(&radio) {
                        radios.retain(|r| *r != radio);
                    } else {
                        radios.push(radio);
                    }
                });
            };
            let label = Signal::derive(move || name.clone());
            toggle(on, flip, label, None)
        })
        .collect_view();

    view! {
        <div class="modal-back">
            <form
                class="card radio-editor target-editor modal"
                role="dialog"
                aria-modal="true"
                on:submit=submit
            >
                <div class="dialog-top">
                    <header class="editor-head">
                        <span class="reply-face" inner_html=move || icon(kind())></span>
                        <span class="who">
                            <h2>
                                {if id == 0 {
                                    t!(i18n, targets_new_title).into_any()
                                } else {
                                    t!(i18n, targets_edit_title).into_any()
                                }}
                            </h2>
                            <span class="dim">
                                {move || {
                                    let name = draft.with(|d| d.name.trim().to_owned());
                                    if name.is_empty() { kind_name(i18n, kind()) } else { name }
                                }}
                            </span>
                        </span>
                        <button
                            type="button"
                            class="close"
                            title=move || t_string!(i18n, radio_cancel)
                            aria-label=move || t_string!(i18n, radio_cancel)
                            on:click=move |_| close.run(false)
                            inner_html=CLOSE
                        ></button>
                    </header>
                    <div class="segmented" role="tablist" style=tabs_style>
                        {tab_buttons}
                    </div>
                    <div class="editor-body">
                        <div class="fields" class:gone=move || tab.get() != Tab::Service>
                            <div class="target-services">{services}</div>
                            <label>
                                <span class="dim">{t!(i18n, targets_name)}</span>
                                <input
                                    required
                                    maxlength="64"
                                    prop:value=move || draft.with(|d| d.name.clone())
                                    on:input=move |ev| {
                                        let name = event_target_value(&ev);
                                        draft.update(|d| d.name = name);
                                    }
                                />
                            </label>
                            {service}
                        </div>
                        <div class="fields" class:gone=move || tab.get() != Tab::Fields>
                            {move || custom().then(|| view! { <CustomFields draft /> })}
                        </div>
                        <div class="fields" class:gone=move || tab.get() != Tab::Notices>
                            {toggle(messages, flip_messages, words(|i18n| t_string!(i18n, targets_kind_messages)), Some(words(|i18n| t_string!(i18n, targets_messages_hint))))}
                            <div class="target-sub" class:gone=move || !messages.get()>
                                {toggle(show_text, flip_text, words(|i18n| t_string!(i18n, targets_show_text)), Some(words(|i18n| t_string!(i18n, targets_show_text_hint))))}
                            </div>
                            {toggle(waypoints, flip_waypoints, words(|i18n| t_string!(i18n, targets_kind_waypoints)), Some(words(|i18n| t_string!(i18n, targets_waypoints_hint))))}
                            {toggle(system, flip_system, words(|i18n| t_string!(i18n, targets_kind_system)), Some(words(|i18n| t_string!(i18n, targets_system_hint))))}
                        </div>
                        <div class="fields" class:gone=move || tab.get() != Tab::Radios>
                            {toggle(every, flip_every, words(|i18n| t_string!(i18n, targets_every_radio)), Some(words(|i18n| t_string!(i18n, targets_every_radio_hint))))}
                            <div class="target-sub fields" class:gone=move || every.get()>
                                {picked}
                            </div>
                        </div>
                    </div>
                    {outcome}
                    <p class="error">{move || error.get()}</p>
                </div>
                <div class="buttons">
                    {(id != 0)
                        .then(|| {
                            view! {
                                <button type="button" class="danger" on:click=remove>
                                    {t!(i18n, radio_remove)}
                                </button>
                            }
                        })}
                    <button type="button" on:click=move |_| close.run(false)>
                        {t!(i18n, radio_cancel)}
                    </button>
                    <button type="submit" class="primary" disabled=move || busy.get()>
                        {move || if id == 0 {
                            t!(i18n, radio_add).into_any()
                        } else {
                            t!(i18n, radio_save).into_any()
                        }}
                    </button>
                </div>
            </form>
        </div>
    }
}

fn auth_of(service: &Service) -> Option<Auth> {
    match service {
        Service::Generic { auth, .. } | Service::Custom { auth, .. } => auth.clone(),
        _ => None,
    }
}

fn auth_mut(service: &mut Service) -> Option<&mut Option<Auth>> {
    match service {
        Service::Generic { auth, .. } | Service::Custom { auth, .. } => Some(auth),
        _ => None,
    }
}

/// How the address lets in, if it asks: behind a switch, a user and a
/// password, or a token; what was kept, back if picked again.
#[component]
fn AuthFields(draft: RwSignal<Target>) -> impl IntoView {
    let i18n = use_i18n();
    let kept = StoredValue::new(draft.with_untracked(|d| auth_of(&d.service)));
    let auth = move || draft.with(|d| auth_of(&d.service));
    let basic = move || matches!(auth(), Some(Auth::Basic { .. }));
    let set = move |basic: bool| {
        let again = kept
            .get_value()
            .filter(|k| matches!(k, Auth::Basic { .. }) == basic);
        let auth = again.unwrap_or(if basic {
            Auth::Basic {
                user: String::new(),
                password: Secret::default(),
            }
        } else {
            Auth::Bearer {
                token: Secret::default(),
            }
        });
        draft.update(|d| {
            if let Some(slot) = auth_mut(&mut d.service) {
                *slot = Some(auth);
            }
        });
    };
    let flip = move |_| {
        if auth().is_some() {
            draft.update(|d| {
                if let Some(slot) = auth_mut(&mut d.service) {
                    *slot = None;
                }
            });
        } else {
            set(!matches!(kept.get_value(), Some(Auth::Bearer { .. })));
        }
    };
    let ways = [true, false]
        .into_iter()
        .map(|way| {
            let on = move || basic() == way;
            view! {
                <button
                    type="button"
                    role="radio"
                    class:on=on
                    aria-checked=move || on().to_string()
                    on:click=move |_| {
                        if basic() != way {
                            set(way);
                        }
                    }
                >
                    {move || if way {
                        t!(i18n, targets_auth_basic).into_any()
                    } else {
                        t!(i18n, targets_auth_token).into_any()
                    }}
                </button>
            }
        })
        .collect_view();
    let fields = move || {
        if basic() {
            view! {
                <div class="target-pair two">
                    {text_field(
                        draft,
                        |d| match auth_of(&d.service) {
                            Some(Auth::Basic { user, .. }) => user,
                            _ => String::new(),
                        },
                        |d, v| {
                            if let Some(Some(Auth::Basic { user, .. })) = auth_mut(&mut d.service) {
                                *user = v;
                            }
                        },
                        "text",
                        Signal::derive(move || t_string!(i18n, targets_user).to_owned()),
                    )}
                    {secret_field(
                        draft,
                        |d| match auth_of(&d.service) {
                            Some(Auth::Basic { password, .. }) => Some(password),
                            _ => None,
                        },
                        |d, s| {
                            if let Some(Some(Auth::Basic { password, .. })) = auth_mut(&mut d.service) {
                                *password = s;
                            }
                        },
                        Signal::derive(move || t_string!(i18n, targets_password).to_owned()),
                    )}
                </div>
            }
            .into_any()
        } else {
            secret_field(
                draft,
                |d| match auth_of(&d.service) {
                    Some(Auth::Bearer { token }) => Some(token),
                    _ => None,
                },
                |d, s| {
                    if let Some(Some(Auth::Bearer { token })) = auth_mut(&mut d.service) {
                        *token = s;
                    }
                },
                Signal::derive(move || t_string!(i18n, targets_auth_token).to_owned()),
            )
            .into_any()
        }
    };
    view! {
        <div class="field">
            {toggle(
                Signal::derive(move || auth().is_some()),
                flip,
                Signal::derive(move || t_string!(i18n, targets_auth).to_owned()),
                Some(Signal::derive(move || t_string!(i18n, targets_auth_hint).to_owned())),
            )}
            <div class="target-auth" class:gone=move || auth().is_none()>
                <div
                    class="segmented"
                    role="radiogroup"
                    style=move || format!("--n: 2; --at: {}", usize::from(!basic()))
                >
                    {ways}
                </div>
                {fields}
            </div>
        </div>
    }
}

/// A Telegram destination: its bot's token, and the chat, found.
#[component]
fn TelegramFields(
    draft: RwSignal<Target>,
    id: i64,
    tried: RwSignal<Option<Tried>>,
) -> impl IntoView {
    let i18n = use_i18n();
    let chats = RwSignal::new(None::<Result<Vec<TelegramChat>, String>>);
    let looking = RwSignal::new(false);
    let find = move |_| {
        let token = draft.with_untracked(|d| match &d.service {
            Service::Telegram { token, .. } => token.value.clone(),
            _ => None,
        });
        let request = TelegramChatsRequest {
            token,
            target: (id != 0).then_some(id),
        };
        looking.set(true);
        spawn_local(async move {
            let found = match daemon::telegram_chats(&request).await {
                Ok(found) => found,
                Err(Failure::Rejected(ErrorCode::InvalidTarget)) => {
                    Err(t_string!(i18n, targets_token_first).to_owned())
                }
                Err(_) => Err(t_string!(i18n, error_failed).to_owned()),
            };
            chats.try_set(Some(found));
            looking.try_set(false);
        });
    };
    let found = move || {
        chats.get().map(|found| match found {
            Ok(found) if found.is_empty() => {
                view! { <span class="hint dim">{t!(i18n, targets_no_chats)}</span> }.into_any()
            }
            Ok(found) => found
                .into_iter()
                .map(|chat| {
                    let id = chat.id.clone();
                    view! {
                        <button
                            type="button"
                            class="target-chat"
                            on:click=move |_| {
                                let picked = id.clone();
                                draft.update(|d| {
                                    if let Service::Telegram { chat, .. } = &mut d.service {
                                        *chat = picked;
                                    }
                                });
                                chats.set(None);
                            }
                        >
                            <b>{chat.name}</b>
                            <span class="dim mono">{chat.id}</span>
                        </button>
                    }
                })
                .collect_view()
                .into_any(),
            Err(error) => view! { <span class="hint bad">{error}</span> }.into_any(),
        })
    };
    view! {
        <div class="field">
            <div class="target-label">
                <span class="dim">{t!(i18n, targets_token)}</span>
                <TryButton draft tried />
            </div>
            {secret_field(
                draft,
                |d| match &d.service { Service::Telegram { token, .. } => Some(token.clone()), _ => None },
                |d, s| if let Service::Telegram { token, .. } = &mut d.service { *token = s },
                plain("123456789:AA…"),
            )}
            <span class="hint dim">{t!(i18n, targets_token_hint)}</span>
        </div>
        <div class="field">
            <span class="dim">{t!(i18n, targets_chat)}</span>
            <div class="target-pair target-chat-pick">
                {text_field(
                    draft,
                    |d| match &d.service { Service::Telegram { chat, .. } => chat.clone(), _ => String::new() },
                    |d, v| if let Service::Telegram { chat, .. } = &mut d.service { *chat = v },
                    "text",
                    plain("123456789"),
                )}
                <button type="button" disabled=move || looking.get() on:click=find>
                    {t!(i18n, targets_find_chats)}
                </button>
            </div>
            <div class="target-chats">{found}</div>
            <span class="hint dim">{t!(i18n, targets_chat_hint)}</span>
        </div>
    }
}

/// What a field of a notification is called.
fn field_label(
    i18n: leptos_i18n::I18nContext<crate::i18n::Locale>,
    field: FieldName,
) -> &'static str {
    match field {
        FieldName::Title => t_string!(i18n, targets_field_title),
        FieldName::Body => t_string!(i18n, targets_field_body),
        FieldName::Kind => t_string!(i18n, targets_field_kind),
        FieldName::Event => t_string!(i18n, targets_field_event),
        FieldName::Radio => t_string!(i18n, targets_field_radio),
        FieldName::RadioName => t_string!(i18n, targets_field_radio_name),
        FieldName::Sender => t_string!(i18n, targets_field_sender),
        FieldName::Channel => t_string!(i18n, targets_field_channel),
        FieldName::Text => t_string!(i18n, targets_field_text),
        FieldName::Time => t_string!(i18n, targets_field_time),
    }
}

/// A change to a custom destination: its headers, fields, fixed fields and
/// method.
type CustomEdit<'a> = &'a dyn Fn(&mut Vec<Header>, &mut Vec<Field>, &mut Vec<Fixed>, &mut Method);

/// A custom destination as read: its headers, fields, fixed fields and
/// method.
fn custom_of(draft: RwSignal<Target>) -> (Vec<Header>, Vec<Field>, Vec<Fixed>, Method) {
    draft.with(|d| match &d.service {
        Service::Custom {
            headers,
            fields,
            fixed,
            method,
            ..
        } => (headers.clone(), fields.clone(), fixed.clone(), *method),
        _ => Default::default(),
    })
}

/// Changes a custom destination.
fn edit_custom(draft: RwSignal<Target>, edit: CustomEdit<'_>) {
    draft.update(|d| {
        if let Service::Custom {
            headers,
            fields,
            fixed,
            method,
            ..
        } = &mut d.service
        {
            edit(headers, fields, fixed, method);
        }
    });
}

/// How a custom destination is sent: POST or PUT.
#[component]
fn MethodPicker(draft: RwSignal<Target>) -> impl IntoView {
    let put = move || custom_of(draft).3 == Method::Put;
    view! {
        <select
            class="target-method"
            on:change=move |ev| {
                let m = if event_target_value(&ev) == "PUT" { Method::Put } else { Method::Post };
                edit_custom(draft, &|_, _, _, method| *method = m);
            }
        >
            <option value="POST" selected=move || !put()>"POST"</option>
            <option value="PUT" selected=put>"PUT"</option>
        </select>
    }
}

/// What a custom destination is sent: the fields picked, under which
/// keys, and fixed ones.
#[component]
fn CustomFields(draft: RwSignal<Target>) -> impl IntoView {
    let i18n = use_i18n();
    let headers = move || {
        custom_of(draft)
            .0
            .into_iter()
            .enumerate()
            .map(|(at, header)| {
                let hidden = header.value.set && header.value.value.is_none();
                view! {
                    <div class="target-pair">
                        <input
                            spellcheck="false"
                            placeholder="Authorization"
                            prop:value=header.name.clone()
                            on:change=move |ev| {
                                let name = event_target_value(&ev);
                                edit_custom(draft, &|headers, _, _, _| {
                                    if let Some(h) = headers.get_mut(at) {
                                        h.name = name.clone();
                                    }
                                });
                            }
                        />
                        <input
                            type="password"
                            autocomplete="new-password"
                            placeholder=move || {
                                if hidden {
                                    t_string!(i18n, targets_secret_set).to_owned()
                                } else {
                                    "Bearer …".to_owned()
                                }
                            }
                            prop:value=header.value.value.clone().unwrap_or_default()
                            on:change=move |ev| {
                                let value = event_target_value(&ev);
                                edit_custom(draft, &|headers, _, _, _| {
                                    if let Some(h) = headers.get_mut(at) {
                                        h.value = if value.is_empty() {
                                            Secret { value: None, set: h.value.set }
                                        } else {
                                            Secret::new(value.clone())
                                        };
                                    }
                                });
                            }
                        />
                        <button
                            type="button"
                            class="icon-button"
                            title=move || t_string!(i18n, targets_delete)
                            aria-label=move || t_string!(i18n, targets_delete)
                            inner_html=TRASH
                            on:click=move |_| {
                                edit_custom(draft, &|headers, _, _, _| {
                                    if at < headers.len() {
                                        headers.remove(at);
                                    }
                                });
                            }
                        ></button>
                    </div>
                }
            })
            .collect_view()
    };
    let fields = FieldName::ALL
        .into_iter()
        .map(|name| {
            let picked = move || custom_of(draft).1.into_iter().find(|f| f.field == name);
            let flip = move |_| {
                let on = picked().is_some();
                edit_custom(draft, &|_, fields, _, _| {
                    fields.retain(|f| f.field != name);
                    if !on {
                        fields.push(Field {
                            field: name,
                            key: name.key().to_owned(),
                        });
                    }
                });
            };
            view! {
                <div class="target-field" class:off=move || picked().is_none()>
                    <span>{move || field_label(i18n, name)}</span>
                    <input
                        class="mono"
                        spellcheck="false"
                        disabled=move || picked().is_none()
                        placeholder=name.key()
                        prop:value=move || picked().map(|f| f.key).unwrap_or_default()
                        on:change=move |ev| {
                            let key = event_target_value(&ev);
                            edit_custom(draft, &|_, fields, _, _| {
                                if let Some(f) = fields.iter_mut().find(|f| f.field == name) {
                                    f.key = key.clone();
                                }
                            });
                        }
                    />
                    <Switch
                        on=Signal::derive(move || picked().is_some())
                        label=Signal::derive(move || field_label(i18n, name).to_owned())
                        flip
                    />
                </div>
            }
        })
        .collect_view();
    let fixed = move || {
        custom_of(draft)
            .2
            .into_iter()
            .enumerate()
            .map(|(at, fixed)| {
                view! {
                    <div class="target-pair">
                        <input
                            class="mono"
                            spellcheck="false"
                            placeholder="priority"
                            prop:value=fixed.key.clone()
                            on:change=move |ev| {
                                let key = event_target_value(&ev);
                                edit_custom(draft, &|_, _, all, _| {
                                    if let Some(f) = all.get_mut(at) {
                                        f.key = key.clone();
                                    }
                                });
                            }
                        />
                        <input
                            class="mono"
                            spellcheck="false"
                            placeholder="5"
                            prop:value=match &fixed.value {
                                serde_json::Value::String(text) => text.clone(),
                                value => value.to_string(),
                            }
                            on:change=move |ev| {
                                let written = event_target_value(&ev);
                                // JSON if it reads as such; otherwise, as text.
                                let value = serde_json::from_str(&written)
                                    .unwrap_or(serde_json::Value::String(written));
                                edit_custom(draft, &|_, _, all, _| {
                                    if let Some(f) = all.get_mut(at) {
                                        f.value = value.clone();
                                    }
                                });
                            }
                        />
                        <button
                            type="button"
                            class="icon-button"
                            title=move || t_string!(i18n, targets_delete)
                            aria-label=move || t_string!(i18n, targets_delete)
                            inner_html=TRASH
                            on:click=move |_| {
                                edit_custom(draft, &|_, _, all, _| {
                                    if at < all.len() {
                                        all.remove(at);
                                    }
                                });
                            }
                        ></button>
                    </div>
                }
            })
            .collect_view()
    };
    view! {
        <div class="field">
            <span class="dim">{t!(i18n, targets_fields_hint)}</span>
            <div class="target-fields">{fields}</div>
        </div>
        <div class="field">
            <span class="dim">{t!(i18n, targets_fixed)}</span>
            {fixed}
            <button
                type="button"
                class="target-more"
                on:click=move |_| {
                    edit_custom(draft, &|_, _, all, _| {
                        all.push(Fixed {
                            key: String::new(),
                            value: serde_json::Value::String(String::new()),
                        });
                    });
                }
            >
                <span class="icon" inner_html=PLUS></span>
                {t!(i18n, targets_add_fixed)}
            </button>
            <span class="hint dim">{t!(i18n, targets_fixed_hint)}</span>
        </div>
        <div class="field">
            <span class="dim">{t!(i18n, targets_headers)}</span>
            {headers}
            <button
                type="button"
                class="target-more"
                on:click=move |_| edit_custom(draft, &|headers, _, _, _| headers.push(Header::default()))
            >
                <span class="icon" inner_html=PLUS></span>
                {t!(i18n, targets_add_header)}
            </button>
        </div>
    }
}
