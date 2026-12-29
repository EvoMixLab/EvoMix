mod health;
mod settings;
mod storage;

use std::error::Error;
use std::io;
use std::pin::pin;
use std::process::ExitCode;
use std::time::Duration;

use axum::Router;
use axum::routing::get;
use evomix_protocol::ProtocolVersion;
use tokio::net::TcpListener;
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::oneshot;
use tokio::time::timeout;

use settings::Settings;
use storage::Storage;

/// How long open requests may take to finish after the server was told to stop.
const SHUTDOWN_LIMIT: Duration = Duration::from_secs(5);

#[tokio::main]
async fn main() -> ExitCode {
    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    if arguments == ["--version"] {
        println!(
            "evomix-server {}, protocol {}",
            env!("CARGO_PKG_VERSION"),
            ProtocolVersion::CURRENT
        );
        return ExitCode::SUCCESS;
    }
    if !arguments.is_empty() {
        eprintln!("usage: evomix-server [--version]");
        return ExitCode::from(2);
    }
    if let Err(error) = run().await {
        eprintln!("evomix-server: {error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

async fn run() -> Result<(), Box<dyn Error>> {
    let settings = Settings::from_environment()?;
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let address = settings.listen_address;
    let listener = TcpListener::bind(address)
        .await
        .map_err(|error| format!("cannot listen on {address}: {error}"))?;
    let storage = Storage::open(settings.database, settings.redis).await?;
    Ok(serve(listener, storage).await?)
}

async fn serve(listener: TcpListener, storage: Storage) -> io::Result<()> {
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut terminate = signal(SignalKind::terminate())?;
    tracing::info!("listening on {}", listener.local_addr()?);

    let routes = Router::new()
        .route("/health", get(health::report))
        .with_state(storage);
    let (stop, stopped) = oneshot::channel::<()>();
    let server = axum::serve(listener, routes).with_graceful_shutdown(async {
        let _ = stopped.await;
    });
    let mut server = pin!(server.into_future());
    tokio::select! {
        result = &mut server => return result,
        _ = interrupt.recv() => {}
        _ = terminate.recv() => {}
    }

    drop(stop);
    timeout(SHUTDOWN_LIMIT, server).await.unwrap_or_else(|_| {
        tracing::warn!("closed requests that were still open after {SHUTDOWN_LIMIT:?}");
        Ok(())
    })
}
