//! Password-based authenticated encryption for files MedCat writes to disk
//! (optional report exports and whole-database backups).
//!
//! Container v1 layout: magic(4) | version(1) | salt(16) | nonce(12) | ciphertext.
//! The key is derived with Argon2id (m=19 MiB, t=2, p=1) and the header is bound as
//! authenticated associated data. The plaintext payload carries the original file
//! name so a later decrypt can suggest it back. A wrong password, a modified header
//! or a modified ciphertext all fail authentication; nothing is written on failure.

use crate::medinet::{ApiError, ApiResult};
use aes_gcm::{
    Aes256Gcm, KeyInit, Nonce,
    aead::{Aead, AeadCore, OsRng},
};
use argon2::{Algorithm, Argon2, Params, Version};
use zeroize::Zeroizing;

const MAGIC: [u8; 4] = *b"MCC1";
const VERSION: u8 = 1;
const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 12;
const KEY_LEN: usize = 32;
const HEADER_LEN: usize = 4 + 1 + SALT_LEN + NONCE_LEN;
const MAX_NAME_BYTES: usize = 200;
const MAX_PLAINTEXT: usize = 256 * 1024 * 1024;

fn invalid(message: &'static str) -> ApiError {
    ApiError {
        code: "invalid-input",
        message: message.into(),
    }
}

fn unreadable() -> ApiError {
    ApiError {
        code: "file",
        message: "Tệp mã hóa không đọc được nội dung hợp lệ.".into(),
    }
}

/// Minimum viable policy for a user-chosen secret: long enough to resist guessing,
/// bounded, and free of control characters that break dialogs and file systems.
pub(crate) fn check_password(password: &str) -> ApiResult<()> {
    let length = password.chars().count();
    if !(8..=128).contains(&length) || password.chars().any(char::is_control) {
        return Err(invalid(
            "Mật khẩu cần 8–128 ký tự và không chứa ký tự điều khiển.",
        ));
    }
    Ok(())
}

/// Sniff the MedCat container header without reading the whole file.
pub(crate) fn is_encrypted(bytes: &[u8]) -> bool {
    bytes.len() > HEADER_LEN && bytes[..4] == MAGIC && bytes[4] == VERSION
}

fn derive_key(password: &str, salt: &[u8]) -> ApiResult<Zeroizing<[u8; KEY_LEN]>> {
    let params = Params::new(19_456, 2, 1, Some(KEY_LEN)).map_err(|_| ApiError::new("size"))?;
    let kdf = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut key = Zeroizing::new([0u8; KEY_LEN]);
    kdf.hash_password_into(password.as_bytes(), salt, key.as_mut_slice())
        .map_err(|_| ApiError::new("invalid-input"))?;
    Ok(key)
}

fn random_salt() -> [u8; SALT_LEN] {
    // Two OS-random nonces give 24 fresh bytes; keep the first 16 as the salt so the
    // module needs no additional randomness dependency.
    let mut salt = [0u8; SALT_LEN];
    let first = Aes256Gcm::generate_nonce(&mut OsRng);
    let second = Aes256Gcm::generate_nonce(&mut OsRng);
    for (index, byte) in first
        .iter()
        .chain(second.iter())
        .take(SALT_LEN)
        .enumerate()
    {
        salt[index] = *byte;
    }
    salt
}

fn payload(bytes: &[u8], name: &[u8]) -> Vec<u8> {
    let mut plain = Vec::with_capacity(4 + name.len() + bytes.len());
    plain.extend_from_slice(&(name.len() as u32).to_le_bytes());
    plain.extend_from_slice(name);
    plain.extend_from_slice(bytes);
    plain
}

pub(crate) fn encrypt(bytes: &[u8], name: &str, password: &str) -> ApiResult<Vec<u8>> {
    check_password(password)?;
    if bytes.len() > MAX_PLAINTEXT {
        return Err(ApiError::new("size"));
    }
    let name = name.trim();
    let name_bytes = name.as_bytes();
    if name_bytes.is_empty()
        || name_bytes.len() > MAX_NAME_BYTES
        || name.chars().any(char::is_control)
    {
        return Err(invalid("Tên tệp lưu trong tệp mã hóa không hợp lệ."));
    }
    let salt = random_salt();
    let nonce = Aes256Gcm::generate_nonce(&mut OsRng);
    let key = derive_key(password, &salt)?;
    let cipher = Aes256Gcm::new_from_slice(&key[..]).map_err(|_| ApiError::new("size"))?;
    let mut sealed = Vec::with_capacity(HEADER_LEN + bytes.len() + 16);
    sealed.extend_from_slice(&MAGIC);
    sealed.push(VERSION);
    sealed.extend_from_slice(&salt);
    sealed.extend_from_slice(nonce.as_slice());
    let header = sealed.clone();
    let ciphertext = cipher
        .encrypt(Nonce::from_slice(nonce.as_slice()), payload(bytes, name_bytes).as_slice())
        .map_err(|_| ApiError::new("invalid-input"))?;
    sealed.extend_from_slice(&ciphertext);
    debug_assert_eq!(sealed[..HEADER_LEN], header[..]);
    debug_assert!(is_encrypted(&sealed));
    Ok(sealed)
}

/// Returns the decrypted bytes together with the original file name.
pub(crate) fn decrypt(bytes: &[u8], password: &str) -> ApiResult<(Vec<u8>, String)> {
    if !is_encrypted(bytes) {
        return Err(invalid("Tệp này không phải định dạng mã hóa của MedCat."));
    }
    let salt = &bytes[5..5 + SALT_LEN];
    let nonce = &bytes[5 + SALT_LEN..HEADER_LEN];
    if nonce.len() != NONCE_LEN {
        return Err(unreadable());
    }
    let key = derive_key(password, salt)?;
    let cipher = Aes256Gcm::new_from_slice(&key[..]).map_err(|_| ApiError::new("size"))?;
    let plain = cipher
        .decrypt(Nonce::from_slice(nonce), &bytes[HEADER_LEN..])
        .map_err(|_| {
            ApiError {
                code: "wrong-password",
                message: "Mật khẩu không đúng hoặc tệp đã bị thay đổi.".into(),
            }
        })?;
    if plain.len() < 4 {
        return Err(unreadable());
    }
    let name_len = u32::from_le_bytes(plain[..4].try_into().expect("four bytes")) as usize;
    if name_len == 0 || name_len > MAX_NAME_BYTES || plain.len() < 4 + name_len {
        return Err(unreadable());
    }
    let name = std::str::from_utf8(&plain[4..4 + name_len]).map_err(|_| unreadable())?;
    if name.chars().any(char::is_control) {
        return Err(unreadable());
    }
    let data = plain[4 + name_len..].to_vec();
    if data.len() > MAX_PLAINTEXT {
        return Err(ApiError::new("size"));
    }
    Ok((data, name.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PASSWORD: &str = "mat-khau-hop-le";

    #[test]
    fn roundtrip_returns_bytes_and_original_name() {
        let data = b"nap-secret-export-payload".to_vec();
        let sealed = encrypt(&data, "MedCat-xuat.csv", PASSWORD).unwrap();
        assert!(is_encrypted(&sealed));
        assert!(!sealed.starts_with(b"SQLite format 3"));
        assert!(!sealed.windows(data.len()).any(|w| w == data));
        let (plain, name) = decrypt(&sealed, PASSWORD).unwrap();
        assert_eq!(plain, data);
        assert_eq!(name, "MedCat-xuat.csv");
        // Fresh randomness must make every seal unique.
        assert_ne!(encrypt(&data, "MedCat-xuat.csv", PASSWORD).unwrap(), sealed);
    }

    #[test]
    fn wrong_or_tampered_input_fails_closed() {
        let sealed = encrypt(b"payload", "ten.csv", PASSWORD).unwrap();
        assert_eq!(
            decrypt(&sealed, "sai-mat-khau").unwrap_err().code,
            "wrong-password"
        );
        for mutation in [
            sealed.len() - 1,          // ciphertext
            5 + SALT_LEN - 1,          // salt
            HEADER_LEN,                // first ciphertext byte
        ] {
            let mut tampered = sealed.clone();
            tampered[mutation] ^= 1;
            assert_eq!(
                decrypt(&tampered, PASSWORD).unwrap_err().code,
                "wrong-password",
                "byte {mutation}"
            );
        }
        let mut alien = sealed.clone();
        alien[0] = b'X';
        assert!(!is_encrypted(&alien));
        assert_eq!(
            decrypt(b"SQLite format 3\0garbage", PASSWORD)
                .unwrap_err()
                .code,
            "invalid-input"
        );
    }

    #[test]
    fn password_and_name_policies_are_enforced() {
        assert_eq!(
            encrypt(b"x", "ten.csv", "ngan").unwrap_err().code,
            "invalid-input"
        );
        assert_eq!(
            encrypt(b"x", "ten.csv", &"d".repeat(129)).unwrap_err().code,
            "invalid-input"
        );
        assert_eq!(
            encrypt(b"x", "ten.csv", "co\tky-tu-dieu-khien")
                .unwrap_err()
                .code,
            "invalid-input"
        );
        assert_eq!(
            encrypt(b"x", "ten\t.csv", PASSWORD).unwrap_err().code,
            "invalid-input"
        );
        assert_eq!(
            encrypt(b"x", &"x".repeat(201), PASSWORD)
                .unwrap_err()
                .code,
            "invalid-input"
        );
        assert_eq!(
            encrypt(&vec![0u8; MAX_PLAINTEXT + 1], "ten.csv", PASSWORD)
                .unwrap_err()
                .code,
            "size"
        );
    }
}
