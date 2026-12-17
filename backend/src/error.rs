use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde_json::json;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ApiError {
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
