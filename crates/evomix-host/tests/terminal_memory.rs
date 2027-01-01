//! How much a terminal holds in memory. A program that is made for it can need more than these,
//! because each letter can have a link of 2,048 letters or 16 accents. The tests share one count, so
//! this program has only one test.

use std::alloc::{GlobalAlloc, Layout, System};
use std::error::Error;
use std::io::Write as _;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use evomix_host::Pty;
use evomix_host::terminal::{Options, Screen, Terminal};
use evomix_protocol::terminal::Input;
use fastrand::Rng;
use tempfile::NamedTempFile;
use tokio::process::{Child, Command};

const MB: usize = 1 << 20;

/// Counts what the program holds.
struct Counting;

static HELD: AtomicUsize = AtomicUsize::new(0);
static MOST: AtomicUsize = AtomicUsize::new(0);

#[global_allocator]
static ALLOCATOR: Counting = Counting;

#[expect(unsafe_code, reason = "an allocator cannot be written without it")]
// SAFETY: everything comes from the allocator of the system, and only the sizes are counted.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let held = HELD.fetch_add(layout.size(), Relaxed) + layout.size();
        MOST.fetch_max(held, Relaxed);
        // SAFETY: the caller keeps the rules, which are the same.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, place: *mut u8, layout: Layout) {
        HELD.fetch_sub(layout.size(), Relaxed);
        // SAFETY: as above.
        unsafe { System.dealloc(place, layout) }
    }
}

/// Escape codes with any numbers, and text.
fn random_codes(rng: &mut Rng, size: usize) -> Vec<u8> {
    let mut output = Vec::with_capacity(size + 32);
    while output.len() < size {
        let action = char::from(rng.u8(b'@'..=b'~'));
        let (first, second) = (rng.u32(..70_000), rng.u32(..300));
        output.extend(format!("\x1b[{first};{second}{action}\u{4e16}x\n").bytes());
    }
    output
}

/// Each case: what it is, what the program writes, and how many megabytes may be held at most.
fn cases() -> Vec<(&'static str, Vec<u8>, usize)> {
    let mut rng = Rng::with_seed(60);
    let random = (0..4 * MB).map(|_| rng.u8(..)).collect();
    let codes = random_codes(&mut rng, MB / 2);
    let link = |index| {
        format!(
            "\x1b]8;;https://a.example/{index}{}\x07x",
            "y".repeat(100_000)
        )
    };
    let title = format!("\x1b]0;{}\x07\x1b[22t", "t".repeat(60_000));
    let accents = ["e", &"\u{301}".repeat(MB / 2)].concat();
    let mut endless = b"\x1b]0;".to_vec();
    endless.resize(20 * MB, b'x');
    vec![
        ("random bytes", random, 16),
        ("random codes", codes, 16),
        ("keyboard modes", b"\x1b[>1u".repeat(5000), 4),
        ("a command without an end", endless, 4),
        (
            "long links",
            (0..400).map(link).collect::<String>().into(),
            4,
        ),
        ("long titles", title.repeat(300).into(), 4),
        ("many accents", accents.into(), 4),
        (
            "repeated accents",
            "e\u{301}\x1b[65535b".repeat(1000).into(),
            4,
        ),
        ("a full terminal", full_lines(), 10),
    ]
}

fn full_lines() -> Vec<u8> {
    let line = "\x1b[31mred \x1b[42mgreen\x1b[m ".repeat(20) + "\r\n";
    line.repeat(3000).into()
}

struct Running {
    terminal: Terminal,
    program: Child,
    /// What was held before there was a terminal.
    before: usize,
    _output: NamedTempFile,
}

/// Runs a script whose `$0` is a file with this output.
fn run(script: &str, output: Vec<u8>) -> Result<Running, Box<dyn Error>> {
    let mut file = NamedTempFile::new()?;
    file.write_all(&output)?;
    drop(output);
    let (pty, slave) = Pty::open(50, 200)?;
    let mut command = Command::new("/bin/sh");
    command.args(["-c", &format!("stty raw -echo; {script}")]);
    command.arg(file.path()).kill_on_drop(true);
    command.stdin(slave.try_clone()?).stdout(slave);
    let program = command.spawn()?;
    drop(command);

    let before = HELD.load(Relaxed);
    MOST.store(before, Relaxed);
    let terminal = Terminal::new(Options {
        columns: 200,
        rows: 50,
        lines_above: 1000,
        line_break: "\n",
    });
    terminal.run(pty);
    Ok(Running {
        terminal,
        program,
        before,
        _output: file,
    })
}

/// The most that a terminal has held from the start of its program to the end.
async fn held_during(output: Vec<u8>) -> Result<usize, Box<dyn Error>> {
    let mut running = run("exec cat \"$0\"", output)?;
    let terminal = &running.terminal;
    assert!(terminal.watch(|_| None::<()>).await.is_err(), "the end");
    let most = MOST.load(Relaxed) - running.before;
    assert!(running.program.wait().await?.success());
    assert!(!terminal.has_crashed());
    Ok(most)
}

/// What a full terminal holds after its window has become higher. The emulator makes 1,000 spare
/// rows then.
async fn held_after_a_new_size() -> Result<usize, Box<dyn Error>> {
    let script =
        r#"cat "$0"; printf ready; head -c 1 > /dev/null; cat "$0"; printf done; cat 2> /dev/null"#;
    let running = run(script, full_lines())?;
    let (terminal, view) = (&running.terminal, running.terminal.open());
    terminal.watch(|screen| shows(screen, "ready")).await?;
    view.resize(200, 51);
    let is_higher = |screen: &Screen| (screen.rows() == 51).then_some(());
    terminal.watch(is_higher).await?;
    view.input(Input::Keys("x".to_owned()))?;
    terminal.watch(|screen| shows(screen, "done")).await?;
    Ok(HELD.load(Relaxed) - running.before)
}

/// Whether the row with the cursor has this text.
fn shows(screen: &Screen, text: &str) -> Option<()> {
    let row = i32::from(screen.cursor().row);
    let letters = (0..screen.columns()).filter_map(|column| screen.letter(row, column));
    let row: String = letters.map(|(letter, _)| letter).collect();
    (row.trim_end() == text).then_some(())
}

#[tokio::test]
async fn a_terminal_holds_little() -> Result<(), Box<dyn Error>> {
    for (name, output, limit) in cases() {
        let most = held_during(output).await?;
        println!("{name}: {:.1} MB", most as f64 / MB as f64);
        assert!(most <= limit * MB, "{name}: {most} bytes");
    }
    let held = held_after_a_new_size().await?;
    println!("after a new size: {:.1} MB", held as f64 / MB as f64);
    assert!(held <= 10 * MB, "after a new size: {held} bytes");
    Ok(())
}
