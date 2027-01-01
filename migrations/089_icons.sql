-- Uploaded pictures used as icons. A project, module or feature names one in
-- its emoji column as "image:<hash>", the SHA-256 of the stored WebP.
CREATE TABLE icons (
    hash       TEXT PRIMARY KEY,
    data       BLOB NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);
