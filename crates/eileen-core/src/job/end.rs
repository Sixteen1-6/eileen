//! How a job ends (BUILD.md section 2.5): once, with its event, its row, the end of its session and
//! the line that tells of it. A fan-out's children are counted here until the last one ends the
//! whole.

use eileen_contracts::bus::{BusEvent, CancelSource, SpeakCause};
use eileen_contracts::core_io::{Effect, Record};
use eileen_contracts::harness::WorkerCmd;
use eileen_contracts::ids::{JobId, Untrusted};
use eileen_contracts::jobs::{Job, JobKind};

use super::{FANOUT_MAX, Stage};
use crate::announce::{self, Announcement, Outcome};
use crate::clauses::says_something;
use crate::control::spoken_list;
use crate::lifecycle::Step;
use crate::speech::Owner;
use crate::unserved::{Cause, by_cause};
use crate::{Core, Cx, job_ctx};

/// How a fan-out's children have ended so far, kept beside the registry, so a finished child
/// dropped to make room still counts when the last one ends.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Tally {
    /// The children accepted, a rerouted agent's successor included.
    pub(super) accepted: usize,
    completed: usize,
    cancelled: usize,
    /// The children that ended any other way.
    failed: usize,
    /// The source that cancelled the last child cancelled.
    last_cancel: Option<CancelSource>,
    /// Those of them that failed for a cause outside them, at most [`FANOUT_MAX`], and are not
    /// told of yet.
    unserved: Vec<(Job, Cause)>,
}

impl Tally {
    /// How many children have ended.
    const fn ended(&self) -> usize {
        self.completed.saturating_add(self.cancelled).saturating_add(self.failed)
    }

    /// Counts `job`, which ended so.
    fn count(&mut self, job: &Job, end: &End) {
        match end {
            End::Completed { .. } | End::Gathered { .. } => {
                self.completed = self.completed.saturating_add(1);
            }
            End::Cancelled { by } => {
                self.cancelled = self.cancelled.saturating_add(1);
                self.last_cancel = Some(*by);
            }
            End::Failed { .. } | End::Lost { .. } => self.failed = self.failed.saturating_add(1),
            End::Unserved { cause } => {
                self.failed = self.failed.saturating_add(1);
                if self.unserved.len() < usize::from(FANOUT_MAX) {
                    self.unserved.push((job.clone(), *cause));
                }
            }
        }
    }
}

/// Only announcements can wait for a pause. A reply belongs to the current conversation.
/// During a call every outcome the user would hear about waits as a count for one summary.
enum Delivery {
    Announce(Outcome, Announcement),
    Reply(String),
    /// Nothing to say beyond the panel, which already shows it; a call still counts it.
    Count(Outcome),
    Silent,
}

/// How a job ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum End {
    /// Its worker, or its app, finished.
    Completed {
        summary: Untrusted<String>,
    },
    /// Every child of a fan-out ended, and `finished` of its `total` workers completed, or none
    /// did and not all of those that failed did so for one cause. The one that some share comes
    /// with how many they are.
    Gathered {
        finished: usize,
        total: usize,
        unserved: Option<(usize, Cause)>,
    },
    Failed {
        why: String,
    },
    /// It failed for a cause outside it, for which others fail too.
    Unserved {
        cause: Cause,
    },
    /// Eileen can no longer follow it: an app task whose app's bridge stopped.
    Lost {
        why: String,
    },
    Cancelled {
        by: CancelSource,
    },
}

/// The line about `job`, or about it and others with their `names`, which failed for `cause`.
fn unserved(job: JobId, names: String, cause: Cause) -> Announcement {
    Announcement { cause: Some(cause), ..Announcement::new(job, names) }
}

/// The event of the fan-out `job`, of which `finished` of `total` agents finished, and its line,
/// with the cause for which some others failed and how many they are.
fn gathered(
    job: &Job,
    finished: usize,
    total: usize,
    unserved: Option<(usize, Cause)>,
) -> (BusEvent, Delivery) {
    let (event, outcome, text) = if finished == 0 {
        let error = "no agent finished".to_owned();
        let text = announce::failed(&job.name, &error);
        (BusEvent::JobFailed { job: job.id, error }, Outcome::Failed(None), text)
    } else {
        let summary = Untrusted::new(format!("{finished} of {total} agents finished."));
        let text = announce::gathered(&job.name, finished, total);
        let event = BusEvent::JobCompleted { job: job.id, summary, artifacts: Vec::new() };
        (event, Outcome::Completed, text)
    };
    let mut line = Announcement::new(job.id, text);
    if let Some((n, cause)) = unserved {
        line.text = format!("{} {}", line.text, announce::failed_agents(n, finished, total));
        line.cause = Some(cause);
    }
    (event, Delivery::Announce(outcome, line))
}

impl Core {
    /// The job reaches its terminal state, once (`finish`), then its fan-out's parent ends when
    /// it was the last child running, and the focus moves on.
    pub(crate) fn end_job(&mut self, cx: &mut Cx<'_>, id: JobId, end: End) {
        let Some(job) = self.finish(cx, id, end) else { return };
        if let Some(parent) = job.spec.parent {
            self.settle_parent(cx, parent);
        }
        self.refocus(cx);
    }

    /// A fan-out speaks through its parent. A deep answer belongs to the conversation at
    /// arrival. Only a brief notice about its panel may wait for a pause.
    fn completion(&mut self, cx: &mut Cx<'_>, job: &Job, summary: &str) -> Delivery {
        if job.spec.parent.is_some() {
            return Delivery::Silent;
        }
        if job.spec.kind != JobKind::DeepAnswer {
            let text = announce::completed(&job.name, job.route.display_name(), summary);
            return Delivery::Announce(Outcome::Completed, Announcement::new(job.id, text));
        }
        let found = says_something(summary);
        if job.spec.anticipated || !found {
            self.hud.lookup_hint(&job.name, found);
            return Delivery::Silent;
        }
        self.jobs.follow_up_available = true;
        self.hud.show_answer(&job.name, summary);
        // Retire the stale promise to check before testing quiet. A user who started
        // talking while the brain was thinking still holds the floor.
        if self.brain.pending_reply(job.spec.authorized_by) {
            // It started this job, so it is not unsure.
            drop(self.interrupt_brain(cx));
        }
        if self.turns.mic_in_use_elsewhere() {
            // Nothing is said during a call, not even the notice. The panel holds the answer,
            // and the summary after release counts it (sections 2.5 and 2.8).
            self.announcements.panel_notice(None);
            return Delivery::Count(Outcome::Completed);
        }
        let relevant = self.hud.relevant(job, cx.now);
        let brief = if relevant && self.turns.quiet() && self.can_be_heard() {
            announce::better_answer(summary)
        } else {
            None
        };
        // An answer shown but not spoken gets a short line at the next pause. A user already
        // talking while the request is current keeps the floor, and the answer stays on the HUD
        // alone (acceptance 7).
        let talking = relevant && self.turns.hearing().is_some();
        let notice = brief.is_none() && !talking && self.can_be_heard();
        self.announcements.panel_notice(notice.then_some(job.id));
        if brief.is_some() {
            self.hud.told_of_answer();
        }
        brief.map_or(Delivery::Silent, Delivery::Reply)
    }

    /// The job reaches its terminal state once, with its event, row, session's end, message
    /// and fan-out tally. Returns nothing when it cannot take that step from where it is.
    fn finish(&mut self, cx: &mut Cx<'_>, id: JobId, end: End) -> Option<Job> {
        let step = match &end {
            End::Gathered { finished: 0, .. }
            | End::Failed { .. }
            | End::Unserved { .. }
            | End::Lost { .. } => Step::Fail,
            End::Completed { .. } | End::Gathered { .. } => Step::Complete,
            End::Cancelled { .. } => Step::Cancel,
        };
        let taken = self.jobs.registry.step(id, step, cx.at).ok().cloned();
        // A job that cannot take this step from where it is stays live, so a later event of its
        // session still ends it; one already finished is live no longer.
        let finished = self.jobs.registry.get(id).is_none_or(|job| job.status.is_terminal());
        let worker = if finished { self.jobs.live.remove(&id) } else { None };
        let job = taken?;
        if let Some(parent) = job.spec.parent {
            self.jobs.fanouts.entry(parent).or_default().count(&job, &end);
        }
        self.jobs.fanouts.remove(&id);
        let (event, delivery) = self.told_as(cx, &job, end);
        let ctx = job_ctx(id);
        cx.emit(ctx, event);
        cx.push(ctx, Effect::Persist(Record::JobUpsert(Box::new(job.clone()))));
        if let Some(worker) = worker.filter(|worker| worker.stage > Stage::Unstarted) {
            cx.push(ctx, Effect::Worker(worker.session, WorkerCmd::Cancel));
        }
        self.spans.close_job(id);
        match delivery {
            Delivery::Announce(outcome, line) => self.tell(cx, &job, outcome, line),
            Delivery::Count(outcome) => self.announcements.hold(outcome),
            Delivery::Reply(text) => {
                self.say(cx, Owner::job(id), SpeakCause::Reply, &text);
            }
            Delivery::Silent => {}
        }
        Some(job)
    }

    /// The event of `job` that ended so, and what the user hears or sees of it.
    fn told_as(&mut self, cx: &mut Cx<'_>, job: &Job, end: End) -> (BusEvent, Delivery) {
        match end {
            End::Completed { summary } => {
                let delivery = self.completion(cx, job, summary.get());
                (BusEvent::JobCompleted { job: job.id, summary, artifacts: Vec::new() }, delivery)
            }
            End::Gathered { finished, total, unserved } => gathered(job, finished, total, unserved),
            End::Failed { why } => {
                let delivery = if job.spec.anticipated {
                    self.hud.lookup_hint(&job.name, false);
                    Delivery::Silent
                } else {
                    let line = Announcement::new(job.id, announce::failed(&job.name, &why));
                    Delivery::Announce(Outcome::Failed(None), line)
                };
                (BusEvent::JobFailed { job: job.id, error: why }, delivery)
            }
            End::Unserved { cause } => {
                let why = cause.why(cx.at, &self.config.local_time);
                let delivery = if job.spec.anticipated {
                    self.hud.lookup_failed(&job.name, cause);
                    Delivery::Silent
                } else if job.spec.parent.is_some() {
                    // The tally has it until the fan-out ends (`settle_parent`).
                    Delivery::Silent
                } else {
                    let line = unserved(job.id, job.name.clone(), cause);
                    Delivery::Announce(Outcome::Failed(Some(cause)), line)
                };
                (BusEvent::JobFailed { job: job.id, error: why }, delivery)
            }
            End::Lost { why } => {
                let line = Announcement::new(job.id, announce::lost(&job.name, &why));
                (
                    BusEvent::JobFailed { job: job.id, error: why },
                    Delivery::Announce(Outcome::Lost, line),
                )
            }
            End::Cancelled { by } => (BusEvent::JobCancelled { job: job.id, by }, Delivery::Silent),
        }
    }

    /// Tells the user how `job` ended, at the next pause or after the call that is on.
    fn tell(&mut self, cx: &Cx<'_>, job: &Job, outcome: Outcome, line: Announcement) {
        if self.turns.mic_in_use_elsewhere() {
            self.hud.job_notice(job, &line.words(cx.at, &self.config.local_time));
            self.announcements.hold(outcome);
        } else {
            self.announcements.push(line);
        }
    }

    /// A fan-out ends once every child it accepted has, counted from its tally rather than
    /// from the children still kept: completed when any child completed, cancelled when the
    /// user cancelled every child (by the source that cancelled the last), and failed
    /// otherwise. What failed several of them from outside is said once, with the whole; when
    /// that was not the same for each, there is a line for each cause first. Those lines are few, so
    /// they leave room for other news. After a call a fan-out that failed counts as one job, and of
    /// one that is done each agent that failed counts too, or nobody would hear of it.
    fn settle_parent(&mut self, cx: &mut Cx<'_>, parent: JobId) {
        let Some(of) = self.jobs.registry.get(parent).filter(|job| !job.status.is_terminal())
        else {
            return;
        };
        let total = usize::from(of.spec.fanout);
        let Some(tally) = self.jobs.fanouts.get(&parent) else { return };
        if tally.ended() < tally.accepted {
            return;
        }
        let tally = tally.clone();
        let by_cause = by_cause(&tally.unserved);
        let shared = match by_cause.as_slice() {
            [(cause, agents)] => Some((agents.len(), *cause)),
            _ => None,
        };
        if self.turns.mic_in_use_elsewhere() {
            for (_, cause) in tally.unserved.iter().filter(|_| tally.completed > 0) {
                self.announcements.hold(Outcome::Failed(Some(*cause)));
            }
        } else if shared.is_none() {
            for (cause, agents) in &by_cause {
                let Some(last) = agents.last() else { continue };
                let names: Vec<_> = agents.iter().map(|agent| agent.name.clone()).collect();
                self.announcements.push(unserved(last.id, spoken_list(&names), *cause));
            }
        }
        let end = match shared {
            _ if tally.completed == 0 && tally.cancelled == tally.ended() => {
                End::Cancelled { by: tally.last_cancel.unwrap_or(CancelSource::Voice) }
            }
            Some((n, cause)) if tally.completed == 0 && n == tally.failed => {
                End::Unserved { cause }
            }
            _ => End::Gathered { finished: tally.completed.min(total), total, unserved: shared },
        };
        self.end_job(cx, parent, end);
    }

    /// Cancels the job `id` by `by`. A fan-out's unfinished children are cancelled first, by
    /// their parent, and the parent then ends once, after its last child.
    pub(crate) fn cancel(&mut self, cx: &mut Cx<'_>, id: JobId, by: CancelSource) {
        let children: Vec<JobId> = self
            .jobs
            .all()
            .iter()
            .filter(|job| job.spec.parent == Some(id) && !job.status.is_terminal())
            .map(|job| job.id)
            .collect();
        for child in children {
            self.finish(cx, child, End::Cancelled { by: CancelSource::Parent });
        }
        self.end_job(cx, id, End::Cancelled { by });
    }

    /// The first step after a restart: every job the snapshot held unfinished is interrupted,
    /// with its event and its row (invariant 12).
    pub(crate) fn interrupt_unfinished(&mut self, cx: &mut Cx<'_>) {
        for id in self.jobs.registry.restart(cx.at) {
            let Some(job) = self.jobs.registry.get(id) else { continue };
            let row = Record::JobUpsert(Box::new(job.clone()));
            cx.emit(job_ctx(id), BusEvent::JobInterrupted { job: id });
            cx.push(job_ctx(id), Effect::Persist(row));
        }
    }
}
