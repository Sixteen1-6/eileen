//! What the person is asked in the terminal of `eileen mesh serve`: what the agents that they
//! started on their other computers want a permission for (BUILD.md section 2.5, "The system's check
//! of the person"). [`Asks`] has no IO and is told the time; `terminal` does what it says.
//!
//! - **Only the system's check is a yes.** `yes` opens it for the request that stands, and only
//!   `CheckAnswer::Allowed` of that check allows (`check`). Everything can be allowed for a while
//!   (`bypass`), and that begins with such a check too.
//! - **A yes is for one call.** `always` is for the same call again too, until the agent ends. It is
//!   offered only where the request says that it can be given, the system's window says so as well,
//!   and what takes the finger takes it each time.
//! - **Only what was read is answered.** One request stands at a time, in the order in which this
//!   computer first saw them, since the others' clocks differ. A line typed before it could be read
//!   counts for nothing, nor does one that was only begun by then. In a window too narrow for its
//!   rows no request stands.
//! - **No yes is for the next one.** When a request leaves by itself, the person may be about to
//!   answer it. So the first `yes` or `no` after that answers nothing, whenever it comes, and what
//!   waits now is shown again. The same goes for the question of the bypass mode. The bell rings for
//!   each request that is shown.
//! - **Every request ends.** It is answered, its computer closes it, or its time is over, which
//!   counts here too, since one of a computer that is away stays open. It has one answer on its way
//!   at most. If that does not get there the whole of it is shown again, after the others that wait.
//!   Those wait for an answer on its way for a few seconds only, so that a computer that does not
//!   answer does not keep the person from the rest.
//! - **What nobody knows is not told as known.** An answer whose computer said nothing may have got
//!   there. Then the person hears that, also at the end of the request, and no yes of that kind
//!   counts as a no.
//! - **What nobody here can allow is a no at once** ([`Rule`]), with the reason for the agent. So
//!   is whatever comes while the system says that it cannot ask the person, as on an account that
//!   has no password.
//! - **No agent wears the person down.** After three noes in a row its questions stop until the
//!   person types `ask again` (`noes`). And no computer fills the window or takes the place of
//!   another one, however much it wants while nobody types (`share`).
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
mod check;
mod marks;
mod noes;
mod out;
mod record;
mod share;
pub(super) mod terminal;
mod visible;
mod words;

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::mem;
use std::time::Duration;

use eileen_contracts::ids::{AgentId, BypassId};
use eileen_core::tiers::{Decision, Takes, decide};
use eileen_mesh::agents::{MAX_LABEL_BYTES, NO_MODE, NOT_SHOWN};
use eileen_mesh::backend::MeshError;
use eileen_mesh::node::MachineId;
use eileen_mesh::serve::Request;
use eileen_platform::PlatformError;

use self::answer::{Answer, Rule, Said, Verdict, Yes, is_over, may_have_got_there, takes};
use self::bypass::Mode;
use self::check::Check;
use self::marks::Cover;
use self::noes::Noes;
use self::out::Out;
use self::record::End;
use self::share::Share;
pub(super) use self::visible::{is_seen, name};
use self::words::{LEAST_COLUMNS, MOST_COLUMNS, Reply, Window, answers, behind, own, request, why};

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

/// What the person could answer until it left by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Gone {
    Request,
    /// The question of the bypass mode.
    Mode,
}

impl Gone {
    /// What the person reads whose answer may have been meant for it.
    const fn line(self) -> &'static str {
        match self {
            Self::Request => FOR_GONE,
            Self::Mode => FOR_MODE,
        }
    }
}

impl Key {
    fn of(request: &Request) -> Self {
        Self { agent: (request.machine.clone(), request.agent), number: request.number }
    }
}

/// How far a request is.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Stage {
    /// Nobody is asked yet. It just came, and the system has not said whether it can ask the person.
    /// Or the bypass mode covers it, and it waits until its computer shows that, or for its turn to
    /// go through.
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
    /// What the person calls its agent.
    who: String,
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
    /// By which time of it a yes that is on its way counts there. Another one than that row's
    /// where the person allowed everything anew since.
    runs_by: Option<BypassId>,
    /// Whether a yes that this mode gave may have got there, though nobody heard so.
    may_run: bool,
    /// Whether the last word of the person was a no, which did not get there.
    refused: bool,
}

impl Ask {
    /// Whether nothing answers it yet.
    const fn is_open(&self) -> bool {
        matches!(self.stage, Stage::New | Stage::Waits | Stage::Stands { .. })
    }

    const fn stands(&self) -> bool {
        matches!(self.stage, Stage::Stands { .. })
    }

    /// Whether it may still run by a yes that went out under this time of the bypass mode.
    fn may_run_by(&self, id: BypassId) -> bool {
        let is_on_its_way = matches!(&self.stage, Stage::Sent(answer, _) if !answer.is_no());
        self.runs_by == Some(id) && (is_on_its_way || self.may_run)
    }

    /// Whether the person's answer is on its way.
    const fn is_answered(&self) -> bool {
        matches!(self.stage, Stage::Sent(Answer::Yes(_) | Answer::No(_), _))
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
    shares: BTreeMap<MachineId, Share>,
    mode: Mode,
    /// What left by itself last while the person could answer it, until they type an answer. That one
    /// may have been meant for it.
    gone: Option<Gone>,
    /// Whether the system was asked if it can ask the person, and has not said so yet.
    looks: bool,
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
            let (who, takes) = (self.meets(&request, now), takes(&request.want));
            let until = now + Duration::from_secs(request.want.waits_s.into());
            let (told, stage, closed, unsure, on_record) = (None, Stage::New, false, None, None);
            let (runs_by, may_run, refused) = (None, false, false);
            self.open.push_back(Ask {
                key,
                request,
                who,
                takes,
                told,
                until,
                stage,
                closed,
                unsure,
                on_record,
                runs_by,
                may_run,
                refused,
            });
        }
        self.goes_on(now, out);
    }

    /// The system says whether it can ask the person now. What just came waits to hear that, since
    /// an agent that nobody can be asked for is to go on without.
    fn can_ask(&mut self, says: &Result<(), PlatformError>, now: Duration, out: &mut impl Out) {
        self.looks = false;
        for at in 0..self.open.len() {
            let ask = self.open.get(at).filter(|ask| ask.stage == Stage::New);
            let Some(verdict) = ask.map(|ask| self.verdict(ask, now, out)) else { continue };
            match (verdict, says) {
                (Verdict::No(rule), _) => self.refuses(at, rule, now, out),
                (Verdict::Ask, Err(PlatformError::Refused { reason, .. })) => {
                    self.refuses(at, Rule::NoCheck(reason), now, out);
                }
                // Any other error may be over by the time that the person says yes.
                (Verdict::Ask, Ok(()) | Err(_)) => self.puts(at, Stage::Waits),
                // The mode covers it by now.
                (Verdict::Later | Verdict::Run(_), _) => {}
            }
        }
        self.goes_on(now, out);
    }

    /// The person typed `line`, which they had begun `at` that time. One that ends the bypass mode
    /// goes to [`Self::off`].
    fn typed(&mut self, line: &str, at: Duration, now: Duration, out: &mut impl Out) {
        self.shares.clear();
        self.tells_of_stopped(out);
        // A no to what stands counts, also where the mode begins to cover it only now.
        if !self.is_no_to_what_stands(line, at) {
            self.minds(now, out);
        }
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
        let reply = Reply::of(line);
        let answers_it = matches!(reply, Reply::Yes(_) | Reply::YesAndMore | Reply::No(_));
        let gone = self.gone.take_if(|_| answers_it);
        let says = match (reply, stands) {
            // Before the next one, also where that is true too: whoever reads only that they were too
            // early types the same again, and takes this request for the one that is gone.
            (_, Some((key, ..))) if let Some(gone) = gone => {
                self.shows_again(&key);
                Some(gone.line().to_owned())
            }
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

    /// Whether `line`, begun `at` that time, is a no to the request that stands, which was read by
    /// then.
    fn is_no_to_what_stands(&self, line: &str, at: Duration) -> bool {
        let is_read =
            |ask: &Ask| matches!(ask.stage, Stage::Stands { since, .. } if at >= since + READ);
        matches!(Reply::of(line), Reply::No(_))
            && self.gone.is_none()
            && self.open.iter().any(is_read)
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
            return Some(format!("Your answer is on its way to {}.", sent.who));
        }
        // What waited for a wider window or for somebody to type is shown now, or they are told of
        // that window again.
        self.narrow = false;
        let waits =
            |ask: &Ask| ask.stage == Stage::Waits || (self.looks && ask.stage == Stage::New);
        (!self.open.iter().any(waits)).then(|| NOTHING_WAITS.to_owned())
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
                    self.say(&format!("{} was told {said}.", ask.who), out);
                }
                if said == Some(Said::No) {
                    self.counts_no(&ask, now, out);
                }
            }
            Err(MeshError::Refused(why)) if why.code == NOT_SHOWN && !answer.is_no() => {
                ask.takes = None;
                if said.is_some() {
                    let line = format!(
                        "Your yes does not count: {} runs on a newer Eileen, and this one cannot \
                         show you all of what it wants. So it is told no. Update Eileen here.",
                        ask.who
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
                let by = ask.on_record;
                self.open.insert(at, ask);
                // Not where the person allowed everything anew while that yes was on its way.
                if let Cover::Yes(id) = cover
                    && by == Some(id)
                {
                    self.ends_marks(&[(id, End::There)], now, out);
                }
            }
            Err(error) => {
                if may_have_got_there(&error) {
                    ask.unsure = ask.unsure.max(said);
                    ask.may_run |= !answer.is_no();
                }
                if is_late || is_over(&error) {
                    let who = &ask.who;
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
    fn asks_again(&mut self, mut ask: Ask, said: Said, error: &MeshError, out: &mut impl Out) {
        ask.refused = said == Said::No;
        let who = &ask.who;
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

    /// Nobody can answer anything here any more.
    fn stops_asking(&mut self, out: &mut impl Out) {
        self.take_back(out);
        self.mode.leaves();
    }

    /// Shows the next request once none stands, and says how many wait behind one that does.
    fn goes_on(&mut self, now: Duration, out: &mut impl Out) {
        self.minds(now, out);
        let waiting = self.open.iter().filter(|ask| ask.stage == Stage::Waits).count();
        let stands = self.open.iter_mut().find_map(|ask| match &mut ask.stage {
            Stage::Stands { behind, .. } => Some((behind, &ask.who)),
            Stage::New | Stage::Waits | Stage::Sent(..) | Stage::Held(_) => None,
        });
        if self.mode.is_asked() {
            self.checks_mode(now, out);
        } else if let Some((told, who)) = stands {
            // Not at each one more, or these lines would push the request off the screen.
            if waiting >= told.saturating_mul(2).max(1) {
                *told = waiting;
                let line = behind(who, waiting);
                out.ring();
                self.say(&line, out);
            }
        } else if !self.open.iter().any(|ask| matches!(ask.stage, Stage::Sent(_, Some(_)))) {
            self.shows_next(waiting, now, out);
        }
        let stood = self.open.iter().any(Ask::stands);
        // That may have shown that nobody is there. Or it took so long that the mode is over by now.
        self.minds(now, out);
        if stood && !self.nobody && !self.open.iter().any(Ask::stands) {
            // What was shown has left, so it is the turn of the one behind it.
            self.goes_on(now, out);
        }
    }

    /// Shows the first of the requests that are `waiting`, where the window has room for its rows.
    fn shows_next(&mut self, waiting: usize, now: Duration, out: &mut impl Out) {
        let is_next = |ask: &Ask| ask.stage == Stage::Waits && !self.rests(&ask.request.machine);
        let Some(at) = self.open.iter().position(is_next) else {
            self.rings_at_rest(out);
            return;
        };
        if out.columns().is_some_and(|columns| columns < LEAST_COLUMNS) {
            // Once, since whatever happens comes by here.
            if !mem::replace(&mut self.narrow, true) {
                out.ring();
                self.say(TOO_NARROW, out);
            }
            return;
        }
        self.narrow = false;
        let Some(ask) = self.open.get_mut(at) else { return };
        let (left, behind) = (ask.until.saturating_sub(now), waiting.saturating_sub(1));
        let window = Window { width: width(out), height: out.rows() };
        out.ring();
        if let Some(since) = out.pose(&request(&ask.who, &ask.request, left, behind, window)) {
            ask.stage = Stage::Stands { since, behind };
        } else {
            self.nobody = true;
        }
    }

    /// Ends what is over of the bypass mode. Then answers whatever nobody is to be asked about, and
    /// has the system looked at for the rest of what just came.
    fn minds(&mut self, now: Duration, out: &mut impl Out) {
        self.watches(now, out);
        if self.nobody {
            self.stops_asking(out);
        }
        let mut at = 0;
        while let Some(ask) = self.open.get(at) {
            if !ask.is_open() {
                at += 1;
                continue;
            }
            let (verdict, is_new) = (self.verdict(ask, now, out), ask.stage == Stage::New);
            let stands = ask.stands();
            // Without its row nothing is allowed any more. So a request that stood is not gone, and
            // what comes before this one is judged again too.
            if let Verdict::Run(id) = verdict
                && !self.is_on_record(at, id, now, out)
            {
                at = 0;
                continue;
            }
            let hides = self.open.get(at).is_some_and(|ask| self.mode.hides(&ask.key));
            if verdict != Verdict::Ask && (stands || hides) {
                // It leaves by itself too.
                self.gone = Some(Gone::Request);
            }
            if verdict != Verdict::Ask && stands {
                self.take_back(out);
            }
            match verdict {
                Verdict::Ask => {
                    if is_new && !mem::replace(&mut self.looks, true) {
                        out.can_ask();
                    }
                }
                Verdict::Later => self.puts(at, Stage::New),
                Verdict::Run(id) => self.answers(at, Answer::Mode(id), None, out),
                Verdict::No(rule) => self.refuses(at, rule, now, out),
            }
            at += 1;
        }
    }

    /// What becomes of `ask`, which nothing answers yet.
    fn verdict(&self, ask: &Ask, now: Duration, out: &impl Out) -> Verdict {
        let Some(takes) = ask.takes else { return Verdict::No(Rule::Unknown) };
        let (without, with) = (decide(takes, false), decide(takes, true));
        let decided = match self.mode.covers(ask, now, out) {
            // Only the person takes a no of theirs back.
            _ if ask.refused && without != Decision::Refuse => without,
            Cover::Yes(_) if with == Decision::Run && self.mode.waits() => return Verdict::Later,
            Cover::Yes(id) if with == Decision::Run => return Verdict::Run(id),
            Cover::Yes(_) => with,
            // Once they know that it has not begun there, the person is asked what they can allow.
            Cover::NotYet { is_late }
                if with != without && (!is_late || without == Decision::Refuse) =>
            {
                return Verdict::Later;
            }
            Cover::NotYet { .. } | Cover::No => without,
        };
        let is_stopped = || self.noes.get(&ask.key.agent).is_some_and(Noes::stop);
        if decided == Decision::Refuse {
            Verdict::No(Rule::Blocked)
        } else if self.nobody {
            Verdict::No(Rule::Nobody)
        } else if !ask.stands() && is_stopped() {
            Verdict::No(Rule::Stopped)
        } else if ask.stage == Stage::New && self.is_crowded(&ask.request.machine) {
            Verdict::No(Rule::Crowd)
        } else {
            Verdict::Ask
        }
    }

    fn puts(&mut self, at: usize, stage: Stage) {
        if let Some(ask) = self.open.get_mut(at) {
            ask.stage = stage;
        }
    }

    /// Says no to the request at this place by `rule`, and tells the person where that is news.
    fn refuses(&mut self, at: usize, rule: Rule, now: Duration, out: &mut impl Out) {
        let Some(mut ask) = self.open.remove(at) else { return };
        if ask.told.replace(rule) != Some(rule) {
            self.tells_of(rule, &ask, now, out);
        }
        self.open.insert(at, ask);
        self.answers(at, Answer::Rule(rule), None, out);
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
        self.leaves(&ask, out);
    }

    /// The time of `ask` is over.
    fn runs_out(&mut self, ask: Ask, now: Duration, out: &mut impl Out) {
        let who = &ask.who;
        // One that the mode was to let through is none of the person's. For the others that are new
        // the system is asked.
        let is_theirs =
            ask.stage != Stage::New || (self.looks && self.verdict(&ask, now, out) == Verdict::Ask);
        let line = match ask.stage {
            Stage::Stands { .. } => {
                self.take_back(out);
                Some(format!("You did not answer {who} in time, which is a no."))
            }
            Stage::New | Stage::Waits if ask.unsure.is_none() && is_theirs => {
                let line = format!("A request of {who} ran out before its turn came.");
                self.remarks(&ask.request, &line, out);
                None
            }
            Stage::New | Stage::Waits | Stage::Sent(..) | Stage::Held(_) => None,
        };
        // Of one that Eileen answered by itself the person knows nothing.
        self.ends(&ask, line, ask.is_open() && is_theirs, now, out);
        self.leaves(&ask, out);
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
            self.counts_no(ask, now, out);
        }
    }

    /// Shows a line of Eileen's own. Once that fails nobody can be asked.
    fn say(&mut self, line: &str, out: &mut impl Out) {
        self.nobody |= !out.show(&own(line, width(out)));
    }
}

const EARLY: &str = "That was typed before the request above could be read, so it does not count. \
                     Type it again.";
const FOR_GONE: &str = "That may have been for the request that is gone. Here is the one that waits \
                        now.";
const FOR_MODE: &str = "That may have been for the question about allowing everything, which is gone. \
                        Here is the request that waits now.";
const NO_WORDS: &str = "The agent hears no words beside a yes, so that does not count. Type `yes` \
                        alone, or `no` and your words.";
const CUT: &str = "Your words are longer than an agent takes, so it hears the first of them.";
const NO_MORE: &str = "Your yes does not count, since not everything is allowed there any more.";
const NOTHING_WAITS: &str = "Nothing waits for your answer.";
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
    format!("{} no longer waits for your answer.", ask.who)
}
