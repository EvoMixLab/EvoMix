use std::ffi::{OsStr, OsString};
use std::io;
use std::process::Command;

use serde::{Deserialize, Serialize};

/// What a watcher starts. The host sends it first.
#[derive(Serialize, Deserialize)]
pub struct Order {
    program: OsString,
    arguments: Vec<OsString>,
    variables: Vec<(OsString, OsString)>,
    folder: Option<OsString>,
    /// The agent runs on a terminal whose slave is the watcher's standard output, instead of pipes.
    #[serde(default)]
    pub(super) terminal: bool,
}

impl Order {
    /// The agent gets the variables that this command sets, and no others.
    pub fn new(command: &Command) -> Self {
        let variable = |(name, value): (&OsStr, Option<&OsStr>)| Some((name.into(), value?.into()));
        Self {
            program: command.get_program().into(),
            arguments: command.get_args().map(Into::into).collect(),
            variables: command.get_envs().filter_map(variable).collect(),
            folder: command.get_current_dir().map(Into::into),
            terminal: false,
        }
    }

    /// An order for an agent that runs on a terminal: the watcher's standard output is the slave.
    pub fn terminal(command: &Command) -> Self {
        Self {
            terminal: true,
            ..Self::new(command)
        }
    }

    pub fn command(self) -> Command {
        let mut command = Command::new(self.program);
        command
            .args(self.arguments)
            .env_clear()
            .envs(self.variables);
        if let Some(folder) = self.folder {
            command.current_dir(folder);
        }
        command
    }
}

/// What a watcher answers.
#[derive(Serialize, Deserialize)]
pub enum Report {
    /// The agent runs, and this is its process number.
    Started(i32),
    Failed(String),
    /// The agent has ended by itself, or has closed its input, which counts as the same. What is left
    /// of it is removed next.
    Ended,
    /// Nothing is left of the agent. This is how it ended.
    Removed(i32),
}

/// A message, as it goes over the socket.
pub fn line(message: &impl Serialize) -> io::Result<Vec<u8>> {
    let mut line = serde_json::to_vec(message)?;
    line.push(b'\n');
    Ok(line)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_order_without_the_terminal_field_is_for_pipes() {
        let command = Command::new("a");
        let Ok(mut json) = serde_json::to_value(Order::new(&command)) else {
            panic!("an order did not serialize");
        };
        let named = json
            .as_object_mut()
            .is_some_and(|fields| fields.remove("terminal").is_some());
        assert!(named, "an order names its terminal");
        let order = match serde_json::from_str::<Order>(&json.to_string()) {
            Ok(order) => order,
            Err(error) => panic!("an order without the terminal field did not parse: {error}"),
        };
        assert!(!order.terminal);
        assert!(Order::terminal(&command).terminal);
        assert!(!Order::new(&command).terminal);
    }
}
