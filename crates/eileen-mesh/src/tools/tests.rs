//! The tools over a backend that answers anything, and what they are made of.

mod again;
mod ends;
mod find;
mod fit;
mod list;
mod trouble;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use eileen_contracts::core_io::Content;
use eileen_contracts::ids::{AgentId, Untrusted, WallTime};
use eileen_contracts::jobs::{ObservedSource, Route, Tier};
use eileen_contracts::mesh::{
    Agent, AgentList, AgentPage, AgentState, AnswerAgent, InterruptAgent, ReadAgent, RouteOffer,
    StartAgent, TellAgent,
};
use eileen_contracts::tools::mesh::{MeshAgent, MeshListOutput};
use eileen_contracts::tools::{ObservesRule, TierRule, ToolSpec};
use eileen_stdx::clock::ManualClock;
use eileen_stdx::ids::SeqIds;
use eileen_stdx::rng::CoreRng;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::sync::broadcast::{self, Receiver, Sender};
use tokio::time::Instant;

use super::{MeshTools, specs};
use crate::backend::{Machine, MeshBackend, MeshError, MeshEvent, Pending, Reach};
use crate::node::{MachineId, Refusal};

const ROUTES: [Route; 2] = [Route::CLAUDE, Route::CODEX];

/// Makes anything the types of the mesh can hold, more of what is hard to show than there is.
struct Maker(CoreRng);

impl Maker {
    fn one<T: Clone>(&mut self, of: &[T]) -> T {
        let at = usize::try_from(self.0.below(of.len() as u64)).unwrap();
        of[at].clone()
    }

    fn many<T>(&mut self, most: u64, make: impl Fn(&mut Self) -> T) -> Vec<T> {
        let most = self.one(&[1, 4, most]);
        (0..self.0.below(most + 1)).map(|_| make(self)).collect()
    }

    fn number(&mut self) -> u64 {
        let small = self.0.below(400);
        self.one(&[0, 1, small, small, small, u64::MAX - 1, u64::MAX])
    }

    fn at(&mut self) -> WallTime {
        let some = i64::try_from(self.0.below(1 << 50)).unwrap();
        WallTime(self.one(&[0, some, some, -some, i64::MIN, i64::MAX]))
    }

    fn text(&mut self) -> String {
        let letters = [
            "a",
            " ",
            "word ",
            "\"",
            "\\",
            "\n",
            "\t",
            "\u{1b}[2J",
            "\0",
            "\u{7f}",
            "é",
            "漢",
            "\u{202e}",
            "\u{2028}",
            "🙂",
            "{\"a\":",
            "</tool>",
        ];
        let most = self.one(&[0, 8, 8, 60, 60, 400, 9_000]);
        let only = self.one(&letters);
        let mixed = self.0.chance(1, 2);
        (0..self.0.below(most + 1)).map(|_| if mixed { self.one(&letters) } else { only }).collect()
    }

    fn words(&mut self) -> Untrusted<String> {
        Untrusted::new(self.text())
    }

    fn some<T>(&mut self, make: impl Fn(&mut Self) -> T) -> Option<T> {
        self.0.chance(2, 3).then(|| make(self))
    }

    fn agent(&mut self, id: AgentId) -> Agent {
        let states = [
            AgentState::Starting,
            AgentState::Working,
            AgentState::Waiting,
            AgentState::Idle,
            AgentState::Ended,
            AgentState::Other,
        ];
        Agent {
            id,
            route: self.one(&ROUTES),
            label: self.words(),
            folder: self.words(),
            state: self.one(&states),
            since: self.some(Self::at),
            question: self.some(Self::number),
            last: self.number(),
        }
    }

    fn error(&mut self) -> MeshError {
        let codes = ["busy", "no_agent", "waiting", "not_open", "no_route", "bad_request", "else"];
        let refusal = Refusal { code: self.one(&codes).to_owned(), text: self.text() };
        let away = MeshError::Away(self.text());
        let short = [MeshError::NoMachine, MeshError::Restarted, MeshError::Unreadable];
        let short = self.one(&short);
        self.one(&[away, MeshError::NoAnswer, short, MeshError::Refused(refusal)])
    }
}

/// Computers that answer anything about the agents they are asked for, sometimes nothing at all.
struct Anything {
    make: Mutex<Maker>,
    machines: Vec<Machine>,
    agents: Vec<AgentId>,
    events: Sender<MeshEvent>,
}

impl Anything {
    fn new(seed: u64) -> Self {
        let mut make = Maker(CoreRng::from_seed(seed));
        // The person gave the names here, and a name has some length at most.
        let label = |make: &mut Maker| {
            let letters = ["a", "B", " ", "\"", "\\", "é", "\u{202e}"];
            let most = make.one(&[3, 20, 128]);
            let label: String = (0..=most).map(|_| make.one(&letters)).collect();
            label
                .chars()
                .scan(0, |bytes, letter| {
                    *bytes += letter.len_utf8();
                    (*bytes <= 128).then_some(letter)
                })
                .collect()
        };
        let machines = (0..make.0.below(17)).map(|number| {
            let id = MachineId::from_random([u8::try_from(number).unwrap(); 16]);
            let (since, why) = (make.at(), make.some(Maker::text));
            let up = Reach::Up { since, release: make.words() };
            let away = Reach::Away { since: Some(since), why };
            let id = make.0.chance(9, 10).then_some(id);
            Machine { id, label: label(&mut make), reach: make.one(&[up.clone(), up, away]) }
        });
        let machines = machines.collect();
        let agents = (0..16).map(|number| AgentId::from_parts(1, number)).collect();
        Self { make: Mutex::new(make), machines, agents, events: broadcast::channel(1).0 }
    }

    fn answer<T: Send + 'static>(&self, make: impl FnOnce(&mut Maker) -> T) -> Pending<'_, T> {
        let make_one = &mut *self.make.lock().unwrap();
        if make_one.0.chance(1, 40) {
            return Box::pin(std::future::pending());
        }
        let error = make_one.0.chance(1, 10).then(|| make_one.error());
        let answer = error.map_or_else(|| Ok(make(make_one)), Err);
        let takes = make_one.one(&[0, 0, 100, 3_000]);
        Box::pin(async move {
            tokio::time::sleep(Duration::from_millis(takes)).await;
            answer
        })
    }
}

impl MeshBackend for Anything {
    fn machines(&self) -> Pending<'_, Vec<Machine>> {
        Box::pin(async { Ok(self.machines.clone()) })
    }

    fn agents<'a>(&'a self, machine: &'a MachineId) -> Pending<'a, AgentList> {
        // An agent is on one computer, mostly.
        let at = self.machines.iter().position(|one| one.id.as_ref() == Some(machine)).unwrap();
        self.answer(|make| {
            let routes = make.many(40, |make| RouteOffer {
                route: make.one(&ROUTES),
                version: make.some(Maker::words),
            });
            let known = self.agents.iter().enumerate();
            let known = known.filter(|(number, _)| number % 4 == at || make.0.chance(1, 200));
            let known: Vec<_> = known.map(|(_, id)| *id).collect();
            let mut agents: Vec<_> = known.into_iter().map(|id| make.agent(id)).collect();
            agents.extend(make.many(200, |make| {
                let id = AgentId::from_parts(2, make.0.next_u64().into());
                make.agent(id)
            }));
            AgentList { routes, agents }
        })
    }

    fn start<'a>(&'a self, _: &'a MachineId, start: StartAgent) -> Pending<'a, Agent> {
        self.answer(move |make| make.agent(start.agent))
    }

    fn tell<'a>(&'a self, _: &'a MachineId, tell: TellAgent) -> Pending<'a, Agent> {
        self.answer(move |make| make.agent(tell.agent))
    }

    fn answer<'a>(&'a self, _: &'a MachineId, answer: AnswerAgent) -> Pending<'a, Agent> {
        self.answer(move |make| make.agent(answer.agent))
    }

    fn read<'a>(&'a self, _: &'a MachineId, read: ReadAgent) -> Pending<'a, AgentPage> {
        self.answer(move |make| {
            let agent = make.agent(read.agent);
            AgentPage { agent, first_kept: make.number(), entries: Vec::new() }
        })
    }

    fn interrupt<'a>(&'a self, _: &'a MachineId, interrupt: InterruptAgent) -> Pending<'a, Agent> {
        self.answer(move |make| make.agent(interrupt.agent))
    }

    fn stop<'a>(&'a self, _: &'a MachineId, agent: AgentId) -> Pending<'a, Agent> {
        self.answer(move |make| make.agent(agent))
    }

    fn events(&self) -> Receiver<MeshEvent> {
        self.events.subscribe()
    }
}

#[test]
fn a_tool_says_whether_it_changes_anything_and_whether_an_agent_wrote_what_it_gives() {
    for ToolSpec { name, ops, timeout_ms, .. } in specs().unwrap() {
        let [op] = ops.as_slice() else { panic!("{name:?} does one thing") };
        let looks = name.as_str() == "mesh_list";
        let tier = if looks { Tier::Observe } else { Tier::Reversible };
        assert_eq!((op.read_only, op.tier), (looks, TierRule::Fixed(tier)), "{name:?}");
        // An interrupt made again can end the turn after the one that was meant.
        let again = ["mesh_list", "mesh_stop"].contains(&name.as_str());
        assert_eq!(op.idempotent, again, "whether a recipe may make {name:?} again");
        // The answer of each holds the name and the folder that an agent goes by.
        assert_eq!(op.observes, ObservesRule::Fixed(ObservedSource::Web), "{name:?}");
        assert!(timeout_ms < 60_000, "many clients give up on {name:?} then");
    }
}

fn reads_back<T: DeserializeOwned + Serialize>(output: &Value) -> T {
    let read: T = serde_json::from_value(output.clone()).unwrap();
    assert_eq!(serde_json::to_value(&read).unwrap(), *output);
    read
}

#[tokio::test(start_paused = true)]
async fn whatever_a_computer_sends_an_answer_fits_and_comes_in_time() {
    let specs = specs().unwrap();
    let (mut answered, mut said_beside) = (0, 0);
    for seed in 0..60 {
        let backend = Arc::new(Anything::new(seed));
        let clock = Arc::new(ManualClock::new(WallTime(1 << 49)));
        let over = Arc::<Anything>::clone(&backend);
        let tools = MeshTools::new(over, clock, Arc::new(SeqIds::new(1)));
        for ToolSpec { name, budget, timeout_ms, .. } in &specs {
            let args = {
                let make = &mut *backend.make.lock().unwrap();
                let agent = make.one(&backend.agents);
                let label = backend.machines.first().map(|one| one.label.clone());
                let machine = make.some(|_| label.clone()).flatten();
                let words = make.text();
                match name.as_str() {
                    "mesh_list" => json!({"machine": machine}),
                    "mesh_start" => {
                        let machine = machine.unwrap_or_else(|| make.text());
                        json!({"machine": machine, "name": words, "folder": words, "task": "a"})
                    }
                    "mesh_tell" => json!({"agent": agent, "text": words}),
                    "mesh_answer" => json!({"agent": agent, "question": 1, "answers": [words]}),
                    _ => json!({"agent": agent}),
                }
            };
            let asked = Instant::now();
            let result = tools.call(name.as_str(), &Untrusted::new(args)).await;
            let took = asked.elapsed();
            assert!(took <= Duration::from_millis((*timeout_ms).into()), "{name:?}: {took:?}");
            let (Content::Text(text), beside) = result.content.split_first().unwrap() else {
                panic!("{result:?}")
            };
            assert!(budget.holds(&result.content), "{name:?} {seed}: {}", text.get());
            let ends = ["mesh_interrupt", "mesh_stop"].contains(&name.as_str());
            assert!(beside.is_empty() || ends && !result.is_error, "{name:?}: {result:?}");
            said_beside += beside.len();
            let all = format!("{:?}", result.content);
            let again = ["call before", "one before"].iter().any(|words| all.contains(words));
            assert!(!again, "{name:?} is called once here: {all}");
            let Some(output) = result.output else { continue };
            let read: Value = serde_json::from_str(text.get()).unwrap();
            assert_eq!(read, *output.get());
            if name.as_str() == "mesh_list" {
                drop(reads_back::<MeshListOutput>(output.get()));
            } else {
                drop(reads_back::<MeshAgent>(output.get()));
            }
            answered += 1;
        }
    }
    assert!(answered > 150, "too few calls come to an answer: {answered}");
    assert!(said_beside > 20, "too few ends go unseen: {said_beside}");
}
