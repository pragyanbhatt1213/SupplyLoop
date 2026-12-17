use sqlx::postgres::PgPoolOptions;
use supplyloop::{
    MIGRATOR,
    config::Config,
    identity::seed::{PASSWORD_VARS, seed_demo},
};

#[tokio::main]
async fn main() -> Result<(), &'static str> {
    let config = Config::load().map_err(|_| "invalid local configuration")?;
    if !matches!(
        config.database.get_host(),
        "localhost" | "127.0.0.1" | "::1"
    ) || config.database.get_database() != Some("supplyloop_dev")
    {
        return Err("demo seeding requires a loopback supplyloop_dev database");
    }
    let mut passwords = [String::new(), String::new(), String::new(), String::new()];
    for (slot, key) in passwords.iter_mut().zip(PASSWORD_VARS) {
        *slot = std::env::var(key).map_err(|_| key)?;
    }
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .acquire_timeout(config.acquire_timeout)
        .connect_with(config.database)
        .await
        .map_err(|_| "database unavailable")?;
    MIGRATOR.run(&pool).await.map_err(|_| "migration failed")?;
    seed_demo(&pool, passwords).await?;
    println!("Demo organizations and accounts are ready.");
    Ok(())
}
