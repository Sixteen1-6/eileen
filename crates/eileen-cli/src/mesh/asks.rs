//! What the person is asked in the terminal of `eileen mesh serve`: what the agents that they
//! started on their other computers want a permission for (BUILD.md section 2.5, "The system's check
//! of the person"). [`Asks`] has no IO and is told the time; `terminal` does what it says.
//!
//! - **Only the system's check is a yes.** `yes` opens it for the request that stands, and only
//!   [`CheckAnswer::Allowed`] of that check allows. A request that stops standing takes its check
//!   back, and whatever still comes of that one counts for nothing. Everything can be allowed for a
//!   while (`bypass`), and that begins with such a check too.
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

mod allow;
mod answer;
mod bypass;
mod marks;
mod noes;
mod record;
mod soon;
pub(super) mod terminal;
mod visible;
mod words;

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io;
use std::mem;
use std::time::Duration;

use eileen_contracts::ids::{AgentId, BypassId};
use eileen_contracts::mesh::{Bypass, WantNeed};
use eileen_mesh::agents::{MAX_LABEL_BYTES, NO_MODE, NOT_SHOWN};
use eileen_mesh::backend::MeshError;
use eileen_mesh::node::MachineId;
use eileen_mesh::serve::{Request, Shows};
use eileen_platform::{CheckAnswer, CheckBy, CheckWords};

use self::allow::There;
use self::answer::{Answer, Rule, Said, Verdict, Yes, is_over, may_have_got_there, takes};
use self::bypass::Mode;
use self::marks::Cover;
use self::noes::Noes;
use self::record::{End, Row};
use self::soon::{Decision, Takes, decide};
pub(super) use self::visible::{is_seen, name};
use self::words::{
    LEAST_COLUMNS, MOST_COLUMNS, Reply, answers, behind, came_to_nothing, own, request, sentence,
    unasked, who, why,
};
use super::mode::On;
use crate::wiring::person::Unasked;

/// How long a request has to be there before a typed line is an answer to it.
const READ: Duration = Duration::from_secs(1);
/// How long a no of Eileen's own that did not get there waits before it is sent again.
const AGAIN: Duration = Duration::from_secs(30);
/// The same for a yes of the bypass mode, for which the agent waits.
const SOON: Duration = Duration::from_secs(1);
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
    /// The time now. It is later than the one that an event came with where the terminal stood still
    /// since.
    fn now(&mut self) -> Duration;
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

    /// Whoever everything can be allowed for.
    fn there(&self) -> There;
    /// A new id for one time that it is.
    fn id(&mut self) -> BypassId;
    /// Whether that can be put on record.
    fn can_record(&mut self) -> io::Result<()>;
    /// Puts this on record, and waits until it is there.
    fn records(&mut self, row: &Row<'_>) -> io::Result<()>;
    /// The file in which that stands now.
    fn record_file(&self) -> String;
    /// Tells this computer for whom everything is allowed there from now on, all of it.
    fn allows(&mut self, machine: &MachineId, all: Vec<Bypass>);
    /// Whether that computer shows it to whoever sits there.
    fn shown(&self, machine: &MachineId, id: BypassId) -> Shows;
    /// Has the window's title say that this is on, or what it said before if nothing is.
    fn is_on(&mut self, on: &[On]);
}

/// How far a request is.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Stage {
    /// Nobody is asked, since it just came or the bypass mode covers it once its computer shows
    /// that.
    New,
    /// The person is to be asked, and its turn has not come.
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
    /// Eileen's own answer did not get there, and what becomes of the request is judged again then.
    Held(Duration),
}

#[derive(Debug)]
struct Ask {
    key: Key,
    request: Request,
    /// What it takes to run; `None` where this Eileen does not know that.
    takes: Option<Takes>,
    /// The rule against it that the person was told of last.
    told: Option<Rule>,
    /// When its time is over.
    until: Duration,
    stage: Stage,
    /// Whether its computer closed it while its answer was on its way.
    closed: bool,
    /// What the person said that may have got there, though nobody heard so.
    unsure: Option<Said>,
    /// By which time of the bypass mode it is let through, as the record says.
    on_record: Option<BypassId>,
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
    of: CheckOf,
    /// Whether it was taken back, and only its window has to go.
    back: bool,
}

/// What its window says that a yes is for.
#[derive(Debug, Clone, PartialEq, Eq)]
enum CheckOf {
    /// So much of one request.
    Request(Key, Yes),
    /// The bypass mode.
    Mode,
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
    mode: Mode,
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
            let until = now + Duration::from_secs(request.want.waits_s.into());
            let takes = takes(&request.want);
            let (told, stage, closed, unsure, on_record) = (None, Stage::New, false, None, None);
            let ask = Ask { key, request, takes, told, until, stage, closed, unsure, on_record };
            self.open.push_back(ask);
        }
        self.goes_on(now, out);
    }

    /// The person typed `line`, which they had done `at` that time.
    fn typed(&mut self, line: &str, at: Duration, now: Duration, out: &mut impl Out) {
        if self.is_off(line) {
            // Before anything more goes through, also what was due by now.
            self.turns_off(now, out);
            self.tick(now, out);
            return;
        }
        self.minds(now, out);
        if self.is_of_mode(line, now, out) {
            self.goes_on(now, out);
            return;
        }
        let stands = self.open.iter().find_map(|ask| match ask.stage {
            Stage::Stands { since, .. } => {
                Some((ask.key.clone(), since, Yes::most(&ask.request.want)))
            }
            Stage::New | Stage::Waits | Stage::Sent(..) | Stage::Held(_) => None,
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
        // What the check is for may be over since.
        self.minds(now, out);
        match self.check.take() {
            Some(Check { of: CheckOf::Mode, back: false }) => self.mode_is_checked(ended, now, out),
            Some(Check { of: CheckOf::Request(key, yes), back: false }) => {
                self.request_is_checked(&key, yes, ended, now, out);
            }
            Some(Check { back: true, .. }) | None => {}
        }
        self.goes_on(now, out);
    }

    /// The check of the request that stands has `ended`.
    fn request_is_checked(
        &mut self,
        key: &Key,
        yes: Yes,
        ended: Result<CheckAnswer, Unasked>,
        now: Duration,
        out: &mut impl Out,
    ) {
        match ended {
            Ok(CheckAnswer::Allowed) => {
                self.noes.remove(&key.agent);
                if self.has_what_else_it_needs(key, now, out) {
                    self.sends(key, Answer::Yes(yes), now, out);
                }
            }
            Ok(CheckAnswer::Denied) => self.sends(key, Answer::No(None), now, out),
            ended => {
                let ask = self.open.iter().find(|ask| ask.key == *key);
                if let (Some(why), Some(ask)) = (came_to_nothing(ended), ask) {
                    let line = still_waits(&why, ask, yes);
                    self.say(&line, out);
                }
            }
        }
    }

    /// Whether the person's yes is all that the request of `key` needs yet. One that the bypass mode
    /// has to let through as well is put on record here.
    fn has_what_else_it_needs(&mut self, key: &Key, now: Duration, out: &mut impl Out) -> bool {
        let Some(at) = self.open.iter().position(|ask| ask.key == *key) else { return false };
        let Some(ask) = self.open.get(at) else { return false };
        if !ask.request.want.needs.contains(&WantNeed::Bypass) {
            return true;
        }
        match self.mode.covers(ask, now, out) {
            Cover::Yes(id) => self.is_on_record(at, id, now, out),
            Cover::NotYet | Cover::No => false,
        }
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
        let said = answer.said();
        let is_late = ask.closed || ask.until <= now;
        match went {
            Ok(()) => {
                self.over.insert(ask.key.clone());
                if let Some(said) = said {
                    self.say(&format!("{} was told {said}.", ask.who()), out);
                }
                if said == Some(Said::No) {
                    self.counts_no(&ask.request, now, out);
                }
            }
            Err(MeshError::Refused(why)) if why.code == NOT_SHOWN && !answer.is_no() => {
                ask.takes = None;
                if said.is_some() {
                    let line = format!(
                        "Your yes does not count: {} runs on a newer Eileen, and this one cannot \
                         show you all of what it wants. So it is told no. Update Eileen here.",
                        ask.who()
                    );
                    self.say(&line, out);
                    ask.told = Some(Rule::Unknown);
                }
                self.open.insert(at, ask);
            }
            Err(MeshError::Refused(why)) if why.code == NO_MODE && !is_late => {
                if said.is_some() {
                    self.say(NO_MORE, out);
                }
                // That computer knows best, also where it seemed to show it until now.
                let cover = self.mode.covers(&ask, now, out);
                ask.stage = Stage::New;
                self.open.insert(at, ask);
                if let Cover::Yes(id) = cover {
                    self.ends_marks(&[(id, End::There)], now, out);
                }
            }
            Err(error) => {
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
                    let rests = if answer.is_no() { AGAIN } else { SOON };
                    ask.stage = Stage::Held(now + rests);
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
            Stage::New | Stage::Waits | Stage::Stands { .. } => Some(ask.until),
            Stage::Held(again) => Some(again.min(ask.until)),
            // How it went is heard in any case.
            Stage::Sent(_, next) => next,
        };
        self.open.iter().filter_map(due).chain(self.mode.due(self.check.is_none())).min()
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
                Stage::Held(again) if *again <= now => ask.stage = Stage::New,
                Stage::Held(_) | Stage::New | Stage::Waits | Stage::Stands { .. } => {}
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

    /// The program ends, and with it all that was allowed.
    fn stops(&mut self, now: Duration, out: &mut impl Out) {
        self.stops_asking(out);
        self.ends_all(End::Stopped, now, out);
    }

    /// Takes the open check back.
    fn take_back(&mut self, out: &mut impl Out) {
        if let Some(check) = self.check.as_mut().filter(|check| !check.back) {
            check.back = true;
            out.take_back();
        }
    }

    /// Shows the next request once none stands, and says how many wait behind one that does.
    fn goes_on(&mut self, now: Duration, out: &mut impl Out) {
        self.minds(now, out);
        let waiting = self.open.iter().filter(|ask| ask.stage == Stage::Waits).count();
        let stands = self.open.iter_mut().find_map(|ask| match &mut ask.stage {
            Stage::Stands { behind, .. } => Some((behind, &ask.request)),
            Stage::New | Stage::Waits | Stage::Sent(..) | Stage::Held(_) => None,
        });
        if self.mode.is_asked() {
            self.checks_mode(now, out);
        } else if let Some((told, request)) = stands {
            if waiting > *told {
                *told = waiting;
                let line = behind(&who(request), waiting);
                self.say(&line, out);
            }
        } else if !self.open.iter().any(|ask| matches!(ask.stage, Stage::Sent(_, Some(_)))) {
            self.shows_next(waiting, now, out);
        }
        // That may have shown that nobody is there.
        self.minds(now, out);
    }

    /// Ends what is over of the bypass mode, and then answers whatever nobody is to be asked about.
    fn minds(&mut self, now: Duration, out: &mut impl Out) {
        self.watches(now, out);
        if self.nobody {
            self.stops_asking(out);
        }
        let (mut at, mut rings) = (0, false);
        while let Some(ask) = self.open.get(at) {
            let verdict = match ask.stage {
                Stage::New | Stage::Waits | Stage::Stands { .. } => self.verdict(ask, now, out),
                Stage::Sent(..) | Stage::Held(_) => {
                    at += 1;
                    continue;
                }
            };
            if ask.stands() && verdict != Verdict::Ask {
                self.take_back(out);
            }
            match verdict {
                Verdict::Ask => rings |= self.is_to_be_asked(at),
                Verdict::Later => self.puts(at, Stage::New),
                Verdict::Run(id) if self.is_on_record(at, id, now, out) => {
                    self.answers(at, Answer::Mode(id), None, out);
                }
                // Nothing is allowed any more. So what comes before this one is judged again too.
                Verdict::Run(_) => {
                    at = 0;
                    continue;
                }
                Verdict::No(rule) => self.refuses(at, rule, now, out),
            }
            at += 1;
        }
        if rings {
            out.ring();
        }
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

    /// What becomes of the request of `ask`, which has no answer yet.
    fn verdict(&self, ask: &Ask, now: Duration, out: &impl Out) -> Verdict {
        let Some(takes) = ask.takes else { return Verdict::No(Rule::Unknown) };
        let (without, with) = (decide(takes, false), decide(takes, true));
        let decided = match self.mode.covers(ask, now, out) {
            Cover::Yes(id) if with == Decision::Run => return Verdict::Run(id),
            Cover::Yes(_) => with,
            Cover::NotYet if with != without => return Verdict::Later,
            Cover::NotYet | Cover::No => without,
        };
        let is_stopped = self.noes.get(&ask.key.agent).is_some_and(Noes::stop);
        match decided {
            Decision::Refuse => Verdict::No(Rule::Blocked),
            Decision::Ask(_) if self.nobody => Verdict::No(Rule::Nobody),
            Decision::Ask(_) if is_stopped => Verdict::No(Rule::Stopped),
            // What would run by itself is not asked for, so whoever does wants to be told.
            Decision::Ask(_) | Decision::Run => Verdict::Ask,
        }
    }

    /// Nobody can answer anything here any more.
    fn stops_asking(&mut self, out: &mut impl Out) {
        self.take_back(out);
        self.mode.leaves();
    }

    /// The person is to be asked about the request at this place. Whether that is news to them.
    fn is_to_be_asked(&mut self, at: usize) -> bool {
        let is_new = self.open.get(at).is_some_and(|ask| ask.stage == Stage::New);
        if is_new {
            self.puts(at, Stage::Waits);
        }
        is_new
    }

    fn puts(&mut self, at: usize, stage: Stage) {
        if let Some(ask) = self.open.get_mut(at) {
            ask.stage = stage;
        }
    }

    /// Says no to the request at this place by `rule`, and tells the person where that is news.
    fn refuses(&mut self, at: usize, rule: Rule, now: Duration, out: &mut impl Out) {
        let Some(ask) = self.open.get_mut(at) else { return };
        // That an agent is stopped, or that nobody is there, was told of once and for all.
        let is_of_this_one = matches!(rule, Rule::Unknown | Rule::Blocked);
        if is_of_this_one && ask.told.replace(rule) != Some(rule) {
            let request = ask.request.clone();
            self.tells_of(rule, &request, now, out);
        }
        self.answers(at, Answer::Rule(rule.for_the_agent()), None, out);
    }

    /// Sends the person's answer to the request that stands.
    fn sends(&mut self, key: &Key, answer: Answer, now: Duration, out: &mut impl Out) {
        self.take_back(out);
        if let Some(at) = self.open.iter().position(|ask| ask.key == *key && ask.stands()) {
            self.answers(at, answer, Some(now + PATIENCE), out);
        }
    }

    /// Sends `answer` to the request at this place. The next one waits until `next` to hear how it
    /// went.
    fn answers(&mut self, at: usize, answer: Answer, next: Option<Duration>, out: &mut impl Out) {
        if let Some(ask) = self.open.get_mut(at) {
            out.send(&ask.request, answer.clone());
            ask.stage = Stage::Sent(answer, next);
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
        self.check = Some(Check { of: CheckOf::Request(key, yes), back: false });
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
            Stage::New | Stage::Sent(..) | Stage::Held(_) => None,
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
const NO_MORE: &str = "Your yes does not count, since not everything is allowed there any more.";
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
