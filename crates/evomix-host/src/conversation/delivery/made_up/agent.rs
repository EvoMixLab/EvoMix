//! A made-up agent with its adapter, which keeps the promises of `Agent`, and the computer it is on.

use std::collections::{HashSet, VecDeque};
use std::ops::RangeInclusive;
use std::sync::mpsc::{Receiver, Sender, channel};

use fastrand::Rng;

use crate::{Agent, AgentKind, Choices, Counts, Event, Mode, Part, Setup, Step, Version};

/// The numbers of the messages in a text, and what the agent got.
pub type Given = (RangeInclusive<u64>, Vec<Part>);

/// Hands everything on to a program that the test plays.
pub struct Adapter<const WHILE_WORKING: bool> {
    steps: Receiver<Step>,
    texts: Sender<Given>,
}

impl<const WHILE_WORKING: bool> Adapter<WHILE_WORKING> {
    /// Returns what sends the steps, and what receives the texts.
    pub fn new() -> (Self, Sender<Step>, Receiver<Given>) {
        let (sender, steps) = channel();
        let (texts, receiver) = channel();
        (Self { steps, texts }, sender, receiver)
    }
}

impl<const WHILE_WORKING: bool> Agent for Adapter<WHILE_WORKING> {
    const KIND: AgentKind = AgentKind::Codex;
    const PROGRAM: &'static str = "made-up";
    const LOWEST_VERSION: Version = Version::new(1, 0, 0);
    const TAKES_MESSAGES_WHILE_WORKING: bool = WHILE_WORKING;
    const LONGEST_TEXT: usize = 40;
    const TAKES_REASONS: bool = false;
    const MODES: &'static [Mode] = &[];
    const EFFORTS: Option<&'static [&'static str]> = None;

    fn arguments(&self, _setup: &Setup) -> Vec<String> {
        Vec::new()
    }

    fn start(&mut self, _setup: &Setup) -> Step {
        Step::default()
    }

    fn send(&mut self, messages: RangeInclusive<u64>, input: &[Part]) -> Step {
        let _ = self.texts.send((messages, input.to_vec()));
        Step::default()
    }

    fn choose(&mut self, _choices: &Choices) -> Counts {
        Counts::Already
    }

    fn is_at_work(&self) -> bool {
        false
    }

    fn receive(&mut self, _line: &str) -> Step {
        self.steps.try_recv().unwrap_or_default()
    }

    fn answer(&mut self, _request: &str, _answer: &evomix_protocol::Answer) -> Step {
        says([Event::Failed(
            "the made-up agent takes no answers".to_owned(),
        )])
    }
}

/// A conversation as the agent keeps it. Messages are named by their numbers.
#[derive(Clone, Default)]
pub struct Conversation {
    pub messages: Vec<u64>,
    pub answered: HashSet<u64>,
    /// Answered in the moment when the host died, so that it does not know.
    unseen: HashSet<u64>,
}

/// A text for the agent, which has at least one message.
pub struct Text {
    pub messages: Vec<u64>,
    /// Whether a hook of the person keeps it from the agent.
    pub is_blocked: bool,
}

/// An agent that runs.
#[derive(Default)]
pub struct Program {
    pub conversation: usize,
    /// What it has not begun with.
    texts: VecDeque<Text>,
    /// The messages of the turn that runs.
    turn: Vec<u64>,
    is_ready: bool,
    /// Like its settings, the sign-in counts from the moment when the program starts.
    is_signed_in: bool,
    is_configured: bool,
    /// The last message of this turn, until its adapter reports that it is taken.
    unreported: Option<u64>,
    has_dropped: bool,
    has_written: bool,
    /// It works although nobody has asked it to.
    is_busy_by_itself: bool,
}

/// What an agent finds on the computer, and what it leaves there.
pub struct Computer<const WHILE_WORKING: bool> {
    pub random: Rng,
    pub conversations: Vec<Conversation>,
    pub is_signed_in: bool,
    pub is_configured: bool,
    /// The agent refuses some texts.
    pub refuses: bool,
    /// From now on, nothing goes wrong.
    pub is_calm: bool,
    pub refusals: usize,
    /// Messages that were on their way when the agent dropped an earlier one.
    on_their_way: HashSet<u64>,
    /// Messages that a hook has kept from the agent at least once.
    pub blocked: HashSet<u64>,
    /// Those of them that never come back, because the host has learned of it.
    gone: HashSet<u64>,
}

impl<const WHILE_WORKING: bool> Computer<WHILE_WORKING> {
    pub fn new(seed: u64) -> Self {
        Self {
            random: Rng::with_seed(seed),
            conversations: Vec::new(),
            is_signed_in: true,
            is_configured: true,
            refuses: false,
            is_calm: false,
            refusals: 0,
            on_their_way: HashSet::new(),
            blocked: HashSet::new(),
            gone: HashSet::new(),
        }
    }

    fn chance(&mut self, percent: u8) -> bool {
        self.random.u8(..100) < percent
    }

    /// Starts the agent, which goes on with this conversation. It may give it a new name.
    pub fn start(&mut self, earlier: Option<usize>) -> Program {
        let conversation = match earlier {
            Some(earlier) if !self.chance(30) => earlier,
            _ => {
                let copy = earlier.map(|earlier| self.conversations[earlier].clone());
                self.conversations.push(copy.unwrap_or_default());
                self.conversations.len() - 1
            }
        };
        Program {
            conversation,
            is_signed_in: self.is_signed_in,
            is_configured: self.is_configured,
            ..Program::default()
        }
    }

    pub fn give(&self, program: &mut Program, text: Text) {
        let known = &self.conversations[program.conversation];
        for number in &text.messages {
            let is_excused = known.unseen.contains(number) || self.on_their_way.contains(number);
            assert!(
                !known.answered.contains(number) || is_excused,
                "message {number} was given again although it was answered"
            );
            assert!(
                !self.gone.contains(number),
                "message {number} was given again although it was blocked"
            );
        }
        program.texts.push_back(text);
    }

    /// The agent does one thing. If the host dies in that moment, it does not learn of it.
    pub fn act(&mut self, program: &mut Program, host_dies: bool) -> Step {
        let may_begin = program.turn.is_empty() || (WHILE_WORKING && self.random.bool());
        if !program.is_ready {
            program.is_ready = true;
            let session = program.conversation.to_string();
            says([Event::Ready { session }])
        } else if may_begin && let Some(text) = program.texts.pop_front() {
            if text.is_blocked {
                self.block(program, text.messages, host_dies)
            } else {
                self.begin(program, text.messages)
            }
        } else if !program.turn.is_empty() {
            self.go_on(program, host_dies)
        } else {
            self.work_by_itself(program)
        }
    }

    /// An agent does that when a command in the background has ended, for example.
    fn work_by_itself(&mut self, program: &mut Program) -> Step {
        if program.is_busy_by_itself {
            program.is_busy_by_itself = false;
            return says([Event::Waiting]);
        }
        let works = program.is_signed_in && program.is_configured;
        program.is_busy_by_itself = works && !self.is_calm && self.chance(30);
        if program.is_busy_by_itself {
            return says([Event::Text("piece".to_owned())]);
        }
        Step::default()
    }

    fn block(&mut self, program: &Program, text: Vec<u64>, host_dies: bool) -> Step {
        let (first, through) = (text[0], text[text.len() - 1]);
        if !(host_dies || program.has_dropped) {
            self.gone.extend(&text);
        }
        self.blocked.extend(text);
        let reason = "it has a password".to_owned();
        let blocked = Event::Blocked {
            first,
            through,
            reason,
        };
        let mut step = Step::default();
        step.events
            .extend((!program.has_dropped).then_some(blocked));
        step.events.extend(program.waiting());
        step
    }

    fn begin(&mut self, program: &mut Program, text: Vec<u64>) -> Step {
        if self.refuses && self.chance(40) {
            self.refusals += 1;
            self.drop_the_rest(program);
            return program.fails(true);
        }
        program.is_signed_in &= self.is_signed_in;
        let works = program.is_signed_in && program.is_configured;
        let fails = !works || (!self.is_calm && self.chance(10));
        if program.turn.is_empty() && fails && self.random.bool() {
            // The turn fails before the agent has noted the message. Only an adapter that hears of
            // every message knows that. The host stops the others, because they have not taken it.
            self.drop_the_rest(program);
            return program.fails(WHILE_WORKING || !program.is_signed_in);
        }
        let known = &mut self.conversations[program.conversation];
        known.messages.extend(&text);
        program.unreported = text.last().copied();
        program.turn.extend(text);
        program.has_written = false;
        let mut step = Step::default();
        if WHILE_WORKING {
            step.events.extend(program.taken());
        }
        step
    }

    /// From here on the adapter tells nothing about texts, because the host takes `Taken` to be true
    /// for all messages up to its number.
    fn drop_the_rest(&mut self, program: &mut Program) {
        program.has_dropped = WHILE_WORKING;
        program.unreported = None;
        let waiting = program.texts.iter().flat_map(|text| &text.messages);
        self.on_their_way.extend(waiting);
    }

    fn go_on(&mut self, program: &mut Program, host_dies: bool) -> Step {
        if !program.is_signed_in || !program.is_configured {
            program.end_turn();
            return program.fails(!program.is_signed_in);
        }
        if self.chance(60) || (self.is_calm && !program.has_written) {
            program.has_written = true;
            let known = &mut self.conversations[program.conversation];
            known.answered.extend(&program.turn);
            if host_dies {
                known.unseen.extend(&program.turn);
            }
            let mut step = Step::default();
            step.events.extend(program.taken());
            step.events.push(Event::Text("piece".to_owned()));
            return step;
        }
        program.end_turn();
        if !self.is_calm && self.chance(20) {
            return program.fails(false);
        }
        Step {
            events: program.waiting().into_iter().collect(),
            ..Step::default()
        }
    }
}

impl Program {
    pub fn has_work(&self) -> bool {
        !self.is_ready || !self.turn.is_empty() || !self.texts.is_empty()
    }

    fn taken(&mut self) -> Option<Event> {
        let through = self.unreported.take()?;
        (!self.has_dropped).then_some(Event::Taken { through })
    }

    /// It waits only when it has dealt with every text.
    fn waiting(&self) -> Option<Event> {
        (self.turn.is_empty() && self.texts.is_empty()).then_some(Event::Waiting)
    }

    fn fails(&self, start_again: bool) -> Step {
        let mut step = says([Event::Failed("out of credit".to_owned())]);
        step.events.extend(self.waiting());
        step.start_again = start_again;
        step
    }

    fn end_turn(&mut self) {
        self.turn.clear();
        self.unreported = None;
        self.has_written = false;
    }
}

fn says<const EVENTS: usize>(events: [Event; EVENTS]) -> Step {
    Step {
        events: events.into(),
        ..Step::default()
    }
}
