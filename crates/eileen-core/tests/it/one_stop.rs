//! One stop of the user's, given to the machines of both kinds of programs that are not Eileen's
//! own: a screen driver that has a task (BUILD.md section 2.18) and an outside agent that uses
//! Eileen's tools (section 2.19). `Core::step` will hold both and give them the stop in one step,
//! as this does.

use eileen_contracts::ids::{CallId, JobId, MonoTime, ToolName, WallTime};
use eileen_contracts::jobs::{Route, Tier, TurnSource};
use eileen_core::guest::{
    self, Answer, Call, Connection, Facts, Given, Guests, KeyDigest, Now, Question, Refusal, Reply,
    Request, Stop, Told, User,
};
use eileen_core::handoff::{self, Acting, Desktop, Handoffs, Look, Phase, Processes};

const CODEX: Route = Route::CODEX;
const SHIM: Connection = Connection(1);

fn driven() -> JobId {
    JobId::from_parts(1, 1)
}

fn call() -> CallId {
    CallId::from_parts(2, 2)
}

/// A driver at its task, an agent whose call runs, and a clock, ms.
struct Both {
    handoffs: Handoffs,
    guests: Guests,
    now: u64,
}

impl Both {
    fn at_work() -> Self {
        let mut both =
            Self { handoffs: Handoffs::default(), guests: Guests::default(), now: 1_000 };
        both.hands_a_task_off();
        both.lets_an_agent_call();
        both
    }

    fn hands_a_task_off(&mut self) {
        let mut out = Vec::new();
        self.handoffs.start(driven(), Desktop(0), self.at().mono, &mut out).unwrap();
        for acting in [Acting::Idle, Acting::Idle, Acting::Busy] {
            self.now += 500;
            let now = self.at().mono;
            let look = Look { began: now, acting, processes: Processes::There };
            self.handoffs.look(driven(), look, now, &mut out);
        }
        assert_eq!(
            self.handoffs.phase(driven()),
            Some(Phase::Running),
            "the driver is at its task"
        );
    }

    fn lets_an_agent_call(&mut self) {
        let (now, user, key) = (self.at(), by_hand(), KeyDigest([1; 32]));
        let mut out = Vec::new();
        self.guests.connect(CODEX, Some(user), "Eileen", now, &mut out).unwrap();
        let question = Question::Connect { agent: CODEX, program: false, stopped: false };
        self.guests.answer(&question, Answer::Yes, user, now, &mut out);
        self.guests.keyed(CODEX, key, now, &mut out);
        self.guests.joined(SHIM, &key, now, &mut out).unwrap();
        let tool = ToolName::new("apps_media").unwrap();
        let request = Request { tool, op: "next".to_owned(), args: String::new() };
        self.guests.call(Call { id: call(), connection: SHIM, request }, now, &mut out);
        let target = "spotify".to_owned();
        let facts = Facts { target, tier: Tier::Reversible, standing: None, input: false };
        self.guests.found(call(), &facts, now, &mut out);
        assert_eq!(out.last(), Some(&guest::Act::Run(call())), "the agent's call runs");
    }

    /// The user stops everything, and what each machine asks for in that step.
    fn stop(&mut self) -> (Vec<handoff::Act>, Vec<guest::Act>) {
        let (now, stop) = (self.at(), Stop::everything(by_hand(), Given::ByHand));
        self.step(
            |handoffs, out| handoffs.stop(None, now.mono, out),
            |guests, out| guests.stop(stop, now, out),
        )
    }

    /// Time passes, and what each machine asks for then.
    fn pass(&mut self, ms: u64) -> (Vec<handoff::Act>, Vec<guest::Act>) {
        self.now += ms;
        let now = self.at();
        self.step(|handoffs, out| handoffs.tick(now.mono, out), |guests, out| guests.tick(now, out))
    }

    fn step(
        &mut self,
        handoffs: impl FnOnce(&mut Handoffs, &mut Vec<handoff::Out>),
        guests: impl FnOnce(&mut Guests, &mut Vec<guest::Act>),
    ) -> (Vec<handoff::Act>, Vec<guest::Act>) {
        let (mut of_driver, mut of_agent) = (Vec::new(), Vec::new());
        handoffs(&mut self.handoffs, &mut of_driver);
        guests(&mut self.guests, &mut of_agent);
        (of_driver.iter().map(|out| out.act).collect(), of_agent)
    }

    fn at(&self) -> Now {
        let wall = i64::try_from(self.now).unwrap() * 1_000;
        Now { mono: MonoTime(self.now * 1_000_000), wall: WallTime(wall) }
    }
}

fn by_hand() -> User {
    User::behind(&TurnSource::Hotkey).unwrap()
}

#[test]
fn one_stop_reaches_a_screen_driver_and_an_outside_agent_in_its_step() {
    let mut both = Both::at_work();
    let refused = guest::Act::Answer(call(), Reply::Refused(Refusal::Stopped));
    let agent = vec![refused, guest::Act::Cancel(call()), guest::Act::Tell(SHIM)];
    assert_eq!(both.stop(), (vec![handoff::Act::AskStop], agent), "each is asked at once");
    // Neither stops. Only the driver has Eileen's task, so only its processes are ended.
    assert_eq!(both.pass(2_000), (vec![handoff::Act::Kill], vec![]), "two seconds later");
    let not_reached = guest::Act::CameOf { agent: CODEX, told: Told::NotReached, aloud: true };
    let told = (vec![handoff::Act::NotStopped], vec![not_reached]);
    assert_eq!(both.pass(3_000), told, "and within five the user knows of both");
}
