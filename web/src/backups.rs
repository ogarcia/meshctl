// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! Copies of the radio's own settings: made now, to download or to keep in
//! meshctl, on a schedule, and put back from a file or a copy kept, after
//! saying what that changes.

use crate::app::Live;
use crate::daemon::{self, Failure};
use crate::i18n::{Locale, t, t_string, use_i18n};
use leptos::prelude::*;
use leptos::task::spawn_local;
use meshctl_api::{
    BackupEvery, BackupIdentity, BackupPreview, BackupSchedule, Backups, ErrorCode, FieldKind,
    SettingDifference,
};
use wasm_bindgen::JsCast;

type I18n = leptos_i18n::I18nContext<Locale>;

/// A copy about to be put back: what it changes, its bytes, and what it
/// is called.
#[derive(Debug, Clone, PartialEq)]
struct Pending {
    preview: BackupPreview,
    bytes: Vec<u8>,
    name: String,
}

/// What was last done, and how it went.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Done {
    Kept,
    Restored,
}

/// The media type a copy is saved with, as its name says.
fn kind_of(name: &str) -> &'static str {
    if name.ends_with(".json") {
        "application/json"
    } else {
        "application/octet-stream"
    }
}

/// Why something went wrong, in words.
fn failed(i18n: I18n, failure: &Failure) -> String {
    match failure {
        Failure::Rejected(ErrorCode::InvalidBackup) => t_string!(i18n, backup_invalid).to_owned(),
        Failure::Rejected(ErrorCode::InvalidSettings) => {
            t_string!(i18n, settings_invalid).to_owned()
        }
        Failure::Rejected(ErrorCode::UnsupportedKind) => {
            t_string!(i18n, backup_identity_unsupported).to_owned()
        }
        other => crate::node_admin::failed(i18n, other),
    }
}

/// The bytes of a file picked.
async fn read_file(file: web_sys::File) -> Option<Vec<u8>> {
    let buffer = wasm_bindgen_futures::JsFuture::from(file.array_buffer())
        .await
        .ok()?;
    Some(js_sys::Uint8Array::new(&buffer).to_vec())
}

/// The radio's copies: made, kept, scheduled and put back.
#[component]
pub fn BackupsPanel(
    /// A MeshCore radio's: its copies are meshctl's own JSON, with its
    /// favourite contacts.
    #[prop(optional)]
    meshcore: bool,
) -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let backups = RwSignal::new(None::<Backups>);
    let busy = RwSignal::new(false);
    let outcome = RwSignal::new(None::<Result<Done, Failure>>);
    let pending = RwSignal::new(None::<Pending>);
    let identity = RwSignal::new(false);
    let picker = NodeRef::<leptos::html::Input>::new();

    let reload = move || {
        let Some(radio) = live.selected.get_untracked() else {
            return;
        };
        spawn_local(async move {
            if let Ok(read) = daemon::backups(radio).await {
                let _ = backups.try_set(Some(read));
            }
        });
    };
    Effect::new(move |_| {
        live.selected.track();
        reload();
    });

    // Something to wait for, and how it went.
    let run = move |work: std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Option<Done>, Failure>>>,
    >| {
        busy.set(true);
        outcome.set(None);
        spawn_local(async move {
            let done = work.await;
            let _ = busy.try_set(false);
            match done {
                Ok(Some(done)) => {
                    let _ = outcome.try_set(Some(Ok(done)));
                }
                Ok(None) => {}
                Err(failure) => {
                    let _ = outcome.try_set(Some(Err(failure)));
                }
            }
            reload();
        });
    };

    let download = move |_| {
        let Some(radio) = live.selected.get_untracked() else {
            return;
        };
        let title = t_string!(i18n, backup_download).to_owned();
        run(Box::pin(async move {
            let (name, bytes) = daemon::backup(radio).await?;
            crate::save::save(&name, kind_of(&name), &title, &bytes).await?;
            Ok(None)
        }));
    };
    let keep = move |_| {
        let Some(radio) = live.selected.get_untracked() else {
            return;
        };
        run(Box::pin(async move {
            daemon::keep_backup(radio).await?;
            Ok(Some(Done::Kept))
        }));
    };
    // What a copy would change, before anything is.
    let preview = move |bytes: Vec<u8>, name: String| {
        let Some(radio) = live.selected.get_untracked() else {
            return;
        };
        run(Box::pin(async move {
            let preview = daemon::backup_preview(radio, &bytes).await?;
            identity.set(false);
            let _ = pending.try_set(Some(Pending {
                preview,
                bytes,
                name,
            }));
            Ok(None)
        }));
    };
    let pick = move |_| {
        if let Some(input) = picker.get_untracked() {
            input.click();
        }
    };
    let picked = move |_| {
        let Some(input) = picker.get_untracked() else {
            return;
        };
        let Some(file) = input.files().and_then(|files| files.get(0)) else {
            return;
        };
        input.set_value("");
        let name = file.name();
        spawn_local(async move {
            if let Some(bytes) = read_file(file).await {
                preview(bytes, name);
            }
        });
    };
    let restore = move || {
        let (Some(radio), Some(copy)) = (live.selected.get_untracked(), pending.get_untracked())
        else {
            return;
        };
        let with_identity =
            identity.get_untracked() && copy.preview.identity == BackupIdentity::Other;
        let mut asked = t_string!(i18n, backup_restore_confirm).to_owned();
        if with_identity {
            asked.push_str("\n\n");
            asked.push_str(t_string!(i18n, backup_restore_confirm_identity));
        }
        asked.push_str("\n\n");
        asked.push_str(t_string!(i18n, action_confirm));
        let sure = web_sys::window()
            .and_then(|w| w.confirm_with_message(&asked).ok())
            .unwrap_or(false);
        if !sure {
            return;
        }
        run(Box::pin(async move {
            daemon::restore(radio, &copy.bytes, with_identity).await?;
            let _ = pending.try_set(None);
            Ok(Some(Done::Restored))
        }));
    };
    // Quietly: the panel shows the change at once, and is read again after
    // (fewer kept may have let some go), redrawing only what changed.
    let schedule = move |change: BackupSchedule| {
        let Some(radio) = live.selected.get_untracked() else {
            return;
        };
        backups.update(|b| {
            if let Some(b) = b {
                b.schedule = change;
            }
        });
        outcome.set(None);
        spawn_local(async move {
            if let Err(failure) = daemon::set_backup_schedule(radio, &change).await {
                let _ = outcome.try_set(Some(Err(failure)));
            }
            reload();
        });
    };
    let current = Memo::new(move |_| {
        backups
            .with(|b| b.as_ref().map(|b| b.schedule))
            .unwrap_or(BackupSchedule {
                every: BackupEvery::Never,
                keep: None,
            })
    });

    let kept = Memo::new(move |_| {
        backups.with(|b| b.as_ref().map(|b| b.kept.clone()).unwrap_or_default())
    });
    let kept_view = move || {
        let all = kept.get();
        if all.is_empty() {
            return view! { <p class="dim">{t!(i18n, backup_kept_none)}</p> }.into_any();
        }
        view! {
            <ul class="backup-list">
                {all
                    .into_iter()
                    .map(|copy| {
                        let name = copy.name.clone();
                        let (for_restore, for_download, for_remove) =
                            (name.clone(), name.clone(), name.clone());
                        let open = move |_| {
                            let Some(radio) = live.selected.get_untracked() else {
                                return;
                            };
                            let name = for_restore.clone();
                            spawn_local(async move {
                                match daemon::kept_backup(radio, &name).await {
                                    Ok(bytes) => preview(bytes, name),
                                    Err(failure) => {
                                        let _ = outcome.try_set(Some(Err(failure)));
                                    }
                                }
                            });
                        };
                        let save = move |_| {
                            let Some(radio) = live.selected.get_untracked() else {
                                return;
                            };
                            let name = for_download.clone();
                            let title = t_string!(i18n, backup_download).to_owned();
                            run(Box::pin(async move {
                                let bytes = daemon::kept_backup(radio, &name).await?;
                                crate::save::save(&name, kind_of(&name), &title, &bytes).await?;
                                Ok(None)
                            }));
                        };
                        let remove = move |_| {
                            let Some(radio) = live.selected.get_untracked() else {
                                return;
                            };
                            let sure = web_sys::window()
                                .and_then(|w| {
                                    w.confirm_with_message(t_string!(i18n, backup_remove_confirm))
                                        .ok()
                                })
                                .unwrap_or(false);
                            if !sure {
                                return;
                            }
                            let name = for_remove.clone();
                            run(Box::pin(async move {
                                daemon::remove_backup(radio, &name).await?;
                                Ok(None)
                            }));
                        };
                        let size = format!("{:.1} kB", copy.size as f64 / 1000.0);
                        view! {
                            <li>
                                <div class="backup-what">
                                    <span class="backup-when">{crate::packets::when(copy.made_at)}</span>
                                    <span class="dim">
                                        {size}
                                        {copy.scheduled.then(|| view! {
                                            " · "{t!(i18n, backup_scheduled_tag)}
                                        })}
                                    </span>
                                </div>
                                <div class="backup-actions">
                                    <button type="button" disabled=move || busy.get() on:click=open>
                                        {t!(i18n, backup_restore)}
                                    </button>
                                    <button type="button" disabled=move || busy.get() on:click=save>
                                        {t!(i18n, backup_download)}
                                    </button>
                                    <button
                                        type="button"
                                        class="danger-outline"
                                        disabled=move || busy.get()
                                        on:click=remove
                                    >
                                        {t!(i18n, backup_remove)}
                                    </button>
                                </div>
                            </li>
                        }
                    })
                    .collect_view()}
            </ul>
        }
        .into_any()
    };

    view! {
        <div class="section-head">
            <h2>{move || crate::names::section(i18n.get_locale(), "backups")}</h2>
        </div>
        <input
            node_ref=picker
            style="display: none"
            type="file"
            accept=if meshcore { ".json,application/json" } else { ".cfg" }
            on:change=picked
        />
        {move || pending.get().map(|copy| view! {
            <PreviewCard copy identity busy restore=Callback::new(move |()| restore())
                cancel=Callback::new(move |()| pending.set(None)) />
        })}
        <div class="preferences" class:gone=move || pending.with(Option::is_some)>
            <div class="pref-row">
                <div class="pref-what">
                    <span class="pref-title">{t!(i18n, backup_now)}</span>
                    <span class="dim">
                        {move || if meshcore {
                            t_string!(i18n, backup_now_hint_mc)
                        } else {
                            t_string!(i18n, backup_now_hint)
                        }}
                    </span>
                </div>
                <div class="pref-control backup-buttons">
                    <button type="button" disabled=move || busy.get() on:click=download>
                        {t!(i18n, backup_download)}
                    </button>
                    <button type="button" disabled=move || busy.get() on:click=keep>
                        {t!(i18n, backup_keep)}
                    </button>
                </div>
            </div>
            <div class="pref-row">
                <div class="pref-what">
                    <span class="pref-title">{t!(i18n, backup_from_file)}</span>
                    <span class="dim">
                        {move || if meshcore {
                            t_string!(i18n, backup_from_file_hint_mc)
                        } else {
                            t_string!(i18n, backup_from_file_hint)
                        }}
                    </span>
                </div>
                <button type="button" disabled=move || busy.get() on:click=pick>
                    {t!(i18n, backup_pick)}
                </button>
            </div>
            <div class="pref-row">
                <div class="pref-what">
                    <span class="pref-title">{t!(i18n, backup_schedule)}</span>
                    <span class="dim">{t!(i18n, backup_schedule_hint)}</span>
                </div>
                <select
                    class="pref-control"
                    on:change=move |ev| {
                        let every = match event_target_value(&ev).as_str() {
                            "daily" => BackupEvery::Daily,
                            "weekly" => BackupEvery::Weekly,
                            _ => BackupEvery::Never,
                        };
                        // A count chosen stays; if none, the new
                        // frequency's own follows.
                        schedule(BackupSchedule { every, ..current.get_untracked() });
                    }
                >
                    <option value="never" selected=move || current.get().every == BackupEvery::Never>
                        {move || t_string!(i18n, backup_never)}
                    </option>
                    <option value="daily" selected=move || current.get().every == BackupEvery::Daily>
                        {move || t_string!(i18n, backup_daily)}
                    </option>
                    <option value="weekly" selected=move || current.get().every == BackupEvery::Weekly>
                        {move || t_string!(i18n, backup_weekly)}
                    </option>
                </select>
            </div>
            <div class="pref-row" class:gone=move || current.get().every == BackupEvery::Never>
                <div class="pref-what">
                    <span class="pref-title">{t!(i18n, backup_keep_count)}</span>
                    <span class="dim">{t!(i18n, backup_keep_count_hint)}</span>
                </div>
                <input
                    class="pref-control"
                    type="number"
                    min="1"
                    max="100"
                    inputmode="numeric"
                    // Empty unless chosen: the frequency's own shows faintly.
                    placeholder=move || current.get().every.kept_by_default().to_string()
                    prop:value=move || current.get().keep.map(|keep| keep.to_string()).unwrap_or_default()
                    on:change=move |ev| {
                        let was = current.get_untracked();
                        let typed = event_target_value(&ev);
                        let typed = typed.trim();
                        // Emptied, back to the frequency's own; out of
                        // range, as it was.
                        let keep = if typed.is_empty() {
                            None
                        } else {
                            match typed.parse::<u32>().ok().filter(|keep| (1..=100).contains(keep)) {
                                Some(keep) => Some(keep),
                                None => was.keep,
                            }
                        };
                        if keep != was.keep {
                            schedule(BackupSchedule { keep, ..was });
                        }
                        if let Some(input) = ev
                            .target()
                            .and_then(|t| t.dyn_into::<web_sys::HtmlInputElement>().ok())
                        {
                            input.set_value(&keep.map(|keep| keep.to_string()).unwrap_or_default());
                        }
                    }
                />
            </div>
        </div>
        <p class="dim admin-waiting" class:gone=move || !busy.get()>
            <span class="spinner" aria-hidden="true"></span>
            {t!(i18n, backup_working)}
        </p>
        {move || {
            outcome
                .get()
                .map(|done| match done {
                    Ok(Done::Kept) => view! { <p class="note">{t!(i18n, backup_kept_done)}</p> }.into_any(),
                    Ok(Done::Restored) => view! { <p class="note">{t!(i18n, backup_restored)}</p> }.into_any(),
                    Err(failure) => view! {
                        <p class="note bad">{move || failed(i18n, &failure)}</p>
                    }
                    .into_any(),
                })
        }}
        <div class:gone=move || pending.with(Option::is_some)>
            <h3 class="backup-kept-title">{t!(i18n, backup_kept_title)}</h3>
            {kept_view}
            {(!meshcore).then(|| view! { <p class="dim backup-cli">{t!(i18n, backup_cli_hint)}</p> })}
        </div>
    }
}

/// What putting a copy back changes, and the way to do it or not.
#[component]
fn PreviewCard(
    copy: Pending,
    identity: RwSignal<bool>,
    busy: RwSignal<bool>,
    restore: Callback<()>,
    cancel: Callback<()>,
) -> impl IntoView {
    let i18n = use_i18n();
    let preview = copy.preview;
    let title = move || {
        t_string!(i18n, backup_preview_title).replace(
            "{name}",
            preview.name.as_deref().unwrap_or(copy.name.as_str()),
        )
    };
    let title = title();
    let made = preview.made_at.map(|at| {
        move || t_string!(i18n, backup_made_at).replace("{when}", &crate::packets::when(at))
    });
    let identity_note = match preview.identity {
        BackupIdentity::Same => {
            view! { <p class="dim">{t!(i18n, backup_identity_same)}</p> }.into_any()
        }
        BackupIdentity::Absent => {
            view! { <p class="dim">{t!(i18n, backup_identity_absent)}</p> }.into_any()
        }
        BackupIdentity::Other => view! {
            <p class="note warn">{t!(i18n, backup_identity_other)}</p>
            <label class="check-row">
                <input
                    type="checkbox"
                    prop:checked=move || identity.get()
                    on:change=move |ev| {
                        let on = ev
                            .target()
                            .and_then(|t| t.dyn_into::<web_sys::HtmlInputElement>().ok())
                            .is_some_and(|input| input.checked());
                        identity.set(on);
                    }
                />
                <span>{t!(i18n, backup_identity_also)}</span>
            </label>
        }
        .into_any(),
    };
    let nothing = preview.settings.is_empty() && preview.channels.is_empty();
    let settings = preview
        .settings
        .into_iter()
        .map(|difference| {
            let label = label(i18n, &difference_key(&difference), &difference);
            let (now, then) = (
                value(i18n, &difference, difference.now.as_ref()),
                value(i18n, &difference, difference.then.as_ref()),
            );
            view! {
                <li>
                    <span class="backup-field">{label}</span>
                    <span class="backup-change">
                        <span class="dim">{now}</span>" → "<span>{then}</span>
                    </span>
                </li>
            }
        })
        .collect_view();
    let channels = preview
        .channels
        .into_iter()
        .map(|channel| {
            let slot = t_string!(i18n, backup_channel).replace("{n}", &channel.slot.to_string());
            let empty = t_string!(i18n, backup_empty_slot).to_owned();
            let now = channel.now.clone().unwrap_or_else(|| empty.clone());
            let then = channel.then.clone().unwrap_or(empty);
            view! {
                <li>
                    <span class="backup-field">{slot}</span>
                    <span class="backup-change">
                        <span class="dim">{now}</span>" → "<span>{then}</span>
                        {channel.key.then(|| view! {
                            " ("{t!(i18n, backup_channel_key)}")"
                        })}
                    </span>
                </li>
            }
        })
        .collect_view();
    let favorites = (preview.favorites > 0).then(|| {
        let n = preview.favorites;
        view! {
            <p class="dim">
                {move || t_string!(i18n, backup_favorites).replace("{n}", &n.to_string())}
            </p>
        }
    });
    view! {
        <div class="card backup-preview">
            <h3>{title}</h3>
            {made.map(|made| view! { <p class="dim">{made}</p> })}
            {identity_note}
            {if nothing {
                view! { <p>{t!(i18n, backup_no_changes)}</p> }.into_any()
            } else {
                view! {
                    <h4>{t!(i18n, backup_changes)}</h4>
                    <ul class="backup-differences">{settings}{channels}</ul>
                }
                .into_any()
            }}
            {favorites}
            <div class="backup-buttons">
                <button type="button" disabled=move || busy.get() on:click=move |_| cancel.run(())>
                    {t!(i18n, data_cancel)}
                </button>
                <button
                    type="button"
                    class="danger"
                    disabled=move || busy.get()
                    on:click=move |_| restore.run(())
                >
                    {t!(i18n, backup_restore_button)}
                </button>
            </div>
        </div>
    }
}

/// A setting's id, as its section and field.
fn difference_key(difference: &SettingDifference) -> String {
    format!("{}.{}", difference.section, difference.field)
}

/// A setting a copy changes, in words: its section's name and its own.
fn label(i18n: I18n, id: &str, difference: &SettingDifference) -> String {
    let locale = i18n.get_locale();
    let field = difference.field.as_str();
    match difference.section.as_str() {
        "owner" => match field {
            "long_name" => t_string!(i18n, settings_long_name).to_owned(),
            "short_name" => t_string!(i18n, settings_short_name).to_owned(),
            other => crate::sections::words(other),
        },
        "meshcore" => meshcore_label(i18n, field),
        // Its LoRa and role, on a page of their own, in its words.
        "config.lora" => format!(
            "{} · {}",
            t_string!(i18n, settings_tab_lora),
            lora_label(i18n, field).unwrap_or_else(|| crate::sections::words(field))
        ),
        "config.device" if field == "role" => format!(
            "{} · {}",
            crate::names::section(locale, "device"),
            t_string!(i18n, settings_role)
        ),
        section => {
            let name = section.split_once('.').map_or(section, |(_, name)| name);
            let field = crate::fields::translated(locale, id)
                .map(|(label, _)| label.to_owned())
                .or_else(|| difference.label.clone())
                .unwrap_or_else(|| crate::sections::words(field));
            format!("{} · {field}", crate::names::section(locale, name))
        }
    }
}

/// A Meshtastic radio's LoRa setting, as its own page says it.
fn lora_label(i18n: I18n, field: &str) -> Option<String> {
    Some(
        match field {
            "use_preset" => t_string!(i18n, settings_use_preset),
            "modem_preset" => t_string!(i18n, settings_preset),
            "bandwidth" => t_string!(i18n, settings_bandwidth),
            "spread_factor" => t_string!(i18n, settings_spread_factor),
            "coding_rate" => t_string!(i18n, settings_coding_rate),
            "frequency_offset" => t_string!(i18n, settings_offset),
            "region" => t_string!(i18n, settings_region),
            "hop_limit" => t_string!(i18n, settings_hop_limit),
            "tx_power" => t_string!(i18n, settings_tx_power),
            "channel_num" => t_string!(i18n, settings_slot),
            "override_duty_cycle" => t_string!(i18n, settings_duty),
            "sx126x_rx_boosted_gain" => t_string!(i18n, settings_boosted),
            "override_frequency" => t_string!(i18n, settings_frequency),
            "ignore_mqtt" => t_string!(i18n, settings_ignore_mqtt),
            "config_ok_to_mqtt" => t_string!(i18n, settings_ok_mqtt),
            _ => return None,
        }
        .to_owned(),
    )
}

/// A MeshCore radio's setting, by its name in its settings, in words.
fn meshcore_label(i18n: I18n, field: &str) -> String {
    match field {
        "name" => t_string!(i18n, mc_name),
        "position" => t_string!(i18n, mc_position),
        "frequency" => t_string!(i18n, mc_frequency),
        "bandwidth" => t_string!(i18n, mc_bandwidth),
        "spreading_factor" => t_string!(i18n, mc_sf),
        "coding_rate" => t_string!(i18n, mc_cr),
        "tx_power" => t_string!(i18n, mc_tx_power),
        "repeat" => t_string!(i18n, mc_repeat),
        "manual_add_contacts" => t_string!(i18n, mc_manual_add),
        "share_position" => t_string!(i18n, mc_share_position),
        "telemetry" => t_string!(i18n, mc_section_sharing),
        "multi_acks" => t_string!(i18n, mc_multi_acks),
        "path_hash_bytes" => t_string!(i18n, mc_hash),
        "default_scope" => t_string!(i18n, mc_scope),
        "auto_add" => t_string!(i18n, mc_autoadd_kinds),
        "tuning" => t_string!(i18n, mc_airtime),
        "gps" => t_string!(i18n, mc_gps),
        "tx_delay" => t_string!(i18n, mc_tx_delay),
        "direct_tx_delay" => t_string!(i18n, mc_direct_tx_delay),
        "cad" => t_string!(i18n, mc_cad),
        "interference" => t_string!(i18n, mc_interference),
        "agc_reset" => t_string!(i18n, mc_agc_reset),
        "rx_gain" => t_string!(i18n, mc_rx_gain),
        "gps_period" => t_string!(i18n, mc_gps_period),
        "gps_first_fix" => t_string!(i18n, mc_gps_first_fix),
        "buzzer" => t_string!(i18n, mc_buzzer),
        "adc_multiplier" => t_string!(i18n, mc_adc_multiplier),
        "bluetooth" => return crate::names::section(i18n.get_locale(), "bluetooth"),
        other => return crate::sections::words(other),
    }
    .to_owned()
}

/// A setting's value, as shown: a secret never.
fn value(i18n: I18n, difference: &SettingDifference, value: Option<&serde_json::Value>) -> String {
    use serde_json::Value as J;
    if difference.secret {
        return t_string!(i18n, backup_secret).to_owned();
    }
    let Some(value) = value else {
        return "—".to_owned();
    };
    match value {
        J::Null => "—".to_owned(),
        J::Bool(true) => t_string!(i18n, backup_yes).to_owned(),
        J::Bool(false) => t_string!(i18n, backup_no).to_owned(),
        J::String(code) if difference.kind == FieldKind::Choice => {
            let locale = i18n.get_locale();
            match difference_key(difference).as_str() {
                "config.lora.region" => crate::names::region(locale, code),
                "config.lora.modem_preset" => crate::names::preset(locale, code),
                "config.device.role" => crate::names::role(locale, code),
                id => crate::fields::choice(locale, id, code),
            }
        }
        J::String(text) => text.clone(),
        J::Number(n) => n.to_string(),
        J::Array(items) => items
            .iter()
            .map(|item| value_in(i18n, item))
            .collect::<Vec<_>>()
            .join(", "),
        J::Object(_) => value_in(i18n, value),
    }
}

/// A value within another, plainly.
fn value_in(i18n: I18n, value: &serde_json::Value) -> String {
    use serde_json::Value as J;
    match value {
        J::Null => "—".to_owned(),
        J::Bool(true) => t_string!(i18n, backup_yes).to_owned(),
        J::Bool(false) => t_string!(i18n, backup_no).to_owned(),
        J::String(text) => text.clone(),
        J::Number(n) => n.to_string(),
        J::Array(items) => items
            .iter()
            .map(|item| value_in(i18n, item))
            .collect::<Vec<_>>()
            .join(", "),
        J::Object(map) => map
            .iter()
            .map(|(key, item)| format!("{}: {}", crate::sections::words(key), value_in(i18n, item)))
            .collect::<Vec<_>>()
            .join(", "),
    }
}
