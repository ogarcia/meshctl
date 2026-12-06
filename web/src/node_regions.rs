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

/// The node's regions, as its admin edits them.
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
    let new_name = RwSignal::new(String::new());
    let new_parent = RwSignal::new(String::new());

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
        problem.set(None);
    };

    // Changes to the draft, by a region's name.
    let set_flood = move |name: String, flood: bool| {
        draft.update(|d| {
            if let Some(r) = d.regions.iter_mut().find(|r| r.name == name) {
                r.flood = flood;
            }
        });
    };
    let set_parent = move |name: String, parent: Option<String>| {
        draft.update(|d| {
            if let Some(r) = d.regions.iter_mut().find(|r| r.name == name) {
                r.parent = parent;
            }
        });
    };
    // One taken out leaves those under it where it was.
    let remove = move |name: String| {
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
        });
    };
    let taken =
        move |name: &str| draft.with(|d| d.regions.iter().any(|r| bare(&r.name) == bare(name)));
    let add = move |_| {
        let name = new_name.get_untracked().trim().to_owned();
        if !fine_name(&name) || taken(&name) {
            return;
        }
        let parent = Some(new_parent.get_untracked()).filter(|p| !p.is_empty());
        draft.update(|d| {
            d.regions.push(NodeRegion {
                name,
                parent,
                flood: true,
            });
        });
        new_name.set(String::new());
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

    // The parents a region can go under: the wildcard, or any not under it.
    let parent_options = move |name: Option<String>, current: Option<String>| {
        draft.with(|d| {
            let mut options = vec![view! {
                <option value="" selected=current.is_none()>{t!(i18n, regions_wildcard)}</option>
            }
            .into_any()];
            for (region, _) in in_order(d) {
                if name.as_deref().is_some_and(|n| within(d, &region.name, n)) {
                    continue;
                }
                let selected = current.as_deref().map(bare) == Some(bare(&region.name));
                let value = region.name.clone();
                options.push(
                    view! { <option value=value selected=selected>{region.name.clone()}</option> }
                        .into_any(),
                );
            }
            options
        })
    };

    let row = move |region: NodeRegion, depth: usize| {
        let name = region.name.clone();
        let is_home = draft.with(|d| d.home.as_deref().map(bare) == Some(bare(&name)));
        let is_default = draft.with(|d| d.default.as_deref().map(bare) == Some(bare(&name)));
        let flood_name = name.clone();
        let parent_name = name.clone();
        let home_name = name.clone();
        let remove_name = name.clone();
        view! {
            <li class="remote-node acl-row">
                <div class="acl-who" style=format!("padding-left: {}px", depth * 18)>
                    <span class="name">{name.clone()}</span>
                    {is_default.then(|| view! { <span class="tag">{t!(i18n, regions_is_default)}</span> })}
                </div>
                <div class="acl-controls">
                    <label class="acl-alert">
                        <input
                            type="checkbox"
                            prop:checked=region.flood
                            on:change=move |ev| set_flood(flood_name.clone(), event_target_checked(&ev))
                        />
                        {t!(i18n, regions_flood)}
                    </label>
                    <label class="acl-alert">
                        <input
                            type="radio"
                            name="region-home"
                            prop:checked=is_home
                            on:change=move |_| draft.update(|d| d.home = Some(home_name.clone()))
                        />
                        {t!(i18n, regions_home)}
                    </label>
                    <div class="acl-pick">
                        <select on:change=move |ev| {
                            let parent = event_target_value(&ev);
                            set_parent(parent_name.clone(), Some(parent).filter(|p| !p.is_empty()));
                        }>
                            {parent_options(Some(name.clone()), region.parent.clone())}
                        </select>
                        <button
                            type="button"
                            class="danger-outline"
                            on:click=move |_| remove(remove_name.clone())
                        >
                            {t!(i18n, acl_remove)}
                        </button>
                    </div>
                </div>
            </li>
        }
    };

    let tree = move || {
        let d = draft.get();
        let wildcard_home = d.home.is_none();
        view! {
            <ul class="remote-node-list">
                <li class="remote-node acl-row">
                    <div class="acl-who">
                        <span class="name">"*"</span>
                        <span class="dim">{t!(i18n, regions_wildcard_hint)}</span>
                    </div>
                    <div class="acl-controls">
                        <label class="acl-alert">
                            <input
                                type="checkbox"
                                prop:checked=d.wildcard_flood
                                on:change=move |ev| {
                                    let on = event_target_checked(&ev);
                                    draft.update(|d| d.wildcard_flood = on);
                                }
                            />
                            {t!(i18n, regions_flood)}
                        </label>
                        <label class="acl-alert">
                            <input
                                type="radio"
                                name="region-home"
                                prop:checked=wildcard_home
                                on:change=move |_| draft.update(|d| d.home = None)
                            />
                            {t!(i18n, regions_home)}
                        </label>
                    </div>
                </li>
                {in_order(&d).into_iter().map(|(r, depth)| row(r, depth + 1)).collect_view()}
            </ul>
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
                        {tree}
                        <h3>{t!(i18n, regions_add_title)}</h3>
                        <div class="remote-link">
                            <input
                                type="text"
                                maxlength="30"
                                placeholder=move || t_string!(i18n, regions_add_name)
                                prop:value=move || new_name.get()
                                on:input=move |ev| new_name.set(event_target_value(&ev))
                            />
                            <select on:change=move |ev| new_parent.set(event_target_value(&ev))>
                                {move || parent_options(None, Some(new_parent.get()).filter(|p| !p.is_empty()))}
                            </select>
                            <button
                                type="button"
                                disabled=move || {
                                    let name = new_name.get();
                                    name.trim().is_empty() || name_problem().is_some()
                                }
                                on:click=add
                            >
                                {t!(i18n, acl_add)}
                            </button>
                        </div>
                        {move || name_problem().map(|why| view! { <p class="remote-outcome bad">{why}</p> })}
                        <label class="regions-default">
                            <span>{t!(i18n, regions_default)}</span>
                            <select on:change=move |ev| {
                                let name = event_target_value(&ev);
                                draft.update(|d| d.default = Some(name).filter(|n| !n.is_empty()));
                            }>
                                {move || {
                                    let d = draft.get();
                                    let mut options = vec![view! {
                                        <option value="" selected=d.default.is_none()>
                                            {t!(i18n, regions_no_default)}
                                        </option>
                                    }
                                    .into_any()];
                                    for (region, _) in in_order(&d) {
                                        let selected = d.default.as_deref().map(bare)
                                            == Some(bare(&region.name));
                                        options.push(
                                            view! {
                                                <option value=region.name.clone() selected=selected>
                                                    {region.name.clone()}
                                                </option>
                                            }
                                            .into_any(),
                                        );
                                    }
                                    options
                                }}
                            </select>
                        </label>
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
