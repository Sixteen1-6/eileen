//! What the tests of [`Asks`] play: the person's computer with what is open there. `requests` takes
//! one rule at a time, `gone` what follows from a request that left by itself, `system` what the
//! system says when one comes, and `many` agents that have one name or never stop. `drawn` runs
//! everything in any order.

mod drawn;
mod gone;
mod many;
mod requests;
mod system;

use std::io::ErrorKind;

use eileen_contracts::ids::{Untrusted, WallTime};
use eileen_contracts::jobs::Route;
use eileen_contracts::mesh::{Want, WantCovers, WantText};
use eileen_mesh::agents::{ENDED, NO_AGENT, NOT_OPEN, NOT_YOURS};
use eileen_mesh::node::Refusal;
use eileen_platform::CheckWords;

use super::*;

const SECOND: Duration = Duration::from_secs(1);
const MINUTE: Duration = Duration::from_mins(1);
/// How [`wanted`] is called.
const WHO: &str = "Claude on studio (fix-login)";

fn text(text: &str) -> Untrusted<String> {
    Untrusted::new(text.to_owned())
}

/// What an agent shows of a command.
pub(super) fn bash(command: &str) -> Vec<WantText> {
    vec![WantText { what: text("command"), text: text(command) }]
}

/// What the agent of this number wants, as its request of this number.
pub(super) fn wanted(agent: u8, number: u64, shows: Vec<WantText>) -> Request {
    Request {
        machine: MachineId::from_random([7; 16]),
        computer: "studio".to_owned(),
        agent: AgentId::from_parts(1, agent.into()),
        label: text("fix-login"),
        route: Route::CLAUDE,
        number,
        asked: WallTime(0),
        want: Want {
            tool: text("Bash"),
            folder: text("/home/kim/shop"),
            shows,
            needs: vec![WantNeed::Yes],
            covers: WantCovers::ThisCall,
            why: Vec::new(),
            waits_s: 1_800,
        },
    }
}

/// The request of this number, of the one agent that most tests have. Its command names it.
fn run(number: u64) -> Request {
    wanted(1, number, bash(&format!("run {number}")))
}

/// The same `request` of an agent on another computer.
fn from_laptop(mut request: Request) -> Request {
    (request.machine, request.computer) = (MachineId::from_random([8; 16]), "laptop".to_owned());
    request
}

/// The same of another agent, whose name is its own.
fn run_of(agent: u8, number: u64) -> Request {
    let mut request = wanted(agent, number, bash(&format!("run {number}")));
    request.label = text(&format!("agent-{agent}"));
    request
}

/// These lines, to compare them with what [`Home`] tells.
fn all<const COUNT: usize>(lines: [&str; COUNT]) -> Vec<String> {
    lines.map(str::to_owned).to_vec()
}

/// The person's computer: what is open there, and what [`Asks`] does about it.
#[derive(Default)]
struct Home {
    asks: Asks,
    open: Vec<Request>,
    did: Did,
}

/// What [`Asks`] did since the last look, in words. A request that is shown whole is `asks 1`.
#[derive(Default)]
struct Did {
    now: Duration,
    all: Vec<String>,
    /// Whether nothing can be written any more.
    torn: bool,
    /// How long the terminal stands still when something is written next.
    stands_still: Duration,
    /// How wide it is, if it says so.
    columns: Option<usize>,
    /// Whether the system was asked if it can ask the person, and has not said so.
    looks: bool,
    /// Why it cannot, if it says so.
    cannot: Option<PlatformError>,
    /// The whole of the request that was shown last.
    posed: String,
}

impl Out for Did {
    fn columns(&self) -> Option<usize> {
        self.columns
    }

    fn rows(&self) -> Option<usize> {
        None
    }

    fn show(&mut self, lines: &str) -> bool {
        self.all.push(lines.replace('\n', " "));
        self.now += mem::take(&mut self.stands_still);
        !self.torn
    }

    fn pose(&mut self, lines: &str) -> Option<Duration> {
        let mut commands =
            lines.lines().filter_map(|line| line.strip_prefix("  command        | run "));
        self.all.push(format!("asks {}", commands.next().unwrap()));
        lines.clone_into(&mut self.posed);
        self.now += mem::take(&mut self.stands_still);
        (!self.torn).then_some(self.now)
    }

    fn ring(&mut self) {
        self.all.push("rings".to_owned());
    }

    fn can_ask(&mut self) {
        assert!(!mem::replace(&mut self.looks, true), "one look is under way");
    }

    fn check(&mut self, words: CheckWords, by: CheckBy) {
        self.all.push(format!("{by:?}: {}", words.as_str()));
    }

    fn take_back(&mut self) {
        self.all.push("takes back".to_owned());
    }

    fn send(&mut self, request: &Request, answer: Answer) {
        let number = request.number;
        self.all.push(match answer {
            Answer::Yes(Yes::Once) => format!("yes to {number}"),
            Answer::Yes(Yes::Always) => format!("always to {number}"),
            Answer::No(None) => format!("no to {number}"),
            Answer::No(Some(words)) => format!("no to {number}: {words}"),
            Answer::Rule(rule) => format!("rule for {number}: {}", rule.for_the_agent()),
        });
    }
}

impl Home {
    /// What it did by now. If the system is asked whether it can ask the person, it says so at once.
    fn did(&mut self) -> Vec<String> {
        if mem::take(&mut self.did.looks) {
            let says = self.did.cannot.clone().map_or(Ok(()), Err);
            self.asks.can_ask(&says, self.did.now, &mut self.did);
        }
        mem::take(&mut self.did.all)
    }

    fn look(&mut self) -> Vec<String> {
        self.asks.look(self.open.clone(), self.did.now, &mut self.did);
        self.did()
    }

    /// An agent wants this too.
    fn wants(&mut self, request: Request) -> Vec<String> {
        self.open.push(request);
        self.look()
    }

    /// Its computer closed the request of this number.
    fn closes(&mut self, number: u64) -> Vec<String> {
        self.open.retain(|request| request.number != number);
        self.look()
    }

    /// The person types a line, a while after the last one.
    fn types(&mut self, line: &str) -> Vec<String> {
        self.later(READ);
        self.types_at_once(line)
    }

    /// The person answers what stands, a second time where the first one may have been meant for a
    /// request that is gone.
    fn answers(&mut self, line: &str) -> Vec<String> {
        if self.asks.gone.is_some() {
            assert_eq!(self.types(line).first().map(String::as_str), Some(FOR_GONE));
        }
        self.types(line)
    }

    /// Whether a `yes` opens the system's window for what stands.
    fn yes_opens(&mut self) -> bool {
        let did = self.types("yes");
        matches!(did.as_slice(), [line, opened] if line == OPENS && opened.starts_with("Person: let "))
    }

    fn types_at_once(&mut self, line: &str) -> Vec<String> {
        self.asks.typed(line, self.did.now, self.did.now, &mut self.did);
        self.did()
    }

    fn checked(&mut self, ended: Result<CheckAnswer, Unasked>) -> Vec<String> {
        self.asks.checked(ended, self.did.now, &mut self.did);
        self.did()
    }

    /// The answer to the request of this number went so.
    fn went(&mut self, number: u64, went: Result<(), MeshError>) -> Vec<String> {
        let request = self.open.iter().find(|request| request.number == number);
        let key = Key::of(request.unwrap());
        let is_over = went.as_ref().map_or_else(is_over, |()| true);
        self.asks.settled(&key, went, self.did.now, &mut self.did);
        let mut did = self.did();
        if is_over {
            did.extend(self.closes(number));
        }
        did
    }

    /// Time passes, and with it whatever is due.
    fn later(&mut self, by: Duration) -> Vec<String> {
        let end = self.did.now + by;
        while let Some(due) = self.asks.due().filter(|due| *due <= end) {
            self.did.now = due.max(self.did.now);
            self.asks.tick(self.did.now, &mut self.did);
        }
        self.did.now = end;
        self.did()
    }

    /// Says no to the request of this number, which stands.
    fn says_no(&mut self, number: u64) -> Vec<String> {
        assert_eq!(self.types("no"), all([&format!("no to {number}")]));
        self.went(number, Ok(()))
    }
}

fn away() -> MeshError {
    MeshError::Away("it sleeps".to_owned())
}

fn refused(code: &str) -> MeshError {
    MeshError::Refused(Refusal::new(code, "it says why"))
}
