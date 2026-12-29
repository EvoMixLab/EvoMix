use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use serde::Serialize;

use crate::storage::Storage;

#[derive(Serialize)]
pub struct Health {
    postgresql: Reach,
    redis: Reach,
}

#[derive(Serialize)]
#[serde(rename_all = "lowercase")]
enum Reach {
    Reachable,
    Unreachable,
}

/// Names what does not work. The reasons go to the log, because anyone may ask.
pub async fn report(State(storage): State<Storage>) -> (StatusCode, Json<Health>) {
    let (postgresql, redis) = tokio::join!(storage.check_postgresql(), storage.check_redis());
    let status = if postgresql.is_ok() && redis.is_ok() {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    let health = Health {
        postgresql: reach("PostgreSQL", postgresql),
        redis: reach("Redis", redis),
    };
    (status, Json(health))
}

fn reach(service: &str, check: Result<(), String>) -> Reach {
    match check {
        Ok(()) => Reach::Reachable,
        Err(reason) => {
            tracing::warn!("cannot reach {service}: {reason}");
            Reach::Unreachable
        }
    }
}
