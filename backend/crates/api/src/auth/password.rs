use std::sync::LazyLock;

use argon2::{
    Argon2, PasswordHash, PasswordHasher, PasswordVerifier,
    password_hash::{SaltString, rand_core::OsRng},
};

use ullm_core::error::{AppError, AppResult};

pub const MIN_LENGTH: usize = 12;

pub fn hash(password: &str) -> AppResult<String> {
    if password.chars().count() < MIN_LENGTH {
        return Err(AppError::BadRequest(format!(
            "Passwords need at least {MIN_LENGTH} characters"
        )));
    }
    hash_unchecked(password)
}

/// Hashes without the 12-character rule. For the built-in admin login, whose
/// password is a short, shared default (`admin`) set on purpose.
pub fn hash_unchecked(password: &str) -> AppResult<String> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| AppError::Internal(e.to_string()))
}

/// Checked when the user doesn't exist, so sign-in takes as long either way and
/// response times don't reveal which emails are registered.
static DUMMY_HASH: LazyLock<String> =
    LazyLock::new(|| hash("dummy-password-for-timing").expect("long enough"));

pub fn verify(password: &str, stored: Option<&str>) -> bool {
    let hash = stored.unwrap_or(DUMMY_HASH.as_str());
    let matches = PasswordHash::new(hash).is_ok_and(|h| {
        Argon2::default()
            .verify_password(password.as_bytes(), &h)
            .is_ok()
    });
    matches && stored.is_some()
}
