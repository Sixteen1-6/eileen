use eileen_contracts::ids::MonoTime;

use super::settings::Scripting;
use super::{
    AGE_SLACK_NS, Asked, Call, HELLO_NS, Hello, LOOK_AT_IT, LOST_HELLO_NS, NOT_YET, POLL_NS,
    Process, ResolveGate, SAY_AFTER_NS, STARTING, STARTING_NS, Silence, Step, WAIT_NS,
};

mod random;

const MS: u64 = 1_000_000;
const SECOND: u64 = 1_000 * MS;
const MINUTE: u64 = 60 * SECOND;
/// When every test starts, so that Resolve can have been open for longer.
const START: u64 = 1_000 * MINUTE;

fn ready() -> Hello {
    Hello::Ready { version: "21.0.1".to_owned() }
}

/// What the process check shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shown {
    Closed,
    Fails,
    /// One with this process id, opened at this time.
    Open(u32, u64),
    /// The same, where the check cannot tell since when.
    OpenSinceEver(u32),
}

/// The sidecar around a gate: a clock, a process check, a settings file, and a bridge that
/// reports each `hello` after `stall`.
struct Desk {
    gate: ResolveGate,
    now: u64,
    shown: Shown,
    hello: Hello,
    stall: u64,
    on_its_way: Vec<(u64, Asked)>,
    asked: Vec<Asked>,
    scripting: Scripting,
    hellos: Vec<u64>,
    reads: usize,
    said: Vec<(u64, &'static str)>,
}

impl Desk {
    fn new(shown: Shown) -> Self {
        Self {
            gate: ResolveGate::default(),
            now: START,
            shown,
            hello: Hello::Nothing,
            stall: 0,
            on_its_way: Vec::new(),
            asked: Vec::new(),
            scripting: Scripting::Local,
            hellos: Vec::new(),
            reads: 0,
            said: Vec::new(),
        }
    }

    fn just_opened() -> Self {
        Self::new(Shown::Open(7, START))
    }

    fn long_open() -> Self {
        Self::new(Shown::Open(7, START - 60 * MINUTE))
    }

    fn open_since_ever() -> Self {
        Self::new(Shown::OpenSinceEver(7))
    }

    /// One that has answered.
    fn answering() -> Self {
        Self::long_open().answers()
    }

    /// One that has answered, and then a call got nothing back.
    fn gone_silent() -> Self {
        Self::long_open().goes_silent()
    }

    fn answers(mut self) -> Self {
        self.hello = ready();
        assert_eq!(self.at_once(), Some(Step::Send));
        self.hellos.clear();
        self.reads = 0;
        self
    }

    fn goes_silent(self) -> Self {
        let mut desk = self.answers();
        desk.gate.on_lost_call();
        desk.hello = Hello::Nothing;
        desk
    }

    fn process(&self) -> Process {
        match self.shown {
            Shown::Closed => Process::Closed,
            Shown::Fails => Process::Unknown,
            Shown::Open(pid, since) => Process::Running { pid, age_ns: Some(self.now - since) },
            Shown::OpenSinceEver(pid) => Process::Running { pid, age_ns: None },
        }
    }

    /// The steps `call` takes at this moment, and its end when it has one.
    fn steps(&mut self, call: &mut Call) -> Option<Step> {
        for _ in 0..5 {
            let now = self.now;
            for (_, asked) in self.on_its_way.extract_if(.., |(at, _)| *at <= now) {
                self.gate.on_hello(asked, self.hello.clone());
            }
            match self.gate.step(call, self.process(), MonoTime(now)) {
                Step::Hello(asked) => {
                    self.hellos.push(now);
                    self.asked.push(asked);
                    self.on_its_way.push((now.saturating_add(self.stall), asked));
                }
                Step::ReadSettings => {
                    self.reads += 1;
                    self.gate.on_settings(self.scripting);
                }
                Step::Say(line) => self.said.push((now, line)),
                Step::Wait => return None,
                end @ (Step::Send | Step::NotRunning | Step::Silent(_)) => return Some(end),
            }
        }
        panic!("it asks for more and more");
    }

    /// The end of a new call, when that comes at once.
    fn at_once(&mut self) -> Option<Step> {
        self.steps(&mut Call::default())
    }

    /// Lets `call` take its steps for `ns`, or until it ends.
    fn run(&mut self, call: &mut Call, ns: u64) -> Option<Step> {
        let until = self.now + ns;
        while self.now < until {
            let end = self.steps(call);
            if end.is_some() {
                return end;
            }
            self.now += POLL_NS;
        }
        None
    }

    /// The end of a new call, and how long it took.
    fn whole_call(&mut self) -> (Step, u64) {
        let since = self.now;
        let end = self.run(&mut Call::default(), 10 * MINUTE).unwrap();
        (end, self.now - since)
    }
}

#[test]
fn a_closed_resolve_is_answered_at_once_without_the_bridge() {
    let mut desk = Desk::new(Shown::Closed);
    assert_eq!(desk.at_once(), Some(Step::NotRunning));
    assert_eq!((desk.hellos.len(), desk.reads), (0, 0));

    let mut answering = Desk::answering();
    answering.shown = Shown::Closed;
    assert_eq!(answering.at_once(), Some(Step::NotRunning), "the process check comes first");
    assert_eq!(answering.gate.version(), None);
    answering.shown = Shown::Fails;
    answering.now += POLL_NS;
    assert_eq!(answering.at_once(), Some(Step::Send));
    assert_eq!(answering.hellos.len(), 1, "whatever runs now is asked first");
}

#[test]
fn resolve_is_asked_before_the_first_call_and_then_no_more() {
    let mut desk = Desk::open_since_ever();
    desk.hello = ready();
    assert_eq!(desk.at_once(), Some(Step::Send));
    assert_eq!(desk.hellos, [START]);
    assert_eq!(desk.gate.version(), Some("21.0.1"));
    desk.now += 60 * MINUTE;
    assert_eq!(desk.at_once(), Some(Step::Send));
    assert_eq!((desk.hellos.len(), desk.reads), (1, 1));
}

#[test]
fn hello_is_sent_every_half_second_until_resolve_answers() {
    let mut desk = Desk::just_opened();
    let mut call = Call::default();
    assert_eq!(desk.run(&mut call, 2 * SECOND), None);
    assert_eq!(desk.hellos, [0, 500, 1_000, 1_500].map(|ms| START + ms * MS));
    desk.hello = ready();
    assert_eq!(desk.run(&mut call, 10 * SECOND), Some(Step::Send));
    assert_eq!((desk.hellos.len(), desk.reads), (5, 1), "the settings are read once a call");
    assert_eq!(desk.said, []);
}

#[test]
fn one_hello_at_a_time_asks_for_every_call() {
    let mut desk = Desk::just_opened();
    desk.stall = 4 * SECOND;
    let mut calls = [Call::default(), Call::default()];
    for _ in 0..20 {
        for call in &mut calls {
            assert_eq!(desk.steps(call), None);
            assert_eq!(desk.on_its_way.len(), 1);
        }
        desk.now += POLL_NS;
    }
    assert_eq!(desk.hellos, [0, 4, 8].map(|s| START + s * SECOND));
    desk.hello = ready();
    desk.now += 2 * SECOND;
    assert_eq!(calls.each_mut().map(|call| desk.steps(call)), [Some(Step::Send); 2]);
}

#[test]
fn a_hello_that_nobody_reports_blocks_no_one_for_long() {
    let mut desk = Desk::just_opened();
    desk.stall = u64::MAX;
    assert_eq!(desk.at_once(), None, "this call is cancelled, and its hello with it");
    desk.now += SECOND;
    assert_eq!(desk.whole_call(), (Step::Silent(Silence::SlowStart), WAIT_NS));
    let every_ten: Vec<u64> = (0..=6).map(|turn| START + turn * LOST_HELLO_NS).collect();
    assert_eq!(desk.hellos, every_ten);
    desk.hello = ready();
    desk.stall = 0;
    desk.now += 60 * MINUTE;
    assert_eq!(desk.at_once(), Some(Step::Send));
}

#[test]
fn a_late_answer_still_counts() {
    let mut desk = Desk::just_opened();
    desk.stall = 2 * LOST_HELLO_NS;
    let mut call = Call::default();
    assert_eq!(desk.run(&mut call, LOST_HELLO_NS + POLL_NS), None);
    assert_eq!(desk.hellos.len(), 2, "the first was given up");
    let first = desk.on_its_way.remove(0).1;
    desk.gate.on_hello(first, ready());
    assert_eq!(desk.steps(&mut call), Some(Step::Send));
    let second = desk.on_its_way.remove(0).1;
    desk.gate.on_hello(second, Hello::Nothing);
    assert_eq!(desk.at_once(), Some(Step::Send), "it has answered since that one was sent");
}

#[test]
fn nothing_is_blamed_while_resolve_starts() {
    let slow = Step::Silent(Silence::SlowStart);
    for scripting in [Scripting::Local, Scripting::NotLocal, Scripting::Unknown] {
        let mut desk = Desk { scripting, ..Desk::just_opened() };
        for _ in 0..2 {
            assert_eq!(desk.whole_call(), (slow, WAIT_NS), "{scripting:?}");
            desk.now += SECOND;
        }
        let mut call = Call::default();
        assert_eq!(desk.run(&mut call, 50 * SECOND), None, "{scripting:?}");
        desk.hello = ready();
        assert_eq!(desk.steps(&mut call), Some(Step::Send), "{scripting:?}");
        assert_eq!(desk.said.iter().filter(|(_, line)| *line == STARTING).count(), 3);
    }
}

#[test]
fn a_failed_check_does_not_make_a_starting_resolve_any_older() {
    let slow = Step::Silent(Silence::SlowStart);
    for later in [Shown::Fails, Shown::OpenSinceEver(7)] {
        let mut desk = Desk::just_opened();
        let mut call = Call::default();
        assert_eq!(desk.run(&mut call, 59 * SECOND), None);
        desk.shown = later;
        assert_eq!(desk.run(&mut call, 2 * SECOND), Some(slow), "{later:?}");
        desk.now += SECOND;
        assert_eq!(desk.whole_call(), (slow, WAIT_NS), "{later:?}");
        assert_eq!(desk.said.last().unwrap().1, STARTING);
        // Its time to start runs out all the same.
        desk.now = START + STARTING_NS;
        assert_eq!(desk.whole_call(), (Step::Silent(Silence::Stuck), WAIT_NS), "{later:?}");
    }
}

#[test]
fn a_clock_set_forward_does_not_make_a_starting_resolve_any_older() {
    // The check works out an age from the computer's clock, which is set while Resolve starts.
    let mut desk = Desk::just_opened();
    let mut call = Call::default();
    assert_eq!(desk.run(&mut call, 30 * SECOND), None);
    desk.shown = Shown::Open(7, START - 60 * MINUTE);
    assert_eq!(desk.run(&mut call, MINUTE), Some(Step::Silent(Silence::SlowStart)));
    // It is still the same one when the clock is set back.
    desk.hello = ready();
    desk.now += SECOND;
    assert_eq!(desk.at_once(), Some(Step::Send));
    desk.shown = Shown::Open(7, START);
    desk.hellos.clear();
    assert_eq!(desk.at_once(), Some(Step::Send));
    assert_eq!(desk.hellos.len(), 0);
}

#[test]
fn the_user_hears_after_three_seconds_what_a_call_waits_for() {
    let cases = [
        (Desk::just_opened(), STARTING),
        (Desk::open_since_ever(), NOT_YET),
        (Desk::new(Shown::Fails), NOT_YET),
        (Desk::long_open(), LOOK_AT_IT),
        (Desk::gone_silent(), LOOK_AT_IT),
        (Desk::open_since_ever().goes_silent(), LOOK_AT_IT),
        (Desk::just_opened().goes_silent(), LOOK_AT_IT),
    ];
    for (mut desk, line) in cases {
        assert_eq!(desk.run(&mut Call::default(), 20 * SECOND), None);
        assert_eq!(desk.said, [(START + SAY_AFTER_NS, line)]);
    }
    let mut quick = Desk::just_opened();
    let mut call = Call::default();
    assert_eq!(quick.run(&mut call, SAY_AFTER_NS), None);
    quick.hello = ready();
    assert_eq!(quick.steps(&mut call), Some(Step::Send));
    assert_eq!(quick.said, [], "a quick start is not worth a word");
}

#[test]
fn calls_share_a_line_and_a_later_one_hears_it_again() {
    let mut desk = Desk::just_opened();
    let mut calls = [Call::default(), Call::default()];
    for _ in 0..20 {
        for call in &mut calls {
            assert_eq!(desk.steps(call), None);
        }
        desk.now += POLL_NS;
    }
    assert_eq!(desk.said, [(START + SAY_AFTER_NS, STARTING)]);
    let later = desk.now;
    assert_eq!(desk.run(&mut Call::default(), 20 * SECOND), None);
    assert_eq!(desk.said[1..], [(later + SAY_AFTER_NS, STARTING)]);
}

#[test]
fn a_call_has_its_own_time_whatever_came_before() {
    let mut unreported = Desk::just_opened();
    unreported.stall = u64::MAX;
    assert_eq!(unreported.at_once(), None);
    unreported.stall = 0;
    let mut cancelled = Desk::just_opened();
    assert_eq!(cancelled.run(&mut Call::default(), 2 * SECOND), None);
    for mut desk in [Desk::just_opened(), Desk::gone_silent(), unreported, cancelled] {
        desk.now += 10 * MINUTE;
        desk.hellos.clear();
        assert_eq!(desk.at_once(), None);
        assert_eq!(desk.hellos, [desk.now], "Resolve is asked, and nothing is said before");
        assert_eq!(desk.said, []);
        desk.hello = ready();
        desk.now += POLL_NS;
        assert_eq!(desk.at_once(), Some(Step::Send));
    }
}

#[test]
fn settings_that_do_not_say_local_end_a_call_at_the_first_silence() {
    for stall in [0, 4 * SECOND] {
        let cases = [
            (Desk::just_opened(), Scripting::Off, Silence::ScriptingOff),
            (Desk::long_open(), Scripting::Off, Silence::ScriptingOff),
            (Desk::open_since_ever(), Scripting::Off, Silence::ScriptingOff),
            (Desk::long_open(), Scripting::NotLocal, Silence::Unexplained),
        ];
        for (mut desk, scripting, why) in cases {
            desk.scripting = scripting;
            desk.stall = stall;
            assert_eq!(desk.whole_call(), (Step::Silent(why), stall), "{scripting:?}");
            assert_eq!(desk.hellos.len(), 1, "Resolve is asked all the same");
            assert_eq!(desk.said, [], "there are no two sentences a second apart");
        }
    }
}

#[test]
fn a_call_that_waits_behind_anothers_hello_hears_of_it() {
    let mut desk = Desk { scripting: Scripting::Off, ..Desk::long_open() };
    desk.stall = 4 * SECOND;
    assert_eq!(desk.at_once(), None, "this call is cancelled");
    desk.now += SECOND;
    let since = desk.now;
    assert_eq!(desk.whole_call(), (Step::Silent(Silence::ScriptingOff), 7 * SECOND));
    assert_eq!(desk.hellos, [START, START + 4 * SECOND], "only its own can end it");
    assert_eq!(desk.said, [(since + HELLO_NS, NOT_YET)]);
}

#[test]
fn what_the_settings_said_before_ends_no_call() {
    let mut desk = Desk { scripting: Scripting::Off, ..Desk::long_open() };
    assert_eq!(desk.at_once(), Some(Step::Silent(Silence::ScriptingOff)));
    // The user sets it to Local, and the next `hello` is back before the file is read again.
    desk.now += SECOND;
    let (now, process) = (MonoTime(desk.now), desk.process());
    let mut call = Call::default();
    assert_eq!(desk.gate.step(&mut call, process, now), Step::ReadSettings);
    let Step::Hello(asked) = desk.gate.step(&mut call, process, now) else {
        panic!("Resolve is not asked");
    };
    desk.gate.on_hello(asked, Hello::Nothing);
    assert_eq!(desk.gate.step(&mut call, process, now), Step::Wait);
    desk.gate.on_settings(Scripting::Local);
    assert_eq!(desk.run(&mut call, 50 * SECOND), None);
}

#[test]
fn a_bridge_that_is_slow_says_nothing_of_resolve() {
    let mut silent_before = Desk::long_open();
    assert_eq!(silent_before.whole_call().1, WAIT_NS);
    silent_before.now += SECOND;
    let cases = [
        (Desk { scripting: Scripting::Off, ..Desk::long_open() }, Silence::ScriptingOff),
        (Desk { scripting: Scripting::NotLocal, ..Desk::long_open() }, Silence::Unexplained),
        (silent_before, Silence::Stuck),
    ];
    for (mut desk, why) in cases {
        desk.hello = Hello::NoReply;
        desk.stall = HELLO_NS;
        desk.asked.clear();
        desk.said.clear();
        assert_eq!(desk.whole_call(), (Step::Silent(why), WAIT_NS));
        assert_eq!(desk.said.len(), 1, "a wait of a minute is announced");
        // The next one starts it again, and the answer comes after all.
        desk.now += SECOND;
        desk.asked.clear();
        let mut call = Call::default();
        assert_eq!(desk.run(&mut call, 9 * SECOND), None, "{why:?}");
        desk.gate.on_hello(desk.asked[0], ready());
        assert_eq!(desk.steps(&mut call), Some(Step::Send), "{why:?}");
    }
}

#[test]
fn an_answer_is_never_taken_for_silence() {
    let mut desk = Desk { scripting: Scripting::NotLocal, ..Desk::new(Shown::Fails) };
    desk.hello = ready();
    desk.stall = 300 * MS;
    let mut call = Call::default();
    assert_eq!(desk.steps(&mut call), None);
    // The first check that works does not say which one answered.
    desk.shown = Shown::Open(8, START - 60 * MINUTE);
    desk.now += POLL_NS;
    assert_eq!(desk.steps(&mut call), None);
    desk.now += POLL_NS;
    assert_eq!(desk.steps(&mut call), Some(Step::Send));
    assert_eq!(desk.hellos.len(), 2);
}

#[test]
fn an_answer_outweighs_the_settings() {
    let mut desk = Desk::answering();
    desk.scripting = Scripting::Off;
    desk.gate.on_lost_call();
    desk.now += POLL_NS;
    assert_eq!(desk.at_once(), Some(Step::Send));
    desk.gate.on_lost_call();
    desk.hello = Hello::Nothing;
    desk.now += POLL_NS;
    assert_eq!(desk.whole_call(), (Step::Silent(Silence::Stopped), WAIT_NS));
}

#[test]
fn a_minute_of_silence_ends_with_what_is_known() {
    let cases = [
        (Desk::just_opened(), Scripting::Local, Silence::SlowStart),
        (Desk::just_opened(), Scripting::Unknown, Silence::SlowStart),
        (Desk::just_opened(), Scripting::NotLocal, Silence::SlowStart),
        (Desk::open_since_ever(), Scripting::Local, Silence::Stuck),
        (Desk::open_since_ever(), Scripting::Unknown, Silence::Unexplained),
        (Desk::open_since_ever(), Scripting::NotLocal, Silence::Unexplained),
        (Desk::long_open(), Scripting::Local, Silence::Stuck),
        (Desk::long_open(), Scripting::Unknown, Silence::Unexplained),
        (Desk::gone_silent(), Scripting::Local, Silence::Stopped),
        (Desk::gone_silent(), Scripting::NotLocal, Silence::Stopped),
        (Desk::gone_silent(), Scripting::Unknown, Silence::Stopped),
        (Desk::gone_silent(), Scripting::Off, Silence::Stopped),
    ];
    for (mut desk, scripting, why) in cases {
        desk.scripting = scripting;
        assert_eq!(desk.whole_call(), (Step::Silent(why), WAIT_NS), "{scripting:?}");
        assert_eq!(desk.said.len(), 1, "{scripting:?}");
    }
}

#[test]
fn a_call_waits_for_a_minute_of_its_own() {
    for scripting in [Scripting::Local, Scripting::NotLocal] {
        let mut desk = Desk { scripting, ..Desk::just_opened() };
        let mut first = Call::default();
        assert_eq!(desk.run(&mut first, 50 * SECOND), None);
        let mut second = Call::default();
        assert_eq!(desk.run(&mut second, 10 * SECOND), None);
        assert_eq!(desk.steps(&mut first), Some(Step::Silent(Silence::SlowStart)));
        assert_eq!(desk.run(&mut second, 20 * SECOND), None, "{scripting:?}");
        desk.hello = ready();
        assert_eq!(desk.steps(&mut second), Some(Step::Send));
    }
}

#[test]
fn a_slow_start_is_not_called_stuck() {
    let mut desk = Desk::just_opened();
    let mut ends = Vec::new();
    while desk.now < START + STARTING_NS + MINUTE {
        let end = desk.whole_call();
        ends.push((desk.now - START, end.0));
        desk.now += SECOND;
    }
    let (slow, stuck) = (Step::Silent(Silence::SlowStart), Step::Silent(Silence::Stuck));
    assert_eq!(ends[..2], [(60 * SECOND, slow), (121 * SECOND, slow)]);
    assert_eq!(ends[2], (182 * SECOND, stuck), "it had its time to start, and then its minute");
    assert_eq!(ends[3], (183 * SECOND, stuck), "and no more waits");
}

#[test]
fn only_a_minute_of_its_own_silence_uses_up_resolves_time() {
    // No check could tell its age, until one shows that it had just been opened.
    let mut desk = Desk::open_since_ever();
    assert_eq!(desk.whole_call(), (Step::Silent(Silence::Stuck), WAIT_NS));
    desk.shown = Shown::Open(7, START);
    desk.now += SECOND;
    assert_eq!(desk.whole_call(), (Step::Silent(Silence::SlowStart), WAIT_NS));

    // The bridge answered nothing for a minute, so Resolve was not heard.
    let mut desk = Desk { hello: Hello::NoReply, ..Desk::long_open() };
    assert_eq!(desk.whole_call(), (Step::Silent(Silence::Stuck), WAIT_NS));
    desk.hello = Hello::Nothing;
    desk.now += SECOND;
    assert_eq!(desk.whole_call(), (Step::Silent(Silence::Stuck), WAIT_NS));
}

#[test]
fn after_a_silent_minute_the_next_call_asks_only_once() {
    let mut desk = Desk::long_open();
    let stuck = Step::Silent(Silence::Stuck);
    assert_eq!(desk.whole_call(), (stuck, WAIT_NS));
    desk.stall = 4 * SECOND;
    desk.hellos.clear();
    desk.said.clear();
    for asked in 1..=3 {
        desk.now += SECOND;
        assert_eq!(desk.whole_call(), (stuck, 4 * SECOND), "call {asked}");
        assert_eq!((desk.hellos.len(), desk.said.len()), (asked, 0));
    }

    // An answer starts all over: the next silence gets a whole minute again.
    desk.stall = 0;
    desk.hello = ready();
    desk.now += SECOND;
    assert_eq!(desk.at_once(), Some(Step::Send));
    desk.gate.on_lost_call();
    desk.hello = Hello::Nothing;
    desk.now += SECOND;
    assert_eq!(desk.whole_call(), (Step::Silent(Silence::Stopped), WAIT_NS));
}

#[test]
fn a_call_that_nobody_waits_for_ends_with_the_first_hello() {
    let slow_bridge = Desk { hello: Hello::NoReply, ..Desk::long_open() };
    for mut desk in [Desk::just_opened(), Desk::long_open(), Desk::gone_silent(), slow_bridge] {
        desk.stall = 4 * SECOND;
        desk.now += SECOND;
        let end = desk.run(&mut Call::quiet(), MINUTE);
        assert!(matches!(end, Some(Step::Silent(_))), "{end:?}");
        assert_eq!(desk.now, START + 5 * SECOND);
        assert_eq!((desk.hellos.len(), desk.reads, desk.said.len()), (1, 0, 0));
        desk.hello = ready();
        desk.stall = 0;
        assert_eq!(desk.steps(&mut Call::quiet()), Some(Step::Send));
    }
    let closed = Desk::new(Shown::Closed).steps(&mut Call::quiet());
    assert_eq!(closed, Some(Step::NotRunning));
}

#[test]
fn polls_take_nothing_from_the_users_call() {
    let mut desk = Desk::long_open();
    let polls = |desk: &mut Desk| {
        for _ in 0..30 {
            assert_eq!(desk.steps(&mut Call::quiet()), Some(Step::Silent(Silence::Unexplained)));
            desk.now += 5 * SECOND;
        }
    };
    polls(&mut desk);
    let since = desk.now;
    let mut call = Call::default();
    for _ in 0..WAIT_NS / POLL_NS {
        assert_eq!(desk.steps(&mut call), None, "no poll has used up its minute");
        assert!(matches!(desk.steps(&mut Call::quiet()), None | Some(Step::Silent(_))));
        desk.now += POLL_NS;
    }
    assert_eq!(desk.steps(&mut call), Some(Step::Silent(Silence::Stuck)));
    assert_eq!(desk.said, [(since + SAY_AFTER_NS, LOOK_AT_IT)], "nor its line");
}

#[test]
fn a_call_that_the_settings_ended_was_no_silent_minute() {
    let mut desk = Desk { scripting: Scripting::Off, ..Desk::open_since_ever() };
    assert_eq!(desk.whole_call(), (Step::Silent(Silence::ScriptingOff), 0));
    // The user has set it to Local, and the Preferences window is still open.
    desk.scripting = Scripting::Local;
    desk.now += 20 * SECOND;
    let mut call = Call::default();
    assert_eq!(desk.run(&mut call, 30 * SECOND), None);
    desk.hello = ready();
    assert_eq!(desk.steps(&mut call), Some(Step::Send));
}

#[test]
fn a_resolve_that_closes_ends_the_call_and_its_answer_counts_for_nothing() {
    let mut desk = Desk::just_opened();
    desk.stall = SECOND;
    let mut call = Call::default();
    assert_eq!(desk.steps(&mut call), None);
    desk.shown = Shown::Closed;
    assert_eq!(desk.steps(&mut call), Some(Step::NotRunning));

    desk.shown = Shown::Open(8, desk.now);
    desk.hello = ready();
    let mut next = Call::default();
    assert_eq!(desk.steps(&mut next), None);
    desk.now += SECOND;
    assert_eq!(desk.steps(&mut next), None, "that was the answer of the one that closed");
    assert_eq!(desk.hellos, [START, START + SECOND]);
    desk.now += SECOND;
    assert_eq!(desk.steps(&mut next), Some(Step::Send));
}

#[test]
fn another_resolve_starts_over() {
    let mut desk = Desk::answering();
    assert_eq!(desk.at_once(), Some(Step::Send));
    desk.hello = Hello::Nothing;
    for pid in [8, 9] {
        desk.shown = Shown::OpenSinceEver(pid);
        assert_eq!(desk.whole_call(), (Step::Silent(Silence::Stuck), WAIT_NS), "{pid}");
        desk.now += SECOND;
        assert_eq!(desk.whole_call(), (Step::Silent(Silence::Stuck), 0), "{pid}");
        desk.now += SECOND;
    }
}

#[test]
fn a_process_id_that_is_used_again_is_another_resolve() {
    let mut desk = Desk::answering();
    desk.now += 10 * MINUTE;
    desk.shown = Shown::Open(7, desk.now - 2 * SECOND);
    desk.hello = Hello::Nothing;
    assert_eq!(desk.whole_call(), (Step::Silent(Silence::SlowStart), WAIT_NS), "a new one");

    // A check that rounds an age, or a clock that is set, makes no new one.
    let opened = START - 60 * MINUTE;
    for (younger, same) in [(SECOND, true), (AGE_SLACK_NS, true), (AGE_SLACK_NS + 1, false)] {
        let mut desk = Desk::answering();
        desk.hello = Hello::Nothing;
        desk.now += SECOND;
        desk.shown = Shown::Open(7, opened + younger);
        assert_eq!(desk.at_once(), same.then_some(Step::Send), "{younger} ns younger");
    }
}

#[test]
fn a_clock_that_runs_slow_does_not_show_another_resolve() {
    let mut desk = Desk::answering();
    for minutes in 1..=20 {
        desk.now = START + minutes * MINUTE;
        desk.shown = Shown::Open(7, START - 60 * MINUTE + minutes * SECOND);
        assert_eq!(desk.at_once(), Some(Step::Send));
    }
    assert_eq!(desk.hellos.len(), 0, "a second each minute is never enough");
}

#[test]
fn processes_that_take_turns_do_not_keep_a_call() {
    let mut desk = Desk::just_opened();
    desk.stall = POLL_NS;
    desk.hello = ready();
    let mut call = Call::default();
    for turn in 0..WAIT_NS / POLL_NS {
        desk.shown = Shown::Open(u32::from(turn % 2 == 0), desk.now);
        assert_eq!(desk.steps(&mut call), None);
        desk.now += POLL_NS;
    }
    desk.shown = Shown::Open(9, desk.now);
    assert_eq!(desk.steps(&mut call), Some(Step::Silent(Silence::SlowStart)));
}

#[test]
fn a_failed_process_check_says_nothing() {
    let mut desk = Desk::answering();
    desk.shown = Shown::Fails;
    assert_eq!(desk.at_once(), Some(Step::Send));
    let mut first = Desk::new(Shown::Fails);
    first.hello = ready();
    assert_eq!(first.at_once(), Some(Step::Send), "one may be running, so it is asked");
    first.shown = Shown::Open(7, START);
    first.now += POLL_NS;
    assert_eq!(first.at_once(), Some(Step::Send));
    assert_eq!(first.hellos.len(), 2, "nothing says that this is the one that answered");

    let mut unseen = Desk::new(Shown::Fails);
    unseen.hello = ready();
    assert_eq!(unseen.at_once(), Some(Step::Send));
    unseen.shown = Shown::Closed;
    assert_eq!(unseen.at_once(), Some(Step::NotRunning));
    unseen.shown = Shown::Fails;
    unseen.now += POLL_NS;
    assert_eq!(unseen.at_once(), Some(Step::Send));
    assert_eq!(unseen.hellos.len(), 2, "the one that answered has closed");
}

#[test]
fn after_a_lost_call_the_next_one_asks_first() {
    let mut desk = Desk::answering();
    desk.gate.on_lost_call();
    assert_eq!(desk.gate.version(), None);
    desk.now += POLL_NS;
    assert_eq!(desk.at_once(), Some(Step::Send));
    assert_eq!(desk.hellos, [desk.now]);

    // One from before the loss says nothing of now.
    let mut late = Desk::just_opened();
    late.stall = u64::MAX;
    assert_eq!(late.at_once(), None);
    late.now += LOST_HELLO_NS;
    late.stall = 0;
    late.hello = ready();
    assert_eq!(late.at_once(), Some(Step::Send));
    late.gate.on_lost_call();
    let first = late.on_its_way.remove(0).1;
    late.gate.on_hello(first, ready());
    assert_eq!(late.gate.version(), None);

    // With nothing answering there is nothing to lose.
    let mut waiting = Desk::just_opened();
    assert_eq!(waiting.at_once(), None);
    waiting.gate.on_lost_call();
    assert_eq!(waiting.whole_call(), (Step::Silent(Silence::SlowStart), WAIT_NS));
}

#[test]
fn a_time_read_before_another_calls_step_counts_as_none() {
    let mut desk = Desk::long_open();
    desk.stall = SECOND;
    let mut call = Call::default();
    assert_eq!(desk.steps(&mut call), None);
    desk.now -= MS;
    assert_eq!(desk.steps(&mut call), None);
    assert_eq!(desk.at_once(), None);
    assert_eq!((desk.hellos.len(), desk.said.len()), (1, 0));
}

#[test]
fn every_sentence_can_be_said() {
    let silences = [
        Silence::ScriptingOff,
        Silence::SlowStart,
        Silence::Stuck,
        Silence::Stopped,
        Silence::Unexplained,
    ];
    let lines = silences.iter().map(ToString::to_string);
    for line in lines.chain([STARTING, NOT_YET, LOOK_AT_IT].map(str::to_owned)) {
        assert!(line.starts_with("Resolve ") && line.ends_with('.'), "{line}");
        assert!(line.is_ascii() && line.len() < 200, "{line}");
        if let Some((before, _)) = line.split_once("close it") {
            assert!(before.contains("window in it"), "it may only wait: {line}");
        }
    }
    let off = Silence::ScriptingOff.to_string();
    assert!(off.contains("set External scripting using to Local"), "{off}");
}
