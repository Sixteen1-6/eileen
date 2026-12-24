//! A gate among calls that come and go, one Resolve after another, and checks that fail, all in a
//! random order.

use eileen_contracts::ids::MonoTime;
use proptest::prelude::*;

use super::{MINUTE, SECOND, START, ready};
use crate::resolve::settings::Scripting;
use crate::resolve::{
    AGE_SLACK_NS, Asked, Call, Hello, LOST_HELLO_NS, POLL_NS, Process, ResolveGate, SAY_AFTER_NS,
    STARTING_NS, Silence, Step, WAIT_NS,
};

/// What the bridge reports of a `hello`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Gives {
    Answer,
    Nothing,
    /// Nothing in time. It may still report it.
    NoReply,
}

/// What can happen around a gate.
#[derive(Debug, Clone)]
enum Event {
    Pass(u64),
    /// Another Resolve runs from now on, perhaps with the last one's process id.
    Open(bool),
    Quit,
    /// The process check works, or not.
    Checks(bool),
    /// Another call comes, perhaps one that nobody waits for.
    Call(bool),
    /// One of the calls takes its steps.
    Step(prop::sample::Index),
    /// The bridge reports one of the `hello`s on their way. Some it never does.
    Report(prop::sample::Index, Gives),
    /// The settings change, and a read of them takes a while or not.
    Settings(Scripting, bool),
    LostCall,
}

fn gives() -> impl Strategy<Value = Gives> {
    prop::sample::select(vec![Gives::Answer, Gives::Nothing, Gives::NoReply])
}

fn events() -> impl Strategy<Value = Vec<Event>> {
    let scripting = prop::sample::select(vec![
        Scripting::Local,
        Scripting::Off,
        Scripting::NotLocal,
        Scripting::Unknown,
    ]);
    let event = prop_oneof![
        4 => (0..20 * SECOND).prop_map(Event::Pass),
        1 => (0..5 * MINUTE).prop_map(Event::Pass),
        2 => any::<bool>().prop_map(Event::Open),
        1 => Just(Event::Quit),
        1 => prop::bool::weighted(0.8).prop_map(Event::Checks),
        3 => prop::bool::weighted(0.2).prop_map(Event::Call),
        8 => any::<prop::sample::Index>().prop_map(Event::Step),
        5 => (any::<prop::sample::Index>(), gives())
            .prop_map(|(which, gives)| Event::Report(which, gives)),
        1 => (scripting, any::<bool>()).prop_map(|(says, slow)| Event::Settings(says, slow)),
        1 => Just(Event::LostCall),
    ];
    prop::collection::vec(event, 0..120)
}

/// A `hello` that was sent, with what is true of it.
struct Sent {
    asked: Asked,
    at: u64,
    /// Which Resolve ran then.
    to: Option<usize>,
    /// Whether the bridge has reported it, and may do so again.
    reported: bool,
}

/// A call on its way through the gate.
struct Waiting {
    call: Call,
    quiet: bool,
    since: Option<u64>,
}

/// What is true, whatever the gate makes of it.
struct World {
    gate: ResolveGate,
    now: u64,
    /// Every Resolve there has been: its process id, and when it was opened.
    opened: Vec<(u32, u64)>,
    /// Which of them runs.
    running: Option<usize>,
    /// Whether the process check works, and whether it can tell an age.
    checks: bool,
    ages: bool,
    /// What the last check that worked showed at a step.
    shown: Option<usize>,
    /// Which of them a call has waited a whole minute for, when it was not starting.
    waited_for: Vec<Option<usize>>,
    scripting: Scripting,
    slow_reads: bool,
    /// When the settings were last asked for, and what was reported since.
    read: Option<(u64, Option<Scripting>)>,
    calls: Vec<Waiting>,
    on_its_way: Vec<Sent>,
    /// Which of them have answered since a call was last lost, and which ever did.
    answered: Vec<usize>,
    ever: Vec<usize>,
    lost: u64,
    /// When the last `hello` was sent that is over.
    over: Option<u64>,
    /// The `hello`s that gave nothing: when, and to whom.
    nothing: Vec<(u64, Option<usize>)>,
    said: Option<u64>,
}

impl World {
    fn new(ages: bool) -> Self {
        Self {
            gate: ResolveGate::default(),
            now: START,
            opened: Vec::new(),
            running: None,
            checks: true,
            ages,
            shown: None,
            waited_for: Vec::new(),
            scripting: Scripting::Unknown,
            slow_reads: false,
            read: None,
            calls: Vec::new(),
            on_its_way: Vec::new(),
            answered: Vec::new(),
            ever: Vec::new(),
            lost: 0,
            over: None,
            nothing: Vec::new(),
            said: None,
        }
    }

    fn process(&self) -> Process {
        match self.running {
            _ if !self.checks => Process::Unknown,
            None => Process::Closed,
            Some(which) => {
                let (pid, since) = self.opened[which];
                Process::Running { pid, age_ns: self.ages.then(|| self.now - since) }
            }
        }
    }

    /// Opens another one. It takes the last one's process id only where an age tells them apart.
    fn open(&mut self, same_pid: bool) {
        let last = self.opened.last().copied();
        let told_apart = |since: u64| self.ages && self.now - since > AGE_SLACK_NS;
        let pid = match last {
            Some((pid, since)) if same_pid && told_apart(since) => pid,
            Some((pid, _)) => pid + 1,
            None => 1,
        };
        self.running = Some(self.opened.len());
        self.opened.push((pid, self.now));
    }

    fn call(&mut self, quiet: bool) {
        let call = if quiet { Call::quiet() } else { Call::default() };
        self.calls.push(Waiting { call, quiet, since: None });
    }

    fn report(&mut self, which: usize, gives: Gives) {
        let sent = &mut self.on_its_way[which];
        sent.reported = true;
        let (asked, at, to) = (sent.asked, sent.at, sent.to);
        self.over = self.over.max(Some(at));
        if gives == Gives::NoReply {
            self.gate.on_hello(asked, Hello::NoReply);
            return;
        }
        self.on_its_way.remove(which);
        if let (Gives::Answer, Some(to)) = (gives, to) {
            self.ever.push(to);
            if at >= self.lost {
                self.answered.push(to);
            }
            self.gate.on_hello(asked, ready());
        } else {
            self.nothing.push((at, to));
            self.gate.on_hello(asked, Hello::Nothing);
        }
    }

    fn report_settings(&mut self) {
        if let Some((_, said)) = &mut self.read {
            *said = Some(self.scripting);
            self.gate.on_settings(self.scripting);
        }
    }

    /// Whether the Resolve that runs gave nothing to a `hello` sent at `since` or later. While
    /// checks fail, whichever ran then.
    fn silent(&self, since: u64) -> bool {
        let this_one = |to: Option<usize>| !self.checks || to == self.running;
        self.nothing.iter().any(|(at, to)| *at >= since && this_one(*to))
    }

    /// Whether a call that came at `since` may end like this.
    fn check_silence(&self, why: Silence, quiet: bool, since: u64) -> Result<(), TestCaseError> {
        let given_up = |sent: &&Sent| self.now - sent.at >= LOST_HELLO_NS;
        let given_up = self.on_its_way.iter().filter(given_up).map(|sent| sent.at);
        prop_assert!(given_up.max().max(self.over) >= Some(since), "Resolve was not asked");
        let age = self.shown.filter(|_| self.ages).map(|which| self.now - self.opened[which].1);
        let starting = age.is_some_and(|age| age < STARTING_NS);
        match why {
            Silence::SlowStart => prop_assert!(starting, "it has been open for {age:?}"),
            Silence::Stuck | Silence::Unexplained => prop_assert!(!starting, "{why:?}"),
            // While checks fail, another one may have answered in its place.
            Silence::Stopped => prop_assert!(
                self.ever.iter().any(|which| !self.checks || Some(*which) == self.shown)
            ),
            Silence::ScriptingOff => {}
        }
        if quiet {
            return Ok(());
        }
        let said = self.read.filter(|(at, _)| *at >= since).and_then(|(_, said)| said);
        if why == Silence::ScriptingOff {
            prop_assert_eq!(said, Some(Scripting::Off));
        }
        if self.now - since < WAIT_NS {
            prop_assert!(self.silent(since), "this one was not silent");
            let long = age.is_some_and(|age| age >= STARTING_NS);
            let settings_say_so = why == Silence::ScriptingOff
                || (why == Silence::Unexplained && said == Some(Scripting::NotLocal) && long);
            prop_assert!(
                settings_say_so || self.waited_for.contains(&self.shown),
                "{why:?} after {} ns",
                self.now - since
            );
        }
        Ok(())
    }

    /// Lets one call take its steps, and forgets it once it has ended. `report` says what the
    /// bridge reports of a `hello` it sends, when it reports at once.
    fn steps(&mut self, which: usize, report: Option<Gives>) -> Result<(), TestCaseError> {
        let since = *self.calls[which].since.get_or_insert(self.now);
        let quiet = self.calls[which].quiet;
        let waited = self.now - since;
        let process = self.process();
        if self.checks {
            self.shown = self.running;
        }
        for _ in 0..5 {
            match self.gate.step(&mut self.calls[which].call, process, MonoTime(self.now)) {
                Step::Send => {
                    prop_assert_ne!(process, Process::Closed);
                    if self.checks {
                        let running = self.running.unwrap();
                        prop_assert!(self.answered.contains(&running), "it never answered");
                    }
                }
                Step::NotRunning => prop_assert_eq!(process, Process::Closed),
                Step::Silent(why) => {
                    self.check_silence(why, quiet, since)?;
                    if waited >= WAIT_NS && self.silent(since) && why != Silence::SlowStart {
                        self.waited_for.push(self.shown);
                    }
                }
                Step::Hello(asked) => {
                    prop_assert_ne!(process, Process::Closed);
                    let fresh = |sent: &Sent| !sent.reported && self.now - sent.at < LOST_HELLO_NS;
                    prop_assert!(!self.on_its_way.iter().any(fresh), "one at a time");
                    self.on_its_way.push(Sent {
                        asked,
                        at: self.now,
                        to: self.running,
                        reported: false,
                    });
                    if let Some(gives) = report {
                        self.report(self.on_its_way.len() - 1, gives);
                    }
                    continue;
                }
                Step::ReadSettings => {
                    prop_assert!(!quiet);
                    self.read = Some((self.now, None));
                    if !self.slow_reads {
                        self.report_settings();
                    }
                    continue;
                }
                Step::Say(_) => {
                    prop_assert!(!quiet && waited >= SAY_AFTER_NS);
                    prop_assert!(self.said < Some(since), "it has heard one");
                    self.said = Some(self.now);
                    continue;
                }
                Step::Wait => return Ok(()),
            }
            self.calls.remove(which);
            return Ok(());
        }
        Err(TestCaseError::fail("it asks for more and more"))
    }
}

proptest! {
    #[test]
    fn a_call_reaches_only_the_resolve_that_answered_and_every_call_ends(
        events in events(),
        ages in prop::bool::weighted(0.8),
        silence in gives(),
    ) {
        let mut world = World::new(ages);
        for event in events {
            match event {
                Event::Pass(ns) => world.now += ns,
                Event::Open(same_pid) => world.open(same_pid),
                Event::Quit => world.running = None,
                Event::Checks(work) => world.checks = work,
                Event::Call(quiet) => world.call(quiet),
                Event::Step(which) if !world.calls.is_empty() => {
                    world.steps(which.index(world.calls.len()), None)?;
                }
                Event::Report(which, gives) if !world.on_its_way.is_empty() => {
                    world.report(which.index(world.on_its_way.len()), gives);
                }
                Event::Step(_) | Event::Report(..) => {}
                Event::Settings(says, slow) => {
                    // What a slow read found is reported before the file changes.
                    world.report_settings();
                    world.scripting = says;
                    world.slow_reads = slow;
                }
                Event::LostCall => {
                    // Only one that Resolve answers can be sent a call.
                    if world.gate.version().is_some() {
                        world.answered.clear();
                        world.lost = world.now;
                    }
                    world.gate.on_lost_call();
                }
            }
        }
        // From here on one Resolve runs and does not answer: every call ends in a minute.
        world.open(false);
        world.checks = true;
        world.call(false);
        let silence = if silence == Gives::Answer { Gives::Nothing } else { silence };
        for _ in 0..=WAIT_NS / POLL_NS {
            for which in (0..world.calls.len()).rev() {
                world.steps(which, Some(silence))?;
            }
            world.now += POLL_NS;
        }
        prop_assert_eq!(world.calls.len(), 0);
        // And as soon as it answers, a call goes through.
        world.now += LOST_HELLO_NS;
        world.call(false);
        world.steps(0, Some(Gives::Answer))?;
        prop_assert_eq!(world.calls.len(), 0);
        prop_assert!(world.gate.version().is_some());
    }
}
