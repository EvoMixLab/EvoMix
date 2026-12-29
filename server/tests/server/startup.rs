use sqlx::PgPool;

use crate::{Program, Services, TestResult};

#[sqlx::test(migrations = false)]
async fn an_empty_database_is_prepared(database: PgPool) -> TestResult {
    let services = Services::new(&database).await?;
    let _server = Program::start(&services).await?;

    let prepared: bool = sqlx::query_scalar("select to_regclass('_sqlx_migrations') is not null")
        .fetch_one(&database)
        .await?;
    assert!(prepared);
    Ok(())
}

#[sqlx::test(migrations = false)]
async fn the_server_stops_when_postgresql_is_unreachable(database: PgPool) -> TestResult {
    let mut services = Services::new(&database).await?;
    services.postgresql.stop().await;
    assert_start_fails(&services, "PostgreSQL", "Connection refused").await
}

#[sqlx::test(migrations = false)]
async fn the_server_stops_when_redis_is_unreachable(database: PgPool) -> TestResult {
    let mut services = Services::new(&database).await?;
    services.redis.stop().await;
    assert_start_fails(&services, "Redis", "Connection refused").await
}

#[sqlx::test(migrations = false)]
async fn a_connection_that_has_to_be_encrypted_is_refused(database: PgPool) -> TestResult {
    let mut services = Services::new(&database).await?;
    services.postgresql.url.set_query(Some("sslmode=require"));
    assert_start_fails(&services, "PostgreSQL", "TLS").await
}

#[sqlx::test(migrations = false)]
async fn the_server_stops_when_a_service_never_answers(database: PgPool) -> TestResult {
    let services = Services::new(&database).await?;
    services.postgresql.freeze();
    assert_start_fails(&services, "PostgreSQL", "no answer").await?;
    services.postgresql.thaw();
    services.redis.freeze();
    assert_start_fails(&services, "Redis", "timed out").await
}

async fn assert_start_fails(services: &Services, service: &str, reason: &str) -> TestResult {
    let output = Program::fail(services).await?;
    let message = String::from_utf8_lossy(&output.stderr);

    assert_eq!(output.status.code(), Some(1), "{message}");
    assert!(
        message.contains(&format!("cannot connect to {service}: ")),
        "{message}"
    );
    assert!(message.contains(reason), "{message}");
    Ok(())
}
