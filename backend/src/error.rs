use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde_json::json;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ApiError {
    #[error("Concurrent database change; please retry")]
    TransactionConflict,
    #[error("Invalid email or password")]
    Login,
    #[error("Sign in required")]
    Session,
    #[error("Administrator access required")]
    Forbidden,
    #[error("Request origin is not allowed")]
    Origin,
    #[error("Invalid CSRF token")]
    Csrf,
    #[error("Invalid request fields")]
    Invalid,
    #[error("Email is unavailable")]
    Conflict,
    #[error("Password service temporarily unavailable")]
    Busy,
    #[error("Database temporarily unavailable")]
    Database,
    #[error("Route not found")]
    NotFound,
    #[error("Method not allowed")]
    Method,
}

impl ApiError {
    pub fn response(self, request_id: String) -> Response {
        let (status, code, details) = match self {
            Self::TransactionConflict => (
                StatusCode::SERVICE_UNAVAILABLE,
                "TRANSACTION_CONFLICT",
                json!({}),
            ),
            Self::Login => (StatusCode::UNAUTHORIZED, "INVALID_CREDENTIALS", json!({})),
            Self::Session => (StatusCode::UNAUTHORIZED, "UNAUTHENTICATED", json!({})),
            Self::Forbidden => (StatusCode::FORBIDDEN, "FORBIDDEN", json!({})),
            Self::Origin => (StatusCode::FORBIDDEN, "ORIGIN_DENIED", json!({})),
            Self::Csrf => (StatusCode::FORBIDDEN, "INVALID_CSRF", json!({})),
            Self::Invalid => (
                StatusCode::UNPROCESSABLE_ENTITY,
                "INVALID_FIELDS",
                json!({}),
            ),
            Self::Conflict => (StatusCode::CONFLICT, "EMAIL_UNAVAILABLE", json!({})),
            Self::Busy => (StatusCode::SERVICE_UNAVAILABLE, "AUTH_BUSY", json!({})),
            Self::Database => (
                StatusCode::SERVICE_UNAVAILABLE,
                "DATABASE_UNAVAILABLE",
                json!({"database":"down"}),
            ),
            Self::NotFound => (StatusCode::NOT_FOUND, "NOT_FOUND", json!({})),
            Self::Method => (
                StatusCode::METHOD_NOT_ALLOWED,
                "METHOD_NOT_ALLOWED",
                json!({}),
            ),
        };
        (status, Json(json!({"error": {"code": code, "message": self.to_string(), "request_id": request_id, "details": details}}))).into_response()
    }
}
