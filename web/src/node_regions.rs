// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! The regions of a MeshCore repeater, room or sensor, administered over
//! the mesh by its console: a tree under the wildcard, which it floods in,
//! its home and its default; edited here and sent all at once, the daemon
//! taking it there command by command, then saved.

use crate::app::Live;
use crate::daemon::{self, Failure};
use crate::i18n::{t, t_string, use_i18n};
use crate::sections::SaveBar;
use leptos::prelude::*;
use leptos::task::spawn_local;
use meshctl_api::{ErrorCode, NodeRegion, NodeRegions};

/// How a region is found: with no `#` before, as the firmware does.
fn bare(name: &str) -> &str {
    name.strip_prefix('#').unwrap_or(name)
}

/// Whether a name is one the firmware takes: up to 30 letters, digits,
/// `-`, `$` or a `#` before.
fn fine_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 30
        && name != "*"
        && name
            .bytes()
            .all(|c| c == b'-' || c == b'$' || c == b'#' || c.is_ascii_digit() || c >= b'A')
}

/// The regions in the order a tree shows them, each with how deep: under
/// the wildcard, 0.
fn in_order(regions: &NodeRegions) -> Vec<(NodeRegion, usize)> {
    fn under(
        all: &[NodeRegion],
        parent: Option<&str>,
        depth: usize,
        out: &mut Vec<(NodeRegion, usize)>,
    ) {
        for region in all {
            if region.parent.as_deref().map(bare) == parent && depth < 32 {
                out.push((region.clone(), depth));
                under(all, Some(bare(&region.name)), depth + 1, out);
            }
        }
    }
    let mut out = Vec::new();
    under(&regions.regions, None, 0, &mut out);
    out
}

/// Whether one is the other or under it.
fn within(regions: &NodeRegions, name: &str, above: &str) -> bool {
    let mut at = Some(bare(name).to_owned());
    let mut steps = 0;
    while let Some(here) = at {
        if here == bare(above) {
            return true;
        }
        steps += 1;
        if steps > 32 {
            return false;
        }
        at = regions
            .regions
            .iter()
            .find(|r| bare(&r.name) == here)
            .and_then(|r| r.parent.as_deref().map(|p| bare(p).to_owned()));
    }
    false
}

/// The icons of its actions and marks.
const PLUS: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/plus.svg");
const MOVE: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/arrow-right.svg");
const FLOOD: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/repeat.svg");
const HOME: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/home.svg");
const SEND: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/send.svg");
const TRASH: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/trash.svg");

/// What the actions' header has open under it, if anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tool {
    None,
    /// A name for a new region under the one picked.
    Add,
    /// Where to move the one picked.
    Move,
}

/// What a row's marks are called, as their titles.
#[derive(Debug, Clone)]
struct Marks {
    flood: String,
    no_flood: String,
    home: String,
    send: String,
}

/// A row's marks: whether it floods, whether it is home, whether its own
/// go in it.
fn marks(words: &Marks, flood: bool, home: bool, send: bool) -> AnyView {
    let flood_title = if flood {
        words.flood.clone()
    } else {
        words.no_flood.clone()
    };
    let (home_title, send_title) = (words.home.clone(), words.send.clone());
    view! {
        <span class="region-marks">
            <span class="icon" class:off=!flood title=flood_title inner_html=FLOOD></span>
            {home.then(|| view! { <span class="icon" title=home_title inner_html=HOME></span> })}
            {send.then(|| view! { <span class="icon" title=send_title inner_html=SEND></span> })}
        </span>
    }
    .into_any()
}

/// The regions under one, or under the wildcard, each a row to pick and
/// those under it below, as a tree.
fn branch(
    d: &NodeRegions,
    parent: Option<&str>,
    depth: usize,
    picked: RwSignal<Option<String>>,
    tool: RwSignal<Tool>,
    words: &Marks,
) -> Option<AnyView> {
    let here: Vec<NodeRegion> = d
        .regions
        .iter()
        .filter(|r| r.parent.as_deref().map(bare) == parent)
        .cloned()
        .collect();
    if here.is_empty() || depth > 32 {
        return None;
    }
    let rows = here
        .into_iter()
        .map(|region| {
            let name = region.name.clone();
            let home = d.home.as_deref().map(bare) == Some(bare(&name));
            let send = d.default.as_deref().map(bare) == Some(bare(&name));
            let under = branch(d, Some(bare(&name)), depth + 1, picked, tool, words);
            let is_picked = {
                let name = name.clone();
                move || picked.with(|p| p.as_deref() == Some(name.as_str()))
            };
            let pick = name.clone();
            view! {
                <li>
                    <button
                        type="button"
                        class="region-row"
                        class:picked=is_picked.clone()
                        aria-pressed=move || is_picked().to_string()
                        on:click=move |_| {
                            picked.set(Some(pick.clone()));
                            tool.set(Tool::None);
                        }
                    >
                        <span class="region-name">{name.clone()}</span>
                        {marks(words, region.flood, home, send)}
                    </button>
                    {under}
                </li>
            }
        })
        .collect_view();
    Some(view! { <ul class="region-branch">{rows}</ul> }.into_any())
}

/// The node's regions, as its admin edits them: a tree to pick one in, and
/// a header of what can be done to the one picked, the wildcard at first.
#[component]
pub fn NodeRegionsPanel() -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let node = crate::settings::node_of().unwrap_or_default();
    // What the node has, as last read, and what it is to have.
    let had = RwSignal::new(None::<NodeRegions>);
    let draft = RwSignal::new(NodeRegions::default());
    let problem = RwSignal::new(None::<Failure>);
    let busy = RwSignal::new(false);
    let saved = RwSignal::new(false);
    // The region picked, by its name; none, the wildcard.
    let picked = RwSignal::new(None::<String>);
    let tool = RwSignal::new(Tool::None);
    let new_name = RwSignal::new(String::new());

    let read = move || {
        let Some(radio) = live.selected.get_untracked() else {
            return;
        };
        had.set(None);
        problem.set(None);
        saved.set(false);
        spawn_local(async move {
            match daemon::node_regions(radio, node).await {
                Ok(regions) => {
                    let _ = draft.try_set(regions.clone());
                    let _ = had.try_set(Some(regions));
                }
                Err(failure) => _ = problem.try_set(Some(failure)),
            }
        });
    };
    read();
    // And again as the admin screen's own button asks.
    if let Some(crate::sections::FreshReads(ids)) = use_context() {
        Effect::new(move |_| {
            if ids.with(|ids| ids.contains(crate::sections::REGIONS)) {
                ids.update(|ids| _ = ids.remove(crate::sections::REGIONS));
                read();
            }
        });
    }
    // One picked that is no longer there leaves the wildcard picked.
    Effect::new(move |_| {
        let gone = picked
            .get()
            .is_some_and(|name| draft.with(|d| !d.regions.iter().any(|r| r.name == name)));
        if gone {
            picked.set(None);
        }
    });

    let dirty = Signal::derive(move || had.with(|h| h.as_ref().is_some_and(|h| *h != draft.get())));
    let save = move || {
        let Some(radio) = live.selected.get_untracked() else {
            return;
        };
        if !crate::settings::sure_meshcore(i18n, false) {
            return;
        }
        let wanted = draft.get_untracked();
        busy.set(true);
        problem.set(None);
        saved.set(false);
        spawn_local(async move {
            match daemon::change_node_regions(radio, node, &wanted).await {
                Ok(regions) => {
                    let _ = draft.try_set(regions.clone());
                    let _ = had.try_set(Some(regions));
                    let _ = saved.try_set(true);
                }
                Err(failure) => _ = problem.try_set(Some(failure)),
            }
            let _ = busy.try_set(false);
        });
    };
    let undo = move || {
        if let Some(had) = had.get_untracked() {
            draft.set(had);
        }
        tool.set(Tool::None);
        problem.set(None);
    };

    // What the one picked is.
    let is_region = move || picked.with(Option::is_some);
    let floods = move || {
        draft.with(|d| match picked.get() {
            None => d.wildcard_flood,
            Some(name) => d.regions.iter().any(|r| r.name == name && r.flood),
        })
    };
    let is_home = move || {
        draft.with(|d| match picked.get() {
            None => d.home.is_none(),
            Some(name) => d.home.as_deref().map(bare) == Some(bare(&name)),
        })
    };
    let is_default = move || {
        picked
            .get()
            .is_some_and(|name| draft.with(|d| d.default.as_deref().map(bare) == Some(bare(&name))))
    };

    // What can be done to it.
    let toggle_flood = move || {
        let on = !floods();
        draft.update(|d| match picked.get_untracked() {
            None => d.wildcard_flood = on,
            Some(name) => {
                if let Some(r) = d.regions.iter_mut().find(|r| r.name == name) {
                    r.flood = on;
                }
            }
        });
    };
    // Home taken from a region goes back to the wildcard.
    let toggle_home = move || {
        let home = if is_home() {
            None
        } else {
            picked.get_untracked()
        };
        draft.update(|d| d.home = home);
    };
    let toggle_default = move || {
        let default = if is_default() {
            None
        } else {
            picked.get_untracked()
        };
        draft.update(|d| d.default = default);
    };
    // One taken out leaves those under it where it was, and its parent
    // picked.
    let remove = move || {
        let Some(name) = picked.get_untracked() else {
            return;
        };
        let mut above = None;
        draft.update(|d| {
            let Some(at) = d.regions.iter().position(|r| r.name == name) else {
                return;
            };
            let gone = d.regions.remove(at);
            for r in &mut d.regions {
                if r.parent.as_deref().map(bare) == Some(bare(&gone.name)) {
                    r.parent.clone_from(&gone.parent);
                }
            }
            if d.home.as_deref().map(bare) == Some(bare(&gone.name)) {
                d.home = None;
            }
            if d.default.as_deref().map(bare) == Some(bare(&gone.name)) {
                d.default = None;
            }
            above = gone.parent.as_deref().and_then(|p| {
                d.regions
                    .iter()
                    .find(|r| bare(&r.name) == bare(p))
                    .map(|r| r.name.clone())
            });
        });
        picked.set(above);
        tool.set(Tool::None);
    };
    let move_to = move |parent: Option<String>| {
        let Some(name) = picked.get_untracked() else {
            return;
        };
        draft.update(|d| {
            if let Some(r) = d.regions.iter_mut().find(|r| r.name == name) {
                r.parent = parent;
            }
        });
        tool.set(Tool::None);
    };
    let taken =
        move |name: &str| draft.with(|d| d.regions.iter().any(|r| bare(&r.name) == bare(name)));
    let add = move || {
        let name = new_name.get_untracked().trim().to_owned();
        if !fine_name(&name) || taken(&name) {
            return;
        }
        let parent = picked.get_untracked();
        draft.update(|d| {
            d.regions.push(NodeRegion {
                name: name.clone(),
                parent,
                flood: true,
            });
        });
        new_name.set(String::new());
        picked.set(Some(name));
        tool.set(Tool::None);
    };
    let name_problem = move || {
        let name = new_name.get();
        let name = name.trim();
        if name.is_empty() {
            None
        } else if !fine_name(name) {
            Some(t_string!(i18n, regions_bad_name).to_owned())
        } else if taken(name) {
            Some(t_string!(i18n, regions_taken).to_owned())
        } else {
            None
        }
    };
    let picked_name = move || {
        picked
            .get()
            .unwrap_or_else(|| t_string!(i18n, regions_wildcard_hint).to_owned())
    };

    // A button of the header: an icon, its words under, pressed when it
    // says so.
    let tool_button = move |icon: &'static str,
                            label: AnyView,
                            pressed: Option<Signal<bool>>,
                            enabled: Signal<bool>,
                            danger: bool,
                            click: Callback<()>| {
        view! {
            <button
                type="button"
                class="region-tool"
                class:danger=danger
                class:on=move || pressed.is_some_and(|p| p.get())
                aria-pressed=move || pressed.map(|p| p.get().to_string())
                disabled=move || !enabled.get()
                on:click=move |_| click.run(())
            >
                <span class="icon" inner_html=icon></span>
                <span>{label}</span>
            </button>
        }
    };
    let header = move || {
        view! {
            <div class="region-tools">
                {tool_button(
                    PLUS,
                    t!(i18n, regions_sub).into_any(),
                    Some(Signal::derive(move || tool.get() == Tool::Add)),
                    Signal::derive(|| true),
                    false,
                    Callback::new(move |()| {
                        tool.update(|t| *t = if *t == Tool::Add { Tool::None } else { Tool::Add });
                    }),
                )}
                {tool_button(
                    MOVE,
                    t!(i18n, regions_move).into_any(),
                    Some(Signal::derive(move || tool.get() == Tool::Move)),
                    Signal::derive(is_region),
                    false,
                    Callback::new(move |()| {
                        tool.update(|t| *t = if *t == Tool::Move { Tool::None } else { Tool::Move });
                    }),
                )}
                {tool_button(
                    FLOOD,
                    t!(i18n, regions_flood).into_any(),
                    Some(Signal::derive(floods)),
                    Signal::derive(|| true),
                    false,
                    Callback::new(move |()| toggle_flood()),
                )}
                {tool_button(
                    HOME,
                    t!(i18n, regions_home).into_any(),
                    Some(Signal::derive(is_home)),
                    // The wildcard is home when no region is: taken from
                    // it by making one home.
                    Signal::derive(move || is_region() || !is_home()),
                    false,
                    Callback::new(move |()| toggle_home()),
                )}
                {tool_button(
                    SEND,
                    t!(i18n, regions_send).into_any(),
                    Some(Signal::derive(is_default)),
                    Signal::derive(is_region),
                    false,
                    Callback::new(move |()| toggle_default()),
                )}
                {tool_button(
                    TRASH,
                    t!(i18n, acl_remove).into_any(),
                    None,
                    Signal::derive(is_region),
                    true,
                    Callback::new(move |()| remove()),
                )}
            </div>
        }
    };

    // What the header has open under it.
    let tool_row = move || {
        match tool.get() {
        Tool::None => None,
        Tool::Add => Some(
            view! {
                <form
                    class="region-tool-row"
                    on:submit=move |ev| {
                        ev.prevent_default();
                        add();
                    }
                >
                    <span class="dim">
                        {move || t_string!(i18n, regions_add_under).replace("{r}", &picked_name())}
                    </span>
                    <div class="remote-link">
                        <input
                            type="text"
                            maxlength="30"
                            autocapitalize="off"
                            placeholder=move || t_string!(i18n, regions_add_name)
                            prop:value=move || new_name.get()
                            on:input=move |ev| new_name.set(event_target_value(&ev))
                        />
                        <button
                            type="submit"
                            disabled=move || {
                                let name = new_name.get();
                                name.trim().is_empty() || name_problem().is_some()
                            }
                        >
                            {t!(i18n, acl_add)}
                        </button>
                        <button type="button" on:click=move |_| tool.set(Tool::None)>
                            {t!(i18n, regions_cancel)}
                        </button>
                    </div>
                    {move || name_problem().map(|why| view! { <p class="remote-outcome bad">{why}</p> })}
                </form>
            }
            .into_any(),
        ),
        Tool::Move => {
            let name = picked.get_untracked()?;
            let current = draft.with_untracked(|d| {
                d.regions
                    .iter()
                    .find(|r| r.name == name)
                    .and_then(|r| r.parent.clone())
            });
            // The wildcard, or any not under it.
            let options = draft.with_untracked(|d| {
                let mut options = vec![view! {
                    <option value="" selected=current.is_none()>{t!(i18n, regions_wildcard)}</option>
                }
                .into_any()];
                for (region, depth) in in_order(d) {
                    if within(d, &region.name, &name) {
                        continue;
                    }
                    let selected = current.as_deref().map(bare) == Some(bare(&region.name));
                    let shown = format!("{}{}", "\u{a0}\u{a0}".repeat(depth + 1), region.name);
                    options.push(
                        view! { <option value=region.name.clone() selected=selected>{shown}</option> }
                            .into_any(),
                    );
                }
                options
            });
            Some(
                view! {
                    <div class="region-tool-row">
                        <span class="dim">
                            {move || t_string!(i18n, regions_move_under).replace("{r}", &picked_name())}
                        </span>
                        <div class="remote-link">
                            <select on:change=move |ev| {
                                let parent = event_target_value(&ev);
                                move_to(Some(parent).filter(|p| !p.is_empty()));
                            }>{options}</select>
                            <button type="button" on:click=move |_| tool.set(Tool::None)>
                                {t!(i18n, regions_cancel)}
                            </button>
                        </div>
                    </div>
                }
                .into_any(),
            )
        }
    }
    };

    let tree = move || {
        let d = draft.get();
        let words = Marks {
            flood: t_string!(i18n, regions_flood).to_owned(),
            no_flood: t_string!(i18n, regions_no_flood).to_owned(),
            home: t_string!(i18n, regions_home).to_owned(),
            send: t_string!(i18n, regions_summary_send).to_owned(),
        };
        let wildcard_picked = move || picked.with(Option::is_none);
        view! {
            <ul class="region-tree">
                <li>
                    <button
                        type="button"
                        class="region-row"
                        class:picked=wildcard_picked
                        aria-pressed=move || wildcard_picked().to_string()
                        on:click=move |_| {
                            picked.set(None);
                            tool.set(Tool::None);
                        }
                    >
                        <span class="region-name">"*"</span>
                        <span class="dim region-hint">{t!(i18n, regions_wildcard_hint)}</span>
                        {marks(&words, d.wildcard_flood, d.home.is_none(), false)}
                    </button>
                    {branch(&d, None, 0, picked, tool, &words)}
                </li>
            </ul>
        }
    };

    let summary = move || {
        let (home, default) = draft.with(|d| (d.home.clone(), d.default.clone()));
        view! {
            <p class="regions-summary">
                <span>
                    {t!(i18n, regions_summary_home)} ": "
                    <strong>{home.unwrap_or_else(|| "*".to_owned())}</strong>
                </span>
                <span>
                    {t!(i18n, regions_summary_send)} ": "
                    <strong>
                        {default.unwrap_or_else(|| t_string!(i18n, regions_no_default).to_owned())}
                    </strong>
                </span>
            </p>
        }
    };

    view! {
        <div class="section-head">
            <h2>{move || crate::names::section(i18n.get_locale(), "regions")}</h2>
        </div>
        <div class="remote-nodes">
            <p class="dim remote-intro">{t!(i18n, regions_intro)}</p>
            {move || {
                problem.get().map(|failure| {
                    let text = match failure {
                        Failure::Rejected(ErrorCode::InvalidSettings) => {
                            t_string!(i18n, regions_invalid).to_owned()
                        }
                        failure => crate::node_admin::failed(i18n, &failure),
                    };
                    view! { <p class="remote-outcome bad">{text}</p> }
                })
            }}
            {move || {
                if had.with(Option::is_none) {
                    return problem
                        .with(Option::is_none)
                        .then(|| view! { <p class="dim">{t!(i18n, regions_reading)}</p> }.into_any());
                }
                Some(
                    view! {
                        {summary}
                        <div class="region-editor">
                            <div class="region-head">
                                {header}
                                {tool_row}
                            </div>
                            {tree}
                        </div>
                        <p class="dim remote-intro">{t!(i18n, regions_default_hint)}</p>
                        {move || saved.get().then(|| view! {
                            <p class="remote-outcome good">{t!(i18n, regions_saved)}</p>
                        })}
                        <SaveBar dirty busy=Signal::derive(move || busy.get()) save undo />
                    }
                    .into_any(),
                )
            }}
        </div>
    }
}
