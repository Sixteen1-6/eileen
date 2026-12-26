//! The bypass mode where the orders come from (BUILD.md section 2.20): how the person at this
//! terminal turns it on and off, what it lets through, and what they see of it meanwhile.
//!
//! - **Only the system's check turns it on**, passed with the finger for the question that stands
//!   here then, which says for whom and how long. A typed line only brings that question up, and no
//!   request stands beside it. After a no it does not come up again for a minute.
//! - **It lets nothing through that is not on record.** The row is on the disk before the yes goes
//!   out. Where that fails, all of it is over.
//! - **Off is off at once**, for all, before whatever else that line could mean and without a check.
//!   Calls go through one by one, and what is typed is heard in between, since each waits for the
//!   disk and there can be hundreds of them. What waits is judged again. What runs already goes on,
//!   and so may a call whose yes was on its way by then. Those are named, since nothing calls that
//!   yes back.
//! - **It is seen for as long as it is on**: in the window's title, in a line when it begins, every
//!   five minutes and when it ends. Once nobody can read or type here it is over.
//! - **A timer can ring late**, since none does while the computer sleeps. So the clock is looked at
//!   before anything is let through, and each second.

use std::collections::BTreeSet;
use std::io;
use std::time::Duration;

use eileen_contracts::ids::BypassId;
use eileen_mesh::serve::Shows;
use eileen_platform::{CheckAnswer, CheckBy, CheckWords};

use super::allow::{Target, There, Unclear, Wish, lasts, question, sentence, whom};
use super::check::{CheckOf, IS_OPEN};
use super::marks::{Cover, Mark, Marks, Showed};
use super::record::{End, Row};
use super::words::{LEAST_COLUMNS, Reply, came_to_nothing, may_run, time as in_words, unasked};
use super::{Ask, Asks, Gone, Key, NEAR, Noes, Out, PATIENCE, READ, Stage, width};
use crate::mesh::mode::{On, SAYS_AGAIN};
use crate::wiring::person::Unasked;

/// How long the person is not asked again after a no.
pub(super) const RESTS: Duration = Duration::from_mins(1);
/// How often the clock is looked at while something is allowed.
pub(super) const LOOKS: Duration = Duration::from_secs(1);

pub(super) const ONLY_NO: &str = "Type `no` to leave everything as it is, or answer this computer.";
pub(super) const UNCHANGED: &str = "Nothing changed, so you are asked as before.";
const NOTHING_CHANGED: &str = "So nothing changed.";
pub(super) const TRY_AGAIN: &str = "Nothing changed. Type it again to be asked again.";
pub(super) const ARE_GONE: &str = "Whoever that was for is not there any more, so nothing changed.";
pub(super) const TOO_NARROW: &str = "This window is too narrow to show you what that allows. Make \
                                     it wider and type it again.";
pub(super) const TOO_MANY: &str = "Eileen cannot count so many agents of one computer one by one. \
                                   Name the computer instead: `allow everything on` and its name.";

/// The mode, as far as this terminal turned it on.
#[derive(Debug, Default)]
pub(super) struct Mode {
    marks: Marks,
    /// The agents of one name that were listed just now, and for how long one of them is meant.
    which: Option<(Vec<Target>, Option<Duration>)>,
    /// What the person is asked now.
    asked: Option<Asked>,
    /// Until when they are not asked again.
    rests: Duration,
    /// When the next line about it comes.
    says: Duration,
    /// When the clock is looked at again.
    looks: Duration,
    /// Whether a call went through since a typed line could be heard.
    let_through: bool,
}

/// What everything is to be allowed for, if the person passes the system's check for it.
#[derive(Debug)]
struct Asked {
    targets: Vec<Target>,
    time: Option<Duration>,
    /// When that check opens, and with which words, unless it did.
    opens: Option<(Duration, CheckWords)>,
    /// The request that stood until then, and stands again afterwards.
    before: Option<Key>,
}

impl Mode {
    /// Whether its question stands, so that no request can.
    pub(super) const fn is_asked(&self) -> bool {
        self.asked.is_some()
    }

    pub(super) const fn is_on(&self) -> bool {
        !self.marks.is_empty()
    }

    /// When something about it is due. Its own check can open once no other is there.
    pub(super) fn due(&self, is_free: bool) -> Option<Duration> {
        let opens = self.asked.as_ref().and_then(|asked| asked.opens.as_ref());
        let opens = opens.filter(|_| is_free).map(|(opens, _)| *opens);
        // Whatever waits for its turn goes through at once.
        let looks = if self.let_through { Duration::ZERO } else { self.looks };
        opens.into_iter().chain(self.is_on().then_some(looks)).min()
    }

    /// Whether the next call has to wait until a typed line could be heard.
    pub(super) const fn waits(&self) -> bool {
        self.let_through
    }

    /// Nobody can answer its question any more.
    pub(super) fn leaves(&mut self) {
        self.asked = None;
    }

    /// Whether its question took the place of the request of `key`.
    pub(super) fn hides(&self, key: &Key) -> bool {
        self.asked.as_ref().is_some_and(|asked| asked.before.as_ref() == Some(key))
    }

    /// Whether it covers what `ask` is about.
    pub(super) fn covers(&self, ask: &Ask, now: Duration, out: &impl Out) -> Cover {
        self.marks.covers(&ask.request, now, |machine, id| out.shown(machine, id))
    }
}

impl Asks {
    /// A typed line could be heard just now. Say so once for each turn of the terminal, before
    /// whatever it brings: only one call goes through until the next one.
    pub(super) const fn hears(&mut self) {
        if self.mode.let_through {
            self.mode.let_through = false;
            // Whatever waited for its turn has it now.
            self.mode.looks = Duration::ZERO;
        }
    }

    /// What of it is on, for the window's title.
    pub(super) fn on(&self, now: Duration) -> Vec<On> {
        self.mode.marks.on(now)
    }

    /// Whether `line` is `ask again` and means [`Self::off`]: while it is on and no agent is stopped
    /// the person can only mean everything.
    pub(super) fn means_off(&self, line: &str) -> bool {
        let is_stopped = self.noes.values().any(Noes::stop);
        Reply::of(line) == Reply::AskAgain("") && self.mode.is_on() && !is_stopped
    }

    /// Ends all of it because the person says so, and its question too. Gives whether there was any
    /// of that. The next look judges again what waits.
    pub(super) fn off(&mut self, now: Duration, out: &mut impl Out) -> bool {
        self.shares.clear();
        self.mode.which = None;
        let unchanged = self.mode.is_asked().then(|| self.leaves_it(now, out));
        let was_on = self.mode.is_on();
        if was_on {
            self.ends_all(End::TurnedOff, now, out);
        } else if let Some(unchanged) = &unchanged {
            self.say(unchanged, out);
        }
        self.tells_of_stopped(out);
        was_on || unchanged.is_some()
    }

    /// Takes a line that is about the mode or answers its question, and says whether it was one.
    pub(super) fn is_of_mode(&mut self, line: &str, now: Duration, out: &mut impl Out) -> bool {
        let which = self.mode.which.take();
        let number = line.trim().parse::<usize>().ok();
        let says = if let Some(wish) = Wish::of(line) {
            self.wishes(wish, now, out)
        } else if let (Some((these, time)), Some(number)) = (which, number) {
            self.picks(these, number, time, now, out)
        } else if self.mode.is_asked() {
            Some(match Reply::of(line) {
                Reply::No(_) => self.leaves_it(now, out),
                Reply::Yes(_) | Reply::YesAndMore => IS_OPEN.to_owned(),
                Reply::AskAgain(_) | Reply::Other => ONLY_NO.to_owned(),
            })
        } else {
            return false;
        };
        if let Some(says) = says {
            self.say(&says, out);
        }
        true
    }

    /// Has the question for this wish come up, or gives a line that says why it does not.
    fn wishes(&mut self, wish: Wish<'_>, now: Duration, out: &mut impl Out) -> Option<String> {
        match wish.whom(&out.there()) {
            Ok(targets) => self.poses(targets, wish.time, now, out),
            Err(Unclear::Nobody(says)) => Some(says),
            Err(Unclear::Several(says, these)) => {
                self.mode.which = Some((these, wish.time));
                Some(says)
            }
        }
    }

    /// The person picked the one of this `number` in the list that they just read.
    fn picks(
        &mut self,
        these: Vec<Target>,
        number: usize,
        time: Option<Duration>,
        now: Duration,
        out: &mut impl Out,
    ) -> Option<String> {
        let picked = number.checked_sub(1).and_then(|at| these.get(at)).cloned();
        let Some(picked) = picked else {
            let says = format!("Type a number from 1 to {}.", these.len());
            self.mode.which = Some((these, time));
            return Some(says);
        };
        self.poses(vec![picked], time, now, out)
    }

    /// Asks the person whether everything is to be allowed for these, or gives a line that says why
    /// they are not asked.
    fn poses(
        &mut self,
        mut targets: Vec<Target>,
        time: Option<Duration>,
        now: Duration,
        out: &mut impl Out,
    ) -> Option<String> {
        if self.mode.is_asked() || self.check.as_ref().is_some_and(|check| !check.back) {
            return Some(IS_OPEN.to_owned());
        }
        if let Some(rests) = self.mode.rests.checked_sub(now).filter(|rests| !rests.is_zero()) {
            let rests = in_words(rests);
            return Some(format!(
                "You said no to that just now. You can type it again in {rests}."
            ));
        }
        let until = time.map(|time| now + time);
        targets.retain(|target| !self.mode.marks.has(target, until));
        if targets.is_empty() {
            let words = self.mode.marks.words(now);
            return Some(format!("Everything is allowed already {words}. Type `off` to end that."));
        }
        if !self.mode.marks.has_room(&targets, until) {
            return Some(TOO_MANY.to_owned());
        }
        if out.columns().is_some_and(|columns| columns < LEAST_COLUMNS) {
            return Some(TOO_NARROW.to_owned());
        }
        // Nobody is to put a finger down for what cannot begin.
        if let Err(error) = out.can_record() {
            return Some(format!("{} {NOTHING_CHANGED}", unwritten(&error)));
        }
        let all: Vec<_> = targets.iter().collect();
        let words = match sentence(&all, time) {
            Ok(words) => words,
            Err(error) => return Some(unasked(&Unasked::System(error))),
        };
        let before = self.open.iter().find(|ask| ask.stands()).map(|ask| ask.key.clone());
        if let Some(key) = &before {
            self.shows_again(key);
        }
        let Some(since) = out.pose(&question(&all, time, width(out))) else {
            self.nobody = true;
            return None;
        };
        let opens = Some((since + READ, words));
        self.mode.asked = Some(Asked { targets, time, opens, before });
        None
    }

    /// Opens the check of the question that stands, once that could be read and no window of
    /// another one is there any more.
    pub(super) fn checks_mode(&mut self, now: Duration, out: &mut impl Out) {
        if self.check.is_some() {
            return;
        }
        let opens = self.mode.asked.as_mut().map(|asked| &mut asked.opens);
        let opens = opens.and_then(|opens| opens.take_if(|(opens, _)| *opens <= now));
        if let Some((_, words)) = opens {
            self.opens(CheckOf::Mode, words, CheckBy::Finger, out);
        }
    }

    /// The check of the question that stands has `ended`.
    pub(super) fn mode_is_checked(
        &mut self,
        ended: Result<CheckAnswer, Unasked>,
        now: Duration,
        out: &mut impl Out,
    ) {
        let Some(asked) = self.mode.asked.take() else { return };
        if ended == Ok(CheckAnswer::Allowed) {
            self.begins(asked, now, out);
            return;
        }
        let says = if let Some(why) = came_to_nothing(ended) {
            self.gone = Some(Gone::Mode);
            format!("{why} {TRY_AGAIN}")
        } else {
            self.leaves_it(now, out)
        };
        self.say(&says, out);
    }

    /// The person said no to the question, and gets this line.
    fn leaves_it(&mut self, now: Duration, out: &mut impl Out) -> String {
        self.mode.asked = None;
        self.mode.rests = now + RESTS;
        self.take_back(out);
        UNCHANGED.to_owned()
    }

    /// The person passed the check for this.
    fn begins(&mut self, asked: Asked, now: Duration, out: &mut impl Out) {
        let Asked { mut targets, time, .. } = asked;
        let there = out.there();
        targets.retain(|target| there.has(target));
        if targets.is_empty() {
            self.say(ARE_GONE, out);
            return;
        }
        let (until, mut replaced) = (time.map(|time| now + time), Vec::new());
        let began: io::Result<()> = targets.iter().try_for_each(|target| {
            let bypass = out.id();
            out.records(&Row::Began { bypass, target, time })?;
            let mark = Mark {
                id: bypass,
                target: target.clone(),
                begun: now,
                until,
                calls: 0,
                earlier: 0,
                has_begun: false,
                shows: Showed::NotSince(now),
                file: out.record_file(),
            };
            replaced.extend(self.mode.marks.add(mark));
            Ok(())
        });
        match &began {
            Ok(()) => self.tells(targets.iter(), now, out),
            Err(error) => self.loses_record(error, now, out),
        }
        for mark in &replaced {
            drop(out.records(&ended(End::Replaced, mark)));
        }
        if began.is_err() {
            return;
        }
        self.mode.says = now + SAYS_AGAIN;
        let says = format!(
            "From now on everything is allowed {}, {}. Type `off` to end it. What it lets through \
             is on record in “{}”.",
            whom(&targets.iter().collect::<Vec<_>>()),
            lasts(time),
            out.record_file()
        );
        self.say(&says, out);
    }

    /// Ends what is over, and shows what goes on.
    pub(super) fn watches(&mut self, now: Duration, out: &mut impl Out) {
        if !self.mode.is_on() {
            return;
        }
        let mut there = None;
        let mut over = Vec::new();
        for mark in self.mode.marks.iter() {
            let why = if self.nobody {
                End::Nobody
            } else if mark.is_over(now) {
                End::Time
            } else {
                match out.shown(&mark.target.machine, mark.id) {
                    Shows::Yes | Shows::NotYet => continue,
                    Shows::TooOld => End::TooOld,
                    // That computer may count a little faster, and this terminal may have stood
                    // still.
                    Shows::No if mark.is_over(out.now() + NEAR) => End::Time,
                    Shows::No => why_over(mark, there.get_or_insert_with(|| out.there())),
                }
            };
            over.push((mark.id, why));
        }
        self.ends_marks(&over, now, out);
        self.tells_of_late_ones(now, out);
        if self.mode.is_on() && self.mode.says <= now {
            self.mode.says = now + SAYS_AGAIN;
            if let Some(words) = self.mode.marks.words_of_shown(now) {
                let calls = self.mode.marks.iter().map(Mark::all_calls).sum();
                let let_through = let_through(calls);
                let says = format!(
                    "Everything is still allowed {words}. {let_through} so far. Type `off` to end \
                     it."
                );
                self.say(&says, out);
            }
            let late = self.mode.marks.iter().filter(|mark| mark.shows == Showed::IsLate);
            for says in not_shown(&late.collect::<Vec<_>>()) {
                self.say(&says, out);
            }
        }
        self.mode.looks = now + LOOKS;
    }

    /// Says where nothing goes through by it for now, since nobody who types here would know.
    fn tells_of_late_ones(&mut self, now: Duration, out: &mut impl Out) {
        let mut late = Vec::new();
        for mark in self.mode.marks.iter_mut() {
            if out.shown(&mark.target.machine, mark.id) == Shows::Yes {
                (mark.has_begun, mark.shows) = (true, Showed::Now);
                continue;
            }
            let since = match mark.shows {
                Showed::Now => now,
                Showed::NotSince(since) => since,
                Showed::IsLate => continue,
            };
            mark.shows = Showed::NotSince(since);
            // Once it has begun, a connection that breaks is no news while nothing waits for it.
            let waits = |ask: &Ask| ask.stage == Stage::New && mark.target.is_of(&ask.request);
            if since + PATIENCE <= now && (!mark.has_begun || self.open.iter().any(waits)) {
                mark.shows = Showed::IsLate;
                late.push(&*mark);
            }
        }
        for says in not_shown(&late) {
            self.say(&says, out);
        }
    }

    /// Ends all of it for this reason, and says so.
    pub(super) fn ends_all(&mut self, why: End, now: Duration, out: &mut impl Out) {
        let all: Vec<_> = self.mode.marks.iter().map(|mark| (mark.id, why)).collect();
        self.ends_marks(&all, now, out);
    }

    /// Ends the marks of these ids, each for its reason, and says so.
    pub(super) fn ends_marks(
        &mut self,
        over: &[(BypassId, End)],
        now: Duration,
        out: &mut impl Out,
    ) {
        if over.is_empty() {
            return;
        }
        let may_run = self.may_still_run(over, width(out));
        let marks = self.mode.marks.end(over);
        // Before anything that takes time.
        self.tells(marks.iter().map(|(_, mark)| &mark.target), now, out);
        for (why, mark) in &marks {
            // It lets nothing more through, so this is all that a full disk leaves out.
            drop(out.records(&ended(*why, mark)));
        }
        let reasons: BTreeSet<_> = marks.iter().map(|(why, _)| *why).collect();
        for why in reasons {
            let these: Vec<_> =
                marks.iter().filter(|(other, _)| *other == why).map(|(_, mark)| mark).collect();
            let says = no_longer(why, &these, &out.record_file());
            self.say(&says, out);
        }
        if let Some(calls) = may_run {
            self.nobody |= !out.show(&calls);
        }
    }

    /// What the person reads of the calls that may still run once these marks are over, if there
    /// are any. A computer takes a yes by any mark that covers the agent there, and not only by the
    /// one that is on record for it.
    fn may_still_run(&self, over: &[(BypassId, End)], width: usize) -> Option<String> {
        let is_first =
            |mark: &&Mark| over.iter().any(|(id, why)| *id == mark.id && why.is_known_here_first());
        let is_one = |ask: &&Ask| {
            let mut first = self.mode.marks.iter().filter(is_first);
            ask.may_run() && first.any(|mark| mark.target.is_of(&ask.request))
        };
        let calls = self.open.iter().filter(is_one).map(|ask| (ask.who.as_str(), &ask.request));
        may_run(&calls.collect::<Vec<_>>(), width)
    }

    /// Puts it on record that the request at this place goes through by the mark `id`, unless a row
    /// says so. Where that fails, nothing does any more.
    pub(super) fn is_on_record(
        &mut self,
        at: usize,
        id: BypassId,
        now: Duration,
        out: &mut impl Out,
    ) -> bool {
        let Some(ask) = self.open.get_mut(at) else { return false };
        // Once, also when its yes has to go again, or by another mark in between.
        if !ask.on_record.contains(&id) {
            let row = Row::Allowed { bypass: id, request: &ask.request };
            if let Err(error) = out.records(&row) {
                self.loses_record(&error, now, out);
                return false;
            }
            self.mode.marks.counts(id);
        }
        // Those that are over never come back.
        let is_on = |by: &BypassId| self.mode.marks.iter().any(|mark| mark.id == *by);
        ask.on_record.retain(|by| *by != id && is_on(by));
        ask.on_record.push(id);
        self.mode.let_through = true;
        true
    }

    fn loses_record(&mut self, error: &io::Error, now: Duration, out: &mut impl Out) {
        let mut says = unwritten(error);
        if !self.mode.is_on() {
            says = format!("{says} {NOTHING_CHANGED}");
        }
        self.say(&says, out);
        self.ends_all(End::NoRecord, now, out);
    }

    /// Tells the computers of `targets` what is allowed there now.
    fn tells<'a>(
        &self,
        targets: impl Iterator<Item = &'a Target>,
        now: Duration,
        out: &mut impl Out,
    ) {
        let machines: BTreeSet<_> = targets.map(|target| &target.machine).collect();
        for machine in machines {
            out.allows(machine, self.mode.marks.of(machine, now));
        }
    }
}

/// Where nothing goes through by it for now: where it has not begun, and where it is not shown any
/// more. Gives no line for nowhere.
fn not_shown(marks: &[&Mark]) -> Vec<String> {
    let whom = |has_begun| {
        let these = marks.iter().filter(|mark| mark.has_begun == has_begun);
        let these: Vec<_> = these.map(|mark| &mark.target).collect();
        (!these.is_empty()).then(|| whom(&these))
    };
    let not_yet = whom(false).map(|whom| {
        format!("It has not begun {whom} yet. It begins once a window there shows it.")
    });
    let no_more = whom(true).map(|whom| {
        format!(
            "It rests {whom}, where nothing shows it just now, so you are asked again. It goes on \
             once a window there shows it."
        )
    });
    not_yet.into_iter().chain(no_more).collect()
}

/// Why it is over for `mark`, which its computer does not show, or not any more.
fn why_over(mark: &Mark, there: &There) -> End {
    if !there.computers.iter().any(|one| one.machine == mark.target.machine) {
        End::Unpaired
    } else if !there.has(&mark.target) {
        End::AgentEnded
    } else if mark.has_begun {
        End::There
    } else {
        End::NotShown
    }
}

const fn ended(why: End, mark: &Mark) -> Row<'_> {
    Row::Ended { bypass: mark.id, target: &mark.target, why, calls: mark.calls }
}

/// What the person reads when it is over for these.
fn no_longer(why: End, marks: &[&Mark], file: &str) -> String {
    let whom = whom(&marks.iter().map(|mark| &mark.target).collect::<Vec<_>>());
    let why = match why {
        End::TurnedOff | End::Replaced => ". What runs already goes on",
        End::Time => ": the time is over",
        End::There => {
            ": somebody ended it there, its window there stood still, or Eileen was started again there"
        }
        End::NotShown => {
            return format!(
                "It cannot begin {whom}, since nothing there would show it. Run `eileen mesh \
                 serve` in a window there, then type it here again."
            );
        }
        End::TooOld => {
            return format!(
                "It cannot begin {whom}, since the Eileen there is older and does not know it. \
                 Update it there."
            );
        }
        End::AgentEnded => ": no such agent runs there any more",
        End::Unpaired => ": this computer is not paired with it any more",
        End::NoRecord => ", since nobody could read later what ran",
        End::Nobody => ", since nobody could see or end it here",
        End::Stopped => ", since `eileen mesh serve` ends here",
    };
    let calls = marks.iter().map(|mark| mark.all_calls()).sum();
    // Each day has a file of its own.
    let these = marks.iter().filter(|mark| mark.all_calls() > 0);
    let first = these.map(|mark| mark.file.as_str()).min();
    let read = match first {
        None => String::new(),
        Some(first) if first == file => format!(", as “{file}” says"),
        Some(first) => format!(", as the files from “{first}” to “{file}” say"),
    };
    format!("Everything is no longer allowed {whom}{why}. {}{read}.", let_through(calls))
}

/// How much it let through.
fn let_through(calls: u32) -> String {
    match calls {
        0 => "It let nothing through".to_owned(),
        1 => "It let 1 call through".to_owned(),
        calls => format!("It let {calls} calls through"),
    }
}

/// That a row could not be written.
fn unwritten(error: &io::Error) -> String {
    format!("Eileen could not write down what it lets through ({}).", error.kind())
}
