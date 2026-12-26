CREATE TABLE IF NOT EXISTS users (
    id          TEXT PRIMARY KEY,
    account     TEXT NOT NULL UNIQUE,
    name        TEXT NOT NULL,
    image       TEXT,
    friend_code TEXT NOT NULL UNIQUE,
    sharing     INTEGER NOT NULL DEFAULT 1,
    activity    TEXT
) STRICT;

CREATE TABLE IF NOT EXISTS sessions (
    token   TEXT PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    used_at INTEGER NOT NULL
) STRICT;

-- Une ligne par paire. `accepted` passe à 1 quand `recipient` accepte.
CREATE TABLE IF NOT EXISTS friendships (
    requester TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    recipient TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    accepted  INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (requester, recipient),
    CHECK (requester <> recipient)
) STRICT;
CREATE UNIQUE INDEX IF NOT EXISTS friendships_pair ON friendships (min(requester, recipient), max(requester, recipient));
CREATE INDEX IF NOT EXISTS friendships_recipient ON friendships (recipient);

CREATE TABLE IF NOT EXISTS messages (
    id        INTEGER PRIMARY KEY AUTOINCREMENT,
    sender    TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    recipient TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    body      TEXT NOT NULL,
    sent_at   INTEGER NOT NULL
) STRICT;
CREATE INDEX IF NOT EXISTS messages_pair ON messages (sender, recipient, id);

-- Dernier message de `friend` lu par `reader`.
CREATE TABLE IF NOT EXISTS reads (
    reader TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    friend TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    up_to  INTEGER NOT NULL,
    PRIMARY KEY (reader, friend)
) STRICT;

-- Copie des jams en cours, relue au démarrage.
CREATE TABLE IF NOT EXISTS jams (
    code  TEXT PRIMARY KEY,
    state TEXT NOT NULL
) STRICT;
