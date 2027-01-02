use std::panic::resume_unwind;
use std::path::PathBuf;
use std::{env, io};

use evomix_host::{MessageId, SessionId, StoreError};
use nsh_core::prelude::*;
use tokio::task::spawn_blocking;

use crate::attach::{self, Attached};
use crate::background::{attempt, in_background, until_stopped};
use crate::open_request::{Answer, OpenRequest, ReadRequest};
use crate::problem::{Problem, ProblemCode};
use crate::types::{AgentKind, AgentsAnswer, ModelsAnswer, NewSession, SessionSummary};

/// The login shell that gives agents their variables. Without it in the context of the engine, it
/// is the one in `SHELL`.
pub struct LoginShell(pub PathBuf);

/// The host of this app. A test runs two apps in one process, so it is not in a `static`.
#[derive(Default)]
struct Opened(Option<evomix_host::Host>);

/// Only for async work, because nothing else can read what belongs to the app.
fn opened() -> Option<evomix_host::Host> {
    global::<Opened>().with_untracked(|opened| opened.0.clone())
}

/// The sessions on this computer, and the agents that work in them.
#[module]
pub struct Host;

#[module]
impl Host {
    /// Opens the sessions. Called again after a problem, it tries again.
    pub async fn open() -> Option<Problem> {
        if opened().is_some() {
            return None;
        }
        let Some(folder) = nsh_core::data_dir() else {
            // This happens only in tests that open the app without one.
            let reason = "there is no folder for the data of EvoMix".to_owned();
            return Some(Problem::new(ProblemCode::Database, None, Some(reason)));
        };
        match attempt(open(folder, login_shell())).await {
            Ok(host) => {
                global::<Opened>().set(Opened(Some(host)));
                None
            }
            Err(problem) => Some(problem),
        }
    }

    /// Tells every session at first, and then those that have changed. Works once the sessions are
    /// open.
    pub fn on_sessions(
        #[args(sessions)] listener: Callback<Vec<SessionSummary>>,
        cx: CallCx<'_>,
    ) -> Stop {
        until_stopped(tell_sessions(listener), cx)
    }

    /// Looks for every agent, with the variables that the person's shell has now.
    pub async fn agents() -> AgentsAnswer {
        ask(|host| async move { host.agents().await }).await.into()
    }

    /// The models that an agent offers.
    pub async fn models(agent: AgentKind) -> ModelsAnswer {
        ask(move |host| async move { host.models(agent.into()).await })
            .await
            .into()
    }

    /// Keeps the yes of the person to a folder. It counts for all agents.
    pub async fn trust(folder: String) -> Option<Problem> {
        ask(|host| async move { host.trust(folder.as_ref()).await })
            .await
            .err()
    }

    /// Stores a session with its first message, and starts the agent. Called again with the same
    /// session, it does nothing.
    pub async fn start(session: NewSession) -> Option<Problem> {
        ask(|host| async move { host.start(session.into()).await })
            .await
            .err()
    }

    /// Stores a message, and starts the agent if it is not running. Called again with the same
    /// message, it does nothing.
    pub async fn send(
        session: String,
        message: String,
        text: String,
        attachments: Vec<String>,
    ) -> Option<Problem> {
        let session = SessionId(session);
        let message = MessageId(message);
        ask(|host| async move { host.send(&session, message, &text, &attachments).await })
            .await
            .err()
    }

    /// Adds a file or a folder that the person has chosen, dropped or pasted. It is named by its
    /// path, or by a `file:` address.
    pub async fn attach_file(file: String) -> Attached {
        attach::from_file(file).await
    }

    /// Adds a picture or other data that has no file of its own, such as one from the clipboard.
    pub async fn attach_data(name: String, data: Vec<u8>) -> Attached {
        attach::from_data(name, data).await
    }

    /// Takes an attachment out of its message, which has not been sent, and removes its copy.
    pub async fn detach(attachment: String) -> Option<Problem> {
        attach::detach(attachment).await
    }

    /// Removes what earlier runs have left, except the attachments that the ids name, which drafts
    /// still have.
    pub async fn keep_attachments(ids: Vec<String>) -> Vec<Problem> {
        attach::keep(ids).await
    }

    /// Removes the copies of the attachments of sessions that have been deleted.
    pub async fn clean_attachments() -> Vec<Problem> {
        attach::clean().await
    }

    /// One request of a session, open or not. Without `whole`, a long text has a gap.
    pub async fn request(session: String, number: f64, whole: bool) -> ReadRequest {
        let session = SessionId(session);
        let read = ask(move |host| async move {
            let request = host.request(&session, number as u64).await?;
            // It can have 32 MiB, and everything in there that nobody would see has to be found.
            let read = spawn_blocking(move || OpenRequest::read(request, whole)).await;
            read.unwrap_or_else(|mistake| resume_unwind(mistake.into_panic()))
        });
        read.await.into()
    }

    /// Gives the answer of the person to a request. Returns once it is stored.
    pub async fn answer(session: String, request: f64, answer: Answer) -> Option<Problem> {
        let session = SessionId(session);
        ask(move |host| async move { host.answer(&session, request as u64, answer.into()).await })
            .await
            .err()
    }

    /// Stops the agent of a session, and returns when it is gone.
    pub async fn stop(session: String) {
        if let Some(host) = opened() {
            in_background(async move { host.stop(&SessionId(session)).await }).await;
        }
    }

    /// Stops all agents and closes the sessions. Nothing else works after that.
    pub async fn close() -> Option<Problem> {
        let host = opened()?;
        let closed = attempt(async move {
            host.close().await;
            Ok::<_, Problem>(())
        });
        let problem = closed.await.err();
        global::<Opened>().set(Opened(None));
        problem
    }
}

/// Lets the host do this on the background threads.
pub async fn ask<T, E, F>(work: impl FnOnce(evomix_host::Host) -> F) -> Result<T, Problem>
where
    F: Future<Output = Result<T, E>> + Send + 'static,
    T: Send + 'static,
    E: Into<Problem> + Send + 'static,
{
    let Some(host) = opened() else {
        // The screens wait until the sessions are open.
        let reason = "the sessions are not open yet".to_owned();
        return Err(Problem::new(ProblemCode::Database, None, Some(reason)));
    };
    attempt(work(host)).await
}

fn login_shell() -> PathBuf {
    let given = nsh_core::element::engine_context::<LoginShell>();
    let own = || env::var_os("SHELL").unwrap_or_default().into();
    given.map_or_else(own, |shell| shell.0.clone())
}

async fn open(folder: PathBuf, shell: PathBuf) -> Result<evomix_host::Host, Problem> {
    let database = folder.join("sessions.db");
    let failed = |error: io::Error| StoreError::Failed {
        path: database.clone(),
        reason: error.to_string(),
    };
    tokio::fs::create_dir_all(&folder).await.map_err(failed)?;
    Ok(evomix_host::Host::open(&database, &shell).await?)
}

/// Ends when the screen that listens is gone.
async fn tell_sessions(listener: Callback<Vec<SessionSummary>>) {
    let Some(host) = opened() else { return };
    let mut revision = 0;
    loop {
        let reader = host.clone();
        let changed = in_background(async move { reader.sessions_after(revision).await }).await;
        let newest = changed.iter().map(|session| session.revision).max();
        // Without any session, the next one gets the revision 2.
        revision = newest.unwrap_or(1);
        let changed = changed.into_iter().map(SessionSummary::from).collect();
        // The next change waits until the screen has taken this one.
        if listener.call_async(changed).await.is_err() {
            return;
        }
    }
}
