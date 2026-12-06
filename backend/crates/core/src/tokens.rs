use argon2::password_hash::rand_core::{OsRng, RngCore};
use sha2::{Digest, Sha256};

pub const KEY_PREFIX: &str = "sk-ullm-";

pub fn random_token() -> String {
    let mut bytes = [0u8; 32];
    OsRng.fill_bytes(&mut bytes);
    hex(&bytes)
}

pub fn sha256_hex(value: &str) -> String {
    hex(&Sha256::digest(value.as_bytes()))
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub struct GeneratedKey {
    /// Shown to the user once, never stored
    pub key: String,
    /// e.g. sk-ullm-ab12, stored so people can tell keys apart
    pub prefix: String,
    pub hash: String,
}

pub fn generate_api_key() -> GeneratedKey {
    let key = format!("{KEY_PREFIX}{}", random_token());
    GeneratedKey {
        prefix: key[..KEY_PREFIX.len() + 4].to_string(),
        hash: sha256_hex(&key),
        key,
    }
}

/// SHA-256 of `ULLM_MASTER_KEY
pub fn master_key_hash_from_env() -> Option<String> {
    let key = std::env::var("ULLM_MASTER_KEY")
        .ok()
        .filter(|k| !k.is_empty())?;
    assert!(
        key.starts_with("sk-"),
        "ULLM_MASTER_KEY must start with `sk-`"
    );
    if key.len() < 32 {
        tracing::warn!(
            "ULLM_MASTER_KEY is shorter than 32 characters: fine for dev, not for production"
        );
    }
    Some(sha256_hex(&key))
}
