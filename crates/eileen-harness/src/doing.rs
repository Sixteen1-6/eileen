//! What each Claude session is doing: the turn a brain is in, or the job a worker has. The
//! dispatcher asks it for the origin of every tool call (section 2.12), since a session's shim
//! cannot be trusted to say it, and the harness knows: it wrote the turn or the job to the
//! process, and reads the turn's end from it.
//!
//! - A brain's turn is known from just before its line is written until the CLI's own `result`
//!   for it has been read.
//! - From the moment the core no longer wants a turn, which is before its interrupt is written,
//!   the turn has no origin. The next one gets an origin only once every turn before it has
//!   ended, so a call left over from an interrupted turn is refused until then.
//! - After that its own id refuses it: a call whose id was read in another turn than the one the
//!   brain is in has no origin. The CLI writes a call's `tool_use` block before the `result` of
//!   its turn, so an ended turn's ids are known here when the next turn's calls are first
//!   accepted, and nothing waits. That order is recorded for completed turns, not yet for an
//!   interrupted one (WP3 acceptance 3 records it). A block read between turns is no later
//!   turn's either; one read once the next turn was sent ends the brain, which starts afresh.
//! - A call with an id not read here, or with none, is the current turn's. The first is mostly a
//!   call that came sooner through the shim than its block did through the CLI's output. So an
//!   id can take an origin from a call, never give one.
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

/// The most tool use ids kept for one brain, the newest ones. A call left over from a turn is
/// among the last few it made: the CLI runs only some at once.
const CALLS: usize = 256;

/// The longest id kept. The vendor's are about 30 bytes; the bound is for its untrusted output.
const ID_BYTES: usize = 128;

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
    /// A brain's turns.
    Turns(Turns),
    /// A worker's job.
    Job(JobId, Route),
}

#[derive(Default)]
struct Turns {
    /// Those written and not ended, in the order the CLI answers them.
    sent: VecDeque<Turn>,
    /// The tool use ids read so far, oldest first, each with the turn it was read in; `None` is
    /// between turns, so no turn's that still runs.
    calls: VecDeque<(String, Option<TurnId>)>,
}

struct Turn {
    id: TurnId,
    authority: TurnAuthority,
    interrupted: bool,
}

impl Doing {
    /// The origin of a call `session` makes now, whose tool use id is `call`; `None` when it is
    /// doing nothing, from a turn's interrupt until that turn has ended, and for a call of an
    /// earlier turn.
    #[must_use]
    pub fn origin(&self, session: WorkerSessionId, call: Option<&str>) -> Option<CallOrigin> {
        match self.lock().get(&session)? {
            Work::Idle => None,
            Work::Turns(turns) => {
                let made_in = |id| turns.calls.iter().find(|(known, _)| known == id);
                let made_in = call.and_then(made_in).map(|(_, turn)| *turn);
                turns
                    .sent
                    .front()
                    .filter(|turn| {
                        !turn.interrupted && made_in.is_none_or(|made| made == Some(turn.id))
                    })
                    .map(|turn| CallOrigin::Brain { turn: turn.id, authority: turn.authority })
            }
            Work::Job(job, route) => Some(CallOrigin::Worker { job: *job, session, route: *route }),
        }
    }

    /// The `tool_use` block of the brain `session`'s call `id` was read in `turn`, or between
    /// turns. The driver says so as it reads, before it can report the turn's end.
    pub(crate) fn called(&self, session: WorkerSessionId, turn: Option<TurnId>, id: &str) {
        if !(1..=ID_BYTES).contains(&id.len()) {
            return;
        }
        if let Some(Work::Turns(turns)) = self.lock().get_mut(&session) {
            if turns.calls.len() >= CALLS {
                turns.calls.pop_front();
            }
            turns.calls.push_back((id.to_owned(), turn));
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
            Work::Turns(turns) => turns.sent.push_back(turn),
            Work::Idle | Work::Job(..) => {
                *work = Work::Turns(Turns { sent: VecDeque::from([turn]), ..Turns::default() });
            }
        });
    }

    /// The core wants none of the turns sent so far any more, so each is interrupted as soon as
    /// the brain can take it.
    pub(crate) fn interrupted(&self) {
        self.change(|work| {
            if let Work::Turns(turns) = work {
                for turn in &mut turns.sent {
                    turn.interrupted = true;
                }
            }
        });
    }

    /// The brain has reported the end of `turn`, or never took it.
    pub(crate) fn ended(&self, turn: TurnId) {
        self.change(|work| {
            if let Work::Turns(turns) = work {
                turns.sent.retain(|sent| sent.id != turn);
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

    use super::{CALLS, Doing, ID_BYTES};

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
        assert_eq!(doing.origin(session(1), None), None, "not running");
        let entry = doing.enter(session(1));
        assert_eq!(doing.origin(session(1), None), None, "running and idle");
        entry.turn(turn(1), TurnAuthority::Addressed);
        assert_eq!(doing.origin(session(1), None), Some(brain(1, TurnAuthority::Addressed)));
        assert_eq!(doing.origin(session(2), None), None, "no other session's");
        entry.ended(turn(1));
        assert_eq!(doing.origin(session(1), None), None, "between turns");
        entry.turn(turn(2), TurnAuthority::Ambient);
        assert_eq!(doing.origin(session(1), None), Some(brain(2, TurnAuthority::Ambient)));
        drop(entry);
        assert_eq!(doing.origin(session(1), None), None, "gone with its task");
    }

    #[test]
    fn a_call_left_from_an_interrupted_turn_never_gets_the_next_turns_authority() {
        let doing = Doing::default();
        let entry = doing.enter(session(1));
        entry.turn(turn(1), TurnAuthority::Ambient);
        entry.interrupted();
        assert_eq!(doing.origin(session(1), None), None, "from the interrupt on");
        entry.turn(turn(2), TurnAuthority::Addressed);
        assert_eq!(doing.origin(session(1), None), None, "even with the next turn sent");
        entry.ended(turn(1));
        assert_eq!(doing.origin(session(1), None), Some(brain(2, TurnAuthority::Addressed)));
    }

    #[test]
    fn a_call_of_an_ended_turn_is_refused_by_its_id_and_one_not_read_yet_is_the_current_turns() {
        let doing = Doing::default();
        doing.called(session(1), Some(turn(1)), "toolu_0");
        let entry = doing.enter(session(1));
        entry.turn(turn(1), TurnAuthority::Ambient);
        doing.called(session(1), Some(turn(1)), "toolu_1");
        assert_eq!(
            doing.origin(session(1), Some("toolu_1")),
            Some(brain(1, TurnAuthority::Ambient)),
            "while its turn runs"
        );
        entry.interrupted();
        entry.turn(turn(2), TurnAuthority::Addressed);
        entry.ended(turn(1));
        assert_eq!(doing.origin(session(1), Some("toolu_1")), None, "read after its turn's end");
        let second = Some(brain(2, TurnAuthority::Addressed));
        assert_eq!(doing.origin(session(1), Some("toolu_2")), second, "sooner than its block");
        doing.called(session(1), Some(turn(2)), "toolu_2");
        assert_eq!(doing.origin(session(1), Some("toolu_2")), second, "and after it");
        assert_eq!(doing.origin(session(1), Some("toolu_1")), None, "still");
        let unknown = doing.origin(session(1), Some("toolu_0"));
        assert_eq!(unknown, second, "nothing is kept for a session that is not running");
    }

    #[test]
    fn the_newest_ids_are_kept_and_no_overlong_one() {
        let doing = Doing::default();
        let entry = doing.enter(session(1));
        entry.turn(turn(1), TurnAuthority::Ambient);
        for n in 0..=CALLS {
            doing.called(session(1), Some(turn(1)), &format!("toolu_{n}"));
        }
        doing.called(session(1), Some(turn(1)), &"x".repeat(ID_BYTES + 1));
        doing.called(session(1), Some(turn(1)), "");
        entry.ended(turn(1));
        entry.turn(turn(2), TurnAuthority::Addressed);
        let of_turn_two = |id: &str| doing.origin(session(1), Some(id)).is_some();
        assert!(!of_turn_two(&format!("toolu_{CALLS}")), "the newest");
        assert!(!of_turn_two("toolu_1"), "the oldest kept");
        assert!(of_turn_two("toolu_0"), "one more than fits pushes out the oldest");
    }

    #[test]
    fn an_interrupt_covers_every_turn_sent_before_it_and_none_after() {
        let doing = Doing::default();
        let entry = doing.enter(session(1));
        entry.interrupted();
        entry.turn(turn(1), TurnAuthority::Addressed);
        assert_eq!(
            doing.origin(session(1), None),
            Some(brain(1, TurnAuthority::Addressed)),
            "sent after"
        );
        entry.interrupted();
        entry.turn(turn(2), TurnAuthority::Addressed);
        entry.interrupted();
        entry.ended(turn(1));
        assert_eq!(doing.origin(session(1), None), None, "the replacement was interrupted too");
        entry.ended(turn(2));
        entry.turn(turn(3), TurnAuthority::Addressed);
        assert_eq!(doing.origin(session(1), None), Some(brain(3, TurnAuthority::Addressed)));
    }

    #[test]
    fn a_turn_the_brain_refused_leaves_the_one_in_progress() {
        let doing = Doing::default();
        let entry = doing.enter(session(1));
        entry.turn(turn(1), TurnAuthority::Addressed);
        entry.turn(turn(2), TurnAuthority::Ambient);
        entry.ended(turn(2));
        assert_eq!(doing.origin(session(1), None), Some(brain(1, TurnAuthority::Addressed)));
    }

    #[test]
    fn a_workers_calls_belong_to_its_job_through_an_interrupt_until_it_is_idle() {
        let doing = Doing::default();
        let entry = doing.enter(session(1));
        let job = JobId::from_parts(AT, 7);
        entry.job(job, Route::CLAUDE);
        let origin = Some(CallOrigin::Worker { job, session: session(1), route: Route::CLAUDE });
        assert_eq!(doing.origin(session(1), None), origin);
        doing.called(session(1), None, "toolu_1");
        assert_eq!(doing.origin(session(1), Some("toolu_1")), origin, "whatever the call's id");
        entry.job(JobId::from_parts(AT, 8), Route::CLAUDE);
        assert_eq!(doing.origin(session(1), None), origin, "a second bind is refused");
        entry.interrupted();
        assert_eq!(doing.origin(session(1), None), origin, "the same job goes on");
        entry.idle();
        assert_eq!(doing.origin(session(1), None), None);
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
