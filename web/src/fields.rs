// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! The settings of the device's sections and of the modules: which show
//! when, what steps their intervals take, and their words. What the
//! protobufs say of each field, label and description, is put faithfully
//! in `locales/codes/` (`field.config.lora.region`, and `.about` after it
//! for its description); in English, and for any field not there, the
//! protobufs' own words. Their choices are there too, by the field's last
//! part and the code: `choice.rebroadcast_mode.ALL`.

use crate::i18n::Locale;
use crate::language::said;

/// A field's label and description in the interface's language, if it has
/// them: in English, none, as the protobufs' own words are.
pub fn translated(locale: Locale, id: &str) -> Option<(&'static str, &'static str)> {
    let label = said(locale, &format!("field.{id}"))?;
    let about = said(locale, &format!("field.{id}.about")).unwrap_or_default();
    Some((label, about))
}

/// A value of an interval that means more than its seconds, and the key of
/// its words: `interval.always_on`.
pub type Special = (i64, &'static str);

/// A position's precision in bits, as a field takes it, where the firmware
/// keeps it within a range: its least, its most and what it uses otherwise.
pub fn precision(id: &str) -> Option<(u32, u32, u32)> {
    match id {
        // The MQTT map's: 12 to 15 bits, 14 for anything else, as the
        // firmware coerces it.
        "module.mqtt.map_report_settings.position_precision" => Some((12, 15, 14)),
        _ => None,
    }
}

/// The intervals a field offers when they are not the common ones: short
/// waits, a screen on for an hour at most or for ever.
pub fn intervals(id: &str) -> Option<(&'static [i64], Option<Special>)> {
    const WAITS: &[i64] = &[1, 5, 10, 15, 30, 60];
    const SCREEN: &[i64] = &[15, 30, 60, 300, 600, 900, 1800, 3600];
    match id {
        "config.power.wait_bluetooth_secs" | "config.power.min_wake_secs" => Some((WAITS, None)),
        // In seconds, though the protobufs do not say so.
        "config.power.ls_secs" | "module.telemetry.health_update_interval" => {
            Some((crate::sections::INTERVALS, None))
        }
        // MAXUINT sleeps until the button wakes it.
        "config.power.sds_secs" => Some((
            crate::sections::INTERVALS,
            Some((i64::from(u32::MAX), "interval.until_button")),
        )),
        // MAXUINT, as the protobufs say, keeps it on.
        "config.display.screen_on_secs" => {
            Some((SCREEN, Some((i64::from(u32::MAX), "interval.always_on"))))
        }
        _ => None,
    }
}

/// An interval's words, by their key, in the interface's language.
pub fn interval_words(locale: Locale, key: &str) -> String {
    said(locale, key).unwrap_or(key).to_owned()
}

/// What an interval at zero means, in the interface's language: off for
/// those the protobufs say zero turns off, the firmware's default for the
/// rest.
pub fn zero(locale: Locale, id: &str) -> String {
    let key = match id {
        "config.power.on_battery_shutdown_after_secs"
        | "config.display.auto_screen_carousel_secs"
        | "module.external_notification.nag_timeout"
        | "module.traffic_management.position_min_interval_secs"
        | "module.traffic_management.rate_limit_window_secs" => "interval.off",
        "module.detection_sensor.state_broadcast_secs" => "interval.on_change",
        _ => "interval.default",
    };
    interval_words(locale, key)
}

/// Whether a field is shown, as others are now: what only matters with
/// something on, only with it on. A switch the radio does not say, as an
/// older firmware may not, hides nothing.
pub fn shown(
    section: &str,
    field: &str,
    value_of: impl Fn(&str) -> Option<serde_json::Value>,
) -> bool {
    let off = |name: &str| value_of(name).and_then(|v| v.as_bool()) == Some(false);
    let is = |name: &str, code: &str| {
        value_of(name)
            .as_ref()
            .and_then(|v| v.as_str())
            .is_none_or(|v| v == code)
    };
    let has_flag = |name: &str, flag: &str| {
        value_of(name)
            .as_ref()
            .and_then(|v| v.as_array())
            .is_none_or(|flags| flags.iter().any(|f| f.as_str() == Some(flag)))
    };
    // A section turned off: only its switch.
    if field != "enabled" && off("enabled") {
        return false;
    }
    match (section, field) {
        ("config.network", name) if name.starts_with("ipv4_config.") => {
            value_of("address_mode").as_ref().and_then(|v| v.as_str()) == Some("STATIC")
                && !(off("wifi_enabled") && off("eth_enabled"))
        }
        ("config.network", "wifi_ssid" | "wifi_psk") => !off("wifi_enabled"),
        (
            "config.network",
            "ntp_server" | "address_mode" | "rsyslog_server" | "enabled_protocols" | "ipv6_enabled",
        ) => !(off("wifi_enabled") && off("eth_enabled")),
        (
            "config.position",
            "broadcast_smart_minimum_distance" | "broadcast_smart_minimum_interval_secs",
        ) => !off("position_broadcast_smart_enabled"),
        ("config.position", "gps_update_interval") => is("gps_mode", "ENABLED"),
        ("config.bluetooth", "fixed_pin") => is("mode", "FIXED_PIN"),
        ("module.audio", name) if name != "codec2_enabled" => !off("codec2_enabled"),
        ("module.canned_message", name) if name.starts_with("inputbroker_") => {
            !(off("rotary1_enabled") && off("updown1_enabled"))
        }
        ("module.mesh_beacon", name) if name.starts_with("broadcast_") => {
            has_flag("flags", "FLAG_BROADCAST_ENABLED")
        }
        ("module.mqtt", name) if name.starts_with("map_report_settings.") => {
            !off("map_reporting_enabled")
        }
        (
            "module.store_forward",
            "heartbeat" | "records" | "history_return_max" | "history_return_window",
        ) => !off("is_server"),
        ("module.telemetry", "device_update_interval") => !off("device_telemetry_enabled"),
        ("module.telemetry", name) if name.starts_with("environment_") => {
            name == "environment_measurement_enabled" || !off("environment_measurement_enabled")
        }
        ("module.telemetry", name) if name.starts_with("air_quality_") => {
            name == "air_quality_enabled" || !off("air_quality_enabled")
        }
        ("module.telemetry", name) if name.starts_with("power_") => {
            name == "power_measurement_enabled" || !off("power_measurement_enabled")
        }
        ("module.telemetry", name) if name.starts_with("health_") => {
            name == "health_measurement_enabled" || !off("health_measurement_enabled")
        }
        _ => true,
    }
}

/// How a choice of a field reads, in the interface's language.
pub fn choice(locale: Locale, field: &str, code: &str) -> String {
    let last = field.rsplit('.').next().unwrap_or(field);
    // The three events of the canned messages' encoder take the same.
    let family = if last.starts_with("inputbroker_event") {
        "inputbroker_event_cw"
    } else {
        last
    };
    match last {
        "broadcast_offer_region" => return crate::names::region(locale, code),
        "broadcast_offer_preset" => return crate::names::preset(locale, code),
        _ => {}
    }
    if let Some(words) = said(locale, &format!("choice.{family}.{code}")) {
        return words.to_owned();
    }
    // Those that read the same in any language, or nearly.
    if let Some(degrees) = code.strip_prefix("DEGREES_") {
        return match degrees.strip_suffix("_INVERTED") {
            Some(angle) => meshctl_locales::fill(
                said(locale, "choice.inverted").unwrap_or("{angle}°"),
                &[("angle", angle)],
            ),
            None => format!("{degrees}°"),
        };
    }
    if let Some(rate) = code.strip_prefix("CODEC2_") {
        let (bits, variant) = rate.split_at(
            rate.find(|c: char| !c.is_ascii_digit())
                .unwrap_or(rate.len()),
        );
        return if variant.is_empty() {
            format!("{bits} bps")
        } else {
            format!("{bits} bps ({variant})")
        };
    }
    if let Some(baud) = code.strip_prefix("BAUD_") {
        return baud.to_owned();
    }
    if let Some(model) = code.strip_prefix("OLED_") {
        return model.to_owned();
    }
    crate::sections::words(&code.to_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The fields' values, as a section's form reads them.
    fn values(
        pairs: &[(&str, serde_json::Value)],
    ) -> impl Fn(&str) -> Option<serde_json::Value> + use<> {
        let map: std::collections::HashMap<String, serde_json::Value> = pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), value.clone()))
            .collect();
        move |name| map.get(name).cloned()
    }

    #[test]
    fn what_only_matters_with_something_on_shows_only_then() {
        use serde_json::json;
        // A module off: only its switch.
        let off = values(&[("enabled", json!(false))]);
        assert!(shown("module.serial", "enabled", &off));
        assert!(!shown("module.serial", "baud", &off));
        let on = values(&[("enabled", json!(true))]);
        assert!(shown("module.serial", "baud", &on));
        // A switch the radio does not say hides nothing.
        let unsaid = values(&[]);
        assert!(shown("module.telemetry", "device_update_interval", &unsaid));
        assert!(shown("config.position", "gps_update_interval", &unsaid));
        // Each measurement's own, by its switch.
        let telemetry = values(&[
            ("environment_measurement_enabled", json!(false)),
            ("power_measurement_enabled", json!(true)),
        ]);
        assert!(shown(
            "module.telemetry",
            "environment_measurement_enabled",
            &telemetry
        ));
        assert!(!shown(
            "module.telemetry",
            "environment_update_interval",
            &telemetry
        ));
        assert!(shown(
            "module.telemetry",
            "power_update_interval",
            &telemetry
        ));
        // A GPS not there takes no interval.
        let no_gps = values(&[("gps_mode", json!("NOT_PRESENT"))]);
        assert!(!shown("config.position", "gps_update_interval", &no_gps));
        // The beacon's broadcast, by its flag.
        let listening = values(&[("flags", json!(["FLAG_LISTEN_ENABLED"]))]);
        assert!(!shown(
            "module.mesh_beacon",
            "broadcast_message",
            &listening
        ));
        assert!(shown("module.mesh_beacon", "flags", &listening));
        let broadcasting = values(&[("flags", json!(["FLAG_BROADCAST_ENABLED"]))]);
        assert!(shown(
            "module.mesh_beacon",
            "broadcast_message",
            &broadcasting
        ));
        // The network's, with Wi-Fi or Ethernet; static addresses only so.
        let wired = values(&[
            ("wifi_enabled", json!(false)),
            ("eth_enabled", json!(true)),
            ("address_mode", json!("STATIC")),
        ]);
        assert!(!shown("config.network", "wifi_ssid", &wired));
        assert!(shown("config.network", "ntp_server", &wired));
        assert!(shown("config.network", "ipv4_config.ip", &wired));
    }

    #[test]
    fn an_interval_at_zero_says_what_it_means() {
        assert_eq!(
            zero(Locale::es, "module.telemetry.device_update_interval"),
            "Por defecto"
        );
        assert_eq!(
            zero(Locale::en, "config.power.on_battery_shutdown_after_secs"),
            "Off"
        );
    }

    #[test]
    fn choices_read_as_people_read_them() {
        assert_eq!(
            choice(Locale::es, "config.network.address_mode", "STATIC"),
            "Estática"
        );
        assert_eq!(
            choice(
                Locale::en,
                "config.display.compass_orientation",
                "DEGREES_90_INVERTED"
            ),
            "90°, inverted"
        );
        assert_eq!(
            choice(Locale::es, "module.audio.bitrate", "CODEC2_700B"),
            "700 bps (B)"
        );
        assert_eq!(
            choice(Locale::es, "module.serial.baud", "BAUD_115200"),
            "115200"
        );
        assert_eq!(
            choice(Locale::es, "config.display.oled", "OLED_SH1106"),
            "SH1106"
        );
        assert_eq!(
            choice(
                Locale::es,
                "module.canned_message.inputbroker_event_press",
                "BACK"
            ),
            "Atrás"
        );
        assert_eq!(choice(Locale::es, "module.serial.mode", "NMEA"), "NMEA");
    }
}
