use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use serde_json::{Value, json};
use sqlx::PgPool;
use supplyloop::{MIGRATOR, api::router, state::AppState};
use tower::ServiceExt;
mod common;

// SL:HEALTH. Each run owns a fresh schema inside a dedicated local test database.
#[tokio::test]
async fn identity_migrations_and_health() {
    let db = common::TestDb::new().await;
    let pool = db.pool.clone();
    MIGRATOR.run(&pool).await.unwrap();
    MIGRATOR.run(&pool).await.unwrap();
    let applied: i64 = sqlx::query_scalar("SELECT count(*) FROM _sqlx_migrations WHERE success")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(applied, 2);
    verify_constraints(&pool).await;

    let app = router(AppState {
        pool: pool.clone(),
        origin: supplyloop::config::BrowserOrigin::parse("http://localhost:5173").unwrap(),
    });
    let probe = || Request::get("/health").body(Body::empty()).unwrap();
    let response = app.clone().oneshot(probe()).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let healthy_id = response.headers()["x-request-id"]
        .to_str()
        .unwrap()
        .to_owned();
    let body = to_bytes(response.into_body(), 4096).await.unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&body).unwrap(),
        json!({"status":"ok","database":"up"})
    );

    pool.close().await;
    let response = app.oneshot(probe()).await.unwrap();
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    let id = response.headers()["x-request-id"]
        .to_str()
        .unwrap()
        .to_owned();
    assert_ne!(id, healthy_id);
    let body = to_bytes(response.into_body(), 4096).await.unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&body).unwrap(),
        json!({"error":{
            "code":"DATABASE_UNAVAILABLE","message":"Database temporarily unavailable",
            "request_id":id,"details":{"database":"down"}
        }})
    );
    db.finish().await;
}

async fn rejected(pool: &PgPool, sql: &str, code: &str) {
    let error = sqlx::query(sql).execute(pool).await.unwrap_err();
    assert_eq!(
        error.as_database_error().unwrap().code().as_deref(),
        Some(code)
    );
}

async fn verify_constraints(pool: &PgPool) {
    sqlx::query("INSERT INTO organizations(name) VALUES ('North Depot'), ('South Depot')")
        .execute(pool)
        .await
        .unwrap();
    let user =
        "INSERT INTO users(email,password_hash) VALUES ('staff@example.test','test-fixture')";
    sqlx::query(user).execute(pool).await.unwrap();
    rejected(pool, user, "23505").await;
    rejected(
        pool,
        "INSERT INTO users(email,password_hash) VALUES (' Mixed@Example.Test ','test-fixture')",
        "23514",
    )
    .await;
    let membership = "INSERT INTO memberships SELECT o.id, u.id, 'staff' FROM organizations o CROSS JOIN users u WHERE o.name = 'North Depot'";
    sqlx::query(membership).execute(pool).await.unwrap();
    rejected(pool, membership, "23505").await;
    rejected(pool, "UPDATE memberships SET role = 'owner'", "23514").await;
    let session = "INSERT INTO sessions(token_hash,organization_id,user_id,expires_at)
        SELECT decode(repeat('ab',32),'hex'), o.id, u.id, now() + interval '1 hour'
        FROM organizations o CROSS JOIN users u WHERE o.name = 'North Depot'";
    rejected(
        pool,
        &session.replace("North Depot", "South Depot"),
        "23503",
    )
    .await;
    sqlx::query(session).execute(pool).await.unwrap();
    rejected(pool, session, "23505").await;
}
