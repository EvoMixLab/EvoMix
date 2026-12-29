use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::pin::pin;

use tokio::io::copy_bidirectional;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio::task::{JoinHandle, JoinSet};
use url::Url;

use crate::TestResult;

/// A real service behind a proxy, so that a test can take it away from the server.
pub struct Service {
    pub url: Url,
    address: SocketAddr,
    upstream: String,
    frozen: watch::Sender<bool>,
    relay: JoinHandle<()>,
}

impl Service {
    pub async fn new(mut url: Url) -> TestResult<Self> {
        let host = url.host_str().ok_or("the service address needs a host")?;
        let port = url.port().ok_or("the service address needs a port")?;
        let upstream = format!("{host}:{port}");
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let address = listener.local_addr()?;
        url.set_host(Some("127.0.0.1"))?;
        url.set_port(Some(address.port()))
            .map_err(|()| "the service address cannot have a port")?;
        let (frozen, watcher) = watch::channel(false);
        let relay = tokio::spawn(relay(listener, upstream.clone(), watcher));
        Ok(Self {
            url,
            address,
            upstream,
            frozen,
            relay,
        })
    }

    /// Closes every connection and refuses new ones.
    pub async fn stop(&mut self) {
        self.relay.abort();
        let _ = (&mut self.relay).await;
    }

    pub async fn restart(&mut self) -> TestResult {
        let listener = TcpListener::bind(self.address).await?;
        let watcher = self.frozen.subscribe();
        self.relay = tokio::spawn(relay(listener, self.upstream.clone(), watcher));
        Ok(())
    }

    /// Keeps connections open and accepts new ones, but passes nothing on.
    pub fn freeze(&self) {
        self.frozen.send_replace(true);
    }

    pub fn thaw(&self) {
        self.frozen.send_replace(false);
    }
}

async fn relay(listener: TcpListener, upstream: String, frozen: watch::Receiver<bool>) {
    let mut connections = JoinSet::new();
    while let Ok((client, _)) = listener.accept().await {
        connections.spawn(forward(client, upstream.clone(), frozen.clone()));
    }
}

async fn forward(
    mut client: TcpStream,
    upstream: String,
    mut frozen: watch::Receiver<bool>,
) -> io::Result<()> {
    let mut service = TcpStream::connect(upstream).await?;
    let mut copying = pin!(copy_bidirectional(&mut client, &mut service));
    loop {
        let paused = *frozen.borrow_and_update();
        tokio::select! {
            result = &mut copying, if !paused => return result.map(|_| ()),
            changed = frozen.changed() => if changed.is_err() {
                return Ok(());
            },
        }
    }
}
