use std::time::Duration;

use evomix_protocol::{Health, HealthError};
use nsh_core::prelude::*;
use url::Url;

const ANSWER_LIMIT: Duration = Duration::from_secs(10);

/// The EvoMix server that the app works with.
#[module]
pub struct Server;

#[module]
impl Server {
    /// The address as the app keeps it, or null when it is not an http or https address.
    pub fn parse_address(text: String) -> Option<String> {
        let address = text.trim().trim_end_matches('/');
        health_url(address).map(|_| address.to_owned())
    }

    /// Asks the server at this address how it is. A server that cannot be reached is an answer too.
    pub async fn check(address: String) -> ServerStatus {
        let Some(url) = health_url(&address) else {
            return ServerState::Unreachable.into();
        };
        tokio::select! {
            response = fetch(url.as_str()) => match response {
                Ok(response) => read(&response),
                Err(reason) => unreachable(reason),
            },
            () = timer(ANSWER_LIMIT) => ServerState::TimedOut.into(),
        }
    }
}

/// How the server is.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct ServerStatus {
    /// The state to show.
    pub state: ServerState,
    /// The names of the services that the server cannot reach.
    pub unreachable: Vec<String>,
    /// Why the server cannot be reached, such as "Connection refused" or "HTTP 502".
    pub reason: Option<String>,
}

/// What the app can say about the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PropEnum)]
pub enum ServerState {
    /// It works.
    Working,
    /// It runs, but it cannot reach a service that it needs.
    PartlyDown,
    /// There is no connection to it.
    Unreachable,
    /// It did not answer in time.
    TimedOut,
    /// It speaks a newer protocol than the app.
    Newer,
    /// It speaks an older protocol than the app.
    Older,
    /// What answers is not an EvoMix server.
    SomethingElse,
}

impl From<ServerState> for ServerStatus {
    fn from(state: ServerState) -> Self {
        Self {
            state,
            unreachable: Vec::new(),
            reason: None,
        }
    }
}

fn health_url(address: &str) -> Option<Url> {
    // The parser also accepts http:example.com.
    if !address.starts_with("http://") && !address.starts_with("https://") {
        return None;
    }
    let mut url = Url::parse(address).ok()?;
    url.path_segments_mut().ok()?.pop_if_empty().push("health");
    Some(url)
}

fn unreachable(reason: String) -> ServerStatus {
    ServerStatus {
        reason: Some(reason),
        ..ServerState::Unreachable.into()
    }
}

fn read(response: &HttpResponse) -> ServerStatus {
    match Health::read(&response.body) {
        Ok(health) if health.unreachable.is_empty() => ServerState::Working.into(),
        Ok(health) => ServerStatus {
            unreachable: health.unreachable,
            ..ServerState::PartlyDown.into()
        },
        Err(HealthError::Incompatible(versions)) if versions.own.major < versions.peer.major => {
            ServerState::Newer.into()
        }
        Err(HealthError::Incompatible(_)) => ServerState::Older.into(),
        // A proxy in front of the server answers in its place when the server is gone.
        Err(HealthError::Unreadable(_)) if response.status() >= 500 => {
            unreachable(format!("HTTP {}", response.status()))
        }
        Err(HealthError::Unreadable(_)) => ServerState::SomethingElse.into(),
    }
}
