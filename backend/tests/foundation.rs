use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use serde_json::{Value, json};
use sqlx::{
    PgPool,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use supplyloop::{MIGRATOR, api::router, state::AppState};
use tower::ServiceExt;
use uuid::Uuid;

// SL:HEALTH. Each run owns a fresh schema inside a dedicated local test database.
#[tokio::test]
async fn identity_migrations_and_health() {
    let url = std::env::var("TEST_DATABASE_URL")
        .expect("set TEST_DATABASE_URL to a local supplyloop_test database");
    let options: PgConnectOptions = url.parse().expect("invalid TEST_DATABASE_URL");
    assert_eq!(options.get_database(), Some("supplyloop_test"));
    assert!(matches!(
        options.get_host(),
        "localhost" | "127.0.0.1" | "::1"
    ));
    let admin = PgPoolOptions::new()
        .max_connections(1)
        .connect_with(options.clone())
        .await
        .unwrap();
    let schema = format!("phase0_{}", Uuid::new_v4().simple());
    sqlx::query(&format!("CREATE SCHEMA {schema}"))
        .execute(&admin)
        .await
        .unwrap();
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .connect_with(options.options([("search_path", schema.as_str())]))
        .await
        .unwrap();
    MIGRATOR.run(&pool).await.unwrap();
    MIGRATOR.run(&pool).await.unwrap();
    let applied: i64 = sqlx::query_scalar("SELECT count(*) FROM _sqlx_migrations WHERE success")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(applied, 1);
    verify_constraints(&pool).await;

    let app = router(AppState { pool: pool.clone() });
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
    sqlx::query(&format!("DROP SCHEMA {schema} CASCADE"))
        .execute(&admin)
        .await
        .unwrap();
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
