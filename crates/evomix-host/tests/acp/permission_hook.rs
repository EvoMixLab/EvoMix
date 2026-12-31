//! A `PermissionRequest` hook that Claude Code has posted and that blocks until it is answered.

use std::time::Duration;

use serde_json::{Value, json};
use tokio::task::JoinHandle;

use crate::TestResult;
use crate::http_client::{HttpReply, post_url};

pub(crate) struct PostedHook(JoinHandle<TestResult<HttpReply>>);

impl PostedHook {
    pub(crate) fn post(url: String, body: Value) -> Self {
        Self(tokio::spawn(async move { post_url(&url, &body).await }))
    }

    /// Closes the connection without waiting for the answer.
    pub(crate) fn hang_up(self) {
        self.0.abort();
    }

    pub(crate) async fn reply(self) -> TestResult<HttpReply> {
        self.reply_within(Duration::from_secs(2)).await
    }

    pub(crate) async fn reply_within(self, max: Duration) -> TestResult<HttpReply> {
        tokio::time::timeout(max, self.0)
            .await
            .map_err(|_| "no reply to the PermissionRequest hook in time")??
    }

    pub(crate) async fn decision(self) -> TestResult<Value> {
        decision_of(&self.reply().await?)
    }
}

pub(crate) fn decision_of(reply: &HttpReply) -> TestResult<Value> {
    assert_eq!(
        reply.status, 200,
        "PermissionRequest hook HTTP status must be 200"
    );
    reply
        .json()?
        .pointer("/hookSpecificOutput/decision")
        .cloned()
        .ok_or_else(|| "missing hookSpecificOutput.decision".into())
}

pub(crate) fn denied(message: &str) -> Value {
    json!({"behavior": "deny", "message": message, "interrupt": false})
}
