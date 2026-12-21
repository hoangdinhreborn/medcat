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

-- Fixed-expiry shared grants; keep the legacy licenses table unchanged.
CREATE TABLE IF NOT EXISTS shared_licenses (
    id TEXT PRIMARY KEY NOT NULL,
    code_hmac TEXT NOT NULL UNIQUE CHECK(length(code_hmac) = 64),
    code_iv TEXT,
    code_ciphertext TEXT,
    created_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL,
    revoked_at INTEGER,
    CHECK ((code_iv IS NULL) = (code_ciphertext IS NULL)),
    CHECK ((revoked_at IS NULL) = (code_ciphertext IS NOT NULL)),
    CHECK (code_iv IS NULL OR length(code_iv) = 24),
    CHECK (code_ciphertext IS NULL OR length(code_ciphertext) BETWEEN 56 AND 160)
);

CREATE TABLE IF NOT EXISTS shared_license_devices (
    license_id TEXT NOT NULL REFERENCES shared_licenses(id),
    device_hash TEXT NOT NULL CHECK(length(device_hash) = 64),
    token_hash TEXT NOT NULL UNIQUE CHECK(length(token_hash) = 64),
    activated_at INTEGER NOT NULL,
    PRIMARY KEY (license_id, device_hash)
);

CREATE TABLE IF NOT EXISTS settings (
    key TEXT PRIMARY KEY NOT NULL,
    value TEXT NOT NULL,
    updated_at INTEGER NOT NULL
);

-- Anonymous usage telemetry tables. No patient data, filenames, or Medinet credentials.
CREATE TABLE IF NOT EXISTS device_activity (
    device_hash TEXT PRIMARY KEY NOT NULL CHECK(length(device_hash) = 64),
    app_version TEXT NOT NULL,
    license_mode TEXT NOT NULL CHECK(license_mode IN ('free', 'trial', 'shared', 'other')),
    first_seen_at INTEGER NOT NULL,
    last_seen_at INTEGER NOT NULL,
    run_count INTEGER NOT NULL DEFAULT 0 CHECK(run_count >= 0),
    rows_total INTEGER NOT NULL DEFAULT 0 CHECK(rows_total >= 0),
    rows_done INTEGER NOT NULL DEFAULT 0 CHECK(rows_done >= 0),
    rows_failed INTEGER NOT NULL DEFAULT 0 CHECK(rows_failed >= 0)
);

CREATE INDEX IF NOT EXISTS idx_device_activity_last_seen ON device_activity(last_seen_at);

CREATE TABLE IF NOT EXISTS daily_active_devices (
    day TEXT NOT NULL,
    device_hash TEXT NOT NULL CHECK(length(device_hash) = 64),
    PRIMARY KEY (day, device_hash)
);

CREATE TABLE IF NOT EXISTS daily_usage_stats (
    day TEXT NOT NULL,
    tool TEXT NOT NULL CHECK(tool IN ('lookup', 'conclusion', 'cls', 'workplace', 'intake')),
    runs_count INTEGER NOT NULL DEFAULT 0 CHECK(runs_count >= 0),
    finished_count INTEGER NOT NULL DEFAULT 0 CHECK(finished_count >= 0),
    failed_runs_count INTEGER NOT NULL DEFAULT 0 CHECK(failed_runs_count >= 0),
    rows_total INTEGER NOT NULL DEFAULT 0 CHECK(rows_total >= 0),
    rows_done INTEGER NOT NULL DEFAULT 0 CHECK(rows_done >= 0),
    rows_failed INTEGER NOT NULL DEFAULT 0 CHECK(rows_failed >= 0),
    rows_skipped INTEGER NOT NULL DEFAULT 0 CHECK(rows_skipped >= 0),
    PRIMARY KEY (day, tool)
);
