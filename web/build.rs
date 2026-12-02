// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! Turns the panel's catalogs, in `locales/panel/`, into the `i18n` module,
//! so that using a key English does not declare is a compile error, and one
//! another language lacks is a warning. The languages are those the
//! `locales` crate lists, English first, the one the others fall back to.

use leptos_i18n_build::{Config, TranslationsInfos};
use meshctl_locales::LANGUAGES;
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo::rerun-if-changed=build.rs");

    let out = PathBuf::from(std::env::var_os("OUT_DIR").ok_or("no OUT_DIR")?).join("i18n");

    let config = Config::new(LANGUAGES[0].code)?
        .add_locales(LANGUAGES[1..].iter().map(|info| info.code))?
        .locales_path("../locales/panel");

    let translations = TranslationsInfos::parse(config)?;
    translations.emit_diagnostics();
    translations.rerun_if_locales_changed();
    translations.generate_i18n_module(out)?;

    Ok(())
}
