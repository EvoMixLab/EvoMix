//! The program on a terminal, and the task that reads, writes and gives it its size.

use std::future::pending;
use std::sync::Arc;

use tokio::select;
use tokio::sync::{Semaphore, watch};
use tokio::task::yield_now;
use tokio::time::{Instant, sleep_until};

use super::input::paste;
use super::keyboard::Keyboard;
use super::queue::Queue;
use super::screen::{Crashed, Said};
use super::shared::Shared;
use super::{Ended, Reported, Screen};
use crate::pty::Pty;

/// How much is read at once. Nobody else can look at the screen while the emulator takes it in.
const READ: usize = 4096;

pub(super) struct Running {
    pub number: u64,
    pub screen: Screen,
    pub queue: Queue,
    pub keyboard: Keyboard,
    /// Whoever wants to write a message waits for this. It closes when the program ends.
    pub turn: Arc<Semaphore>,
    /// The number of the last piece of the queue that is written.
    pub written: watch::Sender<u64>,
    /// Wakes the task when there is something to write, or a new size. When it is gone, the task
    /// ends.
    bell: watch::Sender<()>,
}

impl Running {
    pub(super) fn new(number: u64, screen: Screen) -> Self {
        Self {
            number,
            screen,
            queue: Queue::default(),
            keyboard: Keyboard::default(),
            turn: Arc::new(Semaphore::new(1)),
            written: watch::Sender::default(),
            bell: watch::Sender::default(),
        }
    }

    pub(super) fn ring(&self) {
        self.bell.send_replace(());
    }

    /// Puts something into the queue that the host writes, and gives its number.
    pub(super) fn write(&mut self, bytes: Vec<u8>) -> u64 {
        self.queue.add(bytes);
        self.ring();
        self.queue.added()
    }

    /// Gives the keyboard back to people, and puts in what they have typed in the meantime. Gives
    /// the number of the last piece in the queue.
    pub(super) fn free_keyboard(&mut self) -> u64 {
        let text = self.keyboard.free();
        // Claude Code takes an empty paste for a picture, so there must not be one.
        if !text.is_empty() {
            self.screen.set_last_input(Instant::now());
            return self.write(paste(&text, self.screen.wants().marked_paste));
        }
        self.queue.added()
    }

    pub(super) fn read(&mut self, output: &[u8]) -> Result<Said, Crashed> {
        let said = self.screen.read(output)?;
        Ok(self.take_in(said))
    }

    fn give_up_waiting(&mut self) -> Result<Said, Crashed> {
        let said = self.screen.give_up_waiting()?;
        Ok(self.take_in(said))
    }

    fn take_in(&mut self, said: Said) -> Said {
        if !said.answers.is_empty() {
            self.queue.add_answers(&said.answers);
            self.ring();
        }
        // In the same step in which the screen has changed, so that no key can slip in between.
        self.keyboard.look(&self.screen);
        said
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.turn.close();
    }
}

/// Goes on until the terminal has ended, the emulator has crashed, or another program has taken the
/// place of this one. It does not need anybody who looks at the terminal.
pub(super) struct Task {
    shared: Arc<Shared>,
    pub pty: Pty,
    number: u64,
    bell: watch::Receiver<()>,
    reported: watch::Sender<Reported>,
}

impl Task {
    pub(super) fn new(shared: Arc<Shared>, pty: Pty, running: &Running) -> Self {
        Self {
            shared,
            pty,
            number: running.number,
            bell: running.bell.subscribe(),
            reported: watch::Sender::default(),
        }
    }

    pub(super) fn reported(&self) -> watch::Receiver<Reported> {
        self.reported.subscribe()
    }

    /// Reads and writes at the same time. So a program that does not read holds up nothing that it
    /// prints, and one that prints without a pause still gets what people type.
    pub(super) async fn run(self) {
        let _: Result<(), Ended> = select! {
            end = self.read() => end,
            end = self.write(self.bell.clone()) => end,
            end = self.keep_time(self.bell.clone()) => end,
        };
    }

    pub(super) async fn read(&self) -> Result<(), Ended> {
        let mut buffer = vec![0; READ];
        // Until then the end of a marked screen is awaited.
        let mut deadline = None;
        loop {
            let said;
            select! {
                // The end of a marked screen may be there although its time is up.
                biased;
                count = self.pty.read(&mut buffer) => {
                    let count = count.ok().filter(|&count| count > 0).ok_or(Ended)?;
                    let mut state = self.shared.state();
                    let running = state.program(self.number)?;
                    said = running.read(&buffer[..count])?;
                    deadline = running.screen.deadline();
                }
                () = reached(deadline) => {
                    let mut state = self.shared.state();
                    let running = state.program(self.number)?;
                    said = running.give_up_waiting()?;
                    deadline = running.screen.deadline();
                }
            }
            // This waits for everybody who looks at the reports. They may use the terminal
            // meanwhile, so the state must not be locked here.
            self.reported
                .send_if_modified(|reported| reported.add(&said));
            self.shared.changed();
            // Without this, the task reads on while there is output, and nothing else is done.
            yield_now().await;
        }
    }

    async fn write(&self, mut bell: watch::Receiver<()>) -> Result<(), Ended> {
        loop {
            let piece = self.shared.state().program(self.number)?.queue.next();
            let Some(piece) = piece else {
                bell.changed().await.map_err(|_| Ended)?;
                continue;
            };
            if self.pty.write_all(piece.bytes()).await.is_err() {
                // The terminal has ended. The reader says so after the last of what it can read.
                return pending().await;
            }
            let mut state = self.shared.state();
            let running = state.program(self.number)?;
            running.written.send_replace(running.queue.finish(&piece));
        }
    }

    /// Gives the program a new size as soon as it counts, and lets the views say that text waits.
    async fn keep_time(&self, mut bell: watch::Receiver<()>) -> Result<(), Ended> {
        loop {
            let next = self.shared.state().next_time(self.number)?;
            select! {
                () = reached(next) => {
                    let size = self.shared.state().time_has_come(self.number)?;
                    if let Some((columns, rows)) = size {
                        // This fails only after the end, and the reader sees that as well.
                        let _ = self.pty.resize(rows, columns);
                    }
                    self.shared.changed();
                }
                rung = bell.changed() => rung.map_err(|_| Ended)?,
            }
        }
    }
}

/// Also if the task is stopped from outside: whoever waits has to hear that the terminal is closed.
impl Drop for Task {
    fn drop(&mut self) {
        let mut state = self.shared.state();
        if state.program(self.number).is_ok() {
            state.finish();
        }
        drop(state);
        self.shared.changed();
    }
}

/// Returns at this time. Without one, never.
pub(super) async fn reached(time: Option<Instant>) {
    match time {
        Some(time) => sleep_until(time).await,
        None => pending().await,
    }
}
