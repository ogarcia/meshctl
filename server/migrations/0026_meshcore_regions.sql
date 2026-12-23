-- The regions added by hand to a MeshCore radio, by their names without `#`:
-- offered to flood in beside those its repeaters said, for one that is not
-- heard, as a repeater may hear the radio and not be heard by it, or to try.
CREATE TABLE meshcore_region (
    radio_id INTEGER NOT NULL REFERENCES radio (id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    added_at INTEGER NOT NULL,
    PRIMARY KEY (radio_id, name)
);
