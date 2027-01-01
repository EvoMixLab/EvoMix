//! A message on its way into the program. As long as it goes in, nobody else writes.

use std::sync::Arc;
use std::time::Duration;

use tokio::select;
use tokio::sync::OwnedSemaphorePermit;
use tokio::time::timeout;

use super::program::{Running, reached};
use super::shared::Shared;
use super::{Ended, Screen};

/// The right to write. It ends with `finish`. One that is dropped ends in the same way, so no text
/// gets lost. What its functions call to look at a screen must not use the terminal or look at its
/// reports, because both can wait for it.
pub struct Writing {
    shared: Arc<Shared>,
    /// The program for which this was taken.
    number: u64,
    /// The next one begins when this is gone. `None` if the program has ended before its turn.
    turn: Option<OwnedSemaphorePermit>,
}

impl Writing {
    pub(super) async fn begin(shared: Arc<Shared>) -> Self {
        let running = shared.state().running().map(|running| {
            let turn = Arc::clone(&running.turn);
            (running.number, turn)
        });
        let Ok((number, turn)) = running else {
            // No program has this number, so every call says that it has ended.
            return Self {
                shared,
                number: 0,
                turn: None,
            };
        };
        let turn = turn.acquire_owned().await.ok();
        let writing = Self {
            shared,
            number,
            turn,
        };
        let before = writing.with(|running| {
            running.keyboard.take();
            running.queue.added()
        });
        if let Ok(before) = before {
            // If the program ends meanwhile, the first call says so.
            let _ = writing.written(before).await;
        }
        writing
    }

    /// Writes all of it, also if the caller stops waiting. So there is never half a paste.
    pub async fn bytes(&self, bytes: Vec<u8>) -> Result<(), Ended> {
        let piece = self.with(|running| running.write(bytes))?;
        self.written(piece).await
    }

    /// `true` as soon as `seen` says yes, `false` when the time is up or the program has ended.
    /// After a new size it sees nothing until the program has drawn again, but at most for a second.
    pub async fn until(&self, mut seen: impl FnMut(&Screen) -> bool, limit: Duration) -> bool {
        let read = |screen: &Screen| seen(screen).then_some(());
        let seen = self.shared.watch(self.number, read);
        matches!(timeout(limit, seen).await, Ok(Ok(())))
    }

    /// For a question that has opened: passes on keys until `back` says yes about a finished screen.
    /// From that screen on they wait again. What was typed before the question waits all the time.
    /// If the caller stops waiting, keys wait again at once, so the answer could come too late.
    pub async fn give_way(
        &self,
        back: impl FnMut(&Screen) -> bool + Send + 'static,
    ) -> Result<(), Ended> {
        let mut changes = self.shared.changes();
        self.with(|running| {
            let keyboard = &mut running.keyboard;
            keyboard.give_way(Box::new(back), &running.screen);
        })?;
        let _takes_back = TakesBack(self);
        // The views say no longer that text waits.
        self.shared.changed();
        loop {
            let waits = self.with(|running| {
                // Before the look, because this time can be over a moment later.
                let redraws_until = running.screen.redraws_until();
                running.keyboard.look(&running.screen);
                running.keyboard.has_given_way().then_some(redraws_until)
            })?;
            let Some(redraws_until) = waits else {
                return Ok(());
            };
            select! {
                changed = changes.changed() => changed.map_err(|_| Ended)?,
                () = reached(redraws_until) => {}
            }
        }
    }

    /// Whether text waits that somebody has typed.
    pub fn has_text(&self) -> bool {
        self.with(|running| running.keyboard.has_text())
            .unwrap_or(false)
    }

    /// Pastes what people have typed in the meantime, and passes on keys again. No key comes between
    /// the two.
    pub async fn finish(mut self) -> Result<(), Ended> {
        let last = self.free()?;
        self.written(last).await
    }

    /// Gives the keyboard back. Returns the number of the last piece that has to be written.
    fn free(&mut self) -> Result<u64, Ended> {
        let last = self.with(Running::free_keyboard);
        // Only now, or this would give away the keyboard of the next message.
        self.turn = None;
        self.shared.changed();
        last
    }

    async fn written(&self, piece: u64) -> Result<(), Ended> {
        let mut written = self.with(|running| running.written.subscribe())?;
        let is_written = written.wait_for(|&last| last >= piece).await;
        is_written.map(|_| ()).map_err(|_| Ended)
    }

    fn with<T>(&self, work: impl FnOnce(&mut Running) -> T) -> Result<T, Ended> {
        self.shared.state().program(self.number).map(work)
    }
}

impl Drop for Writing {
    fn drop(&mut self) {
        if self.turn.is_some() {
            // If the program has ended, there is nothing left to do.
            let _ = self.free();
        }
    }
}

/// Keys wait again as soon as nobody waits for the end of the question any more.
struct TakesBack<'writing>(&'writing Writing);

impl Drop for TakesBack<'_> {
    fn drop(&mut self) {
        // If the program has ended, nobody has the keyboard.
        let _ = self.0.with(|running| running.keyboard.take());
        self.0.shared.changed();
    }
}
