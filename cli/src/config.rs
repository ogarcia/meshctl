// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! Where the daemon is, its token and the radio to use: as given on the
//! command line, or in the environment (clap reads both), or else in the
//! configuration file, `$XDG_CONFIG_HOME/meshctl/cli.toml` (or
//! `~/.config/meshctl/cli.toml`):
//!
//! ```toml
//! url = "http://192.168.1.2:7434"
//! token = "…"
//! radio = "Home"
//! ```
//!
//! Without any, the daemon on this machine, as `meshctld` listens by
//! default.

use crate::i18n::tf;
use anyhow::{Context, Result};
use serde::Deserialize;
use std::path::PathBuf;

/// Where `meshctld` listens if not told otherwise.
pub const DEFAULT_URL: &str = "http://127.0.0.1:7434";

/// What the configuration file can say.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct File {
    pub url: Option<String>,
    pub token: Option<String>,
    pub radio: Option<String>,
}

/// Where the configuration file is.
fn path() -> Option<PathBuf> {
    std::env::var_os("XDG_CONFIG_HOME")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
        .map(|dir| dir.join("meshctl").join("cli.toml"))
}

/// The configuration file, if there is one.
///
/// # Errors
///
/// If it is there and cannot be read, or says what it cannot.
pub fn read() -> Result<File> {
    let Some(path) = path() else {
        return Ok(File::default());
    };
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(File::default()),
        Err(err) => {
            return Err(err).context(tf("error.config", &[("path", &path.display().to_string())]));
        }
    };
    toml::from_str(&text).context(tf("error.config", &[("path", &path.display().to_string())]))
}

/// What to use: what was given first, the file's otherwise.
#[derive(Debug, Clone)]
pub struct Settings {
    pub url: String,
    pub token: Option<String>,
    pub radio: Option<String>,
}

impl Settings {
    pub fn new(
        url: Option<String>,
        token: Option<String>,
        radio: Option<String>,
        file: File,
    ) -> Self {
        let url = url.or(file.url).unwrap_or_else(|| DEFAULT_URL.to_owned());
        Self {
            url: url.trim_end_matches('/').to_owned(),
            token: token.or(file.token).filter(|t| !t.is_empty()),
            radio: radio.or(file.radio).filter(|r| !r.is_empty()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_given_wins_over_the_file() {
        let file = File {
            url: Some("http://far:7434/".into()),
            token: Some("filed".into()),
            radio: Some("Home".into()),
        };
        let settings = Settings::new(None, Some("given".into()), None, file);
        assert_eq!(settings.url, "http://far:7434");
        assert_eq!(settings.token.as_deref(), Some("given"));
        assert_eq!(settings.radio.as_deref(), Some("Home"));
        let bare = Settings::new(None, Some(String::new()), None, File::default());
        assert_eq!(bare.url, DEFAULT_URL);
        assert_eq!(bare.token, None);
    }

    #[test]
    fn the_file_says_only_what_it_can() {
        assert!(toml::from_str::<File>("url = \"http://x\"\nradio = \"Home\"").is_ok());
        assert!(toml::from_str::<File>("adress = \"http://x\"").is_err());
    }
}
