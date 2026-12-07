// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! A MeshCore repeater's, room's or sensor's access list, administered over
//! the mesh by its console: who may log in to it beyond its passwords, and
//! as what. Read as the node's page asks it, changed one at a time
//! (`setperm`), and read again after each change, as the node keeps it.

use crate::app::Live;
use crate::daemon::{self, Failure};
use crate::i18n::{t, t_string, use_i18n};
use leptos::prelude::*;
use leptos::task::spawn_local;
use meshctl_api::{
    ErrorCode, ListedAccess, NewRequest, Request, RequestId, RequestKind, RequestStatus,
};
use std::collections::BTreeMap;

/// The key a change about someone not yet listed goes by.
const NEW: &str = "";

/// A sensor's alerts, low and high priority, as its access list's bits.
const ALERTS_LOW: u8 = 0x40;
const ALERTS_HIGH: u8 = 0x80;

#[derive(Debug, Clone, PartialEq)]
enum Outcome {
    Sending,
    Done,
    Failed(Failure),
}

/// The node's access list, as its admin changes it.
#[component]
pub fn AccessListPanel() -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let node = crate::settings::node_of().unwrap_or_default();
    let sensor = untrack(|| {
        live.nodes.with(|nodes| {
            nodes
                .get(&node)
                .is_some_and(|n| n.role.as_deref() == Some("SENSOR"))
        })
    });
    let own = Memo::new(move |_| {
        live.status
            .with(|s| s.as_ref()?.local.as_ref().map(|l| l.num))
    });
    let outcomes = RwSignal::new(BTreeMap::<String, Outcome>::new());
    let busy = move || outcomes.with(|o| o.values().any(|o| *o == Outcome::Sending));
    // The request it was last read by, and what kept it from being asked:
    // what was read before that may be so no longer, and changes go by it.
    let since = RwSignal::new(None::<RequestId>);
    let problem = RwSignal::new(None::<Failure>);
    let ours = move |r: &&Request| r.node == node && r.kind == RequestKind::AccessList;
    let latest = Memo::new(move |_| {
        let since = since.get()?;
        live.requests.with(|requests| {
            requests
                .iter()
                .filter(ours)
                .filter(|r| r.id >= since)
                .max_by_key(|r| r.id)
                .cloned()
        })
    });
    let reading = move || {
        problem.with(Option::is_none)
            && latest.with(|l| {
                l.as_ref()
                    .is_none_or(|r| r.status == RequestStatus::Pending)
            })
    };
    let listed = Memo::new(move |_| {
        latest.with(|l| match l.as_ref()?.reply.as_ref()? {
            meshctl_api::RequestReply::AccessList { nodes } => Some(nodes.clone()),
            _ => None,
        })
    });
    let read = move || {
        let Some(radio) = live.selected.get_untracked() else {
            return;
        };
        since.set(None);
        problem.set(None);
        spawn_local(async move {
            let new = NewRequest {
                node,
                kind: RequestKind::AccessList,
                channel: 0,
                seconds: None,
                route: None,
            };
            match daemon::ask(radio, &new).await {
                Ok(request) => {
                    let _ = since.try_set(Some(request.id));
                    live.keep_request(request);
                }
                // Asked already: by that one.
                Err(Failure::Rejected(ErrorCode::TooSoon)) => {
                    let pending = live.requests.with_untracked(|requests| {
                        requests
                            .iter()
                            .filter(ours)
                            .filter(|r| r.status == RequestStatus::Pending)
                            .map(|r| r.id)
                            .max()
                    });
                    match pending {
                        Some(id) => _ = since.try_set(Some(id)),
                        None => _ = problem.try_set(Some(Failure::Rejected(ErrorCode::TooSoon))),
                    }
                }
                Err(failure) => _ = problem.try_set(Some(failure)),
            }
        });
    };
    read();
    // And again as the admin screen's own button asks.
    if let Some(crate::sections::FreshReads(ids)) = use_context() {
        Effect::new(move |_| {
            if ids.with(|ids| ids.contains(crate::sections::ACCESS_LIST)) {
                ids.update(|ids| _ = ids.remove(crate::sections::ACCESS_LIST));
                read();
            }
        });
    }

    // A change sent, and the list read again once the node took it.
    let send = move |key: String, change: Change| {
        let Some(radio) = live.selected.get_untracked() else {
            return;
        };
        outcomes.update(|o| _ = o.insert(key.clone(), Outcome::Sending));
        spawn_local(async move {
            let done = match &change {
                Change::Put { member, bits } => {
                    daemon::change_access(radio, node, *member, *bits).await
                }
                Change::Remove { key_start } => daemon::remove_access(radio, node, key_start).await,
            };
            let outcome = match done {
                Ok(()) => {
                    read();
                    Outcome::Done
                }
                // Refused, as for one no longer there: as it is now.
                Err(failure @ Failure::Rejected(ErrorCode::RadioRefused)) => {
                    read();
                    Outcome::Failed(failure)
                }
                Err(failure) => Outcome::Failed(failure),
            };
            let _ = outcomes.try_update(|o| _ = o.insert(key, outcome));
        });
    };
    let sure = |asked: String| {
        web_sys::window()
            .and_then(|w| w.confirm_with_message(&asked).ok())
            .unwrap_or(false)
    };

    let said = move |outcome: Outcome| match outcome {
        Outcome::Sending => (t_string!(i18n, remote_nodes_sending).to_owned(), ""),
        Outcome::Done => (t_string!(i18n, mc_node_action_done).to_owned(), "good"),
        Outcome::Failed(Failure::Rejected(ErrorCode::InvalidSettings)) => {
            (t_string!(i18n, acl_invalid).to_owned(), "bad")
        }
        Outcome::Failed(failure) => (crate::node_admin::failed(i18n, &failure), "bad"),
    };
    let outcome_of = move |key: String| {
        move || {
            outcomes.with(|o| o.get(&key).cloned()).map(|outcome| {
                let (text, class) = said(outcome);
                view! { <p class=format!("remote-outcome {class}")>{text}</p> }
            })
        }
    };

    // Its role and alerts, as a select and two boxes take them.
    // Each control put back as it was if its change is called off.
    let role_select = move |bits: u8, on: Callback<u8, bool>| {
        view! {
            <select
                disabled=busy
                on:change=move |ev| {
                    let role = event_target_value(&ev).parse::<u8>().unwrap_or(1);
                    if !on.run(role) {
                        let select = event_target::<web_sys::HtmlSelectElement>(&ev);
                        select.set_value(&(bits & 3).max(1).to_string());
                    }
                }
            >
                <option value="1" selected=bits & 3 <= 1>{t!(i18n, acl_role_read)}</option>
                <option value="2" selected=bits & 3 == 2>{t!(i18n, acl_role_read_write)}</option>
                <option value="3" selected=bits & 3 == 3>{t!(i18n, acl_role_admin)}</option>
            </select>
        }
    };
    let alert_box = move |bits: u8, bit: u8, on: Callback<bool, bool>| {
        let label = if bit == ALERTS_LOW {
            t_string!(i18n, acl_alerts_low)
        } else {
            t_string!(i18n, acl_alerts_high)
        };
        view! {
            <label class="acl-alert">
                <input
                    type="checkbox"
                    disabled=busy
                    prop:checked=bits & bit != 0
                    on:change=move |ev| {
                        let checked = event_target_checked(&ev);
                        if !on.run(checked) {
                            event_target::<web_sys::HtmlInputElement>(&ev).set_checked(!checked);
                        }
                    }
                />
                {label}
            </label>
        }
    };

    let row = move |listed: ListedAccess| {
        let ListedAccess {
            node: member,
            key_start,
            bits,
            ..
        } = listed;
        let known = live
            .nodes
            .with_untracked(|nodes| nodes.contains_key(&member));
        let is_own = own.get_untracked() == Some(member);
        let name = if known {
            crate::chat::node_name(live, member)
        } else {
            t_string!(i18n, acl_unknown).to_owned()
        };
        // A change of its bits: by its whole key, which the radio knows of
        // those it knows alone.
        let change = {
            let key_start = key_start.clone();
            move |new: u8| {
                if new == bits {
                    return true;
                }
                if is_own && new & 3 != 3 && !sure(t_string!(i18n, acl_own_sure).to_owned()) {
                    return false;
                }
                send(key_start.clone(), Change::Put { member, bits: new });
                true
            }
        };
        let change = Callback::new(change);
        let remove = {
            let key_start = key_start.clone();
            let name = name.clone();
            move |_| {
                let asked = if is_own {
                    t_string!(i18n, acl_own_sure).to_owned()
                } else {
                    t_string!(i18n, acl_remove_sure).replace("{name}", &name)
                };
                if sure(asked) {
                    send(
                        key_start.clone(),
                        Change::Remove {
                            key_start: key_start.clone(),
                        },
                    );
                }
            }
        };
        let on_role = Callback::new(move |role: u8| change.run(role | (bits & !3)));
        let on_alert = move |bit: u8| {
            Callback::new(move |on: bool| change.run(if on { bits | bit } else { bits & !bit }))
        };
        view! {
            <li class="remote-node acl-row">
                <div class="acl-who">
                    <span class="name">{name}</span>
                    <span class="id">{key_start.clone()}</span>
                    {is_own.then(|| view! { <span class="tag">{t!(i18n, remote_nodes_own)}</span> })}
                </div>
                <div class="acl-controls">
                    {if known {
                        role_select(bits, on_role).into_any()
                    } else {
                        view! { <span class="dim">{role_name(i18n, bits)}</span> }.into_any()
                    }}
                    {(sensor && known).then(|| view! {
                        {alert_box(bits, ALERTS_LOW, on_alert(ALERTS_LOW))}
                        {alert_box(bits, ALERTS_HIGH, on_alert(ALERTS_HIGH))}
                    })}
                    <button type="button" class="danger-outline" disabled=busy on:click=remove>
                        {t!(i18n, acl_remove)}
                    </button>
                </div>
                {outcome_of(key_start)}
            </li>
        }
    };

    // Someone the radio knows, by its whole key, put in.
    let picked = RwSignal::new(None::<u32>);
    let picked_role = RwSignal::new(1u8);
    let candidates = Memo::new(move |_| {
        let listed: Vec<u32> =
            listed.with(|l| l.iter().flatten().map(|listed| listed.node).collect());
        let mut nodes: Vec<(u32, String)> = live.nodes.with(|nodes| {
            nodes
                .values()
                .filter(|n| n.num != node && !listed.contains(&n.num) && n.public_key.is_some())
                .map(|n| (n.num, n.long_name.clone().unwrap_or_else(|| n.id.clone())))
                .collect()
        });
        nodes.sort_by_key(|(_, name)| name.to_lowercase());
        nodes
    });
    let add = move |_| {
        let Some(member) = picked.get_untracked() else {
            return;
        };
        picked.set(None);
        send(
            NEW.to_owned(),
            Change::Put {
                member,
                bits: picked_role.get_untracked(),
            },
        );
    };

    view! {
        <div class="section-head">
            <h2>{t!(i18n, acl_title)}</h2>
        </div>
        <div class="remote-nodes">
            <p class="dim remote-intro">{t!(i18n, acl_intro)}</p>
            {move || {
                if let Some(failure) = problem.get() {
                    let text = crate::node_admin::failed(i18n, &failure);
                    return view! { <p class="remote-outcome bad">{text}</p> }.into_any();
                }
                if reading() {
                    return view! { <p class="dim">{t!(i18n, acl_reading)}</p> }.into_any();
                }
                match listed.get() {
                    None => view! { <p class="remote-outcome bad">{t!(i18n, admin_no_answer)}</p> }
                        .into_any(),
                    Some(nodes) if nodes.is_empty() => {
                        view! { <p class="dim">{t!(i18n, acl_empty)}</p> }.into_any()
                    }
                    Some(nodes) => view! {
                        <ul class="remote-node-list">{nodes.into_iter().map(row).collect_view()}</ul>
                    }
                    .into_any(),
                }
            }}
            <h3>{t!(i18n, acl_add_title)}</h3>
            <div class="remote-link">
                <select
                    on:change=move |ev| picked.set(event_target_value(&ev).parse().ok())
                    prop:value=move || picked.get().map(|p| p.to_string()).unwrap_or_default()
                >
                    <option value="">{t!(i18n, acl_add_pick)}</option>
                    {move || {
                        candidates
                            .get()
                            .into_iter()
                            .map(|(num, name)| view! { <option value=num.to_string()>{name}</option> })
                            .collect_view()
                    }}
                </select>
                <select on:change=move |ev| {
                    picked_role.set(event_target_value(&ev).parse().unwrap_or(1));
                }>
                    <option value="1">{t!(i18n, acl_role_read)}</option>
                    <option value="2">{t!(i18n, acl_role_read_write)}</option>
                    <option value="3">{t!(i18n, acl_role_admin)}</option>
                </select>
                <button
                    type="button"
                    disabled=move || busy() || picked.get().is_none()
                    on:click=add
                >
                    {t!(i18n, acl_add)}
                </button>
            </div>
            {outcome_of(NEW.to_owned())}
        </div>
    }
}

enum Change {
    Put { member: u32, bits: u8 },
    Remove { key_start: String },
}

/// A role by its bits, in words, for one whose key the radio does not know.
fn role_name(i18n: leptos_i18n::I18nContext<crate::i18n::Locale>, bits: u8) -> String {
    match bits & 3 {
        3 => t_string!(i18n, acl_role_admin).to_owned(),
        2 => t_string!(i18n, acl_role_read_write).to_owned(),
        _ => t_string!(i18n, acl_role_read).to_owned(),
    }
}
