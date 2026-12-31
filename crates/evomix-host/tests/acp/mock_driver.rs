//! In-memory mock `Driver`/`DriverSession` — never spawns a process or touches Claude credentials.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use agent_client_protocol::v1::schema::{ContentBlock, Meta, SessionUpdate};
use evomix_host::acp::{
    BoxFuture, CreatedSession, Driver, DriverError, DriverSession, LoadedSession, SessionSpec,
    TurnOutcome,
};
use tokio::sync::watch;

use crate::TestResult;
use crate::mock_session::{MockDriverSession, PromptBehavior, lock};
pub use crate::mock_session::{MockSessionCtx, MockSessionRecord};

pub struct MockDriver {
    pub records: Mutex<Vec<Arc<MockSessionRecord>>>,
    pub load_ids: Mutex<Vec<String>>,
    pub resume_ids: Mutex<Vec<String>>,
    pub load_history: Mutex<Vec<SessionUpdate>>,
    pub load_not_found: AtomicBool,
    pub resume_not_found: AtomicBool,
    pub hang_startup: AtomicBool,
    pub create_error: Mutex<Option<DriverError>>,
    pub attempted_settings: Mutex<Vec<PathBuf>>,
    pub next_prompt_error: Arc<Mutex<Option<DriverError>>>,
    behavior: Mutex<Arc<PromptBehavior>>,
    forwarder_tasks: Mutex<Vec<tokio::task::JoinHandle<()>>>,
    startup_gate: Mutex<Option<watch::Receiver<bool>>>,
    load_entries: AtomicUsize,
    close_failure: Mutex<Option<DriverError>>,
    session_meta: Mutex<Option<Meta>>,
    start_end: Mutex<Option<String>>,
    create_script: Mutex<Option<CreateScript>>,
}

/// What a session does inside its `create_session`, after it is built and before the driver answers.
pub type CreateScript = Arc<
    dyn Fn(Arc<MockSessionRecord>) -> BoxFuture<'static, Result<(), DriverError>> + Send + Sync,
>;

impl MockDriver {
    pub fn new() -> Arc<Self> {
        Self::with_prompt(|_ctx, _index, _blocks| Box::pin(async { Ok(TurnOutcome::end_turn()) }))
    }

    pub fn with_prompt<F>(prompt: F) -> Arc<Self>
    where
        F: Fn(
                MockSessionCtx,
                usize,
                Vec<ContentBlock>,
            ) -> BoxFuture<'static, Result<TurnOutcome, DriverError>>
            + Send
            + Sync
            + 'static,
    {
        Arc::new(Self {
            records: Mutex::new(Vec::new()),
            load_ids: Mutex::new(Vec::new()),
            resume_ids: Mutex::new(Vec::new()),
            load_history: Mutex::new(Vec::new()),
            load_not_found: AtomicBool::new(false),
            resume_not_found: AtomicBool::new(false),
            hang_startup: AtomicBool::new(false),
            create_error: Mutex::new(None),
            attempted_settings: Mutex::new(Vec::new()),
            next_prompt_error: Arc::new(Mutex::new(None)),
            behavior: Mutex::new(Arc::new(prompt)),
            forwarder_tasks: Mutex::new(Vec::new()),
            startup_gate: Mutex::new(None),
            load_entries: AtomicUsize::new(0),
            close_failure: Mutex::new(None),
            session_meta: Mutex::new(None),
            start_end: Mutex::new(None),
            create_script: Mutex::new(None),
        })
    }

    pub fn count(&self) -> usize {
        lock(&self.records).len()
    }

    /// How many `load_session` calls have reached the driver, whether or not they are held.
    pub fn load_entries(&self) -> usize {
        self.load_entries.load(Ordering::SeqCst)
    }

    /// Holds every later `load_session` until the returned sender sends `true`.
    pub fn hold_startups(&self) -> watch::Sender<bool> {
        let (release, gate) = watch::channel(false);
        *lock(&self.startup_gate) = Some(gate);
        release
    }

    /// Makes every session built from now on fail its close, as a driver that did not stop would.
    pub fn fail_closes(&self, error: DriverError) {
        *lock(&self.close_failure) = Some(error);
    }

    /// Makes every session started from now on give `meta` to the server for its response.
    pub fn give_session_meta(&self, meta: Meta) {
        *lock(&self.session_meta) = Some(meta);
    }

    /// Makes every session started from now on say, during its start, that Claude Code has ended.
    pub fn end_on_start(&self, detail: &str) {
        *lock(&self.start_end) = Some(detail.to_owned());
    }

    /// Runs `script` inside every `create_session`, after the session is built and before the driver answers.
    pub fn on_create<F>(&self, script: F)
    where
        F: Fn(Arc<MockSessionRecord>) -> BoxFuture<'static, Result<(), DriverError>>
            + Send
            + Sync
            + 'static,
    {
        *lock(&self.create_script) = Some(Arc::new(script));
    }

    pub fn record(&self, index: usize) -> TestResult<Arc<MockSessionRecord>> {
        lock(&self.records)
            .get(index)
            .cloned()
            .ok_or_else(|| format!("no session record at index {index}").into())
    }

    pub fn find_record(&self, session_id: &str) -> Option<Arc<MockSessionRecord>> {
        lock(&self.records)
            .iter()
            .find(|record| record.session_id.0.as_ref() == session_id)
            .cloned()
    }

    fn build_session(
        &self,
        spec: SessionSpec,
        is_load: bool,
        is_resume: bool,
    ) -> Result<(MockDriverSession, Vec<SessionUpdate>), DriverError> {
        if is_resume {
            lock(&self.resume_ids).push(spec.session_id.0.to_string());
        }
        if is_load {
            lock(&self.load_ids).push(spec.session_id.0.to_string());
        }
        lock(&self.attempted_settings).push(spec.settings_path.clone());
        if !is_load
            && !is_resume
            && let Some(error) = lock(&self.create_error).clone()
        {
            return Err(error);
        }
        if let Some(detail) = lock(&self.start_end).clone() {
            spec.agent_end.ended(detail);
        }
        let (record, forwarder) = MockSessionRecord::start(spec);
        if let Some(error) = lock(&self.close_failure).clone() {
            record.fail_close(error);
        }
        lock(&self.forwarder_tasks).push(forwarder);
        lock(&self.records).push(record.clone());
        let history = if is_load {
            lock(&self.load_history).clone()
        } else {
            Vec::new()
        };
        Ok((
            MockDriverSession {
                record,
                behavior: lock(&self.behavior).clone(),
                create_error_on_prompt: self.next_prompt_error.clone(),
            },
            history,
        ))
    }
}

/// Waits until a test releases the start or close it holds; without a gate it returns at once.
pub(crate) async fn pass_gate(gate: Option<watch::Receiver<bool>>) {
    let Some(mut gate) = gate else {
        return;
    };
    while !*gate.borrow() {
        if gate.changed().await.is_err() {
            return;
        }
    }
}

impl Driver for MockDriver {
    fn create_session(
        &self,
        spec: SessionSpec,
    ) -> BoxFuture<'_, Result<CreatedSession, DriverError>> {
        if self.hang_startup.load(Ordering::SeqCst) {
            lock(&self.attempted_settings).push(spec.settings_path.clone());
            return Box::pin(async move {
                tokio::time::sleep(Duration::from_secs(60)).await;
                Err(DriverError::general("startup sleep finished"))
            });
        }
        let built = self.build_session(spec, false, false);
        let meta = lock(&self.session_meta).clone();
        let script = lock(&self.create_script).clone();
        Box::pin(async move {
            let (session, _) = built?;
            if let Some(script) = script {
                script(session.record.clone()).await?;
            }
            Ok(CreatedSession {
                session: Box::new(session) as Box<dyn DriverSession>,
                meta,
            })
        })
    }

    fn load_session(&self, spec: SessionSpec) -> BoxFuture<'_, Result<LoadedSession, DriverError>> {
        let fail_not_found = self.load_not_found.load(Ordering::SeqCst);
        let session_id = spec.session_id.0.to_string();
        if fail_not_found {
            lock(&self.attempted_settings).push(spec.settings_path.clone());
            let msg = format!("No conversation found with session ID: {session_id}");
            return Box::pin(async move { Err(DriverError::session_not_found(msg)) });
        }
        if self.hang_startup.load(Ordering::SeqCst) {
            lock(&self.attempted_settings).push(spec.settings_path.clone());
            return Box::pin(async move {
                tokio::time::sleep(Duration::from_secs(60)).await;
                Err(DriverError::general("startup sleep finished"))
            });
        }
        let gate = lock(&self.startup_gate).clone();
        Box::pin(async move {
            self.load_entries.fetch_add(1, Ordering::SeqCst);
            pass_gate(gate).await;
            let meta = lock(&self.session_meta).clone();
            self.build_session(spec, true, false)
                .map(|(session, history)| LoadedSession {
                    session: Box::new(session) as Box<dyn DriverSession>,
                    history,
                    meta,
                })
                .map_err(|mut err| {
                    if matches!(err.kind, evomix_host::acp::DriverErrorKind::SessionNotFound) {
                        err.detail = format!("missing {session_id}");
                    }
                    err
                })
        })
    }

    fn resume_session(
        &self,
        spec: SessionSpec,
    ) -> BoxFuture<'_, Result<CreatedSession, DriverError>> {
        if self.resume_not_found.load(Ordering::SeqCst) {
            let session_id = spec.session_id.0.to_string();
            lock(&self.attempted_settings).push(spec.settings_path.clone());
            let msg = format!("No conversation found with session ID: {session_id}");
            return Box::pin(async move { Err(DriverError::session_not_found(msg)) });
        }
        if self.hang_startup.load(Ordering::SeqCst) {
            lock(&self.attempted_settings).push(spec.settings_path.clone());
            return Box::pin(async move {
                tokio::time::sleep(Duration::from_secs(60)).await;
                Err(DriverError::general("startup sleep finished"))
            });
        }
        let built = self.build_session(spec, false, true);
        let meta = lock(&self.session_meta).clone();
        Box::pin(async move {
            built.map(|(session, _)| CreatedSession {
                session: Box::new(session) as Box<dyn DriverSession>,
                meta,
            })
        })
    }
}
