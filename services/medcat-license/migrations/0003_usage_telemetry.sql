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
