//! Renders that the user and Eileen start, stop, clear and render again, in versions of Resolve
//! that show more of it or less, while the bridge comes and goes, all in a random order.

use std::collections::{BTreeMap, VecDeque};

use eileen_contracts::connectors::AppEvent;
use eileen_contracts::ids::MonoTime;
use proptest::prelude::*;

use super::{NOTHING, S, at_work, refused, render};
use crate::render::{MAX_TRACKED, QUIET_NS, RUNNING_POLL_NS, RenderQuery, RenderWatch};
use crate::resolve::bridge::methods::render::{Render, Rendering};
use crate::resolve::bridge::{Code, Failure};

/// Half a second, in which time passes here.
const TICK_NS: u64 = S / 2;
/// How many ticks without a sign of life end a render.
const QUIET: u64 = QUIET_NS / TICK_NS;

/// What can happen, with the ticks that it takes.
#[derive(Debug, Clone)]
enum Event {
    Pass(u32),
    /// The user queues a render, and perhaps has the queue rendered.
    Queue(u32, bool),
    /// Eileen starts one.
    Start(u32),
    /// The user stops the queue.
    Stop,
    /// The job that Resolve is at fails, with words for it or without, and Resolve goes on with
    /// the next one.
    Fail(bool),
    /// The user has a job rendered again. The number picks one of the list.
    Again(usize),
    /// The user clears the list, but for the job that Resolve is at.
    Clear,
    /// No project is open.
    NoProject(u32),
    /// Resolve does not answer, or the bridge is down.
    Silence(u32, bool),
    /// The computer sleeps for so many minutes, and the clock runs on.
    Sleep(u64),
    /// Resolve says from now on that it renders, whether it does or not.
    Hang,
    /// Resolve is closed, and after a while opened again.
    Close(u32),
    Mention,
}

fn events() -> impl Strategy<Value = Vec<Event>> {
    let event = prop_oneof![
        6 => (1..30_u32).prop_map(Event::Pass),
        4 => (1..60_u32, any::<bool>()).prop_map(|(ticks, go)| Event::Queue(ticks, go)),
        3 => (1..60_u32).prop_map(Event::Start),
        2 => Just(Event::Stop),
        1 => any::<bool>().prop_map(Event::Fail),
        2 => (0..60_usize).prop_map(Event::Again),
        1 => Just(Event::Clear),
        1 => (1..20_u32).prop_map(Event::NoProject),
        2 => (1..30_u32, any::<bool>()).prop_map(|(ticks, down)| Event::Silence(ticks, down)),
        1 => (1_150..1_300_u32, any::<bool>())
            .prop_map(|(ticks, down)| Event::Silence(ticks, down)),
        1 => (1..600_u64).prop_map(Event::Sleep),
        1 => Just(Event::Hang),
        1 => (1..20_u32).prop_map(Event::Close),
        1 => Just(Event::Mention),
    ];
    prop::collection::vec(event, 0..60)
}

/// What a version of Resolve shows, and how fast it goes on.
#[derive(Debug, Clone)]
struct Version {
    /// The time that a job has left, and the time that it took.
    times: bool,
    /// The time taken of a round that was stopped, and of the round before.
    old_times: bool,
    /// How long it is at 100 percent before it is done, and how long it then renders nothing.
    closing: u32,
    pause: u32,
    /// How long it takes to answer.
    slow: u32,
}

fn versions() -> impl Strategy<Value = Version> {
    let times = prop_oneof![Just((false, false)), Just((true, false)), Just((true, true))];
    let closing = prop_oneof![15 => 0..7_u32, 1 => Just(1_300_u32)];
    (times, closing, 0..5_u32, 0..4_u32).prop_map(|((times, old_times), closing, pause, slow)| {
        Version { times, old_times, closing, pause, slow }
    })
}

/// A job in Resolve's list, with how far its last round got.
#[derive(Debug, Default)]
struct Job {
    ticks: u32,
    rendered: u32,
    done: bool,
    failed: bool,
    took: bool,
}

impl Job {
    fn pct(&self) -> f64 {
        f64::from(self.rendered.min(self.ticks)) * 100.0 / f64::from(self.ticks)
    }
}

/// Resolve as it is, whatever it shows of that.
struct Resolve {
    version: Version,
    jobs: BTreeMap<String, Job>,
    queue: VecDeque<String>,
    at: Option<String>,
    pause: u32,
    hangs: bool,
}

impl Resolve {
    fn new(version: Version) -> Self {
        let (jobs, queue) = (BTreeMap::new(), VecDeque::new());
        Self { version, jobs, queue, at: None, pause: 0, hangs: false }
    }

    fn add(&mut self, id: &str, ticks: u32) {
        self.jobs.insert(id.to_owned(), Job { ticks, ..Job::default() });
    }

    fn tick(&mut self) {
        if let Some(job) = self.at.as_ref().and_then(|id| self.jobs.get_mut(id)) {
            job.rendered += 1;
            if job.rendered >= job.ticks + self.version.closing {
                job.done = true;
                self.leave(self.version.times);
            }
        } else if self.pause > 0 {
            self.pause -= 1;
        } else if let Some(id) = self.queue.pop_front() {
            self.begin(id);
        }
    }

    fn begin(&mut self, id: String) {
        let job = self.jobs.get_mut(&id).unwrap();
        let took = job.took && self.version.old_times;
        *job = Job { ticks: job.ticks, took, ..Job::default() };
        self.at = Some(id);
    }

    /// It is no longer at the job that it was at.
    fn leave(&mut self, took: bool) -> Option<String> {
        let id = self.at.take()?;
        self.jobs.get_mut(&id).unwrap().took |= took;
        self.pause = self.version.pause;
        Some(id)
    }

    /// The time left does not show at once, and not while the file is closed.
    fn shows(&self) -> Rendering {
        let Some(id) = &self.at else {
            return if self.hangs { at_work(None) } else { NOTHING };
        };
        let job = &self.jobs[id];
        let timed = self.version.times && (2..job.ticks).contains(&job.rendered);
        at_work(timed.then_some(id))
    }

    fn status(&self, id: &str, at: Rendering) -> Result<Render, Failure> {
        let job = self.jobs.get(id).ok_or_else(|| refused(Code::NoJob))?;
        let error = job.failed.then(|| "Disco pieno".to_owned());
        let took_ms = job.took.then_some(500.0);
        let pct = (job.rendered > 0).then_some(job.pct());
        Ok(Render { pct, error, took_ms, ..render(id, 0.0, at) })
    }

    /// Whether Resolve seems to close the file of a job, in an answer about it.
    fn seems_to_close(render: &Render, shows_times: bool) -> bool {
        let full = render.pct == Some(100.0) && render.took_ms.is_none();
        full && shows_times && render.error.is_none() && render.at == at_work(None)
    }

    /// Whether Resolve has begun a job at this tick.
    fn begins(&self, id: &str) -> bool {
        self.at.as_deref() == Some(id) && self.jobs[id].rendered == 0
    }

    /// Whether a job has ended without being done.
    fn broke(&self, id: &str) -> bool {
        self.at.as_deref() != Some(id) && self.jobs.get(id).is_none_or(|job| !job.done)
    }
}

/// What is true of a render that the watch follows.
#[derive(Default)]
struct Story {
    /// The percent that was announced last.
    pct: u8,
    /// Whether it was stopped or failed since an answer showed that Resolve is at it.
    broken: bool,
    /// How many answers in a row came at the moment when Resolve began it again, which looks like
    /// a stop.
    begins: u32,
    /// How many ticks ago an answer showed a sign of life.
    quiet: u64,
}

struct World {
    watch: RenderWatch,
    resolve: Resolve,
    /// How many jobs there may have been, so that none has the name of another.
    made: u32,
    now: u64,
    /// What Resolve was at a tick ago, which is what an answer says that it is at.
    before: Rendering,
    no_project: u32,
    /// For how long Resolve is silent, and whether the bridge is down.
    silent: u32,
    down: bool,
    /// The question on its way, and how long its answer still takes.
    asked: Option<(RenderQuery, u32)>,
    /// The renders whose end is due.
    followed: BTreeMap<String, Story>,
    /// The job that Resolve shows, and for how long it did so in its answers.
    shown: (Option<String>, u32),
    /// Whether an answer has shown a time since Resolve was opened.
    timed: bool,
}

impl World {
    fn new(version: Version) -> Self {
        let mut watch = RenderWatch::new();
        watch.bridge_up(MonoTime(0));
        Self {
            watch,
            resolve: Resolve::new(version),
            made: 0,
            now: 0,
            before: NOTHING,
            no_project: 0,
            silent: 0,
            down: false,
            asked: None,
            followed: BTreeMap::new(),
            shown: (None, 0),
            timed: false,
        }
    }

    fn happen(&mut self, event: &Event) {
        self.made += 1;
        let id = format!("r{}", self.made);
        match *event {
            Event::Pass(ticks) => (0..ticks).for_each(|_| self.tick()),
            Event::Queue(ticks, go) => {
                self.resolve.add(&id, ticks);
                if go {
                    self.resolve.queue.push_back(id);
                }
            }
            Event::Start(ticks) if self.answers() && self.no_project == 0 => {
                // Resolve is asked for it only while it renders nothing.
                if self.resolve.at.is_none() && self.resolve.queue.is_empty() {
                    self.resolve.add(&id, ticks);
                    self.resolve.begin(id.clone());
                    let dropped = self.watch.started_by_eileen(MonoTime(self.now), &id);
                    assert_eq!(dropped.is_some(), self.followed.len() == MAX_TRACKED);
                    self.take(dropped, true);
                    self.follow(id);
                }
            }
            Event::Stop => {
                self.resolve.queue.clear();
                self.breaks();
            }
            Event::Fail(said) => {
                if let Some(id) = self.breaks() {
                    self.resolve.jobs.get_mut(&id).unwrap().failed = said;
                }
            }
            Event::Again(which) if !self.resolve.jobs.is_empty() => {
                let ids: Vec<_> = self.resolve.jobs.keys().cloned().collect();
                let id = ids[which % ids.len()].clone();
                if self.resolve.at.as_ref() != Some(&id) && !self.resolve.queue.contains(&id) {
                    self.resolve.queue.push_back(id);
                }
            }
            Event::Clear => {
                let at = self.resolve.at.clone();
                self.resolve.jobs.retain(|id, _| Some(id) == at.as_ref());
                self.resolve.queue.clear();
            }
            Event::NoProject(ticks) => {
                self.happen(&Event::Stop);
                self.no_project = ticks;
            }
            Event::Silence(ticks, down) => {
                (self.silent, self.down) = (ticks, self.down || down);
                if self.down {
                    self.watch.bridge_down();
                }
                (0..ticks).for_each(|_| self.tick());
            }
            Event::Sleep(minutes) => {
                self.before = self.resolve.shows();
                self.now += minutes * 60 * S;
                self.followed.values_mut().for_each(|story| story.quiet += 60 * S / TICK_NS);
                if let Some((query, _)) = self.asked.take() {
                    self.tell(&query, Err(Failure::TimedOut));
                    self.shown.1 = 0;
                }
            }
            Event::Hang => self.resolve.hangs = true,
            Event::Close(ticks) => {
                self.happen(&Event::Stop);
                let events = self.watch.resolve_closed();
                assert_eq!(events.len(), self.followed.len());
                self.take(events, true);
                self.read_the_last_line();
                (self.before, self.no_project) = (NOTHING, 0);
                (self.resolve.hangs, self.timed) = (false, false);
                self.happen(&Event::Silence(ticks, true));
            }
            Event::Mention => self.watch.mentioned(MonoTime(self.now)),
            Event::Start(_) | Event::Again(_) => {}
        }
        self.look();
    }

    const fn answers(&self) -> bool {
        self.silent == 0
    }

    /// The round of the job that Resolve is at ends early.
    fn breaks(&mut self) -> Option<String> {
        let id = self.resolve.leave(self.resolve.version.old_times)?;
        if let Some(story) = self.followed.get_mut(&id) {
            story.broken = true;
        }
        Some(id)
    }

    /// An answer that the bridge still gave can be read after Resolve has closed.
    fn read_the_last_line(&mut self) {
        let now = MonoTime(self.now);
        let said = match self.asked.take() {
            Some((RenderQuery::IsRendering, _)) => {
                self.watch.on_is_rendering(now, Ok(&self.before)).into_iter().collect()
            }
            Some((RenderQuery::Status { render_job }, _)) => {
                let answer = self.resolve.status(&render_job, self.before.clone());
                self.watch.on_status(now, &render_job, answer.as_ref())
            }
            None => Vec::new(),
        };
        assert_eq!(said, [], "Resolve has closed");
    }

    fn tick(&mut self) {
        self.before = self.resolve.shows();
        self.now += TICK_NS;
        self.resolve.tick();
        self.no_project = self.no_project.saturating_sub(1);
        if self.silent > 0 {
            self.silent -= 1;
            if self.silent == 0 && std::mem::take(&mut self.down) {
                self.watch.bridge_up(MonoTime(self.now));
            }
        }
        self.followed.values_mut().for_each(|story| story.quiet += 1);
        self.look();
        self.assert_found();
    }

    /// Asks what the watch wants to know, and answers when it is time.
    fn look(&mut self) {
        let now = MonoTime(self.now);
        if self.asked.is_none() {
            self.asked = self.watch.ask(now).map(|query| (query, self.resolve.version.slow));
        }
        assert_eq!(self.watch.ask(now), None, "one question at a time");
        match self.asked.take() {
            Some((query, 0)) => {
                let answer = if !self.answers() {
                    Err(if self.down { Failure::BridgeStopped } else { Failure::TimedOut })
                } else if self.no_project > 0 {
                    Err(refused(Code::NoProject))
                } else {
                    Ok(self.before.clone())
                };
                self.tell(&query, answer);
            }
            Some((query, ticks)) => self.asked = Some((query, ticks - 1)),
            None => {}
        }
    }

    /// Answers a question with what Resolve is at, or with why nobody knows.
    fn tell(&mut self, query: &RenderQuery, answer: Result<Rendering, Failure>) {
        let now = MonoTime(self.now);
        match query {
            RenderQuery::IsRendering => {
                self.timed |= answer.as_ref().is_ok_and(|at| at.render_job.is_some());
                let found = self.watch.on_is_rendering(now, answer.as_ref());
                self.take(found, false);
            }
            RenderQuery::Status { render_job } => {
                let answer = answer.and_then(|at| self.resolve.status(render_job, at));
                self.timed |= answer
                    .as_ref()
                    .is_ok_and(|render| render.took_ms.is_some() || render.at.render_job.is_some());
                let goes_on = answer
                    .as_ref()
                    .is_ok_and(|render| render.at.render_job.as_ref() == Some(render_job));
                if let (Ok(render), Some(story)) = (&answer, self.followed.get_mut(render_job)) {
                    let closes = Resolve::seems_to_close(render, self.timed);
                    if goes_on || closes {
                        story.broken = self.resolve.broke(render_job);
                    }
                    if goes_on || closes || render.percent() != story.pct {
                        story.quiet = 0;
                    }
                    let begins = self.resolve.begins(render_job) && !render.at.rendering;
                    story.begins = if begins { story.begins + 1 } else { 0 };
                }
                let events = self.watch.on_status(now, render_job, answer.as_ref());
                self.take(events, false);
                match (answer, self.followed.get(render_job)) {
                    (Ok(render), Some(story)) => {
                        assert_eq!(story.pct, render.percent(), "this was not said");
                        // Whether the answer shows it when the render is done.
                        let shows =
                            !goes_on && (self.resolve.version.times || !render.at.rendering);
                        assert!(!(shows && self.resolve.jobs[render_job].done), "it is done");
                    }
                    // That a job has gone does not say what Resolve is at.
                    (Err(_), _) => self.shown.1 = 0,
                    (Ok(_), None) => {}
                }
            }
        }
        let next = self.watch.due().unwrap_or(now);
        assert!(!self.watch.bridge_up || next.0 >= now.0 + RUNNING_POLL_NS, "no pause");
    }

    fn follow(&mut self, id: String) {
        // It may have ended since Resolve was said to be at it.
        let story = Story { broken: self.resolve.broke(&id), ..Story::default() };
        assert!(self.followed.insert(id, story).is_none(), "it is followed already");
        assert!(self.followed.len() <= MAX_TRACKED);
    }

    /// Checks what the watch says against what is true. It may be `forced` to end a render.
    fn take(&mut self, events: impl IntoIterator<Item = AppEvent>, forced: bool) {
        for event in events {
            match event {
                AppEvent::RenderStarted { render_job } => {
                    assert_eq!(self.before.render_job.as_ref(), Some(&render_job));
                    self.follow(render_job);
                }
                AppEvent::RenderProgress { render_job, pct } => {
                    let story = self.followed.get_mut(&render_job).unwrap();
                    assert_ne!(story.pct, pct, "it was said before");
                    assert_eq!(f64::from(pct), self.resolve.jobs[&render_job].pct().floor());
                    story.pct = pct;
                }
                AppEvent::RenderDone { render_job, ok } => {
                    let story = self.followed.remove(&render_job).unwrap();
                    let job = self.resolve.jobs.get(&render_job);
                    let is_so = if ok {
                        // At 100 percent, two others look like it: one that shows the time of a
                        // round before, and one that was stopped while its file was being closed,
                        // as long as Resolve has shown no time.
                        let left = self.resolve.at.as_ref() != Some(&render_job);
                        let looks_so = |job: &Job| job.took || (left && !self.timed);
                        job.is_some_and(|job| job.done || (job.pct() >= 100.0 && looks_so(job)))
                    } else {
                        let shown = !forced && self.no_project == 0 && story.quiet < QUIET;
                        let twice = story.begins > 1;
                        !shown || twice || job.is_none_or(|job| story.broken && !job.done)
                    };
                    assert!(is_so, "{render_job} did not end like that: {ok}");
                }
                AppEvent::VersionChanged { .. } | AppEvent::Other(_) => panic!("{event:?}"),
            }
        }
    }

    /// A render that Resolve shows is found within the longest pause between two answers.
    fn assert_found(&mut self) {
        let shown =
            self.before.render_job.clone().filter(|id| self.resolve.at.as_ref() == Some(id));
        let asked = self.answers() && self.no_project == 0;
        let since = if asked && shown == self.shown.0 { self.shown.1 + 1 } else { 0 };
        self.shown = (shown, since);
        if let Some(id) = &self.shown.0 {
            let known = self.followed.len() == MAX_TRACKED || self.followed.contains_key(id);
            assert!(known || since <= 10 + self.resolve.version.slow, "nobody was told of {id}");
        }
    }

    /// Lets Resolve finish, after which nothing is tracked.
    fn finish(&mut self) {
        while self.resolve.at.is_some() || !self.resolve.queue.is_empty() || self.no_project > 0 {
            self.tick();
        }
        let two_looks_at_each = 2 * MAX_TRACKED as u64 * 8 + 8;
        let quiet = if self.resolve.hangs { QUIET } else { 0 };
        (0..quiet + two_looks_at_each).for_each(|_| self.tick());
        if self.resolve.hangs {
            let still = self.resolve.shows();
            self.followed.retain(|id, _| {
                let render = self.resolve.status(id, still.clone()).unwrap();
                !Resolve::seems_to_close(&render, self.timed)
            });
        }
        assert!(self.followed.is_empty(), "no end: {:?}", self.followed.keys());
        self.watch.resolve_closed();
        assert!(self.watch.tracked.is_empty());
    }
}

proptest! {
    #[test]
    fn every_render_ends_once_and_as_it_did(version in versions(), events in events()) {
        play(version, events);
    }
}

fn play(version: Version, events: impl IntoIterator<Item = Event>) {
    let mut world = World::new(version);
    for event in events {
        world.happen(&event);
    }
    world.finish();
}

/// The answer that a job is gone does not say what Resolve is at, so it shows no time that one has
/// left. As long as none has shown, the watch cannot tell a render that was stopped at 100 percent
/// from one that is done.
#[test]
fn an_answer_that_a_job_is_gone_shows_no_time() {
    let version = Version { times: true, old_times: false, closing: 6, pause: 0, slow: 3 };
    let gone = [Event::Start(1), Event::NoProject(1), Event::Clear, Event::Pass(1)];
    let stopped = [Event::Start(11), Event::Pass(11), Event::Stop, Event::Pass(1)];
    play(version, gone.into_iter().chain([Event::Silence(5, false)]).chain(stopped));
}

/// A job that is rendered again and again can be looked at twice in a row at the very moment when
/// Resolve begins it, and that ends it.
#[test]
fn two_looks_at_the_moment_when_a_render_begins_again_end_it() {
    let version = Version { times: true, old_times: true, closing: 2, pause: 4, slow: 0 };
    let first = [Event::Start(3), Event::Stop, Event::Clear, Event::Start(1), Event::Pass(5)];
    play(version, first.into_iter().chain([Event::Again(0), Event::Pass(8), Event::Again(0)]));
}
