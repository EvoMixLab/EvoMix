//! How fast a terminal is. `AGENTS.md` says how to run these tests, and the numbers only count on a
//! computer that has nothing else to do.

use std::error::Error;
use std::io::Write as _;
use std::time::{Duration, Instant};

use evomix_host::Pty;
use evomix_host::terminal::{Options, Terminal, View};
use evomix_protocol::terminal::{Frame, Input};
use tokio::process::{Child, Command};
use tokio::time::sleep;

const MB: usize = 1 << 20;

/// Runs a script in raw mode on a terminal of its own.
fn run(script: &str) -> Result<(Terminal, Child), Box<dyn Error>> {
    let (pty, slave) = Pty::open(50, 200)?;
    let mut command = Command::new("/bin/sh");
    command.args(["-c", &format!("stty raw -echo; {script}")]);
    command.stdin(slave.try_clone()?).stdout(slave);
    let program = command.kill_on_drop(true).spawn()?;
    let terminal = Terminal::new(Options {
        columns: 200,
        rows: 50,
        lines_above: 1000,
        line_break: "\n",
    });
    terminal.run(pty);
    Ok((terminal, program))
}

/// Asks for one frame after the other, as somebody who looks at the terminal does.
async fn look(view: View) -> u64 {
    let (mut frames, mut frame) = (1, view.after(0).await);
    while !frame.ended {
        frame = view.after(frame.revision).await;
        frames += 1;
    }
    frames
}

fn letters(frame: &Frame) -> usize {
    let runs = frame.changed.iter().flat_map(|(_, line)| &line.runs);
    runs.map(|run| run.text.len()).sum()
}

async fn load() -> Result<String, Box<dyn Error>> {
    let uptime = Command::new("uptime").output().await?;
    let uptime = String::from_utf8(uptime.stdout)?;
    let load = uptime.split("load average").nth(1).unwrap_or(&uptime);
    Ok(format!("load average{}", load.trim_end()))
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "measures times"]
async fn a_key_is_in_a_frame_within_10_ms() -> Result<(), Box<dyn Error>> {
    let others = [
        run("exec yes")?,
        // This costs the emulator most.
        run(r#"exec yes "$(printf '\033[2J')""#)?,
    ];
    for (terminal, _) in &others {
        tokio::spawn(look(terminal.open()));
    }
    // Before the program is ready, the terminal shows each key once more by itself.
    let ready = "ready";
    let (terminal, _program) = run(&format!("printf {ready}; exec cat"))?;
    let view = terminal.open();
    let mut frame = view.after(0).await;
    while letters(&frame) < ready.len() {
        frame.update(view.after(frame.revision).await);
    }
    let mut times = Vec::new();
    for count in 1..=200 {
        sleep(Duration::from_millis(20)).await;
        let pressed = Instant::now();
        view.input(Input::Keys("x".to_owned()))?;
        while letters(&frame) < ready.len() + count {
            frame.update(view.after(frame.revision).await);
        }
        times.push(pressed.elapsed());
    }
    assert_eq!(letters(&frame), ready.len() + 200);
    times.sort();
    let (middle, most) = (times[100], times[190]);
    println!(
        "a key: {middle:?} in the middle, 95 % within {most:?}, {}",
        load().await?
    );
    assert!(most <= Duration::from_millis(10), "{most:?}");
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "measures times"]
async fn ten_megabytes_take_at_most_a_second() -> Result<(), Box<dyn Error>> {
    let line = "\x1b[31mred \x1b[1;42mgreen\x1b[m and plain text, as programs print it\r\n";
    let mut file = tempfile::NamedTempFile::new()?;
    file.write_all(line.repeat(10 * MB / line.len() + 1).as_bytes())?;
    let began = Instant::now();
    let (terminal, _program) = run(&format!("exec cat '{}'", file.path().display()))?;
    let frames = look(terminal.open()).await;
    let took = began.elapsed();
    println!("10 MB: {took:?} and {frames} frames, {}", load().await?);
    assert!(took <= Duration::from_secs(1), "{took:?}");
    Ok(())
}
