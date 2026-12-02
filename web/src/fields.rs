// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! The settings of the device's sections and of the modules, in Spanish
//! and in Galician: what the protobufs say of each, label and description,
//! put faithfully. In English, and for any field not here, the protobufs'
//! own words.

use crate::i18n::Locale;

/// By `section.field`: the label, and the description (empty for none).
const ES: &[(&str, &str, &str)] = &[
    // Device.
    (
        "config.device.button_gpio",
        "GPIO del botón",
        "Pin GPIO del botón de usuario; se puede reasignar en placas con varios botones.",
    ),
    (
        "config.device.buzzer_gpio",
        "GPIO del zumbador",
        "Pin GPIO del zumbador PWM.",
    ),
    (
        "config.device.rebroadcast_mode",
        "Modo de retransmisión",
        "",
    ),
    (
        "config.device.node_info_broadcast_secs",
        "Intervalo de información del nodo",
        "Cada cuánto se envía la información del nodo. Por defecto 3 horas, como mínimo 1 hora.",
    ),
    (
        "config.device.double_tap_as_button_press",
        "Doble toque como botón",
        "Trata un doble toque en los acelerómetros compatibles como una pulsación del botón de usuario.",
    ),
    (
        "config.device.disable_triple_click",
        "Desactivar el triple clic",
        "Desactiva el atajo de pulsar tres veces el botón de usuario.",
    ),
    (
        "config.device.tzdef",
        "Zona horaria",
        "Definición de zona horaria POSIX.",
    ),
    (
        "config.device.led_heartbeat_disabled",
        "Desactivar el latido del LED",
        "Apaga el LED que parpadea en el dispositivo. En la mayoría es uno de hasta 4 LED; los del cargador y el GPS no se pueden controlar.",
    ),
    ("config.device.buzzer_mode", "Modo del zumbador", ""),
    // Position.
    (
        "config.position.position_broadcast_secs",
        "Intervalo de emisión",
        "El tiempo máximo que pasa un nodo sin emitir su posición.",
    ),
    (
        "config.position.position_broadcast_smart_enabled",
        "Posición inteligente",
        "",
    ),
    (
        "config.position.fixed_position",
        "Posición fija",
        "La última latitud, longitud y altitud conocidas se emiten por la malla en cada intervalo de posición, en lugar de una lectura del GPS en vivo.",
    ),
    (
        "config.position.gps_update_interval",
        "Intervalo de actualización",
        "Cada cuánto se intenta obtener una posición del GPS.",
    ),
    (
        "config.position.position_flags",
        "Campos de posición",
        "Campos opcionales que incluir al montar los mensajes de posición.",
    ),
    (
        "config.position.rx_gpio",
        "GPIO de recepción del GPS",
        "Pin GPIO para RX del GPS.",
    ),
    (
        "config.position.tx_gpio",
        "GPIO de transmisión del GPS",
        "Pin GPIO para TX del GPS.",
    ),
    (
        "config.position.broadcast_smart_minimum_distance",
        "Distancia mínima",
        "El cambio mínimo de distancia antes de considerar una emisión inteligente de la posición.",
    ),
    (
        "config.position.broadcast_smart_minimum_interval_secs",
        "Intervalo mínimo",
        "El intervalo más corto entre actualizaciones de posición una vez alcanzada la distancia mínima.",
    ),
    (
        "config.position.gps_en_gpio",
        "GPIO de activación del GPS",
        "Pin GPIO para activar el GPS.",
    ),
    ("config.position.gps_mode", "Modo del GPS", ""),
    // Power.
    (
        "config.power.is_power_saving",
        "Ahorro de energía",
        "Lo duerme todo cuanto puede; con los roles Rastreador y Sensor incluye también la radio LoRa. No lo uses si quieres usar el dispositivo con las apps del móvil o si el dispositivo no tiene botón de usuario.",
    ),
    (
        "config.power.on_battery_shutdown_after_secs",
        "Apagar al perder la alimentación",
        "Cuánto tarda el dispositivo en apagarse tras quitarle la alimentación externa. Cero para desactivarlo; los valores por debajo de 30 segundos se suben a 30.",
    ),
    (
        "config.power.adc_multiplier_override",
        "Corrección del ADC",
        "",
    ),
    (
        "config.power.wait_bluetooth_secs",
        "Espera del Bluetooth",
        "Cuánto se espera antes de apagar el Bluetooth cuando no hay nada conectado. Solo ESP32.",
    ),
    (
        "config.power.sds_secs",
        "Sueño profundo",
        "Si el sueño ligero se alarga, baja a sueño profundo durante este tiempo o hasta pulsar el botón. Solo ESP32.",
    ),
    (
        "config.power.ls_secs",
        "Sueño ligero",
        "Cuánto dura el sueño ligero: la CPU parada, el LoRa y el GPS encendidos y el Bluetooth apagado. Solo ESP32.",
    ),
    (
        "config.power.min_wake_secs",
        "Tiempo mínimo despierto",
        "Al recibir un paquete en sueño ligero, cuánto sigue despierto, sin Bluetooth, antes de volver a dormir. Solo ESP32.",
    ),
    (
        "config.power.device_battery_ina_address",
        "Dirección del INA de la batería",
        "Dirección I2C del sensor INA_2XX con el que se lee el voltaje de la batería.",
    ),
    ("config.power.powermon_enables", "Monitor de energía", ""),
    // Network.
    (
        "config.network.wifi_enabled",
        "Wi-Fi activado",
        "Activar el wifi desactiva la conexión Bluetooth con la app.",
    ),
    (
        "config.network.wifi_ssid",
        "SSID",
        "Nombre de la red wifi a la que conectarse.",
    ),
    (
        "config.network.wifi_psk",
        "Contraseña",
        "Contraseña de la red wifi.",
    ),
    (
        "config.network.ntp_server",
        "Servidor NTP",
        "Dirección del servidor NTP. Por defecto meshtastic.pool.ntp.org.",
    ),
    (
        "config.network.eth_enabled",
        "Ethernet activado",
        "En las placas ESP32, activar Ethernet desactiva la conexión Bluetooth con la app.",
    ),
    ("config.network.address_mode", "Modo de dirección", ""),
    ("config.network.ipv4_config.ip", "IP", ""),
    ("config.network.ipv4_config.gateway", "Puerta de enlace", ""),
    ("config.network.ipv4_config.subnet", "Subred", ""),
    ("config.network.ipv4_config.dns", "DNS", ""),
    ("config.network.rsyslog_server", "Servidor rsyslog", ""),
    (
        "config.network.enabled_protocols",
        "Protocolos activados",
        "Emitir paquetes por UDP en la red local.",
    ),
    ("config.network.ipv6_enabled", "IPv6 activado", ""),
    // Display.
    (
        "config.display.screen_on_secs",
        "Pantalla encendida durante",
        "Cuánto sigue encendida la pantalla tras pulsar el botón de usuario o recibir mensajes.",
    ),
    (
        "config.display.auto_screen_carousel_secs",
        "Intervalo del carrusel",
        "Pasa sola a la siguiente página de la pantalla, como un carrusel, con este intervalo.",
    ),
    (
        "config.display.flip_screen",
        "Girar la pantalla",
        "Gira la pantalla en vertical.",
    ),
    (
        "config.display.units",
        "Unidades",
        "Unidades que se muestran en la pantalla del dispositivo.",
    ),
    (
        "config.display.oled",
        "Tipo de OLED",
        "Sustituye la detección automática de la pantalla OLED.",
    ),
    (
        "config.display.displaymode",
        "Modo de pantalla",
        "Sustituye la disposición de pantalla por defecto.",
    ),
    (
        "config.display.heading_bold",
        "Encabezado en negrita",
        "Pone en negrita el texto del encabezado de la pantalla.",
    ),
    (
        "config.display.wake_on_tap_or_motion",
        "Despertar la pantalla con un toque o movimiento",
        "Requiere que el dispositivo tenga acelerómetro.",
    ),
    (
        "config.display.compass_orientation",
        "Orientación de la brújula",
        "Indica cómo girar o invertir la salida de la brújula para que se muestre bien.",
    ),
    (
        "config.display.use_12h_clock",
        "Reloj de 12 horas",
        "Pone el reloj de la pantalla en formato de 12 horas.",
    ),
    (
        "config.display.use_long_node_name",
        "Nombre largo del nodo",
        "Muestra en la pantalla los nombres completos de los nodos en lugar de los cortos.",
    ),
    (
        "config.display.enable_message_bubbles",
        "Burbujas de mensajes",
        "Dibuja los mensajes en la pantalla como burbujas.",
    ),
    (
        "config.display.bearings_view_radar",
        "Vista de radar",
        "Muestra los nodos cercanos en un minimapa de radar en lugar de la lista de rumbos y distancias.",
    ),
    (
        "config.display.radar_favorites_only",
        "Radar solo con favoritos",
        "Limita el minimapa de radar a los nodos favoritos.",
    ),
    // Bluetooth.
    (
        "config.bluetooth.enabled",
        "Bluetooth activado",
        "Activa el Bluetooth en el dispositivo.",
    ),
    (
        "config.bluetooth.mode",
        "Modo de emparejamiento",
        "Forma de emparejar por Bluetooth.",
    ),
    (
        "config.bluetooth.fixed_pin",
        "PIN fijo",
        "PIN fijo para emparejar por Bluetooth. Se usa cuando el modo de emparejamiento es PIN fijo.",
    ),
    // Ambient lighting.
    (
        "module.ambient_lighting.led_state",
        "Estado del LED",
        "El estado del LED (encendido o apagado).",
    ),
    (
        "module.ambient_lighting.current",
        "Corriente",
        "Corriente con la que se alimenta la salida del LED.",
    ),
    (
        "module.ambient_lighting.red",
        "Rojo",
        "El nivel de rojo del LED de luz ambiental.",
    ),
    (
        "module.ambient_lighting.green",
        "Verde",
        "El nivel de verde del LED de luz ambiental.",
    ),
    (
        "module.ambient_lighting.blue",
        "Azul",
        "El nivel de azul del LED de luz ambiental.",
    ),
    // Audio.
    (
        "module.audio.codec2_enabled",
        "Codec2 activado",
        "Activa la codificación y decodificación de audio Codec2 para comunicarse por voz a través de la malla.",
    ),
    (
        "module.audio.ptt_pin",
        "Pin PTT",
        "Número de pin GPIO del pulsar para hablar. 0 usa el GPIO 39.",
    ),
    (
        "module.audio.bitrate",
        "Tasa de bits",
        "La tasa de bits de Codec2. La frecuencia de muestreo es siempre 8 kHz. Las tasas más bajas usan menos ancho de banda, pero reducen la calidad del audio.",
    ),
    ("module.audio.i2s_ws", "Pin de selección de palabra I2S", ""),
    ("module.audio.i2s_sd", "Pin de entrada de datos I2S", ""),
    ("module.audio.i2s_din", "Pin de salida de datos I2S", ""),
    ("module.audio.i2s_sck", "Pin de reloj I2S", ""),
    // Canned messages.
    (
        "module.canned_message.rotary1_enabled",
        "Codificador rotatorio",
        "Activa el codificador rotatorio.",
    ),
    (
        "module.canned_message.inputbroker_pin_a",
        "Pin A",
        "Pin GPIO del puerto A del codificador rotatorio.",
    ),
    (
        "module.canned_message.inputbroker_pin_b",
        "Pin B",
        "Pin GPIO del puerto B del codificador rotatorio.",
    ),
    (
        "module.canned_message.inputbroker_pin_press",
        "Pin de pulsación",
        "Pin GPIO del botón del codificador.",
    ),
    (
        "module.canned_message.inputbroker_event_cw",
        "Evento al girar a la derecha",
        "Evento de entrada al girar en el sentido de las agujas del reloj.",
    ),
    (
        "module.canned_message.inputbroker_event_ccw",
        "Evento al girar a la izquierda",
        "Evento de entrada al girar en sentido contrario a las agujas del reloj.",
    ),
    (
        "module.canned_message.inputbroker_event_press",
        "Evento al pulsar el codificador",
        "Evento de entrada al pulsar el codificador.",
    ),
    (
        "module.canned_message.updown1_enabled",
        "Entrada arriba, abajo y selección",
        "Activa la entrada arriba, abajo y selección.",
    ),
    (
        "module.canned_message.send_bell",
        "Enviar campana",
        "Envía el carácter de campana con los mensajes.",
    ),
    // Detection sensor.
    (
        "module.detection_sensor.enabled",
        "Sensor de detección activado",
        "Activa el módulo del sensor de detección. Tiene que estar activado tanto en el nodo con el sensor como en los nodos que quieran recibir sus mensajes o ver su registro y su gráfica.",
    ),
    (
        "module.detection_sensor.minimum_broadcast_secs",
        "Tiempo mínimo entre avisos de detección",
        "Tiempo mínimo entre los avisos de detección.",
    ),
    (
        "module.detection_sensor.state_broadcast_secs",
        "Intervalo de emisión del estado",
        "Cada cuánto se envía el estado del sensor a la malla, se haya detectado algo o no. 0 solo lo envía al detectar.",
    ),
    (
        "module.detection_sensor.send_bell",
        "Enviar campana",
        "Envía la campana ASCII con el mensaje de aviso. Útil para disparar un aviso externo con la campana.",
    ),
    (
        "module.detection_sensor.name",
        "Nombre",
        "Nombre del sensor en los mensajes de la malla.",
    ),
    (
        "module.detection_sensor.monitor_pin",
        "Pin GPIO que vigilar",
        "Pin GPIO cuyos cambios de estado se vigilan. 0 desactiva el módulo.",
    ),
    (
        "module.detection_sensor.detection_trigger_type",
        "Tipo de disparo",
        "Tipo de evento que lo dispara.",
    ),
    (
        "module.detection_sensor.use_pullup",
        "Usar la resistencia pull-up interna",
        "Activa la resistencia pull-up interna del pin vigilado.",
    ),
    // External notification.
    (
        "module.external_notification.enabled",
        "Avisos externos activados",
        "Activa los avisos externos.",
    ),
    (
        "module.external_notification.output_ms",
        "Duración de la salida GPIO",
        "En modo GPIO, cuánto tiempo se mantiene activa la salida.",
    ),
    (
        "module.external_notification.output",
        "Pin GPIO de salida",
        "Pin GPIO que se activa con el aviso. Por defecto, el pin EXT_NOTIFY_OUT de la placa.",
    ),
    (
        "module.external_notification.active",
        "Activo en alto",
        "Activado, el pin de salida se pone en alto al activarse; desactivado, en bajo.",
    ),
    (
        "module.external_notification.alert_message",
        "Avisar al recibir un mensaje",
        "Avisa cuando llega un mensaje.",
    ),
    (
        "module.external_notification.alert_bell",
        "Avisar al recibir una campana",
        "Avisa con el carácter de campana.",
    ),
    (
        "module.external_notification.use_pwm",
        "Usar zumbador PWM",
        "Usa una salida PWM (como el zumbador RAK) para las melodías en lugar de una salida de encendido y apagado. Ignora los ajustes de salida, duración y activo, y usa el GPIO del zumbador de la configuración del dispositivo.",
    ),
    (
        "module.external_notification.output_vibra",
        "Pin GPIO del vibrador",
        "Pin de salida del motor de vibración.",
    ),
    (
        "module.external_notification.output_buzzer",
        "Pin GPIO del zumbador",
        "Pin de salida del zumbador.",
    ),
    (
        "module.external_notification.alert_message_vibra",
        "Vibrar al recibir un mensaje",
        "Activa el motor de vibración GPIO cuando llega un mensaje.",
    ),
    (
        "module.external_notification.alert_message_buzzer",
        "Zumbador al recibir un mensaje",
        "Suena cuando llega un mensaje.",
    ),
    (
        "module.external_notification.alert_bell_vibra",
        "Vibrar al recibir una campana",
        "Vibra con el carácter de campana.",
    ),
    (
        "module.external_notification.alert_bell_buzzer",
        "Zumbador al recibir una campana",
        "Suena con el carácter de campana.",
    ),
    (
        "module.external_notification.nag_timeout",
        "Duración del aviso",
        "Cuánto dura el aviso.",
    ),
    (
        "module.external_notification.use_i2s_as_buzzer",
        "Usar I2S como zumbador",
        "Permite que los dispositivos con salida de audio I2S propia usen el altavoz para las melodías RTTTL como si fuera un zumbador. El T-Watch S3 y el T-Deck, por ejemplo, pueden hacerlo.",
    ),
    // Mesh beacon.
    ("module.mesh_beacon.flags", "Opciones", ""),
    (
        "module.mesh_beacon.broadcast_offer_frequency_slot",
        "Ranura de frecuencia ofrecida",
        "",
    ),
    (
        "module.mesh_beacon.broadcast_message",
        "Mensaje",
        "Mensaje de las emisiones de la baliza, hasta 60 bytes.",
    ),
    (
        "module.mesh_beacon.broadcast_offer_channel.name",
        "Nombre del canal ofrecido",
        "",
    ),
    (
        "module.mesh_beacon.broadcast_offer_channel.id",
        "Id del canal ofrecido",
        "",
    ),
    (
        "module.mesh_beacon.broadcast_offer_channel.uplink_enabled",
        "El canal ofrecido sube a MQTT",
        "",
    ),
    (
        "module.mesh_beacon.broadcast_offer_channel.downlink_enabled",
        "El canal ofrecido baja de MQTT",
        "",
    ),
    (
        "module.mesh_beacon.broadcast_offer_channel.module_settings.position_precision",
        "Precisión de posición del canal ofrecido",
        "",
    ),
    (
        "module.mesh_beacon.broadcast_offer_channel.module_settings.is_muted",
        "Canal ofrecido silenciado",
        "",
    ),
    (
        "module.mesh_beacon.broadcast_offer_channel.use_aead",
        "Cifrado autenticado del canal ofrecido",
        "",
    ),
    (
        "module.mesh_beacon.broadcast_offer_region",
        "Región ofrecida",
        "",
    ),
    (
        "module.mesh_beacon.broadcast_offer_preset",
        "Preset ofrecido",
        "",
    ),
    (
        "module.mesh_beacon.broadcast_interval_secs",
        "Intervalo",
        "Cada cuánto se emite la baliza. Como mínimo 1 hora.",
    ),
    // MQTT.
    (
        "module.mqtt.enabled",
        "MQTT activado",
        "Activa la pasarela MQTT.",
    ),
    (
        "module.mqtt.address",
        "Dirección",
        "Dirección del servidor MQTT.",
    ),
    ("module.mqtt.username", "Usuario", "Usuario de MQTT."),
    ("module.mqtt.password", "Contraseña", "Contraseña de MQTT."),
    (
        "module.mqtt.encryption_enabled",
        "Cifrado activado",
        "Envía los paquetes cifrados a MQTT. Desactivado, el servidor y cualquiera que pueda publicar en él son de tanta confianza como los miembros del canal.",
    ),
    (
        "module.mqtt.tls_enabled",
        "TLS activado",
        "Se conecta al servidor MQTT por TLS.",
    ),
    ("module.mqtt.root", "Tema raíz", "Tema raíz de MQTT."),
    (
        "module.mqtt.proxy_to_client_enabled",
        "MQTT a través del cliente",
        "Usa el móvil o el cliente conectado para llevar los mensajes a MQTT, en lugar de conectarse directamente.",
    ),
    (
        "module.mqtt.map_reporting_enabled",
        "Informes para el mapa",
        "Tu nodo enviará cada cierto tiempo un informe para el mapa, sin cifrar, al servidor MQTT configurado. Incluye id, nombre corto y largo, posición aproximada, modelo de hardware, rol, versión del firmware, región LoRa, preset del módem y nombre del canal principal.",
    ),
    (
        "module.mqtt.map_report_settings.publish_interval_secs",
        "Intervalo de publicación en el mapa",
        "Cada cuánto se publica un informe para el mapa. Como mínimo 1 hora.",
    ),
    (
        "module.mqtt.map_report_settings.position_precision",
        "Precisión de la posición en el mapa",
        "Lo lejos que puede estar del sitio que el mapa público muestra para el nodo.",
    ),
    (
        "module.mqtt.map_report_settings.should_report_location",
        "Compartir en el mapa",
        "Consentimiento para publicar sin cifrar los datos de este nodo y su posición aproximada en el mapa de MQTT. Sin él no se envía ningún informe.",
    ),
    // Neighbour info.
    (
        "module.neighbor_info.enabled",
        "Información de vecinos activada",
        "Activa la emisión de información de vecinos. Envía cada cierto tiempo información sobre los vecinos que se oyen directamente, para ayudar a ver la topología de la malla.",
    ),
    (
        "module.neighbor_info.update_interval",
        "Intervalo de actualización",
        "Cada cuánto se emite la información de vecinos. Como mínimo 4 horas.",
    ),
    (
        "module.neighbor_info.transmit_over_lora",
        "Transmitir por LoRa",
        "Si se transmite la información de vecinos por LoRa además de por MQTT y a la app conectada. No disponible en canales con la clave y el nombre por defecto.",
    ),
    // People counter.
    (
        "module.paxcounter.enabled",
        "Contador de personas activado",
        "Activado, el contador de personas cuenta los dispositivos wifi y Bluetooth cercanos. Para que funcione, el wifi y el Bluetooth tienen que estar desactivados.",
    ),
    (
        "module.paxcounter.paxcounter_update_interval",
        "Intervalo de actualización",
        "Cada cuánto se envían los recuentos a la malla.",
    ),
    (
        "module.paxcounter.wifi_threshold",
        "Umbral del wifi",
        "Umbral de RSSI para contar dispositivos wifi.",
    ),
    (
        "module.paxcounter.ble_threshold",
        "Umbral de BLE",
        "Umbral de RSSI para contar dispositivos BLE.",
    ),
    // Range test.
    (
        "module.range_test.enabled",
        "Prueba de alcance activada",
        "Activa el módulo de prueba de alcance.",
    ),
    (
        "module.range_test.sender",
        "Intervalo de envío",
        "Este dispositivo enviará mensajes de prueba de alcance con el intervalo elegido. 0 desactiva el envío.",
    ),
    (
        "module.range_test.save",
        "Guardar",
        "Guarda un CSV con los detalles de los mensajes de prueba de alcance; de momento, solo en dispositivos ESP32 con servidor web.",
    ),
    (
        "module.range_test.clear_on_reboot",
        "Borrar al reiniciar",
        "",
    ),
    // Remote hardware.
    (
        "module.remote_hardware.enabled",
        "Hardware remoto activado",
        "",
    ),
    (
        "module.remote_hardware.allow_undefined_pin_access",
        "Permitir acceso a pines no definidos",
        "",
    ),
    // Serial.
    (
        "module.serial.enabled",
        "Puerto serie activado",
        "Activa el módulo del puerto serie.",
    ),
    (
        "module.serial.echo",
        "Eco",
        "Si se activa, los paquetes que envíes se devuelven por el puerto serie.",
    ),
    (
        "module.serial.rxd",
        "Pin GPIO de recepción (rxd)",
        "Número de pin RX.",
    ),
    (
        "module.serial.txd",
        "Pin GPIO de transmisión (txd)",
        "Número de pin TX.",
    ),
    (
        "module.serial.baud",
        "Baudios",
        "Velocidad del puerto serie en baudios.",
    ),
    (
        "module.serial.timeout",
        "Tiempo de espera",
        "Cuánto esperar antes de tratar los datos serie recibidos como un paquete completo. 0 usa 250 ms.",
    ),
    (
        "module.serial.mode",
        "Modo",
        "Modo de funcionamiento del módulo del puerto serie.",
    ),
    (
        "module.serial.override_console_serial_port",
        "Usar el puerto serie de la consola",
        "Usa el puerto serie de la consola para el módulo serie. Solo funciona en modos de salida como NMEA y CalTopo.",
    ),
    // Store and forward.
    (
        "module.store_forward.enabled",
        "Guardar y reenviar activado",
        "Activa el módulo de guardar y reenviar.",
    ),
    (
        "module.store_forward.heartbeat",
        "Enviar latido",
        "Envía un latido para anunciar que el servidor está ahí.",
    ),
    (
        "module.store_forward.records",
        "Número de registros",
        "Número máximo de mensajes que guardar. 0 usa tres cuartas partes de la PSRAM libre.",
    ),
    (
        "module.store_forward.history_return_max",
        "Máximo de historial devuelto",
        "Número máximo de mensajes guardados que se devuelven por petición. 0 usa 25.",
    ),
    (
        "module.store_forward.history_return_window",
        "Ventana del historial devuelto",
        "Hasta cuánto tiempo atrás, en minutos, se devuelven los mensajes guardados. 0 usa 240.",
    ),
    (
        "module.store_forward.is_server",
        "Servidor",
        "Hace de este dispositivo un servidor de guardar y reenviar. Requiere un ESP32 con PSRAM.",
    ),
    // TAK.
    ("module.tak.team", "Equipo", "Color del equipo TAK."),
    ("module.tak.role", "Rol", "Rol del miembro TAK."),
    // Telemetry.
    (
        "module.telemetry.device_update_interval",
        "Intervalo de métricas del dispositivo",
        "Cada cuánto se envían las métricas del dispositivo por la malla.",
    ),
    (
        "module.telemetry.environment_update_interval",
        "Intervalo de métricas del entorno",
        "Cada cuánto se envían las métricas del entorno por la malla.",
    ),
    (
        "module.telemetry.environment_measurement_enabled",
        "Métricas del entorno activadas",
        "Recoge medidas del entorno.",
    ),
    (
        "module.telemetry.environment_screen_enabled",
        "Mostrar en la pantalla del dispositivo",
        "Muestra las medidas del entorno en el dispositivo.",
    ),
    (
        "module.telemetry.environment_display_fahrenheit",
        "Mostrar en Fahrenheit",
        "Muestra el entorno en grados Fahrenheit.",
    ),
    (
        "module.telemetry.air_quality_enabled",
        "Métricas de calidad del aire activadas",
        "Recoge métricas de calidad del aire.",
    ),
    (
        "module.telemetry.air_quality_interval",
        "Intervalo de calidad del aire",
        "Cada cuánto se envían las métricas de calidad del aire por la malla.",
    ),
    (
        "module.telemetry.power_measurement_enabled",
        "Medidas de energía activadas",
        "Recoge métricas de energía.",
    ),
    (
        "module.telemetry.power_update_interval",
        "Intervalo de métricas de energía",
        "Cada cuánto se envían las métricas de energía por la malla.",
    ),
    (
        "module.telemetry.power_screen_enabled",
        "Pantalla de energía",
        "Muestra las métricas de energía en el dispositivo.",
    ),
    (
        "module.telemetry.health_measurement_enabled",
        "Medidas de salud activadas",
        "",
    ),
    (
        "module.telemetry.health_update_interval",
        "Intervalo de métricas de salud",
        "Cada cuánto se envían las métricas de salud por la malla.",
    ),
    (
        "module.telemetry.health_screen_enabled",
        "Pantalla de salud",
        "",
    ),
    (
        "module.telemetry.device_telemetry_enabled",
        "Emitir las métricas del dispositivo",
        "Emite las métricas del dispositivo a la malla. Desactivado, solo se envían a los clientes conectados.",
    ),
    (
        "module.telemetry.air_quality_screen_enabled",
        "Pantalla de calidad del aire",
        "Muestra las mediciones de calidad del aire en el dispositivo.",
    ),
    // Traffic management.
    (
        "module.traffic_management.position_min_interval_secs",
        "Intervalo mínimo de posición",
        "Las posiciones de un mismo nodo que lleguen antes de este tiempo se descartan.",
    ),
    (
        "module.traffic_management.nodeinfo_direct_response_max_hops",
        "Saltos máximos para responder NodeInfo",
        "Responde desde la caché a las peticiones de NodeInfo de quienes estén a este número de saltos o menos. Como mucho 3 en los routers; los demás roles solo responden a los vecinos directos.",
    ),
    (
        "module.traffic_management.rate_limit_window_secs",
        "Ventana del límite de envío",
        "El tiempo durante el que se cuentan los paquetes.",
    ),
    (
        "module.traffic_management.rate_limit_max_packets",
        "Máximo de paquetes por ventana",
        "El máximo de paquetes que puede enviar un nodo en cada ventana.",
    ),
    (
        "module.traffic_management.unknown_packet_threshold",
        "Umbral de paquetes indescifrables",
        "Paquetes indescifrables que puede enviar un nodo en 5 minutos antes de que se descarten.",
    ),
];

/// A field's label and description in the interface's language, if here:
/// in English, none, as the protobufs' own words are.
pub fn translated(locale: Locale, id: &str) -> Option<(&'static str, &'static str)> {
    let table = match locale {
        Locale::es => ES,
        Locale::gl => GL,
        Locale::en => return None,
    };
    table
        .iter()
        .find(|(known, _, _)| *known == id)
        .map(|(_, label, description)| (*label, *description))
}

/// A choice's words, by the field it is of (its last part) and its code: in
/// Spanish and in English. Codes that read the same in any language are
/// worked out apart.
const CHOICES: &[(&str, &str, &str, &str)] = &[
    ("rebroadcast_mode", "ALL", "Todo", "All"),
    (
        "rebroadcast_mode",
        "ALL_SKIP_DECODING",
        "Todo, sin descifrar",
        "All, skipping decoding",
    ),
    (
        "rebroadcast_mode",
        "LOCAL_ONLY",
        "Solo los canales propios",
        "Local only",
    ),
    (
        "rebroadcast_mode",
        "KNOWN_ONLY",
        "Solo nodos conocidos",
        "Known only",
    ),
    ("rebroadcast_mode", "NONE", "Nada", "None"),
    (
        "rebroadcast_mode",
        "CORE_PORTNUMS_ONLY",
        "Solo los puertos básicos",
        "Core ports only",
    ),
    ("buzzer_mode", "ALL_ENABLED", "Todo activado", "All enabled"),
    ("buzzer_mode", "DISABLED", "Desactivado", "Disabled"),
    (
        "buzzer_mode",
        "NOTIFICATIONS_ONLY",
        "Solo avisos",
        "Notifications only",
    ),
    (
        "buzzer_mode",
        "SYSTEM_ONLY",
        "Solo el sistema",
        "System only",
    ),
    (
        "buzzer_mode",
        "DIRECT_MSG_ONLY",
        "Solo mensajes directos",
        "Direct messages only",
    ),
    ("fem_lna_mode", "DISABLED", "Desactivado", "Disabled"),
    ("fem_lna_mode", "ENABLED", "Activado", "Enabled"),
    ("fem_lna_mode", "NOT_PRESENT", "No tiene", "Not present"),
    (
        "fem_lna_mode",
        "AUTO",
        "Automático, según el ruido de fondo",
        "Automatic, by the noise floor",
    ),
    ("gps_mode", "DISABLED", "Desactivado", "Disabled"),
    ("gps_mode", "ENABLED", "Activado", "Enabled"),
    ("gps_mode", "NOT_PRESENT", "No tiene", "Not present"),
    ("address_mode", "DHCP", "DHCP", "DHCP"),
    ("address_mode", "STATIC", "Estática", "Static"),
    ("units", "METRIC", "Métrico", "Metric"),
    ("units", "IMPERIAL", "Imperial", "Imperial"),
    ("oled", "OLED_AUTO", "Automático", "Automatic"),
    (
        "oled",
        "OLED_SH1107_128_128",
        "SH1107 128×128",
        "SH1107 128×128",
    ),
    (
        "oled",
        "OLED_SH1107_ROTATED",
        "SH1107 girada",
        "SH1107 rotated",
    ),
    ("displaymode", "DEFAULT", "Por defecto", "Default"),
    ("displaymode", "TWOCOLOR", "Dos colores", "Two colours"),
    ("displaymode", "INVERTED", "Invertida", "Inverted"),
    ("displaymode", "COLOR", "Color", "Colour"),
    ("mode", "RANDOM_PIN", "PIN aleatorio", "Random PIN"),
    ("mode", "FIXED_PIN", "PIN fijo", "Fixed PIN"),
    ("mode", "NO_PIN", "Sin PIN", "No PIN"),
    ("mode", "DEFAULT", "Por defecto", "Default"),
    ("mode", "SIMPLE", "Simple", "Simple"),
    ("mode", "PROTO", "Protobuf", "Protobuf"),
    ("mode", "TEXTMSG", "Mensajes de texto", "Text messages"),
    ("mode", "VE_DIRECT", "VE.Direct", "VE.Direct"),
    ("mode", "NMEA", "NMEA", "NMEA"),
    ("mode", "WS85", "WS85", "WS85"),
    ("mode", "MS_CONFIG", "MS_CONFIG", "MS_CONFIG"),
    ("mode", "CALTOPO", "CalTopo", "CalTopo"),
    ("mode", "LOG", "Registro", "Log"),
    ("mode", "LOGTEXT", "Registro de texto", "Text log"),
    ("mode", "MODBUS", "Modbus", "Modbus"),
    ("bitrate", "CODEC2_DEFAULT", "Por defecto", "Default"),
    ("baud", "BAUD_DEFAULT", "Por defecto", "Default"),
    ("inputbroker_event_cw", "NONE", "Ninguno", "None"),
    ("inputbroker_event_cw", "SELECT", "Seleccionar", "Select"),
    ("inputbroker_event_cw", "UP", "Arriba", "Up"),
    ("inputbroker_event_cw", "DOWN", "Abajo", "Down"),
    ("inputbroker_event_cw", "LEFT", "Izquierda", "Left"),
    ("inputbroker_event_cw", "RIGHT", "Derecha", "Right"),
    ("inputbroker_event_cw", "CANCEL", "Cancelar", "Cancel"),
    ("inputbroker_event_cw", "BACK", "Atrás", "Back"),
    (
        "detection_trigger_type",
        "LOGIC_LOW",
        "Nivel bajo",
        "Logic low",
    ),
    (
        "detection_trigger_type",
        "LOGIC_HIGH",
        "Nivel alto",
        "Logic high",
    ),
    (
        "detection_trigger_type",
        "FALLING_EDGE",
        "Flanco de bajada",
        "Falling edge",
    ),
    (
        "detection_trigger_type",
        "RISING_EDGE",
        "Flanco de subida",
        "Rising edge",
    ),
    (
        "detection_trigger_type",
        "EITHER_EDGE_ACTIVE_LOW",
        "Cualquier flanco, activo en bajo",
        "Either edge, active low",
    ),
    (
        "detection_trigger_type",
        "EITHER_EDGE_ACTIVE_HIGH",
        "Cualquier flanco, activo en alto",
        "Either edge, active high",
    ),
    (
        "enabled_protocols",
        "UDP_BROADCAST",
        "Emitir por UDP",
        "UDP broadcast",
    ),
    ("position_flags", "ALTITUDE", "Altitud", "Altitude"),
    (
        "position_flags",
        "ALTITUDE_MSL",
        "Altitud sobre el nivel del mar",
        "Altitude above mean sea level",
    ),
    (
        "position_flags",
        "GEOIDAL_SEPARATION",
        "Separación geoidal",
        "Geoidal separation",
    ),
    ("position_flags", "DOP", "DOP", "DOP"),
    ("position_flags", "HVDOP", "HDOP y VDOP", "HDOP and VDOP"),
    (
        "position_flags",
        "SATINVIEW",
        "Satélites a la vista",
        "Satellites in view",
    ),
    (
        "position_flags",
        "SEQ_NO",
        "Número de secuencia",
        "Sequence number",
    ),
    (
        "position_flags",
        "TIMESTAMP",
        "Marca de tiempo",
        "Timestamp",
    ),
    ("position_flags", "HEADING", "Rumbo", "Heading"),
    ("position_flags", "SPEED", "Velocidad", "Speed"),
    ("flags", "FLAG_LISTEN_ENABLED", "Escuchar balizas", "Listen"),
    (
        "flags",
        "FLAG_BROADCAST_ENABLED",
        "Emitir balizas",
        "Broadcast",
    ),
    (
        "flags",
        "FLAG_LEGACY_SPLIT",
        "Dividir para firmware antiguo",
        "Legacy split",
    ),
    (
        "powermon_enables",
        "CPU_DeepSleep",
        "CPU en sueño profundo",
        "CPU deep sleep",
    ),
    (
        "powermon_enables",
        "CPU_LightSleep",
        "CPU en sueño ligero",
        "CPU light sleep",
    ),
    (
        "powermon_enables",
        "Vext1_On",
        "Vext1 encendida",
        "Vext1 on",
    ),
    (
        "powermon_enables",
        "Lora_RXOn",
        "LoRa recibiendo",
        "LoRa RX on",
    ),
    (
        "powermon_enables",
        "Lora_TXOn",
        "LoRa transmitiendo",
        "LoRa TX on",
    ),
    (
        "powermon_enables",
        "Lora_RXActive",
        "LoRa recepción activa",
        "LoRa RX active",
    ),
    (
        "powermon_enables",
        "BT_On",
        "Bluetooth encendido",
        "Bluetooth on",
    ),
    ("powermon_enables", "LED_On", "LED encendido", "LED on"),
    (
        "powermon_enables",
        "Screen_On",
        "Pantalla encendida",
        "Screen on",
    ),
    (
        "powermon_enables",
        "Screen_Drawing",
        "Pantalla dibujando",
        "Screen drawing",
    ),
    ("powermon_enables", "Wifi_On", "Wi-Fi encendido", "Wi-Fi on"),
    ("powermon_enables", "GPS_Active", "GPS activo", "GPS active"),
    ("team", "Unspecifed_Color", "Sin especificar", "Unspecified"),
    ("team", "White", "Blanco", "White"),
    ("team", "Yellow", "Amarillo", "Yellow"),
    ("team", "Orange", "Naranja", "Orange"),
    ("team", "Magenta", "Magenta", "Magenta"),
    ("team", "Red", "Rojo", "Red"),
    ("team", "Maroon", "Granate", "Maroon"),
    ("team", "Purple", "Morado", "Purple"),
    ("team", "Dark_Blue", "Azul oscuro", "Dark blue"),
    ("team", "Blue", "Azul", "Blue"),
    ("team", "Cyan", "Cian", "Cyan"),
    ("team", "Teal", "Verde azulado", "Teal"),
    ("team", "Green", "Verde", "Green"),
    ("team", "Dark_Green", "Verde oscuro", "Dark green"),
    ("team", "Brown", "Marrón", "Brown"),
    ("role", "Unspecifed", "Sin especificar", "Unspecified"),
    ("role", "TeamMember", "Miembro del equipo", "Team member"),
    ("role", "TeamLead", "Jefe de equipo", "Team lead"),
    ("role", "HQ", "Cuartel general", "HQ"),
    ("role", "Sniper", "Tirador", "Sniper"),
    ("role", "Medic", "Sanitario", "Medic"),
    (
        "role",
        "ForwardObserver",
        "Observador avanzado",
        "Forward observer",
    ),
    ("role", "RTO", "Radiooperador", "Radio operator"),
    ("role", "K9", "Unidad canina", "K9"),
];

/// A value of an interval that means more than its seconds, and its words
/// in Spanish and in English.
pub type Special = (i64, &'static str, &'static str);

/// A position's precision in bits, as a field takes it, where the firmware
/// keeps it within a range: its least, its most and what it uses otherwise.
pub fn precision(id: &str) -> Option<(u32, u32, u32)> {
    match id {
        // The MQTT map's: 12 to 15 bits, 14 for anything else, as the
        // firmware coerces it.
        "module.mqtt.map_report_settings.position_precision" => Some((12, 15, 14)),
        _ => None,
    }
}

/// A special interval's words in Galician, by its English ones: those
/// [`intervals`] gives.
pub fn special_in_galician(english: &'static str) -> &'static str {
    match english {
        "Until the button is pressed" => "Ata premer o botón",
        "Always on" => "Sempre acesa",
        other => other,
    }
}

/// The intervals a field offers when they are not the common ones: short
/// waits, a screen on for an hour at most or for ever.
pub fn intervals(id: &str) -> Option<(&'static [i64], Option<Special>)> {
    const WAITS: &[i64] = &[1, 5, 10, 15, 30, 60];
    const SCREEN: &[i64] = &[15, 30, 60, 300, 600, 900, 1800, 3600];
    match id {
        "config.power.wait_bluetooth_secs" | "config.power.min_wake_secs" => Some((WAITS, None)),
        // In seconds, though the protobufs do not say so.
        "config.power.ls_secs" | "module.telemetry.health_update_interval" => {
            Some((crate::sections::INTERVALS, None))
        }
        // MAXUINT sleeps until the button wakes it.
        "config.power.sds_secs" => Some((
            crate::sections::INTERVALS,
            Some((
                i64::from(u32::MAX),
                "Hasta pulsar el botón",
                "Until the button is pressed",
            )),
        )),
        // MAXUINT, as the protobufs say, keeps it on.
        "config.display.screen_on_secs" => Some((
            SCREEN,
            Some((i64::from(u32::MAX), "Siempre encendida", "Always on")),
        )),
        _ => None,
    }
}

/// What an interval at zero means, in the interface's language: off for
/// those the protobufs say zero turns off, the firmware's default for the
/// rest.
pub fn zero(locale: Locale, id: &str) -> String {
    let (es, en, gl) = match id {
        "config.power.on_battery_shutdown_after_secs"
        | "config.display.auto_screen_carousel_secs"
        | "module.external_notification.nag_timeout"
        | "module.traffic_management.position_min_interval_secs"
        | "module.traffic_management.rate_limit_window_secs" => {
            ("Desactivado", "Off", "Desactivado")
        }
        "module.detection_sensor.state_broadcast_secs" => {
            ("Solo al cambiar", "Only on a change", "Só ao cambiar")
        }
        _ => ("Por defecto", "Default", "Predeterminado"),
    };
    match locale {
        Locale::es => es.to_owned(),
        Locale::en => en.to_owned(),
        Locale::gl => gl.to_owned(),
    }
}

/// Whether a field is shown, as others are now: what only matters with
/// something on, only with it on. A switch the radio does not say, as an
/// older firmware may not, hides nothing.
pub fn shown(
    section: &str,
    field: &str,
    value_of: impl Fn(&str) -> Option<serde_json::Value>,
) -> bool {
    let off = |name: &str| value_of(name).and_then(|v| v.as_bool()) == Some(false);
    let is = |name: &str, code: &str| {
        value_of(name)
            .as_ref()
            .and_then(|v| v.as_str())
            .is_none_or(|v| v == code)
    };
    let has_flag = |name: &str, flag: &str| {
        value_of(name)
            .as_ref()
            .and_then(|v| v.as_array())
            .is_none_or(|flags| flags.iter().any(|f| f.as_str() == Some(flag)))
    };
    // A section turned off: only its switch.
    if field != "enabled" && off("enabled") {
        return false;
    }
    match (section, field) {
        ("config.network", name) if name.starts_with("ipv4_config.") => {
            value_of("address_mode").as_ref().and_then(|v| v.as_str()) == Some("STATIC")
                && !(off("wifi_enabled") && off("eth_enabled"))
        }
        ("config.network", "wifi_ssid" | "wifi_psk") => !off("wifi_enabled"),
        (
            "config.network",
            "ntp_server" | "address_mode" | "rsyslog_server" | "enabled_protocols" | "ipv6_enabled",
        ) => !(off("wifi_enabled") && off("eth_enabled")),
        (
            "config.position",
            "broadcast_smart_minimum_distance" | "broadcast_smart_minimum_interval_secs",
        ) => !off("position_broadcast_smart_enabled"),
        ("config.position", "gps_update_interval") => is("gps_mode", "ENABLED"),
        ("config.bluetooth", "fixed_pin") => is("mode", "FIXED_PIN"),
        ("module.audio", name) if name != "codec2_enabled" => !off("codec2_enabled"),
        ("module.canned_message", name) if name.starts_with("inputbroker_") => {
            !(off("rotary1_enabled") && off("updown1_enabled"))
        }
        ("module.mesh_beacon", name) if name.starts_with("broadcast_") => {
            has_flag("flags", "FLAG_BROADCAST_ENABLED")
        }
        ("module.mqtt", name) if name.starts_with("map_report_settings.") => {
            !off("map_reporting_enabled")
        }
        (
            "module.store_forward",
            "heartbeat" | "records" | "history_return_max" | "history_return_window",
        ) => !off("is_server"),
        ("module.telemetry", "device_update_interval") => !off("device_telemetry_enabled"),
        ("module.telemetry", name) if name.starts_with("environment_") => {
            name == "environment_measurement_enabled" || !off("environment_measurement_enabled")
        }
        ("module.telemetry", name) if name.starts_with("air_quality_") => {
            name == "air_quality_enabled" || !off("air_quality_enabled")
        }
        ("module.telemetry", name) if name.starts_with("power_") => {
            name == "power_measurement_enabled" || !off("power_measurement_enabled")
        }
        ("module.telemetry", name) if name.starts_with("health_") => {
            name == "health_measurement_enabled" || !off("health_measurement_enabled")
        }
        _ => true,
    }
}

/// How a choice of a field reads, in the interface's language.
pub fn choice(locale: Locale, field: &str, code: &str) -> String {
    let last = field.rsplit('.').next().unwrap_or(field);
    // The three events of the canned messages' encoder take the same.
    let family = if last.starts_with("inputbroker_event") {
        "inputbroker_event_cw"
    } else {
        last
    };
    match last {
        "broadcast_offer_region" => return crate::names::region(locale, code),
        "broadcast_offer_preset" => return crate::names::preset(locale, code),
        _ => {}
    }
    if let Some((_, _, es, en)) = CHOICES
        .iter()
        .find(|(f, c, _, _)| *f == family && *c == code)
    {
        return match locale {
            Locale::es => (*es).to_owned(),
            Locale::en => (*en).to_owned(),
            Locale::gl => GL_CHOICES
                .iter()
                .find(|(f, c, _)| *f == family && *c == code)
                .map_or(*en, |(_, _, gl)| *gl)
                .to_owned(),
        };
    }
    // Those that read the same in any language.
    if let Some(degrees) = code.strip_prefix("DEGREES_") {
        let (angle, inverted) = degrees
            .strip_suffix("_INVERTED")
            .map_or((degrees, false), |a| (a, true));
        return match (inverted, locale) {
            (false, _) => format!("{angle}°"),
            (true, Locale::es) => format!("{angle}°, invertida"),
            (true, Locale::gl) => format!("{angle}°, invertida"),
            (true, Locale::en) => format!("{angle}°, inverted"),
        };
    }
    if let Some(rate) = code.strip_prefix("CODEC2_") {
        let (bits, variant) = rate.split_at(
            rate.find(|c: char| !c.is_ascii_digit())
                .unwrap_or(rate.len()),
        );
        return if variant.is_empty() {
            format!("{bits} bps")
        } else {
            format!("{bits} bps ({variant})")
        };
    }
    if let Some(baud) = code.strip_prefix("BAUD_") {
        return baud.to_owned();
    }
    if let Some(model) = code.strip_prefix("OLED_") {
        return model.to_owned();
    }
    crate::sections::words(&code.to_lowercase())
}

/// By `section.field`: the label, and the description (empty for none), in
/// Galician.
const GL: &[(&str, &str, &str)] = &[
    // Device.
    (
        "config.device.button_gpio",
        "GPIO do botón",
        "Pin GPIO do botón de usuario; pódese reasignar en placas con varios botóns.",
    ),
    (
        "config.device.buzzer_gpio",
        "GPIO do zumbador",
        "Pin GPIO do zumbador PWM.",
    ),
    (
        "config.device.rebroadcast_mode",
        "Modo de retransmisión",
        "",
    ),
    (
        "config.device.node_info_broadcast_secs",
        "Intervalo de información do nodo",
        "Cada canto se envía a información do nodo. De forma predeterminada 3 horas, como mínimo 1 hora.",
    ),
    (
        "config.device.double_tap_as_button_press",
        "Dobre toque como botón",
        "Trata un dobre toque nos acelerómetros compatibles como unha pulsación do botón de usuario.",
    ),
    (
        "config.device.disable_triple_click",
        "Desactivar o triplo clic",
        "Desactiva o atallo de premer tres veces o botón de usuario.",
    ),
    (
        "config.device.tzdef",
        "Fuso horario",
        "Definición de fuso horario POSIX.",
    ),
    (
        "config.device.led_heartbeat_disabled",
        "Desactivar o latexo do LED",
        "Apaga o LED que escintila no dispositivo. Na maioría é un de ata 4 LED; os do cargador e o GPS non se poden controlar.",
    ),
    ("config.device.buzzer_mode", "Modo do zumbador", ""),
    // Position.
    (
        "config.position.position_broadcast_secs",
        "Intervalo de emisión",
        "O tempo máximo que pasa un nodo sen emitir a súa posición.",
    ),
    (
        "config.position.position_broadcast_smart_enabled",
        "Posición intelixente",
        "",
    ),
    (
        "config.position.fixed_position",
        "Posición fixa",
        "A última latitude, lonxitude e altitude coñecidas emítense pola malla en cada intervalo de posición, en lugar dunha lectura do GPS en directo.",
    ),
    (
        "config.position.gps_update_interval",
        "Intervalo de actualización",
        "Cada canto se tenta obter unha posición do GPS.",
    ),
    (
        "config.position.position_flags",
        "Campos de posición",
        "Campos opcionais que incluír ao montar as mensaxes de posición.",
    ),
    (
        "config.position.rx_gpio",
        "GPIO de recepción do GPS",
        "Pin GPIO para RX do GPS.",
    ),
    (
        "config.position.tx_gpio",
        "GPIO de transmisión do GPS",
        "Pin GPIO para TX do GPS.",
    ),
    (
        "config.position.broadcast_smart_minimum_distance",
        "Distancia mínima",
        "O cambio mínimo de distancia antes de considerar unha emisión intelixente da posición.",
    ),
    (
        "config.position.broadcast_smart_minimum_interval_secs",
        "Intervalo mínimo",
        "O intervalo máis curto entre actualizacións de posición unha vez alcanzada a distancia mínima.",
    ),
    (
        "config.position.gps_en_gpio",
        "GPIO de activación do GPS",
        "Pin GPIO para activar o GPS.",
    ),
    ("config.position.gps_mode", "Modo do GPS", ""),
    // Power.
    (
        "config.power.is_power_saving",
        "Aforro de enerxía",
        "Dúrmeo todo canto pode; cos roles Rastrexador e Sensor inclúe tamén a radio LoRa. Non o uses se queres usar o dispositivo coas apps do móbil ou se o dispositivo non ten botón de usuario.",
    ),
    (
        "config.power.on_battery_shutdown_after_secs",
        "Apagar ao perder a alimentación",
        "Canto tarda o dispositivo en apagarse despois de quitarlle a alimentación externa. Cero para desactivalo; os valores por debaixo de 30 segundos súbense a 30.",
    ),
    (
        "config.power.adc_multiplier_override",
        "Corrección do ADC",
        "",
    ),
    (
        "config.power.wait_bluetooth_secs",
        "Espera do Bluetooth",
        "Canto se espera antes de apagar o Bluetooth cando non hai nada conectado. Só ESP32.",
    ),
    (
        "config.power.sds_secs",
        "Sono profundo",
        "Se o sono lixeiro se alonga, baixa a sono profundo durante este tempo ou ata premer o botón. Só ESP32.",
    ),
    (
        "config.power.ls_secs",
        "Sono lixeiro",
        "Canto dura o sono lixeiro: a CPU parada, o LoRa e o GPS acesos e o Bluetooth apagado. Só ESP32.",
    ),
    (
        "config.power.min_wake_secs",
        "Tempo mínimo esperto",
        "Ao recibir un paquete en sono lixeiro, canto segue esperto, sen Bluetooth, antes de volver durmir. Só ESP32.",
    ),
    (
        "config.power.device_battery_ina_address",
        "Enderezo do INA da batería",
        "Enderezo I2C do sensor INA_2XX co que se le a voltaxe da batería.",
    ),
    ("config.power.powermon_enables", "Monitor de enerxía", ""),
    // Network.
    (
        "config.network.wifi_enabled",
        "Wi-Fi activado",
        "Activar a wifi desactiva a conexión Bluetooth coa app.",
    ),
    (
        "config.network.wifi_ssid",
        "SSID",
        "Nome da rede wifi á que conectarse.",
    ),
    (
        "config.network.wifi_psk",
        "Contrasinal",
        "Contrasinal da rede wifi.",
    ),
    (
        "config.network.ntp_server",
        "Servidor NTP",
        "Enderezo do servidor NTP. De forma predeterminada meshtastic.pool.ntp.org.",
    ),
    (
        "config.network.eth_enabled",
        "Ethernet activado",
        "Nas placas ESP32, activar Ethernet desactiva a conexión Bluetooth coa app.",
    ),
    ("config.network.address_mode", "Modo de enderezo", ""),
    ("config.network.ipv4_config.ip", "IP", ""),
    ("config.network.ipv4_config.gateway", "Pasarela", ""),
    ("config.network.ipv4_config.subnet", "Subrede", ""),
    ("config.network.ipv4_config.dns", "DNS", ""),
    ("config.network.rsyslog_server", "Servidor rsyslog", ""),
    (
        "config.network.enabled_protocols",
        "Protocolos activados",
        "Emitir paquetes por UDP na rede local.",
    ),
    ("config.network.ipv6_enabled", "IPv6 activado", ""),
    // Display.
    (
        "config.display.screen_on_secs",
        "Pantalla acesa durante",
        "Canto segue acesa a pantalla despois de premer o botón de usuario ou recibir mensaxes.",
    ),
    (
        "config.display.auto_screen_carousel_secs",
        "Intervalo do carrusel",
        "Pasa soa á seguinte páxina da pantalla, coma un carrusel, con este intervalo.",
    ),
    (
        "config.display.flip_screen",
        "Xirar a pantalla",
        "Xira a pantalla en vertical.",
    ),
    (
        "config.display.units",
        "Unidades",
        "Unidades que se amosan na pantalla do dispositivo.",
    ),
    (
        "config.display.oled",
        "Tipo de OLED",
        "Substitúe a detección automática da pantalla OLED.",
    ),
    (
        "config.display.displaymode",
        "Modo de pantalla",
        "Substitúe a disposición de pantalla predeterminada.",
    ),
    (
        "config.display.heading_bold",
        "Cabeceira en negra",
        "Pon en negra o texto da cabeceira da pantalla.",
    ),
    (
        "config.display.wake_on_tap_or_motion",
        "Espertar a pantalla cun toque ou movemento",
        "Require que o dispositivo teña acelerómetro.",
    ),
    (
        "config.display.compass_orientation",
        "Orientación do compás",
        "Indica como xirar ou inverter a saída do compás para que se amose ben.",
    ),
    (
        "config.display.use_12h_clock",
        "Reloxo de 12 horas",
        "Pon o reloxo da pantalla en formato de 12 horas.",
    ),
    (
        "config.display.use_long_node_name",
        "Nome longo do nodo",
        "Amosa na pantalla os nomes completos dos nodos en lugar dos curtos.",
    ),
    (
        "config.display.enable_message_bubbles",
        "Burbullas de mensaxes",
        "Debuxa as mensaxes na pantalla como burbullas.",
    ),
    (
        "config.display.bearings_view_radar",
        "Vista de radar",
        "Amosa os nodos próximos nun minimapa de radar en lugar da lista de rumbos e distancias.",
    ),
    (
        "config.display.radar_favorites_only",
        "Radar só con favoritos",
        "Limita o minimapa de radar aos nodos favoritos.",
    ),
    // Bluetooth.
    (
        "config.bluetooth.enabled",
        "Bluetooth activado",
        "Activa o Bluetooth no dispositivo.",
    ),
    (
        "config.bluetooth.mode",
        "Modo de emparellamento",
        "Forma de emparellar por Bluetooth.",
    ),
    (
        "config.bluetooth.fixed_pin",
        "PIN fixo",
        "PIN fixo para emparellar por Bluetooth. Úsase cando o modo de emparellamento é PIN fixo.",
    ),
    // Ambient lighting.
    (
        "module.ambient_lighting.led_state",
        "Estado do LED",
        "O estado do LED (aceso ou apagado).",
    ),
    (
        "module.ambient_lighting.current",
        "Corrente",
        "Corrente coa que se alimenta a saída do LED.",
    ),
    (
        "module.ambient_lighting.red",
        "Vermello",
        "O nivel de vermello do LED de luz ambiental.",
    ),
    (
        "module.ambient_lighting.green",
        "Verde",
        "O nivel de verde do LED de luz ambiental.",
    ),
    (
        "module.ambient_lighting.blue",
        "Azul",
        "O nivel de azul do LED de luz ambiental.",
    ),
    // Audio.
    (
        "module.audio.codec2_enabled",
        "Codec2 activado",
        "Activa a codificación e descodificación de audio Codec2 para comunicarse por voz a través da malla.",
    ),
    (
        "module.audio.ptt_pin",
        "Pin PTT",
        "Número de pin GPIO do premer para falar. 0 usa o GPIO 39.",
    ),
    (
        "module.audio.bitrate",
        "Taxa de bits",
        "A taxa de bits de Codec2. A frecuencia de mostraxe é sempre 8 kHz. As taxas máis baixas usan menos largo de banda, pero reducen a calidade do audio.",
    ),
    ("module.audio.i2s_ws", "Pin de selección de palabra I2S", ""),
    ("module.audio.i2s_sd", "Pin de entrada de datos I2S", ""),
    ("module.audio.i2s_din", "Pin de saída de datos I2S", ""),
    ("module.audio.i2s_sck", "Pin de reloxo I2S", ""),
    // Canned messages.
    (
        "module.canned_message.rotary1_enabled",
        "Codificador rotativo",
        "Activa o codificador rotativo.",
    ),
    (
        "module.canned_message.inputbroker_pin_a",
        "Pin A",
        "Pin GPIO do porto A do codificador rotativo.",
    ),
    (
        "module.canned_message.inputbroker_pin_b",
        "Pin B",
        "Pin GPIO do porto B do codificador rotativo.",
    ),
    (
        "module.canned_message.inputbroker_pin_press",
        "Pin de pulsación",
        "Pin GPIO do botón do codificador.",
    ),
    (
        "module.canned_message.inputbroker_event_cw",
        "Evento ao xirar á dereita",
        "Evento de entrada ao xirar no sentido das agullas do reloxo.",
    ),
    (
        "module.canned_message.inputbroker_event_ccw",
        "Evento ao xirar á esquerda",
        "Evento de entrada ao xirar en sentido contrario ás agullas do reloxo.",
    ),
    (
        "module.canned_message.inputbroker_event_press",
        "Evento ao premer o codificador",
        "Evento de entrada ao premer o codificador.",
    ),
    (
        "module.canned_message.updown1_enabled",
        "Entrada arriba, abaixo e selección",
        "Activa a entrada arriba, abaixo e selección.",
    ),
    (
        "module.canned_message.send_bell",
        "Enviar campá",
        "Envía o carácter de campá coas mensaxes.",
    ),
    // Detection sensor.
    (
        "module.detection_sensor.enabled",
        "Sensor de detección activado",
        "Activa o módulo do sensor de detección. Ten que estar activado tanto no nodo co sensor como nos nodos que queiran recibir as súas mensaxes ou ver o seu rexistro e a súa gráfica.",
    ),
    (
        "module.detection_sensor.minimum_broadcast_secs",
        "Tempo mínimo entre avisos de detección",
        "Tempo mínimo entre os avisos de detección.",
    ),
    (
        "module.detection_sensor.state_broadcast_secs",
        "Intervalo de emisión do estado",
        "Cada canto se envía o estado do sensor á malla, se detectase algo ou non. 0 só o envía ao detectar.",
    ),
    (
        "module.detection_sensor.send_bell",
        "Enviar campá",
        "Envía a campá ASCII coa mensaxe de aviso. Útil para disparar un aviso externo coa campá.",
    ),
    (
        "module.detection_sensor.name",
        "Nome",
        "Nome do sensor nas mensaxes da malla.",
    ),
    (
        "module.detection_sensor.monitor_pin",
        "Pin GPIO que vixiar",
        "Pin GPIO cuxos cambios de estado se vixían. 0 desactiva o módulo.",
    ),
    (
        "module.detection_sensor.detection_trigger_type",
        "Tipo de disparo",
        "Tipo de evento que o dispara.",
    ),
    (
        "module.detection_sensor.use_pullup",
        "Usar a resistencia pull-up interna",
        "Activa a resistencia pull-up interna do pin vixiado.",
    ),
    // External notification.
    (
        "module.external_notification.enabled",
        "Avisos externos activados",
        "Activa os avisos externos.",
    ),
    (
        "module.external_notification.output_ms",
        "Duración da saída GPIO",
        "En modo GPIO, canto tempo se mantén activa a saída.",
    ),
    (
        "module.external_notification.output",
        "Pin GPIO de saída",
        "Pin GPIO que se activa co aviso. De forma predeterminada, o pin EXT_NOTIFY_OUT da placa.",
    ),
    (
        "module.external_notification.active",
        "Activo en alto",
        "Activado, o pin de saída ponse en alto ao activarse; desactivado, en baixo.",
    ),
    (
        "module.external_notification.alert_message",
        "Avisar ao recibir unha mensaxe",
        "Avisa cando chega unha mensaxe.",
    ),
    (
        "module.external_notification.alert_bell",
        "Avisar ao recibir unha campá",
        "Avisa co carácter de campá.",
    ),
    (
        "module.external_notification.use_pwm",
        "Usar zumbador PWM",
        "Usa unha saída PWM (como o zumbador RAK) para as melodías en lugar dunha saída de acendido e apagado. Ignora os axustes de saída, duración e activo, e usa o GPIO do zumbador da configuración do dispositivo.",
    ),
    (
        "module.external_notification.output_vibra",
        "Pin GPIO do vibrador",
        "Pin de saída do motor de vibración.",
    ),
    (
        "module.external_notification.output_buzzer",
        "Pin GPIO do zumbador",
        "Pin de saída do zumbador.",
    ),
    (
        "module.external_notification.alert_message_vibra",
        "Vibrar ao recibir unha mensaxe",
        "Activa o motor de vibración GPIO cando chega unha mensaxe.",
    ),
    (
        "module.external_notification.alert_message_buzzer",
        "Zumbador ao recibir unha mensaxe",
        "Soa cando chega unha mensaxe.",
    ),
    (
        "module.external_notification.alert_bell_vibra",
        "Vibrar ao recibir unha campá",
        "Vibra co carácter de campá.",
    ),
    (
        "module.external_notification.alert_bell_buzzer",
        "Zumbador ao recibir unha campá",
        "Soa co carácter de campá.",
    ),
    (
        "module.external_notification.nag_timeout",
        "Duración do aviso",
        "Canto dura o aviso.",
    ),
    (
        "module.external_notification.use_i2s_as_buzzer",
        "Usar I2S como zumbador",
        "Permite que os dispositivos con saída de audio I2S propia usen o altofalante para as melodías RTTTL coma se fose un zumbador. O T-Watch S3 e o T-Deck, por exemplo, poden facelo.",
    ),
    // Mesh beacon.
    ("module.mesh_beacon.flags", "Opcións", ""),
    (
        "module.mesh_beacon.broadcast_offer_frequency_slot",
        "Rañura de frecuencia ofrecida",
        "",
    ),
    (
        "module.mesh_beacon.broadcast_message",
        "Mensaxe",
        "Mensaxe das emisións da baliza, ata 60 bytes.",
    ),
    (
        "module.mesh_beacon.broadcast_offer_channel.name",
        "Nome da canle ofrecida",
        "",
    ),
    (
        "module.mesh_beacon.broadcast_offer_channel.id",
        "Id da canle ofrecida",
        "",
    ),
    (
        "module.mesh_beacon.broadcast_offer_channel.uplink_enabled",
        "A canle ofrecida sobe a MQTT",
        "",
    ),
    (
        "module.mesh_beacon.broadcast_offer_channel.downlink_enabled",
        "A canle ofrecida baixa de MQTT",
        "",
    ),
    (
        "module.mesh_beacon.broadcast_offer_channel.module_settings.position_precision",
        "Precisión de posición da canle ofrecida",
        "",
    ),
    (
        "module.mesh_beacon.broadcast_offer_channel.module_settings.is_muted",
        "Canle ofrecida silenciada",
        "",
    ),
    (
        "module.mesh_beacon.broadcast_offer_channel.use_aead",
        "Cifrado autenticado da canle ofrecida",
        "",
    ),
    (
        "module.mesh_beacon.broadcast_offer_region",
        "Rexión ofrecida",
        "",
    ),
    (
        "module.mesh_beacon.broadcast_offer_preset",
        "Preset ofrecido",
        "",
    ),
    (
        "module.mesh_beacon.broadcast_interval_secs",
        "Intervalo",
        "Cada canto se emite a baliza. Como mínimo 1 hora.",
    ),
    // MQTT.
    (
        "module.mqtt.enabled",
        "MQTT activado",
        "Activa a pasarela MQTT.",
    ),
    (
        "module.mqtt.address",
        "Enderezo",
        "Enderezo do servidor MQTT.",
    ),
    ("module.mqtt.username", "Usuario", "Usuario de MQTT."),
    (
        "module.mqtt.password",
        "Contrasinal",
        "Contrasinal de MQTT.",
    ),
    (
        "module.mqtt.encryption_enabled",
        "Cifrado activado",
        "Envía os paquetes cifrados a MQTT. Desactivado, o servidor e calquera que poida publicar nel son de tanta confianza coma os membros da canle.",
    ),
    (
        "module.mqtt.tls_enabled",
        "TLS activado",
        "Conéctase ao servidor MQTT por TLS.",
    ),
    ("module.mqtt.root", "Tema raíz", "Tema raíz de MQTT."),
    (
        "module.mqtt.proxy_to_client_enabled",
        "MQTT a través do cliente",
        "Usa o móbil ou o cliente conectado para levar as mensaxes a MQTT, en lugar de conectarse directamente.",
    ),
    (
        "module.mqtt.map_reporting_enabled",
        "Informes para o mapa",
        "O teu nodo enviará cada certo tempo un informe para o mapa, sen cifrar, ao servidor MQTT configurado. Inclúe id, nome curto e longo, posición aproximada, modelo de hardware, rol, versión do firmware, rexión LoRa, preset do módem e nome da canle principal.",
    ),
    (
        "module.mqtt.map_report_settings.publish_interval_secs",
        "Intervalo de publicación no mapa",
        "Cada canto se publica un informe para o mapa. Como mínimo 1 hora.",
    ),
    (
        "module.mqtt.map_report_settings.position_precision",
        "Precisión da posición no mapa",
        "O lonxe que pode estar do sitio que o mapa público amosa para o nodo.",
    ),
    (
        "module.mqtt.map_report_settings.should_report_location",
        "Compartir no mapa",
        "Consentimento para publicar sen cifrar os datos deste nodo e a súa posición aproximada no mapa de MQTT. Sen el non se envía ningún informe.",
    ),
    // Neighbour info.
    (
        "module.neighbor_info.enabled",
        "Información de veciños activada",
        "Activa a emisión de información de veciños. Envía cada certo tempo información sobre os veciños que se oen directamente, para axudar a ver a topoloxía da malla.",
    ),
    (
        "module.neighbor_info.update_interval",
        "Intervalo de actualización",
        "Cada canto se emite a información de veciños. Como mínimo 4 horas.",
    ),
    (
        "module.neighbor_info.transmit_over_lora",
        "Transmitir por LoRa",
        "Se se transmite a información de veciños por LoRa ademais de por MQTT e á app conectada. Non dispoñible en canles coa chave e o nome predeterminados.",
    ),
    // People counter.
    (
        "module.paxcounter.enabled",
        "Contador de persoas activado",
        "Activado, o contador de persoas conta os dispositivos wifi e Bluetooth próximos. Para que funcione, a wifi e o Bluetooth teñen que estar desactivados.",
    ),
    (
        "module.paxcounter.paxcounter_update_interval",
        "Intervalo de actualización",
        "Cada canto se envían os recontos á malla.",
    ),
    (
        "module.paxcounter.wifi_threshold",
        "Limiar da wifi",
        "Limiar de RSSI para contar dispositivos wifi.",
    ),
    (
        "module.paxcounter.ble_threshold",
        "Limiar de BLE",
        "Limiar de RSSI para contar dispositivos BLE.",
    ),
    // Range test.
    (
        "module.range_test.enabled",
        "Proba de alcance activada",
        "Activa o módulo de proba de alcance.",
    ),
    (
        "module.range_test.sender",
        "Intervalo de envío",
        "Este dispositivo enviará mensaxes de proba de alcance co intervalo escollido. 0 desactiva o envío.",
    ),
    (
        "module.range_test.save",
        "Gardar",
        "Garda un CSV cos detalles das mensaxes de proba de alcance; polo de agora, só en dispositivos ESP32 con servidor web.",
    ),
    (
        "module.range_test.clear_on_reboot",
        "Borrar ao reiniciar",
        "",
    ),
    // Remote hardware.
    (
        "module.remote_hardware.enabled",
        "Hardware remoto activado",
        "",
    ),
    (
        "module.remote_hardware.allow_undefined_pin_access",
        "Permitir o acceso a pins non definidos",
        "",
    ),
    // Serial.
    (
        "module.serial.enabled",
        "Porto serie activado",
        "Activa o módulo do porto serie.",
    ),
    (
        "module.serial.echo",
        "Eco",
        "Se se activa, os paquetes que envíes devólvense polo porto serie.",
    ),
    (
        "module.serial.rxd",
        "Pin GPIO de recepción (rxd)",
        "Número de pin RX.",
    ),
    (
        "module.serial.txd",
        "Pin GPIO de transmisión (txd)",
        "Número de pin TX.",
    ),
    (
        "module.serial.baud",
        "Baudios",
        "Velocidade do porto serie en baudios.",
    ),
    (
        "module.serial.timeout",
        "Tempo de espera",
        "Canto esperar antes de tratar os datos serie recibidos como un paquete completo. 0 usa 250 ms.",
    ),
    (
        "module.serial.mode",
        "Modo",
        "Modo de funcionamento do módulo do porto serie.",
    ),
    (
        "module.serial.override_console_serial_port",
        "Usar o porto serie da consola",
        "Usa o porto serie da consola para o módulo serie. Só funciona en modos de saída como NMEA e CalTopo.",
    ),
    // Store and forward.
    (
        "module.store_forward.enabled",
        "Gardar e reenviar activado",
        "Activa o módulo de gardar e reenviar.",
    ),
    (
        "module.store_forward.heartbeat",
        "Enviar latexo",
        "Envía un latexo para anunciar que o servidor está aí.",
    ),
    (
        "module.store_forward.records",
        "Número de rexistros",
        "Número máximo de mensaxes que gardar. 0 usa tres cuartas partes da PSRAM libre.",
    ),
    (
        "module.store_forward.history_return_max",
        "Máximo de historial devolto",
        "Número máximo de mensaxes gardadas que se devolven por petición. 0 usa 25.",
    ),
    (
        "module.store_forward.history_return_window",
        "Xanela do historial devolto",
        "Ata canto tempo atrás, en minutos, se devolven as mensaxes gardadas. 0 usa 240.",
    ),
    (
        "module.store_forward.is_server",
        "Servidor",
        "Fai deste dispositivo un servidor de gardar e reenviar. Require un ESP32 con PSRAM.",
    ),
    // TAK.
    ("module.tak.team", "Equipo", "Cor do equipo TAK."),
    ("module.tak.role", "Rol", "Rol do membro TAK."),
    // Telemetry.
    (
        "module.telemetry.device_update_interval",
        "Intervalo de métricas do dispositivo",
        "Cada canto se envían as métricas do dispositivo pola malla.",
    ),
    (
        "module.telemetry.environment_update_interval",
        "Intervalo de métricas do contorno",
        "Cada canto se envían as métricas do contorno pola malla.",
    ),
    (
        "module.telemetry.environment_measurement_enabled",
        "Métricas do contorno activadas",
        "Recolle medidas do contorno.",
    ),
    (
        "module.telemetry.environment_screen_enabled",
        "Amosar na pantalla do dispositivo",
        "Amosa as medidas do contorno no dispositivo.",
    ),
    (
        "module.telemetry.environment_display_fahrenheit",
        "Amosar en Fahrenheit",
        "Amosa o contorno en graos Fahrenheit.",
    ),
    (
        "module.telemetry.air_quality_enabled",
        "Métricas de calidade do aire activadas",
        "Recolle métricas de calidade do aire.",
    ),
    (
        "module.telemetry.air_quality_interval",
        "Intervalo de calidade do aire",
        "Cada canto se envían as métricas de calidade do aire pola malla.",
    ),
    (
        "module.telemetry.power_measurement_enabled",
        "Medidas de enerxía activadas",
        "Recolle métricas de enerxía.",
    ),
    (
        "module.telemetry.power_update_interval",
        "Intervalo de métricas de enerxía",
        "Cada canto se envían as métricas de enerxía pola malla.",
    ),
    (
        "module.telemetry.power_screen_enabled",
        "Pantalla de enerxía",
        "Amosa as métricas de enerxía no dispositivo.",
    ),
    (
        "module.telemetry.health_measurement_enabled",
        "Medidas de saúde activadas",
        "",
    ),
    (
        "module.telemetry.health_update_interval",
        "Intervalo de métricas de saúde",
        "Cada canto se envían as métricas de saúde pola malla.",
    ),
    (
        "module.telemetry.health_screen_enabled",
        "Pantalla de saúde",
        "",
    ),
    (
        "module.telemetry.device_telemetry_enabled",
        "Emitir as métricas do dispositivo",
        "Emite as métricas do dispositivo á malla. Desactivado, só se envían aos clientes conectados.",
    ),
    (
        "module.telemetry.air_quality_screen_enabled",
        "Pantalla de calidade do aire",
        "Amosa as medicións de calidade do aire no dispositivo.",
    ),
    // Traffic management.
    (
        "module.traffic_management.position_min_interval_secs",
        "Intervalo mínimo de posición",
        "As posicións dun mesmo nodo que cheguen antes deste tempo descártanse.",
    ),
    (
        "module.traffic_management.nodeinfo_direct_response_max_hops",
        "Saltos máximos para responder NodeInfo",
        "Responde desde a caché ás peticións de NodeInfo de quen estea a este número de saltos ou menos. Como moito 3 nos routers; os demais roles só responden aos veciños directos.",
    ),
    (
        "module.traffic_management.rate_limit_window_secs",
        "Xanela do límite de envío",
        "O tempo durante o que se contan os paquetes.",
    ),
    (
        "module.traffic_management.rate_limit_max_packets",
        "Máximo de paquetes por xanela",
        "O máximo de paquetes que pode enviar un nodo en cada xanela.",
    ),
    (
        "module.traffic_management.unknown_packet_threshold",
        "Limiar de paquetes indescifrables",
        "Paquetes indescifrables que pode enviar un nodo en 5 minutos antes de que se descarten.",
    ),
];

/// A choice's words in Galician, by the field it is of (its last part) and its
/// code.
const GL_CHOICES: &[(&str, &str, &str)] = &[
    ("rebroadcast_mode", "ALL", "Todo"),
    (
        "rebroadcast_mode",
        "ALL_SKIP_DECODING",
        "Todo, sen descifrar",
    ),
    ("rebroadcast_mode", "LOCAL_ONLY", "Só as canles propias"),
    ("rebroadcast_mode", "KNOWN_ONLY", "Só nodos coñecidos"),
    ("rebroadcast_mode", "NONE", "Nada"),
    (
        "rebroadcast_mode",
        "CORE_PORTNUMS_ONLY",
        "Só os portos básicos",
    ),
    ("buzzer_mode", "ALL_ENABLED", "Todo activado"),
    ("buzzer_mode", "DISABLED", "Desactivado"),
    ("buzzer_mode", "NOTIFICATIONS_ONLY", "Só avisos"),
    ("buzzer_mode", "SYSTEM_ONLY", "Só o sistema"),
    ("buzzer_mode", "DIRECT_MSG_ONLY", "Só mensaxes directas"),
    ("fem_lna_mode", "DISABLED", "Desactivado"),
    ("fem_lna_mode", "ENABLED", "Activado"),
    ("fem_lna_mode", "NOT_PRESENT", "Non ten"),
    (
        "fem_lna_mode",
        "AUTO",
        "Automático, segundo o ruído de fondo",
    ),
    ("gps_mode", "DISABLED", "Desactivado"),
    ("gps_mode", "ENABLED", "Activado"),
    ("gps_mode", "NOT_PRESENT", "Non ten"),
    ("address_mode", "DHCP", "DHCP"),
    ("address_mode", "STATIC", "Estático"),
    ("units", "METRIC", "Métrico"),
    ("units", "IMPERIAL", "Imperial"),
    ("oled", "OLED_AUTO", "Automático"),
    ("oled", "OLED_SH1107_128_128", "SH1107 128×128"),
    ("oled", "OLED_SH1107_ROTATED", "SH1107 xirada"),
    ("displaymode", "DEFAULT", "Predeterminado"),
    ("displaymode", "TWOCOLOR", "Dúas cores"),
    ("displaymode", "INVERTED", "Invertida"),
    ("displaymode", "COLOR", "Cor"),
    ("mode", "RANDOM_PIN", "PIN aleatorio"),
    ("mode", "FIXED_PIN", "PIN fixo"),
    ("mode", "NO_PIN", "Sen PIN"),
    ("mode", "DEFAULT", "Predeterminado"),
    ("mode", "SIMPLE", "Simple"),
    ("mode", "PROTO", "Protobuf"),
    ("mode", "TEXTMSG", "Mensaxes de texto"),
    ("mode", "VE_DIRECT", "VE.Direct"),
    ("mode", "NMEA", "NMEA"),
    ("mode", "WS85", "WS85"),
    ("mode", "MS_CONFIG", "MS_CONFIG"),
    ("mode", "CALTOPO", "CalTopo"),
    ("mode", "LOG", "Rexistro"),
    ("mode", "LOGTEXT", "Rexistro de texto"),
    ("mode", "MODBUS", "Modbus"),
    ("bitrate", "CODEC2_DEFAULT", "Predeterminado"),
    ("baud", "BAUD_DEFAULT", "Predeterminado"),
    ("inputbroker_event_cw", "NONE", "Ningún"),
    ("inputbroker_event_cw", "SELECT", "Seleccionar"),
    ("inputbroker_event_cw", "UP", "Arriba"),
    ("inputbroker_event_cw", "DOWN", "Abaixo"),
    ("inputbroker_event_cw", "LEFT", "Esquerda"),
    ("inputbroker_event_cw", "RIGHT", "Dereita"),
    ("inputbroker_event_cw", "CANCEL", "Cancelar"),
    ("inputbroker_event_cw", "BACK", "Atrás"),
    ("detection_trigger_type", "LOGIC_LOW", "Nivel baixo"),
    ("detection_trigger_type", "LOGIC_HIGH", "Nivel alto"),
    (
        "detection_trigger_type",
        "FALLING_EDGE",
        "Flanco de baixada",
    ),
    ("detection_trigger_type", "RISING_EDGE", "Flanco de subida"),
    (
        "detection_trigger_type",
        "EITHER_EDGE_ACTIVE_LOW",
        "Calquera flanco, activo en baixo",
    ),
    (
        "detection_trigger_type",
        "EITHER_EDGE_ACTIVE_HIGH",
        "Calquera flanco, activo en alto",
    ),
    ("enabled_protocols", "UDP_BROADCAST", "Emitir por UDP"),
    ("position_flags", "ALTITUDE", "Altitude"),
    (
        "position_flags",
        "ALTITUDE_MSL",
        "Altitude sobre o nivel do mar",
    ),
    ("position_flags", "GEOIDAL_SEPARATION", "Separación xeoidal"),
    ("position_flags", "DOP", "DOP"),
    ("position_flags", "HVDOP", "HDOP e VDOP"),
    ("position_flags", "SATINVIEW", "Satélites á vista"),
    ("position_flags", "SEQ_NO", "Número de secuencia"),
    ("position_flags", "TIMESTAMP", "Marca de tempo"),
    ("position_flags", "HEADING", "Rumbo"),
    ("position_flags", "SPEED", "Velocidade"),
    ("flags", "FLAG_LISTEN_ENABLED", "Escoitar balizas"),
    ("flags", "FLAG_BROADCAST_ENABLED", "Emitir balizas"),
    ("flags", "FLAG_LEGACY_SPLIT", "Dividir para firmware antigo"),
    ("powermon_enables", "CPU_DeepSleep", "CPU en sono profundo"),
    ("powermon_enables", "CPU_LightSleep", "CPU en sono lixeiro"),
    ("powermon_enables", "Vext1_On", "Vext1 acesa"),
    ("powermon_enables", "Lora_RXOn", "LoRa recibindo"),
    ("powermon_enables", "Lora_TXOn", "LoRa transmitindo"),
    ("powermon_enables", "Lora_RXActive", "LoRa recepción activa"),
    ("powermon_enables", "BT_On", "Bluetooth aceso"),
    ("powermon_enables", "LED_On", "LED aceso"),
    ("powermon_enables", "Screen_On", "Pantalla acesa"),
    ("powermon_enables", "Screen_Drawing", "Pantalla debuxando"),
    ("powermon_enables", "Wifi_On", "Wi-Fi aceso"),
    ("powermon_enables", "GPS_Active", "GPS activo"),
    ("team", "Unspecifed_Color", "Sen especificar"),
    ("team", "White", "Branco"),
    ("team", "Yellow", "Amarelo"),
    ("team", "Orange", "Laranxa"),
    ("team", "Magenta", "Maxenta"),
    ("team", "Red", "Vermello"),
    ("team", "Maroon", "Granate"),
    ("team", "Purple", "Morado"),
    ("team", "Dark_Blue", "Azul escuro"),
    ("team", "Blue", "Azul"),
    ("team", "Cyan", "Ciano"),
    ("team", "Teal", "Verde azulado"),
    ("team", "Green", "Verde"),
    ("team", "Dark_Green", "Verde escuro"),
    ("team", "Brown", "Marrón"),
    ("role", "Unspecifed", "Sen especificar"),
    ("role", "TeamMember", "Membro do equipo"),
    ("role", "TeamLead", "Xefe de equipo"),
    ("role", "HQ", "Cuartel xeral"),
    ("role", "Sniper", "Tirador"),
    ("role", "Medic", "Sanitario"),
    ("role", "ForwardObserver", "Observador avanzado"),
    ("role", "RTO", "Radiooperador"),
    ("role", "K9", "Unidade canina"),
];

#[cfg(test)]
mod tests {
    use super::*;

    /// The fields' values, as a section's form reads them.
    fn values(
        pairs: &[(&str, serde_json::Value)],
    ) -> impl Fn(&str) -> Option<serde_json::Value> + use<> {
        let map: std::collections::HashMap<String, serde_json::Value> = pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), value.clone()))
            .collect();
        move |name| map.get(name).cloned()
    }

    #[test]
    fn what_only_matters_with_something_on_shows_only_then() {
        use serde_json::json;
        // A module off: only its switch.
        let off = values(&[("enabled", json!(false))]);
        assert!(shown("module.serial", "enabled", &off));
        assert!(!shown("module.serial", "baud", &off));
        let on = values(&[("enabled", json!(true))]);
        assert!(shown("module.serial", "baud", &on));
        // A switch the radio does not say hides nothing.
        let unsaid = values(&[]);
        assert!(shown("module.telemetry", "device_update_interval", &unsaid));
        assert!(shown("config.position", "gps_update_interval", &unsaid));
        // Each measurement's own, by its switch.
        let telemetry = values(&[
            ("environment_measurement_enabled", json!(false)),
            ("power_measurement_enabled", json!(true)),
        ]);
        assert!(shown(
            "module.telemetry",
            "environment_measurement_enabled",
            &telemetry
        ));
        assert!(!shown(
            "module.telemetry",
            "environment_update_interval",
            &telemetry
        ));
        assert!(shown(
            "module.telemetry",
            "power_update_interval",
            &telemetry
        ));
        // A GPS not there takes no interval.
        let no_gps = values(&[("gps_mode", json!("NOT_PRESENT"))]);
        assert!(!shown("config.position", "gps_update_interval", &no_gps));
        // The beacon's broadcast, by its flag.
        let listening = values(&[("flags", json!(["FLAG_LISTEN_ENABLED"]))]);
        assert!(!shown(
            "module.mesh_beacon",
            "broadcast_message",
            &listening
        ));
        assert!(shown("module.mesh_beacon", "flags", &listening));
        let broadcasting = values(&[("flags", json!(["FLAG_BROADCAST_ENABLED"]))]);
        assert!(shown(
            "module.mesh_beacon",
            "broadcast_message",
            &broadcasting
        ));
        // The network's, with Wi-Fi or Ethernet; static addresses only so.
        let wired = values(&[
            ("wifi_enabled", json!(false)),
            ("eth_enabled", json!(true)),
            ("address_mode", json!("STATIC")),
        ]);
        assert!(!shown("config.network", "wifi_ssid", &wired));
        assert!(shown("config.network", "ntp_server", &wired));
        assert!(shown("config.network", "ipv4_config.ip", &wired));
    }

    #[test]
    fn an_interval_at_zero_says_what_it_means() {
        assert_eq!(
            zero(Locale::es, "module.telemetry.device_update_interval"),
            "Por defecto"
        );
        assert_eq!(
            zero(Locale::en, "config.power.on_battery_shutdown_after_secs"),
            "Off"
        );
    }

    #[test]
    fn choices_read_as_people_read_them() {
        assert_eq!(
            choice(Locale::es, "config.network.address_mode", "STATIC"),
            "Estática"
        );
        assert_eq!(
            choice(
                Locale::en,
                "config.display.compass_orientation",
                "DEGREES_90_INVERTED"
            ),
            "90°, inverted"
        );
        assert_eq!(
            choice(Locale::es, "module.audio.bitrate", "CODEC2_700B"),
            "700 bps (B)"
        );
        assert_eq!(
            choice(Locale::es, "module.serial.baud", "BAUD_115200"),
            "115200"
        );
        assert_eq!(
            choice(Locale::es, "config.display.oled", "OLED_SH1106"),
            "SH1106"
        );
        assert_eq!(
            choice(
                Locale::es,
                "module.canned_message.inputbroker_event_press",
                "BACK"
            ),
            "Atrás"
        );
        assert_eq!(choice(Locale::es, "module.serial.mode", "NMEA"), "NMEA");
    }
}
