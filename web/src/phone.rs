// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! A phone's way around: a bar of tabs at the foot in place of the two bars
//! aside, the selected radio in the heading to switch it from a sheet, and
//! the pages those bars stand for on a wider screen. All of it shows only on
//! a narrow screen, as the style sheet decides.

use crate::app::{Conversations, LinkLabel, Live, LocalFoot, Page};
use crate::badge::{self, Face};
use crate::i18n::{t, t_string, use_i18n};
use crate::radios::Editing;
use leptos::prelude::*;
use std::cell::Cell;
use std::rc::Rc;

pub(crate) const MAP: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/map.svg");
pub(crate) const ANTENNA: &str =
    include_str!("../vendor/tabler-icons-3.51.0/icons/outline/antenna.svg");
const MESSAGE: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/message.svg");
pub(crate) const ACTIVITY: &str =
    include_str!("../vendor/tabler-icons-3.51.0/icons/outline/activity.svg");
const DOTS: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/dots.svg");

/// The tab a page is under.
fn tab_of(page: Page) -> Page {
    match page {
        Page::Map => Page::Map,
        Page::Nodes | Page::Node | Page::NodeSettings => Page::Nodes,
        Page::Chats | Page::Chat | Page::Channels | Page::Search => Page::Chats,
        Page::Packets => Page::Packets,
        Page::More
        | Page::RadioSettings
        | Page::Preferences
        | Page::Radios
        | Page::AutoReplies
        | Page::Notifications
        | Page::MapSettings
        | Page::Data => Page::More,
    }
}

/// The tab the page shown is in: the radio's own page, in More, as its
/// card there opens it, not in the nodes, which leave it out.
fn current_tab(live: Live) -> Page {
    let page = live.page.get();
    let own = live
        .status
        .with(|s| s.as_ref()?.local.as_ref().map(|l| l.num));
    if page == Page::Node && own.is_some() && live.node.get() == own {
        Page::More
    } else {
        tab_of(page)
    }
}

/// Whether a page is a tab's own, which has the radio in its heading, or one
/// within it, which has the way back.
pub fn is_tab(page: Page) -> bool {
    tab_of(page) == page
}

/// Where a page within a tab goes back to, on a phone; a node's page has its
/// own way back.
pub fn back_of(page: Page) -> Option<Page> {
    match page {
        Page::Chat | Page::Channels | Page::Search => Some(Page::Chats),
        Page::RadioSettings
        | Page::Preferences
        | Page::Radios
        | Page::AutoReplies
        | Page::Notifications
        | Page::MapSettings
        | Page::Data => Some(Page::More),
        _ => None,
    }
}

/// Where the page shown goes back to, on a phone: a conversation opened
/// from the search, to the search, to go on through what it found.
fn back_to(live: Live, page: Page) -> Option<Page> {
    if page == Page::Chat && live.came_from.get_untracked() == Page::Search {
        return Some(Page::Search);
    }
    back_of(page)
}

/// The bar of tabs at the foot.
#[component]
pub fn TabBar() -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let tab = move |page: Page, icon: &'static str| {
        let label = move || match page {
            Page::Map => t_string!(i18n, page_map),
            Page::Nodes => t_string!(i18n, nodes_title),
            Page::Chats => t_string!(i18n, page_chats),
            Page::Packets => t_string!(i18n, page_packets),
            _ => t_string!(i18n, page_more),
        };
        let on = move || current_tab(live) == page;
        view! {
            <button
                type="button"
                class:on=on
                aria-current=move || on().then_some("page")
                on:click=move |_| live.go(page)
            >
                <span class="tab-icon" inner_html=icon></span>
                <span class="label">{label}</span>
                {(page == Page::Chats).then_some(move || {
                    // All that was not read yet, in every conversation.
                    let unread: u32 = live.conversations.with(|c| {
                        c.iter().filter(|c| !c.muted).map(|c| c.unread).sum()
                    });
                    (unread > 0).then(|| view! { <span class="unread">{crate::app::unread_count(unread)}</span> })
                })}
            </button>
        }
    };
    view! {
        <nav class="tabbar" aria-label=move || t_string!(i18n, nav_menu)>
            {tab(Page::Map, MAP)}
            {tab(Page::Nodes, ANTENNA)}
            {tab(Page::Chats, MESSAGE)}
            {tab(Page::Packets, ACTIVITY)}
            {tab(Page::More, DOTS)}
        </nav>
    }
}

/// The selected radio, in a tab's heading: its button, its name and how it
/// is; touching it opens the sheet to switch it.
#[component]
pub fn RadioChip() -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    move || {
        live.selected_radio().map(|radio| {
            let link = radio.link;
            view! {
                <button
                    type="button"
                    class="radio-chip"
                    title=move || t_string!(i18n, nav_switch_radio)
                    on:click=move |_| live.radio_sheet.set(true)
                >
                    <span class="radio-face" class:colored=radio.badge.color.is_some() style=badge::style(&radio.badge)>
                        <Face name=radio.name.clone() badge=radio.badge.clone() short=radio.short_name.clone() />
                        <span class=format!("dot {}", live.link_class(link))></span>
                    </span>
                    <span class="name">{radio.name.clone()}</span>
                    <crate::app::RadioBattery />
                    <svg class="caret" viewBox="0 0 24 24" aria-hidden="true">
                        <path d="M6 9l6 6l6 -6"></path>
                    </svg>
                </button>
            }
        })
    }
}

/// The way back from a page within a tab, on a phone.
#[component]
pub fn PhoneBack() -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    // On a phone, to the tab's own page; on a wider screen, from a radio's
    // settings, which its sidebar has no place for, to the last page out of
    // them, where one came from. meshctl's own have theirs in the sidebar,
    // and nothing to go back to.
    let button = move |class: &'static str, to: Page| {
        view! {
            <button
                class=class
                title=move || t_string!(i18n, back)
                aria-label=move || t_string!(i18n, back)
                on:click=move |_| live.go_back_to(to)
            >
                <svg viewBox="0 0 24 24" aria-hidden="true">
                    <path d="M5 12h14M5 12l6 6M5 12l6 -6"></path>
                </svg>
            </button>
        }
    };
    move || {
        let page = live.page.get();
        back_to(live, page).map(|to| {
            let wide = (page == Page::RadioSettings)
                .then(|| button("icon-button wide-back", live.came_from.get()));
            view! {
                {button("icon-button phone-back", to)}
                {wide}
            }
        })
    }
}

/// The radios, to switch the selected one: a sheet from the foot.
#[component]
pub fn RadioSheet() -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let open = live.radio_sheet;
    let radios = move || {
        live.radios
            .get()
            .unwrap_or_default()
            .into_iter()
            .filter(|r| r.shown)
            .collect::<Vec<_>>()
    };
    let title = Signal::derive(move || t_string!(i18n, radios_title).to_owned());
    let foot = ViewFn::from(move || {
        view! {
            <button
                class="link"
                on:click=move |_| {
                    open.set(false);
                    live.radio_editing.set(Editing::Closed);
                    live.go(Page::Radios);
                }
            >
                {t!(i18n, nav_manage_radios)}
            </button>
        }
    });
    view! {
        <crate::node::Drawer open title foot>
            <ul class="radio-list">
                <For
                    each=radios
                    key=|radio| (radio.id, radio.name.clone(), radio.badge.clone(), radio.link)
                    let:radio
                >
                    {
                        let id = radio.id;
                        let link = Signal::derive(move || radio.link);
                        let selected = move || live.selected.get() == Some(id);
                        view! {
                            <li>
                                <button
                                    class:on=selected
                                    on:click=move |_| {
                                        live.select(id);
                                        open.set(false);
                                    }
                                >
                                    <span
                                        class="radio-face"
                                        class:colored=radio.badge.color.is_some()
                                        style=badge::style(&radio.badge)
                                    >
                                        <Face
                                            name=radio.name.clone()
                                            badge=radio.badge.clone()
                                            short=radio.short_name.clone()
                                        />
                                        <span class=move || format!("dot {}", live.link_class(link.get()))></span>
                                    </span>
                                    <span class="who">
                                        <b>{radio.name.clone()}</b>
                                        <span class="dim radio-facts">
                                            <LinkLabel link />
                                            <crate::app::RadioBattery radio=id />
                                        </span>
                                    </span>
                                    {move || {
                                        let unread = live.unread(id);
                                        (unread > 0).then(|| view! {
                                            <span class="unread">{crate::app::unread_count(unread)}</span>
                                        })
                                    }}
                                    <Show when=selected>
                                        <svg class="check" viewBox="0 0 24 24" aria-hidden="true">
                                            <path d="M5 12l5 5l10 -10"></path>
                                        </svg>
                                    </Show>
                                </button>
                            </li>
                        }
                    }
                </For>
            </ul>
        </crate::node::Drawer>
    }
}

/// The selected radio's conversations, in their sections, as a page.
#[component]
pub fn ChatsView() -> impl IntoView {
    view! {
        <div class="phone-list">
            <crate::search::PhoneSearchItem />
            <Conversations />
        </div>
    }
}

/// The rest: the radio's own node and its settings, the radios, and how the
/// interface looks.
#[component]
pub fn MoreView() -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let item = move |page: Page| {
        let label = move || match page {
            Page::RadioSettings => t!(i18n, nav_radio_settings).into_any(),
            Page::Radios => t!(i18n, radios_title).into_any(),
            Page::AutoReplies => t!(i18n, replies_title).into_any(),
            Page::Notifications => t!(i18n, notifications_title).into_any(),
            Page::MapSettings => t!(i18n, map_settings_title).into_any(),
            Page::Data => t!(i18n, data_title).into_any(),
            _ => t!(i18n, prefs_title).into_any(),
        };
        view! {
            <button
                class="item"
                on:click=move |_| {
                    if page == Page::Radios {
                        live.radio_editing.set(Editing::Closed);
                    }
                    if page == Page::AutoReplies {
                        live.reply_editing.set(crate::auto_replies::ReplyEditing::Closed);
                    }
                    live.go(page);
                }
            >
                <span class="label">{label}</span>
                <svg class="chevron" viewBox="0 0 24 24" aria-hidden="true">
                    <path d="M9 6l6 6l-6 6"></path>
                </svg>
            </button>
        }
    };
    view! {
        <div class="phone-list more">
            <Show when=move || live.selected.get().is_some()>
                <LocalFoot />
                {item(Page::RadioSettings)}
            </Show>
            <h2>"meshctl"</h2>
            {item(Page::Radios)}
            {item(Page::AutoReplies)}
            {item(Page::Notifications)}
            {item(Page::MapSettings)}
            {item(Page::Data)}
            {item(Page::Preferences)}
            <crate::about::AboutFoot />
        </div>
    }
}

/// What the system's back does, as the Android app asks: closes what is
/// over the page, a dialog, a sheet, a menu, the emojis; else, on a map
/// opened from a node's page, goes back to it; else lets go of the node
/// picked on the map, or its route; else goes back a page, as the
/// heading's arrow does, and from any tab to the map. False when there is
/// nowhere back to go: the app then leaves, if asked twice.
fn hardware_back(live: Live) -> bool {
    let document = document();
    let has = |selector: &str| document.query_selector(selector).ok().flatten().is_some();
    // Each of these closes on Escape.
    if has(".modal-back, .sheet-back, .drawer, .emoji-popover, .picker-menu") {
        let init = web_sys::KeyboardEventInit::new();
        init.set_key("Escape");
        if let Ok(escape) =
            web_sys::KeyboardEvent::new_with_keyboard_event_init_dict("keydown", &init)
        {
            let _ = window().dispatch_event(&escape);
        }
        return true;
    }
    // A menu, on a click anywhere else.
    if has("[role=menu]") {
        if let Some(body) = document.body() {
            body.click();
        }
        return true;
    }
    let page = live.page.get_untracked();
    // A node's settings' screen goes back to their menu.
    if page == Page::NodeSettings && live.node_screen.get_untracked().is_some() {
        live.close_node_screen();
        return true;
    }
    // From their menu, to the node's page, as the heading's arrow goes.
    if page == Page::NodeSettings {
        live.go(Page::Node);
        return true;
    }
    if page == Page::Map {
        if live.back_from_map() {
            return true;
        }
        if live.map_route.get_untracked().is_some() {
            live.map_route.set(None);
            return true;
        }
        if live.map_pick.get_untracked().is_some() {
            live.map_pick.set(None);
            return true;
        }
        return false;
    }
    if page == Page::Node {
        live.go_back();
        return true;
    }
    if narrow() {
        match back_to(live, page) {
            Some(to) => live.go_back_to(to),
            None => live.go(Page::Map),
        }
        return true;
    }
    // On a wider screen the phone's lists of chats and of settings are not
    // pages: a chat or a settings' page goes back to the page it was gone
    // to from, once, the next back to the map, not to and fro; any other
    // page to the map.
    let from = live.came_from.get_untracked();
    if back_of(page).is_some() && from != page && !matches!(from, Page::Chats | Page::More) {
        live.go_back_to(from);
        // Once: from there, back goes to the map, not here again.
        live.came_from.set(Page::Map);
    } else {
        live.go(Page::Map);
    }
    true
}

/// Whether the panel is laid out for a phone, as its styles are below
/// that width.
pub fn narrow() -> bool {
    window()
        .match_media("(max-width: 835px)")
        .ok()
        .flatten()
        .is_some_and(|query| query.matches())
}

/// What the panel's step in the browser's history says it is: the one the
/// browser's back leaves to the panel, over the page as it was opened.
const BACK_STEP: &str = "meshctl-back";

/// Whether a step of the browser's history is the panel's.
fn is_back_step(state: &wasm_bindgen::JsValue) -> bool {
    state.as_string().as_deref() == Some(BACK_STEP)
}

/// Lets the browser's back do what the system's does in the Android app,
/// [`hardware_back`]: a step of its own over the page in the browser's
/// history, put on the first click or key, which back takes, and is put
/// back each time back did something in the panel. With nothing to do, back goes on to where the browser was
/// before the panel, if anywhere: with nowhere, the step is put back, and
/// the panel stays. A reload, on the step, adds no other.
pub fn wire_history(live: Live) {
    use wasm_bindgen::JsValue;
    if window().history().is_err() {
        return;
    }
    let step = || JsValue::from_str(BACK_STEP);
    // Put on the first click or key, not as the page opens: a browser's
    // back passes over the steps of a page nobody has touched, Firefox over
    // any step not touched on, the page as opened among them. A reload, on
    // the step, has it already.
    let put = move |_: web_sys::Event| {
        let Ok(history) = window().history() else {
            return;
        };
        if !is_back_step(&history.state().unwrap_or(JsValue::NULL)) {
            let _ = history.push_state(&step(), "");
        }
    };
    let first_touch = Rc::new(Cell::new(true));
    for kind in ["pointerdown", "keydown"] {
        let first_touch = Rc::clone(&first_touch);
        // For as long as the page is; once it put the step, nothing.
        std::mem::forget(window_event_listener_untyped(kind, move |ev| {
            if first_touch.replace(false) {
                put(ev);
            }
        }));
    }
    let listener = window_event_listener_untyped("popstate", move |_| {
        let Ok(history) = window().history() else {
            return;
        };
        // Forward again onto the step: nothing to do.
        if is_back_step(&history.state().unwrap_or(JsValue::NULL)) {
            return;
        }
        // The page as opened, and the step ahead of it: nothing before.
        let first = history.length().unwrap_or(0) <= 2;
        if hardware_back(live) || first {
            let _ = history.push_state(&step(), "");
        } else {
            let _ = history.back();
        }
    });
    // For as long as the page is.
    std::mem::forget(listener);
}

/// Lets the Android app ask for [`hardware_back`], as
/// `window.meshctlBack()`.
pub fn wire_back(live: Live) {
    use wasm_bindgen::prelude::*;
    let back = Closure::<dyn Fn() -> bool>::new(move || hardware_back(live));
    let _ = js_sys::Reflect::set(&window(), &JsValue::from_str("meshctlBack"), back.as_ref());
    // For as long as the page is.
    back.forget();
}
