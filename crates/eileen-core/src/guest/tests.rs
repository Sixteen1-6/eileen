use eileen_contracts::ids::{CallId, MonoTime, ToolName, WallTime};
use eileen_contracts::jobs::{Route, Tier, TurnSource};

use super::{
    Act, Agent, Answer, Call, Connection, Facts, Guests, KeyDigest, Need, NotYet, Now, Question,
    Refusal, Reply, Request, Standing, User, Waits,
};

mod arrivals;
mod calls;
mod connect;
mod runs;
mod stop;

const SECOND: u64 = 1_000;
const MINUTE: u64 = 60 * SECOND;
const HOUR: u64 = 60 * MINUTE;
const DAY: u64 = 24 * HOUR;

/// How long a call waits for its answer, a question for the user's, and a yes, a no or a result
/// for the next call.
const ANSWER: u64 = 45 * SECOND;
const QUESTION: u64 = 30 * MINUTE;
const KEEP: u64 = 5 * MINUTE;

const CODEX: Route = Route::CODEX;
const GROK: Route = Route::GROK;

/// The connection of [`Bench::codex`].
const SHIM: Connection = Connection(1);

/// The id of the `n`th call.
fn id(n: u64) -> CallId {
    CallId::from_parts(n, u128::from(n))
}

const fn key(n: u8) -> KeyDigest {
    KeyDigest([n; 32])
}

fn user() -> User {
    User::behind(&TurnSource::Voice).unwrap()
}

/// The machine and a clock, ms. Every input returns what came out of it.
#[derive(Clone)]
struct Bench {
    guests: Guests,
    now: u64,
}

impl Bench {
    /// No agent is connected.
    fn new() -> Self {
        Self { guests: Guests::default(), now: 1_000 }
    }

    /// Codex is connected with key 1 and has one connection, [`SHIM`].
    fn codex() -> Self {
        let mut bench = Self::new();
        bench.connect(CODEX, 1);
        bench.join(SHIM, 1);
        bench
    }

    /// Codex at work: its first call, call 1, moved a track and is answered.
    fn at_work() -> Self {
        let mut bench = Self::codex();
        let first = [Act::FirstCall(CODEX, SHIM), Act::JobOpened(CODEX), Act::Run(id(1))];
        assert_eq!(bench.call(1, next_track()), first, "it runs at once");
        assert_eq!(bench.done(1), [result(1, 1)], "done");
        bench
    }

    /// The user connects an agent, which gets key `n`.
    fn connect(&mut self, agent: Route, n: u8) {
        self.ask_to_connect(agent, Some(user())).unwrap();
        self.answer(&connecting(agent), Answer::Yes);
        self.guests.keyed(agent, key(n), self.at(), &mut Vec::new());
        assert_eq!(self.agent(agent).key, Some(key(n)), "{agent} has its key");
    }

    fn ask_to_connect(
        &mut self,
        agent: Route,
        by: Option<User>,
    ) -> Result<Vec<Act>, super::NotAsked> {
        let mut out = Vec::new();
        let asked = self.guests.connect(agent, by, "Eileen", self.at(), &mut out);
        assert!(asked.is_ok() || out.is_empty(), "{asked:?} left {out:?} behind");
        asked.map(|()| out)
    }

    /// What it comes to that a program opens a connection with key `n`.
    fn joining(&mut self, connection: Connection, n: u8) -> Result<Route, super::NotJoined> {
        let mut out = Vec::new();
        let joined = self.guests.joined(connection, &key(n), self.at(), &mut out);
        assert_eq!(out, [], "nobody is told of a connection");
        joined
    }

    fn join(&mut self, connection: Connection, n: u8) {
        assert!(self.joining(connection, n).is_ok(), "key {n} joins");
    }

    /// The user ends an agent, or a program does.
    fn disconnect(&mut self, agent: Route, by: Option<User>) -> Vec<Act> {
        self.input(|guests, now, out| guests.disconnect(agent, by, now, out))
    }

    fn answer(&mut self, question: &Question, answer: Answer) -> Vec<Act> {
        self.input(|guests, now, out| guests.answer(question, answer, user(), now, out))
    }

    /// Codex makes the `n`th call through [`SHIM`], and the core finds out about it at once.
    fn call(&mut self, n: u64, want: Want) -> Vec<Act> {
        self.call_by(SHIM, n, want)
    }

    fn call_by(&mut self, connection: Connection, n: u64, want: Want) -> Vec<Act> {
        let mut out = self.arrive(connection, n, &want);
        if out.pop_if(|last| *last == Act::LookUp(id(n))).is_some() {
            out.extend(self.found(n, want));
        }
        out
    }

    /// The `n`th call comes, and the core does not know yet what it acts on.
    fn arrive(&mut self, connection: Connection, n: u64, want: &Want) -> Vec<Act> {
        let Want { tool, op, args, .. } = want.clone();
        let call = Call { id: id(n), connection, request: Request { tool, op, args } };
        self.input(|guests, now, out| guests.call(call, now, out))
    }

    fn found(&mut self, n: u64, want: Want) -> Vec<Act> {
        let Want { target, tier, standing, input, .. } = want;
        let facts = Facts { target, tier, standing, input };
        self.input(|guests, now, out| guests.found(id(n), &facts, now, out))
    }

    fn take_back(&mut self, n: u64) -> Vec<Act> {
        self.input(|guests, now, out| guests.taken_back(id(n), now, out))
    }

    fn locked(&mut self, n: u64) -> Vec<Act> {
        self.input(|guests, now, out| guests.locked(id(n), now, out))
    }

    fn done(&mut self, n: u64) -> Vec<Act> {
        self.input(|guests, now, out| guests.done(id(n), now, out))
    }

    fn input(&mut self, input: impl FnOnce(&mut Guests, Now, &mut Vec<Act>)) -> Vec<Act> {
        let mut out = Vec::new();
        let now = self.at();
        input(&mut self.guests, now, &mut out);
        let next = self.guests.next_deadline();
        assert!(next.is_none_or(|at| at > now.mono), "nothing is left due: {:?}", self.guests);
        out
    }

    /// Lets time pass in which nothing is due.
    fn wait(&mut self, ms: u64) {
        let next = self.guests.next_deadline();
        self.now += ms;
        let now = self.at().mono;
        assert!(next.is_none_or(|next| next > now), "due before {now:?}: {:?}", self.guests);
        assert_eq!(self.tick(), [], "nothing is due at {} ms", self.now);
    }

    /// Lets time pass up to a deadline, which is due then and no sooner.
    fn until_due(&mut self, ms: u64) -> Vec<Act> {
        self.wait(ms - 1);
        self.now += 1;
        assert_eq!(self.guests.next_deadline(), Some(self.at().mono), "due now");
        self.tick()
    }

    fn tick(&mut self) -> Vec<Act> {
        self.input(Guests::tick)
    }

    /// Eileen starts again: only the table is left.
    fn restart(&mut self) {
        self.guests = Guests::restore(self.guests.table().clone(), Waits::PLAN, self.at().mono);
    }

    fn at(&self) -> Now {
        let wall = i64::try_from(self.now).unwrap() * 1_000;
        Now { mono: MonoTime(self.now * 1_000_000), wall: WallTime(wall) }
    }

    fn agent(&self, agent: Route) -> &Agent {
        &self.guests.table().agents[&agent]
    }
}

/// The answer to a call with what came of `run`.
fn result(call: u64, run: u64) -> Act {
    Act::Answer(id(call), Reply::Result(id(run)))
}

fn refused(call: u64, why: Refusal) -> Act {
    Act::Answer(id(call), Reply::Refused(why))
}

fn not_yet(call: u64, why: NotYet) -> Act {
    Act::Answer(id(call), Reply::NotYet(why))
}

fn still_running(call: u64) -> Act {
    Act::Answer(id(call), Reply::StillRunning)
}

/// The question whether to connect an agent, asked by the user.
const fn connecting(agent: Route) -> Question {
    Question::Connect { agent, program: false, stopped: false }
}

/// The question that Codex's `n`th call raised.
fn asked(n: u64, need: Need) -> Question {
    Question::Call { agent: CODEX, call: id(n), need }
}

/// The question about a site.
fn site(n: u64, host: &str) -> Question {
    asked(n, Need::Standing(Standing::Site(host.to_owned())))
}

/// What a call asks for, and what the core finds out about it.
#[derive(Debug, Clone)]
struct Want {
    tool: ToolName,
    op: String,
    args: String,
    target: String,
    tier: Tier,
    standing: Option<Standing>,
    input: bool,
}

/// A call that every level has and that needs nothing of the user.
fn next_track() -> Want {
    Want {
        tool: ToolName::new("apps_media").unwrap(),
        op: "next".to_owned(),
        args: "{}".to_owned(),
        target: "spotify".to_owned(),
        tier: Tier::Reversible,
        standing: None,
        input: false,
    }
}

/// Opens a page that Eileen's URL rule does not vouch for.
fn open(host: &str) -> Want {
    let page = format!("https://{host}/a");
    Want {
        tool: ToolName::new("apps_open_url").unwrap(),
        op: String::new(),
        args: page.clone(),
        target: page,
        standing: Some(Standing::Site(host.to_owned())),
        ..next_track()
    }
}

/// Renders over a file, which the user is asked about each time.
fn render() -> Want {
    Want {
        tool: ToolName::new("apps_resolve").unwrap(),
        op: "render_start".to_owned(),
        args: "final.mov".to_owned(),
        target: "final.mov".to_owned(),
        tier: Tier::Consequential,
        ..next_track()
    }
}

/// Brings a window forward, which takes the input lock.
fn focus(window: &str) -> Want {
    Want {
        tool: ToolName::new("desktop_window").unwrap(),
        op: "focus".to_owned(),
        args: window.to_owned(),
        target: window.to_owned(),
        input: true,
        ..next_track()
    }
}
