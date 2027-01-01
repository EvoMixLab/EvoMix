//! A terminal with a shell in it, for the gallery of a development build.

use std::{env, io};

use evomix_host::Process;
use evomix_host::terminal::{Options, Terminal};
use nsh_core::prelude::*;
use tokio::process::Command;

use super::{TerminalNews, terminal_view};
use crate::host::login_shell;

/// What a login shell needs to find everything else by itself.
const VARIABLES: [&str; 4] = ["HOME", "LANG", "PATH", "USER"];

/// The props of a terminal with a shell.
#[derive(Clone, PartialEq, Props)]
pub struct ShellTerminalProps {
    /// What VoiceOver calls the place where text goes in.
    pub label: Prop<SharedString>,
    /// Whether the terminal can be seen. The shell goes on while it cannot.
    #[prop(default = true)]
    pub open: Prop<bool>,
}

/// What a terminal with a shell tells.
#[derive(Event)]
pub enum ShellTerminalEvent {
    /// Its first picture is on the screen, after it was opened.
    Drawn,
}

/// What the view needs, which comes and goes.
#[derive(Clone)]
struct Shell {
    terminal: Terminal,
    label: SharedString,
    tell: Scope<ShellTerminalEvent>,
}

/// A terminal with the login shell of the person at this computer. It shows what every other
/// program does in a terminal, and ends when it goes away.
#[component]
pub fn ShellTerminal(props: ShellTerminalProps, cx: Scope<ShellTerminalEvent>) -> impl IntoElement {
    let terminal = Terminal::new(Options {
        columns: 80,
        rows: 24,
        lines_above: 1000,
        line_break: "\r",
    });
    provide_context(Shell {
        terminal: terminal.clone(),
        label: props.label.get_untracked(),
        tell: cx,
    });
    spawn(async move {
        if let Err(error) = run_shell(&terminal).await {
            log::error!("the shell in the gallery failed: {error}");
        }
    });
    view()
        .flex_1()
        .child(dynamic(move || props.open.get().then(shell_view)))
}

#[component]
fn ShellView() -> impl IntoElement {
    let terminal = use_context::<Shell>().map(|shell| {
        terminal_view(&shell.terminal, shell.label, move |news| {
            if news == TerminalNews::Drawn {
                shell.tell.emit(ShellTerminalEvent::Drawn);
            }
        })
    });
    view().flex_1().children(terminal)
}

/// Ends with the shell. If nobody waits for that any more, the shell ends.
async fn run_shell(terminal: &Terminal) -> io::Result<()> {
    let mut command = Command::new(login_shell());
    command
        .arg("-l")
        .envs(
            VARIABLES
                .iter()
                .filter_map(|name| Some((name, env::var_os(name)?))),
        )
        .env("TERM", "xterm-256color")
        .env("COLORTERM", "truecolor");
    let (columns, rows) = terminal.size();
    let (mut shell, streams) = Process::start_terminal(&command, rows, columns).await?;
    terminal.run(streams.master);
    shell.ended().await;
    shell.stop().await?;
    Ok(())
}
