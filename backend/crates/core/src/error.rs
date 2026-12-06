use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
};

pub type AppResult<T> = Result<T, AppError>;

#[derive(Debug)]
pub enum AppError {
    /// 400 with a message meant for the user
    BadRequest(String),
    Unauthorized,
    Forbidden,
    NotFound,
    Conflict,
    Internal(String),
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        match self {
            AppError::BadRequest(msg) => (StatusCode::BAD_REQUEST, msg).into_response(),
            AppError::Unauthorized => (StatusCode::UNAUTHORIZED, "Not signed in").into_response(),
            AppError::Forbidden => (
                StatusCode::FORBIDDEN,
                "You don't have permission to do this",
            )
                .into_response(),
            AppError::NotFound => (StatusCode::NOT_FOUND, "Not found").into_response(),
            AppError::Conflict => (StatusCode::CONFLICT, "Already exists").into_response(),
            AppError::Internal(msg) => {
                tracing::error!("{msg}");
                StatusCode::INTERNAL_SERVER_ERROR.into_response()
            }
        }
    }
}

impl From<sqlx::Error> for AppError {
    fn from(e: sqlx::Error) -> Self {
        match &e {
            sqlx::Error::Database(db) if db.is_unique_violation() => AppError::Conflict,
            _ => AppError::Internal(e.to_string()),
        }
    }
}
