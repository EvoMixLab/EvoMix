use std::fmt::Display;
use std::time::Duration;

use deadpool_redis::redis::{self, AsyncConnectionConfig, ConnectionInfo};
use deadpool_redis::{Manager, Pool};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{Connection, PgConnection, PgPool};
use tokio::time::timeout;

/// How long a request may wait for a connection, or for an answer from Redis.
const REQUEST_LIMIT: Duration = Duration::from_secs(2);

/// A service that takes longer than this to answer a check counts as unreachable.
const CHECK_LIMIT: Duration = Duration::from_secs(3);

/// The connections to PostgreSQL and Redis. Clones share them.
#[derive(Clone)]
pub struct Storage {
    postgresql: PgPool,
    redis: Pool,
}

impl Storage {
    /// Connects to both services and brings the tables up to date.
    pub async fn open(database: PgConnectOptions, redis: ConnectionInfo) -> Result<Self, String> {
        // The pool keeps trying a refused connection and then hides the reason.
        let mut connection = answer(PgConnection::connect_with(&database))
            .await
            .map_err(|reason| format!("cannot connect to PostgreSQL: {reason}"))?;
        sqlx::migrate!()
            .run(&mut connection)
            .await
            .map_err(|error| format!("cannot update the tables in PostgreSQL: {error}"))?;

        let storage = Self {
            postgresql: PgPoolOptions::new()
                .acquire_timeout(REQUEST_LIMIT)
                .connect_lazy_with(database),
            redis: redis_pool(redis)?,
        };
        storage
            .check_redis()
            .await
            .map_err(|reason| format!("cannot connect to Redis: {reason}"))?;
        Ok(storage)
    }

    pub async fn check_postgresql(&self) -> Result<(), String> {
        answer(async {
            // The pool tests a connection before it hands it out.
            let Err(error) = self.postgresql.acquire().await else {
                return Ok(());
            };
            // It does not say why it has none to give. A direct attempt does.
            PgConnection::connect_with(&self.postgresql.connect_options()).await?;
            Err(error)
        })
        .await
    }

    pub async fn check_redis(&self) -> Result<(), String> {
        answer(async {
            let mut connection = self.redis.get().await.map_err(|error| error.to_string())?;
            // The pool does not notice when Redis refuses a new connection.
            redis::cmd("PING")
                .query_async::<()>(&mut connection)
                .await
                .map_err(|error| error.to_string())
        })
        .await
    }
}

fn redis_pool(connection: ConnectionInfo) -> Result<Pool, String> {
    let config = AsyncConnectionConfig::new()
        .set_connection_timeout(Some(REQUEST_LIMIT))
        .set_response_timeout(Some(REQUEST_LIMIT));
    let manager =
        Manager::new_with_config(connection, config).map_err(|error| error.to_string())?;
    Pool::builder(manager)
        .build()
        .map_err(|error| error.to_string())
}

async fn answer<T, E: Display>(service: impl Future<Output = Result<T, E>>) -> Result<T, String> {
    match timeout(CHECK_LIMIT, service).await {
        Ok(result) => result.map_err(|error| error.to_string()),
        Err(_) => Err(format!("no answer within {CHECK_LIMIT:?}")),
    }
}
