//! Announcements in their minimal form (BUILD.md section 2.5, "Announcements"): a job's
//! completion, or its failure, waits in a bounded queue and is spoken, attributed to the route
//! that did the work, once the user and Eileen have been quiet for a second. Outcomes during
//! a call wait as counts for one summary. The workers' words stay out of that summary.

use std::collections::VecDeque;

use eileen_contracts::ids::{JobId, MonoTime};

/// The most announcements held; a new one past it drops the oldest (invariant 10).
pub(crate) const CAPACITY: usize = 4;

/// How long the conversation must be quiet before an announcement, ns ("end of the user's
/// turn plus 1 s of silence").
pub(crate) const QUIET_NS: u64 = 1_000_000_000;

/// The most characters of a worker's summary spoken.
const SUMMARY_CHARS: usize = 160;

/// One line waiting to be spoken.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Announcement {
    /// The job it is about.
    pub(crate) job: JobId,
    /// What Eileen says.
    pub(crate) text: String,
}

#[cfg(any(test, feature = "testing"))]
impl crate::Core {
    /// Supply a live job's line until the core produces progress announcements itself.
    /// The normal queue, speech and playback still determine when the user hears it.
    pub fn queue_test_announcement(&mut self, job: JobId, text: &str) {
        self.announcements.push(Announcement { job, text: text.to_owned() });
    }
}

/// A job the user would ordinarily hear about. Losing an app's bridge tells us
/// nothing about whether its render succeeded.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Outcome {
    Completed,
    Failed,
    Lost,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct CallOutcomes {
    completed: u32,
    failed: u32,
    lost: u32,
}

/// When the next announcement may be spoken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Due {
    /// Nothing waits, or the conversation is not quiet.
    Never,
    /// Now.
    Now,
    /// At this instant, if it stays quiet.
    At(MonoTime),
}

/// The bounded queue and how long the conversation has been quiet.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Queue {
    items: VecDeque<Announcement>,
    call: CallOutcomes,
    quiet_since: Option<MonoTime>,
}

impl Queue {
    /// Queues an announcement, dropping the oldest when full.
    pub(crate) fn push(&mut self, announcement: Announcement) {
        while self.items.len() >= CAPACITY {
            self.items.pop_front();
        }
        self.items.push_back(announcement);
    }

    /// Constant space even if more jobs end during the call than the queue holds.
    pub(crate) const fn hold(&mut self, outcome: Outcome) {
        let count = match outcome {
            Outcome::Completed => &mut self.call.completed,
            Outcome::Failed => &mut self.call.failed,
            Outcome::Lost => &mut self.call.lost,
        };
        *count = count.saturating_add(1);
    }

    /// The first quiet moment after release consumes all the counts together.
    pub(crate) fn take_summary(&mut self) -> Option<String> {
        let CallOutcomes { completed, failed, lost } = std::mem::take(&mut self.call);
        let jobs = |n| if n == 1 { "1 job".to_owned() } else { format!("{n} jobs") };
        let mut parts = Vec::new();
        if completed > 0 {
            parts.push(format!("{} completed", jobs(completed)));
        }
        if failed > 0 {
            parts.push(format!("{} failed", jobs(failed)));
        }
        if lost > 0 {
            parts.push(format!("I lost track of {}", jobs(lost)));
        }
        (!parts.is_empty()).then(|| format!("During the call, {}.", parts.join(" and ")))
    }

    /// Records whether the conversation is quiet at `now`.
    pub(crate) const fn note_quiet(&mut self, quiet: bool, now: MonoTime) {
        if quiet {
            if self.quiet_since.is_none() {
                self.quiet_since = Some(now);
            }
        } else {
            self.quiet_since = None;
        }
    }

    /// When the next announcement may be spoken.
    pub(crate) fn due(&self, now: MonoTime) -> Due {
        let pending = !self.items.is_empty() || self.call != CallOutcomes::default();
        let Some(since) = self.quiet_since.filter(|_| pending) else {
            return Due::Never;
        };
        let at = MonoTime(since.0.saturating_add(QUIET_NS));
        if now >= at { Due::Now } else { Due::At(at) }
    }

    /// Takes the next announcement.
    pub(crate) fn pop(&mut self) -> Option<Announcement> {
        self.items.pop_front()
    }
}

/// What Eileen says when a job completes: its name, then the worker's summary attributed to
/// the route ("Claude says: ..."), cut to its first sentence.
pub(crate) fn completed(name: &str, route: &str, summary: &str) -> String {
    let summary = first_sentence(summary);
    if summary.is_empty() {
        format!("{} is done.", capitalised(name))
    } else {
        format!("{} is done. {route} says: {summary}", capitalised(name))
    }
}

/// What Eileen says when every worker of a fan-out has ended and at least one completed.
pub(crate) fn gathered(name: &str, finished: usize, total: usize) -> String {
    let agents = if total == 1 { "agent" } else { "agents" };
    format!("{} is done: {finished} of {total} {agents} finished.", capitalised(name))
}

/// What Eileen says when a job fails.
pub(crate) fn failed(name: &str, why: &str) -> String {
    format!("{} failed: {why}.", capitalised(name))
}

/// What Eileen says when she can no longer follow a job, such as an app's own render.
pub(crate) fn lost(name: &str, why: &str) -> String {
    format!("I lost track of {name} when {why}.")
}

fn capitalised(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| first.to_uppercase().chain(chars).collect())
}

/// The first sentence of `text`, at most `SUMMARY_CHARS` characters, cut at a word, ending
/// with a full stop.
fn first_sentence(text: &str) -> String {
    let text = text.trim();
    let mut sentence = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\n' {
            break;
        }
        sentence.push(c);
        let ends = chars.peek().is_none_or(|next| next.is_whitespace());
        if matches!(c, '.' | '!' | '?') && ends {
            break;
        }
    }
    let sentence = sentence.trim();
    let mut sentence = if sentence.chars().count() > SUMMARY_CHARS {
        let cut: String = sentence.chars().take(SUMMARY_CHARS).collect();
        cut.rsplit_once(' ').map_or(cut.as_str(), |(head, _)| head).to_owned()
    } else {
        sentence.to_owned()
    };
    if !sentence.is_empty() && !sentence.ends_with(['.', '!', '?']) {
        sentence.push('.');
    }
    sentence
}

#[cfg(test)]
mod tests {
    use eileen_contracts::ids::{JobId, MonoTime};

    use super::{
        Announcement, CAPACITY, Due, Outcome, QUIET_NS, Queue, completed, failed, gathered, lost,
    };

    fn line(n: u64) -> Announcement {
        Announcement { job: JobId::from_parts(n, u128::from(n)), text: format!("line {n}") }
    }

    #[test]
    fn the_queue_is_bounded_and_drops_the_oldest() {
        let mut queue = Queue::default();
        for n in 0..10 {
            queue.push(line(n));
        }
        let kept: Vec<Announcement> = std::iter::from_fn(|| queue.pop()).collect();
        assert_eq!(kept.len(), CAPACITY, "bounded");
        assert_eq!(kept.first(), Some(&line(6)), "the newest four are kept, oldest first");
    }

    #[test]
    fn call_counts_outlast_the_queue_without_displacing_other_announcements() {
        let mut queue = Queue::default();
        queue.push(line(1));
        for _ in 0..10 {
            queue.hold(Outcome::Completed);
        }
        queue.hold(Outcome::Lost);
        assert_eq!(
            queue.take_summary().as_deref(),
            Some("During the call, 10 jobs completed and I lost track of 1 job.")
        );
        assert_eq!(queue.take_summary(), None);
        assert_eq!(queue.pop(), Some(line(1)));
        assert_eq!(queue.pop(), None);
    }

    #[test]
    fn an_announcement_waits_for_a_second_of_quiet() {
        let mut queue = Queue::default();
        queue.note_quiet(true, MonoTime(0));
        assert_eq!(queue.due(MonoTime(0)), Due::Never, "nothing waits");
        queue.push(line(1));
        assert_eq!(
            queue.due(MonoTime(10)),
            Due::At(MonoTime(QUIET_NS)),
            "a second after quiet began"
        );
        queue.note_quiet(false, MonoTime(500));
        assert_eq!(queue.due(MonoTime(600)), Due::Never, "the user spoke");
        queue.note_quiet(true, MonoTime(700));
        queue.note_quiet(true, MonoTime(800));
        assert_eq!(queue.due(MonoTime(700 + QUIET_NS)), Due::Now, "quiet for a second since 700");
    }

    #[test]
    fn a_completion_is_attributed_and_cut_to_one_sentence() {
        assert_eq!(
            completed("the hello file", "Claude", "Created hello.txt with hi. Then I checked it."),
            "The hello file is done. Claude says: Created hello.txt with hi.",
            "the first sentence, attributed"
        );
        assert_eq!(completed("the job", "Claude", "  "), "The job is done.", "no summary");
        assert_eq!(
            completed("the job", "Claude", "made a file"),
            "The job is done. Claude says: made a file.",
            "a full stop is added"
        );
        assert_eq!(
            failed("the job", "the worker stopped"),
            "The job failed: the worker stopped.",
            "failure"
        );
        assert_eq!(
            gathered("flaky login tests", 2, 3),
            "Flaky login tests is done: 2 of 3 agents finished.",
            "a fan-out, with no worker's words"
        );
        assert_eq!(
            lost("the render", "the app's bridge stopped"),
            "I lost track of the render when the app's bridge stopped.",
            "a job Eileen can no longer follow, never called failed"
        );
    }
}
