//! The Playground: chat with the catalog from the dashboard (see `ullm_gateway::playground`)

use axum::{Extension, body::Bytes, http::HeaderMap, response::Response};
use ullm_core::{error::AppResult, permissions::Permission};
use ullm_gateway::{
    GatewayState,
    playground::{self, Caller},
};

use crate::auth::Principal;

/// A virtual key pasted in (`x-api-key`) to try it; otherwise the signed-in user
fn caller(p: &Principal, headers: &HeaderMap) -> AppResult<Caller> {
    let key = headers
        .get("x-api-key")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|k| !k.is_empty());
    match key {
        Some(key) => Ok(Caller::Key(key.into())),
        None => {
            p.require(Permission::ModelsUse)?;
            Ok(Caller::User(p.user_id))
        }
    }
}

/// Models you (or the key in `x-api-key`) may use, as `/v1/models`
#[utoipa::path(get, path = "/api/v1/playground/models", tag = "playground",
    params(("x-api-key" = Option<String>, Header, description = "A virtual key to try; omit to use your own access")),
    responses((status = 200, description = "OpenAI model list"),
              (status = 403, description = "Needs `models:use`, or the key may not call models")))]
pub async fn models(
    Extension(gw): Extension<GatewayState>,
    p: Principal,
    headers: HeaderMap,
) -> AppResult<Response> {
    Ok(playground::models(gw, caller(&p, &headers)?).await)
}

/// Chat as yourself (or with the key in `x-api-key`), as `/v1/chat/completions`
#[utoipa::path(post, path = "/api/v1/playground/chat/completions", tag = "playground",
    params(("x-api-key" = Option<String>, Header, description = "A virtual key to try; omit to use your own access")),
    request_body(content = Object, description = "OpenAI chat completion request"),
    responses((status = 200, description = "`chat.completion` JSON or a `text/event-stream`. Headers `x-ullm-model` and `x-ullm-provider` say what answered, `x-ullm-guardrails` which guardrails ran; `usage.cost` is in USD"),
              (status = 403, description = "Needs `models:use`, or the key may not use the model")))]
pub async fn chat(
    Extension(gw): Extension<GatewayState>,
    p: Principal,
    headers: HeaderMap,
    body: Bytes,
) -> AppResult<Response> {
    Ok(playground::chat(gw, caller(&p, &headers)?, body).await)
}

#[cfg(test)]
mod tests {
    use ullm_core::permissions::Role;

    use super::*;

    #[test]
    fn chats_as_the_pasted_key_or_as_yourself() {
        let p = |role| Principal {
            user_id: Some(5),
            role,
        };
        let with_key = |key: &str| {
            HeaderMap::from_iter([("x-api-key".parse().unwrap(), key.parse().unwrap())])
        };
        let none = HeaderMap::new();
        assert_eq!(
            caller(&p(Role::InternalUser), &none).ok(),
            Some(Caller::User(Some(5)))
        );
        // Read-only users can't call models as themselves, but can try a key they hold
        assert!(caller(&p(Role::InternalUserViewer), &none).is_err());
        assert_eq!(
            caller(&p(Role::InternalUserViewer), &with_key(" sk-1 ")).ok(),
            Some(Caller::Key("sk-1".into()))
        );
        assert_eq!(
            caller(&p(Role::InternalUser), &with_key(" ")).ok(),
            Some(Caller::User(Some(5)))
        );
        let master = Principal {
            user_id: None,
            role: Role::ProxyAdmin,
        };
        assert_eq!(caller(&master, &none).ok(), Some(Caller::User(None)));
    }
}
