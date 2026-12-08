-- What a radio's links and coverages are worked out with, where changed
-- from what its settings or the usual antenna say, as the API's JSON.
ALTER TABLE radio ADD COLUMN link_params TEXT;
