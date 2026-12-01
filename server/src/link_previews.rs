// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! What a web address in a message shows of its page: its Open Graph tags,
//! or failing those its title and description, and its image if it has one
//! small enough. Asked for by the daemon, not the browser, and kept a while.
//!
//! Anyone in the mesh can send an address, so the daemon only goes out to
//! the internet for it: never to a private, local or reserved address, even
//! if a name resolves to one or a redirection leads there. It reads no more
//! than the start of a page, and gives up after a few seconds.

use crate::store::{KeptPreview as Kept, Store};
use std::io::Read;
use std::net::{IpAddr, Ipv4Addr};
use std::time::Duration;
use tokio::sync::Semaphore;
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{DefaultConnector, NextTimeout};
use ureq::{Agent, ResponseExt};

/// The longest address asked for.
pub const URL_MOST: usize = 2048;

/// How much of a page is read, its head in it: the most of them do.
const PAGE_MOST: u64 = 512 * 1024;

/// The largest image kept, in bytes.
const IMAGE_MOST: u64 = 512 * 1024;

/// How long a page, or its image, is waited for.
const WAIT: Duration = Duration::from_secs(8);

/// How many redirections are followed.
const REDIRECTS: u32 = 5;

/// The most characters of a title, and of a description.
const TITLE_MOST: usize = 200;
const DESCRIPTION_MOST: usize = 400;

/// The images kept, by their type: those a browser shows.
const IMAGE_TYPES: &[&str] = &[
    "image/png",
    "image/jpeg",
    "image/gif",
    "image/webp",
    "image/avif",
    "image/svg+xml",
];

/// How many pages are asked for at once, at most.
static ASKING: Semaphore = Semaphore::const_new(4);

/// Whether an address is one to ask: a web one, not too long.
pub fn askable(url: &str) -> bool {
    let lower = url.get(..8).unwrap_or(url).to_ascii_lowercase();
    (lower.starts_with("http://") || lower.starts_with("https://"))
        && url.len() <= URL_MOST
        && !url.chars().any(char::is_whitespace)
}

/// What a page says of itself, as kept or asked for now; none if it says
/// nothing, or could not be had.
pub async fn preview(store: &Store, url: &str) -> Option<Kept> {
    match store.link_preview(url).await {
        Ok(Some(kept)) => return kept,
        Ok(None) => {}
        Err(err) => tracing::warn!(error = format_args!("{err:#}"), "cannot read a preview"),
    }
    let _turn = ASKING.acquire().await.ok()?;
    let asked = url.to_owned();
    let told = tokio::task::spawn_blocking(move || ask(&asked))
        .await
        .ok()
        .flatten();
    if let Err(err) = store.keep_link_preview(url, told.as_ref()).await {
        tracing::warn!(error = format_args!("{err:#}"), "cannot keep a preview");
    }
    told
}

/// Resolves names as the system does, keeping only public addresses.
#[derive(Debug)]
struct PublicOnly;

impl Resolver for PublicOnly {
    fn resolve(
        &self,
        uri: &ureq::http::Uri,
        config: &ureq::config::Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let all = DefaultResolver::default().resolve(uri, config, timeout)?;
        let mut public = self.empty();
        for addr in all.iter().filter(|a| is_public(a.ip())) {
            public.push(*addr);
        }
        if public.is_empty() {
            tracing::debug!(%uri, "not asked: not a public address");
            return Err(ureq::Error::HostNotFound);
        }
        Ok(public)
    }
}

/// Whether an address is one on the internet: not private, local, shared,
/// reserved or for documentation.
fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => is_public_v4(ip),
        IpAddr::V6(ip) => {
            if let Some(v4) = ip.to_ipv4_mapped() {
                return is_public_v4(v4);
            }
            let first = ip.segments()[0];
            // NAT64's well-known prefix, an IPv4 address in its last bits.
            if ip.segments()[..6] == [0x64, 0xff9b, 0, 0, 0, 0] {
                let [.., a, b, c, d] = ip.octets();
                return is_public_v4(Ipv4Addr::new(a, b, c, d));
            }
            !(ip.is_unspecified()
                || ip.is_loopback()
                || ip.is_multicast()
                // Unique local, fc00::/7, and link-local, fe80::/10.
                || first & 0xfe00 == 0xfc00
                || first & 0xffc0 == 0xfe80
                // Documentation, 2001:db8::/32.
                || (first == 0x2001 && ip.segments()[1] == 0x0db8))
        }
    }
}

fn is_public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(ip.is_unspecified()
        || ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_documentation()
        || ip.is_multicast()
        || a == 0
        // Shared, 100.64.0.0/10; IETF's, 192.0.0.0/24; benchmarking,
        // 198.18.0.0/15; reserved, 240.0.0.0/4.
        || (a == 100 && b & 0xc0 == 64)
        || (a == 192 && b == 0 && c == 0)
        || (a == 198 && b & 0xfe == 18)
        || a >= 240)
}

fn agent() -> Agent {
    let config = Agent::config_builder()
        .timeout_global(Some(WAIT))
        .max_redirects(REDIRECTS)
        .proxy(None)
        .user_agent(concat!(
            "meshctl/",
            env!("CARGO_PKG_VERSION"),
            " (link preview; +https://meshctl.ogarcia.me)"
        ))
        .build();
    Agent::with_parts(config, DefaultConnector::default(), PublicOnly)
}

/// Asks for a page and its image: what it says of itself, if anything.
fn ask(url: &str) -> Option<Kept> {
    let agent = agent();
    let mut page = agent
        .get(url)
        .header("Accept", "text/html,application/xhtml+xml")
        .call()
        .inspect_err(|err| tracing::debug!(url, %err, "no preview"))
        .ok()?;
    let html = matches!(
        page.body().mime_type(),
        Some("text/html" | "application/xhtml+xml")
    );
    if !html {
        return None;
    }
    let at = page.get_uri().to_string();
    let mut bytes = Vec::new();
    page.body_mut()
        .as_reader()
        .take(PAGE_MOST)
        .read_to_end(&mut bytes)
        .ok()?;
    let tags = read(&String::from_utf8_lossy(&bytes));
    if tags.title.is_none() && tags.description.is_none() {
        return None;
    }
    let image = tags
        .image
        .as_deref()
        .and_then(|image| joined(&at, image))
        .and_then(|image| fetch_image(&agent, &image));
    Some(Kept {
        title: tags.title,
        description: tags.description,
        site_name: tags.site_name,
        image,
    })
}

/// An image, and its type, if it is one a browser shows and not too large.
fn fetch_image(agent: &Agent, url: &str) -> Option<(Vec<u8>, String)> {
    let mut image = agent
        .get(url)
        .header("Accept", "image/*")
        .call()
        .inspect_err(|err| tracing::debug!(url, %err, "no image for a preview"))
        .ok()?;
    let kind = image.body().mime_type()?.to_ascii_lowercase();
    if !IMAGE_TYPES.contains(&kind.as_str()) {
        return None;
    }
    let mut bytes = Vec::new();
    image
        .body_mut()
        .as_reader()
        .take(IMAGE_MOST + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    let fits = u64::try_from(bytes.len()).is_ok_and(|len| len <= IMAGE_MOST);
    (fits && !bytes.is_empty()).then_some((bytes, kind))
}

/// What a page's head says of it.
#[derive(Debug, Default, PartialEq, Eq)]
struct Tags {
    title: Option<String>,
    description: Option<String>,
    site_name: Option<String>,
    /// Its image's address, as written.
    image: Option<String>,
}

/// Reads a page's head: its Open Graph tags first, Twitter's after, and
/// its own title and description last.
fn read(html: &str) -> Tags {
    let lower = html.to_ascii_lowercase();
    let head = lower.find("</head").map_or(html, |end| &html[..end]);
    let lower = &lower[..head.len()];
    let mut metas: Vec<(String, String)> = Vec::new();
    let mut from = 0;
    while let Some(start) = lower[from..].find("<meta").map(|i| from + i) {
        let Some(end) = lower[start..].find('>').map(|i| start + i) else {
            break;
        };
        let attributes = attributes(&head[start + 5..end]);
        let key = attributes
            .iter()
            .find(|(name, _)| name == "property" || name == "name")
            .map(|(_, value)| value.to_ascii_lowercase());
        let content = attributes
            .into_iter()
            .find(|(name, _)| name == "content")
            .map(|(_, value)| value);
        if let (Some(key), Some(content)) = (key, content) {
            metas.push((key, content));
        }
        from = end;
    }
    let first = |keys: &[&str]| {
        keys.iter().find_map(|key| {
            metas
                .iter()
                .find(|(k, v)| k == key && !v.trim().is_empty())
                .map(|(_, v)| v.clone())
        })
    };
    let own_title = lower.find("<title").and_then(|start| {
        let open = start + lower[start..].find('>')? + 1;
        let close = open + lower[open..].find("</title")?;
        Some(head[open..close].to_owned())
    });
    let tidy = |text: Option<String>, most: usize| {
        text.map(|t| shortened(&decoded(&t), most))
            .filter(|t| !t.is_empty())
    };
    Tags {
        title: tidy(
            first(&["og:title", "twitter:title"]).or(own_title),
            TITLE_MOST,
        ),
        description: tidy(
            first(&["og:description", "twitter:description", "description"]),
            DESCRIPTION_MOST,
        ),
        site_name: tidy(first(&["og:site_name"]), TITLE_MOST),
        image: first(&[
            "og:image:secure_url",
            "og:image",
            "og:image:url",
            "twitter:image",
            "twitter:image:src",
        ])
        .map(|image| decoded(&image)),
    }
}

/// A tag's attributes, their names in lower case: quoted with either
/// quote, or not at all.
fn attributes(tag: &str) -> Vec<(String, String)> {
    let mut found = Vec::new();
    let mut rest = tag;
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '/');
        if rest.is_empty() {
            return found;
        }
        let name_end = rest
            .find(|c: char| c.is_whitespace() || c == '=' || c == '/')
            .unwrap_or(rest.len());
        let name = rest[..name_end].to_ascii_lowercase();
        rest = rest[name_end..].trim_start();
        let Some(after) = rest.strip_prefix('=') else {
            found.push((name, String::new()));
            continue;
        };
        let after = after.trim_start();
        let (value, left) = match after.chars().next() {
            Some(quote @ ('"' | '\'')) => {
                let inner = &after[1..];
                let end = inner.find(quote).unwrap_or(inner.len());
                (&inner[..end], inner.get(end + 1..).unwrap_or(""))
            }
            _ => {
                let end = after.find(char::is_whitespace).unwrap_or(after.len());
                (&after[..end], &after[end..])
            }
        };
        found.push((name, value.to_owned()));
        rest = left;
    }
}

/// Text with its character references read, as HTML writes them.
fn decoded(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        rest = &rest[amp..];
        let reference = rest[1..]
            .find(';')
            .filter(|end| *end <= 10)
            .map(|end| &rest[1..=end]);
        let character = reference.and_then(|name| match name {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            _ => {
                let number = name.strip_prefix('#')?;
                let code = match number.strip_prefix(['x', 'X']) {
                    Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                    None => number.parse().ok()?,
                };
                char::from_u32(code)
            }
        });
        match (character, reference) {
            (Some(c), Some(name)) => {
                out.push(c);
                rest = &rest[name.len() + 2..];
            }
            _ => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Text on one line, its spaces single, cut with an ellipsis past the
/// characters given.
fn shortened(text: &str, most: usize) -> String {
    let single = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if single.chars().count() <= most {
        return single;
    }
    let cut: String = single.chars().take(most - 1).collect();
    format!("{}…", cut.trim_end())
}

/// An address as a page refers to it, from the page's own: whole, from the
/// root of its site, or next to it. None for any but web ones.
fn joined(base: &str, href: &str) -> Option<String> {
    let href = href.trim();
    if askable(href) {
        return Some(href.to_owned());
    }
    let (scheme, rest) = base.split_once("://")?;
    if let Some(other) = href.strip_prefix("//") {
        let whole = format!("{scheme}://{other}");
        return askable(&whole).then_some(whole);
    }
    // Another scheme: data:, javascript: and the like.
    if href[..href.find(['/', '?', '#']).unwrap_or(href.len())].contains(':') {
        return None;
    }
    let host_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let site = format!("{scheme}://{}", &rest[..host_end]);
    let whole = if href.starts_with('/') {
        format!("{site}{href}")
    } else {
        let path = &rest[host_end..];
        let path = &path[..path.find(['?', '#']).unwrap_or(path.len())];
        let dir = &path[..path.rfind('/').map_or(0, |i| i + 1)];
        let dir = if dir.is_empty() { "/" } else { dir };
        format!("{site}{dir}{href}")
    };
    askable(&whole).then_some(whole)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_says_what_it_is_by_open_graph_first() {
        let page = r#"<!doctype html><html><head>
            <title>Own &amp; title</title>
            <meta name="description" content="Its own">
            <META property='og:title' content='O Zulo &#8212; &quot;malla&quot;'>
            <meta content="La   malla
                de Galicia" property="og:description" />
            <meta property=og:site_name content=Zulo>
            <meta property="og:image" content="/img/a.png?x=1&amp;y=2">
            </head><body><meta property="og:title" content="Not this"></body>"#;
        assert_eq!(
            read(page),
            Tags {
                title: Some("O Zulo — \"malla\"".into()),
                description: Some("La malla de Galicia".into()),
                site_name: Some("Zulo".into()),
                image: Some("/img/a.png?x=1&y=2".into()),
            }
        );
        let plain = "<head><title>\n  Just a title </title></head>";
        assert_eq!(
            read(plain),
            Tags {
                title: Some("Just a title".into()),
                ..Tags::default()
            }
        );
        assert_eq!(read("<p>nothing</p>"), Tags::default());
    }

    #[test]
    fn long_text_is_cut() {
        assert_eq!(shortened("abcdef", 4), "abc…");
        assert_eq!(shortened(" a  b ", 4), "a b");
        assert_eq!(decoded("a &bogus b &#x41;&#66;"), "a &bogus b AB");
    }

    #[test]
    fn images_are_found_from_the_page() {
        let page = "https://a.org/news/today.html?id=3";
        assert_eq!(
            joined(page, "https://cdn.org/i.png").as_deref(),
            Some("https://cdn.org/i.png")
        );
        assert_eq!(
            joined(page, "//cdn.org/i.png").as_deref(),
            Some("https://cdn.org/i.png")
        );
        assert_eq!(
            joined(page, "/i.png").as_deref(),
            Some("https://a.org/i.png")
        );
        assert_eq!(
            joined(page, "i.png").as_deref(),
            Some("https://a.org/news/i.png")
        );
        assert_eq!(
            joined("https://a.org", "i.png").as_deref(),
            Some("https://a.org/i.png")
        );
        assert_eq!(joined(page, "data:image/png;base64,AAAA"), None);
        assert_eq!(joined(page, "javascript:alert(1)"), None);
    }

    #[test]
    fn only_public_addresses_are_asked() {
        for private in [
            "127.0.0.1",
            "10.1.2.3",
            "192.168.1.10",
            "172.16.0.1",
            "169.254.169.254",
            "100.64.0.1",
            "0.0.0.0",
            "::1",
            "fd00::1",
            "fe80::1",
            "::ffff:192.168.1.1",
            "64:ff9b::a00:1",
        ] {
            assert!(!is_public(private.parse().unwrap()), "{private}");
        }
        for public in ["1.1.1.1", "93.184.215.14", "2606:4700::1111"] {
            assert!(is_public(public.parse().unwrap()), "{public}");
        }
        assert!(askable("https://a.org/x"));
        assert!(askable("HTTP://a.org"));
        assert!(!askable("ftp://a.org"));
        assert!(!askable("https://a.org/x y"));
    }
}
