//! Reading a session's hook events after it is ready: display batches and the ends of turns.

use std::sync::Arc;

use crate::acp::HookEventStream;
use crate::acp::hook_types::HookEvent;
use crate::acp::turn::TurnEndSignal;
use crate::claude_pty::display::Batch;

use crate::claude_code::state::Shared;
use crate::claude_code::turn::TurnEnd;

/// Reads hook events until the stream ends or fails; a failure marks the session broken.
pub(crate) async fn consume(mut hooks: HookEventStream, shared: Arc<Shared>) {
    let mut fault = hooks.fault_watch();
    let mut end = shared.end_watch();
    loop {
        tokio::select! {
            event = hooks.recv() => match event {
                Some(event) => on_event(event, &shared).await,
                None => {
                    shared.fail("Claude Code's hooks stopped".to_owned());
                    break;
                }
            },
            changed = fault.changed() => {
                if changed.is_err() {
                    shared.fail("Claude Code's hooks stopped".to_owned());
                    break;
                }
                if let Some(reason) = fault.borrow().clone() {
                    shared.fail(format!("Claude Code's hooks failed: {reason}"));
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

async fn on_event(event: HookEvent, shared: &Shared) {
    match event {
        HookEvent::MessageDisplay(hook) => {
            // A hook from a subagent carries its agent id; that text is not part of the conversation.
            if hook.extra.contains_key("agent_id") {
                return;
            }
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
            if let Some(end) = turn_end(&other) {
                shared.turns().end(end);
            }
        }
    }
}

/// The one place that decides a turn has ended. Stop is not always the end: the person's own Stop
/// hooks can make Claude Code go on.
fn turn_end(event: &HookEvent) -> Option<TurnEnd> {
    match event {
        HookEvent::Stop(_) | HookEvent::StopFailure(_) | HookEvent::Interrupt(_) => {
            let prompt_id = event.prompt_id().map(str::to_owned);
            let signal = TurnEndSignal::from_hook(event)?;
            Some(TurnEnd::Signal { prompt_id, signal })
        }
        _ => None,
    }
}
