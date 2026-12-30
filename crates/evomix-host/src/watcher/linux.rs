//! What Linux says about running programs.

use std::ffi::{CString, OsStr};
use std::{fs, io};

use rustix::io::Errno;
use rustix::process::{Pid, WaitId, WaitIdOptions, getpid, set_child_subreaper, waitid};
use rustix::thread::set_name;

use super::NAME;
use super::family::Running;

/// From now on, a program whose parent ends becomes a child of this one if it descends from it.
pub fn take_charge(_stage: &OsStr) -> io::Result<()> {
    // `killall` and `pkill` compare this name, which a new program takes from its file.
    let name = CString::new(NAME)?;
    set_name(&name)?;
    Ok(set_child_subreaper(Some(getpid()))?)
}

pub fn running() -> io::Result<Vec<Running>> {
    let mut running = Vec::new();
    for folder in fs::read_dir("/proc")? {
        // A program that ends in the meantime takes its file with it. Other files are no programs.
        if let Ok(line) = fs::read(folder?.path().join("stat")) {
            running.extend(program(&String::from_utf8_lossy(&line)));
        }
    }
    Ok(running)
}

/// Leaves it to `wait` to take leave of the program, because the system tells only once how it ended.
pub fn has_ended(id: Pid) -> io::Result<bool> {
    let options = WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT;
    match waitid(WaitId::Pid(id), options) {
        Ok(status) => Ok(status.is_some()),
        Err(Errno::CHILD) => Ok(true),
        Err(error) => Err(error.into()),
    }
}

/// Reads a line such as `42 (sleep) S 1 42 42 0 -1`, which proc_pid_stat(5) describes.
fn program(line: &str) -> Option<Running> {
    let (id, rest) = line.split_once(" (")?;
    // The name can hold brackets and spaces of its own.
    let (_, rest) = rest.rsplit_once(") ")?;
    let mut fields = rest.split(' ');
    let state = fields.next()?;
    let parent = number(fields.next()?);
    let group = number(fields.next()?);
    let threads: u32 = fields.nth(14)?.parse().ok()?;
    let start = fields.nth(1)?.parse().ok()?;
    // A program goes on with its other threads after the first one has ended. One that the kernel is
    // taking apart has none.
    let ended = threads == 0 || (threads == 1 && matches!(state, "X" | "Z"));
    (!ended).then_some(Running {
        id: number(id)?,
        parent,
        group,
        responsible: None,
        start,
    })
}

/// A process number from a field of text, which is never negative.
fn number(field: &str) -> Option<Pid> {
    let value: u32 = field.parse().ok()?;
    Pid::from_raw(i32::try_from(value).ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A line of a real program, with another name and state.
    fn line(name: &str, state: &str) -> String {
        format!(
            "2741 ({name}) {state} 2739 2741 2739 0 -1 4194304 113 0 0 0 0 0 0 0 20 0 1 0 \
             51840397 8216576 448 18446744073709551615 1 1 0 0 0 0 0 0 0 0 0 0 17 8 0 0 0 0 0"
        )
    }

    #[test]
    fn a_name_may_look_like_the_fields_after_it() {
        let found = program(&line("a) Z 1 (b", "S"));

        let expected = Running {
            id: getpid(),
            parent: Pid::from_raw(2739),
            group: Pid::from_raw(2741),
            responsible: None,
            start: 51_840_397,
        };
        let id = Pid::from_raw(2741).unwrap_or(Pid::INIT);
        assert_eq!(found, Some(Running { id, ..expected }));
    }

    #[test]
    fn a_program_whose_first_thread_has_ended_still_counts() {
        let three_threads = line("server", "Z").replace("20 0 1 0", "20 0 3 0");

        assert!(program(&three_threads).is_some());
    }

    #[test]
    fn a_program_that_has_ended_does_not_count() {
        let ended = line("sleep", "Z");
        // The kernel has already taken it apart, except for its state.
        let reaped = ended
            .replace(" 2739 2741 2739 ", " 0 -1 -1 ")
            .replace("20 0 1 0", "0 0 0 0");

        assert_eq!(program(&ended), None);
        assert_eq!(program(&reaped), None);
    }
}
