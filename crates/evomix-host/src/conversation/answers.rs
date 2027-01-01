//! Stores the answers to requests, and passes them on to the agent.

use evomix_protocol::{About, Answer, Input, Question, Request, Value};
use tokio::sync::oneshot;

use super::Conversation;
use crate::message::Message;
use crate::{Agent, AnswerError, Event, MessageId};

impl<A: Agent> Conversation<A> {
    /// Stores the answer, and only then passes it on. The reply says whether the answer was stored.
    pub(super) async fn answer(
        &mut self,
        number: u64,
        answer: Answer,
        reply: oneshot::Sender<Result<(), AnswerError>>,
    ) {
        let result = self.store_answer(number, answer).await;
        // The caller may have stopped waiting.
        let _ = reply.send(result);
    }

    async fn store_answer(&mut self, number: u64, answer: Answer) -> Result<(), AnswerError> {
        let (id, request) = self.journal.request(number).ok_or(AnswerError::Settled)?;
        let misfits = request.misfits(&answer);
        if !misfits.is_empty() {
            return Err(AnswerError::Unfit(misfits));
        }
        let (for_agent, reason) = split_reason::<A>(number, answer);
        let kept = kept_as(&request, for_agent, self.delivery.has_open_text());
        let ends_turn =
            request.subagent.is_none() && matches!(kept, Answer::Refuse { goes_on: false, .. });
        let answered = Event::Answered {
            id: id.clone(),
            answer: hidden(&request, kept.clone()),
        };
        let reason_number = self
            .journal
            .answer(reason.clone(), answered)
            .await
            .map_err(AnswerError::Store)?;
        let reason = reason_number.zip(reason);
        let reaction = self.delivery.answer(&id, &kept, reason, ends_turn);
        self.apply(reaction);
        Ok(())
    }
}

/// A reason that the agent does not take comes as a message of its own, just before the answer.
fn split_reason<A: Agent>(number: u64, answer: Answer) -> (Answer, Option<Message>) {
    match answer {
        Answer::Refuse { reason, goes_on } => {
            let reason = reason.filter(|text| !text.is_empty());
            match reason {
                Some(text) if !A::TAKES_REASONS => (
                    Answer::Refuse {
                        reason: None,
                        goes_on,
                    },
                    Some(Message {
                        id: MessageId(format!("reason-{number}")),
                        text,
                        attachments: Vec::new(),
                    }),
                ),
                reason => (Answer::Refuse { reason, goes_on }, None),
            }
        }
        other => (other, None),
    }
}

/// While the agent has a text that it has not taken, its turn goes on. A refusal that would end the
/// turn then goes on as well, where the request offers that, so the agent and the journal agree.
fn kept_as(request: &Request, answer: Answer, has_open_text: bool) -> Answer {
    match answer {
        Answer::Refuse {
            reason,
            goes_on: false,
        } if has_open_text && request.subagent.is_none() && request.refusals.goes_on => {
            Answer::Refuse {
                reason,
                goes_on: true,
            }
        }
        other => other,
    }
}

/// A secret reaches the agent, but is stored as hidden.
fn hidden(request: &Request, answer: Answer) -> Answer {
    match (&request.about, answer) {
        (About::Questions { questions, .. }, Answer::Reply(values)) => Answer::Reply(
            values
                .into_iter()
                .enumerate()
                .map(|(index, value)| hide_if_secret(questions.get(index), value))
                .collect(),
        ),
        (_, answer) => answer,
    }
}

fn hide_if_secret(question: Option<&Question>, value: Option<Value>) -> Option<Value> {
    match (question, value) {
        (
            Some(Question {
                input: Input::Text { secret: true, .. },
                ..
            }),
            Some(Value::Text(_)),
        ) => Some(Value::Hidden),
        (_, value) => value,
    }
}
