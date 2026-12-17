use crate::config::BrowserOrigin;
use sqlx::PgPool;

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub origin: BrowserOrigin,
}
