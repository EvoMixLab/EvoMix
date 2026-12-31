//! The Program Status Protocol on the terminal: answering Claude Code's question and noticing its
//! first `state=idle` report.

/// What a question or report begins with.
const START: &[u8] = b"\x1b]7501;";

/// The answer to Claude Code's question: the states and kinds this terminal understands.
pub(crate) const ANSWER: &[u8] =
    b"\x1b]7501;?:states=idle,working,done,blocked,error:kinds=permission,question,auth\x1b\\";

/// The most of an unfinished sequence that is kept for the next read.
const KEEP: usize = 64 * 1024;

/// What one read from the terminal asked for.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Fed {
    /// Claude Code asked whether the terminal speaks the protocol before it was ready, so it has
    /// to be answered.
    pub(crate) answer: bool,
    /// The first `state=idle` report has now been seen.
    pub(crate) idle_now: bool,
    /// The `state=working` and `state=done` reports of this read, in the order they came: one
    /// read can hold the `done` of a turn and the `working` of the next.
    pub(crate) reports: Vec<TurnReport>,
}

/// A report of Claude Code's state on the terminal that the running turn cares about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TurnReport {
    /// A turn is running.
    Working,
    /// A turn is over, although its last row may still be missing.
    Done,
}

/// What Claude Code has shown on the terminal about its state so far.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Signs {
    /// Claude Code asked whether the terminal speaks the status protocol.
    pub(crate) asked: bool,
    /// Claude Code reported `state=idle`.
    pub(crate) idle: bool,
}

/// Reads the protocol out of the bytes Claude Code writes to the terminal. A sequence can be split
/// over two reads, and a new sequence start abandons one that never ended. The question is answered
/// only until the first `state=idle`: after that only the writer may write to the terminal.
pub(crate) struct Status {
    pending: Vec<u8>,
    idle: bool,
}

impl Status {
    pub(crate) fn new() -> Self {
        Self {
            pending: Vec::new(),
            idle: false,
        }
    }

    /// Takes the next bytes from the terminal and says what they asked for.
    pub(crate) fn feed(&mut self, chunk: &[u8]) -> Fed {
        let mut buf = std::mem::take(&mut self.pending);
        buf.extend_from_slice(chunk);
        let mut fed = Fed::default();
        let mut pos = 0;
        while let Some(found) = find(&buf[pos..], START) {
            let start = pos + found;
            let after = start + START.len();
            match end_of(&buf[after..]) {
                End::Complete { payload, next } => {
                    self.take_payload(&buf[after..after + payload], &mut fed);
                    pos = after + next;
                }
                End::Abandoned => pos = after,
                End::Incomplete => {
                    let keep_from = start.max(buf.len().saturating_sub(KEEP));
                    self.pending = buf[keep_from..].to_vec();
                    return fed;
                }
            }
        }
        let rest = &buf[pos..];
        let keep = prefix_len(rest);
        if keep > 0 {
            self.pending = rest[rest.len() - keep..].to_vec();
        }
        fed
    }

    fn take_payload(&mut self, payload: &[u8], fed: &mut Fed) {
        if payload == b"?" {
            // Once Claude Code is ready, only the writer may write to the terminal.
            fed.answer |= !self.idle;
        } else if !self.idle && is_state(payload, b"idle") {
            self.idle = true;
            fed.idle_now = true;
        } else if is_state(payload, b"working") {
            fed.reports.push(TurnReport::Working);
        } else if is_state(payload, b"done") {
            fed.reports.push(TurnReport::Done);
        }
    }
}

/// Whether the pairs of a report say `state=<name>`; they can come in any order.
fn is_state(payload: &[u8], name: &[u8]) -> bool {
    payload
        .split(|byte| *byte == b':')
        .any(|pair| pair.strip_prefix(b"state=") == Some(name))
}

/// Where the payload of a sequence after a start ends.
enum End {
    /// The payload ends before `payload`, and the sequence ends at `next`.
    Complete { payload: usize, next: usize },
    /// The bytes ran out before the sequence ended.
    Incomplete,
    /// An ESC that is not the start of the end; the start it belongs to is abandoned.
    Abandoned,
}

fn end_of(rest: &[u8]) -> End {
    for (index, byte) in rest.iter().enumerate() {
        match byte {
            0x07 => {
                return End::Complete {
                    payload: index,
                    next: index + 1,
                };
            }
            0x1b => {
                return match rest.get(index + 1) {
                    Some(b'\\') => End::Complete {
                        payload: index,
                        next: index + 2,
                    },
                    Some(_) => End::Abandoned,
                    None => End::Incomplete,
                };
            }
            _ => {}
        }
    }
    End::Incomplete
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// How many bytes at the end of `rest` could be the beginning of a start.
fn prefix_len(rest: &[u8]) -> usize {
    let max = START.len().saturating_sub(1).min(rest.len());
    (1..=max)
        .rev()
        .find(|&len| START.starts_with(&rest[rest.len() - len..]))
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fed(bytes: &[u8]) -> Fed {
        let mut status = Status::new();
        status.feed(bytes)
    }

    #[test]
    fn the_question_is_answered_with_either_ending() {
        assert!(fed(b"x\x1b]7501;?\x07y").answer);
        assert!(fed(b"\x1b]7501;?\x1b\\").answer);
        assert!(!fed(b"no protocol here").answer);
    }

    #[test]
    fn the_answer_to_the_question_is_not_idle() {
        let got = fed(ANSWER);
        assert!(!got.answer);
        assert!(!got.idle_now);
    }

    #[test]
    fn the_first_idle_report_is_noticed_in_any_pair_order() {
        assert!(fed(b"\x1b]7501;state=idle:app=claude-code\x07").idle_now);
        assert!(fed(b"\x1b]7501;app=claude-code:state=idle\x1b\\").idle_now);

        let mut status = Status::new();
        assert!(status.feed(b"\x1b]7501;state=idle\x07").idle_now);
        assert!(!status.feed(b"\x1b]7501;state=idle\x07").idle_now);
    }

    #[test]
    fn other_states_are_not_idle() {
        for state in ["working", "done", "blocked", "error"] {
            let report = format!("\x1b]7501;state={state}:app=claude-code\x07");
            assert!(!fed(report.as_bytes()).idle_now, "{state}");
        }
    }

    #[test]
    fn a_done_report_is_noticed_in_any_pair_order_and_every_time() {
        assert_eq!(
            fed(b"\x1b]7501;state=done:app=claude-code\x07").reports,
            [TurnReport::Done]
        );
        assert_eq!(
            fed(b"\x1b]7501;app=claude-code:state=done\x1b\\").reports,
            [TurnReport::Done]
        );
        assert!(
            fed(b"\x1b]7501;state=idle:app=claude-code\x07")
                .reports
                .is_empty()
        );

        let mut status = Status::new();
        status.feed(b"\x1b]7501;state=idle\x07");
        assert_eq!(
            status.feed(b"\x1b]7501;state=done\x07").reports,
            [TurnReport::Done]
        );
        assert_eq!(
            status.feed(b"\x1b]7501;state=done\x07").reports,
            [TurnReport::Done]
        );
    }

    #[test]
    fn the_reports_of_one_read_keep_the_order_they_came_in() {
        let got =
            fed(b"\x1b]7501;state=done\x07\x1b]7501;state=working\x07\x1b]7501;state=done\x07");
        assert_eq!(
            got.reports,
            [TurnReport::Done, TurnReport::Working, TurnReport::Done]
        );
    }

    #[test]
    fn a_sequence_split_over_reads_is_understood() {
        let stream = b"\x1b]7501;?\x07\x1b]7501;state=idle\x07";
        for cut in 0..=stream.len() {
            let mut status = Status::new();
            let first = status.feed(&stream[..cut]);
            let second = status.feed(&stream[cut..]);
            assert!(first.answer || second.answer, "cut at {cut}");
            assert!(first.idle_now || second.idle_now, "cut at {cut}");
        }
        let mut status = Status::new();
        let mut answer = false;
        let mut idle = false;
        for byte in stream {
            let got = status.feed(&[*byte]);
            answer |= got.answer;
            idle |= got.idle_now;
        }
        assert!(answer && idle, "byte by byte");
    }

    #[test]
    fn the_question_is_answered_only_until_the_first_idle_report() {
        let mut status = Status::new();
        assert!(status.feed(b"\x1b]7501;?\x07").answer);
        status.feed(b"\x1b]7501;state=idle\x07");
        assert!(!status.feed(b"\x1b]7501;?\x07").answer);

        let mut status = Status::new();
        assert!(
            status
                .feed(b"\x1b]7501;?\x07\x1b]7501;state=idle\x07")
                .answer
        );
        assert!(!status.feed(b"\x1b]7501;?\x07").answer);
        let mut status = Status::new();
        assert!(
            !status
                .feed(b"\x1b]7501;state=idle\x07\x1b]7501;?\x07")
                .answer
        );
        // An earlier question in the same read is not forgotten when a later one follows idle.
        assert!(fed(b"\x1b]7501;?\x07\x1b]7501;state=idle\x07\x1b]7501;?\x07").answer);
    }

    #[test]
    fn a_new_sequence_abandons_one_that_never_ended() {
        let got = fed(b"\x1b]7501;junk\x1b]7501;state=idle\x07");
        assert!(got.idle_now);
        assert!(!got.answer);
    }

    #[test]
    fn bytes_around_sequences_are_ignored() {
        let got = fed(b"\x1b[200~hello\x1b[201~\x1b]0;title\x07\x1b]7501;state=idle\x07tail");
        assert!(got.idle_now);
        assert!(!got.answer);
    }
}
