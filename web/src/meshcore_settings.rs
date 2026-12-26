// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! A MeshCore radio's own settings, which are not Meshtastic's: what it
//! advertises and where, how it transmits, and the rest. Saved whole, as
//! the radio applies each at once; read back from it after.

use crate::app::Live;
use crate::daemon::{self, Failure};
use crate::i18n::{t, t_string, use_i18n};
use crate::position::{PositionInputs, coordinate, written};
use crate::radios::Switch;
use crate::sections::SaveBar;
use leptos::prelude::*;
use leptos::task::spawn_local;
use meshctl_api::{
    ErrorCode, MeshcoreAutoAdd, MeshcorePosition, MeshcoreSettings, MeshcoreTuning, TelemetryShare,
};

/// Which part of the settings is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MeshcoreTab {
    /// What it advertises itself as, and where.
    User,
    /// How it transmits.
    Radio,
    /// Its channels, each saved on its own.
    Channels,
    /// The rest, by sections, as a Meshtastic radio's device settings.
    Device,
}

pub const TABS: [MeshcoreTab; 4] = [
    MeshcoreTab::User,
    MeshcoreTab::Radio,
    MeshcoreTab::Channels,
    MeshcoreTab::Device,
];

/// A section of the device tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DevicePart {
    /// Its Bluetooth, buzzer and battery reading.
    Device,
    /// Its Wi-Fi, saved on its own; on a radio with none, said so.
    Wifi,
    /// Which nodes it adds to its contacts.
    Contacts,
    /// What it tells others of itself: where it is, its telemetry.
    Sharing,
    /// How it paces and hears what it sends and passes on.
    Advanced,
    /// Copies of its settings, kept and put back.
    Backups,
    /// What it can be told to do.
    Actions,
}

pub const PARTS: [DevicePart; 7] = [
    DevicePart::Device,
    DevicePart::Wifi,
    DevicePart::Contacts,
    DevicePart::Sharing,
    DevicePart::Advanced,
    DevicePart::Backups,
    DevicePart::Actions,
];

/// Whether a section's settings differ between two.
fn part_differs(part: DevicePart, a: &MeshcoreSettings, b: &MeshcoreSettings) -> bool {
    match part {
        DevicePart::Device => {
            a.bluetooth != b.bluetooth
                || a.buzzer != b.buzzer
                || a.adc_multiplier != b.adc_multiplier
        }
        DevicePart::Wifi | DevicePart::Backups | DevicePart::Actions => false,
        DevicePart::Contacts => {
            a.manual_add_contacts != b.manual_add_contacts || a.auto_add != b.auto_add
        }
        DevicePart::Sharing => a.share_position != b.share_position || a.telemetry != b.telemetry,
        DevicePart::Advanced => {
            a.multi_acks != b.multi_acks
                || a.path_hash_bytes != b.path_hash_bytes
                || a.tuning != b.tuning
                || (a.tx_delay, a.direct_tx_delay) != (b.tx_delay, b.direct_tx_delay)
                || (a.cad, a.interference, a.agc_reset, a.rx_gain)
                    != (b.cad, b.interference, b.agc_reset, b.rx_gain)
        }
    }
}

/// The bandwidths MeshCore radios use, in Hz.
const BANDWIDTHS: [u32; 10] = [
    7_800, 10_400, 15_600, 20_800, 31_250, 41_700, 62_500, 125_000, 250_000, 500_000,
];

/// Whether a tab's settings differ between two.
fn differs(tab: MeshcoreTab, a: &MeshcoreSettings, b: &MeshcoreSettings) -> bool {
    match tab {
        MeshcoreTab::User => {
            a.name != b.name
                || a.position != b.position
                || (a.gps, a.gps_period, a.gps_first_fix) != (b.gps, b.gps_period, b.gps_first_fix)
        }
        MeshcoreTab::Radio => {
            (a.frequency, a.bandwidth, a.spreading_factor, a.coding_rate)
                != (b.frequency, b.bandwidth, b.spreading_factor, b.coding_rate)
                || a.tx_power != b.tx_power
                || a.repeat != b.repeat
                || a.default_scope != b.default_scope
        }
        MeshcoreTab::Channels => false,
        MeshcoreTab::Device => PARTS.iter().any(|&part| part_differs(part, a, b)),
    }
}

/// The hop limits offered for auto-add, past straight: the one it has
/// joins them if it is another.
const HOPS: [u8; 11] = [1, 2, 3, 4, 5, 6, 7, 8, 16, 32, 63];

/// The frequencies a radio repeats on, as people say them: `433,000,
/// 869,495 o 918,000`.
fn frequencies_words(settings: &MeshcoreSettings, or: &str) -> String {
    let ranges: Vec<String> = settings
        .repeat_frequencies
        .iter()
        .map(|r| {
            if r.from == r.to {
                mhz(r.from)
            } else {
                format!("{}–{}", mhz(r.from), mhz(r.to))
            }
        })
        .collect();
    match ranges.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} {or} {last}", rest.join(", ")),
        Some((last, _)) => last.clone(),
        None => String::new(),
    }
}

/// A setting as the API names it, refused, by its label in the form; none
/// for those it has not one for, said then without it.
fn setting_label(
    i18n: leptos_i18n::I18nContext<crate::i18n::Locale>,
    setting: &str,
) -> Option<String> {
    let label = match setting {
        "name" => t_string!(i18n, mc_name).to_string(),
        "position" => t_string!(i18n, mc_position).to_string(),
        "frequency" => t_string!(i18n, mc_frequency).to_string(),
        "bandwidth" => t_string!(i18n, mc_bandwidth).to_string(),
        "spreading_factor" => t_string!(i18n, mc_sf).to_string(),
        "coding_rate" => t_string!(i18n, mc_cr).to_string(),
        "radio" => t_string!(i18n, mc_tab_radio).to_string(),
        "tx_power" => t_string!(i18n, mc_tx_power).to_string(),
        "repeat" => t_string!(i18n, mc_repeat).to_string(),
        "path_hash_bytes" => t_string!(i18n, mc_hash).to_string(),
        "tuning" => format!(
            "{} / {}",
            t_string!(i18n, mc_rx_delay),
            t_string!(i18n, mc_airtime)
        ),
        "auto_add" => t_string!(i18n, mc_autoadd_hops).to_string(),
        "default_scope" => t_string!(i18n, mc_scope).to_string(),
        "gps" => t_string!(i18n, mc_gps).to_string(),
        "gps_period" => t_string!(i18n, mc_gps_period).to_string(),
        "gps_first_fix" => t_string!(i18n, mc_gps_first_fix).to_string(),
        "tx_delay" => t_string!(i18n, mc_tx_delay).to_string(),
        "direct_tx_delay" => t_string!(i18n, mc_direct_tx_delay).to_string(),
        "cad" => t_string!(i18n, mc_cad).to_string(),
        "interference" => t_string!(i18n, mc_interference).to_string(),
        "agc_reset" => t_string!(i18n, mc_agc_reset).to_string(),
        "rx_gain" => t_string!(i18n, mc_rx_gain).to_string(),
        "buzzer" => t_string!(i18n, mc_buzzer).to_string(),
        "adc_multiplier" => t_string!(i18n, mc_adc_multiplier).to_string(),
        "bluetooth_name" => t_string!(i18n, mc_ble_name).to_string(),
        "bluetooth_pin" => t_string!(i18n, mc_ble_pin).to_string(),
        _ => return None,
    };
    Some(label)
}

/// A number as written, either decimal mark.
fn decimal(text: &str) -> Option<f64> {
    text.trim().replace(',', ".").parse().ok()
}

/// A frequency in kHz, as people write it in MHz.
fn mhz(khz: u32) -> String {
    format!("{:.3}", f64::from(khz) / 1000.0)
}

/// A bandwidth in Hz, in kHz as people write it.
fn bandwidth_label(hz: u32) -> String {
    let khz = f64::from(hz) / 1000.0;
    if hz.is_multiple_of(1000) {
        format!("{khz:.0} kHz")
    } else {
        format!("{khz} kHz")
    }
}

type Draft = RwSignal<Option<MeshcoreSettings>>;

/// A field of the draft, read and written.
fn field<T: Clone + Default + Send + Sync + 'static>(
    draft: Draft,
    get: impl Fn(&MeshcoreSettings) -> T + Copy + Send + Sync + 'static,
    set: impl Fn(&mut MeshcoreSettings, T) + Copy + Send + Sync + 'static,
) -> (Signal<T>, impl Fn(T) + Copy) {
    let read = Signal::derive(move || draft.with(|d| d.as_ref().map(get).unwrap_or_default()));
    let write = move |value: T| {
        draft.update(|d| {
            if let Some(d) = d {
                set(d, value);
            }
        });
    };
    (read, write)
}

/// The settings as edited, on top of those the radio has now: what was not
/// edited of what was read before, as the radio has it now. The form goes
/// whole to the radio, and would otherwise put back what changed on it
/// meanwhile, as where meshctl told it it is.
fn rebase(
    before: &MeshcoreSettings,
    draft: &MeshcoreSettings,
    now: &MeshcoreSettings,
) -> MeshcoreSettings {
    use serde_json::{Value, to_value};
    // Field by field, but where it is goes whole: half of it, edited, is
    // not another place.
    fn three_way(before: &Value, draft: &Value, now: &Value, whole: bool) -> Value {
        if draft == before {
            return now.clone();
        }
        match (before, draft, now) {
            (Value::Object(b), Value::Object(d), Value::Object(n)) if !whole => Value::Object(
                d.iter()
                    .map(|(key, value)| {
                        let at = |of: &serde_json::Map<String, Value>| {
                            of.get(key).cloned().unwrap_or(Value::Null)
                        };
                        let merged = three_way(&at(b), value, &at(n), key == "position");
                        (key.clone(), merged)
                    })
                    .collect(),
            ),
            _ => draft.clone(),
        }
    }
    let (Ok(b), Ok(d), Ok(n)) = (to_value(before), to_value(draft), to_value(now)) else {
        return draft.clone();
    };
    serde_json::from_value(three_way(&b, &d, &n, false)).unwrap_or_else(|_| draft.clone())
}

/// A number of the draft, as written, in a row of its own: set once it
/// reads as `parse` takes it, and gone where the radio has none. What is
/// written follows the draft as it changes otherwise, undone or read anew.
fn number_row<T>(
    draft: Draft,
    title: AnyView,
    hint: AnyView,
    get: fn(&MeshcoreSettings) -> Option<T>,
    set: fn(&mut MeshcoreSettings, T),
    parse: fn(&str) -> Option<T>,
) -> impl IntoView
where
    T: Clone + PartialEq + ToString + Send + Sync + 'static,
{
    let value = Signal::derive(move || draft.with(|d| d.as_ref().and_then(get)));
    let text = RwSignal::new(
        value
            .get_untracked()
            .map_or_else(String::new, |v| v.to_string()),
    );
    Effect::new(move |_| {
        let now = value.get();
        if now.is_some() && parse(&text.get_untracked()) != now {
            text.set(now.map_or_else(String::new, |v| v.to_string()));
        }
    });
    view! {
        <div class:gone=move || value.get().is_none()>
            <Row title hint>
                <input
                    class="pref-control"
                    inputmode="decimal"
                    prop:value=move || text.get()
                    on:input=move |ev| {
                        let written = event_target_value(&ev);
                        if let Some(v) = parse(&written) {
                            draft.update(|d| {
                                if let Some(d) = d {
                                    set(d, v);
                                }
                            });
                        }
                        text.set(written);
                    }
                />
            </Row>
        </div>
    }
}

/// A switch of the draft in a row of its own, gone where the radio has
/// none.
fn switch_row(
    draft: Draft,
    title: AnyView,
    hint: AnyView,
    label: Signal<String>,
    get: fn(&MeshcoreSettings) -> Option<bool>,
    set: fn(&mut MeshcoreSettings, bool),
) -> impl IntoView {
    let value = Signal::derive(move || draft.with(|d| d.as_ref().and_then(get)));
    let on = Signal::derive(move || value.get() == Some(true));
    view! {
        <div class:gone=move || value.get().is_none()>
            <Row title hint>
                <div class="pref-control switch-control">
                    <Switch
                        on
                        label
                        flip=move |_| {
                            let flipped = !on.get_untracked();
                            draft.update(|d| {
                                if let Some(d) = d {
                                    set(d, flipped);
                                }
                            });
                        }
                    />
                </div>
            </Row>
        </div>
    }
}

/// A whole number, as written.
fn whole<T: std::str::FromStr>(text: &str) -> Option<T> {
    text.trim().parse().ok()
}

/// A setting in a row: what it is and a word on it, and its control.
#[component]
fn Row(title: AnyView, hint: AnyView, children: Children) -> impl IntoView {
    view! {
        <div class="pref-row">
            <div class="pref-what">
                <span class="pref-title">{title}</span>
                <span class="dim">{hint}</span>
            </div>
            {children()}
        </div>
    }
}

/// A MeshCore radio's settings, by tabs; or its channels alone, with no
/// other tab to go to, as a phone's list of chats opens them.
#[component]
pub fn MeshcoreSettingsView(#[prop(optional)] channels: bool) -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let loaded = RwSignal::new(None::<MeshcoreSettings>);
    let draft: Draft = RwSignal::new(None);
    let notice = RwSignal::new(None::<Result<(), (Failure, Option<String>)>>);
    // Said until the tab changes or it is saved again: the radio is read
    // back at once, which would take it away before it is seen.
    let busy = RwSignal::new(false);
    // Its channels alone, of a tab of their own: the one kept, where the
    // settings open, stays as it was.
    let tab = if channels {
        RwSignal::new(MeshcoreTab::Channels)
    } else {
        live.meshcore_tab
    };

    // Read on opening, and again each time the radio is read: after a change
    // above all. What is being edited stays, unless nothing was.
    Effect::new(move |_| {
        live.synced.track();
        let Some(radio) = live.selected.get() else {
            return;
        };
        spawn_local(async move {
            if let Ok(read) = daemon::meshcore_settings(radio).await
                && live.selected.get_untracked() == Some(radio)
            {
                // The page perhaps gone by then.
                let Some(before) = loaded.try_get_untracked() else {
                    return;
                };
                // What is being edited stays; the rest, as read now.
                let _ = draft.try_update(|d| {
                    *d = Some(match (d.as_ref(), before.as_ref()) {
                        (Some(edited), Some(before)) => rebase(before, edited, &read),
                        _ => read.clone(),
                    });
                });
                let _ = loaded.try_set(Some(read));
            }
        });
    });

    let dirty = Signal::derive(move || {
        loaded.with(|l| draft.with(|d| l.is_some() && d.is_some() && l != d))
    });
    let edited = move |this: MeshcoreTab| {
        loaded.with(|l| draft.with(|d| matches!((l, d), (Some(l), Some(d)) if differs(this, l, d))))
    };
    let save = move || {
        let (Some(radio), Some(wanted), Some(before)) = (
            live.selected.get_untracked(),
            draft.get_untracked(),
            loaded.get_untracked(),
        ) else {
            return;
        };
        // Another frequency or modulation leaves it hearing only those on
        // the same: said before, not after.
        let moved = (
            wanted.frequency,
            wanted.bandwidth,
            wanted.spreading_factor,
            wanted.coding_rate,
        ) != (
            before.frequency,
            before.bandwidth,
            before.spreading_factor,
            before.coding_rate,
        );
        if moved {
            let sure = web_sys::window()
                .and_then(|w| {
                    w.confirm_with_message(t_string!(i18n, mc_radio_confirm))
                        .ok()
                })
                .unwrap_or(false);
            if !sure {
                return;
            }
        }
        busy.set(true);
        notice.set(None);
        spawn_local(async move {
            // On what the radio has now, not on what it had when read.
            let edited = wanted.clone();
            let wanted = match daemon::meshcore_settings(radio).await {
                Ok(now) => rebase(&before, &wanted, &now),
                Err(_) => wanted,
            };
            let done = daemon::set_meshcore_settings(radio, &wanted).await;
            if done.is_ok() {
                // Unless edited again meanwhile.
                let _ = draft.try_update(|d| {
                    if d.as_ref() == Some(&edited) {
                        *d = Some(wanted.clone());
                    }
                });
                let _ = loaded.try_set(Some(wanted));
            }
            let _ = notice.try_set(Some(done));
            let _ = busy.try_set(false);
        });
    };
    let undo = move || draft.set(loaded.get_untracked());

    let notice_view = move || {
        notice.get().map(|outcome| match outcome {
            Ok(()) => view! { <p class="card note">{t!(i18n, mc_applied)}</p> }.into_any(),
            // Which, where the daemon says one this form shows.
            Err((Failure::Rejected(ErrorCode::InvalidSettings), setting)) => {
                match setting.as_deref().and_then(|s| setting_label(i18n, s)) {
                    Some(label) => {
                        let said =
                            t_string!(i18n, settings_invalid_one).replace("{setting}", &label);
                        view! { <p class="card note bad">{said}</p> }.into_any()
                    }
                    None => view! {
                        <p class="card note bad">{t!(i18n, settings_invalid)}</p>
                    }
                    .into_any(),
                }
            }
            Err((Failure::Rejected(ErrorCode::RadioDidNotAnswer), _)) => view! {
                <p class="card note bad">{t!(i18n, settings_no_answer)}</p>
            }
            .into_any(),
            Err(_) => view! { <p class="card note bad">{t!(i18n, error_failed)}</p> }.into_any(),
        })
    };

    let tabs = TABS
        .into_iter()
        .map(|this| {
            let label = move || match this {
                MeshcoreTab::User => t_string!(i18n, settings_tab_user).to_string(),
                MeshcoreTab::Radio => t_string!(i18n, mc_tab_radio).to_string(),
                MeshcoreTab::Channels => t_string!(i18n, settings_tab_channels).to_string(),
                MeshcoreTab::Device => t_string!(i18n, settings_tab_device).to_string(),
            };
            view! {
                <button
                    type="button"
                    role="tab"
                    data-label=label
                    class:on=move || tab.get() == this
                    class:edited=move || edited(this)
                    aria-selected=move || (tab.get() == this).to_string()
                    on:click=move |_| {
                        tab.set(this);
                        notice.set(None);
                    }
                >
                    {label}
                </button>
            }
        })
        .collect_view();
    let at = Memo::new(move |_| TABS.iter().position(|t| *t == tab.get()).unwrap_or(0));
    let strip = NodeRef::<leptos::html::Div>::new();
    let pill = crate::preferences::slide(strip, at);

    // The device tab's sections, as a Meshtastic radio's.
    let part = live.meshcore_part;
    let part_edited = move |this: DevicePart| {
        loaded.with(|l| {
            draft.with(|d| matches!((l, d), (Some(l), Some(d)) if part_differs(this, l, d)))
        })
    };
    let parts = move || {
        PARTS
            .into_iter()
            .map(|this| {
                let label = move || {
                    let locale = i18n.get_locale();
                    match this {
                        DevicePart::Device => crate::names::section(locale, "device"),
                        DevicePart::Wifi => t_string!(i18n, mc_wifi).to_string(),
                        DevicePart::Contacts => t_string!(i18n, mc_section_contacts).to_string(),
                        DevicePart::Sharing => t_string!(i18n, mc_section_sharing).to_string(),
                        DevicePart::Advanced => t_string!(i18n, mc_tab_advanced).to_string(),
                        DevicePart::Backups => crate::names::section(locale, "backups"),
                        DevicePart::Actions => crate::names::section(locale, "actions"),
                    }
                };
                view! {
                    <button
                        type="button"
                        class:on=move || part.get() == this
                        on:click=move |_| {
                            part.set(this);
                            notice.set(None);
                        }
                    >
                        <span class="state none"></span>
                        <span class="label">{label}</span>
                        <span class="edited" class:gone=move || !part_edited(this)>
                            "✎"
                        </span>
                    </button>
                }
            })
            .collect_view()
    };

    // Built again only as the tab changes, not as anything in it is typed.
    let has_draft = Memo::new(move |_| draft.with(Option::is_some));
    let body = move || {
        let this = tab.get();
        if !has_draft.get() {
            return ().into_any();
        }
        let bar = move || {
            view! {
                <SaveBar
                    dirty
                    busy=Signal::derive(move || busy.get())
                    save=save
                    undo=undo
                />
            }
        };
        match this {
            MeshcoreTab::User => view! { <UserTab draft /> {bar()} }.into_any(),
            MeshcoreTab::Radio => view! { <RadioTab draft /> {bar()} }.into_any(),
            // Each channel saved on its own, as it is edited.
            MeshcoreTab::Channels => {
                view! { <crate::meshcore_channels::MeshcoreChannelsTab /> }.into_any()
            }
            MeshcoreTab::Device => view! {
                <div class="sections-tab">
                    <nav class="section-list">{parts()}</nav>
                    // Drawn anew for each section.
                    <div class="section-panel">
                        {move || match part.get() {
                            DevicePart::Device => view! { <DeviceTab draft /> {bar()} }.into_any(),
                            // Saved on its own, as its console takes it.
                            DevicePart::Wifi => {
                                view! { <crate::meshcore_wifi::MeshcoreWifiTab /> }.into_any()
                            }
                            DevicePart::Backups => view! {
                                <crate::backups::BackupsPanel meshcore=true />
                            }
                            .into_any(),
                            DevicePart::Actions => view! {
                                <crate::node_actions::ActionsPanel meshcore=true />
                            }
                            .into_any(),
                            this => view! { <AdvancedTab draft part=this /> {bar()} }.into_any(),
                        }}
                    </div>
                </div>
            }
            .into_any(),
        }
    };

    view! {
        <div class="node-settings">
            <div
                class="segmented fitted settings-tabs"
                class:gone=channels
                role="tablist"
                node_ref=strip
                style=move || format!("--n: {}; --at: {}; {}", TABS.len(), at.get(), pill.get())
            >
                {tabs}
            </div>
            {notice_view}
            <div class="settings">{body}</div>
        </div>
    }
}

#[component]
fn UserTab(draft: Draft) -> impl IntoView {
    let i18n = use_i18n();
    let (name, set_name) = field(draft, |d| d.name.clone(), |d, v| d.name = v);
    let (position, set_position) = field(draft, |d| d.position, |d, v| d.position = v);
    let (gps, set_gps) = field(draft, |d| d.gps, |d, v| d.gps = v);
    let gps_on = Signal::derive(move || gps.get() == Some(true));
    // Each coordinate as written, so that half a number is not lost; the
    // position changes once both read, and goes once both are empty.
    let latitude = RwSignal::new(
        position
            .get_untracked()
            .map_or_else(String::new, |p| written(p.latitude)),
    );
    let longitude = RwSignal::new(
        position
            .get_untracked()
            .map_or_else(String::new, |p| written(p.longitude)),
    );
    // As the radio says anew, as its GPS moves it, or undone: what is
    // written follows, unless it already reads as that.
    Effect::new(move |_| {
        let now = position.get();
        let (lat, lon) = (latitude.get_untracked(), longitude.get_untracked());
        let reads = coordinate(&lat)
            .zip(coordinate(&lon))
            .map(|(latitude, longitude)| MeshcorePosition {
                latitude,
                longitude,
            });
        let empty = lat.trim().is_empty() && lon.trim().is_empty();
        let same = match now {
            Some(now) => reads.is_some_and(|r| {
                written(r.latitude) == written(now.latitude)
                    && written(r.longitude) == written(now.longitude)
            }),
            None => empty,
        };
        if !same {
            latitude.set(now.map_or_else(String::new, |p| written(p.latitude)));
            longitude.set(now.map_or_else(String::new, |p| written(p.longitude)));
        }
    });
    let put = move || {
        let (lat, lon) = (latitude.get_untracked(), longitude.get_untracked());
        if lat.trim().is_empty() && lon.trim().is_empty() {
            set_position(None);
        } else if let (Some(latitude), Some(longitude)) = (coordinate(&lat), coordinate(&lon)) {
            set_position(Some(MeshcorePosition {
                latitude,
                longitude,
            }));
        }
    };
    view! {
        <div class="preferences">
            <Row title=t!(i18n, mc_name).into_any() hint=t!(i18n, mc_name_hint).into_any()>
                <input
                    class="pref-control"
                    maxlength="31"
                    prop:value=name
                    on:input=move |ev| set_name(event_target_value(&ev))
                />
            </Row>
            // Its GPS, on a radio with one: then it says where the radio is.
            {move || {
                gps.get()
                    .map(|_| {
                        view! {
                            <Row title=t!(i18n, mc_gps).into_any() hint=t!(i18n, mc_gps_hint).into_any()>
                                <div class="pref-control switch-control">
                                    <Switch
                                        on=gps_on
                                        label=Signal::derive(move || t_string!(i18n, mc_gps).to_owned())
                                        flip=move |_| set_gps(Some(!gps_on.get_untracked()))
                                    />
                                </div>
                            </Row>
                        }
                    })
            }}
            <Row
                title=t!(i18n, mc_position).into_any()
                hint=view! {
                    {move || {
                        if gps_on.get() {
                            t_string!(i18n, mc_position_gps)
                        } else {
                            t_string!(i18n, mc_position_hint)
                        }
                    }}
                }
                    .into_any()
            >
                <PositionInputs latitude longitude changed=move |()| put() disabled=gps_on />
            </Row>
            // How its GPS looks, while it is on.
            <div class:gone=move || !gps_on.get()>
                {number_row(
                    draft,
                    t!(i18n, mc_gps_period).into_any(),
                    t!(i18n, mc_gps_period_hint).into_any(),
                    |d| d.gps_period,
                    |d, v| d.gps_period = Some(v),
                    whole,
                )}
                {number_row(
                    draft,
                    t!(i18n, mc_gps_first_fix).into_any(),
                    t!(i18n, mc_gps_first_fix_hint).into_any(),
                    |d| d.gps_first_fix,
                    |d, v| d.gps_first_fix = Some(v),
                    whole,
                )}
            </div>
        </div>
    }
}

/// Its Bluetooth, where it has it, its buzzer and its battery reading.
#[component]
fn DeviceTab(draft: Draft) -> impl IntoView {
    let i18n = use_i18n();
    let bluetooth =
        Signal::derive(move || draft.with(|d| d.as_ref().and_then(|d| d.bluetooth.clone())));
    let ble_name = RwSignal::new(
        bluetooth
            .get_untracked()
            .map_or_else(String::new, |b| b.name),
    );
    let pin = RwSignal::new(
        bluetooth
            .get_untracked()
            .map_or_else(String::new, |b| pin_written(b.pin)),
    );
    // As read anew or undone, unless what is written already reads so.
    Effect::new(move |_| {
        if let Some(now) = bluetooth.get() {
            if ble_name.get_untracked().trim() != now.name {
                ble_name.set(now.name.clone());
            }
            if pin_read(&pin.get_untracked()) != Some(now.pin) {
                pin.set(pin_written(now.pin));
            }
        }
    });
    let put_bluetooth = move |edit: &dyn Fn(&mut meshctl_api::MeshcoreBluetooth)| {
        draft.update(|d| {
            if let Some(b) = d.as_mut().and_then(|d| d.bluetooth.as_mut()) {
                edit(b);
            }
        });
    };
    let nothing = move || {
        draft.with(|d| {
            d.as_ref().is_some_and(|d| {
                d.bluetooth.is_none() && d.buzzer.is_none() && d.adc_multiplier.is_none()
            })
        })
    };
    view! {
        <div class="preferences">
            <p class="hint" class:gone=move || !nothing()>{t!(i18n, mc_device_none)}</p>
            <div class:gone=move || bluetooth.get().is_none()>
                <Row title=t!(i18n, mc_ble_name).into_any() hint=t!(i18n, mc_ble_name_hint).into_any()>
                    <input
                        class="pref-control"
                        maxlength="31"
                        prop:value=move || ble_name.get()
                        on:input=move |ev| {
                            let written = event_target_value(&ev);
                            let name = written.trim().to_owned();
                            put_bluetooth(&move |b| b.name.clone_from(&name));
                            ble_name.set(written);
                        }
                    />
                </Row>
                <Row title=t!(i18n, mc_ble_pin).into_any() hint=t!(i18n, mc_ble_pin_hint).into_any()>
                    <input
                        class="pref-control"
                        inputmode="numeric"
                        maxlength="6"
                        placeholder=move || t_string!(i18n, mc_ble_pin_default)
                        prop:value=move || pin.get()
                        on:input=move |ev| {
                            let written = event_target_value(&ev);
                            if let Some(read) = pin_read(&written) {
                                put_bluetooth(&move |b| b.pin = read);
                            }
                            pin.set(written);
                        }
                    />
                </Row>
            </div>
            {switch_row(
                draft,
                t!(i18n, mc_buzzer).into_any(),
                t!(i18n, mc_buzzer_hint).into_any(),
                Signal::derive(move || t_string!(i18n, mc_buzzer).to_owned()),
                |d| d.buzzer,
                |d, v| d.buzzer = Some(v),
            )}
            {number_row(
                draft,
                t!(i18n, mc_adc_multiplier).into_any(),
                t!(i18n, mc_adc_multiplier_hint).into_any(),
                |d| d.adc_multiplier,
                |d, v| d.adc_multiplier = Some(v),
                decimal,
            )}
        </div>
    }
}

/// A Bluetooth PIN as written: empty for the one it is built with.
fn pin_written(pin: u32) -> String {
    if pin == 0 {
        String::new()
    } else {
        format!("{pin:06}")
    }
}

/// A Bluetooth PIN as read: empty is 0, the one it is built with; else
/// six digits.
fn pin_read(text: &str) -> Option<u32> {
    let text = text.trim();
    if text.is_empty() {
        return Some(0);
    }
    (text.len() == 6)
        .then(|| text.parse().ok())
        .flatten()
        .filter(|pin| *pin >= 100_000)
}

#[component]
fn RadioTab(draft: Draft) -> impl IntoView {
    let i18n = use_i18n();
    let (frequency, set_frequency) = field(draft, |d| d.frequency, |d, v| d.frequency = v);
    let (bandwidth, set_bandwidth) = field(draft, |d| d.bandwidth, |d, v| d.bandwidth = v);
    let (sf, set_sf) = field(draft, |d| d.spreading_factor, |d, v| d.spreading_factor = v);
    let (cr, set_cr) = field(draft, |d| d.coding_rate, |d, v| d.coding_rate = v);
    let (power, set_power) = field(draft, |d| d.tx_power, |d, v| d.tx_power = v);
    let (max_power, _) = field(draft, |d| d.max_tx_power, |_, _: u8| {});
    let (repeat, set_repeat) = field(draft, |d| d.repeat, |d, v| d.repeat = v);
    let (scopes, _) = field(draft, |d| d.scopes, |_, _: bool| {});
    let (scope, set_scope) = field(
        draft,
        |d| d.default_scope.clone(),
        |d, v| d.default_scope = v,
    );
    let (repeat_on, _) = field(draft, move |d| frequencies_words(d, "o"), |_, _: String| {});
    // The region as written, `#` and all; kept without it.
    let region = RwSignal::new(
        draft
            .with_untracked(|d| d.as_ref().and_then(|d| d.default_scope.clone()))
            .map_or_else(String::new, |name| format!("#{name}")),
    );
    // A region found, picked: written as typed, `#` and all.
    let pick_region = move |name: Option<String>| {
        region.set(name.as_ref().map_or_else(String::new, |n| format!("#{n}")));
        set_scope(name);
    };
    // The frequency as written, read into kHz once it is a number.
    let typed = RwSignal::new(mhz(frequency.get_untracked()));
    let bandwidths = move || {
        let mut all = BANDWIDTHS.to_vec();
        let now = bandwidth.get_untracked();
        if !all.contains(&now) {
            all.push(now);
            all.sort_unstable();
        }
        all
    };
    view! {
        <div class="preferences">
            <Row title=t!(i18n, mc_frequency).into_any() hint=t!(i18n, mc_frequency_hint).into_any()>
                <span class="pref-control mc-unit">
                    <input
                        inputmode="decimal"
                        prop:value=move || typed.get()
                        on:input=move |ev| {
                            let text = event_target_value(&ev);
                            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                            if let Ok(mhz) = text.trim().replace(',', ".").parse::<f64>()
                                && mhz > 0.0
                            {
                                set_frequency((mhz * 1000.0).round() as u32);
                            }
                            typed.set(text);
                        }
                    />
                    <span class="dim">"MHz"</span>
                </span>
            </Row>
            <Row title=t!(i18n, mc_bandwidth).into_any() hint=t!(i18n, mc_bandwidth_hint).into_any()>
                <select
                    class="pref-control"
                    on:change=move |ev| {
                        if let Ok(hz) = event_target_value(&ev).parse() {
                            set_bandwidth(hz);
                        }
                    }
                >
                    {bandwidths()
                        .into_iter()
                        .map(|hz| {
                            view! {
                                <option value=hz.to_string() selected=move || bandwidth.get() == hz>
                                    {bandwidth_label(hz)}
                                </option>
                            }
                        })
                        .collect_view()}
                </select>
            </Row>
            <Row title=t!(i18n, mc_sf).into_any() hint=t!(i18n, mc_sf_hint).into_any()>
                <select
                    class="pref-control"
                    on:change=move |ev| {
                        if let Ok(v) = event_target_value(&ev).parse() {
                            set_sf(v);
                        }
                    }
                >
                    {(5..=12u8)
                        .map(|v| {
                            view! {
                                <option value=v.to_string() selected=move || sf.get() == v>
                                    {format!("SF{v}")}
                                </option>
                            }
                        })
                        .collect_view()}
                </select>
            </Row>
            <Row title=t!(i18n, mc_cr).into_any() hint=t!(i18n, mc_cr_hint).into_any()>
                <select
                    class="pref-control"
                    on:change=move |ev| {
                        if let Ok(v) = event_target_value(&ev).parse() {
                            set_cr(v);
                        }
                    }
                >
                    {(5..=8u8)
                        .map(|v| {
                            view! {
                                <option value=v.to_string() selected=move || cr.get() == v>
                                    {format!("4/{v}")}
                                </option>
                            }
                        })
                        .collect_view()}
                </select>
            </Row>
            <Row
                title=t!(i18n, mc_tx_power).into_any()
                hint=view! {
                    {move || t_string!(i18n, mc_tx_power_hint).replace("{max}", &max_power.get().to_string())}
                }
                .into_any()
            >
                <span class="pref-control mc-unit">
                    <span class="number-field">
                        <input
                            type="number"
                            min="-9"
                            max=move || max_power.get().to_string()
                            prop:value=move || power.get().to_string()
                            on:change=move |ev| {
                                if let Ok(dbm) = event_target_value(&ev).trim().parse::<i8>() {
                                    set_power(dbm);
                                }
                            }
                        />
                        <crate::stepper::Stepper />
                    </span>
                    <span class="dim">"dBm"</span>
                </span>
            </Row>
            // Only where the firmware has it.
            <div class:gone=move || !scopes.get()>
                <Row title=t!(i18n, mc_scope).into_any() hint=t!(i18n, mc_scope_hint).into_any()>
                    <input
                        class="pref-control"
                        maxlength="31"
                        placeholder="#galicia"
                        prop:value=move || region.get()
                        on:input=move |ev| {
                            let text = event_target_value(&ev);
                            let name = text.trim();
                            let name = name.strip_prefix('#').unwrap_or(name).trim();
                            set_scope((!name.is_empty()).then(|| name.to_owned()));
                            region.set(text);
                        }
                    />
                </Row>
                <crate::meshcore_regions::RegionFinder
                    scope
                    pick=pick_region
                />
            </div>
            <div class:gone=move || repeat.get().is_none()>
                <Row
                    title=t!(i18n, mc_repeat).into_any()
                    hint=view! { {move || t_string!(i18n, mc_repeat_hint).replace("{frequencies}", &repeat_on.get())} }.into_any()
                >
                    <div class="pref-control switch-control">
                        <Switch
                            on=Signal::derive(move || repeat.get().unwrap_or(false))
                            label=Signal::derive(move || t_string!(i18n, mc_repeat).to_owned())
                            flip=move |_| set_repeat(repeat.get_untracked().map(|on| !on))
                        />
                    </div>
                </Row>
            </div>
        </div>
    }
}

#[component]
fn AdvancedTab(draft: Draft, part: DevicePart) -> impl IntoView {
    let i18n = use_i18n();
    let (manual, set_manual) = field(
        draft,
        |d| d.manual_add_contacts,
        |d, v| d.manual_add_contacts = v,
    );
    let (share, set_share) = field(draft, |d| d.share_position, |d, v| d.share_position = v);
    let (acks, set_acks) = field(draft, |d| d.multi_acks, |d, v| d.multi_acks = v);
    let (hash, set_hash) = field(draft, |d| d.path_hash_bytes, |d, v| d.path_hash_bytes = v);
    let (add, set_add) = field(draft, |d| d.auto_add, |d, v| d.auto_add = v);
    let (tuning, set_tuning) = field(draft, |d| d.tuning, |d, v| d.tuning = v);
    // A change to auto-add, on the one it has.
    let change_add = move |edit: fn(&mut MeshcoreAutoAdd)| {
        if let Some(mut now) = add.get_untracked() {
            edit(&mut now);
            set_add(Some(now));
        }
    };
    let kind = move |label: fn(leptos_i18n::I18nContext<crate::i18n::Locale>) -> &'static str,
                     on: fn(&MeshcoreAutoAdd) -> bool,
                     flip: fn(&mut MeshcoreAutoAdd)| {
        view! {
            <button
                type="button"
                class="choice"
                class:on=move || add.get().as_ref().is_some_and(on)
                on:click=move |_| change_add(flip)
            >
                {move || label(i18n)}
            </button>
        }
    };
    // The hop limits offered, and the one it has if it is another.
    let hops = move || {
        let mut all = HOPS.to_vec();
        if let Some(now) = add.get_untracked().and_then(|a| a.max_hops)
            && now > 0
            && !all.contains(&now)
        {
            all.push(now);
            all.sort_unstable();
        }
        all
    };
    let hops_label = move |n: u8| {
        if n == 1 {
            t_string!(i18n, mc_path_hop).to_owned()
        } else {
            t_string!(i18n, chat_hops).replace("{n}", &n.to_string())
        }
    };
    // Each tuning figure as written, set once it reads.
    let rx_delay = RwSignal::new(
        tuning
            .get_untracked()
            .map_or_else(String::new, |t| t.rx_delay.to_string()),
    );
    let airtime = RwSignal::new(
        tuning
            .get_untracked()
            .map_or_else(String::new, |t| t.airtime_factor.to_string()),
    );
    let put_tuning = move || {
        if let (Some(rx_delay), Some(airtime_factor)) = (
            decimal(&rx_delay.get_untracked()),
            decimal(&airtime.get_untracked()),
        ) {
            set_tuning(Some(MeshcoreTuning {
                rx_delay,
                airtime_factor,
            }));
        }
    };
    // Who it answers each kind of telemetry to.
    let telemetry = move |get: fn(&MeshcoreSettings) -> TelemetryShare,
                          set: fn(&mut MeshcoreSettings, TelemetryShare)| {
        let (value, put) = field(
            draft,
            move |d| Some(get(d)),
            move |d, v: Option<TelemetryShare>| {
                if let Some(v) = v {
                    set(d, v);
                }
            },
        );
        let code = |share: TelemetryShare| match share {
            TelemetryShare::Nobody => "nobody",
            TelemetryShare::Allowed => "allowed",
            TelemetryShare::Anyone => "anyone",
        };
        view! {
            <select
                class="pref-control"
                on:change=move |ev| {
                    let share = match event_target_value(&ev).as_str() {
                        "nobody" => TelemetryShare::Nobody,
                        "allowed" => TelemetryShare::Allowed,
                        _ => TelemetryShare::Anyone,
                    };
                    put(Some(share));
                }
            >
                {[TelemetryShare::Nobody, TelemetryShare::Allowed, TelemetryShare::Anyone]
                    .into_iter()
                    .map(|share| {
                        let label = move || match share {
                            TelemetryShare::Nobody => t_string!(i18n, mc_share_nobody),
                            TelemetryShare::Allowed => t_string!(i18n, mc_share_allowed),
                            TelemetryShare::Anyone => t_string!(i18n, mc_share_anyone),
                        };
                        view! {
                            <option value=code(share) selected=move || value.get() == Some(share)>
                                {label}
                            </option>
                        }
                    })
                    .collect_view()}
            </select>
        }
    };
    view! {
        <div class="preferences">
            <div class:gone=part != DevicePart::Contacts>
            <Row title=t!(i18n, mc_manual_add).into_any() hint=t!(i18n, mc_manual_add_hint).into_any()>
                <div class="pref-control switch-control">
                    <Switch
                        on=manual
                        label=Signal::derive(move || t_string!(i18n, mc_manual_add).to_owned())
                        flip=move |_| set_manual(!manual.get_untracked())
                    />
                </div>
            </Row>
            // Which kinds it adds even so, with contacts added by hand.
            <div class:gone=move || !manual.get() || add.get().is_none()>
                <Row title=t!(i18n, mc_autoadd_kinds).into_any() hint=t!(i18n, mc_autoadd_kinds_hint).into_any()>
                    <div class="pref-control kinds-box">
                    <div class="flag-chips kinds">
                        {kind(|i18n| t_string!(i18n, mc_kind_companions), |a| a.companions, |a| a.companions = !a.companions)}
                        {kind(|i18n| t_string!(i18n, mc_kind_repeaters), |a| a.repeaters, |a| a.repeaters = !a.repeaters)}
                        {kind(|i18n| t_string!(i18n, mc_kind_rooms), |a| a.rooms, |a| a.rooms = !a.rooms)}
                        {kind(|i18n| t_string!(i18n, mc_kind_sensors), |a| a.sensors, |a| a.sensors = !a.sensors)}
                    </div>
                    </div>
                </Row>
            </div>
            <div class:gone=move || add.get().is_none()>
                <Row title=t!(i18n, mc_autoadd_hops).into_any() hint=t!(i18n, mc_autoadd_hops_hint).into_any()>
                    <select
                        class="pref-control"
                        on:change=move |ev| {
                            let value = event_target_value(&ev);
                            if let Some(mut now) = add.get_untracked() {
                                now.max_hops = value.parse().ok();
                                set_add(Some(now));
                            }
                        }
                    >
                        <option value="any" selected=move || add.get().is_some_and(|a| a.max_hops.is_none())>
                            {move || t_string!(i18n, mc_hops_any)}
                        </option>
                        <option value="0" selected=move || add.get().is_some_and(|a| a.max_hops == Some(0))>
                            {move || t_string!(i18n, mc_hops_direct)}
                        </option>
                        {hops()
                            .into_iter()
                            .map(|n| {
                                view! {
                                    <option value=n.to_string() selected=move || add.get().is_some_and(|a| a.max_hops == Some(n))>
                                        {move || hops_label(n)}
                                    </option>
                                }
                            })
                            .collect_view()}
                    </select>
                </Row>
                <Row title=t!(i18n, mc_overwrite).into_any() hint=t!(i18n, mc_overwrite_hint).into_any()>
                    <div class="pref-control switch-control">
                        <Switch
                            on=Signal::derive(move || add.get().is_some_and(|a| a.overwrite_oldest))
                            label=Signal::derive(move || t_string!(i18n, mc_overwrite).to_owned())
                            flip=move |_| change_add(|a| a.overwrite_oldest = !a.overwrite_oldest)
                        />
                    </div>
                </Row>
            </div>
            </div>
            <div class:gone=part != DevicePart::Sharing>
            <Row title=t!(i18n, mc_share_position).into_any() hint=t!(i18n, mc_share_position_hint).into_any()>
                <div class="pref-control switch-control">
                    <Switch
                        on=share
                        label=Signal::derive(move || t_string!(i18n, mc_share_position).to_owned())
                        flip=move |_| set_share(!share.get_untracked())
                    />
                </div>
            </Row>
            <Row title=t!(i18n, mc_telemetry_base).into_any() hint=t!(i18n, mc_telemetry_base_hint).into_any()>
                {telemetry(|d| d.telemetry.base, |d, v| d.telemetry.base = v)}
            </Row>
            <Row title=t!(i18n, mc_telemetry_location).into_any() hint=t!(i18n, mc_telemetry_location_hint).into_any()>
                {telemetry(|d| d.telemetry.location, |d, v| d.telemetry.location = v)}
            </Row>
            <Row title=t!(i18n, mc_telemetry_environment).into_any() hint=t!(i18n, mc_telemetry_environment_hint).into_any()>
                {telemetry(|d| d.telemetry.environment, |d, v| d.telemetry.environment = v)}
            </Row>
            </div>
            <div class:gone=part != DevicePart::Advanced>
            <Row title=t!(i18n, mc_multi_acks).into_any() hint=t!(i18n, mc_multi_acks_hint).into_any()>
                <div class="pref-control switch-control">
                    <Switch
                        on=acks
                        label=Signal::derive(move || t_string!(i18n, mc_multi_acks).to_owned())
                        flip=move |_| set_acks(!acks.get_untracked())
                    />
                </div>
            </Row>
            <div class:gone=move || hash.get().is_none()>
                <Row title=t!(i18n, mc_hash).into_any() hint=t!(i18n, mc_hash_hint).into_any()>
                    <select
                        class="pref-control"
                        on:change=move |ev| set_hash(event_target_value(&ev).parse().ok())
                    >
                        {(1..=3u8)
                            .map(|n| {
                                view! {
                                    <option value=n.to_string() selected=move || hash.get() == Some(n)>
                                        {move || {
                                            if n == 1 {
                                                t_string!(i18n, mc_hash_byte).to_owned()
                                            } else {
                                                // As many hops as fit in its 64 bytes, by
                                                // a count of six bits.
                                                t_string!(i18n, mc_hash_bytes)
                                                    .replace("{n}", &n.to_string())
                                                    .replace("{hops}", &(64 / n).min(63).to_string())
                                            }
                                        }}
                                    </option>
                                }
                            })
                            .collect_view()}
                    </select>
                </Row>
            </div>
            <div class:gone=move || tuning.get().is_none()>
                <Row title=t!(i18n, mc_rx_delay).into_any() hint=t!(i18n, mc_rx_delay_hint).into_any()>
                    <input
                        class="pref-control"
                        inputmode="decimal"
                        prop:value=move || rx_delay.get()
                        on:input=move |ev| {
                            rx_delay.set(event_target_value(&ev));
                            put_tuning();
                        }
                    />
                </Row>
                <Row title=t!(i18n, mc_airtime).into_any() hint=t!(i18n, mc_airtime_hint).into_any()>
                    <input
                        class="pref-control"
                        inputmode="decimal"
                        prop:value=move || airtime.get()
                        on:input=move |ev| {
                            airtime.set(event_target_value(&ev));
                            put_tuning();
                        }
                    />
                </Row>
            </div>
            // What only its console tells, where it has it.
            {number_row(
                draft,
                t!(i18n, mc_tx_delay).into_any(),
                t!(i18n, mc_tx_delay_hint).into_any(),
                |d| d.tx_delay,
                |d, v| d.tx_delay = Some(v),
                decimal,
            )}
            {number_row(
                draft,
                t!(i18n, mc_direct_tx_delay).into_any(),
                t!(i18n, mc_direct_tx_delay_hint).into_any(),
                |d| d.direct_tx_delay,
                |d, v| d.direct_tx_delay = Some(v),
                decimal,
            )}
            {switch_row(
                draft,
                t!(i18n, mc_cad).into_any(),
                t!(i18n, mc_cad_hint).into_any(),
                Signal::derive(move || t_string!(i18n, mc_cad).to_owned()),
                |d| d.cad,
                |d, v| d.cad = Some(v),
            )}
            {number_row(
                draft,
                t!(i18n, mc_interference).into_any(),
                t!(i18n, mc_interference_hint).into_any(),
                |d| d.interference,
                |d, v| d.interference = Some(v),
                whole,
            )}
            {number_row(
                draft,
                t!(i18n, mc_agc_reset).into_any(),
                t!(i18n, mc_agc_reset_hint).into_any(),
                |d| d.agc_reset,
                |d, v| d.agc_reset = Some(v),
                whole,
            )}
            {switch_row(
                draft,
                t!(i18n, mc_rx_gain).into_any(),
                t!(i18n, mc_rx_gain_hint).into_any(),
                Signal::derive(move || t_string!(i18n, mc_rx_gain).to_owned()),
                |d| d.rx_gain,
                |d, v| d.rx_gain = Some(v),
            )}
            </div>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use meshctl_api::{MeshcorePosition, MeshcoreTelemetry, TelemetryShare};

    fn settings() -> MeshcoreSettings {
        MeshcoreSettings {
            name: "Casa".into(),
            position: Some(MeshcorePosition {
                latitude: 43.0,
                longitude: -8.0,
            }),
            frequency: 869_618,
            bandwidth: 62_500,
            spreading_factor: 8,
            coding_rate: 8,
            tx_power: 22,
            max_tx_power: 22,
            repeat: None,
            manual_add_contacts: false,
            share_position: false,
            telemetry: MeshcoreTelemetry {
                base: TelemetryShare::Nobody,
                location: TelemetryShare::Nobody,
                environment: TelemetryShare::Nobody,
            },
            multi_acks: false,
            path_hash_bytes: None,
            default_scope: None,
            scopes: false,
            auto_add: None,
            tuning: None,
            repeat_frequencies: Vec::new(),
            gps: None,
            tx_delay: Some(0.5),
            direct_tx_delay: None,
            cad: None,
            interference: None,
            agc_reset: None,
            rx_gain: None,
            gps_period: None,
            gps_first_fix: None,
            buzzer: None,
            adc_multiplier: None,
            bluetooth: None,
        }
    }

    #[test]
    fn a_bluetooth_pin_is_six_digits_or_the_built_in_one() {
        assert_eq!(pin_read(""), Some(0));
        assert_eq!(pin_read("654321"), Some(654_321));
        assert_eq!(pin_read("12345"), None);
        assert_eq!(pin_read("012345"), None);
        assert_eq!(pin_written(0), "");
        assert_eq!(pin_written(123_456), "123456");
    }

    #[test]
    fn what_was_not_edited_is_as_the_radio_has_it_now() {
        let before = settings();
        let mut edited = before.clone();
        edited.name = "Monte".into();
        edited.telemetry.base = TelemetryShare::Anyone;
        // Meanwhile meshctl told the radio where it is, and something else
        // changed another kind of telemetry.
        let mut now = before.clone();
        now.position = Some(MeshcorePosition {
            latitude: 42.5,
            longitude: -8.5,
        });
        now.telemetry.location = TelemetryShare::Allowed;

        let rebased = rebase(&before, &edited, &now);
        assert_eq!(rebased.name, "Monte");
        assert_eq!(rebased.position, now.position);
        assert_eq!(rebased.telemetry.base, TelemetryShare::Anyone);
        assert_eq!(rebased.telemetry.location, TelemetryShare::Allowed);
    }

    #[test]
    fn a_place_edited_goes_whole() {
        let before = settings();
        let mut edited = before.clone();
        edited.position = Some(MeshcorePosition {
            latitude: 40.0,
            longitude: -8.0,
        });
        let mut now = before.clone();
        now.position = Some(MeshcorePosition {
            latitude: 42.5,
            longitude: -8.5,
        });
        assert_eq!(rebase(&before, &edited, &now).position, edited.position);
        assert_eq!(rebase(&before, &before, &now), now);
    }
}
