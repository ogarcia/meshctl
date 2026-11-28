-- Whether a radio is told where the device meshctl runs on is, as it
-- moves, where the app it runs within can tell it.
ALTER TABLE radio ADD COLUMN share_location INTEGER NOT NULL DEFAULT 0;
