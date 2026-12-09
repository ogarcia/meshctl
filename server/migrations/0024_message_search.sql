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
