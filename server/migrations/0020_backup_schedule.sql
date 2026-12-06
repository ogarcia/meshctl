-- How often meshctl keeps a copy of a radio's own settings on its own, in
-- its data directory: every `every` seconds, a day (86400) or a week
-- (604800), the latest `keep` of those so kept, the rest let go. No row,
-- never, as every radio starts.
CREATE TABLE backup_schedule (
    radio_id INTEGER PRIMARY KEY REFERENCES radio (id) ON DELETE CASCADE,
    every INTEGER NOT NULL,
    keep INTEGER NOT NULL
);
