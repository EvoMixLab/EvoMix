//! Ends programs, gently first.

use std::collections::HashSet;
use std::io;
use std::time::Duration;

use rustix::process::{Pid, Signal, kill_process};
use tokio::time::sleep;

/// How often to look for what is left, and how many times before the next signal.
const PAUSE: Duration = Duration::from_millis(100);
const TURNS: usize = 20;

/// Gives the programs that `look` finds some time, and then ends them. Returns whether all are gone.
///
/// It keeps their order. A parent that goes first cannot start a child again, or complain about its end.
pub async fn end_all(mut look: impl FnMut() -> io::Result<Option<Vec<Pid>>>) -> io::Result<bool> {
    // One look can miss a program that replaces itself at that moment.
    let mut find = move || -> io::Result<Option<Vec<Pid>>> {
        match look()? {
            None => look(),
            left => Ok(left),
        }
    };
    for signal in [None, Some(Signal::TERM), Some(Signal::KILL)] {
        // A program that appears later gets the signal too.
        let mut told = HashSet::new();
        for _ in 0..TURNS {
            let Some(left) = find()? else {
                return Ok(true);
            };
            for program in left {
                if let Some(signal) = signal
                    && told.insert(program)
                {
                    let _ = kill_process(program, signal);
                }
            }
            sleep(PAUSE).await;
        }
    }
    Ok(find()?.is_none())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// No system gives a program such a high number.
    fn ghost() -> Pid {
        Pid::from_raw(i32::MAX).unwrap_or(Pid::INIT)
    }

    #[tokio::test(start_paused = true)]
    async fn a_program_that_no_signal_ends_is_noticed() -> io::Result<()> {
        assert!(!end_all(|| Ok(Some(vec![ghost()]))).await?);
        Ok(())
    }

    #[tokio::test(start_paused = true)]
    async fn one_look_that_finds_nothing_is_not_enough() -> io::Result<()> {
        let mut looks = [Some(vec![ghost()]), None, Some(vec![ghost()])].into_iter();
        let mut count = 0;
        let all_gone = end_all(|| {
            count += 1;
            Ok(looks.next().flatten())
        });

        assert!(all_gone.await?);
        assert_eq!(count, 5);
        Ok(())
    }
}
