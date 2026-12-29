use std::time::{Duration, Instant};

use evomix_protocol::{Health, ProtocolVersion};
use sqlx::PgPool;
use tokio::time::sleep;

use crate::{Program, Services, TestResult};

#[sqlx::test(migrations = false)]
async fn both_services_work(database: PgPool) -> TestResult {
    let services = Services::new(&database).await?;
    let server = Program::start(&services).await?;

    assert_eq!(server.health().await?, answer(&[]));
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
    assert_eq!(server.health().await?, answer(&["PostgreSQL"]));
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
    assert_eq!(server.health().await?, answer(&["Redis"]));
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

    for (service, name) in [
        (&services.postgresql, "PostgreSQL"),
        (&services.redis, "Redis"),
    ] {
        service.freeze();
        let start = Instant::now();
        assert_eq!(server.health().await?, answer(&[name]));
        // Three seconds are promised. The rest is for a busy computer.
        assert!(start.elapsed() < Duration::from_secs(5));
        service.thaw();
        server.wait_until_healthy().await?;
    }
    Ok(())
}

/// The status and the message for a server that cannot reach these services.
fn answer(unreachable: &[&str]) -> (u16, Health) {
    let health = Health {
        protocol: ProtocolVersion::CURRENT,
        unreachable: unreachable.iter().map(ToString::to_string).collect(),
    };
    (if unreachable.is_empty() { 200 } else { 503 }, health)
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
