use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};

use serde_json::{Value, json};

#[derive(Debug)]
pub struct LlmError {
    pub status: StatusCode,
    pub kind: &'static str,
    pub code: Option<&'static str>,
    pub message: String,
}

/// The message in a provider's error reply; Bedrock puts it at the top level
pub fn upstream_message(body: &str) -> Option<String> {
    let v = serde_json::from_str::<Value>(body).ok()?;
    let m = v["error"]["message"].as_str().or(v["message"].as_str());
    m.map(str::to_string)
}

impl LlmError {
    fn new(
        status: StatusCode,
        kind: &'static str,
        code: Option<&'static str>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            status,
            kind,
            code,
            message: message.into(),
        }
    }
    pub fn unauthorized(message: impl Into<String>) -> Self {
        Self::new(
            StatusCode::UNAUTHORIZED,
            "authentication_error",
            Some("invalid_api_key"),
            message,
        )
    }

    pub fn forbidden(message: impl Into<String>) -> Self {
        Self::new(StatusCode::FORBIDDEN, "permission_error", None, message)
    }

    pub fn model_not_allowed(model: &str) -> Self {
        Self::new(
            StatusCode::FORBIDDEN,
            "permission_error",
            Some("model_not_allowed"),
            format!("This API key may not use `{model}`"),
        )
    }

    pub fn budget_exceeded(message: impl Into<String>) -> Self {
        Self::new(
            StatusCode::TOO_MANY_REQUESTS,
            "insufficient_quota",
            Some("budget_exceeded"),
            message,
        )
    }

    pub fn rate_limited(message: impl Into<String>) -> Self {
        Self::new(
            StatusCode::TOO_MANY_REQUESTS,
            "rate_limit_error",
            Some("rate_limit_exceeded"),
            message,
        )
    }

    pub fn internal(e: impl std::fmt::Display) -> Self {
        tracing::error!("{e}");
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "api_error",
            None,
            "Internal error",
        )
    }

    pub fn invalid_request(message: impl Into<String>) -> Self {
        Self::new(
            StatusCode::BAD_REQUEST,
            "invalid_request_error",
            None,
            message,
        )
    }

    /// A guardrail refused the request
    pub fn guardrail(name: &str, why: &str) -> Self {
        Self::new(
            StatusCode::BAD_REQUEST,
            "invalid_request_error",
            Some("guardrail_violation"),
            format!("Blocked by guardrail `{name}`: {why}"),
        )
    }

    pub fn model_not_found(model: &str) -> Self {
        Self::new(
            StatusCode::NOT_FOUND,
            "invalid_request_error",
            Some("model_not_found"),
            format!("The model `{model}` does not exist or is disabled"),
        )
    }

    /// No provider could answer: timeouts, network errors, or every fallback failed
    pub fn unavailable(message: impl Into<String>) -> Self {
        Self::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "api_error",
            Some("provider_unavailable"),
            message,
        )
    }

    /// A provider's error, in our format. A provider 401/403 means our provider key is wrong:
    /// the caller gets a 502 without the provider's text, which can echo part of that key.
    pub fn from_upstream(status: u16, body: &str) -> Self {
        let message = upstream_message(body)
            .unwrap_or_else(|| format!("The provider returned HTTP {status}"));
        match status {
            401 | 403 => Self::new(
                StatusCode::BAD_GATEWAY,
                "api_error",
                Some("provider_auth_failed"),
                "The provider rejected the gateway's credentials: ask an admin to check its API key",
            ),
            429 => Self::rate_limited(message),
            400..=499 => Self::new(
                StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_REQUEST),
                "invalid_request_error",
                None,
                message,
            ),
            _ => Self::new(
                StatusCode::BAD_GATEWAY,
                "api_error",
                Some("provider_error"),
                message,
            ),
        }
    }
}

impl IntoResponse for LlmError {
    fn into_response(self) -> Response {
        let body = json!({
            "error": {
                "message": self.message,
                "type": self.kind,
                "param": null,
                "code": self.code,
            }
        });
        (self.status, Json(body)).into_response()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_upstream_maps_provider_errors() {
        let e = LlmError::from_upstream(400, r#"{"error":{"message":"max_tokens too large"}}"#);
        assert_eq!(
            (e.status, e.message.as_str()),
            (StatusCode::BAD_REQUEST, "max_tokens too large")
        );

        let e = LlmError::from_upstream(
            401,
            r#"{"error":{"message":"Incorrect API key sk-...abcd"}}"#,
        );
        assert_eq!(e.status, StatusCode::BAD_GATEWAY);
        assert!(!e.message.contains("sk-"));

        // Bedrock's shape
        let e = LlmError::from_upstream(400, r#"{"message":"Malformed input request"}"#);
        assert_eq!(e.message, "Malformed input request");

        assert_eq!(
            LlmError::from_upstream(429, "{}").status,
            StatusCode::TOO_MANY_REQUESTS
        );
        let e = LlmError::from_upstream(500, "<html>oops</html>");
        assert_eq!(
            (e.status, e.message.as_str()),
            (StatusCode::BAD_GATEWAY, "The provider returned HTTP 500")
        );
    }
}
