//! Changing a job the user names (BUILD.md section 2.5): `jobs_control` from the brain's turn in
//! flight steers, reroutes, focuses or cancels it, and a spoken "cancel" names it on the fast
//! path. Which job a request names is `lifecycle::Registry::pick`: an explicit name, slug or
//! ordinal, a kind word, a route word, then for a pronoun the job announced just before, the
//! focus job and the most recent. Several fitting jobs with none in focus mean one question,
//! and a name that fits none is said so.
//!
//! Steer is an interrupt followed by a new user turn with the words, sent to the job's bound
//! session; before the session is ready the words wait and go with the task. Each worker
//! keeps what the user told it. Reroute ends the old worker's session, starts a new job with
//! the same task, name, working folder and taint, and with what the user told the old worker,
//! on the route, model or depth asked for, then cancels the old job. Both are for a job a
//! worker runs, and a fan-out's parent passes a steer to each of its running workers. However
//! a render is cancelled, Eileen says the app is still running it.
//!
//! A cancel asked for in a turn, and the cancel that ends a rerouted job, are recorded by the
//! turn's source (`cancel_by`). A turn whose source is not the user cannot cancel or reroute,
//! and is refused before its words name a job, so it learns nothing about the user's jobs.

use eileen_contracts::bus::{CancelSource, SpeakCause};
use eileen_contracts::core_io::{Effect, ToolCallRequest, ToolResult};
use eileen_contracts::harness::WorkerCmd;
use eileen_contracts::ids::{JobId, MonoTime, TurnId, WorkerSessionId};
use eileen_contracts::jobs::{JobKind, JobSpec, TurnSource};
use eileen_contracts::tools::brain::{JobAction, JobRef, JobsControl};

use crate::job::{FULL, NewWorker, STEER_CHARS, Stage, TASK_CHARS, cut};
use crate::lifecycle::{KEPT, Pick};
use crate::router::{Ask, Routed};
use crate::speech::Owner;
use crate::tool_answer::{Did, Done, WAITS, refusal, text_result};
use crate::{Core, Cx, job_ctx};

/// What Eileen says when the words name no unfinished job.
pub(crate) const NOT_FOUND: &str = "I can't find that job.";

/// What Eileen says when she stops tracking an app's own work, which she cannot stop for it.
const APP_LEFT: &str = "I stopped tracking that; the app is still running it.";

/// Why a steer with no words was refused.
const SAY_WHAT: &str = "Say what to tell it.";

/// Why a reroute of a job no worker runs (a fan-out's parent, an app's render) was refused.
const NO_WORKER: &str = "Only a job a worker runs can move to another model.";

/// Why a reroute that asks for no route, model or depth was refused.
const SAY_WHERE: &str = "Say which model or route to move it to.";

/// Why a cancel or reroute from a turn the user did not make was refused.
const NOT_ASKED: &str = "Only something the user asked can cancel or move a job.";

/// Why `show_changes`, `keep`, `undo` and `interrupt` are refused until they are built.
const NOT_YET: &str = "I can't do that to a job yet.";

/// The most turns one worker may owe, its bound task's included: past it a steer is refused
/// with a sentence until the worker catches up.
const STEERS_OWED: u8 = 8;

/// Who a cancel asked for in a turn from `source` is recorded as (BUILD.md section 3.3.4): the
/// user's own forms of input by name, a scenario and the first run's demo, which stand in for
/// the user's input, as `Voice`, and `None` for the rest, whose cancel is refused. No arm
/// catches all, so a new source must say how its cancels are recorded.
pub(crate) const fn cancel_by(source: &TurnSource) -> Option<CancelSource> {
    match source {
        TurnSource::Voice | TurnSource::Scenario | TurnSource::FirstRun => {
            Some(CancelSource::Voice)
        }
        TurnSource::Typed => Some(CancelSource::Typed),
        TurnSource::Hud => Some(CancelSource::Hud),
        TurnSource::Hotkey => Some(CancelSource::Hotkey),
        TurnSource::Tray => Some(CancelSource::Tray),
        TurnSource::Cli => Some(CancelSource::Cli),
        TurnSource::ClaudeSession | TurnSource::JobEvent | TurnSource::Connector(_) => None,
    }
}

/// `old` and then `new` on a line of its own, keeping the newest `STEER_CHARS` characters.
fn added(old: &str, new: &str) -> String {
    let joined = if old.is_empty() { new.to_owned() } else { format!("{old}\n{new}") };
    let count = joined.chars().count();
    joined.chars().skip(count.saturating_sub(STEER_CHARS)).collect()
}

/// Names as said aloud: "a", "a and b", "a, b and c".
pub(crate) fn spoken_list(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

impl Core {
    /// `jobs_control`: what the brain asks to do to a job the user named, or an error result
    /// with a sentence the brain can say. A cancel or reroute is recorded as the cancel source
    /// of the brain's turn in flight, and refused before the job is picked when it has none.
    pub(crate) fn control(
        &mut self,
        cx: &mut Cx<'_>,
        request: &ToolCallRequest,
    ) -> Result<Done, ToolResult> {
        let turn = self.acting_turn(request, "Only something the user asked can change a job.")?;
        let args: JobsControl = serde_json::from_value(request.args.get().clone())
            .map_err(|_| refusal("That job request was not valid."))?;
        let by = self.brain.live_cancel_by();
        if by.is_none() && matches!(args.action, JobAction::Cancel | JobAction::Reroute { .. }) {
            return Err(refusal(NOT_ASKED));
        }
        let id = match self.jobs.registry.pick(Some(&args.job), self.brain.live_announced()) {
            Pick::One(id) => id,
            Pick::Ask(ids) => return Err(text_result(self.which_one(&ids), true, None)),
            Pick::Nothing => return Err(refusal(NOT_FOUND)),
        };
        let name = self.jobs.registry.get(id).map(|job| job.name.clone()).unwrap_or_default();
        match args.action {
            JobAction::Cancel => {
                let by = by.ok_or_else(|| refusal(NOT_ASKED))?;
                self.brain_acts(cx);
                let said = self.cancel_named(cx, id, by);
                let said = said.map_or_else(|| format!("Cancelled {name}."), str::to_owned);
                Ok(Done::changed(said))
            }
            JobAction::Focus => {
                self.brain_acts(cx);
                self.focus(cx, id);
                Ok(Done::changed(format!("Following {name} now.")))
            }
            JobAction::Steer { text } => self.steer(cx, id, &text),
            JobAction::Reroute { route, model, depth } => {
                let by = by.ok_or_else(|| refusal(NOT_ASKED))?;
                self.reroute(cx, turn, by, id, Ask { route, model, depth, depth_said: true })
            }
            JobAction::Interrupt | JobAction::ShowChanges | JobAction::Keep | JobAction::Undo => {
                Err(refusal(NOT_YET))
            }
        }
    }

    /// Cancels the job `id` by `by`. For an app's own work, which Eileen only tracked, what
    /// she says about it: that the app is still running it.
    fn cancel_named(
        &mut self,
        cx: &mut Cx<'_>,
        id: JobId,
        by: CancelSource,
    ) -> Option<&'static str> {
        let app = self.jobs.registry.get(id).is_some_and(|job| job.spec.kind == JobKind::AppTask);
        self.cancel(cx, id, by);
        app.then_some(APP_LEFT)
    }

    /// Steers the job `id`, or each running worker of a fan-out: an interrupt and the words as
    /// a new user turn for a bound session (the interrupt waits for the session's first init,
    /// before which the driver cannot send one), the words kept for the bind otherwise, and the
    /// words recorded on each worker told. A worker that already owes `STEERS_OWED` turns is
    /// told nothing: the brain hears why when no worker was told, and which workers are still
    /// catching up when only some were. The job takes the focus.
    fn steer(&mut self, cx: &mut Cx<'_>, id: JobId, text: &str) -> Result<Done, ToolResult> {
        let text = cut(text.trim(), TASK_CHARS);
        if text.is_empty() {
            return Err(refusal(SAY_WHAT));
        }
        let workers: Vec<JobId> = if self.jobs.live.contains_key(&id) {
            vec![id]
        } else {
            let children = self.jobs.all().iter().filter(|job| job.spec.parent == Some(id));
            children.map(|job| job.id).filter(|child| self.jobs.live.contains_key(child)).collect()
        };
        let name = self.jobs.registry.get(id).map(|job| job.name.clone()).unwrap_or_default();
        if workers.is_empty() {
            return Err(text_result(format!("{name} has no worker I can tell."), true, None));
        }
        let mut sent: Vec<(JobId, WorkerSessionId, bool)> = Vec::new();
        let mut told_any = false;
        let mut behind: Vec<JobId> = Vec::new();
        let mut waiting: Vec<JobId> = Vec::new();
        for &worker in &workers {
            let Some(live) = self.jobs.live.get_mut(&worker) else { continue };
            let told_now = live.stage >= Stage::Bound && !live.held;
            if told_now && live.owed >= STEERS_OWED {
                behind.push(worker);
                continue;
            }
            if told_now {
                live.owed = live.owed.saturating_add(1);
                sent.push((worker, live.session, live.stage == Stage::Checked));
            } else {
                live.steer = Some(added(live.steer.as_deref().unwrap_or_default(), &text));
                if live.held {
                    waiting.push(worker);
                }
            }
            live.told = added(&live.told, &text);
            told_any = true;
        }
        if !told_any {
            let sentence = format!("{name} is still catching up; tell it again in a moment.");
            return Err(text_result(sentence, true, None));
        }
        self.brain_acts(cx);
        for (worker, session, checked) in sent {
            if checked {
                cx.push(job_ctx(worker), Effect::Worker(session, WorkerCmd::Interrupt));
            }
            let prompt = WorkerCmd::Prompt { text: text.clone() };
            cx.push(job_ctx(worker), Effect::Worker(session, prompt));
        }
        self.focus(cx, id);
        let said = if waiting.len() == workers.len() {
            format!("Told {name}, which waits.")
        } else {
            let waiting = self.clause(&waiting, "waits", "wait");
            let behind = self.clause(&behind, "is still catching up", "are still catching up");
            format!("Told {name}{waiting}{behind}.")
        };
        if waiting.is_empty() {
            return Ok(Done::changed(said));
        }
        for worker in waiting {
            self.ask_again(cx, worker);
        }
        let result = text_result(format!("{said} {WAITS}"), false, None);
        Ok(Done { result, did: Some(Did::Changed(said)) })
    }

    /// What `jobs` do, after a sentence that is about more than them; nothing when there are none.
    fn clause(&self, jobs: &[JobId], one: &str, many: &str) -> String {
        let jobs = jobs.iter().filter_map(|id| self.jobs.registry.get(*id));
        let names: Vec<String> = jobs.map(|job| job.name.clone()).collect();
        match names.as_slice() {
            [] => String::new(),
            [name] => format!("; {name} {one}"),
            names => format!("; {} {many}", spoken_list(names)),
        }
    }

    /// Reroutes the job `id`: the old worker's session ends, then a new job starts with its
    /// task, name, ordinal, working folder and taint, and with what the user told the old
    /// worker, on the route, model or depth asked for and recorded with the user's words; then
    /// the old job is cancelled as `by`, the cancel source of `turn`'s source. The old session
    /// ends first, so no more than `MAX_LIVE` workers run even for a moment, and the old job
    /// ends last, so a fan-out's parent never sees all its children end in between. The new
    /// job takes the focus.
    ///
    /// FIXME(#3): the old transcript is not attached yet: sessions run with no session
    /// persistence, so there is nothing to resume, and the harness keeps no transcript to
    /// hand over. The new worker has the task, what the user told the old one, and the files
    /// the old one left in its folder.
    fn reroute(
        &mut self,
        cx: &mut Cx<'_>,
        turn: TurnId,
        by: CancelSource,
        id: JobId,
        ask: Ask,
    ) -> Result<Done, ToolResult> {
        let (Some(old), Some(live)) =
            (self.jobs.registry.get(id).cloned(), self.jobs.live.get(&id).cloned())
        else {
            return Err(refusal(NO_WORKER));
        };
        if ask.route.is_none() && ask.model.is_none() && ask.depth.is_none() {
            return Err(refusal(SAY_WHERE));
        }
        let routed = self.route_for(old.spec.kind, &ask).map_err(refusal)?;
        let naming = self.jobs.registry.successor(id, cx.at).map_err(|_| refusal(NOT_FOUND))?;
        let open = self.jobs.all().iter().filter(|job| !job.status.is_terminal()).count();
        if open >= KEPT {
            return Err(refusal(FULL));
        }
        self.brain_acts(cx);
        let Ask { route, model, .. } = ask;
        let spec =
            JobSpec { depth: routed.depth, route, model, authorized_by: turn, ..old.spec.clone() };
        let reason = format!("rerouted from {}: {}", old.slug, routed.reason);
        let routed = Routed { reason, ..routed };
        self.jobs.live.remove(&id);
        if live.stage > Stage::Unstarted {
            cx.push(job_ctx(id), Effect::Worker(live.session, WorkerCmd::Cancel));
        }
        let told = (!live.told.is_empty()).then_some(live.told);
        let worker = NewWorker {
            spec,
            naming,
            folder: Some(live.folder),
            focus: true,
            told,
            taint: old.taint.clone(),
        };
        let started = self.start_worker(cx, worker, &routed);
        self.cancel(cx, id, by);
        // The room was checked above and the old session freed a worker's place, so the new
        // job starts; were it refused, the old one has stopped, and the brain hears so.
        let job = started.ok_or_else(|| {
            text_result(format!("I couldn't move {}, so it has stopped.", old.name), true, None)
        })?;
        Ok(Done::changed(format!("Moved {} to the {} model.", job.name, job.model)))
    }

    /// A "cancel" on the fast path, with the words naming the job or none, recorded as `by`,
    /// the cancel source of `turn`'s source. Eileen says why when the words name no job, asks
    /// which when several fit, and says that an app's own work goes on when she only tracked
    /// it; a bare "cancel" with no job open says nothing.
    pub(crate) fn cancel_spoken(
        &mut self,
        cx: &mut Cx<'_>,
        turn: TurnId,
        by: CancelSource,
        target: Option<&JobRef>,
    ) {
        let line = match self.jobs.registry.pick(target, self.announced(cx.now)) {
            Pick::One(id) => self.cancel_named(cx, id, by).map(str::to_owned),
            Pick::Ask(ids) => Some(self.which_one(&ids)),
            Pick::Nothing => target.map(|_| NOT_FOUND.to_owned()),
        };
        if let Some(line) = line {
            self.say(cx, Owner::turn(turn), SpeakCause::Reply, &line);
        }
    }

    /// The job Eileen announced last, while "it" can still mean it: no reply since, and
    /// within the follow-up window of the announcement's end.
    pub(crate) fn announced(&self, now: MonoTime) -> Option<JobId> {
        let last = self.last_spoken.as_ref()?;
        let window = u64::from(self.config.config.conversation.follow_up_s);
        let fresh = now.0.saturating_sub(last.at.0) <= window.saturating_mul(1_000_000_000);
        last.job.filter(|_| fresh)
    }

    /// The one question for several fitting jobs, naming the newest three.
    fn which_one(&self, ids: &[JobId]) -> String {
        let names: Vec<&str> = ids
            .iter()
            .take(3)
            .filter_map(|id| self.jobs.registry.get(*id))
            .map(|job| job.name.as_str())
            .collect();
        match names.as_slice() {
            [one, two] if one != two => format!("Do you mean {one} or {two}?"),
            [one, two, three] => format!("Do you mean {one}, {two} or {three}?"),
            [one, ..] => format!("Which of the jobs called {one} do you mean?"),
            [] => "Which job do you mean?".to_owned(),
        }
    }
}
