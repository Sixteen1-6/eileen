//! Draws what the agents, their computer, the person and the system's window do, in any order, and
//! checks what must hold in every one. It goes by what was shown, typed and sent, not by how
//! [`Asks`] keeps it.

use std::collections::{BTreeMap, BTreeSet};

use proptest::prelude::*;

use super::noes::MAX_NOES;
use super::share::{MAX_LEFT, MAX_WAITING};
use super::visible::columns;
use super::*;

#[derive(Debug, Clone, Copy)]
enum Step {
    /// An agent wants something, and waits so many seconds for it.
    Wants(u8, Kind, u32),
    /// Its computer closes one of its requests.
    Closes(usize),
    /// This computer looks at what is open.
    Look,
    /// The system says whether it can ask the person, if it was asked.
    Says(Says),
    /// The person typed this line, so many milliseconds before it is read.
    Types(&'static str, u64),
    /// The system's check ends, and its window has gone.
    Ends(CheckAnswer),
    /// One of the answers that are on their way comes to its end.
    Arrives(usize, Way),
    /// Milliseconds pass.
    Wait(u64),
    /// The terminal stands still for so many milliseconds when something is written next.
    StandsStill(u64),
    /// The window has so many columns now.
    Resizes(usize),
    /// Nobody can type any more, or nothing can be written.
    Leaves,
    Tears,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Plain,
    /// The same call again can be allowed with it.
    Same,
    Finger,
    Unknown,
    Blocked,
}

/// Whether the system can ask the person.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Says {
    Yes,
    No,
    /// It did not say so in time.
    Nothing,
}

/// How an answer went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Way {
    GetsThere,
    Fails,
    /// Nobody hears whether it got there, which it did if so.
    IsLost(bool),
    IsLate,
    /// A yes to something that could not be shown here.
    NotShown,
}

/// Any step. Of about a hundred, so many are lines that the person `types`.
fn step(types: u32) -> impl Strategy<Value = Step> {
    let kind = prop_oneof![
        5 => Just(Kind::Plain),
        3 => Just(Kind::Same),
        2 => Just(Kind::Finger),
        1 => Just(Kind::Unknown),
        1 => Just(Kind::Blocked),
    ];
    let line = prop_oneof![
        6 => Just("yes"),
        2 => Just("always"),
        1 => Just("yes, but only the tests"),
        5 => Just("no"),
        1 => Just("no, use the tests"),
        1 => Just("hm"),
        2 => Just("ask again"),
        1 => Just("ask again agent-1"),
    ];
    let end = prop_oneof![
        6 => Just(CheckAnswer::Allowed),
        2 => Just(CheckAnswer::Denied),
        1 => Just(CheckAnswer::NotRecognized),
        1 => Just(CheckAnswer::Closed),
        1 => Just(CheckAnswer::Busy),
    ];
    let way = prop_oneof![
        6 => Just(Way::GetsThere),
        3 => Just(Way::Fails),
        2 => any::<bool>().prop_map(Way::IsLost),
        1 => Just(Way::IsLate),
        1 => Just(Way::NotShown),
    ];
    let says = prop_oneof![6 => Just(Says::Yes), 1 => Just(Says::No), 1 => Just(Says::Nothing)];
    let time = prop_oneof![4 => 0_u64..1_500, 2 => 1_500_u64..40_000, 1 => 40_000_u64..900_000];
    prop_oneof![
        12 => (1_u8..4, kind, 1_u32..600).prop_map(|(agent, kind, waits_s)| {
            Step::Wants(agent, kind, waits_s)
        }),
        2 => (0_usize..8).prop_map(Step::Closes),
        12 => Just(Step::Look),
        12 => says.prop_map(Step::Says),
        types => (line, prop_oneof![6 => Just(0_u64), 1 => 1_u64..3_000])
            .prop_map(|(line, ago)| Step::Types(line, ago)),
        10 => end.prop_map(Step::Ends),
        12 => (0_usize..4, way).prop_map(|(which, way)| Step::Arrives(which, way)),
        16 => time.prop_map(Step::Wait),
        1 => (1_u64..5_000).prop_map(Step::StandsStill),
        2 => prop_oneof![1 => 20_usize..LEAST_COLUMNS, 4 => LEAST_COLUMNS..100]
            .prop_map(Step::Resizes),
        1 => prop_oneof![1 => Just(Step::Leaves), 1 => Just(Step::Tears), 8 => Just(Step::Look)],
    ]
}

/// The system's window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Window {
    /// The request that it is for, and how much of it.
    number: u64,
    yes: Yes,
    back: bool,
}

/// All but [`Asks`]: the other computer with its agents, the person, and the system.
#[derive(Default)]
#[expect(clippy::struct_excessive_bools, reason = "independent facts about what goes on")]
struct World {
    now: Duration,
    stands_still: Duration,
    /// How wide the window is, once it says so.
    columns: Option<usize>,
    /// Every request there was.
    all: BTreeMap<u64, Request>,
    /// Those that are open at the other computer.
    open: Vec<Request>,
    /// Whether the system was asked if it can ask the person, and has not said so.
    looks: bool,
    window: Option<Window>,
    flight: Vec<(Request, Answer)>,

    /// When the time of each request is over that this computer has seen.
    until: BTreeMap<u64, Duration>,
    /// The request on the screen that was shown last, and since when it can be read.
    read: Option<(u64, Duration)>,
    /// The same, until it is answered or leaves by itself.
    stands: Option<u64>,
    /// Whether one left so since the person typed an answer.
    gone: bool,
    /// How many of each computer did since they typed anything, and the computers that rang for one
    /// that waits until they do.
    left: BTreeMap<MachineId, u32>,
    rung: BTreeSet<MachineId>,
    shown: BTreeSet<u64>,
    /// Those whose answer failed or was no whole one, so that they may be shown once more.
    again: BTreeSet<u64>,
    /// Those with an answer that was lost, and what may count of it now.
    lost: BTreeMap<u64, Said>,
    /// What the person read of such answers. No line says which request of the agent it was.
    told: Vec<(AgentId, Said)>,
    /// Those whose yes came back since something in them was not shown.
    unshown: BTreeSet<u64>,
    /// The noes in a row that the person read of, for each agent, and those of which they read that
    /// its questions stopped.
    noes: BTreeMap<AgentId, u32>,
    stopped: BTreeSet<AgentId>,
    /// The computers about which Eileen says no more until they type something, and the agents
    /// that may have heard a no since then that they did not read of.
    quiet: BTreeSet<String>,
    missed: BTreeSet<AgentId>,
    nobody: bool,
    torn: bool,

    /// What is handled right now: a line with the time it was typed at, and the end of a check that
    /// was not taken back.
    typed: Option<(&'static str, Duration)>,
    ended: Option<(Window, CheckAnswer)>,
    /// Whether it is the system saying that it cannot ask the person.
    cannot: bool,
    /// Whether the bell rang for what is written next.
    rang: bool,
}

/// The number in `run 7`, up to `end`.
fn number_in(text: &str, before: &str, end: char) -> Option<u64> {
    let (_, rest) = text.split_once(before)?;
    let (number, _) = rest.split_once(end)?;
    Some(number.parse().unwrap())
}

impl World {
    /// The line that the person typed for the request of this number, once they could read it.
    fn typed_for(&self, number: u64) -> Option<&'static str> {
        let ((line, at), (read, since)) = self.typed.zip(self.read)?;
        (read == number && at >= since + READ).then_some(line)
    }

    /// This computer sees what is open now. What stands leaves if its computer closed it.
    fn sees(&mut self) {
        for request in &self.open {
            let until = self.now + Duration::from_secs(request.want.waits_s.into());
            self.until.entry(request.number).or_insert(until);
        }
        let is_closed = |number| self.open.iter().all(|open| open.number != number);
        if self.stands.is_some_and(is_closed) {
            self.loses_it();
        }
    }

    /// What stands leaves by itself.
    fn loses_it(&mut self) {
        if let Some(number) = self.stands.take() {
            self.gone = true;
            *self.left.entry(self.all[&number].machine.clone()).or_default() += 1;
        }
    }

    /// Whether so many of this computer left that its next ones wait for somebody to type.
    fn rests(&self, machine: &MachineId) -> bool {
        self.left.get(machine).is_some_and(|left| *left >= MAX_LEFT)
    }

    /// Whether more of its computer may wait than the person is asked about.
    fn is_crowded(&self, machine: &MachineId) -> bool {
        let waits = self
            .until
            .iter()
            .filter(|(number, until)| self.all[number].machine == *machine && **until > self.now);
        waits.count() > MAX_WAITING
    }

    fn agents_named_in(&self, line: &str) -> BTreeSet<AgentId> {
        let of = self.all.values();
        let of = of.filter(|one| line.contains(&format!("({})", one.label.get())));
        of.map(|request| request.agent).collect()
    }

    /// The only one.
    fn agent_named_in(&self, line: &str) -> AgentId {
        let named = self.agents_named_in(line);
        assert_eq!(named.len(), 1, "{line}");
        *named.first().unwrap()
    }

    fn noes_of(&mut self, number: u64) -> &mut u32 {
        self.noes.entry(self.all[&number].agent).or_default()
    }

    /// What was lost and the person has not read of: the agent, and what they said to it.
    fn unheard(&self) -> Vec<(AgentId, Said)> {
        let lost = self.lost.iter().map(|(number, said)| (self.all[number].agent, *said));
        let mut unheard: Vec<_> = lost.collect();
        for one in &self.told {
            let at = unheard.iter().position(|other| other == one);
            unheard.swap_remove(at.expect("no answer of that kind to this agent was lost"));
        }
        unheard
    }

    /// The person reads one of Eileen's lines.
    fn reads(&mut self, line: &str) {
        let is_no = [
            " was told no.",
            "Your no came too late",
            "in time, which is a no",
            " ran out",
            "Your no may have got through.",
        ];
        if is_no.iter().any(|no| line.contains(no)) {
            *self.noes.entry(self.agent_named_in(line)).or_default() += 1;
        }
        if line.contains(" third no in a row") {
            for agent in self.agents_named_in(line) {
                let is_missed = self.missed.contains(&agent);
                assert!(self.noes.get(&agent) >= Some(&MAX_NOES) || is_missed, "too early: {line}");
                assert!(self.stopped.insert(agent), "that was told before: {line}");
            }
        }
        if line.ends_with(" may have got through.") {
            let agent = self.agent_named_in(line);
            let is_said = |said: &Said| line.contains(&format!("Your {said} may"));
            let said = self.lost.values().copied().find(is_said);
            self.told.push((agent, said.expect("no answer of that kind was lost")));
            // Each of them is one that was lost.
            self.unheard();
        }
        if let Some((_, computer)) = line.split_once("says no more of this kind about ") {
            let (computer, _) = computer.split_once(" until").unwrap();
            self.quiet.insert(computer.to_owned());
            let there = self.all.values().filter(|one| one.computer == computer);
            self.missed.extend(there.map(|one| one.agent));
        }
        if line.contains("too narrow") {
            assert!(self.columns.unwrap() < LEAST_COLUMNS, "there is room enough");
        }
        if line.starts_with("You are asked again about") {
            for agent in self.agents_named_in(line) {
                self.noes.remove(&agent);
                self.missed.remove(&agent);
                assert!(self.stopped.remove(&agent), "it was not stopped: {line}");
            }
        }
    }
}

impl World {
    /// Something is written, which stays true to the window's width.
    fn writes(&mut self, lines: &str) -> bool {
        self.now += mem::take(&mut self.stands_still);
        let width = self.columns.unwrap_or(80).max(LEAST_COLUMNS);
        assert!(lines.lines().all(|line| columns(line) <= width), "{width}: {lines}");
        !self.torn
    }
}

impl Out for World {
    fn columns(&self) -> Option<usize> {
        self.columns
    }

    fn rows(&self) -> Option<usize> {
        self.columns.map(|columns| columns / 3)
    }

    fn show(&mut self, lines: &str) -> bool {
        self.rang = false;
        let is_read = self.writes(lines);
        if is_read {
            self.reads(&lines.replace('\n', " "));
        }
        is_read
    }

    fn pose(&mut self, lines: &str) -> Option<Duration> {
        assert!(mem::take(&mut self.rang), "it is shown without a sound");
        if !self.writes(lines) {
            return None;
        }
        assert!(self.columns.is_none_or(|columns| columns >= LEAST_COLUMNS), "it has no room");
        let number = number_in(lines, "command        | run ", '\n').unwrap();
        assert!(!self.nobody, "request {number} is shown to nobody");
        let again = self.again.remove(&number);
        assert!(self.shown.insert(number) || again, "request {number} is shown twice");
        let is_stopped = self.stopped.contains(&self.all[&number].agent);
        assert!(*self.noes_of(number) < MAX_NOES && !is_stopped, "its agent was stopped: {number}");
        assert!(!self.rests(&self.all[&number].machine), "nobody was there for the ones before");
        assert_eq!(self.stands, None, "another one stands");
        (self.read, self.stands) = (Some((number, self.now)), Some(number));
        Some(self.now)
    }

    fn ring(&mut self) {
        assert!(!self.nobody, "it rings for nobody");
        self.rang = true;
    }

    fn can_ask(&mut self) {
        assert!(!mem::replace(&mut self.looks, true), "it is asked already");
    }

    fn check(&mut self, words: CheckWords, by: CheckBy) {
        assert_eq!(self.window, None, "two windows are open");
        assert!(!self.nobody && !self.torn, "it opens where nobody reads why");
        let number = number_in(words.as_str(), "“run ", '”').unwrap();
        let often = words.as_str().ends_with(" as often as it wants until this agent ends");
        let (word, yes) = if often { ("always", Yes::Always) } else { ("yes", Yes::Once) };
        assert_eq!(self.typed_for(number), Some(word), "nobody asked for this check of {number}");
        let want = &self.all[&number].want;
        assert!(!often || want.covers == WantCovers::SameCall, "{number} is for this once");
        assert_eq!(by == CheckBy::Finger, want.needs.contains(&WantNeed::Finger));
        self.window = Some(Window { number, yes, back: false });
    }

    fn take_back(&mut self) {
        let window = self.window.as_mut().expect("no window is open");
        assert!(!mem::replace(&mut window.back, true), "it was taken back before");
    }

    fn send(&mut self, request: &Request, answer: Answer) {
        let number = request.number;
        assert_eq!(request, &self.all[&number], "it is answered as it was shown");
        let answered = self.flight.iter().any(|(other, _)| other.number == number);
        assert!(!answered, "request {number} has two answers on their way");
        self.stands = self.stands.filter(|stands| *stands != number);
        let ended = self.ended.map(|(window, answer)| (window.number, window.yes, answer));
        match answer {
            Answer::Yes(yes) => {
                assert_eq!(ended, Some((number, yes, CheckAnswer::Allowed)), "a yes of nobody's");
            }
            Answer::No(_) => {
                let denied = ended
                    .is_some_and(|(of, _, answer)| of == number && answer == CheckAnswer::Denied);
                let typed = self.typed_for(number).is_some_and(|line| line.starts_with("no"));
                assert!(denied || typed, "a no of nobody's to {number}");
            }
            Answer::Rule(rule) => {
                let is_against = match rule {
                    Rule::Blocked => Rule::of(&request.want) == Some(rule),
                    Rule::Unknown => {
                        Rule::of(&request.want) == Some(rule) || self.unshown.contains(&number)
                    }
                    Rule::Nobody => self.nobody || self.torn,
                    // The person reads so, if not at once then when they type next.
                    Rule::Stopped => {
                        let is_quiet = self.quiet.contains(&request.computer);
                        self.stopped.contains(&request.agent) || is_quiet
                    }
                    Rule::NoCheck(_) => self.cannot,
                    Rule::Crowd => self.is_crowded(&request.machine),
                };
                assert!(is_against, "{rule:?} is not against {number}");
            }
        }
        self.flight.push((request.clone(), answer));
    }
}

impl Asks {
    /// Whether an answer of the person's went only just now, so that nobody else is asked yet.
    fn is_just_sent(&self, now: Duration) -> bool {
        self.open.iter().any(|ask| match ask.stage {
            Stage::Sent(_, next) => next.is_some_and(|next| next <= now + PATIENCE),
            Stage::New | Stage::Waits | Stage::Stands { .. } | Stage::Held(_) => false,
        })
    }
}

struct Run {
    asks: Asks,
    world: World,
}

impl Run {
    fn step(&mut self, step: Step) {
        self.is_due();
        let Self { asks, world } = self;
        match step {
            Step::Wants(agent, kind, waits_s) => {
                let number = u64::try_from(world.all.len()).unwrap() + 1;
                let mut request = run_of(agent, number);
                if agent == 3 {
                    request = from_laptop(request);
                }
                if world.quiet.contains(&request.computer) {
                    world.missed.insert(request.agent);
                }
                request.want.waits_s = waits_s;
                if kind == Kind::Same {
                    request.want.covers = WantCovers::SameCall;
                }
                request.want.needs = match kind {
                    Kind::Plain | Kind::Same => vec![WantNeed::Yes],
                    Kind::Finger => vec![WantNeed::Finger],
                    Kind::Unknown => vec![WantNeed::Yes, WantNeed::Other],
                    Kind::Blocked => vec![WantNeed::Bypass],
                };
                world.all.insert(number, request.clone());
                world.open.push(request);
            }
            Step::Closes(which) => {
                if which < world.open.len() {
                    world.open.remove(which);
                }
            }
            Step::Look => {
                world.sees();
                asks.look(world.open.clone(), world.now, world);
            }
            Step::Says(says) => {
                if mem::take(&mut world.looks) {
                    world.cannot = says == Says::No;
                    let (what, reason) = ("the check of the person", "no password is set");
                    let says = match says {
                        Says::Yes => Ok(()),
                        Says::No => Err(PlatformError::Refused { what, reason }),
                        Says::Nothing => Err(PlatformError::DeadlineExceeded { call: what }),
                    };
                    asks.can_ask(&says, world.now, world);
                    world.cannot = false;
                }
            }
            Step::Types(line, ago) if !world.nobody => self.types(line, ago),
            Step::Types(..) => {}
            Step::Ends(answer) => self.ends(answer),
            Step::Arrives(which, way) => self.arrives(which, way),
            Step::Wait(time) => {
                let until = world.now + Duration::from_millis(time);
                while let Some(due) = self.asks.due().filter(|due| *due <= until) {
                    self.world.now = due.max(self.world.now);
                    self.is_due();
                }
                self.world.now = until.max(self.world.now);
            }
            Step::StandsStill(time) => world.stands_still = Duration::from_millis(time),
            Step::Resizes(columns) => world.columns = Some(columns),
            Step::Leaves => {
                world.nobody = true;
                asks.leave(world.now, world);
            }
            Step::Tears => world.torn = true,
        }
        self.hears();
    }

    /// Whatever is due comes before the next step, as it does in the terminal.
    fn is_due(&mut self) {
        let Self { asks, world } = self;
        if asks.due().is_some_and(|due| due <= world.now) {
            if world.stands.is_some_and(|number| world.until[&number] <= world.now) {
                world.loses_it();
            }
            asks.tick(world.now, world);
        }
        self.hears();
    }

    /// A bell for nothing that is written says that something waits until somebody types. It rings
    /// once for each computer.
    fn hears(&mut self) {
        let Self { asks, world } = self;
        let waits = asks.open.iter().filter(|ask| ask.stage == Stage::Waits);
        let waits = waits.map(|ask| ask.request.machine.clone());
        let (rest, others): (BTreeSet<_>, BTreeSet<_>) =
            waits.partition(|machine| world.rests(machine));
        if mem::take(&mut world.rang) {
            assert!(!rest.is_subset(&world.rung), "it rings for nothing");
            world.rung.extend(rest);
        } else if world.stands.is_none() && others.is_empty() && !asks.is_just_sent(world.now) {
            assert!(rest.is_subset(&world.rung), "nobody hears that something waits");
        }
    }

    /// The person types something. What it is for is known by what they could read.
    fn types(&mut self, line: &'static str, ago: u64) {
        let Self { asks, world } = self;
        let at = world.now.saturating_sub(Duration::from_millis(ago));
        world.typed = Some((line, at));
        world.quiet.clear();
        world.left.clear();
        world.rung.clear();
        let is_answer = ["yes", "always", "no"].iter().any(|word| line.starts_with(word));
        let is_read = world.stands.filter(|number| world.typed_for(*number).is_some());
        let is_open = world.window.is_some_and(|window| !window.back);
        // It may be for one that is gone, and so for none, even if nobody could read this one yet.
        let is_shown_again = if is_answer && mem::take(&mut world.gone) {
            world.typed = None;
            world.stands
        } else {
            is_read.filter(|_| line.starts_with("yes,"))
        };
        if let Some(number) = is_shown_again.filter(|_| !is_open) {
            world.again.insert(number);
            world.stands = None;
        }
        let has_room = world.window.is_none() && !world.torn;
        asks.typed(line, at, world.now, world);
        world.typed = None;
        let Some(number) = is_read.filter(|_| is_shown_again.is_none()) else { return };
        let is_always = line == "always" && world.all[&number].want.covers == WantCovers::SameCall;
        if has_room && (line == "yes" || is_always) {
            assert_eq!(world.window.map(|window| window.number), Some(number), "{line} is lost");
        }
        if line.starts_with("no") {
            let is_sent = world.flight.iter().any(|(request, _)| request.number == number);
            assert!(is_sent, "a no to {number} is lost");
        }
    }

    /// The system's check ends, and its window has gone.
    fn ends(&mut self, answer: CheckAnswer) {
        let Self { asks, world } = self;
        let Some(window) = world.window.take() else { return };
        world.ended = (!window.back).then_some((window, answer));
        if world.ended.is_some() && answer == CheckAnswer::Allowed {
            *world.noes_of(window.number) = 0;
            let request = &world.all[&window.number];
            world.stopped.remove(&request.agent);
            if !world.quiet.contains(&request.computer) {
                world.missed.remove(&request.agent);
            }
        }
        asks.checked(Ok(answer), world.now, world);
        world.ended = None;
    }

    fn arrives(&mut self, which: usize, way: Way) {
        let Self { asks, world } = self;
        if which >= world.flight.len() {
            return;
        }
        let (request, answer) = world.flight.remove(which);
        let number = request.number;
        let went = match way {
            Way::Fails => Err(away()),
            Way::IsLost(_) => Err(MeshError::NoAnswer),
            Way::IsLate => Err(refused(NOT_OPEN)),
            Way::NotShown if matches!(answer, Answer::Yes(_)) => {
                world.unshown.insert(number);
                Err(refused(NOT_SHOWN))
            }
            Way::GetsThere | Way::NotShown => Ok(()),
        };
        let said = match answer {
            Answer::Yes(yes) => Some(Said::Yes(yes)),
            Answer::No(_) => Some(Said::No),
            Answer::Rule(_) => None,
        };
        if said.is_some() && matches!(way, Way::Fails | Way::IsLost(_)) {
            world.again.insert(number);
        }
        if let (Some(said), Way::IsLost(_)) = (said, way) {
            let lost = world.lost.entry(number).or_insert(said);
            *lost = said.max(*lost);
        }
        if went.is_ok() {
            // It was still open, so none before this one got there.
            world.lost.remove(&number);
        }
        // Whatever else is over stays open until the news of it comes.
        if way == Way::IsLost(true) {
            world.open.retain(|open| open.number != number);
        }
        asks.settled(&Key::of(&request), went, world.now, world);
    }

    /// What holds between any two steps.
    fn check(&self) {
        let Self { asks, world } = self;
        let standing: Vec<_> = asks.open.iter().filter(|ask| ask.stands()).collect();
        assert!(standing.len() <= 1, "two requests stand");
        let standing = standing.first().map(|ask| ask.request.number);
        assert_eq!(standing, world.stands, "what stands is what was shown last");
        let is_new = asks.open.iter().any(|ask| ask.stage == Stage::New);
        assert!(!is_new || world.looks, "what just came waits for nothing");
        let sent = asks.open.iter().filter(|ask| matches!(ask.stage, Stage::Sent(..)));
        let sent: BTreeSet<_> = sent.map(|ask| ask.request.number).collect();
        let flight: BTreeSet<_> = world.flight.iter().map(|(one, _)| one.number).collect();
        assert_eq!(sent, flight, "each answer on its way is of a request that waits for it");
        let window = asks.check.as_ref().map(|check| Window {
            number: check.key.number,
            yes: check.yes,
            back: check.back,
        });
        assert_eq!(window, world.window);
        if let Some(window) = window.filter(|window| !window.back) {
            assert_eq!(standing, Some(window.number), "a check is open for what stands");
        }
        // Nothing waits for its turn but behind another one of the person's, whose answer went only
        // just now if it was given, for a wider window, or for somebody who is there.
        let waits = asks
            .open
            .iter()
            .any(|ask| ask.stage == Stage::Waits && !world.rests(&ask.request.machine));
        let just_sent = asks.is_just_sent(world.now);
        assert!(!waits || standing.is_some() || just_sent || asks.narrow, "nobody is asked");
        let rests = asks.open.iter().any(|ask| !matches!(ask.stage, Stage::Sent(_, None)));
        assert_eq!(asks.due().is_some(), rests, "whatever waits has an end");
    }

    /// Nobody does anything more, and every answer gets there.
    fn rest(&mut self) {
        self.world.columns = None;
        self.step(Step::Look);
        // Each turn ends a request, a window or an answer's way.
        for _ in 0..3 * self.world.all.len() + 3 {
            self.step(Step::Ends(CheckAnswer::Closed));
            self.step(Step::Arrives(0, Way::GetsThere));
            self.step(Step::Wait(600_000));
            self.check();
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1_000))]

    #[test]
    fn whatever_happens_only_the_person_says_yes_and_every_request_ends(
        // Now and then somebody types next to nothing for a long time.
        steps in prop_oneof![3 => Just(18), 1 => Just(1)]
            .prop_flat_map(|types| prop::collection::vec(step(types), 0..200)),
    ) {
        let mut run = Run { asks: Asks::default(), world: World::default() };
        for step in steps {
            run.step(step);
            run.check();
        }
        run.rest();
        prop_assert!(run.asks.open.is_empty(), "left over: {:?}", run.asks.open);
        prop_assert!(run.world.window.is_none() && run.world.flight.is_empty());
        // Whatever may have counted unheard was told of in the end.
        let unheard = run.world.unheard();
        prop_assert!(unheard.is_empty() || run.world.torn, "{unheard:?}");
    }
}
