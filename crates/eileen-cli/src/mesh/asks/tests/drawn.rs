//! Draws what the agents, their computers, the person and the system's window do, in any order, and
//! checks what must hold in every one. It goes by what was shown, typed, sent and put on record, not
//! by how [`Asks`] keeps it.

use std::collections::{BTreeMap, BTreeSet};

use eileen_contracts::mesh::BypassCovers;
use proptest::prelude::*;

use super::super::allow::lasts;
use super::super::bypass::RESTS;
use super::super::visible::columns;
use super::bypass::{on_laptop, paired};
use super::*;
use crate::mesh::mode::is_off;

mod step;

use self::step::{Kind, Step, WISHES, Way, step};

/// The system's window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Window {
    /// The request that it is for, and how much of it; `None` for the bypass mode.
    of: Option<(u64, Yes)>,
    back: bool,
}

/// One time that everything is allowed.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Allowed {
    machine: MachineId,
    covers: BypassCovers,
    until: Option<Duration>,
    /// What its computer says of it.
    shows: Shows,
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
    /// Those that may be shown once more: their answer failed or was no whole one, or for a while
    /// nobody had to be asked about them.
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

    /// The question of the bypass mode that stands, and since when it can be read.
    asked: Option<(String, Duration)>,
    /// The one whose check has ended, for whatever begins by it.
    passed: Option<String>,
    /// When the person said no to it last.
    refused: Option<Duration>,
    ids: u128,
    known: Known,
    disk: Disk,
    slept: bool,
}

/// What the other computers know of the mode.
#[derive(Default)]
struct Known {
    /// What began by a row, and what of it each of them was told last.
    began: BTreeMap<BypassId, Allowed>,
    on: BTreeSet<BypassId>,
    /// Whether they do not show the next one at once.
    late: bool,
    /// Whether one of them said something that nobody has looked at yet.
    news: bool,
}

/// What stands on record.
#[derive(Default)]
struct Disk {
    full: bool,
    /// The requests, each with what let it through.
    recorded: BTreeSet<(u64, BypassId)>,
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

    /// Whether this time that everything is allowed is for the agent of this number's request.
    fn is_for(&self, number: u64, id: BypassId) -> bool {
        let (request, one) = (&self.all[&number], &self.known.began[&id]);
        let is_agent = match one.covers {
            BypassCovers::All => true,
            BypassCovers::One { agent } => agent == request.agent,
            BypassCovers::Other => false,
        };
        is_agent && one.machine == request.machine
    }

    /// The times that are for it, of which its computer says this.
    fn covered(&self, number: u64, shows: Shows) -> impl Iterator<Item = BypassId> {
        let says = move |id: BypassId| self.shown(&self.all[&number].machine, id) == shows;
        let on = self.known.on.iter().copied();
        on.filter(move |id| self.is_for(number, *id) && says(*id))
    }

    fn is_covered(&self, number: u64) -> bool {
        self.covered(number, Shows::Yes).next().is_some()
    }

    /// Whether it is on record that this one lets this request through, and it still may.
    fn is_let_through(&self, number: u64, by: BypassId) -> bool {
        self.disk.recorded.contains(&(number, by))
            && self.covered(number, Shows::Yes).any(|id| id == by)
    }

    /// Whether that computer takes this answer only while it shows the mode.
    fn goes_by_the_mode(&self, number: u64, answer: &Answer) -> bool {
        match answer {
            Answer::Mode(_) => true,
            Answer::Yes(_) => self.needs(number, WantNeed::Bypass),
            Answer::No(_) | Answer::Rule(_) => false,
        }
    }

    fn needs(&self, number: u64, need: WantNeed) -> bool {
        self.all[&number].want.needs.contains(&need)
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
    /// An agent wants something new.
    fn wants(&mut self, agent: u8, kind: Kind, waits_s: u32) {
        let number = u64::try_from(self.all.len()).unwrap() + 1;
        let request = run_of(agent, number);
        let mut request = if agent == 3 { on_laptop(request) } else { request };
        request.want.waits_s = waits_s;
        if kind == Kind::Same {
            request.want.covers = WantCovers::SameCall;
        }
        request.want.needs = match kind {
            Kind::Plain | Kind::Same => vec![WantNeed::Yes],
            Kind::Finger => vec![WantNeed::Finger],
            Kind::Unknown => vec![WantNeed::Yes, WantNeed::Other],
            Kind::Blocked => vec![WantNeed::Bypass],
            Kind::BlockedWipe => vec![WantNeed::Bypass, WantNeed::Finger],
        };
        self.all.insert(number, request.clone());
        self.open.push(request);
    }

    /// Something is written, which stays true to the window's width.
    fn writes(&mut self, lines: &str) -> bool {
        self.now += mem::take(&mut self.stands_still);
        let width = self.columns.unwrap_or(80).max(LEAST_COLUMNS);
        assert!(lines.lines().all(|line| columns(line) <= width), "{width}: {lines}");
        if self.torn {
            // Nobody can read the question either.
            self.asked = None;
        }
        !self.torn
    }
}

impl Out for World {
    fn now(&mut self) -> Duration {
        self.now
    }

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
        assert_eq!(self.asked, None, "a question stands");
        let Some(number) = number_in(lines, "command        | run ", '\n') else {
            assert!(!self.nobody && !self.disk.full, "that cannot begin");
            let (line, _) = self.typed.expect("nobody typed anything");
            assert!(WISHES.contains(&line), "nobody asked for that: {line}");
            let is_soon = |no: Duration| self.now < no + RESTS;
            assert!(!self.refused.is_some_and(is_soon), "it was refused just now");
            if let Some((number, _)) = self.read.take() {
                self.again.insert(number);
            }
            self.asked = Some((lines.replace('\n', " "), self.now));
            return Some(self.now);
        };
        assert!(!self.nobody, "request {number} is shown to nobody");
        let again = self.again.remove(&number);
        assert!(self.shown.insert(number) || again, "request {number} is shown twice");
        assert!(*self.noes_of(number) < MAX_NOES, "the agent of {number} was stopped");
        let is_wipe = self.needs(number, WantNeed::Finger);
        assert!(!self.is_covered(number) || is_wipe, "nobody has to be asked about {number}");
        // That can have ended since, while the terminal stood still.
        let shows = |id: &BypassId| self.known.began[id].shows == Shows::Yes;
        let was_covered = self.known.on.iter().any(|id| self.is_for(number, *id) && shows(id));
        assert!(was_covered || !self.needs(number, WantNeed::Bypass), "no yes opens {number}");
        assert!(!self.needs(number, WantNeed::Other), "nobody knows what {number} takes");
        self.read = Some((number, self.now));
        Some(self.now)
    }

    fn ring(&mut self) {
        assert!(!self.nobody, "it rings for nobody");
    }

    fn check(&mut self, words: CheckWords, by: CheckBy) {
        assert_eq!(self.window, None, "two windows are open");
        let Some(number) = number_in(words.as_str(), "“run ", '”') else {
            let (_, since) = self.asked.as_ref().expect("no question stands");
            assert!(self.now >= *since + READ, "nobody has read it yet");
            assert_eq!(by, CheckBy::Finger);
            self.window = Some(Window { of: None, back: false });
            return;
        };
        let often = words.as_str().ends_with(" as often as it wants until this agent ends");
        let (word, yes) = if often { ("always", Yes::Always) } else { ("yes", Yes::Once) };
        assert_eq!(self.typed_for(number), Some(word), "nobody asked for this check of {number}");
        let want = &self.all[&number].want;
        assert!(!often || want.covers == WantCovers::SameCall, "{number} is for this once");
        assert_eq!(by == CheckBy::Finger, want.needs.contains(&WantNeed::Finger));
        self.window = Some(Window { of: Some((number, yes)), back: false });
    }

    fn take_back(&mut self) {
        if let Some(window) = &mut self.window {
            assert!(!mem::replace(&mut window.back, true), "it was taken back before");
        } else {
            // It has just ended, and that does not count any more.
            assert!(self.ended.take().is_some(), "no window is open");
            self.passed = None;
        }
    }

    fn send(&mut self, request: &Request, answer: Answer) {
        let number = request.number;
        assert_eq!(request, &self.all[&number], "it is answered as it was shown");
        let answered = self.flight.iter().any(|(other, _)| other.number == number);
        assert!(!answered, "request {number} has two answers on their way");
        let ended = self.ended.and_then(|(window, answer)| {
            let (number, yes) = window.of?;
            Some((number, yes, answer))
        });
        match answer {
            Answer::Yes(yes) => {
                assert_eq!(ended, Some((number, yes, CheckAnswer::Allowed)), "a yes of nobody's");
                let by_mode = self.known.on.iter().any(|id| self.is_let_through(number, *id));
                let is_blocked = self.needs(number, WantNeed::Bypass);
                assert!(!is_blocked || by_mode, "no yes opens {number}");
            }
            Answer::Mode(id) => {
                let is_off = self.typed.is_some_and(|(line, _)| is_off(line));
                assert!(!is_off, "{number} goes through after `off`");
                assert!(self.is_let_through(number, id), "{number} is not let through by {id}");
                assert!(!self.needs(number, WantNeed::Finger), "{number} takes the finger");
                assert!(!self.needs(number, WantNeed::Other), "nobody knows what {number} takes");
            }
            Answer::No(_) => {
                let denied = ended
                    .is_some_and(|(of, _, answer)| of == number && answer == CheckAnswer::Denied);
                let typed = self.typed_for(number).is_some_and(|line| line.starts_with("no"));
                assert!(denied || typed, "a no of nobody's to {number}");
            }
            Answer::Rule(_) => {
                let unknown = self.needs(number, WantNeed::Other) || self.unshown.contains(&number);
                let nobody = self.nobody || self.torn;
                let stopped = *self.noes_of(number) >= MAX_NOES;
                // One that its computer may show in a moment is waited for.
                let covers = |shows| self.covered(number, shows).next().is_some();
                let blocked = self.needs(number, WantNeed::Bypass)
                    && !covers(Shows::Yes)
                    && !covers(Shows::NotYet);
                assert!(unknown || nobody || stopped || blocked, "no rule is against {number}");
            }
        }
        self.flight.push((request.clone(), answer));
    }

    fn there(&self) -> There {
        paired().did.there
    }

    fn id(&mut self) -> BypassId {
        self.ids += 1;
        BypassId::from_parts(1, self.ids)
    }

    fn can_record(&mut self) -> io::Result<()> {
        if self.disk.full { Err(ErrorKind::StorageFull.into()) } else { Ok(()) }
    }

    fn records(&mut self, row: &Row<'_>) -> io::Result<()> {
        self.can_record()?;
        match row {
            Row::Began { bypass, target, time } => {
                let question = self.passed.as_ref().expect("nobody has allowed that");
                assert!(question.contains(&target.name), "{question}: {}", target.name);
                assert!(question.contains(&lasts(*time)), "{question}: {time:?}");
                let all = BypassCovers::All;
                let one = Allowed {
                    machine: target.machine.clone(),
                    covers: target.agent.map_or(all, |agent| BypassCovers::One { agent }),
                    until: time.map(|time| self.now + time),
                    shows: if self.known.late { Shows::NotYet } else { Shows::Yes },
                };
                self.known.began.insert(*bypass, one);
            }
            Row::Allowed { bypass, request } => {
                let number = request.number;
                assert!(
                    self.disk.recorded.insert((number, *bypass)),
                    "{number} is on record twice"
                );
                assert!(self.is_let_through(number, *bypass), "{number} is let through by nothing");
            }
            Row::Ended { bypass, why, .. } => {
                assert!(!self.known.on.contains(bypass), "its computer hears of the end first");
                let ends = self.known.began[bypass].until;
                let is_over = |by: Duration| ends.is_some_and(|ends| ends <= self.now + by);
                match why {
                    End::Time => assert!(is_over(NEAR), "its time is not over"),
                    End::There | End::NotShown | End::TooOld => {
                        assert!(!is_over(Duration::ZERO), "its time is over, and not only there");
                    }
                    End::TurnedOff | End::Replaced | End::NoRecord | End::Nobody => {}
                    End::AgentEnded | End::Unpaired | End::Stopped => {
                        panic!("nothing did: {why:?}")
                    }
                }
            }
        }
        Ok(())
    }

    fn record_file(&self) -> String {
        "record".to_owned()
    }

    fn allows(&mut self, machine: &MachineId, all: Vec<Bypass>) {
        self.known.on.retain(|id| self.known.began[id].machine != *machine);
        for one in all {
            assert!(self.known.began.contains_key(&one.id), "it began by no row");
            assert_eq!(self.known.began[&one.id].covers, one.covers);
            self.known.on.insert(one.id);
        }
    }

    fn shown(&self, _machine: &MachineId, id: BypassId) -> Shows {
        let one = self.known.began.get(&id).filter(|_| self.known.on.contains(&id));
        // Whatever tells it has a clock of its own.
        let one = one.filter(|one| one.until.is_none_or(|until| self.now < until));
        one.map_or(Shows::No, |one| one.shows)
    }
}

struct Run {
    asks: Asks,
    world: World,
}

impl Run {
    fn step(&mut self, step: Step) {
        // After a sleep whatever wakes this computer comes before any timer, and `off` always does.
        let is_first = matches!(step, Step::Types(line, _) if is_off(line));
        if !mem::take(&mut self.world.slept) && !is_first {
            self.is_due();
        }
        let Self { asks, world } = self;
        match step {
            Step::Wants(agent, kind, waits_s) => world.wants(agent, kind, waits_s),
            Step::Closes(which) => {
                if which < world.open.len() {
                    world.open.remove(which);
                }
            }
            Step::Look => self.looks(),
            // Beside that question it ends the mode or not, by who was stopped.
            Step::Types("ask again", _) if world.asked.is_some() => {}
            Step::Types(line, ago) if !world.nobody => {
                self.types(line, self.world.now.saturating_sub(Duration::from_millis(ago)));
            }
            Step::Types(..) => {}
            Step::Ends(answer) => self.ends(answer),
            Step::Arrives(which, way) => self.arrives(which, way),
            Step::Wait(time) => {
                let until = world.now + Duration::from_millis(time);
                while let Some(due) = asks.due().filter(|due| *due <= until) {
                    world.now = due.max(world.now);
                    asks.tick(world.now, world);
                }
                world.now = until.max(world.now);
            }
            Step::Sleeps(time) => {
                world.now += Duration::from_millis(time);
                world.slept = true;
            }
            Step::StandsStill(time) => world.stands_still = Duration::from_millis(time),
            Step::Resizes(columns) => world.columns = Some(columns),
            Step::Leaves => {
                (world.nobody, world.asked) = (true, None);
                asks.leave(world.now, world);
            }
            Step::Tears => world.torn = true,
            Step::Shows(which, shows, looks) => {
                world.known.late = shows != Shows::Yes;
                let id = world.known.on.iter().nth(which).copied();
                // What a computer says no more, or never did, stays so.
                let one = id.and_then(|id| world.known.began.get_mut(&id));
                if let Some(one) = one.filter(|one| one.shows != Shows::No) {
                    (one.shows, world.known.news) = (shows, true);
                }
                if looks {
                    self.looks();
                }
            }
            Step::Fills(full) => world.disk.full = full,
        }
    }

    /// The person typed this `at` that time.
    fn types(&mut self, line: &'static str, at: Duration) {
        let Self { asks, world } = self;
        world.typed = Some((line, at));
        if line.starts_with("yes,")
            && let Some((number, _)) = world.read
            && world.typed_for(number).is_some()
        {
            world.again.insert(number);
        }
        if (line.starts_with("no") || is_off(line)) && world.asked.take().is_some() {
            world.refused = Some(world.now);
        }
        if is_off(line) || asks.means_off(line) {
            asks.off(world.now, world);
            assert!(world.known.on.is_empty(), "it goes on after `off`");
            self.is_due();
            self.looks();
        } else {
            asks.typed(line, at, world.now, world);
        }
        self.world.typed = None;
    }

    /// The system's window has gone with this answer.
    fn ends(&mut self, answer: CheckAnswer) {
        let Self { asks, world } = self;
        let Some(window) = world.window.take() else { return };
        world.ended = (!window.back).then_some((window, answer));
        if window.of.is_none() && !window.back {
            let (question, _) = world.asked.take().expect("no question stands");
            world.passed = (answer == CheckAnswer::Allowed).then_some(question);
            if answer == CheckAnswer::Denied {
                world.refused = Some(world.now);
            }
        }
        asks.checked(Ok(answer), world.now, world);
        world.passed = None;
        if let Some((window, CheckAnswer::Allowed)) = world.ended.take()
            && let Some((number, _)) = window.of
        {
            *world.noes_of(number) = 0;
        }
    }

    fn looks(&mut self) {
        self.asks.look(self.world.open.clone(), self.world.now, &mut self.world);
        self.world.known.news = false;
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
            Way::NotShown if !answer.is_no() => {
                world.unshown.insert(number);
                Err(refused(NOT_SHOWN))
            }
            Way::NoMode if world.goes_by_the_mode(number, &answer) => Err(refused(NO_MODE)),
            Way::GetsThere | Way::NotShown | Way::NoMode => Ok(()),
        };
        let said = answer.said();
        if went.is_err() {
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
            of: match &check.of {
                CheckOf::Request(key, yes) => Some((key.number, *yes)),
                CheckOf::Mode => None,
            },
            back: check.back,
        });
        assert_eq!(window, world.window);
        assert_eq!(asks.mode.is_asked(), world.asked.is_some(), "the same question stands");
        assert!(world.asked.is_none() || standing.is_none(), "a request stands beside it");
        if let Some(window) = window.filter(|window| !window.back) {
            let number = window.of.map(|(number, _)| number);
            assert_eq!(standing, number, "a check is open for what stands");
        }
        let is_on = !asks.on(world.now).is_empty();
        assert_eq!(is_on, !world.known.on.is_empty(), "the title says what the computers know");
        // Nothing waits for its turn but behind another one of the person's, whose answer went only
        // just now if it was given, or for a wider window.
        let waits = asks.open.iter().any(|ask| ask.stage == Stage::Waits);
        let just_sent = asks.open.iter().any(|ask| match ask.stage {
            Stage::Sent(_, next) => next.is_some_and(|next| next <= world.now + PATIENCE),
            Stage::New | Stage::Waits | Stage::Stands { .. } | Stage::Held(_) => false,
        });
        let is_held = standing.is_some() || world.asked.is_some() || just_sent || asks.narrow;
        assert!(!waits || is_held, "nobody is asked");
        // One that the person need not be asked about waits for its computer alone, or for its turn,
        // which comes at once.
        let is_next = asks.due().is_some_and(|due| due <= world.now);
        for ask in asks.open.iter().filter(|ask| ask.stage == Stage::New) {
            let number = ask.key.number;
            let is_late = |id: &BypassId| world.known.began[id].shows == Shows::NotYet;
            let waits = world.known.news || world.known.on.iter().any(is_late);
            assert!(waits || is_next, "{number} waits for nothing");
        }
        let rests = asks.open.iter().any(|ask| !matches!(ask.stage, Stage::Sent(_, None)));
        // The question waits for the end of its check, or of the one before.
        let opens = world.asked.is_some() && window.is_none();
        let is_due = rests || opens || is_on;
        assert_eq!(asks.due().is_some(), is_due, "whatever waits has an end");
    }

    /// Nobody does anything more, and every answer gets there.
    fn rest(&mut self) {
        self.world.columns = None;
        self.step(Step::Look);
        self.step(Step::Types("off", 0));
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
            // They left the screen for as long as it seemed that the mode lets them through.
            let news = run.asks.open.iter().filter(|ask| ask.stage == Stage::New);
            run.world.again.extend(news.map(|ask| ask.key.number));
        }
        run.rest();
        prop_assert!(run.asks.open.is_empty(), "left over: {:?}", run.asks.open);
        prop_assert!(run.world.window.is_none() && run.world.flight.is_empty());
        // Whatever may have counted unheard was told of in the end.
        let unheard = run.world.unheard();
        prop_assert!(unheard.is_empty() || run.world.torn, "{unheard:?}");
    }
}
