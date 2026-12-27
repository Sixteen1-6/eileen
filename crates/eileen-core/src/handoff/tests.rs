use eileen_contracts::ids::{JobId, MonoTime};

use super::Acting::{Busy, Idle, Unknown};
use super::Processes::{Gone, There};
use super::{Act, Acting, Desktop, End, Handoffs, Look, MAX_OPEN, Out, Phase, Processes, Refused};

/// Section 2.18's waits, ms.
const ASK_MS: u64 = 2_000;
const KILL_MS: u64 = 3_000;
const BEGIN_MS: u64 = 30_000;
const SETTLE_MS: u64 = 500;

/// How long a look of these tests takes, ms.
const LOOK_MS: u64 = 50;

const PC: Desktop = Desktop(0);

fn job(n: u64) -> JobId {
    JobId::from_parts(n, u128::from(n))
}

const fn ms(n: u64) -> MonoTime {
    MonoTime(n * 1_000_000)
}

/// The machine and a clock, ms. Every input returns what came out.
#[derive(Clone)]
struct Bench {
    hands: Handoffs,
    now: u64,
}

impl Bench {
    /// Job 1's handoff on the PC, just started at 1 s.
    fn started() -> Self {
        let mut bench = Self { hands: Handoffs::default(), now: 1_000 };
        assert_eq!(bench.start(1, PC), Ok(vec![Act::Open]), "the driver is opened");
        bench
    }

    /// Job 1's driver was just given the task.
    fn given() -> Self {
        let mut bench = Self::started();
        assert_eq!(bench.settle(Idle, There), [Act::GiveTask], "an idle driver gets the task");
        bench
    }

    /// Job 1's driver was just seen acting on it.
    fn running() -> Self {
        let mut bench = Self::given();
        assert_eq!(bench.look(Busy, There), [], "it is running");
        assert_eq!(bench.phase(), Some(Phase::Running), "running");
        assert_eq!(bench.hands.next_deadline(), None, "for as long as it takes");
        bench
    }

    /// Job 1's driver did not stop, and the user was just told.
    fn reported() -> Self {
        let mut bench = Self::running();
        assert_eq!(bench.stop(), [Act::AskStop], "asked");
        assert_eq!(bench.until_due(ASK_MS), [Act::Kill], "ended");
        assert_eq!(bench.until_due(KILL_MS), [Act::NotStopped], "reported");
        bench
    }

    fn start(&mut self, n: u64, desktop: Desktop) -> Result<Vec<Act>, Refused> {
        let mut out = Vec::new();
        self.hands.start(job(n), desktop, ms(self.now), &mut out)?;
        Ok(acts(n, &out))
    }

    fn stop(&mut self) -> Vec<Act> {
        let mut out = Vec::new();
        self.hands.stop(None, ms(self.now), &mut out);
        acts(1, &out)
    }

    fn undelivered(&mut self) -> Vec<Act> {
        let mut out = Vec::new();
        self.hands.undelivered(job(1), ms(self.now), &mut out);
        acts(1, &out)
    }

    /// A look at job 1's driver begins a millisecond from now, after whatever came last, and
    /// arrives [`LOOK_MS`] from now.
    fn look(&mut self, acting: Acting, processes: Processes) -> Vec<Act> {
        let began = self.now + 1;
        self.now += LOOK_MS;
        self.look_from(began, acting, processes)
    }

    /// A look at job 1's driver that began at `began` arrives now.
    fn look_from(&mut self, began: u64, acting: Acting, processes: Processes) -> Vec<Act> {
        let mut out = Vec::new();
        let look = Look { began: ms(began), acting, processes };
        self.hands.look(job(1), look, ms(self.now), &mut out);
        acts(1, &out)
    }

    /// Looks that agree for as long as it takes to believe them, and what the last one brought.
    fn settle(&mut self, acting: Acting, processes: Processes) -> Vec<Act> {
        assert_eq!(self.look(acting, processes), [], "one look proves nothing");
        self.wait(SETTLE_MS - 2);
        assert_eq!(self.look(acting, processes), [], "nor does a run a millisecond too short");
        self.now = self.now + 1 - LOOK_MS;
        self.look(acting, processes)
    }

    /// Lets time pass with no deadline in it.
    fn wait(&mut self, for_ms: u64) {
        self.now += for_ms;
        assert_eq!(self.tick(), [], "nothing is due at {} ms", self.now);
    }

    /// Lets time pass up to a deadline, which is due then and no sooner.
    fn until_due(&mut self, for_ms: u64) -> Vec<Act> {
        self.wait(for_ms - 1);
        self.now += 1;
        assert_eq!(self.hands.next_deadline(), Some(ms(self.now)), "due now");
        self.tick()
    }

    fn tick(&mut self) -> Vec<Act> {
        let mut out = Vec::new();
        self.hands.tick(ms(self.now), &mut out);
        acts(1, &out)
    }

    fn phase(&self) -> Option<Phase> {
        self.hands.phase(job(1))
    }
}

/// The acts, which are all for job `n`.
fn acts(n: u64, out: &[Out]) -> Vec<Act> {
    assert!(out.iter().all(|o| o.job == job(n)), "only job {n} was meant: {out:?}");
    out.iter().map(|o| o.act).collect()
}

#[test]
fn a_driver_gets_the_task_once_it_was_idle_for_half_a_second() {
    let mut bench = Bench::started();
    assert_eq!(bench.settle(Unknown, Gone), [], "it is not there yet");
    assert_eq!(bench.settle(Unknown, There), [], "nor can it be read");
    assert_eq!(bench.settle(Busy, There), [], "it works on something of the user's");
    assert_eq!(bench.phase(), Some(Phase::Starting), "none of that is its beginning");
    assert_eq!(bench.look(Idle, There), [], "idle, for one look");
    assert_eq!(bench.settle(Busy, There), [], "and at work again");
    assert_eq!(bench.settle(Idle, There), [Act::GiveTask], "idle for half a second");
    assert_eq!(bench.settle(Idle, There), [], "it is given the task once");
}

#[test]
fn a_driver_that_is_not_ready_within_30_seconds_never_gets_the_task() {
    let mut bench = Bench::started();
    assert_eq!(bench.until_due(BEGIN_MS), [Act::Ended(End::NotReady)], "not ready");
    assert_eq!(bench.hands, Handoffs::default(), "nothing is open");
}

#[test]
fn a_run_is_over_once_the_driver_was_idle_or_gone_for_half_a_second() {
    for (acting, processes, end) in
        [(Idle, There, End::Idle), (Unknown, Gone, End::Gone), (Idle, Gone, End::Gone)]
    {
        let mut bench = Bench::running();
        for against in [Busy, Unknown] {
            assert_eq!(bench.look(acting, processes), [], "one look");
            bench.wait(SETTLE_MS - LOOK_MS);
            assert_eq!(bench.look(against, There), [], "{against:?} starts the run over");
        }
        bench.wait(3_600_000);
        assert_eq!(bench.phase(), Some(Phase::Running), "a run has no time limit");
        assert_eq!(bench.settle(acting, processes), [Act::Ended(end)], "over");
        assert_eq!(bench.hands, Handoffs::default(), "its desktop is free");
    }
}

#[test]
fn a_run_that_goes_from_idle_to_gone_ends_as_the_last_look_says() {
    let mut bench = Bench::running();
    assert_eq!(bench.look(Idle, There), [], "it stops work");
    bench.wait(SETTLE_MS - 1);
    assert_eq!(bench.look(Unknown, Gone), [Act::Ended(End::Gone)], "and quits");
}

#[test]
fn a_look_that_failed_proves_no_end() {
    let mut bench = Bench::running();
    assert_eq!(bench.settle(Unknown, Processes::Unknown), [], "neither idle nor gone");
    assert_eq!(bench.stop(), [Act::AskStop], "asked");
    assert_eq!(bench.until_due(ASK_MS), [Act::Kill], "ended");
    assert_eq!(bench.look(Unknown, Processes::Unknown), [Act::Kill], "it may still be there");
}

#[test]
fn looks_too_far_apart_are_not_taken_together() {
    for (gap, acts) in [(SETTLE_MS, vec![Act::Ended(End::Idle)]), (SETTLE_MS + 1, vec![])] {
        let mut bench = Bench::running();
        assert_eq!(bench.look(Idle, There), [], "one look");
        let began = bench.now + gap;
        bench.now = began + LOOK_MS;
        assert_eq!(bench.look_from(began, Idle, There), acts, "the next, {gap} ms later");
    }
    let mut bench = Bench::running();
    assert_eq!(bench.look(Idle, There), [], "one look");
    bench.wait(3_600_000);
    assert_eq!(bench.look(Idle, There), [], "the computer slept, so this is the first of a run");
    bench.wait(SETTLE_MS - 1);
    assert_eq!(bench.look(Idle, There), [Act::Ended(End::Idle)], "and this ends it");
}

#[test]
fn a_run_holds_while_each_look_comes_soon_after_the_one_before() {
    let mut bench = Bench::running();
    assert_eq!(bench.look(Idle, There), [], "the first of a run");
    bench.wait(SETTLE_MS - 200);
    assert_eq!(bench.look(Idle, There), [], "the second");
    bench.wait(SETTLE_MS - 200);
    let last = bench.look(Idle, There);
    assert_eq!(last, [Act::Ended(End::Idle)], "more than half a second after the first");
}

#[test]
fn a_look_that_says_gone_and_acting_is_not_believed_to_be_gone() {
    let mut bench = Bench::running();
    assert_eq!(bench.settle(Busy, Gone), [], "something acts, whatever the process list says");
    assert_eq!(bench.phase(), Some(Phase::Running), "still running");
}

#[test]
fn an_idle_driver_that_was_not_seen_to_begin_is_over_only_after_30_seconds() {
    let mut bench = Bench::given();
    let given = bench.now;
    assert_eq!(bench.settle(Idle, There), [], "it may be about to begin");
    bench.wait(BEGIN_MS - 1_000);
    assert_eq!(bench.look(Idle, There), [], "still");
    let left = given + BEGIN_MS - bench.now;
    assert_eq!(bench.until_due(left), [Act::NotBegun], "the user is told");
    assert_eq!(bench.hands.next_deadline(), None, "and only once");
    assert_eq!(bench.settle(Idle, There), [Act::Ended(End::NotBegun)], "it never began");
}

#[test]
fn a_driver_that_cannot_be_read_keeps_its_handoff_open() {
    let mut bench = Bench::given();
    assert_eq!(bench.settle(Unknown, There), [], "neither begun nor over");
    let mut told = Vec::new();
    for _ in 0..240 {
        bench.now += 1_000;
        told.extend(bench.look(Unknown, There));
    }
    assert_eq!(told, [Act::NotBegun], "the user is told once in four minutes");
    assert_eq!(bench.phase(), Some(Phase::Starting), "not seen to begin");
    assert_eq!(bench.look(Busy, There), [], "then it can be read");
    assert_eq!(bench.phase(), Some(Phase::Running), "and is running");
}

#[test]
fn a_driver_that_goes_away_before_it_began_has_gone() {
    let mut bench = Bench::given();
    assert_eq!(bench.settle(Unknown, Gone), [Act::Ended(End::Gone)], "no wait for that");
}

#[test]
fn a_stop_reaches_every_handoff_in_its_step() {
    let mut bench = Bench::running();
    let mut out = Vec::new();
    bench.hands.start(job(2), Desktop(1), ms(bench.now), &mut out).unwrap();
    bench.hands.start(job(3), Desktop(2), ms(bench.now), &mut out).unwrap();
    for began in [bench.now + 1, bench.now + LOOK_MS + SETTLE_MS] {
        let look = Look { began: ms(began), acting: Idle, processes: There };
        bench.hands.look(job(3), look, ms(began + LOOK_MS - 1), &mut out);
    }
    bench.now += 1_000;
    out.clear();
    bench.hands.stop(None, ms(bench.now), &mut out);
    let expected = [
        Out { job: job(1), act: Act::AskStop },
        Out { job: job(2), act: Act::Ended(End::Withdrawn) },
        Out { job: job(3), act: Act::AskStop },
    ];
    assert_eq!(out, expected, "running, without the task, and with it but not seen to begin");
    assert_eq!(bench.hands.on(Desktop(1)), None, "the one that never got its task is over");
    out.clear();
    bench.hands.tick(ms(bench.now + ASK_MS), &mut out);
    let expected = [1, 3].map(|n| Out { job: job(n), act: Act::Kill });
    assert_eq!(out, expected, "one tick serves every deadline that has come");
}

#[test]
fn stopping_one_handoff_leaves_the_others() {
    let mut bench = Bench::running();
    let mut out = Vec::new();
    bench.hands.start(job(2), Desktop(1), ms(bench.now), &mut out).unwrap();
    out.clear();
    bench.hands.stop(Some(job(2)), ms(bench.now), &mut out);
    assert_eq!(out, [Out { job: job(2), act: Act::Ended(End::Withdrawn) }], "only that one");
    assert_eq!(bench.phase(), Some(Phase::Running), "the other runs on");
}

/// Section 6.16 acceptance 2, first form.
#[test]
fn a_driver_that_stops_when_asked_is_stopped_once_it_was_seen_idle() {
    let mut bench = Bench::running();
    assert_eq!(bench.stop(), [Act::AskStop], "asked at once");
    assert_eq!(bench.look(Busy, There), [], "it finishes its step");
    assert_eq!(bench.settle(Idle, There), [Act::Ended(End::Stopped)], "and was seen to stop");
}

#[test]
fn a_driver_that_quits_after_the_request_has_stopped() {
    for mut bench in [Bench::given(), Bench::running()] {
        assert_eq!(bench.stop(), [Act::AskStop], "asked");
        assert_eq!(bench.settle(Unknown, Gone), [Act::Ended(End::Stopped)], "nobody ended it");
    }
}

/// Section 6.16 acceptance 2, second form.
#[test]
fn a_driver_that_ignores_the_request_has_its_processes_ended_after_2_seconds() {
    for reading in [Busy, Unknown] {
        let mut bench = Bench::running();
        assert_eq!(bench.stop(), [Act::AskStop], "asked");
        assert_eq!(bench.look(reading, There), [], "it goes on, or cannot be read");
        assert_eq!(bench.until_due(ASK_MS - LOOK_MS), [Act::Kill], "2 s after the stop");
        assert_eq!(bench.settle(Unknown, Gone), [Act::Ended(End::Killed)], "and is gone");
    }
}

/// Section 6.16 acceptance 2, third form.
#[test]
fn a_driver_that_refuses_to_exit_is_reported_and_keeps_its_desktop() {
    let mut bench = Bench::running();
    assert_eq!(bench.stop(), [Act::AskStop], "asked");
    assert_eq!(bench.until_due(ASK_MS), [Act::Kill], "ended");
    assert_eq!(bench.until_due(KILL_MS), [Act::NotStopped], "5 s after the stop");
    assert_eq!(bench.settle(Busy, There), [], "it acts on");
    assert_eq!(bench.hands.on(PC), Some(job(1)), "so it keeps the desktop");
    let mut later = bench.clone();
    assert_eq!(later.settle(Unknown, Gone), [Act::Ended(End::Killed)], "until it is gone");
    assert_eq!(bench.settle(Idle, There), [Act::Ended(End::Stopped)], "or stops by itself");
}

#[test]
fn a_second_stop_moves_no_deadline() {
    let mut bench = Bench::running();
    assert_eq!(bench.stop(), [Act::AskStop], "asked");
    bench.wait(1_500);
    assert_eq!(bench.stop(), [], "a stop is under way");
    assert_eq!(bench.until_due(500), [Act::Kill], "2 s after the first");
    bench.wait(1_500);
    assert_eq!(bench.stop(), [], "still");
    assert_eq!(bench.until_due(1_500), [Act::NotStopped], "3 s after that");
}

#[test]
fn a_stop_after_it_was_reported_tries_the_processes_again() {
    let mut bench = Bench::reported();
    bench.wait(10_000);
    assert_eq!(bench.stop(), [Act::Kill], "again, with no second request");
    assert_eq!(bench.until_due(KILL_MS), [Act::NotStopped], "and reported again");
}

#[test]
fn a_look_that_began_before_a_command_proves_nothing_after_it() {
    let mut bench = Bench::running();
    assert_eq!(bench.look(Idle, There), [], "a pause between two steps");
    bench.wait(600);
    let before = bench.now;
    assert_eq!(bench.stop(), [Act::AskStop], "asked");
    bench.now += LOOK_MS;
    assert_eq!(bench.look_from(before, Idle, There), [], "it looked no later than the request");
    assert_eq!(bench.look(Idle, There), [], "the first look after it");
    bench.wait(SETTLE_MS - LOOK_MS + 10);
    assert_eq!(bench.look(Idle, There), [], "half a second after the old one, not after that");
}

#[test]
fn a_look_from_before_a_command_does_not_show_what_came_of_it() {
    let mut bench = Bench::given();
    for began in [bench.now - 1, bench.now] {
        assert_eq!(bench.look_from(began, Busy, There), [], "it was at work before it was given");
        assert_eq!(bench.phase(), Some(Phase::Starting), "so not on the task");
    }
    let mut bench = Bench::running();
    assert_eq!(bench.stop(), [Act::AskStop], "asked");
    assert_eq!(bench.until_due(ASK_MS), [Act::Kill], "ended");
    for began in [bench.now - 1, bench.now] {
        assert_eq!(bench.look_from(began, Busy, There), [], "it was there before that");
    }
}

#[test]
fn a_look_that_overlaps_the_first_of_a_run_counts_as_well() {
    let mut bench = Bench::running();
    let second = bench.now + 2;
    assert_eq!(bench.look(Idle, There), [], "the first of a run");
    let mut against = bench.clone();
    assert_eq!(bench.look_from(second, Idle, There), [], "the second began before that came");
    assert_eq!(against.look_from(second, Busy, There), [], "and agrees, or says that it acts");
    bench.wait(SETTLE_MS - 1);
    against.wait(SETTLE_MS - 1);
    assert_eq!(bench.look(Idle, There), [Act::Ended(End::Idle)], "half a second after the first");
    assert_eq!(against.look(Idle, There), [], "or the run starts over");
}

#[test]
fn a_look_that_finds_it_there_speaks_against_gone() {
    let mut bench = Bench::given();
    let second = bench.now + 2;
    assert_eq!(bench.look(Unknown, Gone), [], "the first of a run");
    assert_eq!(bench.look_from(second, Idle, There), [], "it is there");
    bench.wait(SETTLE_MS - 1);
    assert_eq!(bench.look(Unknown, Gone), [], "the run starts over");
}

#[test]
fn a_look_begun_before_the_driver_was_found_acting_starts_no_run() {
    let mut bench = Bench::running();
    let second = bench.now + 2;
    assert_eq!(bench.look(Busy, There), [], "it acts");
    assert_eq!(bench.look_from(second, Idle, There), [], "what this one saw may be older");
    bench.wait(SETTLE_MS - 1);
    assert_eq!(bench.look(Idle, There), [], "so this is the first of a run");
    bench.wait(SETTLE_MS - 1);
    assert_eq!(bench.look(Idle, There), [Act::Ended(End::Idle)], "and this ends it");
}

#[test]
fn looks_start_over_once_a_driver_has_had_30_seconds_to_begin() {
    let given = (Bench::given(), vec![Act::NotBegun], End::NotBegun);
    let reported = (Bench::reported(), vec![], End::Stopped);
    for (mut bench, says, end) in [given, reported] {
        assert_eq!(bench.until_due(BEGIN_MS), says, "the 30 s are over");
        let before = bench.now - 1;
        bench.now += LOOK_MS;
        assert_eq!(bench.look_from(before, Idle, There), [], "it could still begin then");
        bench.wait(SETTLE_MS - 1);
        assert_eq!(bench.look(Idle, There), [], "so that look started no run");
        bench.wait(SETTLE_MS - 1);
        assert_eq!(bench.look(Idle, There), [Act::Ended(end)], "the first one since did");
    }
}

#[test]
fn a_driver_first_seen_to_begin_after_the_request_is_asked_again() {
    let mut bench = Bench::given();
    assert_eq!(bench.stop(), [Act::AskStop], "it had nothing to stop yet");
    assert_eq!(bench.look(Idle, There), [], "it may be about to begin");
    assert_eq!(bench.look(Busy, There), [Act::AskStop], "it does, and is asked again");
    assert_eq!(bench.look(Busy, There), [], "once");
    assert_eq!(bench.settle(Idle, There), [Act::Ended(End::Stopped)], "it stopped");
}

#[test]
fn a_look_under_way_at_the_request_can_show_that_the_driver_had_begun() {
    let mut bench = Bench::given();
    let began = bench.now + 1;
    bench.wait(LOOK_MS / 2);
    assert_eq!(bench.stop(), [Act::AskStop], "it was not seen to begin yet");
    bench.wait(LOOK_MS / 2);
    assert_eq!(bench.look_from(began, Busy, There), [Act::AskStop], "it had, so it is asked again");
    assert_eq!(bench.settle(Idle, There), [Act::Ended(End::Stopped)], "and need not be ended");
}

#[test]
fn a_driver_that_begins_long_after_its_30_seconds_is_asked_again_too() {
    let mut bench = Bench::given();
    assert_eq!(bench.until_due(BEGIN_MS), [Act::NotBegun], "the user is told");
    assert_eq!(bench.stop(), [Act::AskStop], "it had nothing to stop yet");
    let mut idle = bench.clone();
    assert_eq!(bench.look(Busy, There), [Act::AskStop], "it begins, and is asked again");
    assert_eq!(bench.look(Busy, There), [], "once");
    assert_eq!(idle.settle(Idle, There), [Act::Ended(End::Stopped)], "or it never does");
}

#[test]
fn a_driver_that_stays_idle_after_the_request_is_not_believed_to_have_stopped() {
    let mut bench = Bench::given();
    let asked = bench.now;
    assert_eq!(bench.stop(), [Act::AskStop], "it had nothing to stop yet");
    assert_eq!(bench.settle(Idle, There), [], "it may still be about to begin");
    let left = asked + ASK_MS - bench.now;
    assert_eq!(bench.until_due(left), [Act::Kill], "so its processes are ended");
}

#[test]
fn a_driver_started_again_while_it_is_ended_is_ended_again() {
    let mut bench = Bench::running();
    assert_eq!(bench.stop(), [Act::AskStop], "asked");
    assert_eq!(bench.until_due(ASK_MS), [Act::Kill], "ended");
    assert_eq!(bench.look(Unknown, Gone), [], "gone, for one look");
    for back in [Busy, Idle, Unknown] {
        bench.wait(300);
        assert_eq!(bench.look(back, There), [Act::Kill], "it is back, {back:?}");
    }
    assert_eq!(bench.settle(Unknown, Gone), [Act::Ended(End::Killed)], "gone for good");
}

#[test]
fn an_idle_driver_that_would_not_exit_is_over_only_after_30_seconds() {
    let mut bench = Bench::reported();
    let reported = bench.now;
    assert_eq!(bench.settle(Idle, There), [], "started again, it may go on with the task");
    let left = reported + BEGIN_MS - bench.now;
    assert_eq!(bench.until_due(left), [], "nothing new to say");
    assert_eq!(bench.settle(Idle, There), [Act::Ended(End::Stopped)], "it did not");
}

#[test]
fn a_driver_that_goes_on_after_the_report_is_over_as_soon_as_it_is_idle() {
    let mut bench = Bench::reported();
    assert_eq!(bench.look(Busy, There), [], "it goes on");
    assert_eq!(bench.hands.next_deadline(), None, "so there is nothing to wait for");
    assert_eq!(bench.settle(Idle, There), [Act::Ended(End::Stopped)], "until it stops");
}

#[test]
fn a_task_that_could_not_be_handed_over_ends_the_handoff() {
    let mut bench = Bench::started();
    assert_eq!(bench.undelivered(), [Act::Ended(End::NotReady)], "it could not be opened");
    let mut bench = Bench::given();
    assert_eq!(bench.undelivered(), [Act::Ended(End::NotReady)], "nowhere to put the task");
    let mut bench = Bench::given();
    assert_eq!(bench.stop(), [Act::AskStop], "the stop comes before the task went out");
    assert_eq!(bench.undelivered(), [Act::Ended(End::Withdrawn)], "and it never does");
    let mut bench = Bench::given();
    assert_eq!(bench.until_due(BEGIN_MS), [Act::NotBegun], "it takes long");
    assert_eq!(bench.stop(), [Act::AskStop], "but the stop still comes first");
    assert_eq!(bench.undelivered(), [Act::Ended(End::Withdrawn)], "so it never goes out");
}

#[test]
fn a_driver_seen_acting_has_the_task_whatever_the_hand_over_says() {
    let mut bench = Bench::running();
    assert_eq!(bench.undelivered(), [], "it is acting");
    assert_eq!(bench.stop(), [Act::AskStop], "asked");
    assert_eq!(bench.undelivered(), [], "it may act on");
    assert_eq!(bench.until_due(ASK_MS), [Act::Kill], "ended");
    assert_eq!(bench.undelivered(), [], "only a look proves it gone");
    assert_eq!(bench.until_due(KILL_MS), [Act::NotStopped], "reported");
    assert_eq!(bench.undelivered(), [], "still");
}

#[test]
fn proof_that_arrives_with_a_deadline_comes_first() {
    let mut bench = Bench::running();
    let asked = bench.now;
    assert_eq!(bench.stop(), [Act::AskStop], "asked");
    bench.wait(ASK_MS - SETTLE_MS - 2 * LOOK_MS);
    assert_eq!(bench.look(Idle, There), [], "idle");
    bench.now = asked + ASK_MS;
    let look = bench.look_from(bench.now - LOOK_MS, Idle, There);
    assert_eq!(look, [Act::Ended(End::Stopped)], "it stopped in time, so nothing is ended");
}

#[test]
fn a_late_input_still_meets_the_deadlines_that_passed() {
    let mut bench = Bench::running();
    assert_eq!(bench.stop(), [Act::AskStop], "asked");
    bench.now += ASK_MS + 700;
    assert_eq!(bench.look(Unknown, There), [Act::Kill], "a look brings the overdue deadline");
}

#[test]
fn two_drivers_never_share_a_desktop() {
    let mut bench = Bench::started();
    assert_eq!(bench.start(2, PC), Err(Refused::Taken(job(1))), "the PC is taken");
    assert_eq!(bench.start(1, Desktop(1)), Err(Refused::Open), "job 1 is open already");
    assert_eq!(bench.start(2, Desktop(1)), Ok(vec![Act::Open]), "another desktop is free");
    assert_eq!(bench.hands.on(Desktop(1)), Some(job(2)), "and is job 2's");
    let mut out = Vec::new();
    bench.hands.stop(Some(job(1)), ms(bench.now), &mut out);
    assert_eq!(bench.start(3, PC), Ok(vec![Act::Open]), "the PC is free again");
}

#[test]
fn at_most_eight_handoffs_are_open() {
    let mut bench = Bench { hands: Handoffs::default(), now: 1_000 };
    let count = u32::try_from(MAX_OPEN).unwrap();
    for n in 0..count {
        assert_eq!(bench.start(u64::from(n), Desktop(n)), Ok(vec![Act::Open]), "{n} fits");
    }
    assert_eq!(bench.start(99, Desktop(99)), Err(Refused::Full), "one too many");
    let said = [Refused::Open, Refused::Taken(job(1)), Refused::Full].map(|r| r.to_string());
    let [open, taken, full] = said;
    assert_eq!(open, "this job is handed off already", "Open");
    assert_eq!(taken, format!("{} has the desktop", job(1)), "Taken");
    assert_eq!(full, "8 handoffs are open", "Full");
}

#[test]
fn an_input_for_a_job_that_was_not_handed_off_does_nothing() {
    let mut bench = Bench::running();
    let before = bench.hands.clone();
    let mut out = Vec::new();
    let look = Look { began: ms(bench.now), acting: Idle, processes: Gone };
    bench.now += LOOK_MS;
    bench.hands.look(job(9), look, ms(bench.now), &mut out);
    bench.hands.undelivered(job(9), ms(bench.now), &mut out);
    bench.hands.stop(Some(job(9)), ms(bench.now), &mut out);
    assert_eq!(out, [], "nothing to do");
    assert_eq!(bench.hands, before, "and nothing changed");
    assert_eq!(bench.hands.phase(job(9)), None, "it has no phase");
}

#[test]
fn moving_every_instant_moves_what_follows_and_nothing_else() {
    let mut bench = Bench::running();
    assert_eq!(bench.stop(), [Act::AskStop], "asked");
    bench.wait(300);
    assert_eq!(bench.look(Idle, There), [], "a look");
    let mut moved = Bench { hands: bench.hands.earlier_by(ms(700).0), now: bench.now - 700 };
    for _ in 0..12 {
        assert_eq!(bench.look(Unknown, There), moved.look(Unknown, There), "the same acts");
        bench.now += 450;
        moved.now += 450;
        assert_eq!(bench.hands.earlier_by(ms(700).0), moved.hands, "the same state, 0.7 s apart");
    }
    assert_eq!(bench.phase(), Some(Phase::NotStopped), "through every deadline");
}
