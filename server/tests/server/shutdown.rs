use std::time::Duration;

use sqlx::PgPool;
use tokio::io::AsyncWriteExt;
use tokio::time::sleep;

use crate::program::{read_response, send_request};
use crate::{Program, Services, TestResult};

#[sqlx::test(migrations = false)]
async fn open_requests_are_finished(database: PgPool) -> TestResult {
    let services = Services::new(&database).await?;
    let server = Program::start(&services).await?;
    services.postgresql.freeze();

    let mut connection = server.connect().await?;
    send_request(&mut connection).await?;
    sleep(Duration::from_millis(500)).await;
    server.send("TERM").await?;

    server.wait_until_closed().await?;
    assert_eq!(read_response(connection).await?.0, 503);
    let (status, log) = server.finish().await?;
    assert!(status.success(), "{log}");
    Ok(())
}

#[sqlx::test(migrations = false)]
async fn a_client_that_never_finishes_its_request_is_cut_off(database: PgPool) -> TestResult {
    let services = Services::new(&database).await?;
    let server = Program::start(&services).await?;

    let mut connection = server.connect().await?;
    connection.write_all(b"GET /health HTTP/1.1\r\n").await?;
    sleep(Duration::from_millis(200)).await;
    server.send("INT").await?;

    let (status, log) = server.finish().await?;
    assert!(status.success(), "{log}");
    Ok(())
}
