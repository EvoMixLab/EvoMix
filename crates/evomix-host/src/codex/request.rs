//! What Codex asks and EvoMix cannot show yet. It is refused, so that Codex does not wait forever.

use serde_json::json;

use super::message::Message;
use crate::{Event, Step};

pub fn refuse(method: &str, request: &Message) -> Step {
    let params = &request.params;
    let (key, answer, reason) = match method {
        // Only an input or a connection comes here.
        "item/commandExecution/requestApproval" => {
            let what = match params["networkApprovalContext"]["host"].as_str() {
                Some(host) => format!("to connect to {host}"),
                None => "to type into a running program".to_owned(),
            };
            ("result", json!({ "decision": "decline" }), declined(&what))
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
