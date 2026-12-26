//! Calls to the model that get no answer though the brain or the worker runs (the faults
//! [`crate::faults::BRAIN_NO_ANSWER`] and [`crate::faults::WORKER_NO_ANSWER`]), told as the harness
//! tells them (BUILD.md section 3.3.8): a `Service` for each that fails, with how long the vendor's
//! CLI waits before it tries again, or with no wait when it gives up, and one with nothing failed
//! once a call gets through.

use eileen_contracts::core_io::Input;
use eileen_contracts::harness::{FailedCall, ServiceProblem};
use eileen_contracts::ids::WallTime;

use super::Due;

/// The CLI's first wait before it tries a call again, ms; each one after is twice as long, up to
/// the longest.
const FIRST_WAIT_MS: u32 = 500;
const LONGEST_WAIT_MS: u32 = 32_000;
/// How often it tries again before it gives up.
const TRIES: u32 = 10;
/// How long the harness lets a brain be silent before it ends it, ms.
const SILENCE_MS: u64 = 30_000;
/// When the limit of a drawn outage resets, from its start, us.
const RESETS_IN_US: i64 = 90 * 60 * 1_000_000;

/// How the calls of one turn fail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Outage {
    /// Why they get no answer.
    pub problem: ServiceProblem,
    /// What comes of it.
    pub then: Then,
    /// What of the answer comes before it.
    pub came: Came,
}

/// What of an answer has come when a call fails.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Came {
    /// Nothing yet.
    Nothing,
    /// Its first text and its tool calls, whole: the model goes on from there.
    FirstText,
    /// A sentence and the beginning of the next, to be said: the model gives all of it anew, in
    /// other words.
    Broken,
    /// The same, with the next one on the screen.
    BrokenOnScreen,
    /// Its first text and its tool calls, whole, and then as much of the next message as in
    /// `Broken`: the model gives that one anew. All of it if no tool is called, since then it is
    /// one message.
    BrokenAfterCalls,
}

impl Came {
    /// The text that is lost with the call.
    pub(super) const fn lost(self) -> &'static str {
        match self {
            Self::Nothing | Self::FirstText => "",
            Self::Broken | Self::BrokenAfterCalls => "That depends. Some would say ",
            Self::BrokenOnScreen => "That depends.\n---hud---\n| Some |\n| would s",
        }
    }

    /// Whether the first text of the answer comes before it and stays, when the answer `calls` a
    /// tool or not.
    pub(super) const fn has_first_text(self, calls: bool) -> bool {
        match self {
            Self::Nothing | Self::Broken | Self::BrokenOnScreen => false,
            Self::FirstText => true,
            Self::BrokenAfterCalls => calls,
        }
    }
}

/// What comes of a call that got no answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Then {
    /// So many tries fail, and the next one gets through.
    Passes(u32),
    /// So many tries fail, and nothing is heard of the next one until the turn ends in an error.
    Hangs(u32),
    /// Every try fails, until the CLI gives up.
    Lasts,
    /// The CLI gives up at once.
    GivenUp,
}

impl Outage {
    /// How many kinds a run draws from.
    pub(crate) const KINDS: u64 = 15;

    /// The kind `n` of an outage that starts at `now`.
    pub(crate) const fn kind(n: u64, now: WallTime) -> Self {
        use ServiceProblem::{Busy, LimitReached, Unreachable};
        let resets_at = Some(WallTime(now.0.saturating_add(RESETS_IN_US)));
        let (problem, then, came) = match n {
            0 => (Unreachable, Then::Passes(2), Came::Nothing),
            1 => (Unreachable, Then::Lasts, Came::Nothing),
            2 => (Unreachable, Then::Hangs(1), Came::Nothing),
            3 => (Unreachable, Then::Lasts, Came::FirstText),
            4 => (Unreachable, Then::GivenUp, Came::Nothing),
            5 => (Unreachable, Then::Passes(1), Came::Broken),
            6 => (Unreachable, Then::Passes(1), Came::BrokenOnScreen),
            7 => (Unreachable, Then::Passes(1), Came::BrokenAfterCalls),
            8 => (Busy, Then::Passes(4), Came::FirstText),
            9 => (Busy, Then::Lasts, Came::Nothing),
            10 => (Busy, Then::Hangs(3), Came::FirstText),
            11 => (Busy, Then::Lasts, Came::Broken),
            12 => (Busy, Then::Lasts, Came::BrokenAfterCalls),
            13 => (LimitReached { model_only: false, resets_at }, Then::GivenUp, Came::Nothing),
            _ => {
                (LimitReached { model_only: true, resets_at: None }, Then::GivenUp, Came::FirstText)
            }
        };
        Self { problem, then, came }
    }

    /// Schedules what is told of a turn's calls, the first of which fails at `at`, each as the
    /// input that `told` makes of it. `Ok` has when one gets through, and `Err` when the turn ends
    /// without that.
    pub(super) fn schedule(
        self,
        mut at: u64,
        told: impl Fn(Option<FailedCall>) -> Input,
        due: &mut Due,
    ) -> Result<u64, u64> {
        let Self { problem, then, .. } = self;
        let mut tell = |at, failed| due.schedule(at, told(failed));
        let tries = match then {
            Then::Passes(tries) | Then::Hangs(tries) => tries,
            Then::Lasts => TRIES,
            Then::GivenUp => 0,
        };
        let mut wait = FIRST_WAIT_MS;
        // The first call to fail takes with it what came of the answer.
        let mut starts_over = !self.came.lost().is_empty();
        for _ in 0..tries {
            tell(at, Some(FailedCall { problem, retry_in_ms: Some(wait), starts_over }));
            starts_over = false;
            at = at.saturating_add(u64::from(wait));
            wait = wait.saturating_mul(2).min(LONGEST_WAIT_MS);
        }
        match then {
            Then::Passes(_) => {
                tell(at, None);
                Ok(at)
            }
            Then::Hangs(_) => Err(at.saturating_add(SILENCE_MS)),
            Then::Lasts | Then::GivenUp => {
                tell(at, Some(FailedCall { problem, retry_in_ms: None, starts_over: false }));
                Err(at)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use eileen_contracts::core_io::Input;
    use eileen_contracts::harness::{
        BrainEvent, JobBinding, ServiceProblem, WorkerCmd, WorkerEvent,
    };
    use eileen_contracts::ids::{JobId, TraceCtx, TurnId, WallTime, WorkerSessionId};
    use eileen_contracts::jobs::{JobKind, TurnAuthority};

    use super::{Came, Outage, Then};
    use crate::parts::{Due, Sent, WorkerFault, Workers};

    /// A call: when it failed and how long the CLI waits, or when it got through.
    #[derive(Debug, Clone, PartialEq, Eq)]
    enum Call {
        Failed(u64, Option<u32>),
        Through(u64),
    }
    use Call::{Failed, Through};

    /// What is told of the calls of a turn whose first one fails at 1 s, and how that ends.
    fn told(then: Then) -> (Vec<Call>, Result<u64, u64>) {
        let turn = TurnId::from_parts(1, 1);
        let sent = Sent { number: 1, turn, authority: TurnAuthority::Addressed };
        let outage = Outage { problem: ServiceProblem::Busy, then, came: Came::Nothing };
        let mut due = Due::default();
        let end = outage.schedule(1_000, sent.calls(), &mut due);
        let mut calls = Vec::new();
        while let Some(at) = due.next_at() {
            if let Some(Input::Brain(BrainEvent::Service { failed, .. })) = due.pop(at) {
                calls.push(failed.map_or(Through(at), |call| Failed(at, call.retry_in_ms)));
            }
        }
        (calls, end)
    }

    #[test]
    fn a_call_is_tried_again_after_waits_that_double_up_to_32_seconds() {
        let first = || vec![Failed(1_000, Some(500)), Failed(1_500, Some(1_000))];
        let passes = [first(), vec![Through(2_500)]].concat();
        assert_eq!(told(Then::Passes(2)), (passes, Ok(2_500)));
        assert_eq!(told(Then::Hangs(2)), (first(), Err(32_500)), "30 s of silence");
        assert_eq!(told(Then::GivenUp), (vec![Failed(1_000, None)], Err(1_000)));
        let (calls, end) = told(Then::Lasts);
        let waits = calls.iter().map(|call| match call {
            Failed(_, wait) => *wait,
            Through(_) => Some(0),
        });
        let waits: Vec<_> = waits.collect();
        let long = [Some(32_000); 4];
        let short = [500, 1_000, 2_000, 4_000, 8_000, 16_000].map(Some);
        assert_eq!(waits, [&short[..], &long[..], &[None]].concat());
        assert_eq!((calls.last(), end), (Some(&Failed(160_500, None)), Err(160_500)));
    }

    /// What the session of a job that meets such an outage tells, until `interrupted_at` if given.
    fn job(then: Then, came: Came, interrupted_at: Option<u64>) -> Vec<(u64, &'static str)> {
        let outage = Outage { problem: ServiceProblem::Busy, then, came };
        let session = WorkerSessionId::from_parts(1, 1);
        let bind = WorkerCmd::Bind(JobBinding {
            job: JobId::from_parts(1, 1),
            kind: JobKind::General,
            task: "write the report".to_owned(),
            skill: None,
            inline_skill: None,
            facts: Vec::new(),
            trace: TraceCtx::default(),
        });
        let (mut workers, mut due) = (Workers::default(), Due::default());
        workers.command(0, session, &bind, WorkerFault::NoAnswer(outage), &mut due);
        let mut told = Vec::new();
        while let Some(at) = due.next_at() {
            if let Some(now) = interrupted_at.filter(|now| at > *now)
                && !told.contains(&(now, "interrupt"))
            {
                workers.command(now, session, &WorkerCmd::Interrupt, WorkerFault::None, &mut due);
                told.push((now, "interrupt"));
                continue;
            }
            let name = match due.pop(at) {
                Some(Input::Hook(..)) => "write",
                Some(Input::Worker(_, WorkerEvent::Init { .. })) => "init",
                Some(Input::Worker(_, WorkerEvent::Service { failed: Some(_) })) => "no answer",
                Some(Input::Worker(_, WorkerEvent::Service { failed: None })) => "through",
                Some(Input::Worker(_, WorkerEvent::TurnDone { is_error: true, .. })) => "failed",
                Some(Input::Worker(_, WorkerEvent::TurnDone { .. })) => "done",
                other => panic!("{other:?}"),
            };
            told.push((at, name));
        }
        told
    }

    #[test]
    fn a_jobs_work_waits_for_the_call_that_gets_through() {
        let first_call = [(100, "init"), (100, "no answer"), (600, "no answer")];
        let rest = [(1_600, "through"), (1_800, "write"), (2_700, "done")];
        assert_eq!(job(Then::Passes(2), Came::Nothing, None), [first_call, rest].concat());
        let after_its_write = [(100, "init"), (300, "write"), (300, "no answer")];
        let rest = [(800, "no answer"), (1_800, "through"), (2_700, "done")];
        assert_eq!(job(Then::Passes(2), Came::FirstText, None), [after_its_write, rest].concat());
        let given_up = [(100, "init"), (100, "no answer"), (100, "failed")];
        assert_eq!(job(Then::GivenUp, Came::Nothing, None), given_up);
        let given_up = [&after_its_write[..], &[(300, "failed")]].concat();
        assert_eq!(job(Then::GivenUp, Came::FirstText, None), given_up);
        let stopped = [&first_call[..], &[(700, "interrupt"), (750, "failed")]].concat();
        assert_eq!(
            job(Then::Lasts, Came::Nothing, Some(700)),
            stopped,
            "nothing more of that turn"
        );
    }

    /// What the invariants say of a question whose calls fail holds for no more than what is drawn.
    #[test]
    fn the_kinds_have_each_problem_before_an_answer_and_in_the_middle_of_one() {
        let kinds: Vec<_> = (0..Outage::KINDS).map(|n| Outage::kind(n, WallTime(0))).collect();
        for (n, kind) in kinds.iter().enumerate() {
            assert!(!kinds[..n].contains(kind), "{kind:?} is there twice");
        }
        let problem = |outage: &Outage| match outage.problem {
            ServiceProblem::LimitReached { .. } => 0,
            ServiceProblem::Unreachable => 1,
            ServiceProblem::Busy => 2,
        };
        let course = |outage: &Outage| match outage.then {
            Then::Passes(_) => 0,
            Then::Hangs(_) => 1,
            Then::Lasts => 2,
            Then::GivenUp => 3,
        };
        for came in [Came::Nothing, Came::FirstText] {
            let mine = || kinds.iter().filter(|outage| outage.came == came);
            assert!((0..3).all(|n| mine().any(|outage| problem(outage) == n)), "{came:?}");
            assert!((0..4).all(|n| mine().any(|outage| course(outage) == n)), "{came:?}");
        }
        for (came, then) in [
            (Came::Broken, Then::Passes(1)),
            (Came::BrokenOnScreen, Then::Passes(1)),
            (Came::Broken, Then::Lasts),
            (Came::BrokenAfterCalls, Then::Passes(1)),
            (Came::BrokenAfterCalls, Then::Lasts),
        ] {
            let there = kinds.iter().any(|outage| (outage.came, outage.then) == (came, then));
            assert!(there, "{came:?}, {then:?}");
        }
        let limits = |only| {
            kinds.iter().any(|outage| {
                matches!(outage.problem, ServiceProblem::LimitReached { model_only, .. }
                    if model_only == only)
            })
        };
        assert!(limits(true) && limits(false), "of the plan and of one model");
    }
}
