//! Every order in which a question can end, played by a framework of the test's own, and the real
//! framework, which shows no window in a build for tests.

use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Duration;

use eileen_contracts::ids::WallTime;
use eileen_platform::{
    CheckAnswer, CheckBy, CheckQuestion, CheckWords, Deadline, PersonCheck, PlatformError,
};
use eileen_stdx::clock::{self, ManualClock};
use eileen_stdx::thread::spawn_named;

use super::{
    Desk, Evaluation, Fault, Framework, LocalAuthentication, MacPersonCheck, NO_SCREEN, Outcome,
    Policy, Reply, Shows, why,
};

const MINUTE: Deadline = Deadline::after(Duration::from_secs(60));
/// A deadline that passes at once.
const MOMENT: Deadline = Deadline::after(Duration::from_millis(1));
/// Longer than any step of a test takes.
const SOON: Duration = Duration::from_secs(10);

const YES: Outcome = Ok(());
const NO: Outcome = la(-2);
const NEEDS_A_WINDOW: Outcome = la(-1004);

/// A failure with a code of `LAError.h`.
const fn la(code: i64) -> Outcome {
    Err(Fault::Check(code))
}

/// What the test's framework does with an evaluation that shows its window.
#[derive(Debug, Clone, Copy)]
enum Does {
    /// Nothing until [`Stage::replies`], and never once it is ended.
    Waits,
    /// Answers before the evaluation returns, and a second time with a yes, which changes nothing.
    Says(Outcome),
    /// Answers after this time on the question's clock.
    SaysAfter(Duration, Outcome),
    /// Answers once the evaluation is ended, as the real one does.
    SaysAtTheEnd(Outcome),
}

/// A framework that does as it is told, for one test.
struct Stage {
    clock: Arc<ManualClock>,
    script: Mutex<Script>,
    /// Hears when a window has come, and when one has gone.
    window: SyncSender<()>,
}

struct Script {
    has_screen: bool,
    is_missing: bool,
    /// What an evaluation without a window says for each policy, or `None` for no word at all.
    finger: Option<Outcome>,
    owner: Option<Outcome>,
    /// What those with a window do, in order; afterwards each says yes.
    windows: VecDeque<Does>,
    /// How many evaluations have started and not been ended.
    running: usize,
    shown: Vec<(Policy, CheckWords)>,
    /// The reply of each window, in order.
    replies: Vec<Arc<Reply>>,
}

/// A context of the [`Stage`].
struct Context {
    stage: Arc<Stage>,
    policy: Policy,
    shows: Shows,
    at_the_end: Mutex<Option<(Arc<Reply>, Outcome)>>,
}

impl Stage {
    fn script(&self) -> MutexGuard<'_, Script> {
        self.script.lock().unwrap()
    }

    /// Calls the reply of the window that was shown as number `window`, from 0.
    fn replies(&self, window: usize, outcome: Outcome) {
        let reply = Arc::clone(&self.script().replies[window]);
        reply(outcome);
    }

    fn shown(&self) -> Vec<Policy> {
        self.script().shown.iter().map(|(policy, _)| *policy).collect()
    }

    fn tells(&self) {
        // A full channel is one that no test reads.
        let _nobody_reads = self.window.try_send(());
    }
}

impl Framework for Arc<Stage> {
    fn has_screen(&self) -> bool {
        self.script().has_screen
    }

    fn context(&self, policy: Policy, shows: Shows) -> Option<Box<dyn Evaluation>> {
        if self.script().is_missing {
            return None;
        }
        let stage = Self::clone(self);
        Some(Box::new(Context { stage, policy, shows, at_the_end: Mutex::new(None) }))
    }
}

impl Evaluation for Context {
    fn start(&self, words: &CheckWords, reply: Reply) {
        let mut script = self.stage.script();
        script.running += 1;
        if self.shows == Shows::Nothing {
            let outcome = match self.policy {
                Policy::Finger => script.finger,
                Policy::Owner => script.owner,
            };
            drop(script);
            return outcome.into_iter().for_each(reply);
        }
        let reply = Arc::new(reply);
        script.shown.push((self.policy, words.clone()));
        script.replies.push(Arc::clone(&reply));
        let does = script.windows.pop_front().unwrap_or(Does::Says(YES));
        drop(script);
        match does {
            Does::Waits => {}
            Does::Says(outcome) => {
                reply(outcome);
                reply(YES);
            }
            Does::SaysAfter(time, outcome) => {
                self.stage.clock.advance(time);
                reply(outcome);
            }
            Does::SaysAtTheEnd(outcome) => {
                *self.at_the_end.lock().unwrap() = Some((reply, outcome));
            }
        }
        self.stage.tells();
    }

    fn end(&self) {
        self.stage.script().running -= 1;
        let at_the_end = self.at_the_end.lock().unwrap().take();
        if let Some((reply, outcome)) = at_the_end {
            reply(outcome);
        }
        if self.shows == Shows::Window {
            self.stage.tells();
        }
    }
}

/// A Mac with a sensor, an enrolled finger, a password and somebody at the screen.
fn usual() -> Script {
    Script {
        has_screen: true,
        is_missing: false,
        finger: Some(NEEDS_A_WINDOW),
        owner: Some(NEEDS_A_WINDOW),
        windows: VecDeque::new(),
        running: 0,
        shown: Vec::new(),
        replies: Vec::new(),
    }
}

type Play = (MacPersonCheck, Arc<Stage>, Receiver<()>);

/// A check over a [`Stage`] whose windows do this, with little patience for one that says nothing.
fn play(windows: impl IntoIterator<Item = Does>) -> Play {
    play_with(Duration::from_millis(1), windows)
}

fn play_with(patience: Duration, windows: impl IntoIterator<Item = Does>) -> Play {
    let (window, seen) = sync_channel(8);
    let clock = Arc::new(ManualClock::new(WallTime(0)));
    let script = Mutex::new(Script { windows: windows.into_iter().collect(), ..usual() });
    let stage = Arc::new(Stage { clock: Arc::clone(&clock), script, window });
    let desk = Desk::new(Box::new(Arc::clone(&stage)), clock, patience);
    (MacPersonCheck { desk: Arc::new(desk) }, stage, seen)
}

fn words(text: &str) -> CheckWords {
    CheckWords::new(text).unwrap()
}

fn question(check: &MacPersonCheck, by: CheckBy) -> Arc<dyn CheckQuestion> {
    check.question(words("let Claude run cargo test"), by)
}

type Asking = JoinHandle<Result<CheckAnswer, PlatformError>>;

/// Asks on a thread of its own, and returns once the window is there.
fn open(question: &Arc<dyn CheckQuestion>, seen: &Receiver<()>) -> Asking {
    // The windows before it.
    while seen.try_recv().is_ok() {}
    let asking = Arc::clone(question);
    let thread = spawn_named("asks", move || asking.ask(MINUTE)).unwrap();
    seen.recv_timeout(SOON).unwrap();
    thread
}

const TOO_LATE: Result<CheckAnswer, PlatformError> =
    Err(PlatformError::DeadlineExceeded { call: "ask" });

/// The reason of a refusal.
fn refusal<T: std::fmt::Debug>(answer: Result<T, PlatformError>) -> &'static str {
    match answer {
        Err(PlatformError::Refused { reason, .. }) => reason,
        other => panic!("no refusal: {other:?}"),
    }
}

#[test]
fn only_a_pass_is_a_yes_and_each_failure_keeps_its_meaning() {
    let answers = [
        (YES, CheckAnswer::Allowed),
        (la(-1), CheckAnswer::NotRecognized),
        (la(-2), CheckAnswer::Denied),
        (la(-3), CheckAnswer::Closed),
        (la(-4), CheckAnswer::Closed),
        (la(-9), CheckAnswer::Closed),
        (la(-10), CheckAnswer::Closed),
    ];
    for (outcome, expected) in answers {
        let (check, stage, _) = play([Does::Says(outcome)]);
        assert_eq!(question(&check, CheckBy::Person).ask(MINUTE), Ok(expected), "{outcome:?}");
        assert_eq!(stage.script().shown, [(Policy::Owner, words("let Claude run cargo test"))]);
    }
    let refusals = [
        (-5, "no password"),
        (-6, "cannot be used"),
        (-7, "cannot be used"),
        (-8, "too many tries"),
        (-12, "cannot be used"),
        (-13, "not connected"),
        (-1004, "locked"),
    ];
    for (code, reason) in refusals {
        let (check, ..) = play([Does::Says(la(code))]);
        let refused = refusal(question(&check, CheckBy::Person).ask(MINUTE));
        assert!(refused.contains(reason), "{code}: {refused}");
    }
    // `LAErrorCompanionNotAvailable`, codes that no header lists, and those of other domains, some
    // of which read like one of the above.
    let unknown = [-11, -1000, -1018, 1, 0].map(Fault::Check);
    for fault in unknown.into_iter().chain([-2, -1004, 4097, 0].map(Fault::Other)) {
        let (check, ..) = play([Does::Says(Err(fault))]);
        let (Fault::Check(code) | Fault::Other(code)) = fault;
        let expected = Err(PlatformError::Os { call: "evaluatePolicy", code });
        assert_eq!(question(&check, CheckBy::Person).ask(MINUTE), expected, "{fault:?}");
    }
}

#[test]
fn a_yes_after_its_time_counts_for_nothing() {
    let (check, ..) = play([Does::SaysAtTheEnd(YES), Does::Waits]);
    assert_eq!(question(&check, CheckBy::Person).ask(MOMENT), TOO_LATE, "as the window closed");
    assert_eq!(question(&check, CheckBy::Person).ask(MOMENT), TOO_LATE, "nobody there");

    let half_an_hour = Deadline::after(Duration::from_mins(30));
    for (deadline, seconds, in_time) in [
        (MINUTE, 59, true),
        (MINUTE, 60, false),
        (half_an_hour, 119, true),
        (half_an_hour, 120, false),
    ] {
        let (check, ..) = play([Does::SaysAfter(Duration::from_secs(seconds), YES)]);
        let expected = if in_time { Ok(CheckAnswer::Allowed) } else { TOO_LATE };
        let answer = question(&check, CheckBy::Person).ask(deadline);
        assert_eq!(answer, expected, "after {seconds} s of {deadline:?}");
    }
}

#[test]
fn a_question_is_taken_back_before_while_and_after_it_is_asked() {
    let (check, stage, seen) = play([Does::Waits, Does::SaysAtTheEnd(YES)]);
    let before = question(&check, CheckBy::Person);
    before.take_back();
    assert_eq!(before.ask(MINUTE), Ok(CheckAnswer::Closed), "before");
    assert_eq!(stage.shown(), [], "it was never shown");

    for closing in ["the reply never comes", "a yes comes as it closes"] {
        let open_one = question(&check, CheckBy::Person);
        let asking = open(&open_one, &seen);
        open_one.take_back();
        assert_eq!(asking.join().unwrap(), Ok(CheckAnswer::Closed), "while: {closing}");
    }

    let after = question(&check, CheckBy::Person);
    assert_eq!(after.ask(MINUTE), Ok(CheckAnswer::Allowed), "its answer stands");
    after.take_back();
    assert_eq!(after.ask(MINUTE), Ok(CheckAnswer::Closed), "after");
    assert_eq!(stage.shown().len(), 3, "each was shown once");
}

#[test]
fn a_question_is_shown_once() {
    let (check, stage, seen) = play([Does::Waits]);
    let once = question(&check, CheckBy::Person);
    let asking = open(&once, &seen);
    assert_eq!(once.ask(MINUTE), Ok(CheckAnswer::Closed), "while it is open");
    stage.replies(0, NO);
    assert_eq!(asking.join().unwrap(), Ok(CheckAnswer::Denied), "the first call has the answer");
    assert_eq!(once.ask(MINUTE), Ok(CheckAnswer::Closed), "afterwards");
    assert_eq!(stage.shown().len(), 1, "one window");
}

#[test]
fn a_second_question_finds_the_place_taken_and_is_not_used_up() {
    let (check, stage, seen) = play([Does::Waits]);
    let (first, second) = (question(&check, CheckBy::Person), question(&check, CheckBy::Finger));
    let asking = open(&first, &seen);
    for _ in 0..2 {
        assert_eq!(second.ask(MINUTE), Ok(CheckAnswer::Busy), "one at a time");
    }
    assert_eq!(check.can_ask(), Ok(()), "the person can still be asked");
    assert_eq!(stage.shown().len(), 1, "the second was not shown");
    stage.replies(0, la(-1));
    assert_eq!(asking.join().unwrap(), Ok(CheckAnswer::NotRecognized), "the first went on");
    assert_eq!(second.ask(MINUTE), Ok(CheckAnswer::Allowed), "its turn has come");
}

#[test]
fn the_window_goes_and_the_place_is_free_however_a_question_ended() {
    let endings = [Does::Says(YES), Does::Says(la(-1000)), Does::SaysAtTheEnd(la(-9)), Does::Waits];
    for ending in endings {
        let (check, stage, seen) = play([ending, Does::Waits]);
        let _ended = question(&check, CheckBy::Person).ask(MOMENT);
        assert_eq!(stage.script().running, 0, "{ending:?}: every evaluation was ended");
        let next = question(&check, CheckBy::Person);
        let asking = open(&next, &seen);
        // The first window's reply comes at last, or once more.
        stage.replies(0, YES);
        stage.replies(1, NO);
        let answer = asking.join().unwrap();
        assert_eq!(answer, Ok(CheckAnswer::Denied), "{ending:?}: its own answer, no earlier one's");
    }
}

#[test]
fn the_next_question_waits_until_the_framework_has_let_go_of_the_last() {
    let (check, stage, seen) = play_with(SOON, [Does::Waits]);
    let (first, second) = (question(&check, CheckBy::Person), question(&check, CheckBy::Person));
    let asking = open(&first, &seen);
    first.take_back();
    seen.recv_timeout(SOON).unwrap();
    assert_eq!(second.ask(MINUTE), Ok(CheckAnswer::Busy), "its window goes, and no reply yet");
    stage.replies(0, la(-9));
    assert_eq!(asking.join().unwrap(), Ok(CheckAnswer::Closed), "taken back");
    assert_eq!(second.ask(MINUTE), Ok(CheckAnswer::Allowed), "its turn has come");
}

#[test]
fn the_finger_alone_never_makes_the_password_the_way_in() {
    let finger = |says: Outcome| {
        let (check, stage, _) = play([]);
        stage.script().finger = Some(says);
        let answer = question(&check, CheckBy::Finger).ask(MINUTE);
        (answer, stage.shown())
    };
    let allowed = Ok(CheckAnswer::Allowed);
    assert_eq!(finger(NEEDS_A_WINDOW), (allowed.clone(), vec![Policy::Finger]), "a sensor");
    for no_sensor in [-6, -7, -12] {
        let usual = (allowed.clone(), vec![Policy::Owner]);
        assert_eq!(finger(la(no_sensor)), usual, "{no_sensor}: nobody has a finger to give");
    }
    for (brought_about, what_to_do) in [(-8, "unlock it with the password"), (-13, "connect it")] {
        let (answer, shown) = finger(la(brought_about));
        assert!(refusal(answer).contains(what_to_do), "{brought_about}");
        assert_eq!(shown, [], "{brought_about}: no window, and so no password");
    }
    for unknown in [la(-1007), Err(Fault::Other(4097))] {
        let (answer, shown) = finger(unknown);
        assert!(matches!(answer, Err(PlatformError::Os { .. })), "{unknown:?}: {answer:?}");
        assert_eq!(shown, [], "{unknown:?}: no window");
    }

    let (check, stage, _) = play([Does::Says(la(-6)), Does::Says(la(-8))]);
    for _ in 0..2 {
        refusal(question(&check, CheckBy::Finger).ask(MINUTE));
    }
    assert_eq!(stage.shown(), [Policy::Finger; 2], "nor does the password follow the finger");
    stage.script().finger = Some(la(-8));
    assert_eq!(check.can_ask(), Ok(()), "a locked sensor leaves the usual question");
    assert_eq!(question(&check, CheckBy::Person).ask(MINUTE), allowed, "which is answered");
}

#[test]
fn where_the_person_cannot_be_asked_it_says_why_and_shows_nothing() {
    type Change = fn(&mut Script);
    let cases: [(Change, PlatformError); 4] = [
        (
            |script| script.is_missing = true,
            PlatformError::Unavailable { what: "the check of the person" },
        ),
        (|script| script.has_screen = false, NO_SCREEN),
        (
            // Without a password there is no enrolled finger either.
            |script| (script.finger, script.owner) = (Some(la(-7)), Some(la(-5))),
            why(Fault::Check(-5)),
        ),
        (
            |script| (script.finger, script.owner) = (None, None),
            PlatformError::DeadlineExceeded { call: "evaluatePolicy" },
        ),
    ];
    for (change, expected) in cases {
        let (check, stage, _) = play([]);
        change(&mut stage.script());
        assert_eq!(check.can_ask(), Err(expected.clone()), "it cannot");
        for by in [CheckBy::Person, CheckBy::Finger] {
            assert_eq!(question(&check, by).ask(MINUTE), Err(expected.clone()), "{by:?}: the same");
        }
        assert_eq!(stage.shown(), [], "{expected:?}: no window");

        let again = question(&check, CheckBy::Person);
        assert_eq!(again.ask(MINUTE), Err(expected), "not yet");
        *stage.script() = usual();
        assert_eq!(again.ask(MINUTE), Ok(CheckAnswer::Allowed), "it was not used up");
    }
}

#[test]
fn a_framework_that_says_nothing_holds_a_question_no_longer_than_its_time() {
    // Longer than a test may take.
    let (check, stage, _) = play_with(Duration::from_secs(600), []);
    stage.script().owner = None;
    let answer = question(&check, CheckBy::Person).ask(MOMENT);
    assert_eq!(answer, Err(PlatformError::DeadlineExceeded { call: "evaluatePolicy" }));
    assert_eq!(stage.shown(), [], "no window for a question whose time is over");
}

/// The whole way through the real framework, which has no window to show in a build for tests.
#[test]
fn a_real_question_without_its_window_is_refused() {
    let clock = Arc::new(*clock::system());
    let desk = Arc::new(Desk::new(Box::new(LocalAuthentication), clock, SOON));
    let check = MacPersonCheck { desk };
    let soon = Deadline::after(SOON);
    // As on a locked screen, or as `can_ask` says where nobody can be asked.
    let expected = check.can_ask().err().unwrap_or(why(Fault::Check(-1004)));
    assert_eq!(question(&check, CheckBy::Person).ask(soon), Err(expected), "the person");
    let finger = question(&check, CheckBy::Finger).ask(soon);
    assert!(finger.is_err(), "the finger: {finger:?}");
}

#[test]
fn every_check_of_a_process_shares_the_one_place_for_a_question() {
    let (check, again) = (MacPersonCheck::system(), MacPersonCheck::system());
    assert!(Arc::ptr_eq(&check.desk, &again.desk), "one desk");
}
