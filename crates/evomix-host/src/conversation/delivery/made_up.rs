//! Made-up histories of a session, in which stops, crashes and refusals come at any time. Afterwards
//! the agent knows every message that no hook has blocked, and each came with its files. It never got
//! one again that it had begun to answer or that a hook had blocked. Two reasons excuse that: the host
//! died in that very moment, or the message was on its way when the agent dropped an earlier one. A
//! session is never finished while it has a message that the agent may not know.

mod agent;
mod messages;

use std::collections::HashSet;
use std::path::Path;
use std::sync::mpsc::{Receiver, Sender};

use self::agent::{Adapter, Computer, Conversation, Given, Program, Text};
use self::messages::{expected, length, message, parts};
use super::{Delivery, Reaction};
use crate::attachments::Files;
use crate::message::Message;
use crate::session::Unread;
use crate::store::state::{Standing, for_the_next_agent};
use crate::{Agent, Attachment, Event, SessionEvent, SessionState, Step};

/// The hook of the person lets no text with these words through.
const SECRET: &str = "my password";

struct Run<const WHILE_WORKING: bool> {
    delivery: Delivery<Adapter<WHILE_WORKING>>,
    steps: Sender<Step>,
    texts: Receiver<Given>,
    /// The messages that the agent still has to get.
    waiting: Vec<(u64, Message)>,
    /// The files that somebody looks at, for each message of the next text.
    looking: Option<Vec<Vec<Attachment>>>,
    program: Program,
    /// The last message that the agent has got, or that it knew before.
    last: u64,
}

/// A session with everything that the host stores of it.
struct History<const WHILE_WORKING: bool> {
    computer: Computer<WHILE_WORKING>,
    is_installed: bool,
    events: Vec<SessionEvent>,
    messages: Vec<(u64, Message)>,
    standing: Standing,
    run: Option<Run<WHILE_WORKING>>,
    runs: usize,
    /// How often the agent did not take a text when its files were known.
    late: usize,
}

impl<const WHILE_WORKING: bool> History<WHILE_WORKING> {
    fn new(seed: u64) -> Self {
        Self {
            computer: Computer::new(seed),
            is_installed: true,
            events: Vec::new(),
            messages: Vec::new(),
            standing: Standing::new(SessionState::Working),
            run: None,
            runs: 0,
            late: 0,
        }
    }

    fn store(&mut self, event: &Event) -> u64 {
        let number = self.events.len() as u64 + 1;
        self.standing.add(number, event, 0);
        let event = event.clone();
        self.events.push(SessionEvent { number, event });
        number
    }

    /// A person writes this, or sends their last message again.
    fn say(&mut self, new: Option<Message>) {
        let last = self.messages.last().map(|(_, message)| message.clone());
        let Some(message) = new.or(last) else {
            return;
        };
        let number = self.store(&message.clone().into());
        self.messages.push((number, message.clone()));
        if let Some(mut run) = self.run.take() {
            run.waiting.push((number, message.clone()));
            let reaction = run.delivery.message(number, message);
            self.apply(run, reaction);
        } else if self.is_installed {
            self.start();
        } else {
            self.store(&Event::Failed("not installed".to_owned()));
            self.store(&Event::Waiting);
        }
    }

    fn start(&mut self) {
        let resume = self.standing.resume.as_ref();
        let earlier = resume.and_then(|name| name.parse().ok());
        let last = self.standing.taken;
        let events = self.events.iter().filter(|entry| entry.number > last);
        let waiting = for_the_next_agent(events.cloned());
        let (adapter, steps, texts) = Adapter::new();
        self.runs += 1;
        let unread = Unread {
            messages: waiting.clone(),
            files: Files::new(Path::new("/c").into(), [].into()),
        };
        self.run = Some(Run {
            delivery: Delivery::new(adapter, unread),
            steps,
            texts,
            waiting,
            looking: None,
            program: self.computer.start(earlier),
            last,
        });
    }

    fn apply(&mut self, mut run: Run<WHILE_WORKING>, reaction: Reaction) {
        for event in &reaction.events {
            self.store(event);
        }
        if !reaction.wanted.is_empty() {
            assert_eq!(run.looking.replace(reaction.wanted), None);
        }
        for (range, input) in run.texts.try_iter() {
            let last = *range.end();
            let given = run.waiting.extract_if(.., |(number, _)| *number <= last);
            let (messages, given): (Vec<_>, Vec<_>) = given.unzip();
            assert_eq!(input, expected(&given));
            assert_eq!(Some(range.start()), messages.first());
            assert_eq!(Some(range.end()), messages.last());
            let length: usize = input.iter().map(length).sum();
            assert!(
                length <= Adapter::<WHILE_WORKING>::LONGEST_TEXT,
                "{input:?}"
            );
            let is_blocked = given.iter().any(|message| message.text == SECRET);
            let text = Text {
                messages,
                is_blocked,
            };
            self.computer.give(&mut run.program, text);
            run.last = last;
        }
        self.run = Some(run);
        if reaction.stop {
            self.end(&Event::Stopped);
        }
    }

    fn end(&mut self, event: &Event) {
        self.run = None;
        self.store(event);
    }

    /// Whether there is a message of which nobody has told what became of it.
    fn has_open_message(&self) -> bool {
        let mut open = Vec::new();
        for SessionEvent { number, event } in &self.events {
            match event {
                Event::Message { .. } => open.push(*number),
                Event::Taken { through } => open.retain(|message| message > through),
                Event::Blocked { first, through, .. } => {
                    open.retain(|message| !(first..=through).contains(&message));
                }
                _ => {}
            }
        }
        !open.is_empty()
    }

    /// Somebody has looked at the files.
    fn find(&mut self) {
        let Some(mut run) = self.run.take() else {
            return;
        };
        let Some(wanted) = run.looking.take() else {
            self.run = Some(run);
            return;
        };
        let (last, files) = (run.last, wanted.iter().map(|it| parts(it)).collect());
        let reaction = run.delivery.found(files);
        self.apply(run, reaction);
        let is_late = |run: &Run<_>| run.last == last;
        self.late += usize::from(self.run.as_ref().is_some_and(is_late));
    }

    fn act(&mut self, host_dies: bool) {
        let Some(mut run) = self.run.take() else {
            return;
        };
        let step = self.computer.act(&mut run.program, host_dies);
        if host_dies {
            return self.end(&Event::Interrupted);
        }
        let _ = run.steps.send(step);
        let reaction = run.delivery.receive("");
        self.apply(run, reaction);
    }
}

/// A person, an agent and a computer, each with a will of its own.
fn live<const WHILE_WORKING: bool>(seed: u64) -> History<WHILE_WORKING> {
    let mut history = History::new(seed);
    let texts = ["go on", "fix it", "add a test", "explain the last change"];
    let files = [&["f"][..], &["p.png"], &["g", "p.png", "f"]];
    history.say(Some(message(texts[0], &[])));
    for _ in 0..history.computer.random.usize(..=50) {
        let text = texts[history.computer.random.usize(..texts.len())];
        let files = files[history.computer.random.usize(..files.len())];
        match history.computer.random.u8(..115) {
            0..10 => history.say(Some(message(text, &[]))),
            10..14 => history.say(Some(message(text, files))),
            14..16 => history.say(Some(message("", files))),
            16..18 => history.say(None),
            18..20 => history.say(Some(message(SECRET, &[]))),
            100.. => history.find(),
            20..23 => history.is_installed ^= true,
            23..26 => history.computer.is_signed_in ^= true,
            26..29 => history.computer.is_configured ^= true,
            29..32 => history.computer.refuses ^= true,
            _ if history.run.is_none() => {}
            32..36 => history.end(&Event::Stopped),
            36..39 => {
                let (status, errors) = ("exit status: 3".to_owned(), String::new());
                history.end(&Event::Ended { status, errors });
            }
            39..42 => history.end(&Event::Interrupted),
            42..45 => history.act(true),
            _ => history.act(false),
        }
        let is_finished = history.standing.state() == SessionState::Finished;
        assert!(
            !is_finished || !history.has_open_message(),
            "{:?}",
            history.events
        );
    }
    history
}

/// Repairs everything, and lets the person write until the agent answers. Returns what it knows.
fn assert_that_nothing_is_missing<const WHILE_WORKING: bool>(
    history: &mut History<WHILE_WORKING>,
) -> Conversation {
    history.is_installed = true;
    history.computer.is_signed_in = true;
    history.computer.is_configured = true;
    history.computer.refuses = false;
    history.computer.is_calm = true;
    for _ in 0..3 {
        history.say(Some(message("the last one", &["f"])));
        for _ in 0..600 {
            history.find();
            history.act(false);
        }
        let Some(run) = &history.run else { continue };
        assert!(!run.program.has_work(), "the turn never ends");
        let known = &history.computer.conversations[run.program.conversation];
        if known.answered.contains(&run.last) {
            let is_missing = |(number, _): &&(u64, Message)| {
                !known.messages.contains(number) && !history.computer.blocked.contains(number)
            };
            let missing: Vec<_> = history.messages.iter().filter(is_missing).collect();
            assert!(missing.is_empty(), "the agent does not know {missing:?}");
            return known.clone();
        }
    }
    panic!("the agent does not answer");
}

fn assert_that_the_agent_knows_every_message<const WHILE_WORKING: bool>() {
    let (mut refusals, mut second_runs, mut late) = (0, 0, 0);
    let (mut repeated, mut blocked) = (0, 0);
    for seed in 0..5_000 {
        let mut history = live::<WHILE_WORKING>(seed);
        let known = assert_that_nothing_is_missing(&mut history);
        let different: HashSet<_> = known.messages.iter().collect();
        refusals += usize::from(history.computer.refusals > 0);
        second_runs += usize::from(history.runs > 1);
        late += usize::from(history.late > 0);
        repeated += usize::from(different.len() < known.messages.len());
        blocked += usize::from(!history.computer.blocked.is_empty());
    }
    let seen = [refusals, second_runs, late, repeated, blocked];
    assert!(seen.into_iter().all(|count| count > 100), "{seen:?}");
}

#[test]
fn an_agent_that_takes_messages_while_it_works_knows_every_one() {
    assert_that_the_agent_knows_every_message::<true>();
}

#[test]
fn an_agent_that_takes_them_between_its_turns_knows_every_one() {
    assert_that_the_agent_knows_every_message::<false>();
}
