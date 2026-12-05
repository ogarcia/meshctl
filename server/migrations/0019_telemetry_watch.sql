-- The MeshCore repeaters and sensors a radio follows: asked to send their
-- telemetry of their own accord, and asked again as long as it is kept here,
-- whenever the radio connects. How far each reading watched has to move for
-- the node to send it again: its battery's voltage, in volts, and its
-- temperature, in degrees Celsius; NULL, not watched.
CREATE TABLE telemetry_watch (
    radio_id INTEGER NOT NULL REFERENCES radio (id) ON DELETE CASCADE,
    node INTEGER NOT NULL,
    voltage REAL,
    temperature REAL,
    PRIMARY KEY (radio_id, node)
);

-- Telemetry a node sent of its own accord, kept as a request answered: 1;
-- one asked for, 0.
ALTER TABLE request ADD COLUMN pushed INTEGER NOT NULL DEFAULT 0;
