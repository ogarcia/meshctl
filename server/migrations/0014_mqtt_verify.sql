-- Whether a radio's MQTT broker, reached through meshctl over TLS, has its
-- certificate checked: unless its user said not to, for a broker of their
-- own with a certificate signed by itself.
ALTER TABLE radio ADD COLUMN mqtt_verify INTEGER NOT NULL DEFAULT 1;
