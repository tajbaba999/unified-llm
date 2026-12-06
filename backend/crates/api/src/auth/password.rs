use std::sync::LazyLock;

use argon2::{
    Argon2, PasswordHash, PasswordHasher, PasswordVerifier,
    password_hash::{SaltString, rand_core::OsRng},
};

use ullm_core::error::{AppError, AppResult};

pub const MIN_LEN: usize = 12;

pub fn validate(password: &str) -> AppResult<()> {
    if password.chars().count() < MIN_LEN {
        return Err(AppError::BadRequest(format!(
            "Password must be at least {MIN_LEN} characters"
        )));
    }
    Ok(())
}

/// Argon2id (`Argon2::default()`) with a random salt. Runs on the blocking thread pool
/// because hashing deliberately burns CPU.
pub async fn hash(password: String) -> AppResult<String> {
    tokio::task::spawn_blocking(move || hash_sync(&password))
        .await
        .map_err(|e| AppError::Internal(e.to_string()))?
}

/// Checks `password` against `stored`. With no stored hash (unknown email, or a user without a
/// password) it still runs Argon2 against a dummy hash and returns false, so response times
/// don't reveal which emails exist.
pub async fn verify(password: String, stored: Option<String>) -> AppResult<bool> {
    tokio::task::spawn_blocking(move || {
        let hash = PasswordHash::new(stored.as_deref().unwrap_or(&DUMMY_HASH))
            .map_err(|e| AppError::Internal(e.to_string()))?;
        let matches = Argon2::default()
            .verify_password(password.as_bytes(), &hash)
            .is_ok();
        Ok(matches && stored.is_some())
    })
    .await
    .map_err(|e| AppError::Internal(e.to_string()))?
}

static DUMMY_HASH: LazyLock<String> =
    LazyLock::new(|| hash_sync("not a real password").expect("Failed to hash dummy password"));

fn hash_sync(password: &str) -> AppResult<String> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| AppError::Internal(e.to_string()))
}
