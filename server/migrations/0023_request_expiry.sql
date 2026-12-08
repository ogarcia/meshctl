-- When a request still waiting is given up on, in seconds since the epoch:
-- as long as a MeshCore radio expects its answer to take, twice; a minute
-- for the rest, and for those kept before.
ALTER TABLE request ADD COLUMN expires_at INTEGER;
