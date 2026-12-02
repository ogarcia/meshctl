// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! The interface's language as the `locales` crate has it: how it writes,
//! and the radio's codes in its words. The panel's own texts are in the
//! `i18n` module, which the build makes from the same languages.

use crate::i18n::Locale;
use leptos_i18n::Locale as _;
use meshctl_api::Language;
use meshctl_locales::Info;

/// The language a locale of the interface is.
pub fn language(locale: Locale) -> Language {
    meshctl_locales::from_code(locale.as_str()).unwrap_or(Language::En)
}

/// The interface's locale for a language.
pub fn locale(language: Language) -> Locale {
    meshctl_locales::info(language)
        .code
        .parse()
        .unwrap_or(Locale::en)
}

/// How the interface's language writes.
pub fn info(locale: Locale) -> &'static Info {
    meshctl_locales::info(language(locale))
}

/// The browser's language, the first of those it prefers that meshctl
/// speaks; English if none.
pub fn browser() -> Locale {
    let languages: Vec<String> = web_sys::window()
        .map(|w| w.navigator().languages())
        .map(|list| list.iter().filter_map(|l| l.as_string()).collect())
        .unwrap_or_default();
    meshctl_locales::first_spoken(languages.iter().map(String::as_str)).map_or(Locale::en, locale)
}

/// A code in words, by its key in `locales/codes/`: English's where the
/// language has none; none where neither has.
pub fn said(locale: Locale, key: &str) -> Option<&'static str> {
    meshctl_locales::codes().said(language(locale), key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_locale_is_a_language() {
        for info in meshctl_locales::LANGUAGES {
            assert_eq!(language(locale(info.language)), info.language);
        }
    }
}
