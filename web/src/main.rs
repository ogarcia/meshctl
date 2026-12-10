// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

include!(concat!(env!("OUT_DIR"), "/i18n/mod.rs"));

mod about;
mod access_list;
mod admin_keys;
mod app;
mod auto_replies;
mod backups;
mod badge;
mod channel_settings;
mod charts;
mod chat;
mod clipboard;
mod daemon;
mod emoji;
mod empty;
mod fields;
mod language;
mod link;
mod link_preview;
mod links;
mod map;
mod map_settings;
mod map_zones;
mod mesh;
mod meshcore_channels;
mod meshcore_regions;
mod meshcore_settings;
mod meshcore_wifi;
mod names;
mod node;
mod node_actions;
mod node_admin;
mod node_regions;
mod notifications;
mod notify;
mod offline;
mod packet_detail;
mod packets;
mod phone;
mod plugged;
mod position;
mod preferences;
mod qr;
mod radio_log;
mod radio_notices;
mod radios;
mod remote_nodes;
mod rooms;
mod route_edit;
mod save;
mod search;
mod sections;
mod settings;
mod shared;
mod sortable;
mod stepper;
mod storage;
mod sweep;
mod targets;
mod traces;
mod tracks;
mod waypoints;
mod welcome;

fn main() {
    console_error_panic_hook::set_once();
    leptos::mount::mount_to_body(app::App);
}
