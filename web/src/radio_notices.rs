// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! What a Meshtastic radio tells of its own, over the panel: why it would
//! not send something, or how long until it can, as its ClientNotification
//! says it. Its duty cycle spent stays until it can send again, or until
//! put away, saying how long that is as it goes; the rest, a while. One of
//! each kind for each radio, the newest.

use crate::app::Live;
use crate::i18n::{t, t_string, use_i18n};
use leptos::prelude::*;
use leptos::task::spawn_local;
use meshctl_api::RadioId;

const CLOSE: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/x.svg");

/// The radio's duty cycle for the hour spent: it sends nothing to the mesh.
const DUTY_CYCLE: &str = "DUTY_CYCLE_LIMIT_EXCEEDED";
const TRACEROUTE_SOON: &str = "TRACEROUTE_RATE_LIMITED";
const TRACEROUTE_ALL: &str = "TRACEROUTE_BROADCAST_REJECTED";

/// How long a notice other than a spent duty cycle stays, in milliseconds:
/// as long as a request's problem on a node's page.
const SHOWN_MS: u32 = 6_000;

/// A radio's notice, over the panel.
#[derive(Debug, Clone, PartialEq)]
pub struct RadioNotice {
    key: u32,
    radio: RadioId,
    kind: String,
    /// The firmware's own words, for a kind the panel has none of its own
    /// for.
    message: String,
    /// For a spent duty cycle, when it can send again, in seconds since the
    /// epoch: as many minutes from when it said so as it said.
    until: Option<u32>,
}

/// The minutes the firmware's words say: "… You can send again in 12 mins".
fn minutes_in(message: &str) -> Option<u32> {
    message
        .split(|c: char| !c.is_ascii_digit())
        .rfind(|digits| !digits.is_empty())?
        .parse()
        .ok()
}

/// Tells of what a radio said, over the panel: in place of one of its kind
/// from the same radio, and gone once it no longer holds.
pub fn tell(live: Live, radio: RadioId, kind: String, message: String) {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let key = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let minutes = (kind == DUTY_CYCLE).then(|| minutes_in(&message)).flatten();
    let until = minutes.map(|minutes| crate::app::now().saturating_add(minutes.max(1) * 60));
    let shown_ms = match minutes {
        Some(minutes) => minutes.max(1).saturating_mul(60_000),
        None if kind == DUTY_CYCLE => 60_000,
        None => SHOWN_MS,
    };
    live.radio_notices.update(|notices| {
        notices.retain(|n| !(n.radio == radio && n.kind == kind));
        notices.push(RadioNotice {
            key,
            radio,
            kind,
            message,
            until,
        });
    });
    spawn_local(async move {
        gloo_timers::future::TimeoutFuture::new(shown_ms).await;
        live.radio_notices
            .try_update(|notices| notices.retain(|n| n.key != key));
    });
}

/// The radios' notices, each with the way to put it away.
#[component]
pub fn RadioNotices() -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let radio_name = move |radio: RadioId| {
        live.radios.with(|r| {
            r.as_ref()
                .and_then(|r| r.iter().find(|r| r.id == radio))
                .map(|r| r.name.clone())
                .unwrap_or_default()
        })
    };
    view! {
        <For
            each=move || live.radio_notices.get()
            key=|notice| notice.key
            children=move |notice| {
                let radio = radio_name(notice.radio);
                let key = notice.key;
                let said = match (notice.kind.as_str(), notice.until) {
                    (DUTY_CYCLE, Some(until)) => {
                        // What is left of it, in whole minutes, as the clock
                        // goes: 1 for its last.
                        let minutes = move || until.saturating_sub(live.now.get()).div_ceil(60).max(1);
                        let radio = radio.clone();
                        (move || {
                            t!(i18n, radio_notice_duty_cycle, radio = radio.clone(), minutes = minutes())
                        })
                            .into_any()
                    }
                    (DUTY_CYCLE, None) => {
                        t!(i18n, radio_notice_duty_cycle_soon, radio = radio.clone()).into_any()
                    }
                    (TRACEROUTE_SOON, _) => {
                        t!(i18n, radio_notice_traceroute_soon, radio = radio.clone()).into_any()
                    }
                    (TRACEROUTE_ALL, _) => {
                        t!(i18n, radio_notice_traceroute_all, radio = radio.clone()).into_any()
                    }
                    // One the panel has no words of its own for: the
                    // firmware's.
                    _ => format!("{radio}: {}", notice.message).into_any(),
                };
                let close_label = move || t_string!(i18n, notice_close);
                view! {
                    <div class="notice" class:warning=notice.kind == DUTY_CYCLE>
                        <span class="notice-text">{said}</span>
                        <button
                            type="button"
                            class="close"
                            title=close_label
                            aria-label=close_label
                            on:click=move |_| {
                                live.radio_notices.update(|n| n.retain(|n| n.key != key));
                            }
                            inner_html=CLOSE
                        ></button>
                    </div>
                }
            }
        />
    }
}

#[cfg(test)]
mod tests {
    use super::minutes_in;

    #[test]
    fn the_minutes_are_read_from_the_firmwares_words() {
        assert_eq!(
            minutes_in("Duty cycle limit exceeded. You can send again in 12 mins"),
            Some(12)
        );
        assert_eq!(minutes_in("Duty cycle limit exceeded."), None);
    }
}
