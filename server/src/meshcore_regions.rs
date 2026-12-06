// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! The regions of a MeshCore repeater or room, by its console, as its
//! admin: read from the tree `region` says and `region default`, and
//! changed by the commands that take the tree it has to the one wanted,
//! in an order the firmware takes them in (`CommonCLI::handleRegionCmd`),
//! then saved.

use meshctl_api::{NodeRegion, NodeRegions};
use std::collections::{BTreeMap, BTreeSet};

/// As many regions as the firmware keeps (`MAX_REGION_ENTRIES`).
pub const MOST: usize = 32;
/// The longest name it keeps, as its 31 bytes with the NUL.
const LONGEST: usize = 30;
/// As long as a reply gets: one this long may have been cut.
const REPLY_MOST: usize = 158;

/// A region by the name the firmware finds it by: with no `#` before.
fn key(name: &str) -> &str {
    name.strip_prefix('#').unwrap_or(name)
}

/// The tree `region` says, a line each: its depth as so many spaces, its
/// name, `^` after its home, ` F` after one it floods in; the wildcard
/// first. None if it is not one, or may have been cut.
pub fn tree(said: &str) -> Option<NodeRegions> {
    if said.len() >= REPLY_MOST {
        return None;
    }
    let mut regions = NodeRegions::default();
    // The names above the line read, by depth.
    let mut above: Vec<String> = Vec::new();
    for line in said.lines().filter(|l| !l.trim().is_empty()) {
        let depth = line.len() - line.trim_start_matches(' ').len();
        let mut words = line.split_whitespace();
        let mut name = words.next()?.to_owned();
        let flood = words.next() == Some("F");
        let home = name.ends_with('^');
        if home {
            name.pop();
        }
        if depth == 0 {
            if name != "*" || !above.is_empty() {
                return None;
            }
            regions.wildcard_flood = flood;
            above.push(name);
            continue;
        }
        if depth > above.len() || above.is_empty() {
            return None;
        }
        above.truncate(depth);
        let parent = (depth > 1).then(|| above[depth - 1].clone());
        if home {
            regions.home = Some(name.clone());
        }
        regions.regions.push(NodeRegion {
            name: name.clone(),
            parent,
            flood,
        });
        above.push(name);
    }
    (!above.is_empty()).then_some(regions)
}

/// The region `region default` says it sends its own in: none for
/// `<null>`. None if it is not what it says.
pub fn default(said: &str) -> Option<Option<String>> {
    let name = said.trim().strip_prefix("default scope is ")?.trim();
    Some((name != "<null>" && !name.is_empty()).then(|| name.to_owned()))
}

/// Why a tree is not one the node can have, if it is not.
pub fn invalid(wanted: &NodeRegions) -> Option<String> {
    if wanted.regions.len() > MOST {
        return Some("regions".to_owned());
    }
    let mut names = BTreeSet::new();
    for region in &wanted.regions {
        let fine = !region.name.is_empty()
            && region.name.len() <= LONGEST
            && region.name != "*"
            && region
                .name
                .bytes()
                .all(|c| c == b'-' || c == b'$' || c == b'#' || c.is_ascii_digit() || c >= b'A');
        if !fine || !names.insert(key(&region.name).to_owned()) {
            return Some(format!("region {}", region.name));
        }
    }
    let parents: BTreeMap<&str, Option<&str>> = wanted
        .regions
        .iter()
        .map(|r| (key(&r.name), r.parent.as_deref().map(key)))
        .collect();
    for region in &wanted.regions {
        // Up to the wildcard, through those it has, never round.
        let mut at = key(&region.name);
        let mut seen = BTreeSet::new();
        while let Some(Some(parent)) = parents.get(at) {
            if !parents.contains_key(parent) || !seen.insert(*parent) {
                return Some(format!("parent of {}", region.name));
            }
            at = parent;
        }
    }
    for (what, name) in [("home", &wanted.home), ("default", &wanted.default)] {
        if name.as_deref().is_some_and(|n| !names.contains(key(n))) {
            return Some(what.to_owned());
        }
    }
    None
}

/// How deep a region is in a tree: 1 under the wildcard.
fn depth(regions: &NodeRegions, name: &str) -> usize {
    let mut depth = 1;
    let mut at = key(name).to_owned();
    while let Some(parent) = regions
        .regions
        .iter()
        .find(|r| key(&r.name) == at)
        .and_then(|r| r.parent.as_deref())
    {
        depth += 1;
        at = key(parent).to_owned();
        if depth > MOST {
            break;
        }
    }
    depth
}

/// The commands that take the regions a node has to those wanted, valid,
/// `region save` last; none if they are the same. Each put where its
/// parent is already, new ones and those moved; then those gone, the
/// deepest first; then its default, which floods, as the firmware has it;
/// then which flood; then its home.
pub fn commands(had: &NodeRegions, wanted: &NodeRegions) -> Vec<String> {
    let mut commands = Vec::new();
    let old: BTreeMap<&str, &NodeRegion> = had.regions.iter().map(|r| (key(&r.name), r)).collect();
    let new: BTreeSet<&str> = wanted.regions.iter().map(|r| key(&r.name)).collect();
    // Whether each floods once put: a put one does.
    let mut floods: BTreeMap<String, bool> = had
        .regions
        .iter()
        .map(|r| (key(&r.name).to_owned(), r.flood))
        .collect();

    let mut put: Vec<&NodeRegion> = wanted.regions.iter().collect();
    put.sort_by_key(|r| depth(wanted, &r.name));
    for region in put {
        let parent = region.parent.as_deref().map(key);
        let moved = old
            .get(key(&region.name))
            .is_none_or(|was| was.parent.as_deref().map(key) != parent);
        if moved {
            commands.push(match &region.parent {
                Some(parent) => format!("region put {} {parent}", region.name),
                None => format!("region put {}", region.name),
            });
            floods.insert(key(&region.name).to_owned(), true);
        }
    }

    let mut gone: Vec<&NodeRegion> = had
        .regions
        .iter()
        .filter(|r| !new.contains(key(&r.name)))
        .collect();
    gone.sort_by_key(|r| std::cmp::Reverse(depth(had, &r.name)));
    for region in gone {
        commands.push(format!("region remove {}", key(&region.name)));
    }

    let default_of = |r: &NodeRegions| r.default.as_deref().map(key).map(str::to_owned);
    if default_of(had) != default_of(wanted) {
        commands.push(format!(
            "region default {}",
            wanted.default.as_deref().map_or("<null>", key)
        ));
        if let Some(default) = default_of(wanted) {
            floods.insert(default, true);
        }
    }

    if had.wildcard_flood != wanted.wildcard_flood {
        let how = if wanted.wildcard_flood {
            "allowf"
        } else {
            "denyf"
        };
        commands.push(format!("region {how} *"));
    }
    for region in &wanted.regions {
        let name = key(&region.name);
        if floods.get(name) != Some(&region.flood) {
            let how = if region.flood { "allowf" } else { "denyf" };
            commands.push(format!("region {how} {name}"));
        }
    }

    let home_of = |r: &NodeRegions| r.home.as_deref().map(key).map(str::to_owned);
    if home_of(had) != home_of(wanted) {
        commands.push(format!(
            "region home {}",
            wanted.home.as_deref().map_or("*", key)
        ));
    }

    if !commands.is_empty() {
        commands.push("region save".to_owned());
    }
    commands
}

/// Whether the node took a region command: anything but an error.
pub fn took(reply: &str) -> bool {
    let reply = reply.trim_start();
    !reply.starts_with("Err") && !reply.starts_with("??")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn region(name: &str, parent: Option<&str>, flood: bool) -> NodeRegion {
        NodeRegion {
            name: name.to_owned(),
            parent: parent.map(str::to_owned),
            flood,
        }
    }

    #[test]
    fn its_tree_is_read_as_it_says_it() {
        let said = "* F\n galicia^ F\n  coruna F\n  lugo\n iberia F\n";
        let read = tree(said).unwrap();
        assert!(read.wildcard_flood);
        assert_eq!(read.home.as_deref(), Some("galicia"));
        assert_eq!(
            read.regions,
            vec![
                region("galicia", None, true),
                region("coruna", Some("galicia"), true),
                region("lugo", Some("galicia"), false),
                region("iberia", None, true),
            ]
        );
        // Just the wildcard, which does not flood.
        assert_eq!(tree("*\n").unwrap(), NodeRegions::default());
        // Not a tree, or one cut.
        assert_eq!(tree("  galicia F\n"), None);
        assert_eq!(tree(&format!("* F\n {}\n", "a".repeat(160))), None);
        assert_eq!(default(" default scope is <null>"), Some(None));
        assert_eq!(
            default(" default scope is galicia"),
            Some(Some("galicia".to_owned()))
        );
        assert_eq!(default("Err - ??"), None);
    }

    #[test]
    fn a_tree_the_node_cannot_have_is_told() {
        let mut wanted = NodeRegions {
            regions: vec![
                region("galicia", None, true),
                region("coruna", Some("galicia"), true),
            ],
            ..NodeRegions::default()
        };
        assert_eq!(invalid(&wanted), None);
        wanted.home = Some("lugo".into());
        assert_eq!(invalid(&wanted).as_deref(), Some("home"));
        wanted.home = None;
        wanted.regions.push(region("#galicia", None, true));
        assert!(invalid(&wanted).is_some());
        wanted.regions.pop();
        wanted.regions.push(region("a b", None, true));
        assert!(invalid(&wanted).is_some());
        wanted.regions.pop();
        // Round, or under one it does not have.
        wanted.regions[0].parent = Some("coruna".into());
        assert!(invalid(&wanted).is_some());
        wanted.regions[0].parent = Some("lugo".into());
        assert!(invalid(&wanted).is_some());
    }

    #[test]
    fn the_commands_go_parents_first_and_the_gone_last() {
        let had = tree("* F\n galicia^ F\n  coruna F\n  lugo\n iberia F\n").unwrap();
        assert!(commands(&had, &had).is_empty());
        let wanted = NodeRegions {
            regions: vec![
                region("iberia", None, true),
                region("galicia", Some("iberia"), true),
                region("coruna", Some("galicia"), false),
                region("#ourense", Some("galicia"), true),
            ],
            wildcard_flood: false,
            home: Some("coruna".into()),
            default: Some("galicia".into()),
        };
        assert_eq!(
            commands(&had, &wanted),
            vec![
                "region put galicia iberia",
                "region put #ourense galicia",
                "region remove lugo",
                "region default galicia",
                "region denyf *",
                "region denyf coruna",
                "region home coruna",
                "region save",
            ]
        );
    }
}
