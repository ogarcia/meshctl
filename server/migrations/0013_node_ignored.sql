-- A node ignored: on Meshtastic, as the radio has it; on MeshCore, whose
-- radios know of no such thing, kept by meshctl alone, which leaves its
-- messages out.
ALTER TABLE node ADD COLUMN ignored INTEGER NOT NULL DEFAULT 0;

-- A node a Meshtastic radio stays silent for, its buzzer and screen, as it
-- writes to it.
ALTER TABLE node ADD COLUMN muted INTEGER NOT NULL DEFAULT 0;
