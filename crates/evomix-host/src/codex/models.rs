//! Asks Codex for the models that it offers. It needs no session for that.

use std::io::{self, ErrorKind};
use std::path::Path;

use serde::Deserialize;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::net::unix::{OwnedWriteHalf, pipe};

use super::message::{Message, introduction, not_a_message, request};
use super::notice::read;
use crate::output::{in_time, last_errors};
use crate::process::Process;
use crate::{Model, Program};

/// Starts Codex in this folder, and returns when it is gone again.
pub async fn models(codex: &Program, folder: &Path) -> io::Result<Vec<Model>> {
    let mut command = codex.command();
    command.arg("app-server").current_dir(folder);
    let (process, streams) = Process::start(&command).await?;
    let mut server = Server {
        input: streams.input,
        output: BufReader::new(streams.output).lines(),
        last_id: 0,
    };
    let answer = in_time(server.models()).await;
    // Without its input, Codex has to go.
    drop(server);
    let end = process.stop().await;
    match answer {
        Ok(models) => end.map(|_| models),
        Err(error) if error.kind() == ErrorKind::UnexpectedEof => {
            let (status, errors) = (end?.status, last_errors(streams.errors).await?);
            Err(io::Error::other(format!("{status}\n{errors}")))
        }
        Err(error) => Err(error),
    }
}

/// A Codex that answers one question after the other.
struct Server {
    input: OwnedWriteHalf,
    output: Lines<BufReader<pipe::Receiver>>,
    last_id: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Page {
    /// Without the models that Codex hides.
    data: Vec<Offer>,
    next_cursor: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Offer {
    model: String,
    display_name: String,
}

impl Server {
    async fn models(&mut self) -> io::Result<Vec<Model>> {
        self.ask("initialize", &introduction()).await?;
        self.tell(&json!({ "method": "initialized" }).to_string())
            .await;
        let mut models = Vec::new();
        let mut cursor = None;
        loop {
            let page = self.ask("model/list", &json!({ "cursor": cursor })).await?;
            let page: Page = read("model/list", page).map_err(io::Error::other)?;
            models.extend(page.data.into_iter().map(|offer| Model {
                id: offer.model,
                name: offer.display_name,
            }));
            cursor = page.next_cursor;
            if cursor.is_none() {
                return Ok(models);
            }
        }
    }

    /// Fails with `UnexpectedEof` when Codex ends without an answer.
    async fn ask(&mut self, method: &str, params: &Value) -> io::Result<Value> {
        self.last_id += 1;
        self.tell(&request(self.last_id, method, params)).await;
        while let Some(line) = self.output.next_line().await? {
            let message: Message =
                serde_json::from_str(&line).map_err(|_| io::Error::other(not_a_message(&line)))?;
            // Everything else is about something that was not asked.
            if message.method.is_none() && message.id == Some(json!(self.last_id)) {
                let error = message.error.map(|error| io::Error::other(error.message));
                return error.map_or(Ok(message.result), Err);
            }
        }
        Err(ErrorKind::UnexpectedEof.into())
    }

    /// This fails when Codex has ended, and `ask` learns that from its output.
    async fn tell(&mut self, line: &str) {
        let _ = self.input.write_all(format!("{line}\n").as_bytes()).await;
    }
}
