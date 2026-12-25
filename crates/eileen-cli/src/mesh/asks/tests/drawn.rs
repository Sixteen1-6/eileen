//! Draws what the agents, their computer, the person and the system's window do, in any order, and
//! checks what must hold in every one. It goes by what was shown, typed and sent, not by how
//! [`Asks`] keeps it.

use std::collections::{BTreeMap, BTreeSet};

use proptest::prelude::*;

use super::super::visible::columns;
use super::*;

#[derive(Debug, Clone, Copy)]
enum Step {
    /// An agent wants something, and waits so many seconds for it.
    Wants(u8, Kind, u32),
    /// Its computer closes one of its requests.
    Closes(usize),
    /// This computer looks at what is open.
    Look,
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

fn step() -> impl Strategy<Value = Step> {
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
    let time = prop_oneof![4 => 0_u64..1_500, 2 => 1_500_u64..40_000, 1 => 40_000_u64..900_000];
    prop_oneof![
        12 => (1_u8..4, kind, 1_u32..600).prop_map(|(agent, kind, waits_s)| {
            Step::Wants(agent, kind, waits_s)
        }),
        2 => (0_usize..8).prop_map(Step::Closes),
        12 => Just(Step::Look),
        18 => (line, prop_oneof![6 => Just(0_u64), 1 => 1_u64..3_000])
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
struct World {
    now: Duration,
    stands_still: Duration,
    /// How wide the window is, once it says so.
    columns: Option<usize>,
    /// Every request there was.
    all: BTreeMap<u64, Request>,
    /// Those that are open at the other computer.
    open: Vec<Request>,
    window: Option<Window>,
    flight: Vec<(Request, Answer)>,

    /// The request on the screen that was shown last, and since when it can be read.
    read: Option<(u64, Duration)>,
    shown: BTreeSet<u64>,
    /// Those whose answer failed or was no whole one, so that they may be shown once more.
    again: BTreeSet<u64>,
    /// Those with an answer that was lost, and what may count of it now.
    lost: BTreeMap<u64, Said>,
    /// What the person read of such answers. No line says which request of the agent it was.
    told: Vec<(AgentId, Said)>,
    /// Those whose yes came back since something in them was not shown.
    unshown: BTreeSet<u64>,
    /// The noes in a row that the person read of, for each agent.
    noes: BTreeMap<AgentId, u32>,
    nobody: bool,
    torn: bool,

    /// What is handled right now: a line with the time it was typed at, and the end of a check that
    /// was not taken back.
    typed: Option<(&'static str, Duration)>,
    ended: Option<(Window, CheckAnswer)>,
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

    fn agent_named_in(&self, line: &str) -> Option<AgentId> {
        let of = self.all.values().find(|one| line.contains(&format!("({})", one.label.get())));
        of.map(|request| request.agent)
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
            let agent = self.agent_named_in(line).unwrap();
            *self.noes.entry(agent).or_default() += 1;
        }
        if line.ends_with(" may have got through.") {
            let agent = self.agent_named_in(line).unwrap();
            let is_said = |said: &Said| line.contains(&format!("Your {said} may"));
            let said = self.lost.values().copied().find(is_said);
            self.told.push((agent, said.expect("no answer of that kind was lost")));
            // Each of them is one that was lost.
            self.unheard();
        }
        if line.contains("too narrow") {
            assert!(self.columns.unwrap() < LEAST_COLUMNS, "there is room enough");
        }
        if line.starts_with("You are asked again about") {
            let again = |label: &str| line.contains(&format!("({label})"));
            for request in self.all.values().filter(|request| again(request.label.get())) {
                self.noes.remove(&request.agent);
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

    fn show(&mut self, lines: &str) -> bool {
        let is_read = self.writes(lines);
        if is_read {
            self.reads(&lines.replace('\n', " "));
        }
        is_read
    }

    fn pose(&mut self, lines: &str) -> Option<Duration> {
        if !self.writes(lines) {
            return None;
        }
        assert!(self.columns.is_none_or(|columns| columns >= LEAST_COLUMNS), "it has no room");
        let number = number_in(lines, "command        | run ", '\n').unwrap();
        assert!(!self.nobody, "request {number} is shown to nobody");
        let again = self.again.remove(&number);
        assert!(self.shown.insert(number) || again, "request {number} is shown twice");
        assert!(*self.noes_of(number) < MAX_NOES, "the agent of {number} was stopped");
        self.read = Some((number, self.now));
        Some(self.now)
    }

    fn ring(&mut self) {
        assert!(!self.nobody, "it rings for nobody");
    }

    fn check(&mut self, words: CheckWords, by: CheckBy) {
        assert_eq!(self.window, None, "two windows are open");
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
            Answer::Rule(_) => {
                let unknown = Rule::of(&request.want).is_some() || self.unshown.contains(&number);
                let nobody = self.nobody || self.torn;
                let stopped = *self.noes_of(number) >= MAX_NOES;
                assert!(unknown || nobody || stopped, "no rule is against {number}");
            }
        }
        self.flight.push((request.clone(), answer));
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
            Step::Look => asks.look(world.open.clone(), world.now, world),
            Step::Types(line, ago) if !world.nobody => {
                let at = world.now.saturating_sub(Duration::from_millis(ago));
                world.typed = Some((line, at));
                if line.starts_with("yes,")
                    && let Some((number, _)) = world.read
                    && world.typed_for(number).is_some()
                {
                    world.again.insert(number);
                }
                asks.typed(line, at, world.now, world);
                world.typed = None;
            }
            Step::Types(..) => {}
            Step::Ends(answer) => {
                let Some(window) = world.window.take() else { return };
                world.ended = (!window.back).then_some((window, answer));
                if world.ended.is_some() && answer == CheckAnswer::Allowed {
                    *world.noes_of(window.number) = 0;
                }
                asks.checked(Ok(answer), world.now, world);
                world.ended = None;
            }
            Step::Arrives(which, way) => self.arrives(which, way),
            Step::Wait(time) => {
                let until = world.now + Duration::from_millis(time);
                while let Some(due) = asks.due().filter(|due| *due <= until) {
                    world.now = due.max(world.now);
                    asks.tick(world.now, world);
                }
                world.now = until.max(world.now);
            }
            Step::StandsStill(time) => world.stands_still = Duration::from_millis(time),
            Step::Resizes(columns) => world.columns = Some(columns),
            Step::Leaves => {
                world.nobody = true;
                asks.leave(world.now, world);
            }
            Step::Tears => world.torn = true,
        }
    }

    /// Whatever is due comes before the next step, as it does in the terminal.
    fn is_due(&mut self) {
        if self.asks.due().is_some_and(|due| due <= self.world.now) {
            self.asks.tick(self.world.now, &mut self.world);
        }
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
        if let Some(number) = standing {
            assert_eq!(world.read.unwrap().0, number, "what stands is what was shown last");
        }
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
        // just now if it was given, or for a wider window.
        let waits = asks.open.iter().any(|ask| ask.stage == Stage::Waits);
        let just_sent = asks.open.iter().any(|ask| match ask.stage {
            Stage::Sent(_, next) => next.is_some_and(|next| next <= world.now + PATIENCE),
            Stage::Waits | Stage::Stands { .. } | Stage::Held(_) => false,
        });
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
        steps in prop::collection::vec(step(), 0..160),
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
