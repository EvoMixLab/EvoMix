//! What Linux says about running programs.

use std::ffi::OsStr;
use std::{fs, io};

use rustix::process::{Pid, getpid, set_child_subreaper};

use super::family::Running;

/// From now on, a program whose parent ends becomes a child of this one if it descends from it.
pub fn take_charge(_stage: &OsStr) -> io::Result<()> {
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

/// Reads a line such as `42 (sleep) S 1 42 42 0 -1`, which proc_pid_stat(5) describes.
fn program(line: &str) -> Option<Running> {
    let (id, rest) = line.split_once(" (")?;
    // The name can hold brackets and spaces of its own.
    let (_, rest) = rest.rsplit_once(") ")?;
    let mut fields = rest.split(' ');
    let ended = matches!(fields.next()?, "Z" | "X");
    let parent = Pid::from_raw(fields.next()?.parse().ok()?);
    let start = fields.nth(17)?.parse().ok()?;
    (!ended).then_some(Running {
        id: Pid::from_raw(id.parse().ok()?)?,
        parent,
        responsible: None,
        start,
    })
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
            responsible: None,
            start: 51_840_397,
        };
        let id = Pid::from_raw(2741).unwrap_or(Pid::INIT);
        assert_eq!(found, Some(Running { id, ..expected }));
    }

    #[test]
    fn a_program_that_has_ended_does_not_count() {
        assert_eq!(program(&line("sleep", "Z")), None);
    }
}
