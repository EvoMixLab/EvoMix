//! What Codex asks and EvoMix cannot show yet. It is refused, so that Codex does not wait forever.

use serde_json::json;

use super::message::Message;
use crate::{Event, Step};

pub fn refuse(method: &str, request: &Message) -> Step {
    let params = &request.params;
    let (key, answer, reason) = match method {
        "mcpServer/elicitation/request" => {
            let question = params["message"].as_str().unwrap_or_default();
            let answer = json!({ "action": "decline", "content": null, "_meta": null });
            let reason =
                format!("Codex asked: {question} EvoMix cannot answer yet, so it declined.");
            ("result", answer, reason)
        }
        _ => {
            let answer = json!({ "code": -32601, "message": "EvoMix cannot answer this yet" });
            let reason = format!("Codex asked for {method}, which EvoMix cannot answer yet.");
            ("error", answer, reason)
        }
    };
    let mut line = json!({ "id": request.id });
    line[key] = answer;
    Step {
        lines: vec![line.to_string()],
        events: vec![Event::Failed(reason)],
        ..Step::default()
    }
}
