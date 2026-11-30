-- What a radio's battery shows: battery_and_plug, its level on its battery
-- and a plug on power; battery_only, its level alone; hidden, nothing. And
-- the battery a MeshCore radio has, to tell how full it is from its
-- voltage: lithium (Li-ion or LiPo) or lifepo4.
ALTER TABLE radio ADD COLUMN battery_shown TEXT NOT NULL DEFAULT 'battery_and_plug';
ALTER TABLE radio ADD COLUMN battery_chemistry TEXT NOT NULL DEFAULT 'lithium';
