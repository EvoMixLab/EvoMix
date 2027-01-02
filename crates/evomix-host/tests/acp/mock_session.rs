//! One in-memory session of the mock driver, with counters and channels that tests observe.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use agent_client_protocol::v1::schema::{ContentBlock, McpServerStdio, SessionId, SessionUpdate};
use evomix_host::acp::{
    AgentEnd, BoxFuture, DriverError, DriverSession, HookEvent, HookEventStream, SessionSpec,
    TerminalQuestions, ToolHandle, TurnOutcome, UpdateSender,
};
use serde_json::Value;
use tokio::sync::{Mutex as AsyncMutex, mpsc, oneshot, watch};
use tokio::task::JoinHandle;

use crate::TestResult;

pub type PromptBehavior = dyn Fn(
        MockSessionCtx,
        usize,
        Vec<ContentBlock>,
    ) -> BoxFuture<'static, Result<TurnOutcome, DriverError>>
    + Send
    + Sync;

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Clone)]
pub struct MockSessionCtx {
    pub record: Arc<MockSessionRecord>,
    pub cancel_rx: watch::Receiver<u64>,
    pub close_rx: watch::Receiver<u64>,
}

pub struct MockSessionRecord {
    pub session_id: SessionId,
    pub cwd: PathBuf,
    pub model: Option<String>,
    pub permission_mode: Option<String>,
    pub mcp_servers: Vec<McpServerStdio>,
    pub settings_path: PathBuf,
    pub settings_existed_at_create: bool,
    pub settings_json_at_create: Option<Value>,
    pub updates: UpdateSender,
    pub tools: ToolHandle,
    pub terminal_questions: TerminalQuestions,
    pub agent_end: AgentEnd,
    pub session_dropped: AtomicBool,
    pub prompt_calls: AtomicUsize,
    pub cancel_calls: AtomicUsize,
    /// How many `cancel` calls have returned.
    pub cancel_finished: AtomicUsize,
    pub close_calls: AtomicUsize,
    pub close_gate: Mutex<Option<watch::Receiver<bool>>>,
    pub close_error: Mutex<Option<DriverError>>,
    /// The updates that the next close sends once its queue has stopped, so that the sends are refused.
    pub close_sends: Mutex<Option<(usize, SessionUpdate)>>,
    pub close_panic: AtomicBool,
    pub cancel_delay: Mutex<Duration>,
    pub cancel_watch: watch::Sender<u64>,
    pub close_watch: watch::Sender<u64>,
    pub hook_rx: AsyncMutex<mpsc::UnboundedReceiver<HookEvent>>,
    /// The program of this session: it runs until `end_program` drops the sender, or until the record is dropped.
    program_end: Mutex<Option<oneshot::Sender<()>>>,
}

fn forward_hook_events(
    mut stream: HookEventStream,
    hook_tx: mpsc::UnboundedSender<HookEvent>,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        while let Some(event) = stream.recv().await {
            if hook_tx.send(event).is_err() {
                break;
            }
        }
    })
}

impl MockSessionRecord {
    /// Records what the server asked for, and forwards its hook events to `next_hook_event`.
    pub(crate) fn start(spec: SessionSpec) -> (Arc<Self>, JoinHandle<()>) {
        let settings_json = std::fs::read_to_string(&spec.settings_path)
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok());
        let settings_existed = spec.settings_path.exists();
        let (cancel_watch, _) = watch::channel(0_u64);
        let (close_watch, _) = watch::channel(0_u64);
        let (hook_tx, hook_rx) = mpsc::unbounded_channel();
        let forwarder = forward_hook_events(spec.hook_events, hook_tx);
        let record = Arc::new(Self {
            session_id: spec.session_id,
            cwd: spec.cwd,
            model: spec.model,
            permission_mode: spec.permission_mode,
            mcp_servers: spec.mcp_servers,
            settings_path: spec.settings_path,
            settings_existed_at_create: settings_existed,
            settings_json_at_create: settings_json,
            updates: spec.updates,
            tools: spec.tools,
            terminal_questions: spec.terminal_questions,
            agent_end: spec.agent_end,
            session_dropped: AtomicBool::new(false),
            prompt_calls: AtomicUsize::new(0),
            cancel_calls: AtomicUsize::new(0),
            cancel_finished: AtomicUsize::new(0),
            close_calls: AtomicUsize::new(0),
            close_gate: Mutex::new(None),
            close_error: Mutex::new(None),
            close_sends: Mutex::new(None),
            close_panic: AtomicBool::new(false),
            cancel_delay: Mutex::new(Duration::ZERO),
            cancel_watch,
            close_watch,
            hook_rx: AsyncMutex::new(hook_rx),
            program_end: Mutex::new(Some(spec.program_end)),
        });
        (record, forwarder)
    }

    /// Ends the program of this session. A start that was stopped keeps its session id held until then.
    pub fn end_program(&self) {
        drop(lock(&self.program_end).take());
    }

    pub fn hook_url(&self, event: &str) -> TestResult<String> {
        let base = self
            .settings_json_at_create
            .as_ref()
            .and_then(|settings| settings.pointer("/hooks/PermissionRequest/0/hooks/0/url"))
            .and_then(Value::as_str)
            .ok_or("missing PermissionRequest hook url in settings json")?;
        let prefix = base
            .strip_suffix("PermissionRequest")
            .ok_or("unexpected hook url suffix")?;
        Ok(format!("{prefix}{event}"))
    }

    pub fn settings_exists(&self) -> bool {
        self.settings_path.exists()
    }

    pub fn settings_dir_exists(&self) -> bool {
        self.settings_path.parent().is_some_and(Path::exists)
    }

    pub fn session_dropped(&self) -> bool {
        self.session_dropped.load(Ordering::SeqCst)
    }

    pub fn cancel_count(&self) -> usize {
        self.cancel_calls.load(Ordering::SeqCst)
    }

    /// Makes the next close wait until the returned sender sends `true`.
    pub fn hold_close(&self) -> watch::Sender<bool> {
        let (release, gate) = watch::channel(false);
        *lock(&self.close_gate) = Some(gate);
        release
    }

    /// Makes the next close report `error` once it has finished, as a driver that failed to stop would.
    pub fn fail_close(&self, error: DriverError) {
        *lock(&self.close_error) = Some(error);
    }

    /// Makes the next close send `count` copies of `update` after its queue has stopped, so the sends are refused.
    pub fn send_on_close(&self, count: usize, update: SessionUpdate) {
        *lock(&self.close_sends) = Some((count, update));
    }

    /// Makes the next close panic inside the driver.
    pub fn panic_close(&self) {
        self.close_panic.store(true, Ordering::SeqCst);
    }

    pub fn close_count(&self) -> usize {
        self.close_calls.load(Ordering::SeqCst)
    }

    pub fn prompt_count(&self) -> usize {
        self.prompt_calls.load(Ordering::SeqCst)
    }

    pub async fn next_hook_event(&self) -> TestResult<HookEvent> {
        let mut rx = self.hook_rx.lock().await;
        tokio::time::timeout(Duration::from_secs(3), rx.recv())
            .await
            .map_err(|_| "timed out waiting for driver hook event".to_string())?
            .ok_or_else(|| "hook event stream closed".into())
    }
}

pub(crate) struct MockDriverSession {
    pub(crate) record: Arc<MockSessionRecord>,
    pub(crate) behavior: Arc<PromptBehavior>,
    pub(crate) create_error_on_prompt: Arc<Mutex<Option<DriverError>>>,
}

impl Drop for MockDriverSession {
    fn drop(&mut self) {
        self.record.session_dropped.store(true, Ordering::SeqCst);
    }
}

impl DriverSession for MockDriverSession {
    fn prompt(&self, prompt: Vec<ContentBlock>) -> BoxFuture<'_, Result<TurnOutcome, DriverError>> {
        if let Some(error) = lock(&self.create_error_on_prompt).clone() {
            return Box::pin(async move { Err(error) });
        }
        let behavior = self.behavior.clone();
        // Before the prompt counts, because a test can stop it from then on.
        let ctx = MockSessionCtx {
            cancel_rx: self.record.cancel_watch.subscribe(),
            close_rx: self.record.close_watch.subscribe(),
            record: self.record.clone(),
        };
        let call_index = self.record.prompt_calls.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move { behavior(ctx, call_index, prompt).await })
    }

    fn cancel(&self) -> BoxFuture<'_, Result<(), DriverError>> {
        let record = self.record.clone();
        Box::pin(async move {
            record.cancel_calls.fetch_add(1, Ordering::SeqCst);
            record
                .cancel_watch
                .send_modify(|value| *value = value.wrapping_add(1));
            let delay = *lock(&record.cancel_delay);
            if !delay.is_zero() {
                tokio::time::sleep(delay).await;
            }
            record.cancel_finished.fetch_add(1, Ordering::SeqCst);
            Ok(())
        })
    }

    fn close(&self) -> BoxFuture<'_, Result<(), DriverError>> {
        let record = self.record.clone();
        let gate = lock(&record.close_gate).clone();
        let failure = lock(&record.close_error).clone();
        let sends = lock(&record.close_sends).clone();
        Box::pin(async move {
            record.close_calls.fetch_add(1, Ordering::SeqCst);
            record
                .close_watch
                .send_modify(|value| *value = value.wrapping_add(1));
            record
                .cancel_watch
                .send_modify(|value| *value = value.wrapping_add(1));
            crate::mock_driver::pass_gate(gate).await;
            if let Some((count, update)) = sends {
                for _ in 0..count {
                    // The queue has stopped by now, so the send is refused; the close itself still succeeds.
                    let _ = record.updates.send(update.clone()).await;
                }
            }
            if record.close_panic.load(Ordering::SeqCst) {
                panic!("the driver panicked while closing");
            }
            match failure {
                Some(error) => Err(error),
                None => Ok(()),
            }
        })
    }
}
