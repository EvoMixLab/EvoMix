use std::time::Duration;

use sqlx::PgPool;
use tokio::time::sleep;

use crate::{Program, Services, TestResult};

const WORKING: &str = r#"{"postgresql":"reachable","redis":"reachable"}"#;
const WITHOUT_POSTGRESQL: &str = r#"{"postgresql":"unreachable","redis":"reachable"}"#;
const WITHOUT_REDIS: &str = r#"{"postgresql":"reachable","redis":"unreachable"}"#;

#[sqlx::test(migrations = false)]
async fn both_services_work(database: PgPool) -> TestResult {
    let services = Services::new(&database).await?;
    let server = Program::start(&services).await?;

    assert_eq!(server.health().await?, (200, WORKING.to_owned()));
    Ok(())
}

#[sqlx::test(migrations = false)]
async fn postgresql_stops_and_returns(database: PgPool) -> TestResult {
    let mut services = Services::new(&database).await?;
    let server = Program::start(&services).await?;

    server.wait_until_healthy().await?;
    // The pool takes a connection back a moment after the answer.
    sleep(Duration::from_millis(100)).await;
    services.postgresql.stop().await;
    assert_eq!(server.health().await?, (503, WITHOUT_POSTGRESQL.to_owned()));
    services.postgresql.restart().await?;
    server.wait_until_healthy().await?;

    server.send("TERM").await?;
    let (_, log) = server.finish().await?;
    assert_reason(&log, "PostgreSQL", "Connection refused");
    Ok(())
}

#[sqlx::test(migrations = false)]
async fn redis_stops_and_returns(database: PgPool) -> TestResult {
    let mut services = Services::new(&database).await?;
    let server = Program::start(&services).await?;

    server.wait_until_healthy().await?;
    services.redis.stop().await;
    assert_eq!(server.health().await?, (503, WITHOUT_REDIS.to_owned()));
    services.redis.restart().await?;
    server.wait_until_healthy().await?;

    server.send("TERM").await?;
    let (_, log) = server.finish().await?;
    assert_reason(&log, "Redis", "Connection refused");
    Ok(())
}

#[sqlx::test(migrations = false)]
async fn a_service_that_never_answers_counts_as_unreachable(database: PgPool) -> TestResult {
    let services = Services::new(&database).await?;
    let server = Program::start(&services).await?;

    for (service, expected) in [
        (&services.postgresql, WITHOUT_POSTGRESQL),
        (&services.redis, WITHOUT_REDIS),
    ] {
        service.freeze();
        assert_eq!(server.health().await?, (503, expected.to_owned()));
        service.thaw();
        server.wait_until_healthy().await?;
    }
    Ok(())
}

/// The log has to say why a service cannot be reached, because the answer does not.
fn assert_reason(log: &str, service: &str, reason: &str) {
    let start = format!("cannot reach {service}: ");
    let mut lines = log.lines();
    assert!(
        lines.any(|line| line.contains(&start) && line.contains(reason)),
        "{log}"
    );
}
