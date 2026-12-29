use std::collections::HashSet;

use rustix::process::Pid;

/// A program that has not ended, as the system lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Running {
    pub id: Pid,
    pub parent: Option<Pid>,
    /// Its process group.
    pub group: Option<Pid>,
    /// Only macOS knows this.
    pub responsible: Option<Pid>,
    /// Tells it from a program that gets its number later.
    pub start: u64,
}

/// Finds everything that leads back to the watcher, to the agent's process group or to a program that
/// is known already. The oldest comes first, so that a program comes before those that it started.
pub fn family(
    watcher: Pid,
    group: Option<Pid>,
    known: &[Running],
    running: Vec<Running>,
) -> Vec<Running> {
    let is_known = |program: &&Running| {
        let same = |known: &Running| (known.id, known.start) == (program.id, program.start);
        known.iter().any(same)
    };
    let in_group = |program: &Running| group.is_some() && program.group == group;
    let mut ids: HashSet<Pid> = running
        .iter()
        .filter(|program| is_known(program) || in_group(program))
        .map(|found| found.id)
        .collect();
    ids.insert(watcher);
    loop {
        let leads_back = |program: &&Running| {
            let from = [program.parent, program.responsible];
            !ids.contains(&program.id) && from.iter().flatten().any(|id| ids.contains(id))
        };
        let more: Vec<Pid> = running
            .iter()
            .filter(leads_back)
            .map(|found| found.id)
            .collect();
        if more.is_empty() {
            break;
        }
        ids.extend(more);
    }
    ids.remove(&watcher);
    let mut family = running;
    family.retain(|program| ids.contains(&program.id));
    family.sort_by_key(|program| (program.start, program.id.as_raw_pid()));
    family
}

#[cfg(test)]
mod tests {
    use super::*;

    const WATCHER: i32 = 10;

    /// The start fits a computer that gives out rising numbers.
    fn program(id: u16, parent: i32, responsible: i32) -> Running {
        Running {
            id: Pid::from_raw(id.into()).unwrap_or(Pid::INIT),
            parent: Pid::from_raw(parent),
            group: None,
            responsible: Pid::from_raw(responsible),
            start: id.into(),
        }
    }

    fn found(known: &[Running], running: Vec<Running>) -> Vec<i32> {
        found_with(None, known, running)
    }

    fn found_with(group: Option<i32>, known: &[Running], running: Vec<Running>) -> Vec<i32> {
        let watcher = Pid::from_raw(WATCHER).unwrap_or(Pid::INIT);
        let group = group.and_then(Pid::from_raw);
        family(watcher, group, known, running)
            .iter()
            .map(|program| program.id.as_raw_pid())
            .collect()
    }

    #[test]
    fn the_children_of_children_belong_to_the_watcher_and_come_last() {
        let running = vec![
            program(13, 12, 5),
            program(12, 11, 5),
            program(11, 10, 5),
            program(10, 5, 5),
            program(5, 1, 5),
            program(6, 5, 5),
        ];

        assert_eq!(found(&[], running), [11, 12, 13]);
    }

    #[test]
    fn a_program_without_its_parent_belongs_to_whoever_is_responsible() {
        let orphan = program(12, 1, 10);
        let its_child = program(13, 12, 13);
        let other = program(14, 1, 14);

        assert_eq!(found(&[], vec![orphan, its_child, other]), [12, 13]);
    }

    /// macOS tells neither parent nor responsible program of another user's program, once its parent
    /// has ended.
    #[test]
    fn a_member_of_the_agents_group_belongs_to_the_watcher() {
        let member = Running {
            group: Pid::from_raw(11),
            ..program(12, 1, 0)
        };
        let running = vec![member, program(13, 12, 0), program(14, 1, 0)];

        assert_eq!(found_with(Some(11), &[], running), [12, 13]);
    }

    #[test]
    fn a_known_program_still_counts_when_nothing_leads_back_any_more() {
        let known = program(12, 11, 12);
        let running = vec![program(13, 12, 13), program(12, 1, 12)];

        assert_eq!(found(&[known], running), [12, 13]);
    }

    #[test]
    fn another_program_with_the_number_of_a_known_one_does_not_count() {
        let known = program(12, 11, 12);
        let other = Running {
            start: 99,
            ..program(12, 1, 12)
        };

        assert!(found(&[known], vec![other]).is_empty());
    }
}
