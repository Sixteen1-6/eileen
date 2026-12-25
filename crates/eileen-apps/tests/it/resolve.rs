//! Requests to Resolve from start to end, as the sidecar will make them: through the gate, the
//! bridge's lines and the question which project, with a made-up Resolve behind the bridge.

use std::collections::BTreeMap;

use eileen_apps::render::{RenderQuery, RenderWatch};
use eileen_apps::resolve::bridge::methods::clip::{AddVersion, ApplyDrx, LoadVersion};
use eileen_apps::resolve::bridge::methods::render::{IsRendering, RenderStart, RenderStatus};
use eileen_apps::resolve::bridge::methods::timeline::{
    CurrentItem, GotoTc, OpenPage, TimelineInfo,
};
use eileen_apps::resolve::bridge::methods::{
    self, LoadProject, Method, ProjectsRecent, SetTimeline, Timelines,
};
use eileen_apps::resolve::bridge::{Answer, Bridge, Code, Failure, RequestId, Step as BridgeStep};
use eileen_apps::resolve::project::{NextStep, ProjectView, TimelineSearch};
use eileen_apps::resolve::settings::Scripting;
use eileen_apps::resolve::timecode::Ruler;
use eileen_apps::resolve::{
    Asked, Call, HELLO_NS, Hello, Process, ResolveGate, STARTING, Silence, Step,
};
use eileen_contracts::connectors::AppEvent;
use eileen_contracts::ids::MonoTime;
use eileen_contracts::tools::apps::ResolvePage;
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
    page: String,
    playhead: String,
    /// Its clips, by their ids.
    clips: BTreeMap<&'static str, Clip>,
    under_playhead: &'static str,
    /// The files in the folder of its render presets.
    files: Vec<String>,
    /// Its render jobs, each with its file and its percent. The first that is not done goes on
    /// with every look.
    renders: BTreeMap<&'static str, (String, u8)>,
}

/// A clip, with the label of the node of each of its colour versions.
struct Clip {
    versions: BTreeMap<String, String>,
    current: String,
}

impl Clip {
    fn new(version: &str, label: &str) -> Self {
        let versions = [(version.to_owned(), label.to_owned())].into();
        Self { versions, current: version.to_owned() }
    }

    fn answer(&mut self, request: &[&str]) -> Result<Value, &'static str> {
        let previous = self.current.clone();
        Ok(match *request {
            ["add_version", _, name] if !self.versions.contains_key(name) => {
                let before: Vec<_> = self.versions.keys().cloned().collect();
                let label = self.versions.get(&previous).cloned().unwrap_or_default();
                self.versions.insert(name.to_owned(), label);
                self.current = name.to_owned();
                json!({ "before": before, "previous": previous, "current": name })
            }
            ["load_version", _, name] if self.versions.contains_key(name) => {
                self.current = name.to_owned();
                json!({ "current": name })
            }
            ["apply_drx", _, version, _, _] if version == previous => {
                let label = version.to_owned();
                let before = self.versions.insert(previous, label).unwrap_or_default();
                json!({ "before": [before], "labels": [version], "current": version })
            }
            _ => return Err("refused"),
        })
    }
}

impl Resolve {
    fn has_playhead(&self) -> bool {
        !matches!(self.page.as_str(), "media" | "fusion")
    }

    fn renders(&self) -> Value {
        let at = self.renders.iter().find(|(_, (_, pct))| *pct < 100);
        json!({ "rendering": at.is_some(), "render_job": at.map(|(id, _)| id) })
    }

    fn render(&self, id: &str, at: &Value) -> Result<Value, &'static str> {
        let (file, pct) = self.renders.get(id).ok_or("no_job")?;
        let took_ms = (*pct == 100).then_some(1_225);
        Ok(json!({ "render_job": id, "file": file, "pct": pct, "took_ms": took_ms, "at": at }))
    }

    fn answer(&mut self, request: &[&str]) -> Result<Value, &'static str> {
        let timelines = self.projects.get(self.project.as_str()).cloned().unwrap_or_default();
        Ok(match *request {
            ["hello"] => json!({ "version": "21.0.1" }),
            ["projects_recent"] => {
                let names: Vec<_> = self.projects.keys().collect();
                json!({ "names": names, "current": self.project })
            }
            // What a Lua script without a type for lists writes for an empty one.
            ["timelines"] if timelines.is_empty() => json!({ "names": {} }),
            ["timelines"] => json!({ "names": timelines, "current": self.timeline }),
            ["load_project", name] if self.projects.contains_key(name) => {
                (self.project, self.timeline) = (name.to_owned(), None);
                json!({ "current": name })
            }
            ["set_timeline", name] if timelines.contains(&name) => {
                self.timeline = Some(name.to_owned());
                json!({ "current": name })
            }
            ["timeline_info"] => json!({
                "timeline": "Party", "start_frame": 86_400, "end_frame": 144_000,
                "start_tc": "01:00:00:00", "fps": "23.976", "drop_frame": "0", "page": self.page,
                "playhead_tc": self.has_playhead().then_some(&self.playhead),
            }),
            ["open_page", page] => {
                self.page = page.to_owned();
                json!({ "current": page })
            }
            ["goto_tc", tc] if self.has_playhead() && tc >= "01:00:00:00" => {
                self.playhead = tc.to_owned();
                json!({ "tc": tc })
            }
            ["goto_tc", _] => return Err("refused"),
            ["current_item"] => {
                let id = self.under_playhead;
                json!({ "id": id, "name": "A001.mov", "start_frame": 86_400, "end_frame": 86_640 })
            }
            ["render_start", _, name, overwrite] => {
                let file = format!("/Users/ana/Movies/{name}.mov");
                if self.files.contains(&file) && overwrite != "true" {
                    return Err("exists");
                }
                self.renders.insert("r1", (file, 0));
                self.render("r1", &self.renders())?
            }
            ["is_rendering"] => self.renders(),
            ["render_status", id] => {
                let at = self.renders();
                if let Some((_, pct)) = self.renders.values_mut().find(|(_, pct)| *pct < 100) {
                    *pct = (*pct + 40).min(100);
                }
                self.render(id, &at)?
            }
            [_, clip, ..] => self.clips.get_mut(clip).ok_or("no_item")?.answer(request)?,
            _ => return Err("unknown_method"),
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
                page: "fusion".to_owned(),
                playhead: "01:00:00:00".to_owned(),
                clips: [("c1", Clip::new("Version 1", "Skin")), ("c2", Clip::new("warm", ""))]
                    .into(),
                under_playhead: "c1",
                files: vec!["/Users/ana/Movies/party.mov".to_owned()],
                renders: BTreeMap::new(),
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
            let parts: Vec<_> = line.trim_end().split('\t').collect();
            let id: u64 = parts[0].parse().unwrap();
            let answer = if self.now < self.resolve.answers_from {
                Err("no_resolve")
            } else {
                self.resolve.answer(&parts[1..])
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

/// Story E7: "go to 15:30", with Resolve on a page that has no playhead.
#[test]
fn a_time_that_the_user_says_is_where_resolve_shows_it() {
    let mut sidecar = Sidecar::new();
    sidecar.resolve.opened = Some(0);
    let shown = sidecar.ask(&TimelineInfo).unwrap().unwrap();
    assert_eq!((shown.page, shown.playhead_tc.as_ref()), (Some(ResolvePage::Fusion), None));
    let ruler = Ruler::of(&shown).unwrap();
    let there = ruler.at(930.0).unwrap();
    assert_eq!(there.tc, "01:15:30:00");

    let goto = GotoTc { tc: there.tc.clone() };
    assert!(sidecar.ask(&goto).unwrap().is_err(), "Resolve refuses it there");
    sidecar.ask(&OpenPage { page: ResolvePage::Edit }).unwrap().unwrap();
    let landed = sidecar.ask(&goto).unwrap().unwrap();
    assert_eq!(ruler.shown(&landed.tc), Ok(there));

    // The clip that is there has its place by its frames.
    let clip = sidecar.ask(&CurrentItem).unwrap().unwrap();
    let ends = [clip.start_frame, clip.end_frame].map(|frame| ruler.frame(frame).unwrap());
    assert_eq!(ends.map(|end| end.offset_s), [0.0, 10.0]);
}

/// An undo can come long after its edit, when the user has moved on to another clip. A grade that
/// comes after the undo must not take the place of the user's own.
#[test]
fn an_edit_is_undone_on_its_own_clip_and_the_users_grade_stays() {
    let mut sidecar = Sidecar::new();
    sidecar.resolve.opened = Some(0);
    let clip = sidecar.ask(&CurrentItem).unwrap().unwrap().id;
    let version = |name: &str| AddVersion { item: clip.clone(), name: name.to_owned() };
    let grade = |version: &str| {
        let (version, file) = (version.to_owned(), "/tmp/j7/sharpen.drx".to_owned());
        ApplyDrx { item: clip.clone(), version, file, all_layers: false }
    };
    let added = sidecar.ask(&version("eileen-j7")).unwrap().unwrap();
    let graded = sidecar.ask(&grade("eileen-j7")).unwrap().unwrap();
    assert_eq!((graded.before, graded.labels), (vec!["Skin".into()], vec!["eileen-j7".into()]));

    sidecar.resolve.under_playhead = "c2";
    let undo = LoadVersion { item: clip.clone(), name: added.previous };
    sidecar.ask(&undo).unwrap().unwrap();
    let late = sidecar.ask(&grade("eileen-j7")).unwrap();
    let refused = Failure::Refused { code: Code::Refused, message: String::new() };
    assert_eq!(late, Err(refused), "another version is current");
    sidecar.ask(&version("eileen-j8")).unwrap().unwrap();
    sidecar.ask(&grade("eileen-j8")).unwrap().unwrap();

    let clips = &sidecar.resolve.clips;
    let labels: Vec<_> =
        clips["c1"].versions.iter().map(|(name, label)| (&**name, &**label)).collect();
    let own = [("eileen-j7", "eileen-j7"), ("eileen-j8", "eileen-j8")];
    assert_eq!(labels, [("Version 1", "Skin"), own[0], own[1]]);
    assert_eq!((&*clips["c1"].current, &*clips["c2"].current), ("eileen-j8", "warm"));
}

/// Follows the renders of a sidecar until there is an end.
fn follow(sidecar: &mut Sidecar, watch: &mut RenderWatch) -> Vec<AppEvent> {
    let mut events = Vec::new();
    while !matches!(events.last(), Some(AppEvent::RenderDone { .. })) {
        match watch.ask(MonoTime(sidecar.now)) {
            Some(RenderQuery::Status { render_job }) => {
                let look = RenderStatus { render_job: render_job.clone() };
                let render = sidecar.ask(&look).unwrap();
                let now = MonoTime(sidecar.now);
                events.extend(watch.on_status(now, &render_job, render.as_ref()));
            }
            Some(RenderQuery::IsRendering) => {
                let at = sidecar.ask(&IsRendering).unwrap();
                events.extend(watch.on_is_rendering(MonoTime(sidecar.now), at.as_ref()));
            }
            None => sidecar.wait(),
        }
    }
    events
}

/// One render is asked for, and then the user starts one in Resolve's own window.
#[test]
fn each_render_is_followed_to_its_end() {
    let mut sidecar = Sidecar::new();
    sidecar.resolve.opened = Some(0);
    let start = |overwrite| {
        let (preset, file_name) = ("YouTube".to_owned(), "party".to_owned());
        RenderStart { preset, file_name, overwrite }
    };
    let exists = Failure::Refused { code: Code::Exists, message: String::new() };
    assert!(!exists.may_have_run(), "so it can be asked for again");
    assert_eq!(sidecar.ask(&start(false)), Ok(Err(exists)));
    let render = sidecar.ask(&start(true)).unwrap().unwrap();
    let mut watch = RenderWatch::new();
    watch.bridge_up(MonoTime(sidecar.now));
    assert_eq!(watch.started_by_eileen(MonoTime(sidecar.now), &render.job), None);

    let progress = |job: &str, pct| AppEvent::RenderProgress { render_job: job.to_owned(), pct };
    let goes_on = |job| [40, 80, 100].map(|pct| progress(job, pct));
    let done = |job: &str| [AppEvent::RenderDone { render_job: job.to_owned(), ok: true }];
    assert_eq!(follow(&mut sidecar, &mut watch), [&goes_on("r1")[..], &done("r1")].concat());

    sidecar.resolve.renders.insert("r2", ("/Users/ana/Movies/other.mov".to_owned(), 0));
    let found = [AppEvent::RenderStarted { render_job: "r2".to_owned() }];
    let all = [&found[..], &goes_on("r2"), &done("r2")].concat();
    assert_eq!(follow(&mut sidecar, &mut watch), all);
    let looks = |line: &&str| !line.starts_with("render_start\t");
    let looks: Vec<_> = sidecar.asked().into_iter().filter(looks).collect();
    let of = |job| [job; 4];
    let all = [&of("render_status\tr1")[..], &["is_rendering"], &of("render_status\tr2")];
    assert_eq!(looks, all.concat(), "no look was made in vain");
}
