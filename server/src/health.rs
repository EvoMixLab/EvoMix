use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use evomix_protocol::{Health, ProtocolVersion};

use crate::storage::Storage;

/// Names what does not work. The reasons go to the log, because anyone may ask.
pub async fn report(State(storage): State<Storage>) -> (StatusCode, Json<Health>) {
    let (postgresql, redis) = tokio::join!(storage.check_postgresql(), storage.check_redis());
    let mut unreachable = Vec::new();
    for (service, check) in [("PostgreSQL", postgresql), ("Redis", redis)] {
        if let Err(reason) = check {
            tracing::warn!("cannot reach {service}: {reason}");
            unreachable.push(service.to_owned());
        }
    }
    let status = if unreachable.is_empty() {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    let health = Health {
        protocol: ProtocolVersion::CURRENT,
        unreachable,
    };
    (status, Json(health))
}
