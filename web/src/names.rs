// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! The radio's codes as people read them, in the interface's language, with
//! the code itself after, so that there is no doubt which it is: "Unión
//! Europea 868 MHz (EU_868)". A code not known is shown as it is. Their
//! words are in `locales/codes/`, by the code: `region.EU_868`, `role.ROUTER`,
//! `routing_error.NO_ROUTE`, `store_forward.ROUTER_PING`, `section.mqtt`.

use crate::i18n::Locale;
use crate::language::said;

/// A code of a kind in words, with the code after them; the code alone
/// when it has none.
fn named(locale: Locale, kind: &str, code: &str) -> String {
    said(locale, &format!("{kind}.{code}"))
        .map_or_else(|| code.to_owned(), |name| format!("{name} ({code})"))
}

/// What a Store & Forward packet is, in words, with the protobufs' name of
/// it: what its server, or a client of it, says or asks.
pub fn store_forward(locale: Locale, code: &str) -> String {
    named(locale, "store_forward", code)
}

/// Why a packet could not be delivered, in words, with the protobufs' name
/// of it, as a routing packet says.
pub fn routing_error(locale: Locale, code: &str) -> String {
    named(locale, "routing_error", code)
}

/// A section of the configuration or a module, by its name in the
/// protobufs, in the interface's language: one not known, as the protobufs
/// name it, in words.
pub fn section(locale: Locale, name: &str) -> String {
    said(locale, &format!("section.{name}"))
        .map_or_else(|| crate::sections::words(name), str::to_owned)
}

pub fn region(locale: Locale, code: &str) -> String {
    named(locale, "region", code)
}

pub fn role(locale: Locale, code: &str) -> String {
    named(locale, "role", code)
}

/// A role by its name alone, without the code; the code itself when it has
/// none.
pub fn role_name(locale: Locale, code: &str) -> String {
    said(locale, &format!("role.{code}")).map_or_else(|| code.to_owned(), str::to_owned)
}

/// A modem preset by the name it goes by everywhere, in no language of its
/// own, the one the firmware gives an unnamed channel: LongFast. The code
/// after it only where the name does not say it: LongMod (LONG_MODERATE).
pub fn preset(_: Locale, code: &str) -> String {
    let name = crate::chat::preset_name(code);
    if name.to_lowercase() == code.replace('_', "").to_lowercase() {
        name
    } else {
        format!("{name} ({code})")
    }
}

/// Codes in the order they come, the most used first, but for one apart,
/// as the unset region: first while it is the one chosen, to leave it for
/// any other the soonest; last otherwise, out of the way.
pub fn placed(mut codes: Vec<String>, apart: &str, chosen: &str) -> Vec<String> {
    if let Some(at) = codes.iter().position(|code| code == apart) {
        let code = codes.remove(at);
        if chosen == apart {
            codes.insert(0, code);
        } else {
            codes.push(code);
        }
    }
    codes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_region_reads_with_its_code() {
        assert_eq!(
            region(Locale::es, "EU_868"),
            "Unión Europea 868 MHz (EU_868)"
        );
        assert_eq!(region(Locale::en, "US"), "United States (US)");
        assert_eq!(region(Locale::es, "MARS_1"), "MARS_1");
        assert_eq!(
            role(Locale::es, "CLIENT_MUTE"),
            "Cliente silencioso (CLIENT_MUTE)"
        );
        assert_eq!(role(Locale::gl, "ROOM"), "Sala (ROOM)");
        assert_eq!(role_name(Locale::en, "ROUTER_LATE"), "Router, late");
        assert_eq!(section(Locale::gl, "neighbor_info"), "Veciños");
        assert_eq!(section(Locale::en, "some_new_module"), "Some new module");
        assert_eq!(preset(Locale::es, "LONG_FAST"), "LongFast");
        assert_eq!(
            preset(Locale::en, "LONG_MODERATE"),
            "LongMod (LONG_MODERATE)"
        );
    }

    #[test]
    fn regions_keep_their_order_unset_first_only_if_chosen() {
        let codes = ["UNSET", "US", "EU_433", "EU_868"]
            .map(str::to_owned)
            .to_vec();
        assert_eq!(
            placed(codes.clone(), "UNSET", "UNSET"),
            ["UNSET", "US", "EU_433", "EU_868"]
        );
        assert_eq!(
            placed(codes, "UNSET", "EU_868"),
            ["US", "EU_433", "EU_868", "UNSET"]
        );
    }
}
