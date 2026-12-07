-- Coverages worked out on the map: what was asked, as the API's JSON, the
-- image's edges in degrees, its PNG, and whether it is shown. Not a
-- radio's: one place's, whatever radio is looked at.
CREATE TABLE coverage (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    ask TEXT NOT NULL,
    south REAL NOT NULL,
    west REAL NOT NULL,
    north REAL NOT NULL,
    east REAL NOT NULL,
    image BLOB NOT NULL,
    shown INTEGER NOT NULL DEFAULT 1,
    created_at INTEGER NOT NULL
);
