use sqlx::postgres::PgConnectOptions;
use std::{env, net::SocketAddr, time::Duration};
use thiserror::Error;

pub struct Config {
    pub browser_origin: BrowserOrigin,
    pub bind: SocketAddr,
    pub database: PgConnectOptions,
    pub max_connections: u32,
    pub acquire_timeout: Duration,
    pub startup_timeout: Duration,
}

#[derive(Debug, Error)]
#[error("{0}")]
pub struct ConfigError(&'static str);

#[derive(Clone)]
pub struct BrowserOrigin(String);

impl BrowserOrigin {
    pub fn parse(value: &str) -> Result<Self, ConfigError> {
        let error =
            || ConfigError("APP_ORIGIN must be a canonical HTTPS origin or HTTP loopback origin");
        let url = url::Url::parse(value).map_err(|_| error())?;
        if url.origin().ascii_serialization() != value
            || !(url.scheme() == "https"
                || (url.scheme() == "http"
                    && matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"))))
        {
            return Err(error());
        }
        Ok(Self(value.to_owned()))
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
    pub fn secure(&self) -> bool {
        self.0.starts_with("https://")
    }
}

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
            browser_origin: BrowserOrigin::parse(
                get("APP_ORIGIN")?
                    .as_deref()
                    .unwrap_or("http://127.0.0.1:5173"),
            )?,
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
    fn browser_origin_requires_https_or_exact_loopback_origin() {
        assert!(
            BrowserOrigin::parse("https://demo.example")
                .unwrap()
                .secure()
        );
        assert!(
            !BrowserOrigin::parse("http://127.0.0.1:5173")
                .unwrap()
                .secure()
        );
        for invalid in [
            "null",
            "*",
            "http://demo.example",
            "https://demo.example/path",
            "https://name@demo.example",
        ] {
            assert!(BrowserOrigin::parse(invalid).is_err());
        }
    }

    #[test]
    fn validates_settings_without_echoing_secrets() {
        let parse = |url: &str, bind: &str, limit: &str| {
            Config::parse(|key| {
                Ok(Some(
                    match key {
                        "DATABASE_URL" => url,
                        "API_BIND" => bind,
                        "APP_ORIGIN" => "http://127.0.0.1:5173",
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
