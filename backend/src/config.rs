use sqlx::postgres::PgConnectOptions;
use std::{env, net::SocketAddr, time::Duration};
use thiserror::Error;

pub struct Config {
    pub bind: SocketAddr,
    pub database: PgConnectOptions,
    pub max_connections: u32,
    pub acquire_timeout: Duration,
    pub startup_timeout: Duration,
}

#[derive(Debug, Error)]
#[error("{0}")]
pub struct ConfigError(&'static str);

impl Config {
    pub fn load() -> Result<Self, ConfigError> {
        match dotenvy::dotenv() {
            Ok(_) => (),
            Err(dotenvy::Error::Io(err)) if err.kind() == std::io::ErrorKind::NotFound => (),
            Err(_) => return Err(ConfigError("cannot read or parse .env")),
        }
        Self::parse(|key| match env::var(key) {
            Ok(value) => Ok(Some(value)),
            Err(env::VarError::NotPresent) => Ok(None),
            Err(_) => Err(ConfigError("environment setting must be Unicode")),
        })
    }

    fn parse(
        get: impl Fn(&str) -> Result<Option<String>, ConfigError>,
    ) -> Result<Self, ConfigError> {
        let url = get("DATABASE_URL")?.ok_or(ConfigError("DATABASE_URL is required"))?;
        if !(url.starts_with("postgres://") || url.starts_with("postgresql://")) {
            return Err(ConfigError("DATABASE_URL must be a PostgreSQL URL"));
        }
        let database = url
            .parse()
            .map_err(|_| ConfigError("invalid DATABASE_URL"))?;
        let bind = get("API_BIND")?
            .as_deref()
            .unwrap_or("127.0.0.1:8080")
            .parse()
            .map_err(|_| ConfigError("API_BIND must be an IP address and port"))?;
        let max_connections = get("DB_MAX_CONNECTIONS")?
            .as_deref()
            .unwrap_or("10")
            .parse()
            .ok()
            .filter(|n| (1..=100).contains(n))
            .ok_or(ConfigError("DB_MAX_CONNECTIONS must be between 1 and 100"))?;
        Ok(Self {
            bind,
            database,
            max_connections,
            acquire_timeout: Duration::from_secs(3),
            startup_timeout: Duration::from_secs(30),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_settings_without_echoing_secrets() {
        let parse = |url: &str, bind: &str, limit: &str| {
            Config::parse(|key| {
                Ok(Some(
                    match key {
                        "DATABASE_URL" => url,
                        "API_BIND" => bind,
                        _ => limit,
                    }
                    .to_owned(),
                ))
            })
        };
        let url = "postgres://localhost/example";
        assert!(parse(url, "127.0.0.1:8080", "10").is_ok());
        assert!(parse(url, "localhost", "10").is_err());
        assert!(parse(url, "127.0.0.1:8080", "0").is_err());
        assert_eq!(
            parse("private-value", "127.0.0.1:8080", "10")
                .err()
                .unwrap()
                .to_string(),
            "DATABASE_URL must be a PostgreSQL URL"
        );
        assert!(Config::parse(|_| Ok(None)).is_err());
    }
}
