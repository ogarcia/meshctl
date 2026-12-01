-- What a web address in a message shows of its page, as the page tells it
-- (its Open Graph tags, or its title): kept a while, not to ask its site
-- each time the message is seen. A page that told nothing, or could not
-- be had, is kept too, as nothing, for less time. Its image within, if it
-- had one small enough, with its type.
CREATE TABLE link_preview (
    url TEXT PRIMARY KEY,
    fetched_at INTEGER NOT NULL,
    found INTEGER NOT NULL,
    title TEXT,
    description TEXT,
    site_name TEXT,
    image BLOB,
    image_type TEXT
);
