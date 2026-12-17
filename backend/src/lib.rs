pub mod api;
pub mod config;
mod error;
pub mod state;

pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!();
