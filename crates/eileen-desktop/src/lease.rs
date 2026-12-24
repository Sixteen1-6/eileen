//! The foreground lease (BUILD.md section 2.6, "The user's hands always win"): how a job borrows
//! the screen for a phase of work, and how the user's own hands take it back.
//!
//! The backend asks [`Lease::poll`] before each event, whenever Raw Input reports the user's hands
//! and when the time it gave has come. What the job does first is to bring its window to the front,
//! and [`Lease::used`] notes that like each event, because the window it took the place of is the
//! one that comes back. Then [`crate::guard`] checks the window and the point before each event.
//! When it finds another window in front, the lease ends ([`EndReason::FocusMoved`]).
//!
//! # From the first question to the end
//!
//! 1. **Opening.** A job asks for the screen once per phase, with an estimate ([`Lease::open`]).
//!    When the user has been off the mouse and the keyboard for `desktop.lease_idle_s`, Eileen
//!    says so and counts down [`COUNTDOWN`]. Otherwise it asks. It asks as well while they present,
//!    record or watch something in full screen, because then still hands do not mean that nobody
//!    is there.
//! 2. **Nobody is asked twice.** After a "no" the job gets no lease until the user speaks to it
//!    again, and neither does one that gave its lease up while they had the screen. After a
//!    question without an answer it gets none while they work.
//! 3. **The hands come off first.** After a yes, the hand that clicked it is still on the mouse,
//!    and someone who said it may be finishing a sentence. So the first event waits until they
//!    have been off for [`COUNTDOWN`], and after "continue" for [`RESUME_IDLE`].
//! 4. **The hands win.** From the announcement or the first event on, any input of the user's own
//!    pauses the job until they say "continue". The lease then has the time that it had left. So no
//!    event is ever sent within [`COUNTDOWN`] of the user's own input.
//! 5. **Handing back.** When the lease is over, the window that was in front comes back and Eileen
//!    says so ([`Lease::hand_back`]). A window that someone else brought to the front stays there,
//!    and so does a cursor that the user moved. Once they took over, nothing is moved any more: a
//!    cursor that jumps under a hand on the mouse drags, or takes the second click elsewhere.
//!
//! Every line is Eileen's own. It names the worker by its route and gives the estimate. What the
//! phase is for is the worker's text, so it is left out.

use std::time::Duration;

use eileen_contracts::bus::BusEvent;
use eileen_contracts::desktop::{Point, PresentationState, WindowRef};
use eileen_contracts::ids::{JobId, MonoTime};
use eileen_contracts::jobs::Route;

use crate::show::presents;

/// The countdown before the first event.
pub const COUNTDOWN: Duration = Duration::from_secs(3);

/// How long the user's hands have to be off before a lease goes on after "continue".
pub const RESUME_IDLE: Duration = Duration::from_secs(5);

/// How long a question waits for its answer, and after a yes the lease for the hands to come off.
pub const PATIENCE: Duration = Duration::from_secs(30);

/// The shortest lease, whatever the job estimates.
pub const SHORTEST: Duration = Duration::from_secs(5);

/// The longest lease, whatever the job estimates. A phase that takes longer asks again.
pub const LONGEST: Duration = Duration::from_mins(10);

/// The line when the screen is the user's again.
pub const HAND_BACK_LINE: &str = "Your screen's back.";

/// The line when Windows does not bring the window to the front.
pub const REFUSED_LINE: &str =
    "Windows refused to switch windows, so I stopped. Your screen's back.";

const NANOS_PER_SECOND: u64 = 1_000_000_000;

/// What Raw Input says about the user's own hands. A server that cannot tell them from the input
/// it sends itself takes no lease.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hands {
    /// When they last did something. When they have not since the server started, its start.
    pub last_input: MonoTime,
    /// Whether they hold a key or a button down.
    pub is_held: bool,
}

impl Hands {
    /// Their last input at `now`: a key that is held counts all the time.
    const fn input(self, now: MonoTime) -> MonoTime {
        if self.is_held { now } else { self.last_input }
    }
}

/// A job's request for the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LeaseRequest {
    /// The job.
    pub job: JobId,
    /// The worker's route, which names it.
    pub route: Route,
    /// How long the phase should take, by the job's estimate.
    pub estimate: Duration,
    /// How the job's last lease ended, since the user last spoke to it. The core keeps it with the
    /// job: this process may restart, and must not forget a "no".
    pub last_end: Option<EndReason>,
}

/// What a lease opens into.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Conditions {
    /// The user's hands.
    pub hands: Hands,
    /// How long they have to be off for Eileen not to ask: `desktop.lease_idle_s`.
    pub idle_needed: Duration,
    /// Whether the user is in a call, or `None` when that could not be read.
    pub call: Option<bool>,
    /// Whether they present, record or watch something, or `None` when that could not be read.
    pub presentation: Option<PresentationState>,
}

/// How a line reaches the user's ears. The HUD shows it in any case.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sound {
    /// Eileen says it.
    Spoken,
    /// An earcon, because the user is talking.
    Earcon,
    /// None, because the user is in a call.
    Silent,
}

/// A line for the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// The words.
    pub text: String,
    /// How it sounds.
    pub sound: Sound,
}

/// How a lease opens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Opening {
    /// With a question.
    Ask(Line),
    /// With an announcement and the countdown.
    Announce(Line),
}

/// Why a job does not get the screen, and the user is not asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum NotNow {
    /// They said no.
    #[error("the user said no to this; do not try again until they say so")]
    Refused,
    /// They took the screen back, and have not said "continue".
    #[error("the user took the screen back: do not try again until they say \"continue\"")]
    TakenOver,
    /// They work, and did not answer the last question.
    #[error("the user is working and has not answered: do what needs no screen, and try later")]
    Busy,
}

/// What the job does now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// It sends its next event. The lease ends at this time: ask again then, also when there is
    /// nothing to send, so that the user gets the screen back in time.
    Go(MonoTime),
    /// It waits: ask again at this time, and when the user says or does something before.
    Wait(MonoTime),
    /// It stops, because the user has the screen. It lets go of every key and button that it
    /// holds, and of the input lock.
    Paused,
    /// The lease is over.
    Ended(EndReason),
}

/// Why a lease ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndReason {
    /// The phase is done.
    Done,
    /// The time is up.
    Expired,
    /// Another window came to the front.
    FocusMoved,
    /// Windows did not bring the window to the front.
    ForegroundRefused,
    /// The user said no, or "stop".
    Denied,
    /// The user did not answer the question.
    Unanswered,
    /// It ended for another reason while the user had the screen and had not said "continue".
    TakenOver,
}

/// The cursor and the window in front.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Screen {
    /// The cursor.
    pub cursor: Point,
    /// The window in front.
    pub front: Option<WindowRef>,
}

/// How the user gets the screen back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandBack {
    /// The window to bring to the front, if it is still open.
    pub front: Option<WindowRef>,
    /// Where to put the cursor.
    pub cursor: Option<Point>,
    /// What Eileen says.
    pub line: Line,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// The question is open until then.
    Asking { until: MonoTime },
    /// The first event can go then. Until then the user's hands stop it.
    Counting { first: MonoTime },
    /// The user said yes at `since`. The first event can go once their hands have been off for
    /// `rest`.
    Settling { since: MonoTime, rest: Duration },
    /// Events go until then.
    Running { until: MonoTime },
    /// The user has the screen.
    Paused,
    /// It is over.
    Ended(EndReason),
}

/// A job's lease on the screen. A job has one at a time: a paused one stays its lease until the
/// user says "continue" or the job ends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lease {
    job: JobId,
    phase: Phase,
    /// How long events can go for, from the next first one.
    left: Duration,
    /// The user's last input that the lease knows of.
    last_input: MonoTime,
    /// The screen before the job first did something, and after the last thing it did.
    screens: Option<(Screen, Screen)>,
    /// Whether the user took over, and has not said "continue" since.
    is_users: bool,
}

impl Lease {
    /// Opens a lease at `now`.
    ///
    /// # Errors
    ///
    /// [`NotNow`] when the user is not to be asked again.
    pub fn open(
        now: MonoTime,
        request: LeaseRequest,
        conditions: Conditions,
    ) -> Result<(Self, Opening), NotNow> {
        let Conditions { hands, idle_needed, call, presentation } = conditions;
        let is_idle = now >= after(hands.input(now), idle_needed);
        let is_away = is_idle && presentation.is_some_and(|state| !presents(state));
        match request.last_end {
            Some(EndReason::Denied) => return Err(NotNow::Refused),
            Some(EndReason::TakenOver) => return Err(NotNow::TakenOver),
            Some(EndReason::Unanswered) if !is_away => return Err(NotNow::Busy),
            _ => {}
        }
        let estimate = request.estimate.clamp(SHORTEST, LONGEST);
        let (who, how_long) = (request.route.display_name(), duration_words(estimate));
        let line = |text| Line { text, sound: sound(call, false) };
        let (phase, opening) = if is_away {
            let text = format!("{who} is using the screen for {how_long}; move the mouse to stop.");
            (Phase::Counting { first: after(now, COUNTDOWN) }, Opening::Announce(line(text)))
        } else {
            let text = format!("May {who} use the screen for {how_long}?");
            (Phase::Asking { until: after(now, PATIENCE) }, Opening::Ask(line(text)))
        };
        let lease = Self {
            job: request.job,
            phase,
            left: estimate,
            last_input: hands.input(now),
            screens: None,
            is_users: false,
        };
        Ok((lease, opening))
    }

    /// The user said yes to the question, or "continue" after they took over. Returns whether the
    /// lease was waiting for that. When they clicked it, `hands` has that click.
    pub fn granted(&mut self, now: MonoTime, hands: Hands) -> bool {
        self.advance(now);
        let rest = match self.phase {
            Phase::Asking { .. } => COUNTDOWN,
            Phase::Paused => RESUME_IDLE,
            Phase::Counting { .. }
            | Phase::Settling { .. }
            | Phase::Running { .. }
            | Phase::Ended(_) => return false,
        };
        self.phase = Phase::Settling { since: now, rest };
        self.last_input = self.last_input.max(hands.input(now));
        self.screens = None;
        self.is_users = false;
        true
    }

    /// What the job does at `now`.
    pub fn poll(&mut self, now: MonoTime, hands: Hands) -> Step {
        let input = hands.input(now);
        if input > self.last_input {
            self.advance(input);
            self.last_input = input;
            let until = match self.phase {
                Phase::Counting { first } => Some(after(first, self.left)),
                Phase::Running { until } => Some(until),
                Phase::Asking { .. } | Phase::Settling { .. } | Phase::Paused => None,
                // The time was up before, and nobody has given the screen back yet.
                Phase::Ended(_) => {
                    self.is_users = true;
                    None
                }
            };
            if let Some(until) = until {
                self.left = self.left.min(Duration::from_nanos(until.0.saturating_sub(input.0)));
                self.pause();
            }
        }
        self.advance(now);
        match self.phase {
            Phase::Asking { until } => Step::Wait(until),
            Phase::Counting { first } => Step::Wait(first),
            Phase::Settling { since, rest } => Step::Wait(self.settled(since, rest)),
            Phase::Running { until } => Step::Go(until),
            Phase::Paused => Step::Paused,
            Phase::Ended(reason) => Step::Ended(reason),
        }
    }

    /// Moves on to the phase of this time, when the user's hands have stayed off since
    /// `last_input`.
    fn advance(&mut self, now: MonoTime) {
        let first = match self.phase {
            Phase::Counting { first } => Some(first),
            Phase::Settling { since, rest } => Some(self.settled(since, rest)),
            Phase::Asking { .. } | Phase::Running { .. } | Phase::Paused | Phase::Ended(_) => None,
        };
        if let Some(first) = first.filter(|first| now >= *first) {
            self.phase = Phase::Running { until: after(first, self.left) };
        }
        match self.phase {
            Phase::Asking { until } if now >= until => {
                self.phase = Phase::Ended(EndReason::Unanswered);
            }
            Phase::Running { until } if now >= until => {
                self.phase = Phase::Ended(EndReason::Expired);
            }
            Phase::Settling { since, .. } if now >= after(since, PATIENCE) => self.pause(),
            Phase::Asking { .. }
            | Phase::Counting { .. }
            | Phase::Settling { .. }
            | Phase::Running { .. }
            | Phase::Paused
            | Phase::Ended(_) => {}
        }
    }

    /// When the hands have been off for `rest`, the yes at `since` at the soonest.
    fn settled(&self, since: MonoTime, rest: Duration) -> MonoTime {
        since.max(after(self.last_input, rest))
    }

    const fn pause(&mut self) {
        self.phase = Phase::Paused;
        self.is_users = true;
    }

    /// Notes that the job brought its window to the front or sent an event, with the screen right
    /// before and right after it.
    pub fn used(&mut self, before: Screen, after: Screen) {
        self.screens = Some((self.screens.map_or(before, |(first, _)| first), after));
    }

    /// Ends the lease. Returns whether it was open. The end of a paused one is
    /// [`EndReason::TakenOver`], whatever the job says, unless the user said no.
    pub fn end(&mut self, reason: EndReason) -> bool {
        let is_open = !matches!(self.phase, Phase::Ended(_));
        if is_open {
            let is_no = reason == EndReason::Denied;
            let reason = if self.is_users && !is_no { EndReason::TakenOver } else { reason };
            self.phase = Phase::Ended(reason);
        }
        is_open
    }

    /// What the HUD shows: the seconds to the first event, then those that are left, or that the
    /// user took over.
    #[must_use]
    pub fn hud(&self, now: MonoTime) -> Option<BusEvent> {
        let until = match self.phase {
            Phase::Counting { first } => first,
            Phase::Settling { since, rest } => self.settled(since, rest),
            Phase::Running { until } => until,
            Phase::Paused => return Some(BusEvent::UserTookOver { job: self.job }),
            Phase::Asking { .. } | Phase::Ended(_) => return None,
        };
        let seconds = until.0.saturating_sub(now.0).div_ceil(NANOS_PER_SECOND);
        let seconds_left = u16::try_from(seconds).unwrap_or(u16::MAX);
        Some(BusEvent::ForegroundLease { job: self.job, seconds_left })
    }

    /// How the user gets the screen back once the lease is over, from the screen as it is now, or
    /// `None` when the job did not use it or the user has taken it back already.
    #[must_use]
    pub fn hand_back(&self, now: Screen, call: Option<bool>, is_talking: bool) -> Option<HandBack> {
        let Phase::Ended(reason) = self.phase else { return None };
        if self.is_users {
            return None;
        }
        let is_refused = reason == EndReason::ForegroundRefused;
        let text = if is_refused { REFUSED_LINE } else { HAND_BACK_LINE };
        let line = Line { text: text.to_owned(), sound: sound(call, is_talking) };
        let Some((before, after)) = self.screens else {
            return is_refused.then_some(HandBack { front: None, cursor: None, line });
        };
        let app = after.front.map(|window| window.pid);
        let is_free = now.front.is_none_or(|front| app == Some(front.pid));
        let front = before.front.filter(|front| is_free && now.front != Some(*front));
        let cursor = (now.cursor == after.cursor).then_some(before.cursor);
        Some(HandBack { front, cursor, line })
    }
}

/// How a line sounds. When nobody knows whether the user is in a call, it makes no sound.
const fn sound(call: Option<bool>, is_talking: bool) -> Sound {
    match call {
        Some(false) if is_talking => Sound::Earcon,
        Some(false) => Sound::Spoken,
        Some(true) | None => Sound::Silent,
    }
}

/// An estimate as Eileen says it.
fn duration_words(estimate: Duration) -> String {
    let seconds = estimate.as_secs();
    match seconds {
        0..20 => "a few seconds".to_owned(),
        20..45 => "about 30 seconds".to_owned(),
        45..90 => "about a minute".to_owned(),
        _ => format!("about {} minutes", (seconds + 30) / 60),
    }
}

fn after(time: MonoTime, duration: Duration) -> MonoTime {
    let nanos = u64::try_from(duration.as_nanos()).unwrap_or(u64::MAX);
    MonoTime(time.0.saturating_add(nanos))
}

#[cfg(test)]
mod tests;
