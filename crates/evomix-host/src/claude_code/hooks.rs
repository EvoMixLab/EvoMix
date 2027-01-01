//! Reading a session's hook events after it is ready: display batches and the ends of turns.

use std::sync::Arc;

use crate::acp::HookEventStream;
use crate::acp::hook_types::HookEvent;
use crate::acp::turn::TurnEndSignal;
use crate::claude_pty::display::Batch;

use crate::claude_code::state::Shared;

/// Reads hook events until the stream ends or fails; a failure marks the session broken.
pub(crate) async fn consume(mut hooks: HookEventStream, shared: Arc<Shared>) {
    let mut fault = hooks.fault_watch();
    let mut end = shared.end_watch();
    loop {
        tokio::select! {
            event = hooks.recv() => match event {
                Some(event) => on_event(event, &shared).await,
                None => {
                    shared.fail(
                        "hook_fault",
                        LOST_HOOKS_DETAIL.to_owned(),
                        LOST_HOOKS.to_owned(),
                    );
                    break;
                }
            },
            changed = fault.changed() => {
                if changed.is_err() {
                    shared.fail(
                        "hook_fault",
                        LOST_HOOKS_DETAIL.to_owned(),
                        LOST_HOOKS.to_owned(),
                    );
                    break;
                }
                if let Some(reason) = fault.borrow().clone() {
                    shared.fail("hook_fault", reason.clone(), lost_event(&reason));
                    break;
                }
            }
            changed = end.changed() => {
                if changed.is_err() {
                    break;
                }
                let Some(detail) = end.borrow().clone() else {
                    continue;
                };
                // Hooks queued before the end still go out before the turn ends.
                while let Ok(event) = hooks.try_recv() {
                    on_event(event, &shared).await;
                }
                shared.agent_ended(detail).await;
                break;
            }
        }
    }
}

/// What was wrong when the hooks of Claude Code are gone for good.
const LOST_HOOKS_DETAIL: &str = "the hook stream of Claude Code ended";

/// What the session says when the hooks of Claude Code are gone for good.
const LOST_HOOKS: &str = "EvoMix lost the hooks of Claude Code, so it no longer knows this session's state. Close the session and open it again; the conversation is complete in Claude Code's record.";

/// What the session says when an event of Claude Code was lost, naming it.
fn lost_event(reason: &str) -> String {
    format!(
        "EvoMix lost an event from Claude Code ({reason}), so it no longer knows this session's state. Close the session and open it again; the conversation is complete in Claude Code's record."
    )
}

async fn on_event(event: HookEvent, shared: &Shared) {
    if !matches!(event, HookEvent::SessionStart(_)) {
        shared.http_hook_arrived();
    }
    match event {
        HookEvent::UserPromptSubmit(hook) => {
            let accepted =
                shared.prompt_accepted(hook.prompt_id.as_deref(), hook.prompt.as_deref());
            if !accepted {
                // A prompt that is not EvoMix's message is work that Claude Code started itself.
                shared.own_work_begins(hook.prompt_id.clone()).await;
            }
        }
        HookEvent::MessageDisplay(hook) => {
            // A hook from a subagent carries its agent id; that text is not part of the conversation.
            if hook.extra.contains_key("agent_id") {
                return;
            }
            shared.own_work_begins(hook.prompt_id.clone()).await;
            shared
                .on_display(Batch {
                    message_id: hook.message_id,
                    prompt_id: hook.prompt_id.unwrap_or_default(),
                    index: hook.index,
                    last: hook.is_final,
                    delta: hook.delta,
                })
                .await;
        }
        other => {
            if let Some((prompt_id, signal)) = turn_end(&other) {
                shared.on_hook_end(prompt_id, signal).await;
            }
        }
    }
}

/// The hook that says how a turn ended. Stop is not always the end: the person's own Stop hooks
/// can make Claude Code go on, so the turn ends at its last row in the transcript.
fn turn_end(event: &HookEvent) -> Option<(Option<String>, TurnEndSignal)> {
    match event {
        HookEvent::Stop(_) | HookEvent::StopFailure(_) | HookEvent::Interrupt(_) => {
            let prompt_id = event.prompt_id().map(str::to_owned);
            let signal = TurnEndSignal::from_hook(event)?;
            Some((prompt_id, signal))
        }
        _ => None,
    }
}
