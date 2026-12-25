//! What the person is asked in the terminal of `eileen mesh serve`: what the agents that they
//! started on their other computers want a permission for (BUILD.md section 2.5, "The system's check
//! of the person"). [`Asks`] has no IO and is told the time; `terminal` does what it says.
//!
//! - **Only the system's check is a yes.** `yes` opens it for the request that stands, and only
//!   [`CheckAnswer::Allowed`] of that check allows. A request that stops standing takes its check
//!   back, and whatever still comes of that one counts for nothing.
//! - **A yes is for one call.** `always` is for the same call again too, until the agent ends. It is
//!   offered only where the request says that it can be given, the system's window says so as well,
//!   and what takes the finger takes it each time.
//! - **Only what was read is answered.** One request stands at a time, in the order in which this
//!   computer first saw them, since the others' clocks differ. A line typed before it could be read
//!   counts for nothing, nor does one that was only begun by then: a `yes` meant for the one before
//!   must not open the next one's check. In a window too narrow for its rows no request stands.
//! - **Every request ends.** It is answered, its computer closes it, or its time is over, which
//!   counts here too, since one of a computer that is away stays open. It has one answer on its way
//!   at most. If that does not get there the whole of it is shown again, after the others that wait.
//!   Those wait for an answer on its way for a few seconds only, so that a computer that does not
//!   answer does not keep the person from the rest.
//! - **What nobody knows is not told as known.** An answer whose computer said nothing may have got
//!   there. Then the person hears that, also at the end of the request, and no yes of that kind
//!   counts as a no.
//! - **What nobody here can allow is a no at once** ([`Rule`]), with the reason for the agent.
//! - **No agent wears the person down.** After three noes in a row its questions stop until the
//!   person types `ask again`.
//!
//! `tests::drawn` holds this against whatever happens, in any order. `words` shows that nothing an
//! agent wrote passes for a line of Eileen's
//! (`nothing_an_agent_wrote_passes_for_a_line_of_eileens`).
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

mod answer;
pub(super) mod terminal;
mod visible;
mod words;

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::mem;
use std::time::Duration;

use eileen_contracts::ids::AgentId;
use eileen_contracts::mesh::WantNeed;
use eileen_mesh::agents::{MAX_LABEL_BYTES, NOT_SHOWN};
use eileen_mesh::backend::MeshError;
use eileen_mesh::node::MachineId;
use eileen_mesh::serve::Request;
use eileen_platform::{CheckAnswer, CheckBy, CheckWords};

use self::answer::{Answer, Rule, Said, Yes, is_over, may_have_got_there};
pub(super) use self::visible::name;
use self::words::{
    LEAST_COLUMNS, MOST_COLUMNS, Reply, answers, behind, own, request, sentence, unasked, who, why,
};
use crate::wiring::person::Unasked;

/// How long a request has to be there before a typed line is an answer to it.
const READ: Duration = Duration::from_secs(1);
/// After so many noes in a row an agent's questions stop.
const MAX_NOES: u32 = 3;
/// The most agents whose noes are counted. The one that heard its last the longest ago goes first.
const MAX_COUNTED: usize = 512;
/// How long a no of Eileen's own that did not get there waits before it is sent again.
const AGAIN: Duration = Duration::from_secs(30);
/// How long the next request waits to hear how the person's last answer went.
const PATIENCE: Duration = Duration::from_secs(3);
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

/// Does what [`Asks`] says.
trait Out {
    /// How many columns the terminal has, if it says so.
    fn columns(&self) -> Option<usize>;
    /// Shows some lines, and says whether anybody can read them.
    fn show(&mut self, lines: &str) -> bool;
    /// Shows what the person is to answer, and says since when they can read it, or `None` when
    /// nobody can. A line that was only begun by then is thrown away.
    fn pose(&mut self, lines: &str) -> Option<Duration>;
    /// Rings the terminal's bell.
    fn ring(&mut self);
    /// Opens the system's check. None is open, and [`Asks::checked`] hears how it ended.
    fn check(&mut self, words: CheckWords, by: CheckBy);
    /// Takes that check back. It ends as any other does, once its window has gone.
    fn take_back(&mut self);
    /// Sends an answer. [`Asks::settled`] hears how that went.
    fn send(&mut self, request: &Request, answer: Answer);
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
    /// Its answer is on its way, and the next request waits until then to hear how that went.
    Sent(Answer, Option<Duration>),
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
    /// What the person said that may have got there, though nobody heard so.
    unsure: Option<Said>,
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
        matches!(self.stage, Stage::Sent(Answer::Yes(_) | Answer::No(_), _))
    }
}

/// The system's check that is open.
#[derive(Debug)]
struct Check {
    key: Key,
    /// What its window says that a yes is for.
    yes: Yes,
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
    /// Whether the person was told that the window is too narrow for the next request.
    narrow: bool,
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
            if ask.closed && !matches!(ask.stage, Stage::Sent(..)) {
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
            let (stage, closed, unsure) = (Stage::Waits, false, None);
            self.open.push_back(Ask { key, request, rule, until, stage, closed, unsure });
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
            Stage::Stands { since, .. } => {
                Some((ask.key.clone(), since, Yes::most(&ask.request.want)))
            }
            Stage::Waits | Stage::Sent(..) | Stage::Held(_) => None,
        });
        let says = match (Reply::of(line), stands) {
            (_, Some((_, since, _))) if at < since + READ => Some(EARLY.to_owned()),
            (Reply::AskAgain(name), _) => Some(self.lets_ask_again(name)),
            (Reply::Yes(yes), Some((key, _, most))) if yes <= most => {
                self.opens_check(key, yes, out)
            }
            (Reply::No(words), Some((key, _, _))) => {
                let kept = words.get(..words.floor_char_boundary(MAX_LABEL_BYTES));
                let kept = kept.filter(|kept| !kept.is_empty()).map(str::to_owned);
                self.sends(&key, Answer::No(kept), now, out);
                (words.len() > MAX_LABEL_BYTES).then(|| CUT.to_owned())
            }
            (Reply::YesAndMore, Some((key, _, _))) => {
                self.shows_again(&key);
                Some(NO_WORDS.to_owned())
            }
            (Reply::Yes(_) | Reply::Other, Some((_, _, most))) => Some(answers(most).to_owned()),
            (Reply::Yes(_) | Reply::YesAndMore | Reply::No(_) | Reply::Other, None) => {
                self.answers_nothing()
            }
        };
        if let Some(line) = says {
            self.say(&line, out);
        }
        self.goes_on(now, out);
    }

    /// Has the request that stands shown again, unless the system's window has the question now.
    fn shows_again(&mut self, key: &Key) {
        if self.check.as_ref().is_some_and(|check| !check.back) {
            return;
        }
        let at = self.open.iter().position(|ask| ask.key == *key);
        if let Some(mut ask) = at.and_then(|at| self.open.remove(at)) {
            ask.stage = Stage::Waits;
            self.open.push_front(ask);
        }
    }

    /// What the person reads who types while no request stands.
    fn answers_nothing(&mut self) -> Option<String> {
        if let Some(sent) = self.open.iter().find(|ask| ask.is_answered()) {
            return Some(format!("Your answer is on its way to {}.", sent.who()));
        }
        // One that waits for a wider window is shown now, or they are told of that window again.
        let waits = self.open.iter().any(|ask| ask.stage == Stage::Waits);
        let is_narrow = mem::take(&mut self.narrow) && waits;
        (!is_narrow).then(|| "Nothing waits for your answer.".to_owned())
    }

    /// The system's check has `ended`, and its window has gone.
    fn checked(&mut self, ended: Result<CheckAnswer, Unasked>, now: Duration, out: &mut impl Out) {
        let Some(Check { key, yes, back: false }) = self.check.take() else { return };
        let why = match ended {
            Ok(CheckAnswer::Allowed) => {
                self.noes.remove(&key.agent);
                self.sends(&key, Answer::Yes(yes), now, out);
                None
            }
            Ok(CheckAnswer::Denied) => {
                self.sends(&key, Answer::No(None), now, out);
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
            let line = still_waits(&why, ask, yes);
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
        let sent = |ask: &Ask| ask.key == *key && matches!(ask.stage, Stage::Sent(..));
        let Some(at) = self.open.iter().position(sent) else { return };
        let Some(mut ask) = self.open.remove(at) else { return };
        let Stage::Sent(answer, _) = mem::replace(&mut ask.stage, Stage::Waits) else { return };
        let said = match answer {
            Answer::Yes(yes) => Some(Said::Yes(yes)),
            Answer::No(_) => Some(Said::No),
            Answer::Rule(_) => None,
        };
        let is_late = ask.closed || ask.until <= now;
        match (said, went) {
            (_, Ok(())) => {
                self.over.insert(ask.key.clone());
                if let Some(said) = said {
                    self.say(&format!("{} was told {said}.", ask.who()), out);
                }
                if said == Some(Said::No) {
                    self.counts_no(&ask.request, now, out);
                }
            }
            (Some(Said::Yes(_)), Err(MeshError::Refused(why))) if why.code == NOT_SHOWN => {
                let line = format!(
                    "Your yes does not count: {} runs on a newer Eileen, and this one cannot show \
                     you all of what it wants. So it is told no. Update Eileen here.",
                    ask.who()
                );
                self.say(&line, out);
                ask.rule = Some(Rule::Unknown);
                self.open.insert(at, ask);
            }
            (_, Err(error)) => {
                if may_have_got_there(&error) {
                    ask.unsure = ask.unsure.max(said);
                }
                if is_late || is_over(&error) {
                    let who = ask.who();
                    let late =
                        |said| format!("Your {said} came too late: {who} no longer waits for it.");
                    self.over.insert(ask.key.clone());
                    self.ends(&ask, said.map(late), said == Some(Said::No), now, out);
                } else if let Some(said) = said {
                    self.asks_again(ask, said, &error, out);
                } else {
                    ask.stage = Stage::Held(now + AGAIN);
                    self.open.insert(at, ask);
                }
            }
        }
        self.goes_on(now, out);
    }

    /// Puts `ask` behind the others that wait, since what the person `said` did not get there.
    fn asks_again(&mut self, ask: Ask, said: Said, error: &MeshError, out: &mut impl Out) {
        let who = ask.who();
        let failed = if may_have_got_there(error) {
            format!("Your {said} may not have got through to {who}.")
        } else {
            format!("Your {said} did not get through to {who}, which still waits.")
        };
        let is_open = |ask: &Ask| ask.stage == Stage::Waits || ask.stands();
        let behind = if self.open.iter().any(is_open) { " after the others" } else { "" };
        self.say(&format!("{failed} You are asked again{behind}."), out);
        let why = why(error, width(out));
        self.nobody |= !out.show(&why);
        self.open.push_back(ask);
    }

    /// When to call [`Self::tick`] at the latest.
    fn due(&self) -> Option<Duration> {
        let due = |ask: &Ask| match ask.stage {
            Stage::Waits | Stage::Stands { .. } => Some(ask.until),
            Stage::Held(again) => Some(again.min(ask.until)),
            // How it went is heard in any case.
            Stage::Sent(_, next) => next,
        };
        self.open.iter().filter_map(due).min()
    }

    /// Does what is due.
    fn tick(&mut self, now: Duration, out: &mut impl Out) {
        for mut ask in mem::take(&mut self.open) {
            match &mut ask.stage {
                Stage::Sent(_, next) => *next = next.filter(|next| *next > now),
                _ if ask.until <= now => {
                    self.runs_out(ask, now, out);
                    continue;
                }
                Stage::Held(again) if *again <= now => ask.stage = Stage::Waits,
                Stage::Held(_) | Stage::Waits | Stage::Stands { .. } => {}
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
            Stage::Waits | Stage::Sent(..) | Stage::Held(_) => None,
        });
        if let Some((told, request)) = stands {
            if waiting > *told {
                *told = waiting;
                let line = behind(&who(request), waiting);
                self.say(&line, out);
            }
        } else if !self.open.iter().any(|ask| matches!(ask.stage, Stage::Sent(_, Some(_)))) {
            self.shows_next(waiting, now, out);
        }
        // That may have shown that nobody is there.
        self.says_no(out);
    }

    /// Shows the first of the requests that are `waiting`, where the window has room for its rows.
    fn shows_next(&mut self, waiting: usize, now: Duration, out: &mut impl Out) {
        let next = self.open.iter_mut().find(|ask| ask.stage == Stage::Waits);
        let Some(ask) = next else { return };
        if out.columns().is_some_and(|columns| columns < LEAST_COLUMNS) {
            // Once, since whatever happens comes by here.
            if !mem::replace(&mut self.narrow, true) {
                self.say(TOO_NARROW, out);
            }
            return;
        }
        self.narrow = false;
        let (left, behind) = (ask.until.saturating_sub(now), waiting.saturating_sub(1));
        if let Some(since) = out.pose(&request(&ask.request, left, behind, width(out))) {
            ask.stage = Stage::Stands { since, behind };
        } else {
            self.nobody = true;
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
                ask.stage = Stage::Sent(answer, None);
            }
        }
    }

    /// Sends the person's answer to the request that stands.
    fn sends(&mut self, key: &Key, answer: Answer, now: Duration, out: &mut impl Out) {
        self.take_back(out);
        if let Some(ask) = self.open.iter_mut().find(|ask| ask.key == *key && ask.stands()) {
            out.send(&ask.request, answer.clone());
            ask.stage = Stage::Sent(answer, Some(now + PATIENCE));
        }
    }

    /// Opens the system's check for the request that stands, and gives the line about it.
    fn opens_check(&mut self, key: Key, yes: Yes, out: &mut impl Out) -> Option<String> {
        if let Some(check) = &self.check {
            return Some(if check.back { closing(yes) } else { IS_OPEN.to_owned() });
        }
        let ask = self.open.iter().find(|ask| ask.key == key)?;
        let words = match sentence(&ask.request, yes) {
            Ok(words) => words,
            Err(error) => return Some(still_waits(&unasked(&Unasked::System(error)), ask, yes)),
        };
        let finger = ask.request.want.needs.contains(&WantNeed::Finger);
        out.check(words, if finger { CheckBy::Finger } else { CheckBy::Person });
        self.check = Some(Check { key, yes, back: false });
        Some(OPENS.to_owned())
    }

    /// The computer of `ask` closed it, or its agent ended.
    fn closes(&mut self, ask: Ask, now: Duration, out: &mut impl Out) {
        if ask.until <= now + NEAR {
            self.runs_out(ask, now, out);
            return;
        }
        if ask.stands() {
            self.take_back(out);
        }
        let line = ask.stands().then(|| no_longer(&ask));
        self.ends(&ask, line, false, now, out);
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
            Stage::Sent(..) | Stage::Held(_) => None,
        };
        let is_no = line.is_some();
        self.ends(&ask, line, is_no, now, out);
        self.over.insert(ask.key);
    }

    /// Says that `ask` is over with this line, and counts it where it `is_no`. Where an answer may
    /// have got there that nobody heard of, that is what is told and counted.
    fn ends(
        &mut self,
        ask: &Ask,
        line: Option<String>,
        is_no: bool,
        now: Duration,
        out: &mut impl Out,
    ) {
        let unsure = |said| format!("{} Your {said} may have got through.", no_longer(ask));
        if let Some(line) = ask.unsure.map(unsure).or(line) {
            self.say(&line, out);
        }
        if ask.unsure.map_or(is_no, |said| said == Said::No) {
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

    /// Shows a line of Eileen's own. Once that fails nobody can be asked.
    fn say(&mut self, line: &str, out: &mut impl Out) {
        self.nobody |= !out.show(&own(line, width(out)));
    }
}

const EARLY: &str = "That was typed before the request above could be read, so it does not count. \
                     Type it again.";
const NO_WORDS: &str = "The agent hears no words beside a yes, so that does not count. Type `yes` \
                        alone, or `no` and your words.";
const CUT: &str = "Your words are longer than an agent takes, so it hears the first of them.";
const OPENS: &str = "This computer now asks whether it is you. Until you answer it, you can still \
                     type `no` here.";
const IS_OPEN: &str = "This computer asks you already. Answer it, or type `no` here.";
const LEFT: &str = "Nobody can type here any more, so each agent that needs your yes is told no. \
                    Start `eileen mesh serve` again to be asked.";
const TOO_NARROW: &str = "An agent needs your yes, and this window is too narrow to show you what \
                          for. Make it wider and press Enter.";

/// The columns of a row in this window.
fn width(out: &impl Out) -> usize {
    out.columns().unwrap_or(MOST_COLUMNS).clamp(LEAST_COLUMNS, MOST_COLUMNS)
}

/// The agent of `ask` goes on without it, or has ended.
fn no_longer(ask: &Ask) -> String {
    format!("{} no longer waits for your answer.", ask.who())
}

/// The system's check of this yes came to nothing, for this reason.
fn still_waits(why: &str, ask: &Ask, yes: Yes) -> String {
    format!("{why} {} still waits: type `{}` to try again, or `no`.", ask.who(), yes.word())
}

/// The window of a check that was taken back has not gone yet, so this yes opens none.
fn closing(yes: Yes) -> String {
    let word = yes.word();
    format!("The last question of this computer is still closing. Type `{word}` again in a moment.")
}
