-- The messages' text, indexed to search: by trigrams, so that any piece of
-- three letters or more is found, in any language, without minding case or
-- accents. It holds no copy of the text, only the index, kept by the
-- triggers below; the messages kept before are indexed here once.
--
-- A later migration that rebuilds the message table has to rebuild this too:
-- INSERT INTO message_fts (message_fts) VALUES ('rebuild').
CREATE VIRTUAL TABLE message_fts USING fts5 (
    text,
    content = 'message',
    content_rowid = 'id',
    tokenize = 'trigram remove_diacritics 1'
);

INSERT INTO message_fts (message_fts) VALUES ('rebuild');

CREATE TRIGGER message_fts_insert AFTER INSERT ON message BEGIN
    INSERT INTO message_fts (rowid, text) VALUES (new.id, new.text);
END;

CREATE TRIGGER message_fts_delete AFTER DELETE ON message BEGIN
    INSERT INTO message_fts (message_fts, rowid, text) VALUES ('delete', old.id, old.text);
END;

CREATE TRIGGER message_fts_update AFTER UPDATE OF text ON message BEGIN
    INSERT INTO message_fts (message_fts, rowid, text) VALUES ('delete', old.id, old.text);
    INSERT INTO message_fts (rowid, text) VALUES (new.id, new.text);
END;

-- Where notifications go besides the apps and the panel: services on the
-- web, each with how to reach it (JSON, its secrets as they are), the kinds
-- of news it is told of, whether what messages say, and its radios: every
-- one, or those listed.
CREATE TABLE notification_target (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    enabled INTEGER NOT NULL DEFAULT 1,
    service TEXT NOT NULL,
    messages INTEGER NOT NULL DEFAULT 1,
    waypoints INTEGER NOT NULL DEFAULT 1,
    system INTEGER NOT NULL DEFAULT 1,
    show_text INTEGER NOT NULL DEFAULT 1,
    every_radio INTEGER NOT NULL DEFAULT 1
);

CREATE TABLE notification_target_radio (
    target_id INTEGER NOT NULL REFERENCES notification_target (id) ON DELETE CASCADE,
    radio_id INTEGER NOT NULL REFERENCES radio (id) ON DELETE CASCADE,
    PRIMARY KEY (target_id, radio_id)
);

-- The nodes whose tracks a radio's map draws, where each was heard to be
-- over a while: a JSON list of their numbers, NULL for none.
ALTER TABLE radio ADD COLUMN map_tracks TEXT;
