//! What Codex asks EvoMix. Nobody can be asked before #14, so every request is refused, and Codex
//! does not wait forever.

use serde_json::json;

use super::message::Message;
use crate::{Event, Step};

pub fn refuse(method: &str, request: &Message) -> Step {
    let params = &request.params;
    let (key, answer, reason) = match method {
        "item/commandExecution/requestApproval" => {
            let command = params["command"]
                .as_str()
                .map(|command| format!("`{command}`"));
            let what = format!("to run {}", command.as_deref().unwrap_or("a command"));
            ("result", json!({ "decision": "decline" }), declined(&what))
        }
        "item/fileChange/requestApproval" => {
            let answer = json!({ "decision": "decline" });
            ("result", answer, declined("to change files"))
        }
        "item/permissions/requestApproval" => {
            let answer = json!({ "permissions": {}, "scope": "turn" });
            let reason = "Codex asked for more permissions, which needs your approval. \
                EvoMix cannot ask you yet, so it granted none.";
            ("result", answer, reason.to_owned())
        }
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

fn declined(what: &str) -> String {
    format!(
        "Codex asked {what}, which needs your approval. EvoMix cannot ask you yet, so it declined."
    )
}
