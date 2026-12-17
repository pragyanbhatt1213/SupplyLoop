mod common;

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{HeaderMap, Request},
};
use common::TestDb;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use supplyloop::{
    MIGRATOR, api::router, config::BrowserOrigin, identity::seed::seed_demo, state::AppState,
};
use tower::ServiceExt;

const ORIGIN: &str = "https://app.example.test";
const PASSWORD: &str = "fictional password only";
async fn setup() -> (TestDb, Router) {
    let db = TestDb::new().await;
    MIGRATOR.run(&db.pool).await.unwrap();
    let app = router(AppState {
        pool: db.pool.clone(),
        origin: BrowserOrigin::parse(ORIGIN).unwrap(),
    });
    (db, app)
}
struct Reply {
    body: Value,
    headers: HeaderMap,
}
impl Reply {
    fn cookie(&self) -> &str {
        self.headers["set-cookie"]
            .to_str()
            .unwrap()
            .split(';')
            .next()
            .unwrap()
    }
    fn csrf(&self) -> &str {
        self.body["csrf_token"].as_str().unwrap()
    }
}
async fn send(app: &Router, req: axum::http::request::Builder, body: Value, status: u16) -> Reply {
    let req = req
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status().as_u16(), status);
    let headers = res.headers().clone();
    let bytes = to_bytes(res.into_body(), 16384).await.unwrap();
    let body: Value = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    };
    if status >= 400 {
        assert_eq!(
            body["error"]["request_id"],
            headers["x-request-id"].to_str().unwrap()
        );
    }
    Reply { body, headers }
}
fn post(path: &str) -> axum::http::request::Builder {
    Request::post(path).header("origin", ORIGIN)
}
fn credentials(email: &str) -> Value {
    json!({"email":email,"password":PASSWORD})
}
async fn register(app: &Router, email: &str, name: &str, status: u16) -> Reply {
    let mut data = credentials(email);
    data["organization_name"] = json!(name);
    send(app, post("/api/auth/register"), data, status).await
}
async fn counts(db: &TestDb) -> (i64, i64, i64, i64) {
    sqlx::query_as("SELECT (SELECT count(*) FROM organizations),(SELECT count(*) FROM users),(SELECT count(*) FROM memberships),(SELECT count(*) FROM sessions)").fetch_one(&db.pool).await.unwrap()
}

#[tokio::test]
async fn registration_rolls_back_and_refuses_supplied_authority() {
    let (db, app) = setup().await;
    let admin = register(&app, "  Owner@Example.test ", "Retail", 201).await;
    assert_eq!(admin.body["role"], "admin");
    assert_eq!(admin.body["user"]["email"], "owner@example.test");
    let duplicate = register(&app, "OWNER@example.test", "Orphan", 409).await;
    assert_eq!(duplicate.body["error"]["code"], "EMAIL_UNAVAILABLE");
    let mut forged = credentials("other@example.test");
    forged["organization_name"] = json!("Workshop");
    forged["organization_id"] = admin.body["organization"]["id"].clone();
    forged["role"] = json!("admin");
    send(&app, post("/api/auth/register"), forged, 422).await;
    assert_eq!(counts(&db).await, (1, 1, 1, 1));
    db.finish().await;
}

#[tokio::test]
async fn session_bootstrap_origin_csrf_expiry_and_logout() {
    let (db, app) = setup().await;
    let path = "/api/auth/login";
    let email = "staff@example.test";
    let admin = register(&app, email, "Retail", 201).await;
    for origin in [None, Some("null"), Some("https://app.example.test.other")] {
        let mut req = Request::post(path);
        if let Some(value) = origin {
            req = req.header("origin", value);
        }
        let reply = send(&app, req, credentials(email), 403).await;
        assert_eq!(reply.body["error"]["code"], "ORIGIN_DENIED");
    }
    for data in [
        json!({"email":email,"password":"wrong"}),
        credentials("missing@example.test"),
    ] {
        let reply = send(&app, post(path), data, 401).await;
        assert_eq!(reply.body["error"]["code"], "INVALID_CREDENTIALS");
        assert_eq!(reply.body["error"]["message"], "Invalid email or password");
    }
    let login = send(&app, post(path), credentials(email), 200).await;
    let cookie = login.headers["set-cookie"].to_str().unwrap();
    for attr in [
        "HttpOnly",
        "SameSite=Lax",
        "Max-Age=28800",
        "Path=/api",
        "Secure",
    ] {
        assert!(cookie.split("; ").any(|s| s == attr));
    }
    let digest = Sha256::digest(login.cookie().split_once('=').unwrap().1.as_bytes()).to_vec();
    let saved: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM sessions WHERE token_hash=$1)")
            .bind(&digest)
            .fetch_one(&db.pool)
            .await
            .unwrap();
    assert!(saved);
    assert!(login.csrf() != admin.csrf());
    let me = send(
        &app,
        Request::get("/api/auth/me").header("cookie", login.cookie()),
        Value::Null,
        200,
    )
    .await;
    assert!(me.body == login.body);
    send(&app, Request::get("/api/auth/me"), Value::Null, 401).await;
    let logout = "/api/auth/logout";
    for token in [None, Some(admin.csrf())] {
        let mut req = post(logout).header("cookie", login.cookie());
        if let Some(value) = token {
            req = req.header("x-csrf-token", value);
        }
        assert_eq!(
            send(&app, req, Value::Null, 403).await.body["error"]["code"],
            "INVALID_CSRF"
        );
    }
    let ended = send(
        &app,
        post(logout)
            .header("cookie", login.cookie())
            .header("x-csrf-token", login.csrf()),
        Value::Null,
        204,
    )
    .await;
    assert!(
        ended.headers["set-cookie"]
            .to_str()
            .unwrap()
            .contains("Max-Age=0")
    );
    send(
        &app,
        Request::get("/api/auth/me").header("cookie", login.cookie()),
        Value::Null,
        401,
    )
    .await;
    sqlx::query(
        "UPDATE sessions SET created_at=now()-interval '2 days',expires_at=now()-interval '1 day'",
    )
    .execute(&db.pool)
    .await
    .unwrap();
    send(
        &app,
        Request::get("/api/auth/me").header("cookie", admin.cookie()),
        Value::Null,
        401,
    )
    .await;
    db.finish().await;
}

#[tokio::test]
async fn staff_login_and_admin_boundaries() {
    let (db, app) = setup().await;
    let admin = register(&app, "owner@retail.test", "Retail", 201).await;
    let fleet = register(&app, "owner@fleet.test", "Workshop", 201).await;
    let staff_email = "staff@retail.test";
    let create = || {
        post("/api/users")
            .header("cookie", admin.cookie())
            .header("x-csrf-token", admin.csrf())
    };
    let mut forged = credentials(staff_email);
    forged["role"] = json!("admin");
    forged["organization_id"] = fleet.body["organization"]["id"].clone();
    send(&app, create(), forged, 422).await;
    let staff = send(
        &app,
        create().header(
            "x-organization-id",
            fleet.body["organization"]["id"].as_str().unwrap(),
        ),
        credentials(staff_email),
        201,
    )
    .await;
    assert_eq!(staff.body["role"], "staff");
    let login = send(&app, post("/api/auth/login"), credentials(staff_email), 200).await;
    assert_eq!(login.body["organization"], admin.body["organization"]);
    println!(
        "POST /api/auth/login 200 request_id={}",
        login.headers["x-request-id"].to_str().unwrap()
    );
    let denied = send(
        &app,
        Request::get("/api/users")
            .header("cookie", login.cookie())
            .header("x-role", "admin"),
        Value::Null,
        403,
    )
    .await;
    assert_eq!(denied.body["error"]["code"], "FORBIDDEN");
    println!(
        "GET /api/users 403 FORBIDDEN request_id={}",
        denied.headers["x-request-id"].to_str().unwrap()
    );
    send(
        &app,
        post("/api/users")
            .header("cookie", login.cookie())
            .header("x-csrf-token", login.csrf()),
        credentials("additional@example.test"),
        403,
    )
    .await;
    let path = format!("/api/users/{}", staff.body["id"].as_str().unwrap());
    send(
        &app,
        Request::get(&path).header("cookie", login.cookie()),
        Value::Null,
        403,
    )
    .await;
    let foreign_path = format!("/api/users/{}", fleet.body["user"]["id"].as_str().unwrap());
    send(
        &app,
        Request::get(foreign_path).header("cookie", login.cookie()),
        Value::Null,
        404,
    )
    .await;
    send(
        &app,
        Request::get(&path).header("cookie", fleet.cookie()),
        Value::Null,
        404,
    )
    .await;
    assert_eq!(
        send(
            &app,
            Request::get(&path).header("cookie", admin.cookie()),
            Value::Null,
            200
        )
        .await
        .body,
        staff.body
    );
    let list = send(
        &app,
        Request::get("/api/users").header("cookie", fleet.cookie()),
        Value::Null,
        200,
    )
    .await;
    assert_eq!(list.body["total"], 1);
    assert_eq!(list.body["items"][0]["email"], "owner@fleet.test");
    sqlx::query("UPDATE memberships SET role='staff' WHERE user_id=$1::text::uuid")
        .bind(admin.body["user"]["id"].as_str().unwrap())
        .execute(&db.pool)
        .await
        .unwrap();
    send(
        &app,
        Request::get("/api/users").header("cookie", admin.cookie()),
        Value::Null,
        403,
    )
    .await;
    sqlx::query("DELETE FROM memberships WHERE user_id=$1::text::uuid")
        .bind(staff.body["id"].as_str().unwrap())
        .execute(&db.pool)
        .await
        .unwrap();
    send(
        &app,
        Request::get("/api/auth/me").header("cookie", login.cookie()),
        Value::Null,
        401,
    )
    .await;
    db.finish().await;
}

#[tokio::test]
async fn demo_seed_is_repeatable() {
    let (db, app) = setup().await;
    for _ in 0..2 {
        seed_demo(
            &db.pool,
            std::array::from_fn(|i| format!("fictional pass {i}")),
        )
        .await
        .unwrap();
    }
    assert_eq!(counts(&db).await, (2, 4, 4, 0));
    for (i, address) in [
        "admin@loomlane.example",
        "staff@loomlane.example",
        "admin@juniperfleet.example",
        "staff@juniperfleet.example",
    ]
    .into_iter()
    .enumerate()
    {
        let login = send(
            &app,
            post("/api/auth/login"),
            json!({"email":address,"password":format!("fictional pass {i}")}),
            200,
        )
        .await;
        assert_eq!(
            login.body["role"],
            if i % 2 == 0 { "admin" } else { "staff" }
        );
        assert_eq!(
            login.body["organization"]["name"],
            if i < 2 {
                "Loom Lane Fashion"
            } else {
                "Juniper Fleet Workshop"
            }
        );
    }
    db.finish().await;
}
