-- On MeshCore, the route the radio keeps to a node: how many bytes each
-- hop's hash takes, and the hashes one after another. None when it knows
-- none; on Meshtastic, none.
ALTER TABLE node ADD COLUMN route_hash_size INTEGER;
ALTER TABLE node ADD COLUMN route BLOB;
