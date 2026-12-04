use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::auth::permissions::{Permission, Role};

#[derive(sqlx::FromRow, Serialize, ToSchema)]
pub struct User {
    pub id: i32,
    pub name: String,
    pub email: String,
    pub role: Role,
    pub is_active: bool,
    pub created_at: DateTime<Utc>,
}

#[derive(Deserialize, ToSchema)]
pub struct NewUser {
    pub name: String,
    #[schema(example = "jane@company.com")]
    pub email: String,
    /// At least 12 characters
    pub password: String,
    pub role: Role,
}

/// Fields to change; omitted fields stay as they are
#[derive(Deserialize, ToSchema)]
pub struct UpdateUser {
    pub role: Option<Role>,
    pub is_active: Option<bool>,
}

#[derive(Deserialize, ToSchema)]
pub struct LoginRequest {
    #[schema(example = "admin@company.com")]
    pub email: String,
    pub password: String,
}

#[derive(Deserialize, ToSchema)]
pub struct ChangePassword {
    pub current_password: String,
    /// At least 12 characters
    pub new_password: String,
}

/// The signed-in user and everything their role allows
#[derive(Serialize, ToSchema)]
pub struct Me {
    pub id: i32,
    pub name: String,
    pub email: String,
    pub role: Role,
    pub permissions: Vec<Permission>,
}

impl Me {
    pub fn new(id: i32, name: String, email: String, role: Role) -> Self {
        Self {
            id,
            name,
            email,
            role,
            permissions: role.permissions().to_vec(),
        }
    }
}

#[derive(sqlx::FromRow, Serialize, ToSchema)]
pub struct ApiKey {
    pub id: i64,
    pub user_id: i32,
    /// Only set when listing everyone's keys
    pub owner_email: Option<String>,
    pub name: String,
    #[schema(example = "sk-ullm-ab12")]
    pub key_prefix: String,
    pub created_at: DateTime<Utc>,
    pub last_used_at: Option<DateTime<Utc>>,
    pub expires_at: Option<DateTime<Utc>>,
    pub revoked_at: Option<DateTime<Utc>>,
}

#[derive(Deserialize, ToSchema)]
pub struct NewApiKey {
    pub name: String,
}

#[derive(Serialize, ToSchema)]
pub struct CreatedApiKey {
    /// The full key. Returned only here, once: the server keeps just its hash.
    pub key: String,
    pub api_key: ApiKey,
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct KeysQuery {
    /// `mine` lists only your own keys, even if you may see everyone's
    #[param(inline)]
    pub scope: Option<KeyScope>,
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum KeyScope {
    Mine,
}

/// OpenAI-compatible model list
#[derive(Serialize, ToSchema)]
pub struct ModelList {
    #[schema(example = "list")]
    pub object: &'static str,
    pub data: Vec<Model>,
}

/// One model (none yet: the list fills in once model providers are configured)
#[derive(Serialize, ToSchema)]
pub struct Model {
    pub id: String,
    pub object: &'static str,
    pub created: i64,
    pub owned_by: String,
}
