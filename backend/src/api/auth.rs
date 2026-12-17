use super::RequestId;
use crate::{
    error::ApiError,
    identity::{self, Bootstrap, Token},
    state::AppState,
};
use axum::{
    Extension, Json, Router,
    body::Body,
    extract::{
        DefaultBodyLimit, Path, Query, Request, State,
        rejection::{JsonRejection, PathRejection, QueryRejection},
    },
    http::{HeaderMap, HeaderValue, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Credentials {
    email: String,
    password: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Registration {
    organization_name: String,
    email: String,
    password: String,
}

pub(super) fn routes(state: AppState) -> Router<AppState> {
    let private = Router::new()
        .route("/auth/me", get(me))
        .route("/auth/logout", post(logout))
        .route("/users", get(list_users).post(create_staff))
        .route("/users/{id}", get(get_user))
        .route_layer(middleware::from_fn_with_state(state.clone(), authenticate));
    Router::new()
        .merge(private)
        .route("/auth/login", post(login))
        .route("/auth/register", post(register))
        .layer(DefaultBodyLimit::max(8192))
        .layer(middleware::from_fn_with_state(state, check_origin))
}

async fn check_origin(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    req: Request,
    next: Next,
) -> Response {
    let mut origins = req.headers().get_all(header::ORIGIN).iter();
    if req.method() == axum::http::Method::POST
        && (origins.next().and_then(|v| v.to_str().ok()) != Some(state.origin.as_str())
            || origins.next().is_some())
    {
        return ApiError::Origin.response(id.0);
    }
    next.run(req).await
}

fn session_token(headers: &HeaderMap) -> Result<Token, ApiError> {
    let mut found = None;
    for header in headers.get_all(header::COOKIE) {
        for cookie in header.to_str().map_err(|_| ApiError::Session)?.split(';') {
            if let Some(value) = cookie.trim().strip_prefix("supplyloop_session=") {
                if found.is_some() {
                    return Err(ApiError::Session);
                }
                found = Some(Token::parse(value)?);
            }
        }
    }
    found.ok_or(ApiError::Session)
}

async fn authenticate(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    mut req: Request,
    next: Next,
) -> Response {
    let headers = req.headers();
    let mutation = req.method() == axum::http::Method::POST;
    let verified: Result<_, ApiError> = async {
        let token = session_token(headers)?;
        let actor = identity::context(&mut *state.pool.acquire().await?, &token).await?;
        if mutation {
            token.verify_csrf(
                headers
                    .get("x-csrf-token")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or(""),
            )?;
        }
        Ok((token, actor))
    }
    .await;
    match verified {
        Ok((token, actor)) => {
            req.extensions_mut().insert(token);
            req.extensions_mut().insert(actor);
            next.run(req).await
        }
        Err(e) => e.response(id.0),
    }
}

fn payload<T>(body: Result<Json<T>, JsonRejection>) -> Result<T, ApiError> {
    body.map(|v| v.0).map_err(|_| ApiError::Invalid)
}
fn respond<T: Serialize>(
    id: RequestId,
    status: StatusCode,
    result: Result<T, ApiError>,
) -> Response {
    match result {
        Ok(value) => (status, Json(value)).into_response(),
        Err(e) => e.response(id.0),
    }
}
fn cookie(state: &AppState, value: &str, seconds: i32) -> HeaderValue {
    let secure = if state.origin.secure() {
        "; Secure"
    } else {
        ""
    };
    format!(
        "supplyloop_session={value}; Path=/api; Max-Age={seconds}; HttpOnly; SameSite=Lax{secure}"
    )
    .parse()
    .expect("server-generated cookie")
}
fn signed_in(
    state: &AppState,
    id: RequestId,
    status: StatusCode,
    result: Result<(Bootstrap, Token), ApiError>,
) -> Response {
    match result {
        Ok((actor, token)) => {
            let mut response = (status, Json(actor)).into_response();
            response.headers_mut().insert(
                header::SET_COOKIE,
                cookie(state, token.cookie_value(), identity::SESSION_SECONDS),
            );
            response
        }
        Err(e) => e.response(id.0),
    }
}

// SL:AUTH
async fn login(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    body: Result<Json<Credentials>, JsonRejection>,
) -> Response {
    let result = async {
        let data = payload(body)?;
        identity::login(&state.pool, data.email, data.password).await
    }
    .await;
    signed_in(&state, id, StatusCode::OK, result)
}
async fn register(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    body: Result<Json<Registration>, JsonRejection>,
) -> Response {
    let result = async {
        let data = payload(body)?;
        identity::register(
            &state.pool,
            data.organization_name,
            data.email,
            data.password,
        )
        .await
    }
    .await;
    signed_in(&state, id, StatusCode::CREATED, result)
}
async fn me(Extension(actor): Extension<Bootstrap>) -> Json<Bootstrap> {
    Json(actor)
}
async fn logout(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    Extension(token): Extension<Token>,
) -> Response {
    match identity::logout(&state.pool, &token).await {
        Ok(()) => {
            let mut response = Response::new(Body::empty());
            *response.status_mut() = StatusCode::NO_CONTENT;
            response
                .headers_mut()
                .insert(header::SET_COOKIE, cookie(&state, "", 0));
            response
        }
        Err(e) => e.response(id.0),
    }
}

// SL:USERS
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pagination {
    page: Option<i64>,
    page_size: Option<i64>,
}
async fn list_users(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    Extension(token): Extension<Token>,
    query: Result<Query<Pagination>, QueryRejection>,
) -> Response {
    let result = async {
        let Query(q) = query.map_err(|_| ApiError::Invalid)?;
        identity::users::list(
            &state.pool,
            &token,
            q.page.unwrap_or(1),
            q.page_size.unwrap_or(25),
        )
        .await
    }
    .await;
    respond(id, StatusCode::OK, result)
}
async fn get_user(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    Extension(token): Extension<Token>,
    path: Result<Path<Uuid>, PathRejection>,
) -> Response {
    let result = async {
        let Path(user) = path.map_err(|_| ApiError::Invalid)?;
        identity::users::get(&state.pool, &token, user).await
    }
    .await;
    respond(id, StatusCode::OK, result)
}
async fn create_staff(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    Extension(token): Extension<Token>,
    body: Result<Json<Credentials>, JsonRejection>,
) -> Response {
    let result = async {
        let data = payload(body)?;
        identity::users::create(&state.pool, &token, data.email, data.password).await
    }
    .await;
    respond(id, StatusCode::CREATED, result)
}
