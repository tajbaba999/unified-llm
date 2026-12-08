//! Encrypts secrets we must read back later (provider API keys). Passwords and virtual
//! keys are only hashed; these can't be, because the gateway has to send them on.
//! AES-256-GCM with `ULLM_ENCRYPTION_KEY`.

use aes_gcm::{
    Aes256Gcm, Key, Nonce,
    aead::{Aead, AeadCore, KeyInit, OsRng},
};

use crate::tokens::hex;

const NONCE_LEN: usize = 12;

#[derive(Clone)]
pub struct SecretBox {
    cipher: Aes256Gcm,
}

impl SecretBox {
    /// Reads `ULLM_ENCRYPTION_KEY` (64 hex characters: `openssl rand -hex 32`).
    /// Never change it once provider keys are saved: they could no longer be decrypted.
    pub fn from_env() -> Self {
        let key = std::env::var("ULLM_ENCRYPTION_KEY")
            .expect("ULLM_ENCRYPTION_KEY must be set (generate one with: openssl rand -hex 32)");
        Self::from_hex(&key)
            .expect("ULLM_ENCRYPTION_KEY must be 64 hex characters (openssl rand -hex 32)")
    }

    pub fn from_hex(key: &str) -> Option<Self> {
        let bytes = unhex(key.trim())?;
        (bytes.len() == 32).then(|| Self {
            cipher: Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(&bytes)),
        })
    }

    /// Returns hex(nonce ‖ ciphertext). Each call uses a fresh random nonce.
    pub fn encrypt(&self, plain: &str) -> String {
        let nonce = Aes256Gcm::generate_nonce(&mut OsRng);
        let ciphertext = self
            .cipher
            .encrypt(&nonce, plain.as_bytes())
            .expect("AES-GCM encryption does not fail");
        let mut out = nonce.to_vec();
        out.extend(ciphertext);
        hex(&out)
    }

    /// `None` if the value was changed, or was encrypted with a different key.
    pub fn decrypt(&self, stored: &str) -> Option<String> {
        let bytes = unhex(stored)?;
        if bytes.len() <= NONCE_LEN {
            return None;
        }
        let (nonce, ciphertext) = bytes.split_at(NONCE_LEN);
        let plain = self
            .cipher
            .decrypt(Nonce::from_slice(nonce), ciphertext)
            .ok()?;
        String::from_utf8(plain).ok()
    }
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    // from_str_radix alone would accept a leading `+`
    if !s.len().is_multiple_of(2) || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY_A: &str = "0000000000000000000000000000000000000000000000000000000000000001";
    const KEY_B: &str = "0000000000000000000000000000000000000000000000000000000000000002";

    #[test]
    fn round_trip() {
        let b = SecretBox::from_hex(KEY_A).unwrap();
        let stored = b.encrypt("sk-provider-secret");
        assert_ne!(stored, b.encrypt("sk-provider-secret")); // fresh nonce every time
        assert_eq!(b.decrypt(&stored).as_deref(), Some("sk-provider-secret"));
    }

    #[test]
    fn wrong_key_or_tampering_fails() {
        let stored = SecretBox::from_hex(KEY_A).unwrap().encrypt("secret");
        assert_eq!(SecretBox::from_hex(KEY_B).unwrap().decrypt(&stored), None);
        let mut tampered = stored.clone();
        tampered.replace_range(30..32, if &stored[30..32] == "00" { "11" } else { "00" });
        assert_eq!(SecretBox::from_hex(KEY_A).unwrap().decrypt(&tampered), None);
    }

    #[test]
    fn rejects_bad_keys() {
        assert!(SecretBox::from_hex("abc").is_none());
        assert!(SecretBox::from_hex(&"z".repeat(64)).is_none());
        assert!(SecretBox::from_hex(&"0".repeat(62)).is_none());
        assert!(SecretBox::from_hex(&"+1".repeat(32)).is_none());
    }
}
