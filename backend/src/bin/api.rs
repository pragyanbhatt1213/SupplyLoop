use sqlx::postgres::PgPoolOptions;
use std::process::ExitCode;
use supplyloop::{MIGRATOR, api::router, config::Config, state::AppState};
use tokio::{net::TcpListener, signal, time::timeout};

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .json()
        .with_max_level(tracing::Level::INFO)
        .init();
    if let Err(message) = run().await {
        tracing::error!(reason = %message, "API stopped");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

async fn run() -> Result<(), String> {
    let config = Config::load().map_err(|e| e.to_string())?;
    let pool = timeout(config.startup_timeout, async {
        let pool = PgPoolOptions::new()
            .max_connections(config.max_connections)
            .acquire_timeout(config.acquire_timeout)
            .connect_with(config.database)
            .await
            .map_err(
                |_| "could not connect to PostgreSQL (check DATABASE_URL and server availability)",
            )?;
        MIGRATOR
            .run(&pool)
            .await
            .map_err(|_| "identity migration failed (check permissions and migration history)")?;
        Ok::<_, &str>(pool)
    })
    .await
    .map_err(|_| "database startup timed out")??;
    let listener = TcpListener::bind(config.bind)
        .await
        .map_err(|e| format!("could not bind API_BIND: {e}"))?;
    tracing::info!(address = %listener.local_addr().map_err(|e| e.to_string())?, "API listening");
    axum::serve(
        listener,
        router(AppState {
            pool: pool.clone(),
            origin: config.browser_origin,
        }),
    )
    .with_graceful_shutdown(shutdown())
    .await
    .map_err(|e| e.to_string())?;
    pool.close().await;
    Ok(())
}

async fn shutdown() {
    #[cfg(unix)]
    {
        let mut terminate = signal::unix::signal(signal::unix::SignalKind::terminate())
            .expect("install SIGTERM handler");
        tokio::select! { _ = signal::ctrl_c() => {}, _ = terminate.recv() => {} }
    }
    #[cfg(not(unix))]
    signal::ctrl_c().await.expect("install Ctrl-C handler");
}
