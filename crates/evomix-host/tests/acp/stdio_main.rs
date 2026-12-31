//! The stdio transport, run as a child process and spoken to by the official client SDK.
//!
//! The binary is the server when `EVOMIX_ACP_STDIO_TEST_SERVER` is set. This target has no libtest
//! harness, because the server's stdout must carry nothing but ACP frames.

use std::process::Stdio;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use agent_client_protocol::schema::ProtocolVersion;
use agent_client_protocol::v1::ConnectionTo;
use agent_client_protocol::v1::schema::InitializeRequest;
use agent_client_protocol::{Agent, Client};
use evomix_host::acp::transport::byte_streams;
use evomix_host::acp::{
    AcpServer, BoxFuture, Driver, DriverError, DriverSession, LoadedSession, SessionSpec,
};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};
use tokio::process::{ChildStdin, ChildStdout, Command};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

const SERVER_MODE_VARIABLE: &str = "EVOMIX_ACP_STDIO_TEST_SERVER";
const RUN_LIMIT: Duration = Duration::from_secs(10);
const PIPE_CAPACITY: usize = 64 * 1024;

type Recording = Arc<Mutex<Vec<u8>>>;

/// Serves `initialize` only, because the stdio check does not start sessions.
struct NoSessionDriver;

fn refuse<T: 'static>() -> BoxFuture<'static, Result<T, DriverError>> {
    Box::pin(async {
        Err(DriverError::general(
            "this stdio test server starts no sessions",
        ))
    })
}

impl Driver for NoSessionDriver {
    fn create_session(
        &self,
        _spec: SessionSpec,
    ) -> BoxFuture<'_, Result<Box<dyn DriverSession>, DriverError>> {
        refuse()
    }

    fn load_session(
        &self,
        _spec: SessionSpec,
    ) -> BoxFuture<'_, Result<LoadedSession, DriverError>> {
        refuse()
    }

    fn resume_session(
        &self,
        _spec: SessionSpec,
    ) -> BoxFuture<'_, Result<Box<dyn DriverSession>, DriverError>> {
        refuse()
    }
}

fn lock(recording: &Recording) -> MutexGuard<'_, Vec<u8>> {
    recording.lock().unwrap_or_else(PoisonError::into_inner)
}

async fn serve_until_input_closes() -> TestResult {
    AcpServer::with_driver(Arc::new(NoSessionDriver))
        .serve_stdio()
        .await
        .map_err(|error| format!("the stdio server stopped with an error: {error}").into())
}

/// Keeps every byte the child wrote, and forwards them to the SDK until the SDK stops reading.
async fn record_and_forward(
    mut from_child: ChildStdout,
    to_sdk: DuplexStream,
    recording: Recording,
) -> std::io::Result<()> {
    let mut to_sdk = Some(to_sdk);
    let mut chunk = [0_u8; 4096];
    loop {
        let count = from_child.read(&mut chunk).await?;
        if count == 0 {
            return Ok(());
        }
        lock(&recording).extend_from_slice(&chunk[..count]);
        let forwarded = match to_sdk.as_mut() {
            Some(sink) => sink.write_all(&chunk[..count]).await.is_ok(),
            None => false,
        };
        if !forwarded {
            to_sdk = None;
        }
    }
}

/// Closes the child's stdin once the SDK has finished, which ends the server.
async fn forward_to_child(
    mut from_sdk: DuplexStream,
    mut to_child: ChildStdin,
) -> std::io::Result<()> {
    tokio::io::copy(&mut from_sdk, &mut to_child).await?;
    to_child.shutdown().await
}

/// Every byte on stdout must be one JSON-RPC 2.0 object per line, and the initialize answer must be among them.
fn check_stdout_frames(bytes: &[u8]) -> TestResult {
    let text = std::str::from_utf8(bytes)?;
    let mut initialize_answers = 0;
    for line in text.split_terminator('\n') {
        let frame: Value = serde_json::from_str(line)
            .map_err(|error| format!("stdout carries a line that is not JSON ({error}): {line}"))?;
        if frame["jsonrpc"] != json!("2.0") {
            return Err(format!("stdout carries a line that is not JSON-RPC 2.0: {line}").into());
        }
        if frame.pointer("/result/protocolVersion") == Some(&json!(1)) {
            initialize_answers += 1;
        }
    }
    if initialize_answers != 1 {
        return Err(format!(
            "expected one initialize answer on stdout, got {initialize_answers}: {text}"
        )
        .into());
    }
    Ok(())
}

async fn run_client() -> TestResult {
    let mut child = Command::new(std::env::current_exe()?)
        .env(SERVER_MODE_VARIABLE, "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .kill_on_drop(true)
        .spawn()?;
    let to_child = child.stdin.take().ok_or("the child's stdin is piped")?;
    let from_child = child.stdout.take().ok_or("the child's stdout is piped")?;

    let recording: Recording = Arc::default();
    let (to_sdk, sdk_reader) = tokio::io::duplex(PIPE_CAPACITY);
    let (sdk_writer, from_sdk) = tokio::io::duplex(PIPE_CAPACITY);
    let recorder = tokio::spawn(record_and_forward(from_child, to_sdk, recording.clone()));
    let feeder = tokio::spawn(forward_to_child(from_sdk, to_child));

    let initialized = Client
        .v1()
        .name("evomix-stdio-test-client")
        .connect_with(
            byte_streams(sdk_reader, sdk_writer),
            async move |connection: ConnectionTo<Agent>| {
                connection
                    .send_request(InitializeRequest::new(ProtocolVersion::V1))
                    .block_task()
                    .await
            },
        )
        .await?;
    assert_eq!(initialized.protocol_version, ProtocolVersion::V1);

    let status = child.wait().await?;
    recorder.await??;
    feeder.await??;
    assert!(
        status.success(),
        "the stdio server exits 0 once its input ends: {status:?}"
    );
    let bytes = lock(&recording).clone();
    check_stdout_frames(&bytes)
}

#[tokio::main]
async fn main() -> TestResult {
    if std::env::var_os(SERVER_MODE_VARIABLE).is_some() {
        return serve_until_input_closes().await;
    }
    tokio::time::timeout(RUN_LIMIT, run_client())
        .await
        .map_err(|_| format!("the stdio exchange did not finish within {RUN_LIMIT:?}"))?
}
