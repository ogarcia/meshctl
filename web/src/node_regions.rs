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
const PENCIL: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/pencil.svg");
const MOVE: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/arrow-right.svg");
const LOCK: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/lock.svg");
const LOCK_OPEN: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/lock-open.svg");
const TRASH: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/trash.svg");

/// The dialog the header has open, if any.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tool {
    None,
    /// A name for a new region under the one picked.
    Add,
    /// Another name for the one picked.
    Rename,
    /// Where to move the one picked.
    Move,
}

/// What a row edits: the one picked, the dialog open, and the regions.
#[derive(Clone, Copy)]
struct Editing {
    picked: RwSignal<Option<String>>,
    tool: RwSignal<Tool>,
}

/// The words a row needs, said once for every row.
#[derive(Debug, Clone)]
struct Words {
    home: String,
    default: String,
    closed: String,
}

/// A row of the tree: a region to pick, with what it is. The wildcard's,
/// none.
fn region_row(
    name: Option<String>,
    shown: AnyView,
    marks: (bool, bool, bool),
    editing: Editing,
    words: &Words,
) -> AnyView {
    let (home, default, closed) = marks;
    let Editing { picked, tool } = editing;
    let is_picked = {
        let name = name.clone();
        move || picked.with(|p| *p == name)
    };
    let row_picked = is_picked.clone();
    let home_tag = words.home.clone();
    let default_tag = words.default.clone();
    let closed_tag = words.closed.clone();
    view! {
        <button
            type="button"
            class="region-row"
            class:picked=row_picked
            aria-pressed=move || is_picked().to_string()
            on:click=move |_| {
                picked.set(name.clone());
                tool.set(Tool::None);
            }
        >
            {shown}
            {home.then(|| view! { <span class="tag">{home_tag}</span> })}
            {default.then(|| view! { <span class="tag">{default_tag}</span> })}
            {closed.then(|| view! {
                <span class="tag closed">
                    <span class="icon" inner_html=LOCK></span>
                    {closed_tag}
                </span>
            })}
        </button>
    }
    .into_any()
}

/// The regions under one, or under the wildcard, each a row and those
/// under it below, as a tree.
fn branch(
    d: &NodeRegions,
    parent: Option<&str>,
    depth: usize,
    editing: Editing,
    words: &Words,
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
            let default = d.default.as_deref().map(bare) == Some(bare(&name));
            let under = branch(d, Some(bare(&name)), depth + 1, editing, words);
            let shown = view! { <span class="region-name">{name.clone()}</span> }.into_any();
            view! {
                <li>
                    {region_row(
                        Some(name),
                        shown,
                        (home, default, !region.flood && !default),
                        editing,
                        words,
                    )}
                    {under}
                </li>
            }
        })
        .collect_view();
    Some(view! { <ul class="region-branch">{rows}</ul> }.into_any())
}

/// The options of a select of one of its regions, or none.
fn region_options(d: &NodeRegions, current: Option<&str>, none: AnyView) -> Vec<AnyView> {
    let mut options =
        vec![view! { <option value="" selected=current.is_none()>{none}</option> }.into_any()];
    for (region, depth) in in_order(d) {
        let selected = current.map(bare) == Some(bare(&region.name));
        let shown = format!("{}{}", "\u{a0}\u{a0}".repeat(depth), region.name);
        options.push(
            view! { <option value=region.name.clone() selected=selected>{shown}</option> }
                .into_any(),
        );
    }
    options
}

/// The node's regions, as its admin edits them: a tree of them, under a
/// header of what is done to the one picked and what it being open means;
/// and its default and where it is, apart.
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
    // What the dialog open has in it: a name, or where to.
    let new_name = RwSignal::new(String::new());
    let target = RwSignal::new(String::new());
    let name_input = NodeRef::<leptos::html::Input>::new();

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
    // A dialog's name at hand as it opens; closed by Escape.
    Effect::new(move |_| {
        if let Some(input) = name_input.get() {
            let _ = input.focus();
            input.select();
        }
    });
    let escaping = window_event_listener(leptos::ev::keydown, move |ev| {
        if ev.key() == "Escape" && tool.get_untracked() != Tool::None {
            tool.set(Tool::None);
        }
    });
    on_cleanup(move || escaping.remove());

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
    let is_default = move || {
        picked
            .get()
            .is_some_and(|name| draft.with(|d| d.default.as_deref().map(bare) == Some(bare(&name))))
    };
    let is_open = move || {
        is_default()
            || draft.with(|d| match picked.get() {
                None => d.wildcard_flood,
                Some(name) => d.regions.iter().any(|r| r.name == name && r.flood),
            })
    };
    let picked_name = move || picked.get().unwrap_or_else(|| "*".to_owned());

    // What is done to it.
    let toggle_open = move || {
        let open = !is_open();
        draft.update(|d| match picked.get_untracked() {
            None => d.wildcard_flood = open,
            Some(name) => {
                if let Some(r) = d.regions.iter_mut().find(|r| r.name == name) {
                    r.flood = open;
                }
            }
        });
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
    };
    // Taken by another than the one renamed.
    let taken = move |name: &str| {
        let renaming = (tool.get() == Tool::Rename).then(|| picked.get()).flatten();
        draft.with(|d| {
            d.regions.iter().any(|r| {
                bare(&r.name) == bare(name)
                    && renaming
                        .as_deref()
                        .is_none_or(|own| bare(own) != bare(&r.name))
            })
        })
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
    let add = move || {
        let name = new_name.get_untracked().trim().to_owned();
        let parent = Some(target.get_untracked()).filter(|p| !p.is_empty());
        draft.update(|d| {
            d.regions.push(NodeRegion {
                name: name.clone(),
                parent,
                flood: true,
            });
        });
        picked.set(Some(name));
    };
    // Another name: those under it, its home and its default go with it.
    let rename = move || {
        let Some(old) = picked.get_untracked() else {
            return;
        };
        let name = new_name.get_untracked().trim().to_owned();
        draft.update(|d| {
            for r in &mut d.regions {
                if r.name == old {
                    r.name.clone_from(&name);
                }
                if r.parent.as_deref().map(bare) == Some(bare(&old)) {
                    r.parent = Some(name.clone());
                }
            }
            for kept in [&mut d.home, &mut d.default] {
                if kept.as_deref().map(bare) == Some(bare(&old)) {
                    *kept = Some(name.clone());
                }
            }
        });
        picked.set(Some(name));
    };
    let move_to = move || {
        let Some(name) = picked.get_untracked() else {
            return;
        };
        let parent = Some(target.get_untracked()).filter(|p| !p.is_empty());
        draft.update(|d| {
            if let Some(r) = d.regions.iter_mut().find(|r| r.name == name) {
                r.parent = parent;
            }
        });
    };
    let can_apply = move || match tool.get() {
        Tool::None => false,
        Tool::Add | Tool::Rename => {
            let name = new_name.get();
            let name = name.trim();
            !name.is_empty()
                && name_problem().is_none()
                && (tool.get() == Tool::Add || picked.get().as_deref() != Some(name))
        }
        Tool::Move => true,
    };
    let apply = move || {
        if !can_apply() {
            return;
        }
        match tool.get_untracked() {
            Tool::Add => add(),
            Tool::Rename => rename(),
            Tool::Move => move_to(),
            Tool::None => {}
        }
        tool.set(Tool::None);
    };
    // Opens a dialog with what it starts from.
    let open_tool = move |which: Tool| {
        Callback::new(move |()| {
            match which {
                Tool::Add => {
                    new_name.set(String::new());
                    target.set(picked.get_untracked().unwrap_or_default());
                }
                Tool::Rename => new_name.set(picked.get_untracked().unwrap_or_default()),
                Tool::Move => {
                    let parent = picked.get_untracked().and_then(|name| {
                        draft.with_untracked(|d| {
                            d.regions
                                .iter()
                                .find(|r| r.name == name)
                                .and_then(|r| r.parent.clone())
                        })
                    });
                    target.set(parent.unwrap_or_default());
                }
                Tool::None => {}
            }
            tool.set(which);
        })
    };

    // A button of the header: an icon, its words beside it, or under on a
    // phone.
    let tool_button = move |icon: Signal<&'static str>,
                            label: Signal<String>,
                            on: Option<Signal<bool>>,
                            enabled: Signal<bool>,
                            danger: bool,
                            click: Callback<()>| {
        view! {
            <button
                type="button"
                class="region-tool"
                class:danger=danger
                class:on=move || on.is_some_and(|o| o.get())
                aria-pressed=move || on.map(|o| o.get().to_string())
                disabled=move || !enabled.get()
                on:click=move |_| click.run(())
            >
                <span class="icon" inner_html=move || icon.get()></span>
                <span>{move || label.get()}</span>
            </button>
        }
    };
    let header = move || {
        view! {
            <div class="region-tools">
                {tool_button(
                    Signal::derive(|| PLUS),
                    Signal::derive(move || t_string!(i18n, regions_sub).to_owned()),
                    None,
                    Signal::derive(|| true),
                    false,
                    open_tool(Tool::Add),
                )}
                {tool_button(
                    Signal::derive(|| PENCIL),
                    Signal::derive(move || t_string!(i18n, regions_rename).to_owned()),
                    None,
                    Signal::derive(is_region),
                    false,
                    open_tool(Tool::Rename),
                )}
                {tool_button(
                    Signal::derive(|| MOVE),
                    Signal::derive(move || t_string!(i18n, regions_move).to_owned()),
                    None,
                    Signal::derive(is_region),
                    false,
                    open_tool(Tool::Move),
                )}
                {tool_button(
                    Signal::derive(move || if is_open() { LOCK_OPEN } else { LOCK }),
                    Signal::derive(move || {
                        if is_open() {
                            t_string!(i18n, regions_open).to_owned()
                        } else {
                            t_string!(i18n, regions_closed).to_owned()
                        }
                    }),
                    Some(Signal::derive(is_open)),
                    // Its default is always open, as the firmware has it.
                    Signal::derive(move || !is_default()),
                    false,
                    Callback::new(move |()| toggle_open()),
                )}
                {tool_button(
                    Signal::derive(|| TRASH),
                    Signal::derive(move || t_string!(i18n, acl_remove).to_owned()),
                    None,
                    Signal::derive(is_region),
                    true,
                    Callback::new(move |()| remove()),
                )}
            </div>
        }
    };
    // What the one picked being open, or not, means.
    let about = move || {
        let sentence = match (picked.get().is_some(), is_default(), is_open()) {
            (_, true, _) => t_string!(i18n, regions_open_default),
            (true, _, true) => t_string!(i18n, regions_open_on),
            (true, _, false) => t_string!(i18n, regions_open_off),
            (false, _, true) => t_string!(i18n, regions_any_on),
            (false, _, false) => t_string!(i18n, regions_any_off),
        };
        view! {
            <p class="region-about">
                <strong>{picked_name()}</strong>
                " · "
                {sentence}
            </p>
        }
    };

    // The dialog open, over it all.
    let dialog = move || {
        let which = tool.get();
        if which == Tool::None {
            return None;
        }
        let title = match which {
            Tool::Add => t_string!(i18n, regions_add_title).to_owned(),
            Tool::Rename => t_string!(i18n, regions_rename_title).replace("{r}", &picked_name()),
            _ => t_string!(i18n, regions_move_under).replace("{r}", &picked_name()),
        };
        // Where it goes: at the top, or under any region but, moving one,
        // itself and those under it.
        let parent_select = move |moving: Option<String>| {
            let options = draft.with_untracked(|d| {
                let mut options = vec![view! {
                    <option value="" selected=target.get_untracked().is_empty()>
                        {t!(i18n, regions_wildcard)}
                    </option>
                }
                .into_any()];
                for (region, depth) in in_order(d) {
                    if moving.as_deref().is_some_and(|name| within(d, &region.name, name)) {
                        continue;
                    }
                    let selected = bare(&target.get_untracked()) == bare(&region.name);
                    let shown = format!("{}{}", "\u{a0}\u{a0}".repeat(depth + 1), region.name);
                    options.push(
                        view! { <option value=region.name.clone() selected=selected>{shown}</option> }
                            .into_any(),
                    );
                }
                options
            });
            view! {
                <select on:change=move |ev| target.set(event_target_value(&ev))>{options}</select>
            }
        };
        let name_field = move || {
            view! {
                <input
                    node_ref=name_input
                    type="text"
                    maxlength="30"
                    autocapitalize="off"
                    spellcheck="false"
                    placeholder=move || t_string!(i18n, regions_add_name)
                    prop:value=move || new_name.get()
                    on:input=move |ev| new_name.set(event_target_value(&ev))
                />
                {move || name_problem().map(|why| view! { <p class="error">{why}</p> })}
            }
        };
        let field = match which {
            Tool::Move => parent_select(picked.get_untracked()).into_any(),
            Tool::Rename => name_field().into_any(),
            _ => view! {
                {name_field()}
                <label class="region-under">
                    <span class="dim">{t!(i18n, regions_under)}</span>
                    {parent_select(None)}
                </label>
            }
            .into_any(),
        };
        let ok = match which {
            Tool::Add => t_string!(i18n, acl_add),
            Tool::Rename => t_string!(i18n, regions_rename),
            _ => t_string!(i18n, regions_move),
        };
        Some(view! {
            <div class="modal-back" on:click=move |_| tool.set(Tool::None)>
                <form
                    class="card contact-modal region-dialog"
                    role="dialog"
                    aria-modal="true"
                    on:click=|ev| ev.stop_propagation()
                    on:submit=move |ev| {
                        ev.prevent_default();
                        apply();
                    }
                >
                    <header>
                        <h2>{title}</h2>
                    </header>
                    <div class="modal-body">{field}</div>
                    <div class="buttons">
                        <button type="button" on:click=move |_| tool.set(Tool::None)>
                            {t!(i18n, regions_cancel)}
                        </button>
                        <button type="submit" class="primary" disabled=move || !can_apply()>
                            {ok}
                        </button>
                    </div>
                </form>
            </div>
        })
    };

    let tree = move || {
        let d = draft.get();
        let editing = Editing { picked, tool };
        let words = Words {
            home: t_string!(i18n, regions_home_tag).to_owned(),
            default: t_string!(i18n, regions_default_tag).to_owned(),
            closed: t_string!(i18n, regions_closed_tag).to_owned(),
        };
        let wildcard = view! {
            <span class="region-name">"*"</span>
            <span class="dim region-hint">{t!(i18n, regions_wildcard_hint)}</span>
        }
        .into_any();
        view! {
            <ul class="region-tree">
                <li>
                    {region_row(None, wildcard, (false, false, !d.wildcard_flood), editing, &words)}
                    {branch(&d, None, 0, editing, &words)}
                </li>
            </ul>
        }
    };

    // Its default, which it always repeats in, and where it is.
    let default_pick = move || {
        let d = draft.get();
        view! {
            <select on:change=move |ev| {
                let name = Some(event_target_value(&ev)).filter(|n| !n.is_empty());
                draft.update(|d| {
                    if let Some(r) = name.as_ref().and_then(|n| d.regions.iter_mut().find(|r| r.name == *n)) {
                        r.flood = true;
                    }
                    d.default = name;
                });
            }>
                {region_options(&d, d.default.as_deref(), t!(i18n, regions_no_default).into_any())}
            </select>
        }
    };
    let home_pick = move || {
        let d = draft.get();
        view! {
            <select on:change=move |ev| {
                let name = Some(event_target_value(&ev)).filter(|n| !n.is_empty());
                draft.update(|d| d.home = name);
            }>
                {region_options(&d, d.home.as_deref(), t!(i18n, regions_no_default).into_any())}
            </select>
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
                        <div class="region-editor">
                            <div class="region-head">
                                {header}
                                {about}
                            </div>
                            {tree}
                        </div>
                        <div class="region-settings">
                            <label class="region-setting">
                                <span>{t!(i18n, regions_default)}</span>
                                {default_pick}
                            </label>
                            <p class="dim">{t!(i18n, regions_default_hint)}</p>
                            <label class="region-setting">
                                <span>{t!(i18n, regions_home)}</span>
                                {home_pick}
                            </label>
                            <p class="dim">{t!(i18n, regions_home_hint)}</p>
                        </div>
                        {move || saved.get().then(|| view! {
                            <p class="remote-outcome good">{t!(i18n, regions_saved)}</p>
                        })}
                        <SaveBar dirty busy=Signal::derive(move || busy.get()) save undo />
                    }
                    .into_any(),
                )
            }}
            {dialog}
        </div>
    }
}
