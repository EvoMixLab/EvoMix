use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::LineLimit;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

#[tokio::test]
async fn a_line_longer_than_the_limit_fails_the_read() -> TestResult {
    let (mut client, server) = tokio::io::duplex(1024);
    client.write_all(b"0123456789\n").await?;
    let mut limited = LineLimit::new(server, 8);
    let mut buffer = [0_u8; 32];
    let result = limited.read(&mut buffer).await;
    let Err(error) = result else {
        return Err("a line of ten bytes is over a limit of eight".into());
    };
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
    Ok(())
}

#[tokio::test]
async fn the_limit_starts_again_after_each_newline() -> TestResult {
    let (mut client, server) = tokio::io::duplex(1024);
    client.write_all(b"abcdefgh\nabcdefgh\n").await?;
    let mut limited = LineLimit::new(server, 8);
    let mut buffer = [0_u8; 32];
    let count = limited.read(&mut buffer).await?;
    assert_eq!(&buffer[..count], b"abcdefgh\nabcdefgh\n");
    Ok(())
}
