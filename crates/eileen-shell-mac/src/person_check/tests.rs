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
use eileen_stdx::clock::{self, Clock as _, ManualClock};
use eileen_stdx::thread::spawn_named;

use super::{
    Desk, Evaluation, Fault, Framework, MacPersonCheck, Outcome, Patience, Policy, Reply, why,
};
use crate::ffi::LocalAuthentication;

const MINUTE: Deadline = Deadline::after(Duration::from_secs(60));
/// A deadline that passes at once.
const MOMENT: Deadline = Deadline::after(Duration::from_millis(1));
/// Longer than any step of a test takes.
const SOON: Duration = Duration::from_secs(10);
/// Longer than nextest lets a test run, so a wait that nobody ends early fails.
const FOR_EVER: Duration = Duration::from_mins(5);
/// As good as none.
const INSTANT: Duration = Duration::from_millis(1);

const YES: Outcome = Ok(());
const NO: Outcome = la(-2);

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
    /// The service behind the framework hangs while a test holds one of these: as a context is
    /// made, or as it is ended.
    making: Mutex<()>,
    ending: Mutex<()>,
}

struct Script {
    has_screen: bool,
    is_missing: bool,
    /// Whether an evaluation by each policy could be passed now, or why not.
    finger: Outcome,
    owner: Outcome,
    /// What each window does, in order; afterwards each says yes.
    windows: VecDeque<Does>,
    /// The policy of each context that was made, in order.
    made: Vec<Policy>,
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

    fn context(&self, policy: Policy) -> Option<Box<dyn Evaluation>> {
        drop(self.making.lock().unwrap());
        let mut script = self.script();
        script.made.push(policy);
        let (stage, at_the_end) = (Self::clone(self), Mutex::new(None));
        let context: Box<dyn Evaluation> = Box::new(Context { stage, policy, at_the_end });
        (!script.is_missing).then_some(context)
    }
}

impl Evaluation for Context {
    fn can_start(&self) -> Outcome {
        let script = self.stage.script();
        match self.policy {
            Policy::Finger => script.finger,
            Policy::Owner => script.owner,
        }
    }

    fn start(&self, words: &CheckWords, reply: Reply) {
        let mut script = self.stage.script();
        script.running += 1;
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
        drop(self.stage.ending.lock().unwrap());
        self.stage.script().running -= 1;
        let at_the_end = self.at_the_end.lock().unwrap().take();
        if let Some((reply, outcome)) = at_the_end {
            reply(outcome);
        }
        self.stage.tells();
    }
}

/// A Mac with a sensor, an enrolled finger, a password and somebody at the screen.
fn usual() -> Script {
    Script {
        has_screen: true,
        is_missing: false,
        finger: YES,
        owner: YES,
        windows: VecDeque::new(),
        made: Vec::new(),
        running: 0,
        shown: Vec::new(),
        replies: Vec::new(),
    }
}

type Play = (MacPersonCheck, Arc<Stage>, Receiver<()>);

/// A check over a [`Stage`] whose windows do this, with little patience for one that says nothing.
fn play(windows: impl IntoIterator<Item = Does>) -> Play {
    play_with(Patience { calls: SOON, reply: INSTANT }, windows)
}

fn play_with(patience: Patience, windows: impl IntoIterator<Item = Does>) -> Play {
    let (window, seen) = sync_channel(8);
    let clock = Arc::new(ManualClock::new(WallTime(0)));
    let script = Mutex::new(Script { windows: windows.into_iter().collect(), ..usual() });
    let (making, ending) = (Mutex::new(()), Mutex::new(()));
    let stage = Arc::new(Stage { clock: Arc::clone(&clock), script, window, making, ending });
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
        (Fault::NoScreen, "SSH"),
        (Fault::Check(-5), "no password"),
        (Fault::Check(-6), "cannot be used"),
        (Fault::Check(-7), "cannot be used"),
        (Fault::Check(-8), "too many tries"),
        (Fault::Check(-12), "cannot be used"),
        (Fault::Check(-13), "not connected"),
        (Fault::Check(-1004), "locked"),
    ];
    for (fault, reason) in refusals {
        let (check, ..) = play([Does::Says(Err(fault))]);
        let refused = refusal(question(&check, CheckBy::Person).ask(MINUTE));
        assert!(refused.contains(reason), "{fault:?}: {refused}");
    }
    // `LAErrorCompanionNotAvailable`, codes that no header lists, and those of other domains, some
    // of which read like one of the above.
    let ours = [-11, -1000, -1018, 1, 0].map(|code| (Fault::Check(code), code));
    let others = [-2, -4, -1004, 4097, 0].map(|code| (Fault::Other(code), code));
    for (fault, code) in ours.into_iter().chain(others) {
        let (check, ..) = play([Does::Says(Err(fault))]);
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
    let third = question(&check, CheckBy::Person);
    third.take_back();
    assert_eq!(
        third.ask(MINUTE),
        Ok(CheckAnswer::Closed),
        "taken back, it has no turn to wait for"
    );
    assert_eq!(stage.shown().len(), 1, "only the first was shown");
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
    let (check, stage, seen) = play_with(Patience { calls: SOON, reply: SOON }, [Does::Waits]);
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
    // The answer, the policy of each context that was made, and how many windows there were.
    let finger = |says: Outcome| {
        let (check, stage, _) = play([]);
        stage.script().finger = says;
        let answer = question(&check, CheckBy::Finger).ask(MINUTE);
        let script = stage.script();
        (answer, script.made.clone(), script.shown.len())
    };
    let allowed = Ok(CheckAnswer::Allowed);
    assert_eq!(finger(YES), (allowed.clone(), vec![Policy::Finger], 1), "a sensor");
    // No sensor, no finger enrolled, and no keyboard with a sensor.
    for none_here in [-6, -7, -12] {
        let usual = (allowed.clone(), vec![Policy::Finger, Policy::Owner], 1);
        assert_eq!(finger(la(none_here)), usual, "{none_here}: nobody can give a finger here");
    }
    let refused = (vec![Policy::Finger], 0);
    // A closed lid, a locked sensor and a disconnected keyboard.
    for (code, what_to_do) in
        [(-4, "open the lid"), (-8, "unlock it with the password"), (-13, "connect it")]
    {
        let (answer, made, shown) = finger(la(code));
        assert!(refusal(answer).contains(what_to_do), "{code}");
        assert_eq!((made, shown), refused, "{code}: no window, and nothing by the password");
    }
    // Codes that Eileen does not know. The second is "no sensor" in another domain's numbers.
    for (unknown, code) in [(Fault::Check(-1007), -1007), (Fault::Other(-6), -6)] {
        let (answer, made, shown) = finger(Err(unknown));
        let says = answer.unwrap_err().to_string();
        assert_eq!(says, format!("evaluatePolicy failed with OS error {code}"), "{unknown:?}");
        assert_eq!((made, shown), refused, "{unknown:?}: the same");
    }

    let failures = [-4, -6, -8].map(la);
    let (check, stage, _) = play(failures.map(Does::Says));
    for failure in failures {
        let answer = question(&check, CheckBy::Finger).ask(MINUTE);
        assert_ne!(answer, allowed, "{failure:?}: it failed in its window");
    }
    assert_eq!(stage.script().made, [Policy::Finger; 3], "nor does the password follow the finger");
    stage.script().finger = la(-8);
    assert_eq!(check.can_ask(), Ok(()), "a locked sensor leaves the usual question");
    assert_eq!(question(&check, CheckBy::Person).ask(MINUTE), allowed, "which is answered");
}

#[test]
fn a_question_that_another_program_keeps_out_is_busy_and_not_used_up() {
    let (check, stage, _) = play([]);
    stage.script().owner = la(-4);
    let waits = question(&check, CheckBy::Person);
    assert_eq!(waits.ask(MINUTE), Ok(CheckAnswer::Busy), "the other one is open");
    assert!(refusal(check.can_ask()).contains("another program"), "it says so");
    assert_eq!(stage.shown(), [], "no window");
    stage.script().owner = YES;
    assert_eq!(waits.ask(MINUTE), Ok(CheckAnswer::Allowed), "its turn has come");
}

#[test]
fn where_the_person_cannot_be_asked_it_says_why_and_shows_nothing() {
    type Change = fn(&mut Script);
    let cases: [(Change, PlatformError); 3] = [
        (
            |script| script.is_missing = true,
            PlatformError::Unavailable { what: "the check of the person" },
        ),
        (|script| script.has_screen = false, why(Fault::NoScreen)),
        (
            // Without a password there is no enrolled finger either.
            |script| (script.finger, script.owner) = (la(-7), la(-5)),
            why(Fault::Check(-5)),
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
fn a_service_that_hangs_holds_nobody_and_brings_up_no_window_later() {
    let (check, stage, _) = play_with(Patience { calls: INSTANT, reply: INSTANT }, []);
    let hangs = stage.making.lock().unwrap();
    let (first, second) = (question(&check, CheckBy::Person), question(&check, CheckBy::Person));
    assert_eq!(first.ask(MOMENT), TOO_LATE, "a question");
    assert_eq!(second.ask(MINUTE), Ok(CheckAnswer::Busy), "the service still has the first");
    for _ in 0..3 {
        let late = PlatformError::DeadlineExceeded { call: "can_ask" };
        assert_eq!(check.can_ask(), Err(late), "whether the person can be asked");
    }
    stage.clock.advance(MOMENT.budget());
    drop(hangs);
    for place in [&check.desk.open, &check.desk.look] {
        assert!(place.take(FOR_EVER).is_some(), "free as soon as the service is back");
    }
    let made = stage.script().made.len();
    assert_eq!(made, 2, "a thread for each place, however often it was asked");
    assert_eq!(stage.shown(), [], "no window for a question whose time is over");
    assert_eq!(first.ask(MINUTE), Ok(CheckAnswer::Allowed), "it was not used up");
}

#[test]
fn a_window_that_does_not_close_holds_nobody_and_keeps_the_place() {
    let (check, stage, _) = play_with(Patience { calls: INSTANT, reply: INSTANT }, [Does::Waits]);
    let hangs = stage.ending.lock().unwrap();
    let next = question(&check, CheckBy::Person);
    assert_eq!(question(&check, CheckBy::Person).ask(MOMENT), TOO_LATE, "its time is over");
    assert_eq!(next.ask(MINUTE), Ok(CheckAnswer::Busy), "its window may still be there");
    drop(hangs);
    assert!(check.desk.open.take(FOR_EVER).is_some(), "free as soon as it has closed");
    assert_eq!(next.ask(MINUTE), Ok(CheckAnswer::Allowed), "its turn has come");
}

/// Or whoever has it would find the place taken at times when they ask the next.
#[test]
fn an_answer_is_out_only_once_the_place_is_free() {
    let patience = Patience { calls: Duration::from_millis(100), reply: INSTANT };
    let (check, stage, seen) = play_with(patience, [Does::Says(YES)]);
    let closes = stage.ending.lock().unwrap();
    let passed = question(&check, CheckBy::Person);
    let asking = spawn_named("asks", move || passed.ask(MOMENT)).unwrap();
    seen.recv_timeout(SOON).unwrap();
    let place = check.desk.open.lock();
    drop(closes);
    assert_eq!(asking.join().unwrap(), TOO_LATE, "the yes is there, and the place is not free");
    drop(place);
    assert!(check.desk.open.take(FOR_EVER).is_some(), "now it is");
}

#[test]
fn a_look_waits_for_the_one_before_it() {
    let a_while = Duration::from_millis(50);
    let (check, ..) = play_with(Patience { calls: a_while, reply: INSTANT }, []);
    let _before = check.desk.look.take(Duration::ZERO).unwrap();
    let clock = clock::system();
    let began = clock.mono();
    let late = PlatformError::DeadlineExceeded { call: "can_ask" };
    assert_eq!(check.can_ask(), Err(late), "the one before it goes on");
    let waited = Duration::from_nanos(clock.mono().0 - began.0);
    assert!(waited > a_while / 2, "it gave up after {waited:?}");

    let (check, ..) = play([]);
    let before = check.desk.look.take(Duration::ZERO).unwrap();
    let (go, gone) = sync_channel(0);
    let ends = spawn_named("ends", move || {
        gone.recv().unwrap();
        drop(before);
    });
    go.send(()).unwrap();
    assert_eq!(check.can_ask(), Ok(()), "in its turn");
    ends.unwrap().join().unwrap();
}

/// The whole way through the real framework, which has no window to show in a build for tests.
#[test]
fn a_real_question_without_its_window_is_refused() {
    let (clock, patience) = (Arc::new(*clock::system()), Patience { calls: SOON, reply: SOON });
    let desk = Arc::new(Desk::new(Box::new(LocalAuthentication), clock, patience));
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
