use std::io;
use std::process::Stdio;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use evomix_host::Pty;
use evomix_host::terminal::{Options, Screen, Terminal};
use evomix_native::{TerminalNews, terminal_view};
use nsh_core::Size;
use nsh_core::element::engine_context;
use nsh_core::platform::Os;
use nsh_core::prelude::*;
use nsh_engine::EngineConfig;
use nsh_testing::{Headless, LayoutNode, windowed_root};
use tokio::process::Command;

pub const LABEL: &str = "label:Terminal of Claude Code";
/// A field that can have the keyboard as well. It is in the free space around the letters.
pub const FIELD: &str = "label:Another field";
/// Room for 80 by 24. A letter is 6.6 points wide without a window, and there are 8 points around.
pub const USUAL: (f32, f32) = (16.0 + 80.5 * 6.6, 16.0 + 24.5 * 14.0);
/// Longer than the tools wait by themselves, because GitHub's machines can be slow.
pub const PATIENCE: Duration = Duration::from_secs(60);

/// A screen with nothing but a terminal, in which this script runs in raw mode.
#[derive(Clone)]
pub struct Given {
    pub terminal: Terminal,
    pub script: String,
    /// The view comes only when the program has shown something.
    pub comes_later: bool,
    pub has_field: bool,
    /// How much larger the person wants all letters.
    pub font_scale: f32,
    /// What the view has told the screen around it.
    pub news: Arc<Mutex<Vec<TerminalNews>>>,
}

impl Given {
    pub fn new(script: &str) -> Self {
        let options = Options {
            columns: 200,
            rows: 50,
            lines_above: 1000,
            line_break: "\n",
        };
        Self {
            terminal: Terminal::new(options),
            script: script.to_owned(),
            comes_later: false,
            has_field: false,
            font_scale: 1.0,
            news: Arc::default(),
        }
    }

    pub fn open(&self, size: (f32, f32)) -> Result<Headless, String> {
        let mut config = EngineConfig::new(windowed_root::<TestScreen>());
        config.viewport = Size::new(px(size.0), px(size.1));
        config.environment.os = Os::MacOs;
        config.environment.font_scale = self.font_scale;
        config.context = config.context.with(self.clone());
        Headless::start(config).map_err(|error| error.to_string())
    }

    pub fn news(&self) -> Vec<TerminalNews> {
        let news = self.news.lock();
        news.unwrap_or_else(PoisonError::into_inner).clone()
    }
}

/// Runs the program, also while nobody looks at it.
#[component]
fn TestScreen() -> impl IntoElement {
    let given = engine_context::<Given>();
    let is_there = signal(given.as_ref().is_some_and(|given| !given.comes_later));
    let has_field = given.as_ref().is_some_and(|given| given.has_field);
    if let Some(given) = given {
        spawn(async move {
            if let Err(error) = run(&given.terminal, &given.script, is_there).await {
                panic!("the program did not start: {error}");
            }
        });
    }
    view()
        .flex_1()
        .child(dynamic(move || is_there.get().then(one_terminal)))
        .children(has_field.then(another_field))
}

fn another_field() -> impl IntoElement {
    input()
        .accessibility_label("Another field")
        .absolute()
        .top_0()
        .right_0()
        .w(px(8.0))
        .h(px(8.0))
}

#[component]
fn OneTerminal() -> impl IntoElement {
    let terminal = engine_context::<Given>().map(|given| {
        let label = "Terminal of Claude Code".into();
        let news = Arc::clone(&given.news);
        terminal_view(&given.terminal, label, move |told| {
            let news = news.lock();
            news.unwrap_or_else(PoisonError::into_inner).push(told);
        })
    });
    view().flex_1().children(terminal)
}

async fn run(terminal: &Terminal, script: &str, is_there: Signal<bool>) -> io::Result<()> {
    let (columns, rows) = terminal.size();
    let (pty, slave) = Pty::open(rows, columns)?;
    let mut program = Command::new("/bin/sh")
        .args(["-c", &format!("stty raw -echo; {script}")])
        .stdin(Stdio::from(slave.try_clone()?))
        .stdout(Stdio::from(slave.try_clone()?))
        .stderr(Stdio::from(slave))
        .kill_on_drop(true)
        .spawn()?;
    terminal.run(pty);
    let first = |screen: &Screen| screen.letter(0, 0).filter(|(letter, _)| *letter != ' ');
    // An error means that the program has ended without showing anything.
    let _ = terminal.watch(first).await;
    is_there.set(true);
    program.wait().await?;
    Ok(())
}

pub fn start(script: &str, size: (f32, f32)) -> Result<Headless, String> {
    Given::new(script).open(size)
}

/// Whether one of the rows is this text.
pub fn shows(text: &str) -> impl Fn(&[String]) -> bool {
    move |rows| rows.iter().any(|row| row == text)
}

pub trait Seen {
    /// The rows that can be seen, from the top.
    fn rows(&self) -> Vec<String>;
    /// Fails if the rows do not become like this within a minute.
    fn until_rows(&mut self, what: &str, are: impl Fn(&[String]) -> bool) -> Result<(), String>;
    /// Waits for what the view looks like after the end of the program.
    fn until_ended(&mut self) -> Result<(), String>;
}

impl Seen for Headless {
    fn rows(&self) -> Vec<String> {
        rows(&self.screen().layout_nodes())
    }

    fn until_rows(&mut self, what: &str, are: impl Fn(&[String]) -> bool) -> Result<(), String> {
        let waited = self.wait_until(what, PATIENCE, |screen| are(&rows(&screen.layout_nodes())));
        waited.map_err(|error| format!("{error}\nthe rows are {:?}", self.rows()))
    }

    fn until_ended(&mut self) -> Result<(), String> {
        self.wait_until("a gray screen", PATIENCE, |screen| {
            let style = screen.view_style("id:terminal");
            style.is_ok_and(|style| style.is_some_and(|style| style.opacity == 0.5_f32))
        })
    }
}

/// Parts of a row that differ in their style or width are texts of their own.
fn rows(nodes: &[LayoutNode]) -> Vec<String> {
    let place = |node: &LayoutNode| (node.bounds.origin.y.0, node.bounds.origin.x.0);
    let terminal = nodes
        .iter()
        .find(|node| node.test_id.as_deref() == Some("terminal"));
    let Some(area) = terminal.map(|node| node.bounds) else {
        return Vec::new();
    };
    let mut seen: Vec<_> = nodes
        .iter()
        .filter(|node| !node.hidden && area.contains(&node.bounds.center()))
        .filter_map(|node| Some((place(node), node.text.as_ref()?.text.text.to_string())))
        .collect();
    seen.sort_by(|(one, _), (two, _)| one.0.total_cmp(&two.0).then(one.1.total_cmp(&two.1)));
    let mut rows: Vec<(f32, String)> = Vec::new();
    for ((top, _), text) in seen {
        match rows.last_mut() {
            Some((known, row)) if top - *known < 7.0 => row.push_str(&text),
            _ => rows.push((top, text)),
        }
    }
    rows.into_iter().map(|(_, row)| row).collect()
}
