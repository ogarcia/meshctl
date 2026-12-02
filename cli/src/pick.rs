// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! Which radio, channel or node is meant, as written on the command line:
//! by number or id, or by name, whichever case.

use crate::i18n::{t, tf};
use anyhow::{Result, bail};
use meshctl_api::{Channel, Node, Radio};

/// Radios as they can be written to say each: by their number in the list.
fn listed<'a>(radios: impl IntoIterator<Item = (usize, &'a Radio)>) -> String {
    radios
        .into_iter()
        .map(|(at, r)| format!("{} ({})", at + 1, r.name))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The radio meant: by its number in the list, 1 the first, as `radios`
/// shows them and the panel orders them; or by its name, whole or a part of
/// it, which saves writing its spaces and emoji.
///
/// # Errors
///
/// If there is none so, or more than one.
pub fn radio_named<'a>(radios: &'a [Radio], wanted: &str) -> Result<&'a Radio> {
    if radios.is_empty() {
        bail!(t("error.no_radios"));
    }
    if let Ok(number) = wanted.parse::<usize>() {
        return match number.checked_sub(1).and_then(|at| radios.get(at)) {
            Some(radio) => Ok(radio),
            None => bail!(tf(
                "error.no_such_radio",
                &[
                    ("radio", wanted),
                    ("radios", &listed(radios.iter().enumerate()))
                ]
            )),
        };
    }
    let find = |part: bool| -> Vec<(usize, &'a Radio)> {
        radios
            .iter()
            .enumerate()
            .filter(|(_, r)| named(&r.name, wanted, part))
            .collect()
    };
    let found = match find(false) {
        whole if whole.is_empty() => find(true),
        whole => whole,
    };
    match found.as_slice() {
        [] => bail!(tf(
            "error.no_such_radio",
            &[
                ("radio", wanted),
                ("radios", &listed(radios.iter().enumerate()))
            ]
        )),
        [(_, radio)] => Ok(radio),
        many => bail!(tf(
            "error.ambiguous",
            &[("what", wanted), ("which", &listed(many.iter().copied()))]
        )),
    }
}

/// The radio meant, as [`radio_named`]; with none said, the only one.
///
/// # Errors
///
/// If there is none so, or several and none said.
pub fn radio<'a>(radios: &'a [Radio], wanted: Option<&str>) -> Result<&'a Radio> {
    match (wanted, radios) {
        (Some(wanted), _) => radio_named(radios, wanted),
        (None, []) => bail!(t("error.no_radios")),
        (None, [radio]) => Ok(radio),
        (None, _) => bail!(tf(
            "error.which_radio",
            &[("radios", &listed(radios.iter().enumerate()))]
        )),
    }
}

/// The radios meant, for what only reads: the one said, or all of them.
///
/// # Errors
///
/// If there is none so, or none at all.
pub fn radios<'a>(radios: &'a [Radio], wanted: Option<&str>) -> Result<Vec<&'a Radio>> {
    match wanted {
        Some(wanted) => Ok(vec![radio_named(radios, wanted)?]),
        None if radios.is_empty() => bail!(t("error.no_radios")),
        None => Ok(radios.iter().collect()),
    }
}

/// Where a message goes, or comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum To {
    Channel(u32),
    Node(u32),
}

/// A node's number, written as its id, `!` and eight hex digits.
fn node_id(text: &str) -> Option<u32> {
    let hex = text.strip_prefix('!')?;
    u32::from_str_radix(hex, 16).ok()
}

/// Whether a name is the one written, whichever case, and with or without
/// the `#` a MeshCore channel's may have; or, `part`, has it within.
fn named(name: &str, wanted: &str, part: bool) -> bool {
    let bare = |s: &str| s.trim_start_matches('#').to_lowercase();
    let (name, wanted) = (bare(name), bare(wanted));
    !name.is_empty()
        && if part {
            name.contains(&wanted)
        } else {
            name == wanted
        }
}

/// The nodes a name is: by short name or long.
fn nodes_named<'a>(nodes: &'a [Node], wanted: &str, part: bool) -> Vec<&'a Node> {
    nodes
        .iter()
        .filter(|n| {
            [&n.short_name, &n.long_name]
                .into_iter()
                .flatten()
                .any(|name| named(name, wanted, part))
        })
        .collect()
}

/// What a name is, as written whole; or, if nothing is, with it within.
fn whole_or_part<'a, T>(find: impl Fn(bool) -> Vec<&'a T>) -> Vec<&'a T> {
    let whole = find(false);
    if whole.is_empty() { find(true) } else { whole }
}

/// The node meant: by its id or its name, whole or a part of it.
///
/// # Errors
///
/// If there is none so, or more than one.
pub fn node(wanted: &str, nodes: &[Node]) -> Result<u32> {
    if let Some(num) = node_id(wanted) {
        return Ok(num);
    }
    match whole_or_part(|part| nodes_named(nodes, wanted, part)).as_slice() {
        [] => bail!(tf("error.no_such_node", &[("node", wanted)])),
        [node] => Ok(node.num),
        many => bail!(tf(
            "error.ambiguous",
            &[("what", wanted), ("which", &candidates(&[], many))]
        )),
    }
}

/// The channel or node meant: a channel by its slot or name, a node by its
/// id or name; a name whole, or a part of it if nothing has it whole.
///
/// # Errors
///
/// If there is none so, or more than one.
pub fn to(wanted: &str, channels: &[Channel], nodes: &[Node]) -> Result<To> {
    // A slot disabled is no channel.
    let channels: Vec<&Channel> = channels.iter().filter(|c| c.role != "DISABLED").collect();
    if let Ok(slot) = wanted.parse::<u32>() {
        return if channels.iter().any(|c| c.index == slot) {
            Ok(To::Channel(slot))
        } else {
            bail!(tf("error.no_such_channel", &[("channel", wanted)]))
        };
    }
    if let Some(num) = node_id(wanted) {
        return Ok(To::Node(num));
    }
    let find = |part: bool| {
        let channels: Vec<&Channel> = channels
            .iter()
            .copied()
            .filter(|c| named(&c.name, wanted, part))
            .collect();
        (channels, nodes_named(nodes, wanted, part))
    };
    let (channels, nodes) = match find(false) {
        (channels, nodes) if channels.is_empty() && nodes.is_empty() => find(true),
        whole => whole,
    };
    match (channels.as_slice(), nodes.as_slice()) {
        ([], []) => bail!(tf("error.nothing_named", &[("what", wanted)])),
        ([channel], []) => Ok(To::Channel(channel.index)),
        ([], [node]) => Ok(To::Node(node.num)),
        (channels, nodes) => bail!(tf(
            "error.ambiguous",
            &[("what", wanted), ("which", &candidates(channels, nodes))]
        )),
    }
}

/// What a name could be, each as it can be written to say it alone.
fn candidates(channels: &[&Channel], nodes: &[&Node]) -> String {
    channels
        .iter()
        .map(|c| format!("{} ({})", c.index, c.name))
        .chain(nodes.iter().map(|n| {
            format!(
                "{} ({})",
                n.id,
                n.long_name
                    .as_deref()
                    .or(n.short_name.as_deref())
                    .unwrap_or("?")
            )
        }))
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn channel(index: u32, name: &str) -> Channel {
        Channel {
            index,
            name: name.into(),
            role: "SECONDARY".into(),
            position_precision: 0,
        }
    }

    fn node(num: u32, short: &str, long: &str) -> Node {
        serde_json::from_value(serde_json::json!({
            "num": num,
            "id": format!("!{num:08x}"),
            "short_name": short,
            "long_name": long,
            "licensed": false,
            "unmessagable": false,
            "via_mqtt": false,
            "favorite": false,
            "ignored": false,
            "muted": false,
        }))
        .unwrap()
    }

    fn radio(id: i64, name: &str) -> Radio {
        serde_json::from_value(serde_json::json!({
            "id": id,
            "name": name,
            "kind": "meshtastic",
            "address": "127.0.0.1",
            "enabled": true,
            "shown": true,
            "badge": {"color": null, "content": {"kind": "initials"}},
            "short_name": null,
            "link": "ready",
            "last_connected": null,
        }))
        .unwrap()
    }

    #[test]
    fn a_radio_is_found_by_its_number_in_the_list_or_its_name() {
        let radios = [
            radio(7, "Usuario = Problema 📟"),
            radio(12, "Solo probando"),
            radio(3, "Probando otra"),
        ];
        assert_eq!(radio_named(&radios, "1").unwrap().id, 7);
        assert_eq!(radio_named(&radios, "2").unwrap().id, 12);
        assert!(radio_named(&radios, "0").is_err());
        assert!(radio_named(&radios, "7").is_err());
        assert_eq!(radio_named(&radios, "usuario").unwrap().id, 7);
        assert_eq!(radio_named(&radios, "solo probando").unwrap().id, 12);
        let both = radio_named(&radios, "probando").unwrap_err().to_string();
        assert!(
            both.contains("2 (Solo probando)") && both.contains("3 (Probando otra)"),
            "{both}"
        );
        assert!(super::radio(&radios, None).is_err());
        assert_eq!(super::radio(&radios[..1], None).unwrap().id, 7);
        assert_eq!(super::radios(&radios, None).unwrap().len(), 3);
    }

    #[test]
    fn a_channel_or_a_node_is_found_by_how_it_is_written() {
        let mut off = channel(3, "Off");
        off.role = "DISABLED".into();
        let channels = [
            channel(0, ""),
            channel(1, "#Galicia"),
            channel(2, "Lab"),
            off,
        ];
        let nodes = [
            node(0x0bad_cafe, "OSCR", "Óscar"),
            node(0x0dec_0de5, "LAB", "Lab tower"),
        ];
        assert_eq!(to("0", &channels, &nodes).unwrap(), To::Channel(0));
        assert!(to("5", &channels, &nodes).is_err());
        assert!(to("3", &channels, &nodes).is_err());
        assert!(to("off", &channels, &nodes).is_err());
        assert_eq!(to("galicia", &channels, &nodes).unwrap(), To::Channel(1));
        assert_eq!(to("#GALICIA", &channels, &nodes).unwrap(), To::Channel(1));
        assert_eq!(
            to("óscar", &channels, &nodes).unwrap(),
            To::Node(0x0bad_cafe)
        );
        assert_eq!(
            to("!0dec0de5", &channels, &nodes).unwrap(),
            To::Node(0x0dec_0de5)
        );
        // A channel and a node both called so: either, said otherwise.
        let both = to("lab", &channels, &nodes).unwrap_err().to_string();
        assert!(
            both.contains("2 (Lab)") && both.contains("!0dec0de5"),
            "{both}"
        );
        assert!(to("nobody", &channels, &nodes).is_err());
        // A part, when nothing has it whole; whole wins over a part.
        assert_eq!(
            to("óscar", &channels, &nodes).unwrap(),
            To::Node(0x0bad_cafe)
        );
        assert_eq!(
            to("tower", &channels, &nodes).unwrap(),
            To::Node(0x0dec_0de5)
        );
        assert_eq!(to("gali", &channels, &nodes).unwrap(), To::Channel(1));
        assert_eq!(super::node("osc", &nodes).unwrap(), 0x0bad_cafe);
        assert!(to("a", &channels, &nodes).is_err());
    }
}
