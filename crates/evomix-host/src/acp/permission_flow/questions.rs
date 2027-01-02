//! The questions of Claude as a form. A permission request has no place for what an option means, for several
//! questions at once, or for an answer in a person's own words.

use agent_client_protocol::Error as AcpError;
use agent_client_protocol::v1::schema::RequestPermissionRequest;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::form::{FormAnswer, read_answer};
use super::subagent::SUBAGENT_META_KEY;
use crate::acp::permission_decisions::with_answers;
use crate::acp::permissions::{
    DEFAULT_DENY_MESSAGE, INVALID_OPTION_MESSAGE, allow_decision, deny_decision,
};

const MESSAGE: &str = "Claude Code asks you something";
const NO_ANSWER: &str = "The person did not answer, and wants you to decide.";

#[derive(Deserialize)]
pub(super) struct Questions {
    questions: Vec<Question>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Question {
    question: String,
    #[serde(default)]
    header: String,
    options: Vec<Choice>,
    multi_select: Option<bool>,
}

#[derive(Deserialize)]
struct Choice {
    label: String,
    description: Option<String>,
    /// Only Claude Code 2.1.335 to 2.1.337 has this.
    preview: Option<String>,
}

/// The client has sent a value that was not in the form.
#[derive(Debug, PartialEq, Eq)]
struct NotOffered;

/// What a person has said to one question, as Claude Code wants to have it.
struct Reply {
    words: String,
    notes: Map<String, Value>,
}

impl Questions {
    /// `None` if this is something else, or if nobody could answer it.
    pub fn of(tool: &str, input: &Value) -> Option<Self> {
        // Serde would also read a list, but the answers go into an object.
        if tool != "AskUserQuestion" || !input.is_object() {
            return None;
        }
        let questions = Self::deserialize(input).ok()?;
        let has_all = |one: &Question| {
            let mut labels = one.options.iter().map(|option| &option.label);
            !one.question.is_empty() && !one.options.is_empty() && labels.all(|it| !it.is_empty())
        };
        let can_be_asked =
            !questions.questions.is_empty() && questions.questions.iter().all(has_all);
        can_be_asked.then_some(questions)
    }

    /// The parameters of `elicitation/create`, for the same call as this request.
    pub fn form(&self, request: &RequestPermissionRequest) -> Value {
        let mut fields = Map::new();
        for ([name, own_name], question) in self.named() {
            fields.insert(name, question.field());
            fields.insert(own_name, json!({"type": "string", "title": "Own answer"}));
        }
        json!({
            "sessionId": request.session_id,
            "toolCallId": request.tool_call.tool_call_id,
            "mode": "form",
            "message": MESSAGE,
            "requestedSchema": {"type": "object", "properties": fields},
            "_meta": request.meta,
        })
    }

    /// What Claude Code gets for the answer. `input` is the one of the tool.
    pub fn decision(
        &self,
        input: &Value,
        result: Result<Value, AcpError>,
        request: &RequestPermissionRequest,
    ) -> Value {
        let (reason, ends_turn) = match read_answer(result) {
            Ok(FormAnswer::Accept(content)) => match self.answered(input, content) {
                Ok(Some(answered)) => return allow_decision(Some(&answered), None),
                Ok(None) => (None, false),
                Err(NotOffered) => return deny_decision(INVALID_OPTION_MESSAGE, false),
            },
            Ok(FormAnswer::Decline(reason)) => (reason, false),
            Ok(FormAnswer::Cancel(reason)) => (reason, true),
            Err(message) => return deny_decision(message, false),
        };
        // It would stop only the subagent, and the turn would go on.
        let is_subagent = request
            .meta
            .as_ref()
            .is_some_and(|meta| meta.contains_key(SUBAGENT_META_KEY));
        let ends_turn = ends_turn && !is_subagent;
        let without = if ends_turn {
            DEFAULT_DENY_MESSAGE
        } else {
            NO_ANSWER
        };
        deny_decision(reason.as_deref().unwrap_or(without), ends_turn)
    }

    /// The names of the two fields of each question.
    fn named(&self) -> impl Iterator<Item = ([String; 2], &Question)> {
        let numbered = (1..).zip(&self.questions);
        numbered.map(|(number, question)| {
            let name = format!("question_{number}");
            let own_name = format!("{name}_other");
            ([name, own_name], question)
        })
    }

    /// The input with what the person has said. `None` if that is nothing.
    fn answered(
        &self,
        input: &Value,
        mut content: Map<String, Value>,
    ) -> Result<Option<Value>, NotOffered> {
        let (mut answers, mut annotations) = (Map::new(), Map::new());
        for ([name, own_name], question) in self.named() {
            let own = match content.remove(&own_name) {
                None | Some(Value::Null) => String::new(),
                Some(Value::String(own)) => own,
                Some(_) => return Err(NotOffered),
            };
            let chosen = question.chosen(content.remove(&name).as_ref())?;
            let Some(reply) = question.reply(&chosen, &own) else {
                continue;
            };
            let key = &question.question;
            answers.insert(key.clone(), json!(reply.words));
            if !reply.notes.is_empty() {
                annotations.insert(key.clone(), json!(reply.notes));
            }
        }
        if !content.is_empty() {
            return Err(NotOffered);
        }
        let is_answered = !answers.is_empty();
        Ok(is_answered.then(|| with_answers(input, answers, annotations)))
    }
}

impl Question {
    fn has_several(&self) -> bool {
        self.multi_select == Some(true)
    }

    fn field(&self) -> Value {
        let options: Vec<Value> = self.options.iter().map(Choice::option).collect();
        let (title, text) = (&self.header, &self.question);
        if self.has_several() {
            json!({"type": "array", "title": title, "description": text, "items": {"anyOf": options}})
        } else {
            json!({"type": "string", "title": title, "description": text, "oneOf": options})
        }
    }

    fn chosen(&self, value: Option<&Value>) -> Result<Vec<&Choice>, NotOffered> {
        let values: &[Value] = match value {
            None | Some(Value::Null) => &[],
            Some(Value::Array(values)) if self.has_several() => values.as_slice(),
            Some(value) => std::slice::from_ref(value),
        };
        let find = |value: &Value| {
            let mut options = self.options.iter();
            let found = options.find(|option| *value == *option.label);
            found.ok_or(NotOffered)
        };
        values.iter().map(find).collect()
    }

    /// Several options are one text, as in the terminal.
    fn reply(&self, chosen: &[&Choice], own: &str) -> Option<Reply> {
        let own = Some(own).filter(|own| !own.trim().is_empty());
        let mut words: Vec<&str> = chosen.iter().map(|option| option.label.as_str()).collect();
        let mut notes = Map::new();
        match own {
            Some(own) if self.has_several() || words.is_empty() => words.push(own),
            Some(own) => {
                notes.insert("notes".to_owned(), json!(own));
            }
            None if words.is_empty() => return None,
            None => {}
        }
        if let [option] = chosen
            && let Some(preview) = &option.preview
        {
            notes.insert("preview".to_owned(), json!(preview));
        }
        Some(Reply {
            words: words.join(", "),
            notes,
        })
    }
}

impl Choice {
    fn option(&self) -> Value {
        let mut option = json!({"const": self.label, "title": self.label});
        if let Some(description) = &self.description {
            option["description"] = json!(description);
        }
        if let Some(preview) = &self.preview {
            option["_meta"] = json!({"evomix/preview": preview});
        }
        option
    }
}

#[cfg(test)]
mod tests;
