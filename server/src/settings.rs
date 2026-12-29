use std::env::{self, VarError};
use std::error::Error;
use std::net::SocketAddr;

use deadpool_redis::redis::{ConnectionInfo, IntoConnectionInfo};
use sqlx::postgres::PgConnectOptions;

pub struct Settings {
    pub listen_address: SocketAddr,
    pub database: PgConnectOptions,
    pub redis: ConnectionInfo,
}

impl Settings {
    pub fn from_environment() -> Result<Self, String> {
        Ok(Self {
            listen_address: setting("LISTEN_ADDRESS", "127.0.0.1:8080", |value| {
                Ok(value.parse()?)
            })?,
            database: setting(
                "DATABASE_URL",
                "postgres://user:password@127.0.0.1:5432/evomix",
                parse_database,
            )?,
            redis: setting("REDIS_URL", "redis://127.0.0.1:6379", |value| {
                Ok(value.into_connection_info()?)
            })?,
        })
    }
}

/// Reads one variable. Its errors must not show a password, so they never repeat the whole value.
fn setting<T>(
    name: &str,
    example: &str,
    parse: impl FnOnce(&str) -> Result<T, Box<dyn Error>>,
) -> Result<T, String> {
    let result = match env::var(name) {
        Ok(value) if !value.is_empty() => parse(&value),
        Ok(_) | Err(VarError::NotPresent) => {
            return Err(format!("{name} is not set. Example: {name}={example}"));
        }
        Err(VarError::NotUnicode(_)) => Err("it is not UTF-8 text".into()),
    };
    result.map_err(|error| format!("{name} is not valid: {error}. Example: {name}={example}"))
}

fn parse_database(value: &str) -> Result<PgConnectOptions, Box<dyn Error>> {
    // sqlx accepts any scheme here, even http://.
    if !value.starts_with("postgres://") && !value.starts_with("postgresql://") {
        return Err("it does not start with postgres://".into());
    }
    Ok(value.parse()?)
}
