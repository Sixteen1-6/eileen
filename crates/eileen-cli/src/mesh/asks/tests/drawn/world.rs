//! All but [`Asks`]: the other computers with their agents, the person, the system and the disk. It
//! holds what [`Asks`] does against what these know.

use std::collections::{BTreeMap, BTreeSet};

use eileen_contracts::mesh::BypassCovers;

use super::super::super::allow::lasts;
use super::super::super::bypass::RESTS;
use super::super::super::noes::MAX_NOES;
use super::super::super::share::{MAX_LEFT, MAX_WAITING};
use super::super::super::visible::columns;
use super::super::super::words::MOST_CALLS;
use super::super::bypass::{on_laptop, paired};
use super::super::*;
use super::step::{Kind, WISHES};

/// The system's window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Window {
    /// The request that it is for, and how much of it; `None` for the bypass mode.
    pub(super) of: Option<(u64, Yes)>,
    pub(super) back: bool,
}

/// One time that everything is allowed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Allowed {
    machine: MachineId,
    covers: BypassCovers,
    until: Option<Duration>,
    /// What its computer says of it.
    pub(super) shows: Shows,
}

/// Whether the next answer may be meant for something that left by itself.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Doubt {
    #[default]
    No,
    /// Nothing that is seen here tells.
    Maybe,
    Yes,
}

#[derive(Default)]
#[expect(clippy::struct_excessive_bools, reason = "independent facts about what goes on")]
pub(super) struct World {
    pub(super) now: Duration,
    pub(super) stands_still: Duration,
    /// How wide the window is, once it says so.
    pub(super) columns: Option<usize>,
    /// Every request there was.
    pub(super) all: BTreeMap<u64, Request>,
    /// Those that are open at the other computers.
    pub(super) open: Vec<Request>,
    /// Whether the system was asked if it can ask the person, and has not said so.
    pub(super) looks: bool,
    pub(super) window: Option<Window>,
    pub(super) flight: Vec<(Request, Answer)>,

    /// When the time of each request is over that this computer has seen.
    until: BTreeMap<u64, Duration>,
    /// The request on the screen that was shown last, and since when it can be read.
    pub(super) read: Option<(u64, Duration)>,
    /// The same, until it is answered or leaves by itself.
    pub(super) stands: Option<u64>,
    /// The one that stood when the question of the bypass mode came up, while that stands.
    pub(super) hidden: Option<u64>,
    /// Whether something left so since the person typed an answer.
    pub(super) gone: Doubt,
    /// The same for the answer that is handled right now.
    pub(super) in_doubt: Doubt,
    /// How many of each computer did since they typed anything, and the computers that rang for one
    /// that waits until they do.
    pub(super) left: BTreeMap<MachineId, u32>,
    pub(super) rung: BTreeSet<MachineId>,
    shown: BTreeSet<u64>,
    /// Those that may be shown once more: their answer failed or was no whole one, or for a while
    /// nobody had to be asked about them.
    pub(super) again: BTreeSet<u64>,
    /// Those with an answer that was lost, and what may count of it now.
    pub(super) lost: BTreeMap<u64, Said>,
    /// Those to which the person said no last, which did not get there.
    pub(super) lost_noes: BTreeSet<u64>,
    /// What the person read of such answers. No line says which request of the agent it was.
    told: Vec<(AgentId, Said)>,
    /// Those whose yes came back since something in them was not shown.
    pub(super) unshown: BTreeSet<u64>,
    /// The noes in a row that the person read of, for each agent, and those of which they read that
    /// its questions stopped.
    noes: BTreeMap<AgentId, u32>,
    stopped: BTreeSet<AgentId>,
    /// Those of the agent that they said yes to just now, as they were, and whether it was one of
    /// the stopped.
    before: Option<(AgentId, u32, bool)>,
    /// The computers about which Eileen says no more until they type something, and the agents
    /// that may have heard a no since then that they did not read of.
    pub(super) quiet: BTreeSet<String>,
    missed: BTreeSet<AgentId>,
    pub(super) nobody: bool,
    pub(super) torn: bool,

    /// What is handled right now: a line with the time it was typed at, and the end of a check that
    /// was not taken back.
    pub(super) typed: Option<(&'static str, Duration)>,
    pub(super) ended: Option<(Window, CheckAnswer)>,
    /// Whether it is the system saying that it cannot ask the person.
    pub(super) cannot: bool,
    /// Whether the bell rang for what is written next.
    pub(super) rang: bool,

    /// The question of the bypass mode that stands, and since when it can be read.
    pub(super) asked: Option<(String, Duration)>,
    /// The one whose check has ended, for whatever begins by it.
    pub(super) passed: Option<String>,
    /// When the person said no to it last.
    pub(super) refused: Option<Duration>,
    ids: u128,
    /// Whether a call went through by the mode in this turn of the terminal.
    pub(super) is_through: bool,
    /// The calls of which the person read that they may still run.
    pub(super) named: BTreeSet<u64>,
    pub(super) known: Known,
    pub(super) disk: Disk,
    pub(super) slept: bool,
}

/// What the other computers know of the mode.
#[derive(Default)]
pub(super) struct Known {
    /// What began by a row, and what of it each of them was told last.
    pub(super) began: BTreeMap<BypassId, Allowed>,
    pub(super) on: BTreeSet<BypassId>,
    /// The requests with a yes by it that may have got there, though nobody heard so.
    may_have: BTreeSet<u64>,
    /// Whether they do not show the next one at once.
    pub(super) late: bool,
    /// Whether one of them said something that nobody has looked at yet.
    pub(super) news: bool,
}

/// What stands on record.
#[derive(Default)]
pub(super) struct Disk {
    pub(super) full: bool,
    /// The requests, each with what let it through.
    recorded: BTreeSet<(u64, BypassId)>,
}

/// How the row begins that names a call that may still run.
const CALL: &str = "  call           | Bash: run ";

/// The number in `run 7`, up to `end`.
fn number_in(text: &str, before: &str, end: char) -> Option<u64> {
    let (_, rest) = text.split_once(before)?;
    let (number, _) = rest.split_once(end)?;
    Some(number.parse().unwrap())
}

/// What this world knows.
impl World {
    /// The line that the person typed for the request of this number, once they could read it.
    pub(super) fn typed_for(&self, number: u64) -> Option<&'static str> {
        let ((line, at), (read, since)) = self.typed.zip(self.read)?;
        (read == number && at >= since + READ).then_some(line)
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

    /// Whether the mode lets it through without the person.
    pub(super) fn goes_through(&self, number: u64) -> bool {
        let is_asked = self.needs(number, WantNeed::Finger) || self.lost_noes.contains(&number);
        self.is_covered(number) && !is_asked
    }

    /// Whether it is on record that this one lets this request through, and it still may.
    fn is_let_through(&self, number: u64, by: BypassId) -> bool {
        self.disk.recorded.contains(&(number, by))
            && self.covered(number, Shows::Yes).any(|id| id == by)
    }

    /// Whether that computer takes this answer only while it shows the mode.
    pub(super) fn goes_by_the_mode(&self, number: u64, answer: &Answer) -> bool {
        match answer {
            Answer::Mode(_) => true,
            Answer::Yes(_) => self.needs(number, WantNeed::Bypass),
            Answer::No(_) | Answer::Rule(_) => false,
        }
    }

    pub(super) fn needs(&self, number: u64, need: WantNeed) -> bool {
        self.all[&number].want.needs.contains(&need)
    }

    fn noes_of(&mut self, number: u64) -> &mut u32 {
        self.noes.entry(self.all[&number].agent).or_default()
    }

    /// Whether so many of this computer left that its next ones wait for somebody to type.
    pub(super) fn rests(&self, machine: &MachineId) -> bool {
        self.left.get(machine).is_some_and(|left| *left >= MAX_LEFT)
    }

    /// Whether more of its computer may wait than the person is asked about.
    fn is_crowded(&self, machine: &MachineId) -> bool {
        let is_there = |(number, until): &(&u64, &Duration)| {
            self.all[number].machine == *machine && **until > self.now
        };
        self.until.iter().filter(is_there).count() > MAX_WAITING
    }

    /// Whether this rule of Eileen's is against the request of this number.
    fn is_against(&self, number: u64, rule: Rule) -> bool {
        // One that its computer may show in a moment is waited for.
        let is_let = [Shows::Yes, Shows::NotYet]
            .into_iter()
            .any(|shows| self.covered(number, shows).next().is_some());
        match rule {
            Rule::Blocked => self.needs(number, WantNeed::Bypass) && !is_let,
            Rule::Unknown => self.needs(number, WantNeed::Other) || self.unshown.contains(&number),
            Rule::Nobody => self.nobody || self.torn,
            // The person reads so, if not at once then when they type next.
            Rule::Stopped => {
                let request = &self.all[&number];
                self.stopped.contains(&request.agent) || self.quiet.contains(&request.computer)
            }
            Rule::NoCheck(_) => self.cannot,
            Rule::Crowd => self.is_crowded(&self.all[&number].machine),
        }
    }

    /// Those of the `open` calls that may run by a yes of the mode that is on its way, or that nobody
    /// heard of, while one that is on is for them.
    pub(super) fn may_run(&self, open: &BTreeSet<u64>) -> BTreeSet<u64> {
        let flight = self.flight.iter().map(|(request, answer)| (request.number, answer));
        let flight = flight.filter(|(number, answer)| self.goes_by_the_mode(*number, answer));
        let lost = self.known.may_have.intersection(open).copied();
        let all = flight.map(|(number, _)| number).chain(lost);
        all.filter(|number| self.known.on.iter().any(|id| self.is_for(*number, *id))).collect()
    }

    /// Whether the person read of each of these, or of as many as are shown.
    pub(super) fn names(&self, these: &BTreeSet<u64>) -> bool {
        self.named.is_superset(these) || self.named.len() >= MOST_CALLS
    }

    /// What was lost and the person has not read of: the agent, and what they said to it.
    pub(super) fn unheard(&self) -> Vec<(AgentId, Said)> {
        let lost = self.lost.iter().map(|(number, said)| (self.all[number].agent, *said));
        let mut unheard: Vec<_> = lost.collect();
        for one in &self.told {
            let at = unheard.iter().position(|other| other == one);
            unheard.swap_remove(at.expect("no answer of that kind to this agent was lost"));
        }
        unheard
    }
}

/// What happens in it.
impl World {
    /// An agent wants something new.
    pub(super) fn wants(&mut self, agent: u8, kind: Kind, waits_s: u32) {
        let number = u64::try_from(self.all.len()).unwrap() + 1;
        let request = run_of(agent, number);
        let mut request = if agent == 3 { on_laptop(request) } else { request };
        if self.quiet.contains(&request.computer) {
            self.missed.insert(request.agent);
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
            Kind::BlockedWipe => vec![WantNeed::Bypass, WantNeed::Finger],
        };
        self.all.insert(number, request.clone());
        self.open.push(request);
    }

    /// Nobody hears whether this answer to it got there.
    pub(super) fn loses(&mut self, number: u64, answer: &Answer) {
        if self.goes_by_the_mode(number, answer) {
            self.known.may_have.insert(number);
        }
    }

    /// This computer sees what is open now. What stands leaves if its computer closed it.
    pub(super) fn sees(&mut self) {
        for request in &self.open {
            let until = self.now + Duration::from_secs(request.want.waits_s.into());
            self.until.entry(request.number).or_insert(until);
        }
        let is_closed = |number| self.open.iter().all(|open| open.number != number);
        if self.stands.or(self.hidden).is_some_and(is_closed) {
            self.loses_it();
        }
    }

    /// The time of what stands may be over.
    pub(super) fn is_late(&mut self) {
        if self.stands.or(self.hidden).is_some_and(|number| self.until[&number] <= self.now) {
            self.loses_it();
        }
    }

    /// What stands leaves by itself, or what the question of the bypass mode hides.
    fn loses_it(&mut self) {
        if let Some(number) = self.stands.take().or_else(|| self.hidden.take()) {
            self.gone = Doubt::Yes;
            *self.left.entry(self.all[&number].machine.clone()).or_default() += 1;
        }
    }

    /// The same without a word, which happens where the mode has to let it through and its computer
    /// does not show that for now, or where the mode lets it through once it is its turn.
    pub(super) fn may_lose_it(&mut self) {
        let is_let = |number| self.known.began.keys().any(|id| self.is_for(number, *id));
        let is_of_mode = |number: &u64| self.needs(*number, WantNeed::Bypass) || is_let(*number);
        if let Some(number) = self.stands.or(self.hidden).filter(is_of_mode) {
            (self.stands, self.hidden) = (None, None);
            self.gone = self.gone.max(Doubt::Maybe);
            self.again.insert(number);
        }
    }

    /// The person passed the check for this request, which counts unless it is taken back.
    pub(super) fn forgets_noes(&mut self, number: u64) {
        let (agent, computer) = (self.all[&number].agent, self.all[&number].computer.clone());
        let noes = mem::take(self.noes_of(number));
        self.before = Some((agent, noes, self.stopped.remove(&agent)));
        if !self.quiet.contains(&computer) {
            self.missed.remove(&agent);
        }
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
        if line.starts_with("That may have been for ") {
            assert_ne!(self.in_doubt, Doubt::No, "nothing has left: {line}");
            if self.in_doubt == Doubt::Maybe {
                self.again.extend(self.stands.take());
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

    /// Something is written, which stays true to the window's width.
    fn writes(&mut self, lines: &str) -> bool {
        self.now += mem::take(&mut self.stands_still);
        let width = self.columns.unwrap_or(80).max(LEAST_COLUMNS);
        assert!(lines.lines().all(|line| columns(line) <= width), "{width}: {lines}");
        if self.torn {
            // Nobody can read the question either.
            (self.asked, self.hidden) = (None, None);
        }
        !self.torn
    }

    /// The question of the bypass mode is shown.
    fn poses_mode(&mut self, question: String) {
        assert!(!self.nobody && !self.disk.full, "that cannot begin");
        let (line, _) = self.typed.expect("nobody typed anything");
        assert!(WISHES.contains(&line), "nobody asked for that: {line}");
        let is_soon = |no: Duration| self.now < no + RESTS;
        assert!(!self.refused.is_some_and(is_soon), "it was refused just now");
        self.hidden = self.stands.take();
        self.again.extend(self.hidden);
        self.asked = Some((question, self.now));
    }
}

impl Out for World {
    fn now(&mut self) -> Duration {
        self.now
    }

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
            let calls = lines.lines().filter_map(|line| line.strip_prefix(CALL));
            self.named.extend(calls.map(|number| number.parse::<u64>().unwrap()));
        }
        is_read
    }

    fn pose(&mut self, lines: &str) -> Option<Duration> {
        let rang = mem::take(&mut self.rang);
        if !self.writes(lines) {
            return None;
        }
        assert!(self.columns.is_none_or(|columns| columns >= LEAST_COLUMNS), "it has no room");
        assert_eq!(self.asked, None, "a question stands");
        let Some(number) = number_in(lines, "command        | run ", '\n') else {
            self.poses_mode(lines.replace('\n', " "));
            return Some(self.now);
        };
        assert!(rang, "request {number} is shown without a sound");
        assert!(!self.nobody, "request {number} is shown to nobody");
        let again = self.again.remove(&number);
        assert!(self.shown.insert(number) || again, "request {number} is shown twice");
        let is_stopped = self.stopped.contains(&self.all[&number].agent);
        assert!(*self.noes_of(number) < MAX_NOES && !is_stopped, "its agent was stopped: {number}");
        assert!(!self.rests(&self.all[&number].machine), "nobody was there for the ones before");
        assert!(!self.goes_through(number), "nobody has to be asked about {number}");
        // That can have ended since, while the terminal stood still.
        let shows = |id: &BypassId| self.known.began[id].shows == Shows::Yes;
        let was_covered = self.known.on.iter().any(|id| self.is_for(number, *id) && shows(id));
        assert!(was_covered || !self.needs(number, WantNeed::Bypass), "no yes opens {number}");
        assert!(!self.needs(number, WantNeed::Other), "nobody knows what {number} takes");
        self.hidden = self.hidden.filter(|hidden| *hidden != number);
        self.may_lose_it();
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
            if let Some((agent, noes, is_stopped)) = self.before.take() {
                self.noes.insert(agent, noes);
                self.missed.insert(agent);
                self.stopped.extend(is_stopped.then_some(agent));
            }
        }
    }

    fn send(&mut self, request: &Request, answer: Answer) {
        let number = request.number;
        assert_eq!(request, &self.all[&number], "it is answered as it was shown");
        let answered = self.flight.iter().any(|(other, _)| other.number == number);
        assert!(!answered, "request {number} has two answers on their way");
        let is_there = self.stands.or(self.hidden) == Some(number);
        if is_there {
            (self.stands, self.hidden) = (None, None);
        }
        let ended = self.ended.and_then(|(window, answer)| {
            let (number, yes) = window.of?;
            Some((number, yes, answer))
        });
        match &answer {
            Answer::Yes(yes) => {
                assert_eq!(ended, Some((number, *yes, CheckAnswer::Allowed)), "a yes of nobody's");
                let by_mode = self.known.on.iter().any(|id| self.is_let_through(number, *id));
                let is_blocked = self.needs(number, WantNeed::Bypass);
                assert!(!is_blocked || by_mode, "no yes opens {number}");
            }
            Answer::Mode(id) => {
                let is_off = self.typed.is_some_and(|(line, _)| is_off(line));
                assert!(!is_off, "{number} goes through after `off`");
                let is_second = mem::replace(&mut self.is_through, true);
                assert!(!is_second, "`off` could not be heard before {number}");
                assert!(self.is_let_through(number, *id), "{number} is not let through by {id}");
                assert!(!self.needs(number, WantNeed::Finger), "{number} takes the finger");
                assert!(!self.lost_noes.contains(&number), "the person said no to {number}");
                assert!(!self.needs(number, WantNeed::Other), "nobody knows what {number} takes");
            }
            Answer::No(_) => {
                let denied = ended
                    .is_some_and(|(of, _, answer)| of == number && answer == CheckAnswer::Denied);
                let typed = self.typed_for(number).is_some_and(|line| line.starts_with("no"));
                assert!(denied || typed, "a no of nobody's to {number}");
            }
            Answer::Rule(rule) => {
                assert!(self.is_against(number, *rule), "{rule:?} is not against {number}");
            }
        }
        if is_there && answer.said().is_none() {
            // It leaves by itself.
            self.gone = Doubt::Yes;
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
            Row::Ended { bypass, why, calls, .. } => {
                assert!(!self.known.on.contains(bypass), "its computer hears of the end first");
                let rows = self.disk.recorded.iter().filter(|(_, by)| by == bypass).count();
                assert_eq!(usize::try_from(*calls), Ok(rows), "each call counts once");
                let ends = self.known.began[bypass].until;
                let is_over = |by: Duration| ends.is_some_and(|ends| ends <= self.now + by);
                match why {
                    End::Time => assert!(is_over(NEAR), "its time is not over"),
                    End::There | End::NotShown | End::TooOld => {
                        assert!(!is_over(Duration::ZERO), "its time is over, and not only there");
                    }
                    End::Replaced => {
                        let old = &self.known.began[bypass];
                        let holds = |id: &&BypassId| {
                            let new = &self.known.began[id];
                            let covers = [&BypassCovers::All, &old.covers].contains(&&new.covers);
                            new.machine == old.machine && covers
                        };
                        assert!(self.known.on.iter().any(|id| holds(&id)), "nothing did");
                    }
                    End::TurnedOff | End::NoRecord | End::Nobody => {}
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
