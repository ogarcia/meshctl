// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! Searching the selected radio's messages: a page of its own, gone to from
//! the radio's pages in the sidebar, from the top of the chats on a phone,
//! or with `/`. What was looked for, and what was found, stay while other
//! pages are gone to, to go on through them; another radio, looked for
//! anew.

use crate::app::{Live, Page};
use crate::chat::{author_of, clock, day_name, day_of, node_name, shown, title};
use crate::daemon;
use crate::i18n::{t, t_string, use_i18n};

use leptos::html;
use leptos::prelude::*;
use leptos::task::spawn_local;
use meshctl_api::{MessageHit, Peer, RadioId, SearchOrder};
use std::time::Duration;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;

pub const SEARCH: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/search.svg");
const PLUS: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/plus.svg");
const X: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/x.svg");
const SORT: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/arrows-sort.svg");
const CHEVRON: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/chevron-down.svg");
const CHECK: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/check.svg");

/// How long writing pauses before what is written is looked for.
const PAUSE: Duration = Duration::from_millis(300);

/// How near its end more messages found are read.
const NEAR_END: i32 = 600;

/// The search field's class, to put the cursor in it.
const FIELD: &str = "message-search";

/// A search of the selected radio's messages, and what it found.
#[derive(Debug, Clone, Copy)]
pub struct Searching {
    /// The radio searched.
    radio: RwSignal<Option<RadioId>>,
    /// What is written in the field.
    text: RwSignal<String>,
    /// Only in these conversations; in any, if none.
    peers: RwSignal<Vec<Peer>>,
    /// Only by this node.
    author: RwSignal<Option<u32>>,
    order: RwSignal<SearchOrder>,
    hits: RwSignal<Vec<MessageHit>>,
    /// The words the messages found have; none before looking.
    searched: RwSignal<Option<String>>,
    /// Whether there are no more to read.
    end: RwSignal<bool>,
    busy: RwSignal<bool>,
    /// The search under way: one sent before another is let go.
    turn: StoredValue<u32>,
    /// The pause in writing waited for.
    typing: StoredValue<u32>,
}

impl Searching {
    pub fn new() -> Self {
        Self {
            radio: RwSignal::new(None),
            text: RwSignal::new(String::new()),
            peers: RwSignal::new(Vec::new()),
            author: RwSignal::new(None),
            order: RwSignal::new(SearchOrder::Recent),
            hits: RwSignal::new(Vec::new()),
            searched: RwSignal::new(None),
            end: RwSignal::new(false),
            busy: RwSignal::new(false),
            turn: StoredValue::new(0),
            typing: StoredValue::new(0),
        }
    }

    /// Looks for what is written, from the start.
    fn run(self) {
        let turn = self.turn.get_value().wrapping_add(1);
        self.turn.set_value(turn);
        let text = self.text.with_untracked(|t| t.trim().to_owned());
        let Some(radio) = self.radio.get_untracked() else {
            return;
        };
        if text.is_empty() {
            self.hits.set(Vec::new());
            self.searched.set(None);
            self.end.set(false);
            self.busy.set(false);
            return;
        }
        self.busy.set(true);
        spawn_local(async move {
            let found = self.page(radio, &text, None, 0).await;
            if self.turn.get_value() != turn {
                return;
            }
            self.busy.set(false);
            if let Ok(hits) = found {
                self.end.set(hits.len() < daemon::SEARCH_PAGE);
                self.hits.set(hits);
                self.searched.set(Some(text));
            }
        });
    }

    /// A page of what is found, as the filters and the order are now.
    async fn page(
        self,
        radio: RadioId,
        text: &str,
        before: Option<meshctl_api::MessageId>,
        offset: usize,
    ) -> Result<Vec<MessageHit>, daemon::Failure> {
        let peers = self.peers.get_untracked();
        daemon::search_messages(
            radio,
            text,
            &peers,
            self.author.get_untracked(),
            self.order.get_untracked(),
            before,
            offset,
        )
        .await
    }

    /// Looks for what is written once writing pauses.
    fn soon(self) {
        let typing = self.typing.get_value().wrapping_add(1);
        self.typing.set_value(typing);
        set_timeout(
            move || {
                if self.typing.get_value() == typing {
                    self.run();
                }
            },
            PAUSE,
        );
    }

    /// The next page of what was found: older ones, the newest first; the
    /// next ones, the most relevant first.
    fn more(self) {
        if self.busy.get_untracked() || self.end.get_untracked() {
            return;
        }
        let (Some(radio), Some(text), Some(last)) = (
            self.radio.get_untracked(),
            self.searched.get_untracked(),
            self.hits
                .with_untracked(|hits| hits.last().map(|h| h.message.id)),
        ) else {
            return;
        };
        let (before, offset) = match self.order.get_untracked() {
            SearchOrder::Recent => (Some(last), 0),
            SearchOrder::Relevance => (None, self.hits.with_untracked(Vec::len)),
        };
        let turn = self.turn.get_value();
        self.busy.set(true);
        spawn_local(async move {
            let found = self.page(radio, &text, before, offset).await;
            if self.turn.get_value() != turn {
                return;
            }
            self.busy.set(false);
            if let Ok(page) = found {
                self.end.set(page.len() < daemon::SEARCH_PAGE);
                self.hits.update(|hits| hits.extend(page));
            }
        });
    }

    /// Searches the radio selected: another, with no filters, as its
    /// conversations are others.
    fn follow(self, radio: Option<RadioId>) {
        if self.radio.get_untracked() == radio {
            return;
        }
        self.radio.set(radio);
        self.peers.set(Vec::new());
        self.author.set(None);
        self.run();
    }

    /// Looks in a conversation too, or no longer.
    fn toggle(self, peer: Peer) {
        self.peers.update(|peers| {
            if let Some(at) = peers.iter().position(|p| *p == peer) {
                peers.remove(at);
            } else {
                peers.push(peer);
            }
        });
        self.run();
    }
}

/// Goes to the search, as it was left, with the cursor in its field.
pub fn open(live: Live) {
    if live.page.get_untracked() != Page::Search {
        live.go_back_to(Page::Search);
    }
    request_animation_frame(|| {
        let field = document()
            .query_selector(&format!("input.{FIELD}"))
            .ok()
            .flatten()
            .and_then(|f| f.dyn_into::<web_sys::HtmlElement>().ok());
        if let Some(field) = field {
            let _ = field.focus();
        }
    });
}

/// `/` goes to the search, from anywhere but where something is written.
pub fn wire_key(live: Live) {
    let listener = window_event_listener(leptos::ev::keydown, move |ev| {
        if ev.key() != "/" || ev.ctrl_key() || ev.meta_key() || ev.alt_key() {
            return;
        }
        if live.selected.get_untracked().is_none() || writing(ev.target()) {
            return;
        }
        ev.prevent_default();
        open(live);
    });
    on_cleanup(move || listener.remove());
}

/// Whether an event goes to where something is written.
fn writing(target: Option<web_sys::EventTarget>) -> bool {
    let Some(element) = target.and_then(|t| t.dyn_into::<web_sys::HtmlElement>().ok()) else {
        return false;
    };
    element.is_content_editable()
        || matches!(element.tag_name().as_str(), "INPUT" | "TEXTAREA" | "SELECT")
}

/// The search's way in, among the radio's pages in the sidebar: a page as
/// they are, with no icon, as they have none.
#[component]
pub fn SearchItem() -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    view! {
        <button
            class="item"
            class:active=move || live.page.get() == Page::Search
            aria-keyshortcuts="/"
            on:click=move |_| open(live)
        >
            <span class="label">{t!(i18n, search_title)}</span>
        </button>
    }
}

/// The search's way in on a phone, over the chats: as a field to search
/// in, the magnifier first.
#[component]
pub fn PhoneSearchItem() -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    view! {
        <button class="item search-item" on:click=move |_| open(live)>
            <span class="search-icon" inner_html=SEARCH></span>
            <span class="label">{t!(i18n, search_title)}</span>
        </button>
    }
}

/// The page's scroller, which the list scrolls in.
fn scroller() -> Option<web_sys::Element> {
    document().query_selector("main").ok().flatten()
}

/// The search: its field and filters, and what it found.
#[component]
pub fn SearchView() -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let search = live.search;
    Effect::new(move |_| search.follow(live.selected.get()));

    // The cursor in the field as the page opens.
    let field = NodeRef::<html::Input>::new();
    Effect::new(move |_| {
        if let Some(field) = field.get() {
            let _ = field.focus();
        }
    });

    // More as the end comes near, and short of filling the page.
    let on_scroll = move || {
        let Some(main) = scroller() else { return };
        if main.scroll_height() - main.scroll_top() - main.client_height() < NEAR_END {
            search.more();
        }
    };
    let listener = StoredValue::new_local(None::<(web_sys::Element, Closure<dyn FnMut()>)>);
    if let Some(main) = scroller() {
        let call = Closure::<dyn FnMut()>::new(on_scroll);
        if main
            .add_event_listener_with_callback("scroll", call.as_ref().unchecked_ref())
            .is_ok()
        {
            listener.set_value(Some((main, call)));
        }
    }
    on_cleanup(move || {
        listener.update_value(|l| {
            if let Some((main, call)) = l.take() {
                let _ = main
                    .remove_event_listener_with_callback("scroll", call.as_ref().unchecked_ref());
            }
        });
    });
    Effect::new(move |_| {
        search.hits.with(Vec::len);
        search.end.track();
        request_animation_frame(on_scroll);
    });

    let words = Memo::new(move |_| {
        search
            .searched
            .get()
            .map(|text| {
                text.split_whitespace()
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
    });

    view! {
        <div class="message-search-page">
            <div class="search-tools">
                <input
                    type="search"
                    class=FIELD
                    node_ref=field
                    placeholder=move || t_string!(i18n, search_placeholder)
                    aria-label=move || t_string!(i18n, search_title)
                    prop:value=move || search.text.get()
                    on:input=move |ev| {
                        search.text.set(event_target_value(&ev));
                        search.soon();
                    }
                    on:keydown=move |ev| {
                        if ev.key() == "Enter" {
                            search.run();
                        }
                    }
                />
                <Filters />
            </div>
            {move || {
                if search.searched.with(Option::is_none) {
                    return view! {
                        <crate::empty::EmptyState
                            icon=SEARCH
                            title=t!(i18n, search_title).into_any()
                            text=t!(i18n, search_hint).into_any()
                        />
                    }
                    .into_any();
                }
                if search.hits.with(Vec::is_empty) {
                    let text = search.searched.get().unwrap_or_default();
                    return view! {
                        <crate::empty::EmptyState
                            icon=SEARCH
                            title=t!(i18n, search_none, text = text).into_any()
                            text=t!(i18n, search_none_hint).into_any()
                        />
                    }
                    .into_any();
                }
                view! {
                    <ol class="search-hits">
                        <For
                            each=move || search.hits.get()
                            key=|hit| hit.message.id
                            let:hit
                        >
                            <Hit hit words=words />
                        </For>
                    </ol>
                    <Show when=move || search.end.get()>
                        <p class="dim end">{t!(i18n, packets_end)}</p>
                    </Show>
                }
                .into_any()
            }}
        </div>
    }
}

/// Where to look, and whose, in chips: all the conversations, or those
/// picked, each to be let go; the author, if one was picked by their name;
/// more conversations to pick, from a menu. The order, aside.
#[component]
fn Filters() -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let search = live.search;

    let all = move |_| {
        search.peers.set(Vec::new());
        search.run();
    };

    view! {
        <div class="search-filters">
            <div class="chips" role="group" aria-label=move || t_string!(i18n, search_where)>
                <button
                    type="button"
                    class="chip"
                    class:on=move || search.peers.with(Vec::is_empty)
                    aria-pressed=move || search.peers.with(Vec::is_empty).to_string()
                    on:click=all
                >
                    {t!(i18n, search_everywhere)}
                </button>
                <For each=move || search.peers.get() key=|peer| *peer let:peer>
                    <span class="chip on">
                        <span class="chip-label">{move || title(live, peer)}</span>
                        <button
                            type="button"
                            class="chip-off"
                            aria-label=move || t_string!(i18n, search_remove)
                            inner_html=X
                            on:click=move |_| search.toggle(peer)
                        ></button>
                    </span>
                </For>
                {move || {
                    search.author.get().map(|author| {
                        view! {
                            <span class="chip on author">
                                <span class="chip-label">
                                    {move || t!(i18n, search_by, name = node_name(live, author))}
                                </span>
                                <button
                                    type="button"
                                    class="chip-off"
                                    aria-label=move || t_string!(i18n, search_remove)
                                    inner_html=X
                                    on:click=move |_| {
                                        search.author.set(None);
                                        search.run();
                                    }
                                ></button>
                            </span>
                        }
                    })
                }}
                <PeerPicker />
            </div>
            <OrderPicker />
        </div>
    }
}

/// Whether a menu over the page is open: a click off it, or Escape, close
/// it.
fn menu_open(wrapper: NodeRef<html::Div>) -> RwSignal<bool> {
    let open = RwSignal::new(false);
    let clicking = window_event_listener(leptos::ev::click, move |ev| {
        let inside = wrapper.get_untracked().is_some_and(|w| {
            ev.target()
                .and_then(|t| t.dyn_into::<web_sys::Node>().ok())
                .is_some_and(|t| w.contains(Some(&t)))
        });
        if !inside {
            open.set(false);
        }
    });
    let escaping = window_event_listener(leptos::ev::keydown, move |ev| {
        if ev.key() == "Escape" && open.get_untracked() {
            open.set(false);
        }
    });
    on_cleanup(move || {
        clicking.remove();
        escaping.remove();
    });
    open
}

/// The order of what is found, as a chip saying it: the newest first or
/// the most relevant, the other a click away in its menu.
#[component]
fn OrderPicker() -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let search = live.search;
    let wrapper = NodeRef::<html::Div>::new();
    let open = menu_open(wrapper);
    let label = move |order: SearchOrder| match order {
        SearchOrder::Recent => t_string!(i18n, search_recent),
        SearchOrder::Relevance => t_string!(i18n, search_relevance),
    };
    let option = move |order: SearchOrder| {
        let on = move || search.order.get() == order;
        view! {
            <button
                type="button"
                class="order-pick"
                role="menuitemradio"
                aria-checked=move || on().to_string()
                on:click=move |_| {
                    open.set(false);
                    if search.order.get_untracked() != order {
                        search.order.set(order);
                        search.run();
                    }
                }
            >
                <span class="order-check" class:on=on inner_html=CHECK></span>
                {move || label(order)}
            </button>
        }
    };
    view! {
        <div class="picker order-picker" node_ref=wrapper>
            <button
                type="button"
                class="chip"
                title=move || t_string!(i18n, search_order)
                aria-haspopup="menu"
                aria-expanded=move || open.get().to_string()
                on:click=move |_| open.update(|o| *o = !*o)
            >
                <span class="chip-icon" inner_html=SORT></span>
                {move || label(search.order.get())}
                <span class="chip-icon" inner_html=CHEVRON></span>
            </button>
            <Show when=move || open.get()>
                <div class="picker-menu" role="menu">
                    {option(SearchOrder::Recent)}
                    {option(SearchOrder::Relevance)}
                </div>
            </Show>
        </div>
    }
}

/// The radio's conversations to look in, each with a box to tick: its
/// channels, its rooms, the nodes it exchanged messages with. A click off
/// it, or Escape, close it.
#[component]
fn PeerPicker() -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let search = live.search;
    let wrapper = NodeRef::<html::Div>::new();
    let open = menu_open(wrapper);

    let channels = move || {
        live.channels.with(|channels| {
            channels
                .iter()
                .filter(|c| c.role != "DISABLED")
                .map(|c| Peer::Channel { channel: c.index })
                .collect::<Vec<_>>()
        })
    };
    // Those with something said, as nothing else can be found in them.
    let nodes = move |rooms: bool| {
        live.conversations.with(|conversations| {
            conversations
                .iter()
                .map(|c| c.peer)
                .filter(|peer| matches!(peer, Peer::Node { node } if live.is_room(*node) == rooms))
                .collect::<Vec<_>>()
        })
    };
    let group = move |heading: String, peers: Vec<Peer>| {
        (!peers.is_empty()).then(|| {
            view! {
                <h3>{heading}</h3>
                {peers
                    .into_iter()
                    .map(|peer| {
                        let on = move || search.peers.with(|p| p.contains(&peer));
                        view! {
                            <label class="peer-pick">
                                <input
                                    type="checkbox"
                                    prop:checked=on
                                    on:change=move |_| search.toggle(peer)
                                />
                                <span>{move || title(live, peer)}</span>
                            </label>
                        }
                    })
                    .collect_view()}
            }
        })
    };

    view! {
        <div class="picker peer-picker" node_ref=wrapper>
            <button
                type="button"
                class="chip add"
                aria-expanded=move || open.get().to_string()
                on:click=move |_| open.update(|o| *o = !*o)
            >
                <span class="chip-icon" inner_html=PLUS></span>
                {t!(i18n, search_add)}
            </button>
            <Show when=move || open.get()>
                <div class="picker-menu">
                    {move || group(t_string!(i18n, nav_channels).to_owned(), channels())}
                    {move || group(t_string!(i18n, nav_rooms).to_owned(), nodes(true))}
                    {move || group(t_string!(i18n, nav_directs).to_owned(), nodes(false))}
                </div>
            </Show>
        </div>
    }
}

/// A message found: where and who, when, and its text with what was looked
/// for marked. Its conversation, at it, a click away; its author's, a click
/// on their name, to look only among theirs.
#[component]
fn Hit(hit: MessageHit, words: Memo<Vec<String>>) -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let search = live.search;
    let MessageHit { peer, message } = hit;
    let at = message.at;
    let who = author_of(live, &message);
    // Known by its node, not only by the name it gives.
    let author = Some(message.author.unwrap_or(message.from)).filter(|&num| num != 0);
    let text = shown(&message.text);
    let open = move || live.open_chat(peer);
    let by_author = move |ev: leptos::ev::MouseEvent| {
        ev.stop_propagation();
        if let Some(author) = author {
            search.author.set(Some(author));
            search.run();
        }
    };
    view! {
        <li
            class="search-hit"
            role="button"
            tabindex="0"
            on:click=move |_| open()
            on:keydown=move |ev| {
                if ev.key() == "Enter" {
                    open();
                }
            }
        >
            <div class="hit-head">
                <span class="hit-where">{move || title(live, peer)}</span>
                {match author {
                    Some(_) => view! {
                        <button
                            type="button"
                            class="hit-who"
                            title=move || t_string!(i18n, search_by_author)
                            on:click=by_author
                        >
                            {who}
                        </button>
                    }
                    .into_any(),
                    None => view! { <span class="hit-who">{who}</span> }.into_any(),
                }}
                <span class="hit-when dim">
                    {move || format!("{} {}", day_name(i18n, day_of(at), live.now.get()), clock(at))}
                </span>
            </div>
            <p class="hit-text">
                {move || {
                    words.with(|words| marked(&text, words))
                        .into_iter()
                        .map(|(found, piece)| {
                            if found {
                                view! { <mark>{piece}</mark> }.into_any()
                            } else {
                                piece.into_any()
                            }
                        })
                        .collect_view()
                }}
            </p>
        </li>
    }
}

/// A text in pieces, each with whether it is one of the words looked for,
/// found as the daemon finds them: minding neither case nor accents.
pub fn marked(text: &str, words: &[String]) -> Vec<(bool, String)> {
    let chars: Vec<char> = text.chars().collect();
    let folded: Vec<char> = chars.iter().copied().map(fold).collect();
    let mut found = vec![false; chars.len()];
    for word in words {
        let word: Vec<char> = word.chars().map(fold).collect();
        if word.is_empty() || word.len() > folded.len() {
            continue;
        }
        for start in 0..=folded.len() - word.len() {
            if folded[start..start + word.len()] == word[..] {
                found[start..start + word.len()].fill(true);
            }
        }
    }
    let mut pieces: Vec<(bool, String)> = Vec::new();
    for (c, found) in chars.into_iter().zip(found) {
        match pieces.last_mut() {
            Some((was, piece)) if *was == found => piece.push(c),
            _ => pieces.push((found, c.to_string())),
        }
    }
    pieces
}

/// A letter as searching takes it: in lower case, and without its accent,
/// as SQLite's index takes the Latin ones.
fn fold(c: char) -> char {
    let c = c.to_lowercase().next().unwrap_or(c);
    match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => 'a',
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => 'c',
        'ď' => 'd',
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => 'e',
        'ĝ' | 'ğ' | 'ġ' | 'ģ' => 'g',
        'ĥ' => 'h',
        'ì' | 'í' | 'î' | 'ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' => 'i',
        'ĵ' => 'j',
        'ķ' => 'k',
        'ĺ' | 'ļ' | 'ľ' => 'l',
        'ñ' | 'ń' | 'ņ' | 'ň' => 'n',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ō' | 'ŏ' | 'ő' => 'o',
        'ŕ' | 'ŗ' | 'ř' => 'r',
        'ś' | 'ŝ' | 'ş' | 'š' => 's',
        'ţ' | 'ť' => 't',
        'ù' | 'ú' | 'û' | 'ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => 'u',
        'ŵ' => 'w',
        'ý' | 'ÿ' | 'ŷ' => 'y',
        'ź' | 'ż' | 'ž' => 'z',
        c => c,
    }
}

#[cfg(test)]
mod tests {
    use super::marked;

    fn words(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| (*w).to_owned()).collect()
    }

    #[test]
    fn what_was_looked_for_is_marked_minding_neither_case_nor_accents() {
        assert_eq!(
            marked("Mañana subo al Monte", &words(&["manana", "MONTE"])),
            [
                (true, "Mañana".to_owned()),
                (false, " subo al ".to_owned()),
                (true, "Monte".to_owned()),
            ]
        );
        assert_eq!(
            marked("canción", &words(&["CIÓN"])),
            [(false, "can".to_owned()), (true, "ción".to_owned())]
        );
        assert_eq!(
            marked("abc", &words(&["abcd"])),
            [(false, "abc".to_owned())]
        );
        assert_eq!(marked("", &words(&["a"])), []);
    }
}
