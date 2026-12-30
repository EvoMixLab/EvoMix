use std::mem;

use super::ToolStatus;

/// The tool calls of some events that follow each other, and the results whose calls are further up.
#[derive(Default)]
pub struct Calls {
    /// The rows and identifiers of the calls that still run, the latest last.
    running: Vec<(u64, String)>,
    /// Results without a call, and the numbers of their events, the oldest first.
    results: Vec<(String, ToolStatus, u64)>,
    /// An agent has gone, and what ran before that was stopped.
    has_end: bool,
}

/// The row of a call that has ended, how it ended, and the event with its output.
type End = (u64, ToolStatus, Option<u64>);

impl Calls {
    pub fn start(&mut self, row: u64, id: String) {
        self.running.push((row, id));
    }

    /// Returns the row of the latest call that this result can belong to.
    pub fn finish(&mut self, id: String, status: ToolStatus, event: u64) -> Option<u64> {
        let call = self.running.iter().rposition(|(_, running)| *running == id);
        if call.is_none() && !self.has_end {
            self.results.push((id, status, event));
        }
        call.map(|index| self.running.remove(index).0)
    }

    /// The agent has gone. Returns the rows of what still ran.
    pub fn stop(&mut self) -> impl Iterator<Item = u64> {
        self.has_end = true;
        mem::take(&mut self.running).into_iter().map(|(row, _)| row)
    }

    /// Adds the calls of the events right before these. Returns those that have ended here.
    pub fn join(&mut self, earlier: Self) -> Vec<End> {
        let mut ends = Vec::new();
        let mut running = Vec::new();
        for (row, id) in earlier.running.into_iter().rev() {
            if let Some(index) = self.results.iter().position(|(result, ..)| *result == id) {
                let (_, status, event) = self.results.remove(index);
                ends.push((row, status, Some(event)));
            } else if self.has_end {
                ends.push((row, ToolStatus::Stopped, None));
            } else {
                running.insert(0, (row, id));
            }
        }
        self.running.splice(0..0, running);
        if earlier.has_end {
            self.results.clear();
            self.has_end = true;
        }
        self.results.splice(0..0, earlier.results);
        ends
    }
}
