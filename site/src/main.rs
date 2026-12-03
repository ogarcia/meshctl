// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! meshctl's website, in every language it has texts for: the pages in
//! `website/pages/` are templates, each text in them a `{{ key }}` whose
//! words are in `locales/website/<code>.json`, and this puts them together
//! with the rest of `website/` into a directory to publish. English is at
//! its root, every other language in a folder of its code: `es/guide.html`.
//!
//! `{{ @name }}` is what a page says by its language rather than in words:
//!
//! - `@lang`: its code, `es`.
//! - `@root`: the way back to the site's root, `../`, for what is there.
//! - `@url`: the page's own address, whole.
//! - `@alternates`: a `<link rel="alternate">` to the page in each language.
//! - `@locale`, `@locale_alternates`: its locale as Open Graph writes it,
//!   `es_ES`, and a `<meta>` for each of the others'.
//! - `@code`: its code as the language menu shows it, `ES`.
//! - `@languages`: the menu's entries, the page in each language, by the
//!   language's own name, its own marked as the one being read.
//! - `@shots`: the language its screenshots are in, `shots/<lang>-*.webp`,
//!   English's while it has none of its own.
//!
//! ```sh
//! cargo run -p meshctl-site -- target/site
//! ```

use meshctl_locales::{Info, LANGUAGES};
use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// The pages, by their templates' names.
const PAGES: &[&str] = &["index.html", "guide.html", "fakes.html"];

/// The site as its sources have it: its templates and its texts.
struct Site {
    /// `website/`.
    root: PathBuf,
    /// Its address, from `CNAME`, with a slash at the end.
    base: String,
    /// The templates, by page, in the order of [`PAGES`].
    templates: Vec<String>,
    /// The languages there are texts for, English first, and their texts.
    languages: Vec<(&'static Info, HashMap<String, String>)>,
}

impl Site {
    fn read(repository: &Path) -> Result<Self, String> {
        let root = repository.join("website");
        let read = |path: PathBuf| {
            std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))
        };
        let base = format!("https://{}/", read(root.join("CNAME"))?.trim());
        let templates = PAGES
            .iter()
            .map(|page| read(root.join("pages").join(page)))
            .collect::<Result<_, _>>()?;
        let mut languages = Vec::new();
        for info in LANGUAGES {
            let file = repository
                .join("locales/website")
                .join(format!("{}.json", info.code));
            if !file.exists() {
                continue;
            }
            let texts = serde_json::from_str(&read(file.clone())?)
                .map_err(|e| format!("{}: {e}", file.display()))?;
            languages.push((info, texts));
        }
        if languages.first().is_none_or(|(info, _)| info.code != "en") {
            return Err("locales/website/en.json is missing".into());
        }
        Ok(Self {
            root,
            base,
            templates,
            languages,
        })
    }

    /// The folder a language's pages are in, from the root: `es/`.
    fn folder(info: &Info) -> String {
        if info.code == "en" {
            String::new()
        } else {
            format!("{}/", info.code)
        }
    }

    /// A page as it is linked to, from its language's folder: the index as
    /// the folder itself.
    fn linked(page: &str) -> &str {
        if page == "index.html" { "" } else { page }
    }

    fn url(&self, info: &Info, page: &str) -> String {
        format!("{}{}{}", self.base, Self::folder(info), Self::linked(page))
    }

    fn locale(info: &Info) -> String {
        info.bcp47.replace('-', "_")
    }

    /// What `{{ @name }}` says on a page, in a language; each line of it,
    /// when more than one, to go at the placeholder's indent.
    fn variable(&self, name: &str, page: &str, info: &Info) -> Result<Vec<String>, String> {
        let root = if info.code == "en" { "" } else { "../" };
        let others = || self.languages.iter().map(|(other, _)| *other);
        Ok(match name {
            "lang" => vec![info.code.to_owned()],
            "root" => vec![root.to_owned()],
            "url" => vec![self.url(info, page)],
            "alternates" => others()
                .map(|other| (other.code, self.url(other, page)))
                .chain([("x-default", self.url(&LANGUAGES[0], page))])
                .map(|(code, url)| {
                    format!(r#"<link rel="alternate" hreflang="{code}" href="{url}" />"#)
                })
                .collect(),
            "locale" => vec![Self::locale(info)],
            "locale_alternates" => others()
                .filter(|other| other.code != info.code)
                .map(|other| {
                    format!(
                        r#"<meta property="og:locale:alternate" content="{}" />"#,
                        Self::locale(other)
                    )
                })
                .collect(),
            "code" => vec![info.code.to_uppercase()],
            // The one being read first, the rest by their names, for each to
            // find their own at a glance.
            "languages" => {
                let mut menu: Vec<&Info> = others().collect();
                menu.sort_by_key(|other| (other.code != info.code, other.name.to_lowercase()));
                menu.into_iter()
                .map(|other| {
                    let current = if other.code == info.code {
                        r#" aria-current="page""#
                    } else {
                        ""
                    };
                    format!(
                        r#"<li><a href="{root}{}{}" hreflang="{code}" lang="{code}"{current}>{}</a></li>"#,
                        Self::folder(other),
                        Self::linked(page),
                        other.name,
                        code = other.code,
                    )
                })
                .collect()
            }
            "shots" => {
                let own = self.root.join(format!("shots/{}-map.webp", info.code));
                vec![if own.exists() { info.code } else { "en" }.to_owned()]
            }
            _ => return Err(format!("{page}: no variable @{name}")),
        })
    }

    /// A page in a language: each `{{ key }}` its text, English's where the
    /// language has none.
    fn render(&self, page: &str, language: usize) -> Result<String, String> {
        let at = PAGES.iter().position(|p| *p == page).ok_or(page)?;
        let template = &self.templates[at];
        let (info, texts) = &self.languages[language];
        let english = &self.languages[0].1;
        let mut out = String::with_capacity(template.len() * 2);
        let mut rest = template.as_str();
        while let Some(start) = rest.find("{{ ") {
            out.push_str(&rest[..start]);
            let after = &rest[start + 3..];
            let end = after
                .find(" }}")
                .ok_or_else(|| format!("{page}: a {{{{ not closed"))?;
            let name = &after[..end];
            if let Some(variable) = name.strip_prefix('@') {
                let indent: String = out
                    .rsplit('\n')
                    .next()
                    .unwrap_or_default()
                    .chars()
                    .take_while(|c| c.is_whitespace())
                    .collect();
                out.push_str(
                    &self
                        .variable(variable, page, info)?
                        .join(&format!("\n{indent}")),
                );
            } else {
                let text = texts
                    .get(name)
                    .or_else(|| english.get(name))
                    .ok_or_else(|| format!("{page}: no text {name}"))?;
                out.push_str(text);
            }
            rest = &after[end + 3..];
        }
        out.push_str(rest);
        Ok(out)
    }

    /// Everything into `out`: `website/` but its templates and its README,
    /// and each page in each language. What is in `out` already and not made
    /// again is left as it is.
    fn build(&self, out: &Path) -> Result<usize, String> {
        copy(
            &self.root,
            out,
            &[self.root.join("pages"), self.root.join("README.md")],
        )?;
        let mut made = 0;
        for (at, (info, _)) in self.languages.iter().enumerate() {
            let folder = out.join(Self::folder(info));
            std::fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
            for page in PAGES {
                let file = folder.join(page);
                std::fs::write(&file, self.render(page, at)?)
                    .map_err(|e| format!("{}: {e}", file.display()))?;
                made += 1;
            }
        }
        Ok(made)
    }
}

/// A directory into another, but for some of what is in it.
fn copy(from: &Path, to: &Path, but: &[PathBuf]) -> Result<(), String> {
    let failed = |path: &Path, e: std::io::Error| format!("{}: {e}", path.display());
    std::fs::create_dir_all(to).map_err(|e| failed(to, e))?;
    for entry in std::fs::read_dir(from).map_err(|e| failed(from, e))? {
        let path = entry.map_err(|e| failed(from, e))?.path();
        if but.contains(&path) {
            continue;
        }
        let target = to.join(path.file_name().unwrap_or_default());
        if path.is_dir() {
            copy(&path, &target, but)?;
        } else {
            std::fs::copy(&path, &target).map_err(|e| failed(&path, e))?;
        }
    }
    Ok(())
}

/// The repository this crate is in.
fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the crate is in the repository")
        .to_path_buf()
}

fn main() -> ExitCode {
    let repository = repository();
    let out = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| repository.join("target/site"));
    let made = Site::read(&repository).and_then(|site| {
        let made = site.build(&out)?;
        let mut said = String::new();
        for (info, _) in &site.languages {
            let _ = write!(said, " {}", info.code);
        }
        Ok((made, said))
    });
    match made {
        Ok((made, said)) => {
            println!("{made} pages, in{said}, into {}", out.display());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("meshctl-site: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn site() -> Site {
        Site::read(&repository()).unwrap()
    }

    /// What a translation keeps of a text: its tags, as written, in any
    /// order, but for the words in them, which are its own.
    fn tags(text: &str) -> Vec<String> {
        let mut found = Vec::new();
        let mut rest = text;
        while let Some(start) = rest.find('<') {
            let Some(end) = rest[start..].find('>') else {
                break;
            };
            let mut tag = rest[start..start + end + 1].to_owned();
            for attribute in [" aria-label=\"", " alt=\"", " title=\""] {
                if let Some(at) = tag.find(attribute) {
                    let from = at + attribute.len();
                    if let Some(to) = tag[from..].find('"') {
                        tag.replace_range(from..from + to, "");
                    }
                }
            }
            found.push(tag);
            rest = &rest[start + end + 1..];
        }
        found.sort_unstable();
        found
    }

    /// The keys the templates use.
    fn used(site: &Site) -> BTreeSet<String> {
        let mut keys = BTreeSet::new();
        for template in &site.templates {
            for piece in template.split("{{ ").skip(1) {
                let key = piece.split(" }}").next().unwrap();
                if !key.starts_with('@') {
                    keys.insert(key.to_owned());
                }
            }
        }
        keys
    }

    #[test]
    fn every_page_is_made_in_every_language() {
        let site = site();
        assert!(site.languages.len() > 1);
        for at in 0..site.languages.len() {
            for page in PAGES {
                let made = site.render(page, at).unwrap();
                assert!(!made.contains("{{"), "{page}");
                let code = site.languages[at].0.code;
                assert!(made.contains(&format!(r#"<html lang="{code}">"#)), "{page}");
            }
        }
    }

    #[test]
    fn every_text_english_has_is_used_and_every_language_has_it() {
        let site = site();
        let english: BTreeSet<String> = site.languages[0].1.keys().cloned().collect();
        assert_eq!(used(&site), english);
        for (info, texts) in &site.languages[1..] {
            let own: BTreeSet<String> = texts.keys().cloned().collect();
            assert_eq!(own, english, "{}", info.code);
        }
    }

    #[test]
    fn every_translation_keeps_the_markup_and_quotes_none() {
        let site = site();
        for (info, texts) in &site.languages {
            for (key, text) in texts {
                assert_eq!(
                    tags(text),
                    tags(&site.languages[0].1[key]),
                    "{}: {key}",
                    info.code
                );
                // Some go in an attribute, between straight quotes.
                let words: String = text
                    .split('<')
                    .map(|s| s.split_once('>').map_or(s, |(_, w)| w))
                    .collect();
                assert!(!words.contains('"'), "{}: {key}", info.code);
            }
        }
    }

    #[test]
    fn each_language_is_linked_from_the_others() {
        let site = site();
        let es = site
            .languages
            .iter()
            .position(|(info, _)| info.code == "es")
            .unwrap();
        let english = site.render("guide.html", 0).unwrap();
        let spanish = site.render("guide.html", es).unwrap();
        assert!(english.contains(r#"<link rel="stylesheet" href="meshctl.css" />"#));
        assert!(spanish.contains(r#"<link rel="stylesheet" href="../meshctl.css" />"#));
        assert!(english.contains(r#"href="es/guide.html" hreflang="es""#));
        assert!(spanish.contains(r#"href="../guide.html" hreflang="en""#));
        assert!(spanish.contains(
            r#"<a href="../es/guide.html" hreflang="es" lang="es" aria-current="page">Español</a>"#
        ));
        assert!(spanish.contains(r#"<span class="mc-lang-code">ES</span>"#));
        // The menu: the language being read first, the rest by their names.
        let menu: Vec<&str> = spanish
            .split(r#"<details class="mc-lang">"#)
            .nth(1)
            .and_then(|after| after.split("</details>").next())
            .unwrap()
            .split(r#"<li><a href=""#)
            .skip(1)
            .map(|entry| {
                entry
                    .split("</a>")
                    .next()
                    .unwrap()
                    .rsplit('>')
                    .next()
                    .unwrap()
            })
            .collect();
        let mut rest: Vec<&str> = site
            .languages
            .iter()
            .map(|(info, _)| info.name)
            .filter(|name| *name != "Español")
            .collect();
        rest.sort_by_key(|name| name.to_lowercase());
        assert_eq!(menu[0], "Español");
        assert_eq!(menu[1..], rest);
        assert!(spanish.contains(
            r#"<link rel="canonical" href="https://meshctl.ogarcia.me/es/guide.html" />"#
        ));
        assert!(spanish.contains(
            r#"<link rel="alternate" hreflang="x-default" href="https://meshctl.ogarcia.me/guide.html" />"#
        ));
        let index = site.render("index.html", es).unwrap();
        assert!(index.contains(r#"href="../" hreflang="en""#));
        assert!(index.contains(r#"src="../shots/es-map.webp""#));
    }
}
