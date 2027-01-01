use super::{ChooseError, Host, NotOffered};
use crate::{Agent, AgentKind, Choices, ClaudeCode, Codex, SessionId};

impl Host {
    /// Keeps what a person has chosen for a session. It counts from the next message on, and an agent that
    /// cannot take it meanwhile starts again for that message. Fails while an answer is running.
    pub async fn choose(&self, session: &SessionId, choices: Choices) -> Result<(), ChooseError> {
        let (host, session) = (self.clone(), session.clone());
        // On a task of its own, as in `start`.
        let work = async move { host.choose_now(&session, choices).await };
        self.store.on_own_task(work).await?
    }

    async fn choose_now(&self, session: &SessionId, choices: Choices) -> Result<(), ChooseError> {
        let run = self.runs.of(session).await;
        let run = run.lock().await;
        let stored = self.store.session(session).await?;
        is_offered(stored.agent, &choices)?;
        if has_less(&choices, &stored.choices) {
            return Err(ChooseError::NoDefault);
        }
        if let Some(run) = &*run {
            if let Some(chosen) = run.choose(choices.clone()).await {
                return chosen;
            }
            // Until its last events are stored, they could say that the next message has gone out. If they
            // cannot be stored, the next message tells why.
            let _ = run.ended().await;
        }
        self.store.choose(session, &choices).await?;
        self.store.show_choices(session, choices, true);
        Ok(())
    }
}

/// Whether there is no value for something that was chosen before.
fn has_less(choices: &Choices, before: &Choices) -> bool {
    (choices.mode.is_none() && before.mode.is_some())
        || (choices.model.is_none() && before.model.is_some())
        || (choices.effort.is_none() && before.effort.is_some())
}

/// Fails if the agent does not have the mode or the effort. Models are not checked, because people can have
/// some that no list has.
pub(super) fn is_offered(agent: AgentKind, choices: &Choices) -> Result<(), NotOffered> {
    match agent {
        AgentKind::Codex => is_offered_by::<Codex>(choices),
        AgentKind::ClaudeCode => is_offered_by::<ClaudeCode>(choices),
    }
}

fn is_offered_by<A: Agent>(choices: &Choices) -> Result<(), NotOffered> {
    let missing = |value| {
        Err(NotOffered {
            agent: A::KIND,
            value,
        })
    };
    if let Some(mode) = choices.mode
        && !A::MODES.contains(&mode)
    {
        return missing(format!("mode {}", mode.stored()));
    }
    if let Some(effort) = &choices.effort
        && A::EFFORTS.is_some_and(|efforts| !efforts.contains(&effort.as_str()))
    {
        return missing(format!("effort {effort}"));
    }
    Ok(())
}
