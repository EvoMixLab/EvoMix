use std::time::Duration;

use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use crate::TestResult;

pub struct HttpReply {
    pub status: u16,
    pub body: Vec<u8>,
}

impl HttpReply {
    pub fn json(&self) -> TestResult<Value> {
        Ok(serde_json::from_slice(&self.body)?)
    }

    pub fn body_text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

/// Sends one HTTP/1.1 request over a fresh loopback connection and reads until EOF.
pub async fn raw_http(
    port: u16,
    method: &str,
    path: &str,
    body: Option<&Value>,
) -> std::io::Result<HttpReply> {
    let body_bytes = body.map_or_else(Vec::new, |value| {
        serde_json::to_vec(value).unwrap_or_default()
    });
    let request = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body_bytes.len()
    );
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await?;
    stream.write_all(request.as_bytes()).await?;
    stream.write_all(&body_bytes).await?;

    let mut raw = Vec::new();
    match stream.read_to_end(&mut raw).await {
        Ok(_) => {}
        Err(error) if !raw.is_empty() && error.kind() == std::io::ErrorKind::ConnectionReset => {}
        Err(error) => return Err(error),
    }
    Ok(parse_http_bytes(&raw))
}

/// Sends a POST whose body the server may answer without reading, so a reset while writing is expected.
pub async fn raw_http_unread_body(
    port: u16,
    path: &str,
    body: Vec<u8>,
) -> std::io::Result<HttpReply> {
    let request = format!(
        "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let stream = TcpStream::connect(("127.0.0.1", port)).await?;
    let (mut reader, mut writer) = stream.into_split();
    writer.write_all(request.as_bytes()).await?;
    let writing = tokio::spawn(async move { writer.write_all(&body).await });

    let mut raw = Vec::new();
    let read = tokio::time::timeout(Duration::from_secs(5), reader.read_to_end(&mut raw)).await;
    writing.abort();
    match read {
        Err(_) => Err(std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            "no response to the POST",
        )),
        Ok(Ok(_)) => Ok(parse_http_bytes(&raw)),
        Ok(Err(error))
            if !raw.is_empty() && error.kind() == std::io::ErrorKind::ConnectionReset =>
        {
            Ok(parse_http_bytes(&raw))
        }
        Ok(Err(error)) => Err(error),
    }
}

pub fn parse_http_bytes(raw: &[u8]) -> HttpReply {
    let text = String::from_utf8_lossy(raw);
    let status = text
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse::<u16>().ok())
        .unwrap_or(0);
    let body = raw
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .map_or_else(Vec::new, |index| raw[index + 4..].to_vec());
    HttpReply { status, body }
}

pub fn path_of(url: &str) -> TestResult<String> {
    let (_, path) = url
        .split_once("127.0.0.1:")
        .ok_or("url missing 127.0.0.1")?;
    let (_, path) = path.split_once('/').ok_or("url missing path")?;
    Ok(format!("/{path}"))
}

pub async fn post_url(url: &str, body: &Value) -> TestResult<HttpReply> {
    let port = url
        .split("127.0.0.1:")
        .nth(1)
        .and_then(|rest| rest.split('/').next())
        .and_then(|digits| digits.parse::<u16>().ok())
        .ok_or("url missing port")?;
    Ok(raw_http(port, "POST", &path_of(url)?, Some(body)).await?)
}
