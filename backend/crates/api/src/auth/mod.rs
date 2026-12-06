pub mod api_key;
pub mod password;
pub mod permissions;
pub mod session;

use argon2::password_hash::rand_core::{OsRng, RngCore};
use sha2::{Digest, Sha256};
use sqlx::PgPool;

use permissions::{Permission, Role};

/// 32 random bytes from the OS, hex-encoded (64 chars). Used for session tokens and API keys.
pub fn random_token() -> String {
    let mut bytes = [0u8; 32];
    OsRng.fill_bytes(&mut bytes);
    hex(&bytes)
}

/// What we store instead of a session token or API key. A fast hash is fine here (unlike
/// passwords): the inputs are 256-bit random values, so there is nothing to brute-force.
pub fn sha256_hex(value: &str) -> String {
    hex(&Sha256::digest(value.as_bytes()))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// When nobody can manage users yet, create (or promote) `ADMIN_EMAIL` as an admin with
/// `ADMIN_PASSWORD`. Does nothing once an active admin exists.
pub async fn bootstrap_admin(db: &PgPool) {
    let (Ok(email), Ok(password)) = (
        std::env::var("ADMIN_EMAIL"),
        std::env::var("ADMIN_PASSWORD"),
    ) else {
        tracing::warn!("ADMIN_EMAIL / ADMIN_PASSWORD not set: skipping admin bootstrap");
        return;
    };

    let has_admin: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM users WHERE is_active AND role = ANY($1))",
    )
    .bind(Role::all_with(Permission::UsersWrite))
    .fetch_one(db)
    .await
    .expect("Failed to check for an admin");
    if has_admin {
        return;
    }

    password::validate(&password).expect("ADMIN_PASSWORD is too short");
    let hash = password::hash(password)
        .await
        .expect("Failed to hash ADMIN_PASSWORD");
    let email = email.trim().to_lowercase();
    sqlx::query(
        "INSERT INTO users (name, email, password_hash, role) VALUES ('Admin', $1, $2, $3)
         ON CONFLICT (lower(email)) DO UPDATE
         SET role = EXCLUDED.role, is_active = true, password_hash = EXCLUDED.password_hash",
    )
    .bind(&email)
    .bind(hash)
    .bind(Role::Admin)
    .execute(db)
    .await
    .expect("Failed to create the admin user");
    tracing::info!("No active admin found: {email} is now an admin (password from ADMIN_PASSWORD)");
}
