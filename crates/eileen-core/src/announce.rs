//! Announcements in their minimal form (BUILD.md section 2.5, "Announcements"): a job's
//! completion, or its failure, waits in a bounded queue and is spoken, attributed to the route
//! that did the work, once the user and Eileen have been quiet for a second. A deep answer
//! (section 2.3) is a brief reply at arrival. After a change of topic, only a notice about
//! the visible panel can wait for a pause. Outcomes during a call wait as counts for one
//! summary. The workers' words stay out of that summary.
//!
//! While no speaker works, what waits is on the HUD too (`hud`), and what a lost speaker cut off
//! waits again, whole. It is told aloud once a speaker is back. A PC may never have one, and nothing
//! says that the user read it: it stays through the answer to what they ask next, since that is
//! when they look, and leaves with the question after that.

use std::collections::VecDeque;

use eileen_contracts::ids::{JobId, MonoTime, WallTime};

use crate::clock::LocalTime;
use crate::unserved::{Cause, Common};

/// The most announcements held; a new one past it drops the oldest (invariant 10).
pub(crate) const CAPACITY: usize = 4;

/// How long the conversation must be quiet before an announcement, ns ("end of the user's
/// turn plus 1 s of silence").
pub(crate) const QUIET_NS: u64 = 1_000_000_000;

/// The most characters of a worker's summary spoken.
const SUMMARY_CHARS: usize = 160;

/// What Eileen says about an answer that is on the HUD's panel alone.
const PANEL_NOTICE: &str = "The answer is on the HUD.";

/// One line waiting to be spoken.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Announcement {
    /// The job it is about; none for what the jobs of a call came to.
    pub(crate) job: Option<JobId>,
    /// The agents of a fan-out who failed and why, when that was not the same for each. What Eileen
    /// says of them comes first.
    pub(crate) agents: Vec<(String, Cause)>,
    /// What Eileen says, up to who failed when there is a `cause`.
    pub(crate) text: String,
    /// Why they failed, for something outside them.
    pub(crate) cause: Option<Cause>,
}

impl Announcement {
    /// The line about `job` with nothing to add to it.
    pub(crate) const fn new(job: JobId, text: String) -> Self {
        Self { job: Some(job), agents: Vec::new(), text, cause: None }
    }

    /// What Eileen says at `now`.
    pub(crate) fn words(&self, now: WallTime, local: &LocalTime) -> String {
        let why = |who: &str, cause: Cause| failed(who, &cause.why(now, local));
        let mut words: String =
            self.agents.iter().map(|(who, cause)| why(who, *cause) + " ").collect();
        words += &self.cause.map_or_else(|| self.text.clone(), |cause| why(&self.text, cause));
        words
    }
}

#[cfg(any(test, feature = "testing"))]
impl crate::Core {
    /// Supply a live job's line until the core produces progress announcements itself.
    /// The normal queue, speech and playback still determine when the user hears it.
    pub fn queue_test_announcement(&mut self, job: JobId, text: &str) {
        self.announcements.push(Announcement::new(job, text.to_owned()));
    }
}

/// A job the user would ordinarily hear about. Losing an app's bridge tells us
/// nothing about whether its render succeeded.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Outcome {
    Completed,
    /// For a cause outside it, or for something of its own.
    Failed(Option<Cause>),
    Lost,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct CallOutcomes {
    completed: u32,
    failed: u32,
    lost: u32,
    /// Why those that failed did.
    why: Common,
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

/// A panel notice can be withdrawn without losing ordinary job announcements.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Pending {
    Job {
        line: Announcement,
        /// How many had come with it, all told.
        nth: u64,
        /// The user asked for something while it was on the HUD.
        asked: bool,
    },
    Panel(JobId),
}

/// The bounded queue and how long the conversation has been quiet.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Queue {
    items: VecDeque<Pending>,
    /// Her question about paid credits waits to be asked aloud (`credits`), before any news.
    question: bool,
    /// How many lines about jobs came, those put back included.
    came: u64,
    call: CallOutcomes,
    quiet_since: Option<MonoTime>,
}

impl Queue {
    /// Queues an announcement, dropping the oldest when full.
    pub(crate) fn push(&mut self, line: Announcement) {
        let item = self.news(line);
        self.enqueue(item);
    }

    /// Nobody heard `line` to its end, for want of a speaker: it is the next one again, unless
    /// newer ones fill the queue. The panel itself says what a notice about it does.
    pub(crate) fn put_back(&mut self, line: Announcement) {
        if self.items.len() < CAPACITY && line.text != PANEL_NOTICE {
            let item = self.news(line);
            self.items.push_front(item);
        }
    }

    const fn news(&mut self, line: Announcement) -> Pending {
        self.came = self.came.saturating_add(1);
        Pending::Job { line, nth: self.came, asked: false }
    }

    /// How many lines about jobs came, all told.
    pub(crate) const fn came(&self) -> u64 {
        self.came
    }

    /// The lines that wait about jobs, as the HUD shows them while no speaker works.
    pub(crate) fn lines(&self) -> impl Iterator<Item = &Announcement> {
        self.items.iter().filter_map(|item| match item {
            Pending::Job { line, .. } => Some(line),
            Pending::Panel(_) => None,
        })
    }

    /// The user asks for something, with the lines on the HUD that came as one of the first
    /// `there`, and what they asked for before is `answered` there or not. Those that were beside
    /// that answer from the question on leave.
    pub(crate) fn asked(&mut self, answered: bool, there: u64) {
        self.items.retain(|item| !(answered && matches!(item, Pending::Job { asked: true, .. })));
        for item in &mut self.items {
            if let Pending::Job { asked, nth, .. } = item {
                *asked |= *nth <= there;
            }
        }
    }

    fn enqueue(&mut self, item: Pending) {
        while self.items.len() >= CAPACITY {
            self.items.pop_front();
        }
        self.items.push_back(item);
    }

    /// A new panel replaces any earlier notice. Count quiet from arrival at the earliest,
    /// unless a line or a call summary was already waiting for that quiet.
    pub(crate) fn panel_notice(&mut self, job: Option<JobId>) {
        self.items.retain(|item| matches!(item, Pending::Job { .. }));
        if let Some(job) = job {
            if !self.waiting() {
                self.quiet_since = None;
            }
            self.enqueue(Pending::Panel(job));
        }
    }

    /// Whether the next one says that an answer is on the panel.
    pub(crate) fn next_is_of_the_panel(&self) -> bool {
        matches!(self.items.front(), Some(Pending::Panel(_)))
    }

    /// Whether her question about paid credits is still to be asked aloud.
    pub(crate) const fn ask(&mut self, waits: bool) {
        self.question = waits;
    }

    /// Whether she is about to ask it.
    pub(crate) const fn is_to_ask(&self) -> bool {
        self.question
    }

    /// Takes that question, if it waits.
    pub(crate) const fn take_question(&mut self) -> bool {
        std::mem::replace(&mut self.question, false)
    }

    /// Whether a question, a line or a call summary waits to be spoken.
    pub(crate) fn waiting(&self) -> bool {
        self.question || !self.items.is_empty() || self.call != CallOutcomes::default()
    }

    /// Constant space even if more jobs end during the call than the queue holds.
    pub(crate) fn hold(&mut self, outcome: Outcome) {
        let count = match outcome {
            Outcome::Completed => &mut self.call.completed,
            Outcome::Failed(cause) => {
                self.call.why.add(cause);
                &mut self.call.failed
            }
            Outcome::Lost => &mut self.call.lost,
        };
        *count = count.saturating_add(1);
    }

    /// The first quiet moment after release consumes all the counts together.
    pub(crate) fn take_summary(&mut self) -> Option<Announcement> {
        let CallOutcomes { completed, failed, lost, why } = std::mem::take(&mut self.call);
        let jobs = |n| if n == 1 { "1 job".to_owned() } else { format!("{n} jobs") };
        let mut parts = Vec::new();
        if completed > 0 {
            parts.push(format!("{} completed", jobs(completed)));
        }
        if lost > 0 {
            parts.push(format!("I lost track of {}", jobs(lost)));
        }
        // Last, since why they did comes after it.
        let cause = why.one();
        if failed > 0 {
            let failed = jobs(failed);
            parts.push(if cause.is_some() { failed } else { format!("{failed} failed") });
        }
        let text = format!("During the call, {}", parts.join(" and "));
        let text = if cause.is_some() { text } else { format!("{text}.") };
        (!parts.is_empty()).then_some(Announcement { job: None, agents: Vec::new(), text, cause })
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
        let Some(since) = self.quiet_since.filter(|_| self.waiting()) else {
            return Due::Never;
        };
        let at = MonoTime(since.0.saturating_add(QUIET_NS));
        if now >= at { Due::Now } else { Due::At(at) }
    }

    /// Takes the next announcement.
    pub(crate) fn pop(&mut self) -> Option<Announcement> {
        Some(match self.items.pop_front()? {
            Pending::Job { line, .. } => line,
            Pending::Panel(job) => Announcement::new(job, PANEL_NOTICE.to_owned()),
        })
    }
}

/// What Eileen says when a job completes: its name, then the worker's summary attributed to
/// the route ("Claude says: ..."), cut to its first sentence.
pub(crate) fn completed(name: &str, route: &str, summary: &str) -> String {
    let summary = first_sentences(summary, 1);
    if summary.is_empty() {
        format!("{} is done.", capitalised(name))
    } else {
        format!("{} is done. {route} says: {summary}", capitalised(name))
    }
}

/// The spoken part of a deep answer. A screen-only result needs no spoken introduction.
pub(crate) fn better_answer(text: &str) -> Option<String> {
    if text.trim_start().starts_with("---") {
        return None;
    }
    let brief = first_sentences(text, 2);
    (!brief.is_empty()).then(|| format!("Better answer: {brief}"))
}

/// What Eileen says, or shows beside the panel, when a lookup found nothing.
pub(crate) fn nothing_found(name: &str) -> String {
    format!("I couldn't find an answer for {name}.")
}

/// What Eileen shows when a lookup that nobody asked for failed for something outside it.
pub(crate) fn not_looked_up(name: &str, why: &str) -> String {
    format!("I couldn't look up {name}: {why}.")
}

/// What Eileen says when every worker of a fan-out has ended and at least one completed.
pub(crate) fn gathered(name: &str, finished: usize, total: usize) -> String {
    let agents = if total == 1 { "agent" } else { "agents" };
    format!("{} is done: {finished} of {total} {agents} finished.", capitalised(name))
}

/// Who `n` agents are that failed for one cause, after what Eileen says of a fan-out of which
/// `finished` of `total` agents finished.
pub(crate) fn failed_agents(n: usize, finished: usize, total: usize) -> String {
    let others = total.saturating_sub(finished);
    match n {
        1 if finished > 0 && others == 1 => "The other".to_owned(),
        _ if finished > 0 && others == n => "The others".to_owned(),
        _ => {
            let of = if finished > 0 { "the others" } else { "them" };
            let n = if n == 1 { "One".to_owned() } else { n.to_string() };
            format!("{n} of {of}")
        }
    }
}

/// What Eileen says when a job fails.
pub(crate) fn failed(name: &str, why: &str) -> String {
    format!("{} failed: {why}.", capitalised(name))
}

/// What Eileen says when she can no longer follow a job, such as an app's own render.
pub(crate) fn lost(name: &str, why: &str) -> String {
    format!("I lost track of {name} when {why}.")
}

pub(crate) fn capitalised(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| first.to_uppercase().chain(chars).collect())
}

/// Quotes, brackets and Markdown delimiters can follow the last punctuation of a sentence.
const fn closer(c: char) -> bool {
    matches!(c, '"' | '\'' | '”' | '’' | '»' | ')' | ']' | '}' | '*' | '_' | '`' | '~')
}

/// Up to `count` sentences from the first line, cut at a word, with a final punctuation mark.
fn first_sentences(text: &str, mut count: usize) -> String {
    let text = text.trim();
    let mut sentence = String::new();
    let mut chars = text.chars().take(SUMMARY_CHARS + 1).peekable();
    while let Some(c) = chars.next() {
        if c == '\n' {
            break;
        }
        sentence.push(c);
        if matches!(c, '.' | '!' | '?') {
            while let Some(close) = chars.next_if(|next| closer(*next)) {
                sentence.push(close);
            }
            if chars.peek().is_some_and(|next| !next.is_whitespace()) {
                continue;
            }
            count = count.saturating_sub(1);
            if count == 0 {
                break;
            }
        }
    }
    let sentence = sentence.trim();
    let mut sentence = if sentence.chars().count() > SUMMARY_CHARS {
        let cut: String = sentence.chars().take(SUMMARY_CHARS).collect();
        cut.rsplit_once(' ').map_or(cut.as_str(), |(head, _)| head).to_owned()
    } else {
        sentence.to_owned()
    };
    if !sentence.is_empty() && !sentence.trim_end_matches(closer).ends_with(['.', '!', '?']) {
        sentence.push('.');
    }
    sentence
}

#[cfg(test)]
mod tests {
    use eileen_contracts::ids::{JobId, MonoTime};

    use super::{
        Announcement, CAPACITY, Due, Outcome, PANEL_NOTICE, QUIET_NS, Queue, SUMMARY_CHARS,
        better_answer, completed, failed, gathered, lost,
    };

    fn line(n: u64) -> Announcement {
        Announcement::new(JobId::from_parts(n, u128::from(n)), format!("line {n}"))
    }

    #[test]
    fn a_better_answer_is_short_and_skips_screen_text() {
        assert_eq!(better_answer("  "), None, "no empty update");
        assert_eq!(better_answer("---hud---\n[Menu](url)"), None, "only a panel");
        assert_eq!(
            better_answer("Open now! Lunch is $9.95.\n[Menu](url)").as_deref(),
            Some("Better answer: Open now! Lunch is $9.95."),
            "two sentences"
        );
        assert_eq!(
            better_answer("Nearby\n[Map](url)").as_deref(),
            Some("Better answer: Nearby."),
            "stop at the first line"
        );
        let long = format!("Nearby. Try {}", "é".repeat(SUMMARY_CHARS));
        assert_eq!(
            better_answer(&long).as_deref(),
            Some("Better answer: Nearby. Try."),
            "a word boundary"
        );
    }

    #[test]
    fn quotes_and_markdown_close_a_sentence() {
        for (first, second) in [
            ("**Open now.**", "Lunch is $10."),
            ("“Open now!”", "_Lunch is $9.95._"),
            ("\"Open now?\"", "**“Yes.”**"),
            ("(Open now.)", "Try `menu.txt`."),
        ] {
            let brief = format!("{first} {second}");
            let answer = format!("{brief} Call ahead.");
            assert_eq!(better_answer(&answer), Some(format!("Better answer: {brief}")));
        }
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

    /// The panel itself is still there, so the notice about it does not wait again.
    #[test]
    fn a_line_that_was_cut_off_is_the_next_again_but_in_no_newer_ones_place() {
        let mut queue = Queue::default();
        for n in 1..4 {
            queue.push(line(n));
        }
        queue.put_back(Announcement { text: PANEL_NOTICE.to_owned(), ..line(5) });
        queue.put_back(line(0));
        queue.put_back(line(6));
        queue.asked(true, queue.came()); // the first question since, so all of them stay beside its answer
        let kept: Vec<Announcement> = std::iter::from_fn(|| queue.pop()).collect();
        assert_eq!(kept, [0, 1, 2, 3].map(line));
    }

    #[test]
    fn only_the_latest_panel_has_a_place_in_the_queue() {
        let mut queue = Queue::default();
        for n in 0..4 {
            queue.push(line(n));
        }
        queue.panel_notice(line(4).job);
        queue.panel_notice(line(5).job);
        let kept: Vec<_> = std::iter::from_fn(|| {
            let of_the_panel = queue.next_is_of_the_panel();
            queue.pop().map(|item| (of_the_panel, item.job))
        })
        .collect();
        let left = [(false, 1), (false, 2), (false, 3), (true, 5)];
        assert_eq!(
            kept,
            left.map(|(of, n)| (of, line(n).job)),
            "one notice, in the oldest's place"
        );
        assert!(!queue.next_is_of_the_panel(), "none waits");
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
            queue.take_summary().map(|summary| summary.text).as_deref(),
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
