use std::io;
use std::net::Ipv4Addr;
use std::time::Duration;

use axum::serve::Listener;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use super::{BoundedListener, head_complete};

async fn connected_pair(
    connections: usize,
    head_timeout: Duration,
) -> io::Result<(BoundedListener, TcpStream, super::HookStream)> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let addr = listener.local_addr()?;
    let mut bounded = BoundedListener::with_limits(listener, connections, head_timeout);
    let client = TcpStream::connect(addr).await?;
    let (stream, _) = bounded.accept().await;
    Ok((bounded, client, stream))
}

#[test]
fn the_head_ends_at_the_first_empty_line() {
    let mut matched = 0;
    assert!(!head_complete(
        &mut matched,
        b"POST / HTTP/1.1\r\nHost: x\r"
    ));
    assert!(head_complete(&mut matched, b"\n\r\n"));
    let mut matched = 0;
    assert!(!head_complete(&mut matched, b"\r\n\rX\r\n"));
    assert!(head_complete(&mut matched, b"\r\n"));
}

#[tokio::test]
async fn a_connection_that_sends_no_head_in_time_is_closed() -> io::Result<()> {
    let (_bounded, _client, mut stream) = connected_pair(4, Duration::from_millis(50)).await?;
    let mut buf = [0u8; 16];
    let error = tokio::time::timeout(Duration::from_secs(2), stream.read(&mut buf))
        .await
        .map_err(|_| io::Error::other("the head timeout did not fire"))?
        .err()
        .ok_or_else(|| io::Error::other("a connection without a head was read"))?;
    assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    Ok(())
}

#[tokio::test]
async fn a_complete_head_ends_the_head_timeout() -> io::Result<()> {
    let (_bounded, mut client, mut stream) = connected_pair(4, Duration::from_millis(50)).await?;
    client
        .write_all(b"POST /hook/t/e HTTP/1.1\r\nHost: x\r\n\r\n")
        .await?;
    let mut buf = [0u8; 64];
    let read = stream.read(&mut buf).await?;
    assert!(read > 0);
    tokio::time::sleep(Duration::from_millis(120)).await;
    client.write_all(b"body").await?;
    let read = tokio::time::timeout(Duration::from_secs(2), stream.read(&mut buf))
        .await
        .map_err(|_| io::Error::other("the body read hung"))??;
    assert_eq!(&buf[..read], b"body");
    Ok(())
}

#[tokio::test]
async fn connections_beyond_the_limit_are_closed_and_their_place_is_freed() -> io::Result<()> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let addr = listener.local_addr()?;
    let mut bounded = BoundedListener::with_limits(listener, 1, Duration::from_secs(5));
    let first_client = TcpStream::connect(addr).await?;
    let (first, _) = bounded.accept().await;

    let second_client = TcpStream::connect(addr).await?;
    let mut next = tokio::spawn(async move { bounded.accept().await });
    let mut second_client = second_client;
    let mut buf = [0u8; 4];
    let read = tokio::time::timeout(Duration::from_secs(2), second_client.read(&mut buf))
        .await
        .map_err(|_| io::Error::other("the connection beyond the limit stayed open"))??;
    assert_eq!(read, 0, "the connection beyond the limit is closed at once");

    drop(first);
    drop(first_client);
    let third_client = TcpStream::connect(addr).await?;
    let (third, _) = tokio::time::timeout(Duration::from_secs(2), &mut next)
        .await
        .map_err(|_| io::Error::other("the freed place was not given to the next connection"))?
        .map_err(io::Error::other)?;
    drop(third);
    drop(third_client);
    Ok(())
}
