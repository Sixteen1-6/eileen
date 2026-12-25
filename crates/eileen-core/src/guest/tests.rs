use eileen_contracts::ids::{MonoTime, WallTime};
use eileen_contracts::jobs::{Route, TurnSource};

use super::{Act, Agent, Answer, Connection, Guests, KeyDigest, Now, Question, User, Waits};

mod connect;

const SECOND: u64 = 1_000;
const MINUTE: u64 = 60 * SECOND;
const HOUR: u64 = 60 * MINUTE;
const DAY: u64 = 24 * HOUR;

/// How long a question waits for the user's answer.
const QUESTION: u64 = 30 * MINUTE;

const CODEX: Route = Route::CODEX;
const GROK: Route = Route::GROK;

/// The connection of [`Bench::codex`].
const SHIM: Connection = Connection(1);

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

    fn disconnect(&mut self, agent: Route) -> Vec<Act> {
        self.input(|guests, now, out| guests.disconnect(agent, now, out))
    }

    fn answer(&mut self, question: &Question, answer: Answer) -> Vec<Act> {
        self.input(|guests, now, out| guests.answer(question, answer, user(), now, out))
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
        self.guests = Guests::restore(self.guests.table().clone(), Waits::PLAN);
    }

    fn at(&self) -> Now {
        let wall = i64::try_from(self.now).unwrap() * 1_000;
        Now { mono: MonoTime(self.now * 1_000_000), wall: WallTime(wall) }
    }

    fn agent(&self, agent: Route) -> &Agent {
        &self.guests.table().agents[&agent]
    }
}

/// The question whether to connect an agent, asked by the user.
const fn connecting(agent: Route) -> Question {
    Question::Connect { agent, program: false }
}
