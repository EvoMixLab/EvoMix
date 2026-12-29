//! Runs the server as a program against real PostgreSQL and Redis servers.

mod health;
mod program;
mod service;
mod shutdown;
mod startup;

use std::error::Error;

use sqlx::{ConnectOptions, PgPool};

use program::Program;
use service::Service;

type TestResult<T = ()> = Result<T, Box<dyn Error + Send + Sync>>;

/// The two services that the server needs. `database` is empty and belongs to one test.
struct Services {
    postgresql: Service,
    redis: Service,
}

impl Services {
    async fn new(database: &PgPool) -> TestResult<Self> {
        let redis = std::env::var("REDIS_URL").map_err(|_| "set REDIS_URL to run the tests")?;
        Ok(Self {
            postgresql: Service::new(database.connect_options().to_url_lossy()).await?,
            redis: Service::new(redis.parse()?).await?,
        })
    }
}
