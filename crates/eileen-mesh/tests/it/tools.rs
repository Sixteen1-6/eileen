//! The tools over whole hosts, as a model calls them. The agents do what their messages say, and a
//! computer can go away, keep silent, answer late or lose its answers.

mod claims;
mod ends;
mod lost;
mod needs;
mod recap;
mod restart;
mod slow;
mod trouble;
mod wait;

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eileen_contracts::core_io::Content;
use eileen_contracts::ids::{AgentId, AgentInputId, Untrusted, WallTime};
use eileen_contracts::jobs::Route;
use eileen_contracts::mesh::{
    AgentEnd, AgentEvent, QuestionPart, ReadAgent, RouteOffer, StartAgent, Want, WantCovers,
    WantNeed, WantReason, WantText, name,
};
use eileen_mesh::backend::{
    Carried, Carry, Happened, Machine, MeshBackend as _, MeshError, MeshEvent, Pending, Reach,
};
use eileen_mesh::host::{Host, Running, Session, SessionStarter, Told};
use eileen_mesh::node::{BUSY, Body, MachineId, Refusal};
use eileen_mesh::serve::NOT_ALLOWED;
use eileen_mesh::tools::{MeshTools, specs};
use eileen_rt::task::spawn;
use eileen_stdx::clock::ManualClock;
use eileen_stdx::ids::{Ids as _, SeqIds};
use serde_json::{Value, json};
use tokio::sync::broadcast::{self, Receiver, Sender};
use tokio::time::{Instant, sleep, timeout};

const SECOND: Duration = Duration::from_secs(1);
/// The time in every id the tools are given.
const STAMP: u64 = 7;

/// Plays agents. Each message is a turn, and its first word says what happens in it. One that comes
/// before the turn is over waits.
struct Player;

impl SessionStarter for Player {
    fn offers(&self) -> Vec<RouteOffer> {
        let version = Some(Untrusted::new("2.0".to_owned()));
        vec![
            RouteOffer { route: Route::CLAUDE, version },
            RouteOffer { route: Route::CODEX, version: None },
        ]
    }

    fn run(&self, start: StartAgent, mut session: Session) -> Running {
        Box::pin(async move {
            let folder = Some(Untrusted::new(start.folder));
            session.report(AgentEvent::Started { model: None, folder });
            let (mut words, mut waiting) = (start.task, VecDeque::new());
            loop {
                let failed = words.starts_with("fail");
                let work = words.strip_prefix("fail ").unwrap_or(&words);
                let Some(summary) = turn(work, &mut session, &mut waiting).await else {
                    return AgentEnd::Exited;
                };
                let summary = Untrusted::new(summary);
                session.report(AgentEvent::TurnEnded { failed, summary });
                words = loop {
                    if let Some(words) = waiting.pop_front() {
                        break words;
                    }
                    match session.next().await {
                        Some(Told::Message(_, words)) => break words,
                        Some(
                            Told::Answer(..)
                            | Told::Permit { .. }
                            | Told::Interrupt
                            | Told::Mode(_),
                        ) => {}
                        None => return AgentEnd::Exited,
                    }
                };
            }
        })
    }
}

/// Wants a permission for each of these at once, as a CLI does that runs tools side by side.
async fn both(commands: &str, session: &mut Session) -> Option<String> {
    for command in commands.split(' ') {
        session.want(wants(command, 600)).unwrap();
    }
    for _ in commands.split(' ') {
        session.next().await?;
    }
    Some(format!("did {commands}"))
}

/// One turn. Gives its last words, or nothing when the agent is to end.
async fn turn(
    words: &str,
    session: &mut Session,
    waiting: &mut VecDeque<String>,
) -> Option<String> {
    let (what, rest) = words.split_once(' ').unwrap_or((words, ""));
    match what {
        // Works until it is interrupted, and takes so many seconds to end then.
        "work" => {
            interrupted(session, waiting).await?;
            sleep(SECOND * rest.parse().unwrap_or(0)).await;
            Some("interrupted".to_owned())
        }
        // Works for so many seconds, or until it is interrupted.
        "take" => {
            let turn = SECOND * rest.parse().unwrap();
            match timeout(turn, interrupted(session, waiting)).await {
                Ok(interrupted) => interrupted.map(|()| "interrupted".to_owned()),
                Err(_) => Some(format!("took {rest}")),
            }
        }
        // Works until it is told to end. Its turn is over then, and it takes so many seconds to go.
        "linger" => {
            while session.next().await.is_some() {}
            let summary = Untrusted::new("cut short".to_owned());
            session.report(AgentEvent::TurnEnded { failed: true, summary });
            sleep(SECOND * rest.parse().unwrap_or(0)).await;
            None
        }
        "ask" => {
            let text = Untrusted::new(rest.to_owned());
            let choices = ["red", "blue"].map(|word| Untrusted::new(word.to_owned())).to_vec();
            session.ask(vec![QuestionPart { text, choices }])?;
            match session.next().await? {
                Told::Answer(_, answers) => Some(answers.concat()),
                Told::Interrupt => Some("interrupted".to_owned()),
                Told::Message(..) | Told::Permit { .. } | Told::Mode(_) => {
                    panic!("told while it waits")
                }
            }
        }
        // Works for so many seconds, and wants a permission for so many to run the rest then.
        "want" => {
            let (after, rest) = rest.split_once(' ').unwrap();
            let (waits, command) = rest.split_once(' ').unwrap();
            sleep(SECOND * after.parse().unwrap()).await;
            session.want(wants(command, waits.parse().unwrap())).unwrap();
            let Told::Permit { allowed, .. } = session.next().await? else {
                panic!("told while it waits")
            };
            Some(allowed.map_or_else(|| "may not".to_owned(), |_| format!("did {command}")))
        }
        "both" => both(rest, session).await,
        "use" => {
            for (id, tool, input) in [
                ("a", "Read", json!({"file_path": "notes.md"})),
                ("b", "Bash", json!({"command": "cargo test", "timeout": 5})),
                ("c", "Read", json!({"file_path": "notes.md"})),
            ] {
                session.report(used(id, tool, input));
                session.report(done(id, id != "b"));
            }
            Some("used them".to_owned())
        }
        // Uses a tool on so many files.
        "edit" => {
            for number in 1..=rest.parse::<u32>().unwrap() {
                let (id, file) = (number.to_string(), format!("{number}.md"));
                session.report(used(&id, "Edit", json!({"file_path": file})));
                session.report(done(&id, true));
            }
            Some(format!("edited {rest} files"))
        }
        // Uses a tool that fails after so many seconds.
        "break" => {
            session.report(used("a", "Bash", json!({"command": "cargo test"})));
            sleep(SECOND * rest.parse::<u32>().unwrap()).await;
            session.report(done("a", false));
            Some("broke it".to_owned())
        }
        "leave" => None,
        _ => {
            session.report(AgentEvent::Said { text: Untrusted::new(words.to_owned()) });
            Some(format!("did {words}"))
        }
    }
}

/// Works until it is interrupted. What it is told until then waits.
async fn interrupted(session: &mut Session, waiting: &mut VecDeque<String>) -> Option<()> {
    loop {
        match session.next().await? {
            Told::Message(_, words) => waiting.push_back(words),
            Told::Answer(..) | Told::Permit { .. } | Told::Mode(_) => {}
            Told::Interrupt => return Some(()),
        }
    }
}

/// What an agent wants that is to run `command`, and waits for it for so many seconds.
fn wants(command: &str, waits_s: u32) -> Want {
    let text = |text: &str| Untrusted::new(text.to_owned());
    Want {
        tool: text("Bash"),
        folder: text("/work"),
        shows: vec![WantText { what: text("command"), text: text(command) }],
        needs: vec![WantNeed::Yes],
        covers: WantCovers::ThisCall,
        why: vec![WantReason { rule: text("a build"), text: text("It builds."), about: None }],
        waits_s,
    }
}

fn used(id: &str, tool: &str, input: Value) -> AgentEvent {
    let [id, tool] = [id, tool].map(|text| Untrusted::new(text.to_owned()));
    AgentEvent::ToolUsed { id, tool, input: Untrusted::new(input) }
}

fn done(id: &str, ok: bool) -> AgentEvent {
    AgentEvent::ToolDone { id: Untrusted::new(id.to_owned()), ok }
}

/// How the requests of a computer fare.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Way {
    There,
    Away,
    /// It is not paired any more.
    Forgotten,
    /// It refuses everything until later.
    Busy,
    /// No AI program is ready there.
    Bare,
    /// It was started again, and has none of the agents it had.
    Restarted,
    /// It is started again before it answers.
    Restarts,
    /// It takes nothing in and says nothing.
    Silent,
    /// It does what it is asked, and says nothing.
    Mute,
    /// It answers after so many seconds.
    Late(u64),
    /// What it says cannot be read.
    Garbled,
    /// Its owner lets nobody but them run agents there.
    Refuses,
}

struct Computer {
    id: Option<MachineId>,
    label: String,
    host: Host,
    restarted: Host,
    way: Mutex<Way>,
    /// How the requests of this name fare, when that is another way.
    only: Mutex<Option<(&'static str, Way)>>,
    /// The requests that were made of it.
    asked: Mutex<Vec<(String, Body)>>,
}

/// The person's other computers.
#[derive(Clone)]
struct Net {
    computers: Arc<[Computer]>,
    events: Sender<MeshEvent>,
    /// Whether nobody can say which computers there are.
    hidden: Arc<AtomicBool>,
}

impl Net {
    fn new(labels: &[&str], clock: &Arc<ManualClock>) -> Self {
        let (events, _) = broadcast::channel(1024);
        let computer = |(number, label): (usize, &&str)| {
            let machine = MachineId::from_random([u8::try_from(number).unwrap(); 16]);
            let host = || Host::new(Box::new(Player), Arc::<ManualClock>::clone(clock));
            let (host, restarted) = (host(), host());
            let (mut news, tell, from) = (host.news(), events.clone(), machine.clone());
            spawn("test.news", async move {
                while let Ok(news) = news.recv().await {
                    let what = Happened::News(news);
                    let _unheard = tell.send(MeshEvent { machine: from.clone(), what });
                }
            });
            // One that was paired and never linked since.
            let id = (!label.starts_with("new")).then_some(machine);
            let (way, only) = (Mutex::new(Way::There), Mutex::default());
            let (label, asked) = ((*label).to_owned(), Mutex::default());
            Computer { id, label, host, restarted, way, only, asked }
        };
        let computers = labels.iter().enumerate().map(computer).collect();
        Self { computers, events, hidden: Arc::default() }
    }

    fn hide(&self, hidden: bool) {
        self.hidden.store(hidden, Ordering::Relaxed);
    }

    /// The requests called `asks` that were made of a computer.
    fn asked(&self, computer: usize, asks: &str) -> Vec<Body> {
        let asked = self.computers[computer].asked.lock().unwrap();
        asked.iter().filter(|(name, _)| name == asks).map(|(_, with)| with.clone()).collect()
    }

    /// The requests called `of` fare in another way than all others.
    fn only(&self, computer: usize, of: &'static str, way: Way) {
        *self.computers[computer].only.lock().unwrap() = Some((of, way));
    }

    fn set(&self, computer: usize, way: Way) {
        let computer = &self.computers[computer];
        *computer.way.lock().unwrap() = way;
        let there = !matches!(way, Way::Away | Way::Forgotten);
        let what = if there { Happened::Up } else { Happened::Away };
        if let Some(machine) = computer.id.clone() {
            let _unheard = self.events.send(MeshEvent { machine, what });
        }
    }
}

impl Carry for Net {
    fn machines(&self) -> Pending<'_, Vec<Machine>> {
        let machine = |one: &Computer| {
            let away = *one.way.lock().unwrap() == Way::Away || one.id.is_none();
            let reach = if away {
                Reach::Away { since: Some(WallTime(0)), why: Some("asleep".to_owned()) }
            } else {
                Reach::Up { since: WallTime(0), release: Untrusted::new("0.1.0".to_owned()) }
            };
            Machine { id: one.id.clone(), label: one.label.clone(), reach }
        };
        let paired = |one: &&Computer| *one.way.lock().unwrap() != Way::Forgotten;
        let machines = self.computers.iter().filter(paired).map(machine).collect();
        let hidden = self.hidden.load(Ordering::Relaxed);
        Box::pin(async move { if hidden { Err(MeshError::NoAnswer) } else { Ok(machines) } })
    }

    fn carry<'a>(&'a self, machine: &'a MachineId, name: &'a str, with: Body) -> Pending<'a, Body> {
        Box::pin(async move {
            let one = self.computers.iter().find(|one| one.id.as_ref() == Some(machine));
            let one = one.ok_or(MeshError::NoMachine)?;
            one.asked.lock().unwrap().push((name.to_owned(), with.clone()));
            let only = one.only.lock().unwrap().filter(|(of, _)| *of == name);
            let way = only.map_or_else(|| *one.way.lock().unwrap(), |(_, way)| way);
            match way {
                Way::Away => return Err(MeshError::Away("asleep".to_owned())),
                Way::Forgotten => return Err(MeshError::NoMachine),
                Way::Busy => {
                    return Err(Refusal::new(BUSY, "too many requests are open").into());
                }
                Way::Refuses => return Err(Refusal::new(NOT_ALLOWED, "no agents here").into()),
                Way::Silent => std::future::pending().await,
                Way::Late(seconds) => sleep(SECOND * u32::try_from(seconds).unwrap()).await,
                Way::There
                | Way::Bare
                | Way::Restarted
                | Way::Restarts
                | Way::Mute
                | Way::Garbled => {}
            }
            let host = if way == Way::Restarted { &one.restarted } else { &one.host };
            let mut answer = host.ask(name, with)?;
            if way == Way::Bare && name == name::LIST {
                answer.insert("routes".to_owned(), json!([]));
            }
            match way {
                Way::Mute => std::future::pending().await,
                Way::Garbled => Err(MeshError::Unreadable),
                Way::Restarts => Err(MeshError::Restarted),
                Way::There
                | Way::Away
                | Way::Forgotten
                | Way::Busy
                | Way::Refuses
                | Way::Bare
                | Way::Restarted
                | Way::Silent
                | Way::Late(_) => Ok(answer),
            }
        })
    }

    fn events(&self) -> Receiver<MeshEvent> {
        self.events.subscribe()
    }
}

/// A model with the tools.
struct World {
    net: Net,
    tools: MeshTools,
    clock: Arc<ManualClock>,
    ids: Arc<SeqIds>,
}

impl World {
    fn new(labels: &[&str]) -> Self {
        let clock = Arc::new(ManualClock::new(WallTime(0)));
        let net = Net::new(labels, &clock);
        let ids = Arc::new(SeqIds::new(STAMP));
        let tools = tools(&net, &clock, &ids);
        Self { net, tools, clock, ids }
    }

    /// The same computers with another Eileen, which started nothing.
    fn another(&self) -> Self {
        let (net, clock, ids) = (self.net.clone(), Arc::clone(&self.clock), Arc::clone(&self.ids));
        Self { tools: tools(&net, &clock, &ids), net, clock, ids }
    }

    async fn call(&self, tool: &str, args: Value) -> Result<Value, String> {
        call(&self.tools, tool, args).await
    }

    /// The same, with what the tool says beside its answer.
    async fn hear(&self, tool: &str, args: Value) -> Result<(Value, Option<String>), String> {
        hear(&self.tools, tool, args).await
    }

    /// Starts an agent and gives its id.
    async fn start(&self, machine: &str, task: &str) -> Value {
        let args = json!({"machine": machine, "name": "player", "task": task});
        let started = self.call("mesh_start", args).await.unwrap();
        assert_eq!(started["route"], "claude", "the first that its computer offers");
        started["agent"].clone()
    }

    async fn wait(&self, agents: &[&Value], within_s: u64) -> (Value, Duration) {
        let asked = Instant::now();
        let args = json!({"agents": agents, "within_s": within_s});
        (self.call("mesh_wait", args).await.unwrap(), asked.elapsed())
    }

    /// The first computer's agent a second later, which is enough for a turn that does not work on.
    async fn later(&self) -> Value {
        sleep(SECOND).await;
        let list = self.call("mesh_list", json!({})).await.unwrap();
        list["machines"][0]["agents"][0].clone()
    }

    /// What the first computer keeps of what `agent` was told and said at the end of its turns.
    async fn heard_and_said(&self, agent: &Value) -> Vec<String> {
        let agent = serde_json::from_value(agent.clone()).unwrap();
        let machine = MachineId::from_random([0; 16]);
        let read = ReadAgent { agent, after: 0, limit: 256 };
        let page = Carried(self.net.clone()).read(&machine, read).await.unwrap();
        let words = page.entries.into_iter().filter_map(|entry| {
            let (AgentEvent::Told { text, .. } | AgentEvent::TurnEnded { summary: text, .. }) =
                entry.event
            else {
                return None;
            };
            Some(text.into_inner())
        });
        words.collect()
    }

    /// How many agents each computer has.
    async fn count(&self) -> Vec<usize> {
        let list = self.call("mesh_list", json!({})).await.unwrap();
        let machines = list["machines"].as_array().unwrap();
        machines.iter().map(|one| one["agents"].as_array().unwrap().len()).collect()
    }
}

/// Calls a tool. Gives what a recipe reads, or the words of an error.
async fn call(tools: &MeshTools, tool: &str, args: Value) -> Result<Value, String> {
    Ok(hear(tools, tool, args).await?.0)
}

/// Calls a tool, and gives what it says beside its answer too.
async fn hear(
    tools: &MeshTools,
    tool: &str,
    args: Value,
) -> Result<(Value, Option<String>), String> {
    let all = specs().unwrap();
    let spec = all.iter().find(|spec| spec.name.as_str() == tool).unwrap();
    let asked = Instant::now();
    let result = tools.call(tool, &Untrusted::new(args)).await;
    let passed = asked.elapsed();
    assert!(passed <= Duration::from_millis(spec.timeout_ms.into()), "{tool}: {passed:?}");
    assert!(spec.budget.holds(&result.content), "{tool}: {result:?}");
    let (text, beside) = match result.content.as_slice() {
        [Content::Text(text)] => (text, None),
        [Content::Text(text), Content::Text(beside)] => (text, Some(beside.get().clone())),
        _ => panic!("{result:?}"),
    };
    assert_eq!(result.is_error, result.output.is_none());
    assert!(!result.is_error || beside.is_none(), "an error says it all: {result:?}");
    let Some(output) = &result.output else { return Err(text.get().clone()) };
    let read: Value = serde_json::from_str(text.get()).unwrap();
    assert_eq!(read, *output.get(), "a model and a recipe read the same");
    Ok((read, beside))
}

fn tools(net: &Net, clock: &Arc<ManualClock>, ids: &Arc<SeqIds>) -> MeshTools {
    let (clock, ids) = (Arc::<ManualClock>::clone(clock), Arc::<SeqIds>::clone(ids));
    MeshTools::new(Arc::new(Carried(net.clone())), clock, ids)
}

/// An id that no agent has.
fn nobody() -> Value {
    json!("agent_00000000000000000000000001")
}

/// The ids in one part of what a wait gives.
fn ids(waited: &Value, part: &str) -> Vec<Value> {
    let part = waited[part].as_array().unwrap().iter();
    part.map(|one| match &one["agent"] {
        Value::Object(agent) => agent["agent"].clone(),
        Value::String(_) => one["agent"].clone(),
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::Array(_) => one.clone(),
    })
    .collect()
}

#[tokio::test(start_paused = true)]
async fn a_model_starts_an_agent_gives_it_more_work_and_stops_it() {
    let world = World::new(&["Desk", "Laptop"]);
    world.clock.advance(SECOND * 60);
    let list = world.call("mesh_list", json!({})).await.unwrap();
    let desk = &list["machines"][0];
    assert_eq!(
        (&desk["machine"], &desk["up"], &desk["for_s"]),
        (&json!("Desk"), &json!(true), &json!(60))
    );
    let routes =
        json!([{"route": "claude", "version": "2.0"}, {"route": "codex", "version": null}]);
    assert_eq!(desk["routes"], routes);

    let args = json!({
        "machine": "desk", "route": "codex", "name": "Notes", "folder": "/home/me", "task": "one",
    });
    let started = world.call("mesh_start", args).await.unwrap();
    assert_eq!((&started["machine"], &started["route"]), (&json!("Desk"), &json!("codex")));
    assert_eq!((&started["name"], &started["state"]), (&json!("Notes"), &json!("starting")));
    let agent = &started["agent"];

    world.later().await;
    world.clock.advance(SECOND * 5);
    let idle = world.later().await;
    assert_eq!((&idle["agent"], &idle["state"]), (agent, &json!("idle")));
    assert_eq!((&idle["folder"], &idle["for_s"]), (&json!("/home/me"), &json!(5)));
    let told = world.call("mesh_tell", json!({"agent": agent, "text": "two"})).await.unwrap();
    assert_eq!(told["state"], "working");
    assert_eq!(world.later().await["state"], "idle");
    assert_eq!(world.heard_and_said(agent).await, ["one", "did one", "two", "did two"]);

    let stopped = world.call("mesh_stop", json!({"agent": agent})).await.unwrap();
    assert_eq!(stopped["state"], "ended");
    assert_eq!(world.count().await, [1, 0], "it is still there to be read");

    let agent = world.start("Desk", "linger 3").await;
    world.later().await;
    let asked = Instant::now();
    let stopped = world.call("mesh_stop", json!({"agent": agent})).await.unwrap();
    assert_eq!((asked.elapsed(), &stopped["state"]), (SECOND * 3, &json!("ended")));
}

#[tokio::test(start_paused = true)]
async fn every_id_is_the_next_of_those_the_tools_are_given() {
    let world = World::new(&["Desk"]);
    let agent = world.start("Desk", "work").await;
    world.call("mesh_tell", json!({"agent": agent, "text": "more"})).await.unwrap();
    world.call("mesh_interrupt", json!({"agent": agent})).await.unwrap();
    let given = SeqIds::new(STAMP);
    let agent = json!(AgentId::from_ulid(given.ulid()));
    let [tell, interrupt] = [(); 2].map(|()| json!(AgentInputId::from_ulid(given.ulid())));
    let asked = |asks| world.net.asked(0, asks).remove(0);
    assert_eq!(asked(name::START)["agent"], agent);
    assert_eq!((&asked(name::TELL)["agent"], &asked(name::TELL)["input"]), (&agent, &tell));
    assert_eq!(asked(name::INTERRUPT)["input"], interrupt);
}

#[tokio::test(start_paused = true)]
async fn a_model_hears_what_an_agent_did_and_reads_it() {
    let world = World::new(&["Desk"]);
    let agent = &world.start("Desk", "use").await;
    let (waited, _) = world.wait(&[agent], 45).await;
    let recap = &waited["ready"][0];
    assert_eq!((&recap["agent"]["agent"], &recap["agent"]["state"]), (agent, &json!("idle")));
    assert_eq!((&recap["task"], &recap["said"]), (&json!("use"), &json!("used them")));
    let tools = json!([
        {"tool": "Read", "on": "notes.md", "times": 2, "failed": 0},
        {"tool": "Bash", "on": "cargo test", "times": 1, "failed": 1},
    ]);
    assert_eq!((&recap["tools"], &recap["older"]), (&tools, &json!(0)));

    world.call("mesh_tell", json!({"agent": agent, "text": "more"})).await.unwrap();
    let (waited, _) = world.wait(&[agent], 45).await;
    let second = &waited["ready"][0];
    assert_eq!((&second["task"], &second["told"]), (&json!(null), &json!("more")));
    assert_eq!((&second["said"], &second["tools"]), (&json!("did more"), &json!([])));

    let new = json!({"agent": agent, "after": recap["until"]});
    let recap = world.call("mesh_recap", new).await.unwrap();
    assert_eq!((&recap["told"], &recap["until"]), (&second["told"], &second["until"]));
    let whole = world.call("mesh_recap", json!({"agent": agent})).await.unwrap();
    assert_eq!((&whole["task"], &whole["told"]), (&json!("use"), &json!("more")));

    world.clock.advance(SECOND * 5);
    let read = world.call("mesh_read", json!({"agent": agent, "limit": 2})).await.unwrap();
    let entries = read["entries"].as_array().unwrap();
    assert_eq!((entries.len(), &read["next"], &read["cut"]), (2, &json!(null), &json!(false)));
    assert_eq!(entries[1]["event"]["summary"], "did more");
    assert_eq!((&entries[1]["ago_s"], &read["agent"]["for_s"]), (&json!(5), &json!(5)));
}

#[tokio::test(start_paused = true)]
async fn a_call_whose_answer_was_lost_is_made_again_and_starts_nothing_twice() {
    let world = World::new(&["Desk"]);
    let start = json!({"machine": "Desk", "route": "claude", "name": "player", "task": "one"});
    world.net.set(0, Way::Mute);
    let lost = world.call("mesh_start", start.clone()).await.unwrap_err();
    assert!(lost.contains("remembers this call for five minutes: make it again"), "{lost}");
    world.net.set(0, Way::There);
    let started = world.call("mesh_start", start.clone()).await.unwrap();
    assert_eq!(world.count().await, [1], "it took up the first");

    let tell = json!({"agent": started["agent"], "text": "two"});
    world.net.set(0, Way::Mute);
    let lost = world.call("mesh_tell", tell.clone()).await.unwrap_err();
    assert!(lost.contains("the agent hears it once"), "{lost}");
    world.net.set(0, Way::There);
    world.call("mesh_tell", tell.clone()).await.unwrap();
    world.later().await;
    let once = ["one", "did one", "two", "did two"];
    assert_eq!(world.heard_and_said(&started["agent"]).await, once);
    // Each was answered now, so the same words are meant again.
    world.call("mesh_tell", tell).await.unwrap();
    world.later().await;
    assert_eq!(world.heard_and_said(&started["agent"]).await.len(), 6);
    world.call("mesh_start", start).await.unwrap();
    assert_eq!(world.count().await, [2]);
}

#[tokio::test(start_paused = true)]
async fn a_call_that_was_given_up_is_taken_up_by_the_next_one() {
    let world = World::new(&["Desk"]);
    let start = json!({"machine": "Desk", "route": "claude", "name": "player", "task": "one"});
    world.net.set(0, Way::Mute);
    let given_up = timeout(SECOND, world.call("mesh_start", start.clone())).await;
    assert!(given_up.is_err());
    // Two at once are one call, whoever makes them.
    world.net.set(0, Way::Late(1));
    let again = tokio::join!(
        world.call("mesh_start", start.clone()),
        world.call("mesh_start", start.clone()),
    );
    assert_eq!(again.0.unwrap()["agent"], again.1.unwrap()["agent"]);
    assert_eq!(world.count().await, [1]);

    // Five minutes later nobody remembers what the first was about.
    world.net.set(0, Way::Mute);
    world.call("mesh_start", start.clone()).await.unwrap_err();
    world.net.set(0, Way::There);
    sleep(SECOND * 300).await;
    world.call("mesh_start", start).await.unwrap();
    assert_eq!(world.count().await, [3]);
}

#[tokio::test(start_paused = true)]
async fn a_computer_is_named_by_its_name_or_its_id() {
    let world = World::new(&["Desk", "Laptop", "laptop ", "new Tablet"]);
    let id = MachineId::from_random([0; 16]);
    for asked in ["Desk", " dESK ", id.as_str(), &format!(" {id}\n")] {
        let args = json!({"machine": asked, "name": "player", "task": "one"});
        assert_eq!(world.call("mesh_start", args).await.unwrap()["machine"], "Desk", "{asked}");
    }
    let args = |asked: &str| json!({"machine": asked});
    let exact = world.call("mesh_list", args("Laptop")).await.unwrap();
    assert_eq!(exact["machines"].as_array().unwrap().len(), 1, "one is written just so");
    let id = exact["machines"][0]["id"].clone();
    let several = world.call("mesh_list", args("LAPTOP")).await.unwrap_err();
    assert!(several.contains(id.as_str().unwrap()), "{several}");
    let start = json!({"machine": id, "name": "player", "task": "one"});
    let started = world.call("mesh_start", start).await.unwrap();
    assert_eq!(started["machine"], id, "its name would not say which one it is");

    let none = world.call("mesh_list", args("Phone")).await.unwrap_err();
    assert!(none.contains("\"Desk\", \"Laptop\", \"laptop \", \"new Tablet\""), "{none}");
    let new = world.call("mesh_list", args("new tablet")).await.unwrap();
    assert_eq!(
        (&new["machines"][0]["up"], &new["machines"][0]["id"]),
        (&json!(false), &json!(null))
    );
    let start = json!({"machine": "new tablet", "name": "player", "task": "one"});
    let never = world.call("mesh_start", start).await.unwrap_err();
    assert!(never.contains("never reached"), "{never}");

    let alone = World::new(&[]);
    for args in [json!({}), args("Desk")] {
        let none = alone.call("mesh_list", args).await.unwrap_err();
        assert!(none.contains("eileen mesh pair"), "{none}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_question_is_answered_by_its_number_and_by_nothing_else() {
    let world = World::new(&["Desk"]);
    let agent = world.start("Desk", "ask Which colour?").await;
    let asks = world.later().await;
    assert_eq!(asks["state"], "asks_you");
    let number = asks["asks"].as_u64().unwrap();

    let tell = json!({"agent": agent, "text": "blue"});
    let words = world.call("mesh_tell", tell).await.unwrap_err();
    assert!(words.contains("mesh_answer answers it"), "{words}");
    let answer = async |question: u64, answers: &[&str]| {
        let args = json!({"agent": agent, "question": question, "answers": answers});
        world.call("mesh_answer", args).await
    };
    let old = answer(number - 1, &["red"]).await.unwrap_err();
    assert!(old.contains("mesh_recap shows what the agent asks now"), "{old}");
    let few = answer(number, &[]).await.unwrap_err();
    assert!(few.contains("refused"), "{few}");
    let answered = answer(number, &["blue"]).await.unwrap();
    assert_eq!((&answered["state"], &answered["asks"]), (&json!("working"), &json!(null)));

    assert_eq!(world.later().await["state"], "idle");
    assert_eq!(world.heard_and_said(&agent).await, ["ask Which colour?", "blue"]);
    let over = answer(number, &["red"]).await.unwrap_err();
    assert!(over.contains("mesh_recap shows what the agent asks now"), "{over}");
}

#[tokio::test(start_paused = true)]
async fn an_interrupt_ends_the_turn_and_keeps_the_agent() {
    let world = World::new(&["Desk"]);
    let agent = world.start("Desk", "work").await;
    let one = json!({"agent": agent});
    let interrupted = world.call("mesh_interrupt", one.clone()).await.unwrap();
    assert_eq!(interrupted["state"], "idle", "it is over once the call returns");
    let asked = Instant::now();
    let idle = world.call("mesh_interrupt", one.clone()).await.unwrap();
    assert_eq!((asked.elapsed(), &idle["state"]), (Duration::ZERO, &json!("idle")));
    world.call("mesh_tell", json!({"agent": agent, "text": "more"})).await.unwrap();
    assert_eq!(world.later().await["state"], "idle");
    let heard = world.heard_and_said(&agent).await;
    assert_eq!(heard, ["work", "interrupted", "more", "did more"]);

    // Its first turn takes three seconds to end, and a message waits for it.
    let agent = world.start("Desk", "work 3").await;
    let two = json!({"agent": agent});
    world.call("mesh_tell", json!({"agent": agent, "text": "work"})).await.unwrap();
    let asked = Instant::now();
    let interrupted = world.call("mesh_interrupt", two.clone()).await.unwrap();
    assert_eq!((asked.elapsed(), &interrupted["state"]), (SECOND * 3, &json!("working")));
    assert_eq!(world.heard_and_said(&agent).await, ["work 3", "work", "interrupted"]);
    let interrupted = world.call("mesh_interrupt", two).await.unwrap();
    assert_eq!(interrupted["state"], "idle", "nothing waits any more");

    // Its computer goes away before the end of the turn can be seen.
    world.call("mesh_tell", json!({"agent": one["agent"], "text": "work"})).await.unwrap();
    world.net.set(0, Way::Late(2));
    let gone = async {
        sleep(SECOND).await;
        world.net.set(0, Way::Away);
    };
    let asked = Instant::now();
    let (interrupted, ()) = tokio::join!(world.call("mesh_interrupt", one), gone);
    assert_eq!(interrupted.unwrap()["state"], "working", "as it was last");
    assert_eq!(asked.elapsed(), SECOND * 14);
}

#[tokio::test(start_paused = true)]
async fn the_longest_folder_there_is_comes_back_whole() {
    let world = World::new(&["Desk"]);
    let path = r"C:\".to_owned() + &r"a\".repeat(510);
    // JSON writes each `\` as two characters, so none takes more room than the second.
    for folder in [path, r"\".repeat(1_024)] {
        let args = json!({"machine": "Desk", "name": "a", "folder": folder, "task": "one"});
        let started = world.call("mesh_start", args).await.unwrap();
        assert_eq!(started["folder"], json!(folder));
    }
}
