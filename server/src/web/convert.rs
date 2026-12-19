// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! From what meshctl knows to what the API says. Kept apart from the core's
//! own types so that either can change without the other having to.

use crate::radios::Change;
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use meshctl_api as api;
use meshctl_core::mesh;

pub fn link(state: mesh::LinkState) -> api::LinkState {
    match state {
        mesh::LinkState::Disconnected => api::LinkState::Disconnected,
        mesh::LinkState::Connecting => api::LinkState::Connecting,
        mesh::LinkState::Syncing => api::LinkState::Syncing,
        mesh::LinkState::Ready => api::LinkState::Ready,
    }
}

/// The link meshctl keeps to a radio's MQTT broker, as clients see it.
pub fn mqtt_proxy(proxy: &mesh::MqttProxy) -> api::MqttProxy {
    let (state, error, untrusted) = match &proxy.state {
        mesh::MqttProxyState::Connecting => (api::MqttProxyState::Connecting, None, false),
        mesh::MqttProxyState::Connected => (api::MqttProxyState::Connected, None, false),
        mesh::MqttProxyState::Failed(why) => {
            (api::MqttProxyState::Failed, Some(why.clone()), false)
        }
        mesh::MqttProxyState::Untrusted(why) => {
            (api::MqttProxyState::Failed, Some(why.clone()), true)
        }
    };
    api::MqttProxy {
        broker: proxy.broker.clone(),
        state,
        error,
        untrusted,
    }
}

pub fn clock(clock: mesh::RadioClock) -> api::RadioClock {
    api::RadioClock {
        offset: clock.offset,
        at: i64::from(clock.at),
    }
}

pub fn local(local: &mesh::LocalNode) -> api::LocalNode {
    api::LocalNode {
        num: local.num,
        id: format!("!{:08x}", local.num),
        firmware_version: local.firmware_version.clone(),
        hw_model: local.hw_model.clone(),
        role: local.role.clone(),
        region: local.region.clone(),
        modem_preset: local.modem_preset.clone(),
        hop_limit: local.hop_limit,
    }
}

/// A channel as the API tells it, with how the radio shares its position
/// on it.
pub fn channel(state: &mesh::MeshState, channel: &mesh::Channel) -> api::Channel {
    api::Channel {
        index: channel.index,
        name: channel.name.clone(),
        role: channel.role.clone(),
        position_precision: crate::radios::shared_precision(&state.settings, channel.index)
            .unwrap_or(0),
    }
}

/// A MeshCore route, its hops in hex.
pub fn route(route: &mesh::ContactPath) -> api::NodeRoute {
    api::NodeRoute {
        hash_size: route.hash_size,
        hops: route
            .hops()
            .map(|hop| hop.iter().map(|b| format!("{b:02x}")).collect())
            .collect(),
    }
}

pub fn node(node: &mesh::Node) -> api::Node {
    let user = node.user.as_ref();
    // Near 0, 0 it is likely nowhere: told, but kept off the map.
    let at = node.position.as_ref().map(position);
    let (position, doubtful_position) = match at {
        Some(at) if at.doubtful() => (None, Some(at)),
        at => (at, None),
    };
    api::Node {
        num: node.num,
        id: node.id(),
        long_name: user.map(|u| u.long_name.clone()),
        short_name: user.map(|u| u.short_name.clone()),
        hw_model: user.map(|u| u.hw_model.clone()),
        role: user.map(|u| u.role.clone()),
        public_key: user
            .map(|u| &u.public_key)
            .filter(|key| !key.is_empty())
            .map(|key| BASE64.encode(key)),
        licensed: user.is_some_and(|u| u.licensed),
        unmessagable: user.is_some_and(|u| u.unmessagable),
        position,
        doubtful_position,
        last_heard: node.last_heard,
        snr: node.snr,
        rssi: node.rssi,
        hops_away: node.hops_away,
        advert_hops: node.advert_hops,
        route: node.route.as_ref().map(route),
        via_mqtt: node.via_mqtt,
        favorite: node.favorite,
        ignored: node.ignored,
        muted: node.muted,
        battery_level: node.battery_level,
        voltage: node.voltage,
        channel_utilization: node.channel_utilization,
        on_radio: node.on_radio,
        status: node.status.clone(),
        status_at: node.status_at,
    }
}

/// A change, as the event stream carries it.
pub fn change(change: Change) -> Option<api::events::ServerMessage> {
    use api::events::ServerMessage;
    Some(match change {
        Change::Radios => ServerMessage::Radios,
        Change::Lagged => ServerMessage::Lagged,
        Change::Mesh(radio, mesh::Event::Link(state)) => ServerMessage::Link {
            radio,
            link: link(state),
        },
        Change::Mesh(radio, mesh::Event::Synced) => ServerMessage::Synced { radio },
        Change::Mesh(radio, mesh::Event::MqttProxy(proxy)) => ServerMessage::MqttProxy {
            radio,
            proxy: proxy.as_ref().map(mqtt_proxy),
        },
        Change::Mesh(radio, mesh::Event::Clock(known)) => ServerMessage::Clock {
            radio,
            clock: known.map(clock),
        },
        Change::Waypoint(radio, waypoint) => ServerMessage::Waypoint { radio, waypoint },
        Change::WaypointGone(radio, id) => ServerMessage::WaypointGone { radio, id },
        Change::FenceCrossed {
            radio,
            waypoint,
            crossing,
            asked,
            who,
            icon,
            name,
        } => ServerMessage::FenceCrossed {
            radio,
            waypoint,
            crossing,
            asked,
            who,
            icon,
            name,
        },
        Change::Mesh(radio, mesh::Event::NodeRemoved(node)) => {
            ServerMessage::NodeRemoved { radio, node }
        }
        Change::NodeForgotten(radio, node) => ServerMessage::NodeForgotten { radio, node },
        Change::MessagesForgotten(radio, ids) => ServerMessage::MessagesForgotten { radio, ids },
        Change::ConversationForgotten(radio, peer) => {
            ServerMessage::ConversationForgotten { radio, peer }
        }
        Change::Cleaned(cleaned) => ServerMessage::Cleaned { cleaned },
        Change::Retention(retention) => ServerMessage::Retention { retention },
        Change::MapsReachable(reachable) => ServerMessage::MapsReachable { reachable },
        Change::MapZone(zone) => ServerMessage::MapZone { zone },
        Change::MapZoneGone(id) => ServerMessage::MapZoneGone { id },
        Change::RadioLog(radio, line) => ServerMessage::RadioLog { radio, line },
        Change::ConversationMuted { radio, peer, muted } => {
            ServerMessage::ConversationMuted { radio, peer, muted }
        }
        Change::ConversationRead { radio, peer, up_to } => {
            ServerMessage::ConversationRead { radio, peer, up_to }
        }
        Change::Mesh(radio, mesh::Event::ContactsFull) => ServerMessage::ContactsFull { radio },
        Change::Mesh(radio, mesh::Event::Notice(notice)) => ServerMessage::RadioNotice {
            radio,
            kind: notice.kind,
            message: notice.message,
            level: notice.level,
            reply_id: notice.reply_id,
        },
        Change::Mesh(
            radio,
            mesh::Event::Console {
                from,
                text,
                at,
                command,
            },
        ) => ServerMessage::Console {
            radio,
            node: from,
            text,
            at: i64::from(at),
            command,
        },
        Change::Mesh(radio, mesh::Event::Discovered(found)) => ServerMessage::Discovered {
            radio,
            tag: found.tag,
            node: found.num,
            public_key: BASE64.encode(found.key),
            role: found.role,
            snr_there: found.snr_there,
            snr_back: found.snr_back,
            rssi: i32::from(found.rssi),
        },
        Change::Mesh(radio, mesh::Event::Node(n)) => ServerMessage::Node {
            radio,
            node: node(&n),
        },
        // Clients hear of these once kept, as the ones below.
        Change::Mesh(
            _,
            mesh::Event::Message(_)
            | mesh::Event::Waypoint(_)
            | mesh::Event::Packet(_)
            | mesh::Event::Ack(_)
            | mesh::Event::Flooded { .. }
            | mesh::Event::Traceroute(_)
            | mesh::Event::AdminAnswer { .. }
            | mesh::Event::Reply(_)
            | mesh::Event::Pushed { .. }
            | mesh::Event::Route(_)
            | mesh::Event::RawHeard(_)
            | mesh::Event::Unanswered { .. }
            | mesh::Event::Traced { .. }
            | mesh::Event::Queue(_)
            | mesh::Event::Log(_),
        ) => return None,
        Change::MessageHeard {
            radio,
            id,
            heard,
            repeaters,
            scope,
        } => ServerMessage::MessageHeard {
            radio,
            id,
            heard,
            repeaters,
            scope,
        },
        Change::LoginWaiting {
            radio,
            node,
            wait_ms,
        } => ServerMessage::LoginWaiting {
            radio,
            node,
            wait_ms,
        },
        Change::Message(radio, message) => ServerMessage::Message { radio, message },
        Change::Packet(radio, packet) => ServerMessage::Packet { radio, packet },
        Change::Request(radio, request) => ServerMessage::Request { radio, request },
        Change::TelemetryWatch(radio, node, watch) => {
            ServerMessage::TelemetryWatch { radio, node, watch }
        }
        Change::Preferences(preferences) => ServerMessage::Preferences { preferences },
        Change::Notification(notification) => ServerMessage::Notification { notification },
        Change::MessageStatus {
            radio,
            id,
            status,
            error,
            via_mqtt,
        } => ServerMessage::MessageStatus {
            radio,
            id,
            status,
            error,
            via_mqtt,
        },
    })
}

/// Where a node says it is, as the API tells it.
pub fn position(p: &mesh::Position) -> api::Position {
    api::Position {
        latitude: p.latitude,
        longitude: p.longitude,
        altitude: p.altitude,
        radius: p.radius,
        source: p.source.map(|source| match source {
            mesh::PositionSource::Manual => api::PositionSource::Manual,
            mesh::PositionSource::Internal => api::PositionSource::Internal,
            mesh::PositionSource::External => api::PositionSource::External,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn placed(latitude: f64, longitude: f64) -> mesh::Node {
        mesh::Node {
            num: 0x0432_c720,
            user: None,
            position: Some(mesh::Position {
                latitude,
                longitude,
                altitude: None,
                radius: Some(730),
                source: None,
            }),
            last_heard: None,
            snr: None,
            rssi: None,
            hops_away: None,
            advert_hops: None,
            route: None,
            via_mqtt: false,
            favorite: false,
            ignored: false,
            muted: false,
            battery_level: None,
            voltage: None,
            channel_utilization: None,
            on_radio: None,
            status: None,
            status_at: None,
        }
    }

    #[test]
    fn a_position_near_nowhere_is_kept_apart() {
        // 0, 0 rounded to 15 bits, as a node with no fix shares it.
        let nowhere = node(&placed(0.006_553_6, 0.006_553_6));
        assert_eq!(nowhere.position, None);
        assert_eq!(
            nowhere.doubtful_position.map(|p| p.latitude),
            Some(0.006_553_6)
        );
        let here = node(&placed(43.362_3, -8.411_5));
        assert_eq!(here.position.map(|p| p.latitude), Some(43.362_3));
        assert_eq!(here.doubtful_position, None);
    }
}
