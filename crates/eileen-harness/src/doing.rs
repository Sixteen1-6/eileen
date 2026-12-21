//! What each Claude session is doing: the turn a brain is in, or the job a worker has. The
//! dispatcher asks it for the origin of every tool call (section 2.12), since a session's shim
//! cannot be trusted to say it, and the harness knows: it wrote the turn or the job to the
//! process, and reads the turn's end from it.
//!
//! - A brain's turn is known from just before its line is written until the CLI's own `result`
//!   for it has been read.
//! - From the moment an interrupt is about to be written, no turn sent before it has an origin.
//!   A turn sent after it gets one only once every turn before it has ended, so a call left over
//!   from an interrupted turn is refused until then. One limit is left: a call that turn made
//!   just before its `result` may be read from the shim's pipe after the `result` was read
//!   here, and is then taken for the next turn's. Only the call's own tool use id can tell
//!   them apart, and the dispatcher does not carry it yet.
//! - A worker has its job from its `Bind` until it is cancelled or its process ends. An interrupt
//!   changes nothing: what it was doing and what it does next are the same job.
//! - A session that is not running is doing nothing: its entry goes with the task that drives
//!   it, aborted or not. One task at a time drives a session: the component refuses a start for
//!   one that still runs, and every brain process has an id of its own.
//!
//! Every read and write is one short lock, never held across a wait.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use eileen_contracts::ids::{JobId, TurnId, WorkerSessionId};
use eileen_contracts::jobs::{CallOrigin, Route, TurnAuthority};

/// What every running session is doing. A clone is the same record: the composition root gives
/// one to the harness ([`crate::HarnessConfig::doing`]) and answers the dispatcher from another.
#[derive(Clone, Default)]
pub struct Doing(Arc<Mutex<BTreeMap<WorkerSessionId, Work>>>);

/// One session's work.
#[derive(Default)]
enum Work {
    /// Nothing yet, or nothing any more.
    #[default]
    Idle,
    /// A brain's turns written and not ended, in the order the CLI answers them.
    Turns(VecDeque<Turn>),
    /// A worker's job.
    Job(JobId, Route),
}

struct Turn {
    id: TurnId,
    authority: TurnAuthority,
    interrupted: bool,
}

impl Doing {
    /// The origin of a call `session` makes now; `None` when it is doing nothing, and from a
    /// turn's interrupt until that turn has ended.
    #[must_use]
    pub fn origin(&self, session: WorkerSessionId) -> Option<CallOrigin> {
        match self.lock().get(&session)? {
            Work::Idle => None,
            Work::Turns(turns) => turns
                .front()
                .filter(|turn| !turn.interrupted)
                .map(|turn| CallOrigin::Brain { turn: turn.id, authority: turn.authority }),
            Work::Job(job, route) => Some(CallOrigin::Worker { job: *job, session, route: *route }),
        }
    }

    /// Records `session` as running and idle, until the entry is dropped.
    pub(crate) fn enter(&self, session: WorkerSessionId) -> Entry {
        self.lock().insert(session, Work::Idle);
        Entry { doing: self.clone(), session }
    }

    fn lock(&self) -> MutexGuard<'_, BTreeMap<WorkerSessionId, Work>> {
        // No writer can panic part way through a change.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Prints none of the sessions.
impl std::fmt::Debug for Doing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Doing").finish_non_exhaustive()
    }
}

/// The same record, not an equal one.
impl PartialEq for Doing {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for Doing {}

/// One running session's place in the record, held by the task that drives it.
pub(crate) struct Entry {
    doing: Doing,
    session: WorkerSessionId,
}

impl Entry {
    /// `turn` is about to be written to the brain.
    pub(crate) fn turn(&self, id: TurnId, authority: TurnAuthority) {
        let turn = Turn { id, authority, interrupted: false };
        self.change(|work| match work {
            Work::Turns(turns) => turns.push_back(turn),
            Work::Idle | Work::Job(..) => *work = Work::Turns(VecDeque::from([turn])),
        });
    }

    /// An interrupt is about to be written to the brain: it covers every turn sent so far.
    pub(crate) fn interrupted(&self) {
        self.change(|work| {
            if let Work::Turns(turns) = work {
                for turn in turns {
                    turn.interrupted = true;
                }
            }
        });
    }

    /// The brain has reported the end of `turn`, or never took it.
    pub(crate) fn ended(&self, turn: TurnId) {
        self.change(|work| {
            if let Work::Turns(turns) = work {
                turns.retain(|sent| sent.id != turn);
            }
        });
    }

    /// `job` is about to be bound to the worker. A worker that has a job keeps it: its driver
    /// refuses another.
    pub(crate) fn job(&self, job: JobId, route: Route) {
        self.change(|work| {
            if !matches!(work, Work::Job(..)) {
                *work = Work::Job(job, route);
            }
        });
    }

    /// The session has no turn and no job any more.
    pub(crate) fn idle(&self) {
        self.change(|work| *work = Work::Idle);
    }

    fn change(&self, change: impl FnOnce(&mut Work)) {
        change(self.doing.lock().entry(self.session).or_default());
    }
}

impl Drop for Entry {
    fn drop(&mut self) {
        self.doing.lock().remove(&self.session);
    }
}

#[cfg(test)]
mod tests {
    use eileen_contracts::ids::{JobId, TurnId, WorkerSessionId};
    use eileen_contracts::jobs::{CallOrigin, Route, TurnAuthority};

    use super::Doing;

    const AT: u64 = 1_790_000_000_000;

    fn session(n: u128) -> WorkerSessionId {
        WorkerSessionId::from_parts(AT, n)
    }

    fn turn(n: u128) -> TurnId {
        TurnId::from_parts(AT, n)
    }

    fn brain(n: u128, authority: TurnAuthority) -> CallOrigin {
        CallOrigin::Brain { turn: turn(n), authority }
    }

    #[test]
    fn a_brains_calls_belong_to_its_turn_until_the_turn_has_ended() {
        let doing = Doing::default();
        assert_eq!(doing.origin(session(1)), None, "not running");
        let entry = doing.enter(session(1));
        assert_eq!(doing.origin(session(1)), None, "running and idle");
        entry.turn(turn(1), TurnAuthority::Addressed);
        assert_eq!(doing.origin(session(1)), Some(brain(1, TurnAuthority::Addressed)));
        assert_eq!(doing.origin(session(2)), None, "no other session's");
        entry.ended(turn(1));
        assert_eq!(doing.origin(session(1)), None, "between turns");
        entry.turn(turn(2), TurnAuthority::Ambient);
        assert_eq!(doing.origin(session(1)), Some(brain(2, TurnAuthority::Ambient)));
        drop(entry);
        assert_eq!(doing.origin(session(1)), None, "gone with its task");
    }

    #[test]
    fn a_call_left_from_an_interrupted_turn_never_gets_the_next_turns_authority() {
        let doing = Doing::default();
        let entry = doing.enter(session(1));
        entry.turn(turn(1), TurnAuthority::Ambient);
        entry.interrupted();
        assert_eq!(doing.origin(session(1)), None, "from the interrupt on");
        entry.turn(turn(2), TurnAuthority::Addressed);
        assert_eq!(doing.origin(session(1)), None, "even with the next turn sent");
        entry.ended(turn(1));
        assert_eq!(doing.origin(session(1)), Some(brain(2, TurnAuthority::Addressed)));
    }

    #[test]
    fn an_interrupt_covers_every_turn_sent_before_it_and_none_after() {
        let doing = Doing::default();
        let entry = doing.enter(session(1));
        entry.interrupted();
        entry.turn(turn(1), TurnAuthority::Addressed);
        assert_eq!(
            doing.origin(session(1)),
            Some(brain(1, TurnAuthority::Addressed)),
            "sent after"
        );
        entry.interrupted();
        entry.turn(turn(2), TurnAuthority::Addressed);
        entry.interrupted();
        entry.ended(turn(1));
        assert_eq!(doing.origin(session(1)), None, "the replacement was interrupted too");
        entry.ended(turn(2));
        entry.turn(turn(3), TurnAuthority::Addressed);
        assert_eq!(doing.origin(session(1)), Some(brain(3, TurnAuthority::Addressed)));
    }

    #[test]
    fn a_turn_the_brain_refused_leaves_the_one_in_progress() {
        let doing = Doing::default();
        let entry = doing.enter(session(1));
        entry.turn(turn(1), TurnAuthority::Addressed);
        entry.turn(turn(2), TurnAuthority::Ambient);
        entry.ended(turn(2));
        assert_eq!(doing.origin(session(1)), Some(brain(1, TurnAuthority::Addressed)));
    }

    #[test]
    fn a_workers_calls_belong_to_its_job_through_an_interrupt_until_it_is_idle() {
        let doing = Doing::default();
        let entry = doing.enter(session(1));
        let job = JobId::from_parts(AT, 7);
        entry.job(job, Route::Claude);
        let origin = Some(CallOrigin::Worker { job, session: session(1), route: Route::Claude });
        assert_eq!(doing.origin(session(1)), origin);
        entry.job(JobId::from_parts(AT, 8), Route::Claude);
        assert_eq!(doing.origin(session(1)), origin, "a second bind is refused");
        entry.interrupted();
        assert_eq!(doing.origin(session(1)), origin, "the same job goes on");
        entry.idle();
        assert_eq!(doing.origin(session(1)), None);
    }

    #[test]
    fn the_record_prints_no_session() {
        let doing = Doing::default();
        let _entry = doing.enter(session(1));
        assert_eq!(format!("{doing:?}"), "Doing { .. }");
        assert_eq!(doing, doing.clone(), "a clone is the same record");
        assert_ne!(doing, Doing::default(), "another record is not");
    }
}
