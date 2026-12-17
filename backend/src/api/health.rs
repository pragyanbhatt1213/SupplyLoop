use super::RequestId;
use crate::{error::ApiError, state::AppState};
use axum::{
    Extension, Json,
    extract::State,
    response::{IntoResponse, Response},
};
use serde::Serialize;
use std::time::Duration;

#[derive(Serialize)]
struct Health {
    status: &'static str,
    database: &'static str,
}

// SL:HEALTH
pub(super) async fn health(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
) -> Response {
    let probe = sqlx::query_scalar::<_, i32>("SELECT 1").fetch_one(&state.pool);
    match tokio::time::timeout(Duration::from_secs(2), probe).await {
        Ok(Ok(1)) => Json(Health {
            status: "ok",
            database: "up",
        })
        .into_response(),
        _ => ApiError::Database.response(id.0),
    }
}
