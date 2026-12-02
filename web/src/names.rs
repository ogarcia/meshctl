// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! The radio's codes as people read them, in the interface's language, with
//! the code itself after, so that there is no doubt which it is: "Unión
//! Europea 868 MHz (EU_868)". A code not known here is shown as it is.
//!
//! # Translating
//!
//! These names are not in `locales/`: each table here holds them beside
//! their code, a column for each language, `(code, Spanish, English)`, as the
//! protobufs' lists are long and change with them, and reading a code beside
//! its words is what keeps them right. A new language is a new column in
//! every table of this file, and a new arm in [`named`] and [`role_name`],
//! which read them; the compiler points at those two, as a match on
//! [`Locale`] without the new language does not build. The settings' words
//! are kept apart, in `fields.rs`: there the Spanish has a table of its own,
//! English being the protobufs' own words, and a new language would need
//! one like it; its choices, and some steps in `sections.rs`, have a column
//! for each language, as here.

use crate::i18n::Locale;

/// A region's name, in Spanish and in English, by its code.
const REGIONS: &[(&str, &str, &str)] = &[
    ("UNSET", "Sin definir", "Unset"),
    ("US", "Estados Unidos", "United States"),
    ("EU_433", "Unión Europea 433 MHz", "European Union 433 MHz"),
    ("EU_868", "Unión Europea 868 MHz", "European Union 868 MHz"),
    ("CN", "China", "China"),
    ("JP", "Japón", "Japan"),
    (
        "ANZ",
        "Australia y Nueva Zelanda",
        "Australia and New Zealand",
    ),
    ("KR", "Corea", "Korea"),
    ("TW", "Taiwán", "Taiwan"),
    ("RU", "Rusia", "Russia"),
    ("IN", "India", "India"),
    ("NZ_865", "Nueva Zelanda 865 MHz", "New Zealand 865 MHz"),
    ("TH", "Tailandia", "Thailand"),
    ("LORA_24", "2,4 GHz en todo el mundo", "2.4 GHz worldwide"),
    ("UA_433", "Ucrania 433 MHz", "Ukraine 433 MHz"),
    ("UA_868", "Ucrania 868 MHz", "Ukraine 868 MHz"),
    ("MY_433", "Malasia 433 MHz", "Malaysia 433 MHz"),
    ("MY_919", "Malasia 919 MHz", "Malaysia 919 MHz"),
    ("SG_923", "Singapur 923 MHz", "Singapore 923 MHz"),
    ("PH_433", "Filipinas 433 MHz", "Philippines 433 MHz"),
    ("PH_868", "Filipinas 868 MHz", "Philippines 868 MHz"),
    ("PH_915", "Filipinas 915 MHz", "Philippines 915 MHz"),
    (
        "ANZ_433",
        "Australia y Nueva Zelanda 433 MHz",
        "Australia and New Zealand 433 MHz",
    ),
    ("KZ_433", "Kazajistán 433 MHz", "Kazakhstan 433 MHz"),
    ("KZ_863", "Kazajistán 863 MHz", "Kazakhstan 863 MHz"),
    ("NP_865", "Nepal 865 MHz", "Nepal 865 MHz"),
    ("BR_902", "Brasil 902 MHz", "Brazil 902 MHz"),
    (
        "ITU1_2M",
        "UIT Región 1, 2 m (radioaficionados)",
        "ITU Region 1, 2 m (amateur)",
    ),
    (
        "ITU2_2M",
        "UIT Región 2, 2 m (radioaficionados)",
        "ITU Region 2, 2 m (amateur)",
    ),
    (
        "ITU3_2M",
        "UIT Región 3, 2 m (radioaficionados)",
        "ITU Region 3, 2 m (amateur)",
    ),
    (
        "EU_866",
        "Unión Europea 866 MHz (Lite)",
        "European Union 866 MHz (Lite)",
    ),
    ("EU_874", "Unión Europea 874 MHz", "European Union 874 MHz"),
    ("EU_917", "Unión Europea 917 MHz", "European Union 917 MHz"),
    (
        "EU_N_868",
        "Unión Europea 868 MHz, estrecha",
        "European Union 868 MHz, narrow",
    ),
    (
        "ITU1_70CM",
        "UIT Región 1, 70 cm (radioaficionados)",
        "ITU Region 1, 70 cm (amateur)",
    ),
    (
        "ITU2_70CM",
        "UIT Región 2, 70 cm (radioaficionados)",
        "ITU Region 2, 70 cm (amateur)",
    ),
    (
        "ITU3_70CM",
        "UIT Región 3, 70 cm (radioaficionados)",
        "ITU Region 3, 70 cm (amateur)",
    ),
    (
        "ITU2_125CM",
        "UIT Región 2, 1,25 m (radioaficionados)",
        "ITU Region 2, 1.25 m (amateur)",
    ),
];

/// A role's name, in Spanish and in English, by its code.
const ROLES: &[(&str, &str, &str)] = &[
    ("CLIENT", "Cliente", "Client"),
    ("CLIENT_MUTE", "Cliente silencioso", "Client, muted"),
    ("CLIENT_HIDDEN", "Cliente oculto", "Client, hidden"),
    ("CLIENT_BASE", "Cliente base", "Client base"),
    ("ROUTER", "Router", "Router"),
    ("ROUTER_LATE", "Router tardío", "Router, late"),
    ("ROUTER_CLIENT", "Router y cliente", "Router and client"),
    ("REPEATER", "Repetidor", "Repeater"),
    ("TRACKER", "Rastreador", "Tracker"),
    ("SENSOR", "Sensor", "Sensor"),
    ("TAK", "TAK", "TAK"),
    ("TAK_TRACKER", "Rastreador TAK", "TAK tracker"),
    ("LOST_AND_FOUND", "Objetos perdidos", "Lost and found"),
    // MeshCore's kinds of node, beside the repeaters and sensors both have.
    ("CHAT", "Compañero", "Companion"),
    ("ROOM", "Sala", "Room"),
];

/// Why a packet could not be delivered, as a routing packet says, by the
/// names the protobufs give the reasons.
const ROUTING_ERRORS: &[(&str, &str, &str)] = &[
    ("NO_ROUTE", "Sin ruta al destino", "No route to it"),
    ("GOT_NAK", "Rechazado al pasarlo", "Refused on the way"),
    ("TIMEOUT", "Se acabó el tiempo", "Timed out"),
    (
        "NO_INTERFACE",
        "Sin interfaz por la que enviarlo",
        "No interface to send it on",
    ),
    (
        "MAX_RETRANSMIT",
        "Nadie lo confirmó tras reintentarlo",
        "Nobody confirmed it after retrying",
    ),
    ("NO_CHANNEL", "Sin ese canal", "No such channel"),
    ("TOO_LARGE", "Demasiado grande", "Too large"),
    (
        "NO_RESPONSE",
        "Llegó, pero no hay quien responda",
        "It got there, but nothing answers it",
    ),
    (
        "DUTY_CYCLE_LIMIT",
        "Límite de ciclo de trabajo",
        "Duty cycle limit",
    ),
    ("BAD_REQUEST", "Petición no válida", "Bad request"),
    ("NOT_AUTHORIZED", "No autorizado", "Not authorized"),
    (
        "PKI_FAILED",
        "No se pudo cifrar con su clave",
        "Could not encrypt with its key",
    ),
    (
        "PKI_UNKNOWN_PUBKEY",
        "No tiene la clave pública de quien lo envió",
        "It lacks the sender's public key",
    ),
    (
        "ADMIN_BAD_SESSION_KEY",
        "Clave de sesión de administración caducada",
        "Admin session key expired",
    ),
    (
        "ADMIN_PUBLIC_KEY_UNAUTHORIZED",
        "Esa clave no puede administrarlo",
        "That key may not administer it",
    ),
    (
        "RATE_LIMIT_EXCEEDED",
        "Demasiados seguidos",
        "Rate limit exceeded",
    ),
    // meshctl's own, for one that waited its turn and could not go.
    (
        "NOT_CONNECTED",
        "Sin conexión con la radio",
        "Not connected to the radio",
    ),
    (
        "NOT_SENT",
        "meshctl se detuvo antes de enviarlo",
        "meshctl stopped before sending it",
    ),
    ("REFUSED", "La radio no lo aceptó", "The radio refused it"),
    (
        "TX_QUEUE_FULL",
        "La cola de envío de la radio seguía llena",
        "The radio's send queue stayed full",
    ),
    (
        "PKI_SEND_FAIL_PUBLIC_KEY",
        "Sin la clave pública del destino",
        "No public key for it",
    ),
];

/// What a Store & Forward packet is, by the names the protobufs give its
/// kinds: what its server, or a client of it, says or asks.
const STORE_FORWARD: &[(&str, &str, &str)] = &[
    ("ROUTER_ERROR", "Error del servidor", "Server error"),
    (
        "ROUTER_HEARTBEAT",
        "Latido del servidor",
        "Server heartbeat",
    ),
    ("ROUTER_PING", "Ping del servidor", "Server ping"),
    (
        "ROUTER_PONG",
        "El servidor responde al ping",
        "The server answers a ping",
    ),
    ("ROUTER_BUSY", "Servidor ocupado", "Server busy"),
    (
        "ROUTER_HISTORY",
        "El servidor envía el historial",
        "The server sends its history",
    ),
    (
        "ROUTER_STATS",
        "Estadísticas del servidor",
        "Server statistics",
    ),
    (
        "ROUTER_TEXT_DIRECT",
        "Mensaje directo guardado",
        "A direct message kept",
    ),
    (
        "ROUTER_TEXT_BROADCAST",
        "Mensaje de canal guardado",
        "A channel message kept",
    ),
    ("CLIENT_ERROR", "Error del cliente", "Client error"),
    (
        "CLIENT_HISTORY",
        "Un cliente pide el historial",
        "A client asks for the history",
    ),
    (
        "CLIENT_STATS",
        "Un cliente pide las estadísticas",
        "A client asks for statistics",
    ),
    ("CLIENT_PING", "Ping de un cliente", "A client's ping"),
    (
        "CLIENT_PONG",
        "Un cliente responde al ping",
        "A client answers a ping",
    ),
    (
        "CLIENT_ABORT",
        "Un cliente lo cancela",
        "A client calls it off",
    ),
];

/// What a Store & Forward packet is, in words, with the protobufs' name of
/// it; the name alone when it has no words.
pub fn store_forward(locale: Locale, code: &str) -> String {
    named(STORE_FORWARD, STORE_FORWARD_GL, locale, code)
}

/// Why a packet could not be delivered, in words, with the protobufs' name
/// of it; the name alone when it has no words.
pub fn routing_error(locale: Locale, code: &str) -> String {
    named(ROUTING_ERRORS, ROUTING_ERRORS_GL, locale, code)
}

/// The configuration's sections and the modules, by their names in the
/// protobufs.
const SECTIONS: &[(&str, &str, &str)] = &[
    ("device", "Dispositivo", "Device"),
    ("security", "Seguridad", "Security"),
    ("actions", "Acciones", "Actions"),
    ("nodes", "Nodos", "Nodes"),
    ("position", "Posición", "Position"),
    ("power", "Energía", "Power"),
    ("network", "Red", "Network"),
    ("display", "Pantalla", "Display"),
    ("bluetooth", "Bluetooth", "Bluetooth"),
    ("ambient_lighting", "Luz ambiental", "Ambient lighting"),
    ("audio", "Audio", "Audio"),
    ("canned_message", "Mensajes predefinidos", "Canned messages"),
    (
        "detection_sensor",
        "Sensor de detección",
        "Detection sensor",
    ),
    (
        "external_notification",
        "Avisos externos",
        "External notification",
    ),
    ("mesh_beacon", "Baliza de la malla", "Mesh beacon"),
    ("mqtt", "MQTT", "MQTT"),
    ("neighbor_info", "Vecinos", "Neighbour info"),
    ("paxcounter", "Contador de personas", "People counter"),
    ("range_test", "Prueba de alcance", "Range test"),
    ("remote_hardware", "Hardware remoto", "Remote hardware"),
    ("serial", "Puerto serie", "Serial"),
    ("store_forward", "Guardar y reenviar", "Store and forward"),
    ("tak", "TAK", "TAK"),
    ("telemetry", "Telemetría", "Telemetry"),
    (
        "traffic_management",
        "Gestión del tráfico",
        "Traffic management",
    ),
];

/// A section's name in the interface's language: one not known here, as the
/// protobufs name it, in words.
pub fn section(locale: Locale, name: &str) -> String {
    said(SECTIONS, SECTIONS_GL, locale, name)
        .map_or_else(|| crate::sections::words(name), str::to_owned)
}

/// A code's words from a table, in a language: Galician's from a table of
/// its own, English's where it has none. None for a code not there.
fn said(
    table: &[(&str, &'static str, &'static str)],
    galician: &[(&str, &'static str)],
    locale: Locale,
    code: &str,
) -> Option<&'static str> {
    let (_, es, en) = table.iter().find(|(known, _, _)| *known == code)?;
    Some(match locale {
        Locale::es => es,
        Locale::en => en,
        Locale::gl => galician
            .iter()
            .find(|(known, _)| *known == code)
            .map_or(en, |(_, gl)| gl),
    })
}

/// A code from a table as read in a language, with the code after it.
fn named(
    table: &[(&str, &'static str, &'static str)],
    galician: &[(&str, &'static str)],
    locale: Locale,
    code: &str,
) -> String {
    said(table, galician, locale, code)
        .map_or_else(|| code.to_owned(), |name| format!("{name} ({code})"))
}

pub fn region(locale: Locale, code: &str) -> String {
    named(REGIONS, REGIONS_GL, locale, code)
}

pub fn role(locale: Locale, code: &str) -> String {
    named(ROLES, ROLES_GL, locale, code)
}

/// A role by its name alone, without the code; the code itself when it has
/// none.
pub fn role_name(locale: Locale, code: &str) -> String {
    said(ROLES, ROLES_GL, locale, code).map_or_else(|| code.to_owned(), str::to_owned)
}

/// A modem preset by the name it goes by everywhere, in no language of its
/// own, the one the firmware gives an unnamed channel: LongFast. The code
/// after it only where the name does not say it: LongMod (LONG_MODERATE).
pub fn preset(_: Locale, code: &str) -> String {
    let name = crate::chat::preset_name(code);
    if name.to_lowercase() == code.replace('_', "").to_lowercase() {
        name
    } else {
        format!("{name} ({code})")
    }
}

/// Codes in the order they come, the most used first, but for one apart,
/// as the unset region: first while it is the one chosen, to leave it for
/// any other the soonest; last otherwise, out of the way.
pub fn placed(mut codes: Vec<String>, apart: &str, chosen: &str) -> Vec<String> {
    if let Some(at) = codes.iter().position(|code| code == apart) {
        let code = codes.remove(at);
        if chosen == apart {
            codes.insert(0, code);
        } else {
            codes.push(code);
        }
    }
    codes
}

// In Galician, by their codes: a first draft, for those who speak it to
// put right.

const REGIONS_GL: &[(&str, &str)] = &[
    ("UNSET", "Sen definir"),
    ("US", "Estados Unidos"),
    ("EU_433", "Unión Europea 433 MHz"),
    ("EU_868", "Unión Europea 868 MHz"),
    ("CN", "China"),
    ("JP", "Xapón"),
    ("ANZ", "Australia e Nova Zelandia"),
    ("KR", "Corea"),
    ("TW", "Taiwán"),
    ("RU", "Rusia"),
    ("IN", "India"),
    ("NZ_865", "Nova Zelandia 865 MHz"),
    ("TH", "Tailandia"),
    ("LORA_24", "2,4 GHz en todo o mundo"),
    ("UA_433", "Ucraína 433 MHz"),
    ("UA_868", "Ucraína 868 MHz"),
    ("MY_433", "Malaisia 433 MHz"),
    ("MY_919", "Malaisia 919 MHz"),
    ("SG_923", "Singapur 923 MHz"),
    ("PH_433", "Filipinas 433 MHz"),
    ("PH_868", "Filipinas 868 MHz"),
    ("PH_915", "Filipinas 915 MHz"),
    ("ANZ_433", "Australia e Nova Zelandia 433 MHz"),
    ("KZ_433", "Casaquistán 433 MHz"),
    ("KZ_863", "Casaquistán 863 MHz"),
    ("NP_865", "Nepal 865 MHz"),
    ("BR_902", "Brasil 902 MHz"),
    ("ITU1_2M", "UIT Rexión 1, 2 m (radioafeccionados)"),
    ("ITU2_2M", "UIT Rexión 2, 2 m (radioafeccionados)"),
    ("ITU3_2M", "UIT Rexión 3, 2 m (radioafeccionados)"),
    ("EU_866", "Unión Europea 866 MHz (Lite)"),
    ("EU_874", "Unión Europea 874 MHz"),
    ("EU_917", "Unión Europea 917 MHz"),
    ("EU_N_868", "Unión Europea 868 MHz, estreita"),
    ("ITU1_70CM", "UIT Rexión 1, 70 cm (radioafeccionados)"),
    ("ITU2_70CM", "UIT Rexión 2, 70 cm (radioafeccionados)"),
    ("ITU3_70CM", "UIT Rexión 3, 70 cm (radioafeccionados)"),
    ("ITU2_125CM", "UIT Rexión 2, 1,25 m (radioafeccionados)"),
];

const ROLES_GL: &[(&str, &str)] = &[
    ("CLIENT", "Cliente"),
    ("CLIENT_MUTE", "Cliente silencioso"),
    ("CLIENT_HIDDEN", "Cliente oculto"),
    ("CLIENT_BASE", "Cliente base"),
    ("ROUTER", "Router"),
    ("ROUTER_LATE", "Router tardío"),
    ("ROUTER_CLIENT", "Router e cliente"),
    ("REPEATER", "Repetidor"),
    ("TRACKER", "Rastrexador"),
    ("SENSOR", "Sensor"),
    ("TAK", "TAK"),
    ("TAK_TRACKER", "Rastrexador TAK"),
    ("LOST_AND_FOUND", "Obxectos perdidos"),
    ("CHAT", "Compañeiro"),
    ("ROOM", "Sala"),
];

const ROUTING_ERRORS_GL: &[(&str, &str)] = &[
    ("NO_ROUTE", "Sen ruta ao destino"),
    ("GOT_NAK", "Rexeitado ao pasalo"),
    ("TIMEOUT", "Esgotouse o tempo"),
    ("NO_INTERFACE", "Sen interface pola que envialo"),
    ("MAX_RETRANSMIT", "Ninguén o confirmou tras reintentalo"),
    ("NO_CHANNEL", "Sen esa canle"),
    ("TOO_LARGE", "Demasiado grande"),
    ("NO_RESPONSE", "Chegou, pero non hai quen responda"),
    ("DUTY_CYCLE_LIMIT", "Límite de ciclo de traballo"),
    ("BAD_REQUEST", "Petición non válida"),
    ("NOT_AUTHORIZED", "Non autorizado"),
    ("PKI_FAILED", "Non se puido cifrar coa súa chave"),
    (
        "PKI_UNKNOWN_PUBKEY",
        "Non ten a chave pública de quen o enviou",
    ),
    (
        "ADMIN_BAD_SESSION_KEY",
        "Chave de sesión de administración caducada",
    ),
    (
        "ADMIN_PUBLIC_KEY_UNAUTHORIZED",
        "Esa chave non pode administralo",
    ),
    ("RATE_LIMIT_EXCEEDED", "Demasiados seguidos"),
    ("NOT_CONNECTED", "Sen conexión coa radio"),
    ("NOT_SENT", "meshctl detívose antes de envialo"),
    ("REFUSED", "A radio non o aceptou"),
    ("TX_QUEUE_FULL", "A cola de envío da radio seguía chea"),
    ("PKI_SEND_FAIL_PUBLIC_KEY", "Sen a chave pública do destino"),
];

const STORE_FORWARD_GL: &[(&str, &str)] = &[
    ("ROUTER_ERROR", "Erro do servidor"),
    ("ROUTER_HEARTBEAT", "Latexo do servidor"),
    ("ROUTER_PING", "Ping do servidor"),
    ("ROUTER_PONG", "O servidor responde ao ping"),
    ("ROUTER_BUSY", "Servidor ocupado"),
    ("ROUTER_HISTORY", "O servidor envía o historial"),
    ("ROUTER_STATS", "Estatísticas do servidor"),
    ("ROUTER_TEXT_DIRECT", "Mensaxe directa gardada"),
    ("ROUTER_TEXT_BROADCAST", "Mensaxe de canle gardada"),
    ("CLIENT_ERROR", "Erro do cliente"),
    ("CLIENT_HISTORY", "Un cliente pide o historial"),
    ("CLIENT_STATS", "Un cliente pide as estatísticas"),
    ("CLIENT_PING", "Ping dun cliente"),
    ("CLIENT_PONG", "Un cliente responde ao ping"),
    ("CLIENT_ABORT", "Un cliente cancélao"),
];

const SECTIONS_GL: &[(&str, &str)] = &[
    ("device", "Dispositivo"),
    ("security", "Seguridade"),
    ("actions", "Accións"),
    ("nodes", "Nodos"),
    ("position", "Posición"),
    ("power", "Enerxía"),
    ("network", "Rede"),
    ("display", "Pantalla"),
    ("bluetooth", "Bluetooth"),
    ("ambient_lighting", "Luz ambiental"),
    ("audio", "Audio"),
    ("canned_message", "Mensaxes predefinidas"),
    ("detection_sensor", "Sensor de detección"),
    ("external_notification", "Avisos externos"),
    ("mesh_beacon", "Baliza da malla"),
    ("mqtt", "MQTT"),
    ("neighbor_info", "Veciños"),
    ("paxcounter", "Contador de persoas"),
    ("range_test", "Proba de alcance"),
    ("remote_hardware", "Hardware remoto"),
    ("serial", "Porto serie"),
    ("store_forward", "Gardar e reenviar"),
    ("tak", "TAK"),
    ("telemetry", "Telemetría"),
    ("traffic_management", "Xestión do tráfico"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_name_has_its_galician() {
        for (table, galician) in [
            (REGIONS, REGIONS_GL),
            (ROLES, ROLES_GL),
            (ROUTING_ERRORS, ROUTING_ERRORS_GL),
            (STORE_FORWARD, STORE_FORWARD_GL),
            (SECTIONS, SECTIONS_GL),
        ] {
            let codes: Vec<_> = table.iter().map(|(code, _, _)| *code).collect();
            let translated: Vec<_> = galician.iter().map(|(code, _)| *code).collect();
            assert_eq!(codes, translated);
        }
        assert_eq!(role(Locale::gl, "ROOM"), "Sala (ROOM)");
    }

    #[test]
    fn a_region_reads_with_its_code() {
        assert_eq!(
            region(Locale::es, "EU_868"),
            "Unión Europea 868 MHz (EU_868)"
        );
        assert_eq!(region(Locale::en, "US"), "United States (US)");
        assert_eq!(region(Locale::es, "MARS_1"), "MARS_1");
        assert_eq!(
            role(Locale::es, "CLIENT_MUTE"),
            "Cliente silencioso (CLIENT_MUTE)"
        );
        assert_eq!(preset(Locale::es, "LONG_FAST"), "LongFast");
        assert_eq!(
            preset(Locale::en, "LONG_MODERATE"),
            "LongMod (LONG_MODERATE)"
        );
    }

    #[test]
    fn regions_keep_their_order_unset_first_only_if_chosen() {
        let codes = ["UNSET", "US", "EU_433", "EU_868"]
            .map(str::to_owned)
            .to_vec();
        assert_eq!(
            placed(codes.clone(), "UNSET", "UNSET"),
            ["UNSET", "US", "EU_433", "EU_868"]
        );
        assert_eq!(
            placed(codes, "UNSET", "EU_868"),
            ["US", "EU_433", "EU_868", "UNSET"]
        );
    }
}
