CREATE TABLE IF NOT EXISTS licenses (
    id TEXT PRIMARY KEY NOT NULL,
    invite_hash TEXT NOT NULL UNIQUE,
    trial_days INTEGER NOT NULL CHECK(trial_days BETWEEN 1 AND 3650),
    created_at INTEGER NOT NULL,
    activated_at INTEGER,
    expires_at INTEGER,
    revoked_at INTEGER,
    device_hash TEXT,
    generation INTEGER NOT NULL DEFAULT 0 CHECK(generation >= 0),
    token_hash TEXT UNIQUE,
    CHECK ((activated_at IS NULL) = (expires_at IS NULL)),
    CHECK ((device_hash IS NULL) = (token_hash IS NULL))
);
