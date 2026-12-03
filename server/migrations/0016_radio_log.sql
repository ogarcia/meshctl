-- The Meshtastic radios meshctl had send their log to it by syslog, and
-- where each sent it before: '' if nowhere. meshctl passes on to it what
-- comes, and puts it back as it was once no longer asked to take it.
CREATE TABLE radio_log (
    radio_id INTEGER PRIMARY KEY REFERENCES radio (id) ON DELETE CASCADE,
    before TEXT NOT NULL
);
