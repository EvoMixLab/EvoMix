//! Stores the answers to requests, and passes them on to the agent.

use evomix_protocol::{About, Answer, Input, Misfit, Question, Request, Value, What};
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
        if let Some(misfit) = refusal_misfit::<A>(&answer) {
            return Err(AnswerError::Unfit(vec![misfit]));
        }
        let (kept, reason) =
            split_answer::<A>(&request, number, answer, self.delivery.has_open_text());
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

/// The answer that the agent gets, and the reason that comes before it as a message of its own.
fn split_answer<A: Agent>(
    request: &Request,
    number: u64,
    answer: Answer,
    has_open_text: bool,
) -> (Answer, Option<Message>) {
    let (for_agent, reason) = split_reason::<A>(number, answer);
    // A reason sent as a message is open text too, so the refusal goes on with it.
    let open = has_open_text || reason.is_some();
    (kept_as(request, for_agent, open), reason)
}

/// A reason comes as one message, so it must fit what the agent takes in one message.
fn reason_misfit(text: &str, longest_text: usize) -> Option<Misfit> {
    (text.chars().count() > longest_text).then_some(Misfit {
        question: None,
        what: What::TooLong,
    })
}

/// The reason of a refusal must fit what the agent takes, in a message or with the refusal.
fn refusal_misfit<A: Agent>(answer: &Answer) -> Option<Misfit> {
    match answer {
        Answer::Refuse {
            reason: Some(text), ..
        } => reason_misfit(text, A::LONGEST_TEXT),
        _ => None,
    }
}

/// While the agent has text it has not taken, a refusal goes on where the request allows it.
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

#[cfg(test)]
mod tests {
    use evomix_protocol::{About, Answer, Misfit, Refusals, Request, What};

    use super::{reason_misfit, refusal_misfit, split_answer};
    use crate::codex::Codex;
    use crate::{Agent, ClaudeCode};

    fn request() -> Request {
        Request {
            subagent: None,
            call: None,
            reason: None,
            refusals: Refusals {
                ends_turn: true,
                goes_on: true,
                with_reason: true,
            },
            about: About::Terminal,
        }
    }

    #[test]
    fn a_reason_goes_on_the_turn_when_the_agent_takes_it_as_a_message() {
        let refuse = Answer::Refuse {
            reason: Some("Another way".to_owned()),
            goes_on: false,
        };
        let (kept, reason) = split_answer::<Codex>(&request(), 7, refuse, false);
        assert_eq!(
            kept,
            Answer::Refuse {
                reason: None,
                goes_on: true,
            }
        );
        assert_eq!(
            reason.map(|message| message.text),
            Some("Another way".to_owned())
        );
    }

    #[test]
    fn a_refusal_reason_is_checked_even_when_the_agent_takes_it_with_the_refusal() {
        let refuse = |reason: String| Answer::Refuse {
            reason: Some(reason),
            goes_on: false,
        };
        let too_long = "a".repeat(ClaudeCode::LONGEST_TEXT + 1);
        assert_eq!(
            refusal_misfit::<ClaudeCode>(&refuse(too_long)),
            Some(Misfit {
                question: None,
                what: What::TooLong,
            })
        );
        let longest = "a".repeat(ClaudeCode::LONGEST_TEXT);
        assert_eq!(refusal_misfit::<ClaudeCode>(&refuse(longest)), None);
    }

    #[test]
    fn a_reason_longer_than_the_agent_takes_is_unfit() {
        assert_eq!(reason_misfit("abc", 3), None);
        assert_eq!(
            reason_misfit("abcd", 3),
            Some(Misfit {
                question: None,
                what: What::TooLong,
            })
        );
    }
}
