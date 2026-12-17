mod auth;
mod health;

use crate::{error::ApiError, state::AppState};
use axum::{
    Extension, Router,
    extract::Request,
    http::HeaderValue,
    middleware::{self, Next},
    response::Response,
    routing::get,
};
use tower_http::trace::{DefaultOnResponse, TraceLayer};
use tracing::Level;
use uuid::Uuid;

#[derive(Clone)]
struct RequestId(String);

pub fn router(state: AppState) -> Router {
    Router::new()
        .nest("/api", auth::routes(state.clone()))
        .route("/health", get(health::health))
        .fallback(|Extension(id): Extension<RequestId>| async move { ApiError::NotFound.response(id.0) })
        .method_not_allowed_fallback(|Extension(id): Extension<RequestId>| async move { ApiError::Method.response(id.0) })
        .layer(TraceLayer::new_for_http()
            .make_span_with(|req: &Request| tracing::info_span!("http", method = %req.method(), request_id = %req.extensions().get::<RequestId>().expect("request ID layer runs first").0))
            .on_response(DefaultOnResponse::new().level(Level::INFO)))
        .layer(middleware::from_fn(assign_request_id))
        .with_state(state)
}

async fn assign_request_id(mut req: Request, next: Next) -> Response {
    let id = Uuid::new_v4().to_string();
    let header = HeaderValue::from_str(&id).expect("UUID is a valid header");
    req.extensions_mut().insert(RequestId(id));
    let mut response = next.run(req).await;
    response
        .headers_mut()
        .insert("cache-control", HeaderValue::from_static("no-store"));
    response.headers_mut().insert("x-request-id", header);
    response
}
