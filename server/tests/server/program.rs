use std::io;
use std::net::SocketAddr;
use std::process::{ExitStatus, Output, Stdio};
use std::time::Duration;

use evomix_protocol::Health;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::process::{Child, Command};
use tokio::task::JoinHandle;
use tokio::time::{sleep, timeout};

use crate::service::STARTING;
use crate::{Services, TestResult};

const REQUEST: &[u8] = b"GET /health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n";

/// Fails a test that would otherwise wait forever.
async fn in_time<T>(work: impl Future<Output = TestResult<T>>) -> TestResult<T> {
    timeout(Duration::from_secs(10), work)
        .await
        .map_err(|_| "no result within 10 seconds")?
}

/// Starts a program while no service is stopping.
async fn spawn(command: &mut Command) -> io::Result<Child> {
    let _starting = STARTING.read().await;
    command.spawn()
}

/// The server as a running program.
pub struct Program {
    address: SocketAddr,
    process: Child,
    log: JoinHandle<String>,
}

fn command(services: &Services) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_evomix-server"));
    command
        .env("LISTEN_ADDRESS", "127.0.0.1:0")
        .env("DATABASE_URL", services.postgresql.url.as_str())
        .env("REDIS_URL", services.redis.url.as_str())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    command
}

impl Program {
    pub async fn start(services: &Services) -> TestResult<Self> {
        let mut process = spawn(&mut command(services)).await?;
        let errors = process.stderr.take().ok_or("the log is not readable")?;
        let mut lines = BufReader::new(errors).lines();
        let mut log = String::new();
        let address = in_time(async {
            while let Some(line) = lines.next_line().await? {
                log += &format!("{line}\n");
                if let Some((_, address)) = line.split_once("listening on ") {
                    return Ok(address.parse()?);
                }
            }
            Err(format!("the server stopped before it was listening: {log}").into())
        })
        .await?;
        let log = tokio::spawn(async move {
            while let Ok(Some(line)) = lines.next_line().await {
                log += &format!("{line}\n");
            }
            log
        });
        Ok(Self {
            address,
            process,
            log,
        })
    }

    /// Runs a server that is expected to stop by itself.
    pub async fn fail(services: &Services) -> TestResult<Output> {
        let mut command = command(services);
        command.stdin(Stdio::null()).stdout(Stdio::piped());
        in_time(async { Ok(spawn(&mut command).await?.wait_with_output().await?) }).await
    }

    pub async fn connect(&self) -> TestResult<TcpStream> {
        Ok(TcpStream::connect(self.address).await?)
    }

    /// The status and the message that `GET /health` answers.
    pub async fn health(&self) -> TestResult<(u16, Health)> {
        let mut connection = self.connect().await?;
        connection.write_all(REQUEST).await?;
        let (status, body) = read_response(connection).await?;
        Ok((status, Health::read(body.as_bytes())?))
    }

    /// Asks until the server reports that everything works, as a monitor would.
    pub async fn wait_until_healthy(&self) -> TestResult {
        in_time(async {
            while self.health().await?.0 != 200 {
                sleep(Duration::from_millis(100)).await;
            }
            Ok(())
        })
        .await
    }

    pub async fn send(&self, signal: &str) -> TestResult {
        let id = self.process.id().ok_or("the server has stopped")?;
        let mut command = Command::new("kill");
        command.args(["-s", signal, &id.to_string()]);
        let status = spawn(&mut command).await?.wait().await?;
        status.success().then_some(()).ok_or("kill failed")?;
        Ok(())
    }

    /// Waits until the server refuses new clients.
    pub async fn wait_until_closed(&self) -> TestResult {
        in_time(async {
            while self.connect().await.is_ok() {
                sleep(Duration::from_millis(20)).await;
            }
            Ok(())
        })
        .await
    }

    /// Waits until the server has stopped. Returns how it stopped, and its log.
    pub async fn finish(mut self) -> TestResult<(ExitStatus, String)> {
        in_time(async { Ok((self.process.wait().await?, self.log.await?)) }).await
    }
}

pub async fn send_request(connection: &mut TcpStream) -> TestResult {
    Ok(connection.write_all(REQUEST).await?)
}

pub async fn read_response(mut connection: TcpStream) -> TestResult<(u16, String)> {
    let mut response = String::new();
    in_time(async { Ok(connection.read_to_string(&mut response).await?) }).await?;
    let (head, body) = response
        .split_once("\r\n\r\n")
        .ok_or_else(|| format!("not a complete response: {response:?}"))?;
    let status = head.split(' ').nth(1).ok_or("the response has no status")?;
    Ok((status.parse()?, body.to_owned()))
}
