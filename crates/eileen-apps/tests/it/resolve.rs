//! Requests to Resolve from start to end, as the sidecar will make them: through the gate, the
//! bridge's lines and the question which project, with a made-up Resolve behind the bridge.

use std::collections::BTreeMap;

use eileen_apps::resolve::bridge::methods::{
    self, LoadProject, Method, ProjectsRecent, SetTimeline, Timelines,
};
use eileen_apps::resolve::bridge::{Answer, Bridge, Failure, RequestId, Step as BridgeStep};
use eileen_apps::resolve::project::{NextStep, ProjectView, TimelineSearch};
use eileen_apps::resolve::settings::Scripting;
use eileen_apps::resolve::{
    Asked, Call, HELLO_NS, Hello, Process, ResolveGate, STARTING, Silence, Step,
};
use eileen_contracts::ids::MonoTime;
use serde_json::{Value, json};

const SECOND: u64 = 1_000_000_000;
/// How long the sidecar sleeps at most.
const TICK: u64 = SECOND / 10;
/// How long a request may wait for the bridge.
const PATIENCE: u64 = 10 * SECOND;

/// The Resolve behind the bridge, as its script would see it.
struct Resolve {
    opened: Option<u64>,
    /// From when on it lets the script in.
    answers_from: u64,
    /// From when on it hangs.
    hangs_from: u64,
    /// Its projects, each with its timelines.
    projects: BTreeMap<&'static str, Vec<&'static str>>,
    project: String,
    timeline: Option<String>,
}

impl Resolve {
    fn answer(&mut self, method: &str, arg: &str) -> Result<Value, &'static str> {
        let timelines = self.projects.get(self.project.as_str()).cloned().unwrap_or_default();
        Ok(match method {
            "hello" => json!({ "version": "21.0.1" }),
            "projects_recent" => {
                let names: Vec<_> = self.projects.keys().collect();
                json!({ "names": names, "current": self.project })
            }
            // What a Lua script without a type for lists writes for an empty one.
            "timelines" if timelines.is_empty() => json!({ "names": {} }),
            "timelines" => json!({ "names": timelines, "current": self.timeline }),
            "load_project" if self.projects.contains_key(arg) => {
                (self.project, self.timeline) = (arg.to_owned(), None);
                json!({ "current": arg })
            }
            "set_timeline" if timelines.contains(&arg) => {
                self.timeline = Some(arg.to_owned());
                json!({ "current": arg })
            }
            _ => return Err("refused"),
        })
    }
}

/// The loop that the sidecar will run.
struct Sidecar {
    now: u64,
    gate: ResolveGate,
    bridge: Bridge,
    resolve: Resolve,
    /// Whether a bridge process runs, and when the request that it has is done.
    runs: bool,
    works_on: Option<(String, u64)>,
    hellos: BTreeMap<RequestId, Asked>,
    ended: BTreeMap<RequestId, Answer>,
    said: Vec<&'static str>,
    written: Vec<String>,
}

impl Sidecar {
    fn new() -> Self {
        let projects = [("Anna's 30th", vec!["Party", "Party v2"]), ("Holiday", vec!["Cut 1"])];
        Self {
            now: 1_000 * SECOND,
            gate: ResolveGate::default(),
            bridge: Bridge::default(),
            resolve: Resolve {
                opened: None,
                answers_from: 0,
                hangs_from: u64::MAX,
                projects: projects.into(),
                project: "Untitled Project".to_owned(),
                timeline: None,
            },
            runs: false,
            works_on: None,
            hellos: BTreeMap::new(),
            ended: BTreeMap::new(),
            said: Vec::new(),
            written: Vec::new(),
        }
    }

    /// Makes one request, which has to pass the gate first.
    fn ask<M: Method>(&mut self, request: &M) -> Result<Result<M::Reply, Failure>, Step> {
        let mut call = Call::default();
        loop {
            let process = match self.resolve.opened {
                Some(at) => Process::Running { pid: 7, age_ns: Some(self.now - at) },
                None => Process::Closed,
            };
            match self.gate.step(&mut call, process, MonoTime(self.now)) {
                Step::Send => break,
                Step::Hello(asked) => {
                    let id = self.bridge.send(&methods::Hello, self.after(HELLO_NS)).unwrap();
                    self.hellos.insert(id, asked);
                }
                Step::ReadSettings => self.gate.on_settings(Scripting::Local),
                Step::Say(line) => self.said.push(line),
                Step::Wait => self.wait(),
                end @ (Step::NotRunning | Step::Silent(_)) => return Err(end),
            }
        }
        let id = self.bridge.send(request, self.after(PATIENCE)).unwrap();
        loop {
            self.wait();
            if let Some(answer) = self.ended.remove(&id) {
                let read = request.read(answer.outcome);
                if read.as_ref().is_err_and(Failure::is_silence) {
                    self.gate.on_lost_call();
                }
                return Ok(read);
            }
        }
    }

    fn after(&self, ns: u64) -> MonoTime {
        MonoTime(self.now + ns)
    }

    /// Lets a moment pass, in which the bridge does its work.
    fn wait(&mut self) {
        self.now += TICK;
        if !self.runs {
            self.runs = true;
            let answer = self.bridge.started(MonoTime(self.now));
            self.end(answer);
            self.bridge.on_line(b"{\"ready\":1}\n").unwrap();
        }
        if let Some((line, _)) = self.works_on.take_if(|(_, done)| *done <= self.now) {
            let mut parts = line.trim_end().split('\t');
            let id: u64 = parts.next().unwrap().parse().unwrap();
            let (method, arg) = (parts.next().unwrap(), parts.next().unwrap_or_default());
            let answer = if self.now < self.resolve.answers_from {
                Err("no_resolve")
            } else {
                self.resolve.answer(method, arg)
            };
            let line = match answer {
                Ok(result) => json!({ "id": id, "result": result }),
                Err(code) => json!({ "id": id, "error": { "code": code, "message": "" } }),
            };
            let answer = self.bridge.on_line(line.to_string().as_bytes()).unwrap();
            self.end(answer);
        }
        loop {
            match self.bridge.step(MonoTime(self.now)) {
                BridgeStep::Write(line) => {
                    let takes = if self.now >= self.resolve.hangs_from {
                        u64::MAX
                    } else if self.now < self.resolve.answers_from {
                        self.now + 4 * SECOND
                    } else {
                        self.now
                    };
                    self.written.push(line.trim_end().to_owned());
                    self.works_on = Some((line, takes));
                }
                BridgeStep::Ended(answer) => self.end(Some(answer)),
                BridgeStep::Stop => {
                    (self.runs, self.works_on) = (false, None);
                    let answer = self.bridge.stopped();
                    self.end(answer);
                }
                BridgeStep::Wait(_) => return,
            }
        }
    }

    fn end(&mut self, answer: Option<Answer>) {
        let Some(answer) = answer else { return };
        if let Some(asked) = self.hellos.get(&answer.id) {
            self.gate.on_hello(*asked, Hello::from(methods::Hello.read(answer.outcome)));
        } else if !answer.late {
            self.ended.insert(answer.id, answer);
        }
    }

    /// The projects and timelines that Resolve shows.
    fn view(&mut self) -> ProjectView {
        let projects = self.ask(&ProjectsRecent).unwrap().unwrap();
        let timelines = self.ask(&Timelines).unwrap();
        ProjectView::read(projects, timelines).unwrap()
    }

    /// The methods that were written so far, without the `hello`s.
    fn asked(&self) -> Vec<&str> {
        self.written
            .iter()
            .filter_map(|line| line.split_once('\t'))
            .map(|(_, rest)| rest)
            .filter(|rest| *rest != "hello")
            .collect()
    }
}

/// WP6 acceptance 2, but for its 50 ms, which are the process check's.
#[test]
fn a_request_waits_for_a_new_resolve_and_asks_which_project() {
    let mut sidecar = Sidecar::new();
    assert_eq!(sidecar.ask(&Timelines), Err(Step::NotRunning));
    assert_eq!(sidecar.now, 1_000 * SECOND, "no time passed");
    assert!(sidecar.written.is_empty(), "the bridge was not asked");

    sidecar.resolve.opened = Some(sidecar.now);
    sidecar.resolve.answers_from = sidecar.now + 40 * SECOND;
    let mut search = TimelineSearch::default();
    let view = sidecar.view();
    assert_eq!(sidecar.said, [STARTING]);
    assert!(sidecar.now < 1_050 * SECOND, "it goes on once Resolve answers");
    let NextStep::AskProject { offers, question } = search.next_step(&view) else {
        panic!("{view:?}")
    };
    assert_eq!(question, "Which project, Anna's 30th or Holiday?");

    let chosen = LoadProject { name: offers[0].name.clone() };
    sidecar.ask(&chosen).unwrap().unwrap();
    let NextStep::AskTimeline { offers, question } = search.next_step(&sidecar.view()) else {
        panic!("{view:?}")
    };
    assert_eq!(question, "Which timeline, Party or Party v2?");
    sidecar.ask(&SetTimeline { name: offers[1].name.clone() }).unwrap().unwrap();
    assert_eq!(search.next_step(&sidecar.view()), NextStep::GoOn);

    let view = ["projects_recent", "timelines"];
    let chosen = [["load_project\tAnna's 30th"], ["set_timeline\tParty v2"]];
    let all = [&view[..], &chosen[0], &view, &chosen[1], &view].concat();
    assert_eq!(sidecar.asked(), all, "each was sent once");
}

#[test]
fn a_resolve_that_hangs_costs_each_call_its_own_time_only() {
    let mut sidecar = Sidecar::new();
    sidecar.resolve.opened = Some(0);
    sidecar.view();
    sidecar.resolve.hangs_from = sidecar.now;
    let started = sidecar.now;
    let load = LoadProject { name: "Holiday".to_owned() };
    assert_eq!(sidecar.ask(&load), Ok(Err(Failure::TimedOut)), "it may still open it");
    assert_eq!((sidecar.now - started) / SECOND, 60);

    // The bridge is stopped meanwhile, and the next one is not answered either.
    let started = sidecar.now;
    assert_eq!(sidecar.ask(&Timelines), Err(Step::Silent(Silence::Stopped)));
    assert_eq!((sidecar.now - started) / SECOND, 60);

    sidecar.resolve.hangs_from = u64::MAX;
    let view = sidecar.view();
    assert_eq!(view.project.as_deref(), Some("Untitled Project"));
    let loads = sidecar.asked().iter().filter(|line| line.starts_with("load_project")).count();
    assert_eq!(loads, 1, "what may have been done is not asked for again");
}
