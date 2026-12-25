//! What the person is asked in the terminal of `eileen mesh serve`: what the agents that they
//! started on their other computers want a permission for (BUILD.md section 2.5, "The system's check
//! of the person"). [`Asks`] has no IO and is told the time; `terminal` does what it says.
//!
//! - **Only the system's check is a yes.** `yes` opens it for the request that stands, and only
//!   [`CheckAnswer::Allowed`] of that check allows. A request that stops standing takes its check
//!   back, and whatever still comes of that one counts for nothing.
//! - **Only what was read is answered.** One request stands at a time, in the order in which this
//!   computer first saw them, since the others' clocks differ. A line typed before it could be read
//!   counts for nothing: a `yes` meant for the one before must not open the next one's check.
//! - **Every request ends.** It is answered, its computer closes it, or its time is over, which
//!   counts here too, since one of a computer that is away stays open. It has one answer on its way
//!   at most. If that does not get there it is asked again, after the others that wait, so that a
//!   computer that is away does not keep the person from the rest.
//! - **What nobody here can allow is a no at once** ([`Rule`]), with the reason for the agent.
//! - **No agent wears the person down.** After three noes in a row its questions stop until the
//!   person types `ask again`.
//!
//! # Prior art
//!
//! Read on 2026-12-24. What each does with text that tries to look like its own is in `visible`.
//!
//! - Codex (openai/codex 1c48bf80c5, `codex-rs/tui/src/bottom_pane/approval_overlay.rs`): one
//!   request stands, and one that is settled elsewhere leaves. Of the others the newest comes next,
//!   and nothing says how many there are.
//! - Happy (slopus/happy ec72c10f, `PermissionFooter.kt`): while an answer is on its way no other
//!   can be given. One that fails stays open without a word.
//! - Paseo (getpaseo/paseo bc15df2, `packages/cli/src/commands/permit`): `permit allow <agent>`
//!   allows all that is open at that moment, also what nobody has seen.
//! - sudo (3d19f16a6b, `lib/util/term.c`) throws away what was typed before its question. polkit's
//!   agent for a terminal (d19a62d5f9, `polkitagenttextlistener.c`) refuses a second question while
//!   one is open.
//! - Taken: one at a time, one answer on its way, and nothing that was typed early. Better here: the
//!   oldest comes first and the rest are counted, an answer that fails says so, a yes is for one
//!   request that was read, and an agent that heard three noes is not asked about any more.

pub(super) mod terminal;
mod visible;
mod words;

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::mem;
use std::time::Duration;

use eileen_contracts::ids::AgentId;
use eileen_contracts::mesh::{Want, WantCovers, WantNeed};
use eileen_mesh::agents::{ENDED, MAX_LABEL_BYTES, NO_AGENT, NOT_OPEN, NOT_SHOWN, NOT_YOURS};
use eileen_mesh::backend::MeshError;
use eileen_mesh::node::MachineId;
use eileen_mesh::serve::Request;
use eileen_platform::{CheckAnswer, CheckBy, CheckWords};

pub(super) use self::visible::name;
use self::words::{ANSWERS, behind, own, request, sentence, unasked, who, why};
use crate::wiring::person::Unasked;

/// How long a request has to be there before a typed line is an answer to it.
const READ: Duration = Duration::from_secs(1);
/// After so many noes in a row an agent's questions stop.
const MAX_NOES: u32 = 3;
/// The most agents whose noes are counted. The one that heard its last the longest ago goes first.
const MAX_COUNTED: usize = 512;
/// How long a no of Eileen's own that did not get there waits before it is sent again.
const AGAIN: Duration = Duration::from_secs(30);
/// The other computer counts from a little earlier, so what it closes so short before the end here
/// has run out there.
const NEAR: Duration = Duration::from_secs(5);

/// An agent, and which one of its requests.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Key {
    agent: AgentKey,
    number: u64,
}

type AgentKey = (MachineId, AgentId);

impl Key {
    fn of(request: &Request) -> Self {
        Self { agent: (request.machine.clone(), request.agent), number: request.number }
    }
}

/// An answer, and whose it is.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Answer {
    /// The person passed the system's check for this very request.
    Yes,
    /// The person's no, with what they say to the agent.
    No(Option<String>),
    /// Eileen's own no, with the reason for the agent.
    Rule(&'static str),
}

/// Does what [`Asks`] says.
trait Out {
    /// Shows some lines, and says when they could be read, or `None` when nobody can read them.
    fn show(&mut self, lines: &str) -> Option<Duration>;
    /// Rings the terminal's bell.
    fn ring(&mut self);
    /// Opens the system's check. None is open, and [`Asks::checked`] hears how it ended.
    fn check(&mut self, words: CheckWords, by: CheckBy);
    /// Takes that check back. It ends as any other does, once its window has gone.
    fn take_back(&mut self);
    /// Sends an answer. [`Asks::settled`] hears how that went.
    fn send(&mut self, request: &Request, answer: Answer);
}

/// Why Eileen says no by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Rule {
    /// This Eileen is too old to show all of it.
    Unknown,
    /// Eileen blocks it.
    // FIXME(BUILD.md 2.20): the bypass mode lets it through.
    Blocked,
    /// The agent heard one no after another.
    Stopped,
    /// Nobody can type here any more.
    Nobody,
}

impl Rule {
    /// The one for whatever wants this, whoever could be asked. A request that names no need is one
    /// that no yes opens.
    fn of(want: &Want) -> Option<Self> {
        let unknown = want.needs.is_empty() || want.needs.contains(&WantNeed::Other);
        if unknown || want.covers == WantCovers::Other {
            Some(Self::Unknown)
        } else {
            want.needs.contains(&WantNeed::Bypass).then_some(Self::Blocked)
        }
    }

    const fn for_the_agent(self) -> &'static str {
        match self {
            Self::Unknown => {
                "The person's Eileen is older than yours and cannot show them all of this, so \
                 they were not asked."
            }
            Self::Blocked => "Eileen blocks this, and nobody there can allow it.",
            Self::Stopped => {
                "Your last three requests heard no or no answer, so the person is not asked any \
                 more. Go on without this, and say in your result what you could not do."
            }
            Self::Nobody => "Nobody is at the terminal there who could be asked.",
        }
    }
}

/// How far a request is.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Stage {
    /// Its turn has not come.
    Waits,
    /// The person can answer it.
    Stands {
        /// Since when they can read it.
        since: Duration,
        /// How many more they were told wait.
        behind: usize,
    },
    /// Its answer is on its way.
    Sent(Answer),
    /// Eileen's own no did not get there, and goes again then.
    Held(Duration),
}

#[derive(Debug)]
struct Ask {
    key: Key,
    request: Request,
    /// The rule it falls under, whatever else happens.
    rule: Option<Rule>,
    /// When its time is over.
    until: Duration,
    stage: Stage,
    /// Whether its computer closed it while its answer was on its way.
    closed: bool,
}

impl Ask {
    fn who(&self) -> String {
        who(&self.request)
    }

    const fn stands(&self) -> bool {
        matches!(self.stage, Stage::Stands { .. })
    }

    /// Whether the person's answer is on its way.
    const fn is_answered(&self) -> bool {
        matches!(self.stage, Stage::Sent(Answer::Yes | Answer::No(_)))
    }
}

/// The system's check that is open.
#[derive(Debug)]
struct Check {
    key: Key,
    /// Whether it was taken back, and only its window has to go.
    back: bool,
}

/// What an agent heard since its last yes.
#[derive(Debug)]
struct Noes {
    count: u32,
    /// How often the person was told that Eileen answered by itself.
    told: u32,
    last: Duration,
    /// What the person calls it.
    label: String,
    who: String,
}

impl Noes {
    const fn stop(&self) -> bool {
        self.count >= MAX_NOES
    }
}

/// What agents elsewhere want, and how far each of it is.
#[derive(Debug, Default)]
struct Asks {
    /// In the order in which the person is asked.
    open: VecDeque<Ask>,
    /// What is over here and not yet at its computer.
    over: BTreeSet<Key>,
    check: Option<Check>,
    noes: BTreeMap<AgentKey, Noes>,
    /// Whether nobody can be asked any more.
    nobody: bool,
}

impl Asks {
    /// Takes in all that is `open` now. What is not among it any more was closed by its computer.
    fn look(&mut self, open: Vec<Request>, now: Duration, out: &mut impl Out) {
        let keys: BTreeSet<Key> = open.iter().map(Key::of).collect();
        self.over.retain(|key| keys.contains(key));
        for mut ask in mem::take(&mut self.open) {
            ask.closed = !keys.contains(&ask.key);
            if ask.closed && !matches!(ask.stage, Stage::Sent(_)) {
                self.closes(ask, now, out);
            } else {
                self.open.push_back(ask);
            }
        }
        let known: BTreeSet<Key> = self.open.iter().map(|ask| ask.key.clone()).collect();
        for request in open {
            let key = Key::of(&request);
            if known.contains(&key) || self.over.contains(&key) {
                continue;
            }
            let rule = Rule::of(&request.want);
            if let Some(rule) = rule {
                self.tells_of(rule, &request, now, out);
            }
            let until = now + Duration::from_secs(request.want.waits_s.into());
            let stage = Stage::Waits;
            self.open.push_back(Ask { key, request, rule, until, stage, closed: false });
        }
        self.says_no(out);
        if self.open.iter().skip(known.len()).any(|ask| ask.stage == Stage::Waits) {
            out.ring();
        }
        self.goes_on(now, out);
    }

    /// The person typed `line`, which they had done `at` that time.
    fn typed(&mut self, line: &str, at: Duration, now: Duration, out: &mut impl Out) {
        let stands = self.open.iter().find_map(|ask| match ask.stage {
            Stage::Stands { since, .. } => Some((ask.key.clone(), since)),
            Stage::Waits | Stage::Sent(_) | Stage::Held(_) => None,
        });
        let says = match (Reply::of(line), stands) {
            (_, Some((_, since))) if at < since + READ => Some(EARLY.to_owned()),
            (Reply::AskAgain(name), _) => Some(self.lets_ask_again(name)),
            (Reply::Yes, Some((key, _))) => self.opens_check(key, out),
            (Reply::No(words), Some((key, _))) => {
                let kept = words.get(..words.floor_char_boundary(MAX_LABEL_BYTES));
                let kept = kept.filter(|kept| !kept.is_empty()).map(str::to_owned);
                self.sends(&key, Answer::No(kept), out);
                (words.len() > MAX_LABEL_BYTES).then(|| CUT.to_owned())
            }
            (Reply::Other, Some(_)) => Some(ANSWERS.to_owned()),
            (Reply::Yes | Reply::No(_) | Reply::Other, None) => {
                let sent = self.open.iter().find(|ask| ask.is_answered());
                let sent = sent.map(|ask| format!("Your answer is on its way to {}.", ask.who()));
                Some(sent.unwrap_or_else(|| "Nothing waits for your answer.".to_owned()))
            }
        };
        if let Some(line) = says {
            self.say(&line, out);
        }
        self.goes_on(now, out);
    }

    /// The system's check has `ended`, and its window has gone.
    fn checked(&mut self, ended: Result<CheckAnswer, Unasked>, now: Duration, out: &mut impl Out) {
        let Some(Check { key, back: false }) = self.check.take() else { return };
        let why = match ended {
            Ok(CheckAnswer::Allowed) => {
                self.noes.remove(&key.agent);
                self.sends(&key, Answer::Yes, out);
                None
            }
            Ok(CheckAnswer::Denied) => {
                self.sends(&key, Answer::No(None), out);
                None
            }
            Ok(CheckAnswer::NotRecognized) => {
                Some("This computer did not take that for you.".to_owned())
            }
            Ok(CheckAnswer::Closed) => Some("The window closed without an answer.".to_owned()),
            Ok(CheckAnswer::Busy) => {
                Some("This computer asks you something else right now.".to_owned())
            }
            Err(why) => Some(unasked(&why)),
        };
        let ask = self.open.iter().find(|ask| ask.key == key);
        if let (Some(why), Some(ask)) = (why, ask) {
            let line = still_waits(&why, ask);
            self.say(&line, out);
        }
        self.goes_on(now, out);
    }

    /// The answer to the request of `key` got there, or did not.
    fn settled(
        &mut self,
        key: &Key,
        went: Result<(), MeshError>,
        now: Duration,
        out: &mut impl Out,
    ) {
        let sent = |ask: &Ask| ask.key == *key && matches!(ask.stage, Stage::Sent(_));
        let Some(at) = self.open.iter().position(sent) else { return };
        let Some(mut ask) = self.open.remove(at) else { return };
        let Stage::Sent(answer) = mem::replace(&mut ask.stage, Stage::Waits) else { return };
        let (who, is_late) = (ask.who(), ask.closed || ask.until <= now);
        let said = if answer == Answer::Yes { "yes" } else { "no" };
        match (answer, went) {
            (Answer::Yes, Err(MeshError::Refused(why))) if why.code == NOT_SHOWN => {
                let line = format!(
                    "Your yes does not count: {who} runs on a newer Eileen, and this one cannot \
                     show you all of what it wants. So it is told no. Update Eileen here."
                );
                self.say(&line, out);
                ask.rule = Some(Rule::Unknown);
                self.open.insert(at, ask);
            }
            (Answer::Rule(_), Err(error)) if !is_late && !is_over(&error) => {
                ask.stage = Stage::Held(now + AGAIN);
                self.open.insert(at, ask);
            }
            (_, Err(error)) if !is_late && !is_over(&error) => {
                let others = self.open.iter().any(|ask| ask.stage == Stage::Waits);
                let next = if others {
                    "You are asked again after the others."
                } else {
                    "Type your answer again."
                };
                let why = why(&error);
                let line = format!(
                    "Your {said} did not get through to {who}, which still waits. {next}\n{why}"
                );
                let since = self.say(&line, out);
                if let (Some(since), false) = (since, others) {
                    ask.stage = Stage::Stands { since, behind: 0 };
                }
                self.open.push_back(ask);
            }
            (answer, went) => {
                self.over.insert(ask.key);
                let line = match (&answer, went) {
                    (Answer::Rule(_), _) => None,
                    (_, Ok(())) => Some(format!("{who} was told {said}.")),
                    (_, Err(_)) => {
                        Some(format!("Your {said} came too late: {who} no longer waits for it."))
                    }
                };
                if let Some(line) = line {
                    self.say(&line, out);
                }
                if matches!(answer, Answer::No(_)) {
                    self.counts_no(&ask.request, now, out);
                }
            }
        }
        self.goes_on(now, out);
    }

    /// When to call [`Self::tick`] at the latest.
    fn due(&self) -> Option<Duration> {
        let due = |ask: &Ask| match ask.stage {
            Stage::Waits | Stage::Stands { .. } => Some(ask.until),
            Stage::Held(again) => Some(again.min(ask.until)),
            // How it went is heard in any case.
            Stage::Sent(_) => None,
        };
        self.open.iter().filter_map(due).min()
    }

    /// Does what is due.
    fn tick(&mut self, now: Duration, out: &mut impl Out) {
        for mut ask in mem::take(&mut self.open) {
            if ask.until <= now && !matches!(ask.stage, Stage::Sent(_)) {
                self.runs_out(ask, now, out);
                continue;
            }
            if matches!(ask.stage, Stage::Held(again) if again <= now) {
                ask.stage = Stage::Waits;
            }
            self.open.push_back(ask);
        }
        self.goes_on(now, out);
    }

    /// Nobody can type any more.
    fn leave(&mut self, now: Duration, out: &mut impl Out) {
        self.nobody = true;
        self.say(LEFT, out);
        self.goes_on(now, out);
    }

    /// Takes the open check back, as the end of the program does.
    fn take_back(&mut self, out: &mut impl Out) {
        if let Some(check) = self.check.as_mut().filter(|check| !check.back) {
            check.back = true;
            out.take_back();
        }
    }

    /// Shows the next request once none stands, and says how many wait behind one that does.
    fn goes_on(&mut self, now: Duration, out: &mut impl Out) {
        self.says_no(out);
        let waiting = self.open.iter().filter(|ask| ask.stage == Stage::Waits).count();
        let stands = self.open.iter_mut().find_map(|ask| match &mut ask.stage {
            Stage::Stands { behind, .. } => Some((behind, &ask.request)),
            Stage::Waits | Stage::Sent(_) | Stage::Held(_) => None,
        });
        if let Some((told, request)) = stands {
            if waiting > *told {
                *told = waiting;
                let line = behind(&who(request), waiting);
                self.say(&line, out);
            }
        } else if !self.open.iter().any(Ask::is_answered) {
            self.shows_next(waiting, now, out);
        }
        // That may have shown that nobody is there.
        self.says_no(out);
    }

    /// Shows the first of the requests that are `waiting`.
    fn shows_next(&mut self, waiting: usize, now: Duration, out: &mut impl Out) {
        let next = self.open.iter().position(|ask| ask.stage == Stage::Waits);
        let Some(at) = next else { return };
        let behind = waiting.saturating_sub(1);
        let lines = self.open.get(at);
        let lines = lines.map(|ask| request(&ask.request, ask.until.saturating_sub(now), behind));
        let since = lines.and_then(|lines| self.say(&lines, out));
        if let (Some(since), Some(ask)) = (since, self.open.get_mut(at)) {
            ask.stage = Stage::Stands { since, behind };
        }
    }

    /// Says no to whatever falls under a rule.
    fn says_no(&mut self, out: &mut impl Out) {
        if self.nobody {
            self.take_back(out);
        }
        for ask in &mut self.open {
            if self.nobody && ask.stands() {
                ask.stage = Stage::Waits;
            }
            if ask.stage != Stage::Waits {
                continue;
            }
            let stopped = self.noes.get(&ask.key.agent).is_some_and(Noes::stop);
            let rule = ask.rule.or_else(|| self.nobody.then_some(Rule::Nobody));
            if let Some(rule) = rule.or_else(|| stopped.then_some(Rule::Stopped)) {
                let answer = Answer::Rule(rule.for_the_agent());
                out.send(&ask.request, answer.clone());
                ask.stage = Stage::Sent(answer);
            }
        }
    }

    /// Sends the person's answer to the request that stands.
    fn sends(&mut self, key: &Key, answer: Answer, out: &mut impl Out) {
        self.take_back(out);
        if let Some(ask) = self.open.iter_mut().find(|ask| ask.key == *key && ask.stands()) {
            out.send(&ask.request, answer.clone());
            ask.stage = Stage::Sent(answer);
        }
    }

    /// Opens the system's check for the request that stands, and gives the line about it.
    fn opens_check(&mut self, key: Key, out: &mut impl Out) -> Option<String> {
        if let Some(check) = &self.check {
            return Some(if check.back { CLOSES } else { IS_OPEN }.to_owned());
        }
        let ask = self.open.iter().find(|ask| ask.key == key)?;
        let words = match sentence(&ask.request) {
            Ok(words) => words,
            Err(error) => return Some(still_waits(&unasked(&Unasked::System(error)), ask)),
        };
        let finger = ask.request.want.needs.contains(&WantNeed::Finger);
        out.check(words, if finger { CheckBy::Finger } else { CheckBy::Person });
        self.check = Some(Check { key, back: false });
        Some(OPENS.to_owned())
    }

    /// The computer of `ask` closed it, or its agent ended.
    fn closes(&mut self, ask: Ask, now: Duration, out: &mut impl Out) {
        if ask.until <= now + NEAR {
            self.runs_out(ask, now, out);
        } else if ask.stands() {
            self.take_back(out);
            self.say(&format!("{} no longer waits for your answer.", ask.who()), out);
        }
    }

    /// The time of `ask` is over.
    fn runs_out(&mut self, ask: Ask, now: Duration, out: &mut impl Out) {
        let who = ask.who();
        let line = match ask.stage {
            Stage::Stands { .. } => {
                self.take_back(out);
                Some(format!("You did not answer {who} in time, which is a no."))
            }
            Stage::Waits => Some(format!("A request of {who} ran out before its turn came.")),
            // Nobody was asked.
            Stage::Sent(_) | Stage::Held(_) => None,
        };
        self.over.insert(ask.key);
        if let Some(line) = line {
            self.say(&line, out);
            self.counts_no(&ask.request, now, out);
        }
    }

    /// Counts a no that the agent of `request` heard. After a few in a row its questions stop.
    fn counts_no(&mut self, request: &Request, now: Duration, out: &mut impl Out) {
        let noes = self.noes_of(request, now);
        noes.count = noes.count.saturating_add(1);
        if noes.count == MAX_NOES {
            let line = format!(
                "That was the third no in a row for {}, so from now on it is told no without \
                 asking you. Type `ask again` to be asked.",
                noes.who
            );
            self.say(&line, out);
        }
    }

    /// Tells the person that Eileen says no by itself. An agent that never stops wanting the same
    /// must not push what stands off the screen, so this is told of only a few times.
    fn tells_of(&mut self, rule: Rule, request: &Request, now: Duration, out: &mut impl Out) {
        let noes = self.noes_of(request, now);
        noes.told = noes.told.saturating_add(1);
        if noes.told <= MAX_NOES {
            let why = if rule == Rule::Blocked {
                "that Eileen blocks, so it is told no."
            } else {
                "that this Eileen cannot show you, so it is told no. Update Eileen here."
            };
            let line = format!("{} wants something {why}", noes.who);
            self.say(&line, out);
        }
    }

    fn noes_of(&mut self, request: &Request, now: Duration) -> &mut Noes {
        let agent = Key::of(request).agent;
        if self.noes.len() >= MAX_COUNTED && !self.noes.contains_key(&agent) {
            let oldest = self.noes.iter().min_by_key(|(_, noes)| noes.last);
            if let Some(oldest) = oldest.map(|(agent, _)| agent.clone()) {
                self.noes.remove(&oldest);
            }
        }
        let noes = self.noes.entry(agent).or_insert_with(|| {
            let label = request.label.get();
            let label = if label.is_empty() { &request.computer } else { label };
            Noes { count: 0, told: 0, last: now, label: label.clone(), who: who(request) }
        });
        noes.last = now;
        noes
    }

    /// Lets the agent of this name ask again, or the only one that was stopped, and says so.
    fn lets_ask_again(&mut self, called: &str) -> String {
        let stopped: Vec<_> = self.noes.iter().filter(|(_, noes)| noes.stop()).collect();
        let is_called = |label: &str| called.is_empty() || label == called || name(label) == called;
        let meant = stopped.iter().filter(|(_, noes)| is_called(&noes.label));
        let meant: Vec<_> =
            meant.map(|(agent, noes)| ((*agent).clone(), noes.who.clone())).collect();
        if stopped.is_empty() {
            return "You are asked about every agent already.".to_owned();
        }
        if meant.is_empty() || (called.is_empty() && meant.len() > 1) {
            let names: Vec<_> = stopped.iter().map(|(_, noes)| name(&noes.label)).collect();
            return format!("Type `ask again` and one of these names: {}.", names.join(", "));
        }
        for (agent, _) in &meant {
            self.noes.remove(agent);
        }
        let who: Vec<_> = meant.into_iter().map(|(_, who)| who).collect();
        format!("You are asked again about {}.", who.join(" and "))
    }

    /// Shows some lines, and says when they could be read. Once that fails nobody can be asked.
    fn say(&mut self, lines: &str, out: &mut impl Out) -> Option<Duration> {
        let since = out.show(&own(lines));
        self.nobody |= since.is_none();
        since
    }
}

const EARLY: &str = "That was typed before the request above could be read, so it does not count. \
                     Type it again.";
const CUT: &str = "Your words are longer than an agent takes, so it hears the first of them.";
const OPENS: &str = "This computer now asks whether it is you. Until you answer it, you can still \
                     type `no` here.";
const IS_OPEN: &str = "This computer asks you already. Answer it, or type `no` here.";
const CLOSES: &str = "The last question of this computer is still closing. Type `yes` again in a \
                      moment.";
const LEFT: &str = "Nobody can type here any more, so each agent that needs your yes is told no. \
                    Start `eileen mesh serve` again to be asked.";

/// The system's check of the person came to nothing, for this reason.
fn still_waits(why: &str, ask: &Ask) -> String {
    format!("{why} {} still waits: type `yes` to try again, or `no`.", ask.who())
}

/// Whether nothing waits for the answer any more that failed so.
fn is_over(error: &MeshError) -> bool {
    match error {
        MeshError::NoMachine => true,
        MeshError::Refused(refusal) => {
            [ENDED, NO_AGENT, NOT_OPEN, NOT_YOURS].contains(&refusal.code.as_str())
        }
        MeshError::Away(_) | MeshError::NoAnswer | MeshError::Restarted | MeshError::Unreadable => {
            false
        }
    }
}

/// What a line that the person typed says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reply<'a> {
    Yes,
    /// With what they say to the agent, or nothing.
    No(&'a str),
    /// With the name of an agent, or nothing.
    AskAgain(&'a str),
    Other,
}

impl<'a> Reply<'a> {
    fn of(line: &'a str) -> Self {
        let (first, rest) = first_word(line);
        let is = |word| first.trim_end_matches([',', '.']).eq_ignore_ascii_case(word);
        if is("no") || is("n") {
            return Self::No(rest);
        }
        if (is("yes") || is("y")) && rest.is_empty() {
            return Self::Yes;
        }
        let (second, name) = first_word(rest);
        if is("ask") && second.eq_ignore_ascii_case("again") {
            return Self::AskAgain(name);
        }
        Self::Other
    }
}

/// The first word of `text`, and what comes after it.
fn first_word(text: &str) -> (&str, &str) {
    let text = text.trim();
    let (first, rest) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
    (first, rest.trim_start())
}
