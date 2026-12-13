//! The dashboard's Playground: the `/v1` model list and chat for a signed-in user (checked by
//! the admin API), or with a virtual key pasted in to try it out

use axum::{
    Json,
    body::Bytes,
    response::{IntoResponse, Response},
};

use crate::{
    GatewayState,
    auth::{self, KeyContext},
    chat,
    error::LlmError,
    models,
};

/// Who's calling: a virtual key, or the signed-in user (`None` = the master key)
#[derive(Debug, PartialEq)]
pub enum Caller {
    Key(String),
    User(Option<i32>),
}

async fn key(state: &GatewayState, caller: Caller) -> Result<KeyContext, LlmError> {
    match caller {
        Caller::Key(key) => auth::authenticate(state, &key).await,
        Caller::User(None) => Ok(KeyContext::master()),
        Caller::User(Some(id)) => auth::for_user(state, id).await,
    }
}

/// The models the caller may use, as `/v1/models`
pub async fn models(state: GatewayState, caller: Caller) -> Response {
    let list = async { models::list(&state, &key(&state, caller).await?).await };
    list.await.map(Json).into_response()
}

/// A chat completion, as `/v1/chat/completions`
pub async fn chat(state: GatewayState, caller: Caller, body: Bytes) -> Response {
    let reply = async { chat::chat(&state, key(&state, caller).await?, body).await };
    reply.await.into_response()
}
