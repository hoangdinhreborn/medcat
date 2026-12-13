-- Add fixed-expiry shared grants without modifying any existing trial rows.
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
