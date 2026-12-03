// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! meshctl's words, in every language it speaks, and how each language
//! writes its numbers and dates. The words are in JSON, a catalog to a
//! folder and a file to a language, so that they are put right there and
//! nowhere else; `README.md` says how.
//!
//! - `panel/`: the interface's, which the web crate's build turns into its
//!   `i18n` module.
//! - `codes/`: the radio's codes and the settings in words, looked up by the
//!   code at run time: `region.EU_868`, `field.config.lora.region`.
//! - `system/`: what the daemon and the desktop app say outside the panel.
//! - `cli/`: the command line's.
//!
//! A language is a row in [`languages!`] below and a file in each catalog;
//! the variant of [`Language`] it is, in the API's crate, as it is kept
//! among the preferences.

use meshctl_api::Language;
use std::collections::HashMap;
use std::sync::OnceLock;

/// A language as meshctl writes it.
#[derive(Debug)]
pub struct Info {
    pub language: Language,
    /// Its code, the name of its file in each catalog: `gl`.
    pub code: &'static str,
    /// Its name, in its own words, as the preferences list it: `Galego`.
    pub name: &'static str,
    /// The tag dates and times are written with: `gl-ES`.
    pub bcp47: &'static str,
    /// What separates the decimals: `,`.
    pub decimal: char,
    /// What sets the thousands apart: `.`.
    pub thousands: char,
    /// The language of the emojis' names, searched in Emojibase's data: the
    /// nearest it has, where it has none of its own.
    pub emoji: &'static str,
}

/// The languages, each with its catalogs' files: the only list of them.
/// English first, the one the others fall back to.
macro_rules! languages {
    ($($language:ident $code:literal $name:literal $bcp47:literal
       $decimal:literal $thousands:literal $emoji:literal;)+) => {
        /// Every language meshctl speaks, English first.
        pub const LANGUAGES: &[Info] = &[$(Info {
            language: Language::$language,
            code: $code,
            name: $name,
            bcp47: $bcp47,
            decimal: $decimal,
            thousands: $thousands,
            emoji: $emoji,
        }),+];
        const PANEL: &[&str] = &[$(include_str!(concat!("../panel/", $code, ".json"))),+];
        const CODES: &[&str] = &[$(include_str!(concat!("../codes/", $code, ".json"))),+];
        const SYSTEM: &[&str] = &[$(include_str!(concat!("../system/", $code, ".json"))),+];
        const CLI: &[&str] = &[$(include_str!(concat!("../cli/", $code, ".json"))),+];
    };
}

languages! {
    En "en" "English" "en-GB" '.' ',' "en";
    Es "es" "Español" "es-ES" ',' '.' "es";
    // Emojibase names none in Galician: Spanish's are the nearest.
    Gl "gl" "Galego" "gl-ES" ',' '.' "es";
    // Portugal's: a space that does not break sets the thousands apart.
    Pt "pt" "Português" "pt-PT" ',' '\u{a0}' "pt";
}

/// How a language writes.
pub fn info(language: Language) -> &'static Info {
    LANGUAGES
        .iter()
        .find(|info| info.language == language)
        .unwrap_or(&LANGUAGES[0])
}

/// A language by its code, as its files are named: `gl`.
pub fn from_code(code: &str) -> Option<Language> {
    LANGUAGES
        .iter()
        .find(|info| info.code == code)
        .map(|info| info.language)
}

/// The language a locale is in, as a browser or a system names it:
/// `gl-ES`, `es_ES.UTF-8`, `en`. None for one meshctl does not speak.
pub fn from_tag(tag: &str) -> Option<Language> {
    let code = tag.split(['-', '_', '.', '@']).next()?.to_lowercase();
    from_code(&code)
}

/// The first of some locales, in order of preference, that meshctl speaks.
pub fn first_spoken<'a>(tags: impl IntoIterator<Item = &'a str>) -> Option<Language> {
    tags.into_iter().find_map(from_tag)
}

/// The texts of a catalog, in every language.
pub struct Catalog {
    /// By language, in the order of [`LANGUAGES`].
    texts: Vec<HashMap<String, String>>,
}

impl Catalog {
    fn read(files: &[&str]) -> Self {
        let texts = files
            .iter()
            .map(|json| serde_json::from_str(json).expect("a catalog is a JSON object of strings"))
            .collect();
        Self { texts }
    }

    fn of(&self, language: Language) -> &HashMap<String, String> {
        let at = LANGUAGES
            .iter()
            .position(|info| info.language == language)
            .unwrap_or(0);
        &self.texts[at]
    }

    /// A text in a language; English's where it has none, as a draft may
    /// not have them all; none where neither has.
    pub fn said(&self, language: Language, key: &str) -> Option<&str> {
        self.of(language)
            .get(key)
            .or_else(|| self.texts[0].get(key))
            .map(String::as_str)
    }

    /// The keys a language has a text for, in no order.
    pub fn keys(&self, language: Language) -> impl Iterator<Item = &str> {
        self.of(language).keys().map(String::as_str)
    }
}

/// A text with its `{name}`s filled in, in one go: a value with braces in
/// it, as a node's name may have, is not filled in again.
pub fn fill(text: &str, values: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('{') {
        out.push_str(&rest[..at]);
        rest = &rest[at + 1..];
        let named = values
            .iter()
            .find(|(name, _)| rest.strip_prefix(name).is_some_and(|r| r.starts_with('}')));
        match named {
            Some((name, value)) => {
                out.push_str(value);
                rest = &rest[name.len() + 1..];
            }
            None => out.push('{'),
        }
    }
    out.push_str(rest);
    out
}

macro_rules! catalogs {
    ($($(#[$doc:meta])* $name:ident $files:ident;)+) => {$(
        $(#[$doc])*
        pub fn $name() -> &'static Catalog {
            static CATALOG: OnceLock<Catalog> = OnceLock::new();
            CATALOG.get_or_init(|| Catalog::read($files))
        }
    )+};
}

catalogs! {
    /// The interface's texts: the web crate has them as its `i18n` module;
    /// the desktop app's notifications read them here.
    panel PANEL;
    /// The radio's codes and the settings, in words.
    codes CODES;
    /// What the daemon and the desktop app say outside the panel.
    system SYSTEM;
    /// The command line's.
    cli CLI;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::PathBuf;

    /// What each translation was last checked against, in a catalog's
    /// `checked.json`: by language and key, the prints of English's text and
    /// of the translation, as `english/translation`.
    type Checked = BTreeMap<String, BTreeMap<String, String>>;

    /// A text's print: FNV-1a, folded to 32 bits, in hex. Only ever compared
    /// with the same key's, so short is enough.
    fn print(text: &str) -> String {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for byte in text.bytes() {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
        format!("{:08x}", (hash ^ (hash >> 32)) as u32)
    }

    fn checked_file(folder: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join(folder)
            .join("checked.json")
    }

    /// The names of the values a text takes, as `{name}` or as the panel's
    /// `{{ name }}`.
    fn placeholders(text: &str) -> BTreeSet<String> {
        let mut found = BTreeSet::new();
        let mut rest = text;
        while let Some(at) = rest.find('{') {
            rest = &rest[at + 1..];
            let Some(end) = rest.find('}') else { break };
            let name = rest[..end].trim_start_matches('{').trim();
            if !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_') {
                found.insert(name.to_owned());
            }
            rest = &rest[end + 1..];
        }
        found
    }

    /// Every catalog, by its folder's name.
    fn catalogs() -> [(&'static str, &'static Catalog); 4] {
        [
            ("panel", panel()),
            ("codes", codes()),
            ("system", system()),
            ("cli", cli()),
        ]
    }

    /// The website's texts, which the `meshctl-site` crate puts in its pages
    /// and checks, and no binary here takes in: read from their files, and a
    /// language with none as having no texts.
    fn website() -> &'static Catalog {
        static CATALOG: OnceLock<Catalog> = OnceLock::new();
        CATALOG.get_or_init(|| {
            let files: Vec<&str> = LANGUAGES
                .iter()
                .map(|info| {
                    let file = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                        .join("website")
                        .join(format!("{}.json", info.code));
                    let json = std::fs::read_to_string(file).unwrap_or_else(|_| "{}".into());
                    &*Box::leak(json.into_boxed_str())
                })
                .collect();
            Catalog::read(&files)
        })
    }

    #[test]
    fn every_language_says_what_english_says_with_the_same_values() {
        for (folder, catalog) in catalogs() {
            let english: BTreeSet<&str> = catalog.keys(Language::En).collect();
            for info in &LANGUAGES[1..] {
                let own: BTreeSet<&str> = catalog.keys(info.language).collect();
                // English has no words of its own for the settings: they are
                // the protobufs'.
                let missing: Vec<_> = english.difference(&own).collect();
                let extra: Vec<_> = own
                    .difference(&english)
                    .filter(|key| !(folder == "codes" && key.starts_with("field.")))
                    .collect();
                assert!(
                    missing.is_empty(),
                    "{folder}/{}: lacks {missing:?}",
                    info.code
                );
                assert!(
                    extra.is_empty(),
                    "{folder}/{}: not in English {extra:?}",
                    info.code
                );
                for key in &english {
                    assert_eq!(
                        placeholders(catalog.said(info.language, key).unwrap_or_default()),
                        placeholders(catalog.said(Language::En, key).unwrap_or_default()),
                        "{folder}/{}: {key}",
                        info.code
                    );
                }
            }
        }
    }

    /// A translation whose English text changed after it was checked is
    /// behind: it says what English said before. Checked, each is kept in
    /// `checked.json` with its prints, which `MESHCTL_LOCALES_CHECKED=1`
    /// records for every translation changed since, as it was looked at
    /// then; a translation that holds as it is for a new English text is
    /// told by its key instead: `MESHCTL_LOCALES_CHECKED=key,key`.
    #[test]
    fn no_translation_is_behind_english() {
        let asked = std::env::var("MESHCTL_LOCALES_CHECKED").ok();
        let still_right: BTreeSet<&str> = asked
            .as_deref()
            .unwrap_or_default()
            .split(',')
            .map(str::trim)
            .filter(|key| !key.is_empty() && *key != "1")
            .collect();
        let mut behind = Vec::new();
        let mut unrecorded = Vec::new();
        for (folder, catalog) in catalogs().into_iter().chain([("website", website())]) {
            let file = checked_file(folder);
            let mut before: Checked = std::fs::read_to_string(&file)
                .map(|json| serde_json::from_str(&json).expect("checked.json is read"))
                .unwrap_or_default();
            let mut now = Checked::new();
            for info in &LANGUAGES[1..] {
                let was = before.remove(info.code).unwrap_or_default();
                let mut kept = BTreeMap::new();
                // Only what English says: the settings' words are the
                // protobufs', not English's.
                for (key, english) in &catalog.texts[0] {
                    let Some(own) = catalog.of(info.language).get(key) else {
                        continue;
                    };
                    let (english, own) = (print(english), print(own));
                    let prints = format!("{english}/{own}");
                    let recorded = was.get(key);
                    if recorded == Some(&prints) {
                        kept.insert(key.clone(), prints);
                        continue;
                    }
                    // English changed, and the translation not with it.
                    let english_moved = recorded
                        .and_then(|recorded| recorded.split_once('/'))
                        .is_some_and(|(then, own_then)| then != english && own_then == own);
                    let place = format!("{folder}/{}: {key}", info.code);
                    if asked.is_some() && (!english_moved || still_right.contains(key.as_str())) {
                        kept.insert(key.clone(), prints);
                    } else {
                        if let Some(recorded) = recorded {
                            kept.insert(key.clone(), recorded.clone());
                        }
                        if english_moved {
                            behind.push(place);
                        } else if asked.is_none() {
                            unrecorded.push(place);
                        }
                    }
                }
                now.insert(info.code.to_owned(), kept);
            }
            if asked.is_some() {
                let json = serde_json::to_string_pretty(&now).unwrap() + "\n";
                std::fs::write(&file, json).expect("checked.json is written");
            }
        }
        behind.sort();
        unrecorded.sort();
        let mut told = String::new();
        if !behind.is_empty() {
            told += "\nBehind English: say them again, then record them with \
                     MESHCTL_LOCALES_CHECKED=1, or, if they still hold, with \
                     their keys, MESHCTL_LOCALES_CHECKED=key,key:\n  ";
            told += &behind.join("\n  ");
        }
        if !unrecorded.is_empty() {
            told += "\nChanged since they were recorded: record them with \
                     MESHCTL_LOCALES_CHECKED=1:\n  ";
            told += &unrecorded.join("\n  ");
        }
        assert!(told.is_empty(), "{told}\n");
    }

    #[test]
    fn every_language_but_english_puts_the_same_settings_in_words() {
        let fields = |language| -> BTreeSet<&str> {
            codes()
                .keys(language)
                .filter(|key| key.starts_with("field."))
                .collect()
        };
        for info in &LANGUAGES[2..] {
            assert_eq!(
                fields(info.language),
                fields(LANGUAGES[1].language),
                "{}",
                info.code
            );
        }
    }

    #[test]
    fn languages_are_coded_as_the_api_keeps_them() {
        for info in LANGUAGES {
            assert_eq!(serde_json::to_value(info.language).unwrap(), info.code);
            assert_eq!(from_code(info.code), Some(info.language));
            assert_eq!(super::info(info.language).code, info.code);
        }
    }

    #[test]
    fn locales_are_read_by_their_language() {
        assert_eq!(from_tag("gl-ES"), Some(Language::Gl));
        assert_eq!(from_tag("es_ES.UTF-8"), Some(Language::Es));
        assert_eq!(from_tag("EN"), Some(Language::En));
        assert_eq!(from_tag("pt-PT"), Some(Language::Pt));
        assert_eq!(from_tag("pt_BR.UTF-8"), Some(Language::Pt));
        assert_eq!(from_tag("fr-FR"), None);
        assert_eq!(
            first_spoken(["fr", "de-DE", "gl", "es"]),
            Some(Language::Gl)
        );
        assert_eq!(first_spoken(["fr"]), None);
    }

    #[test]
    fn a_text_falls_back_to_english() {
        assert_eq!(
            codes().said(Language::Gl, "region.EU_868"),
            Some("Unión Europea 868 MHz")
        );
        assert_eq!(codes().said(Language::En, "field.config.lora.region"), None);
        assert_eq!(codes().said(Language::Gl, "no.such.key"), None);
        assert_eq!(
            fill("Went into {name}", &[("name", "Home")]),
            "Went into Home"
        );
        assert_eq!(
            fill("{name} ({id}) {x}", &[("name", "{id}"), ("id", "!c0de")]),
            "{id} (!c0de) {x}"
        );
    }

    #[test]
    fn values_are_found_in_either_way_of_writing_them() {
        let names = |text| placeholders(text).into_iter().collect::<Vec<_>>();
        assert_eq!(names("{{ count }} of the {{ total }}"), ["count", "total"]);
        assert_eq!(names("{angle}°, inverted"), ["angle"]);
        assert_eq!(names("no {values here}"), Vec::<String>::new());
    }
}
