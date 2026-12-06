use sha2::{Digest, Sha256};

/// Every API key starts with this, so keys are recognizable (and greppable in leaked logs).
pub const KEY_PREFIX: &str = "sk-ullm-";

/// What we store instead of a session token or API key. A fast hash is fine here (unlike
/// passwords): the inputs are 256-bit random values, so there is nothing to brute-force.
pub fn sha256_hex(value: &str) -> String {
    hex(&Sha256::digest(value.as_bytes()))
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
