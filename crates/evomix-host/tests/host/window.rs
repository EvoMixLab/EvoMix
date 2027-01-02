//! A terminal in a test with real programs, and a view of it with all that it has seen.

use std::path::Path;
use std::time::Duration;

use evomix_host::Pty;
use evomix_host::terminal::{Options, Reported, Terminal, View};
use evomix_protocol::terminal::{Cell, Frame, Input, Line, MouseAction};
use tempfile::NamedTempFile;
use tokio::process::Child;
use tokio::sync::watch;
use tokio::time::sleep;

use crate::TestResult;
use crate::pty::spawn_on;
use crate::support::in_time;

pub const OPTIONS: Options = Options {
    columns: 80,
    rows: 24,
    lines_above: 1000,
    line_break: "\n",
};

/// Runs a script in raw mode on this terminal. Dropping the child kills it.
pub async fn run(
    terminal: &Terminal,
    script: &str,
) -> TestResult<(Child, watch::Receiver<Reported>)> {
    let (columns, rows) = terminal.size();
    let (pty, slave) = Pty::open(rows, columns)?;
    let child = spawn_on(slave, script).await?;
    Ok((child, terminal.run(pty)))
}

/// Waits until the program has written this to its file and nothing else.
pub async fn arrives(file: &Path, expected: &[u8]) -> TestResult {
    let whole = async {
        while std::fs::read(file)? != expected {
            sleep(Duration::from_millis(5)).await;
        }
        TestResult::Ok(())
    };
    in_time(whole).await?
}

/// A script that says `ready`, after these codes, and writes what it reads to the file. Newer versions
/// of `cat` can read up to 1 MiB before they write any of it, so this writes each piece at once. With a
/// language that the computer does not have, Perl would write a warning behind `ready`.
pub fn reader(codes: &str, file: &NamedTempFile) -> String {
    let copy = "syswrite STDOUT, $text while sysread STDIN, $text, 4096";
    format!(
        "printf '{codes}ready'; exec env LC_ALL=C perl -e '{copy}' > '{}'",
        file.path().display()
    )
}

pub struct Window {
    pub view: View,
    /// The whole screen as of the last frame.
    pub frame: Frame,
}

impl Window {
    pub async fn open(terminal: &Terminal) -> Self {
        let view = terminal.open();
        let frame = view.after(0).await;
        Self { view, frame }
    }

    /// Waits for the next frame.
    pub async fn next(&mut self) -> TestResult {
        let newer = in_time(self.view.after(self.frame.revision)).await?;
        assert!(newer.revision > self.frame.revision, "it is newer");
        self.frame.update(newer);
        Ok(())
    }

    pub async fn until(&mut self, expected: impl Fn(&Self) -> bool) -> TestResult {
        while !expected(self) {
            self.next().await?;
        }
        Ok(())
    }

    /// Waits until a row has this text and nothing else.
    pub async fn shows(&mut self, row: &str) -> TestResult {
        self.until(|window| window.rows().iter().any(|text| text == row))
            .await
    }

    pub async fn has_size(&mut self, columns: u16, rows: u16) -> TestResult {
        self.until(|window| (window.frame.columns, window.frame.rows) == (columns, rows))
            .await
    }

    pub fn rows(&self) -> Vec<String> {
        let rows = self.frame.changed.iter();
        rows.map(|(_, line)| text(line)).collect()
    }
}

pub fn text(line: &Line) -> String {
    line.runs.iter().map(|run| run.text.as_str()).collect()
}

pub fn keys(text: &str) -> Input {
    Input::Keys(text.to_owned())
}

/// Something that the mouse does in the top left corner.
pub fn mouse(action: MouseAction) -> Input {
    Input::Mouse {
        action,
        at: Cell { column: 0, row: 0 },
        shift: false,
        option: false,
        control: false,
    }
}
