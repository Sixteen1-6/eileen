//! The HUD state the minimal core assembles (BUILD.md sections 2.3, 3.3.6 and 6.3): the
//! microphone, the line Eileen shows during a call, while speech is down, the microphone is
//! muted or no speaker works, or when the speech process made no clause of what she was saying, a
//! job notice during a call, the news that waits for a speaker, a short note (`HudState::hint`:
//! what came of a lookup that nobody asked for, or why a click did nothing), the answer panel,
//! which a reply and a deep answer can share, and for 30 s the greyed words not taken as meant for
//! Eileen. While a question waits for an answer that can not be spoken, the line says that she is
//! thinking. Speech and a new question clear only the line. The full core fills the rest of
//! `HudState`. The state goes out only when it changed. And what a click on the HUD does
//! ([`Core::clicked`]).

use std::borrow::Cow;

use eileen_contracts::config::HudConfig;
use eileen_contracts::core_io::Effect;
use eileen_contracts::hud::{
    HeardLine, HudApproval, HudInput, HudJob, HudLayout, HudPanel, HudState, Indicators,
    MAX_LINE_BYTES, MuteMark,
};
use eileen_contracts::ids::{
    ApprovalId, JobId, MonoTime, Personal, TraceCtx, TurnId, Untrusted, WallTime,
};
use eileen_contracts::jobs::{Job, TurnSource};

use crate::announce::Announcement;
use crate::clock::LocalTime;
use crate::mute::{MuteEpoch, MuteKey};
use crate::speech::Owner;
use crate::turn::Phase;
use crate::unserved::Cause;
use crate::{Core, Cx, announce};

/// The HUD state's own version (section 3.3.6): 3 since `HudState::hint`.
const STATE_VERSION: u16 = 3;

/// The longest line the HUD shows, in bytes. Model text has no bound, the whole state must fit
/// one line of the HUD pipe (`eileen_contracts::hud::MAX_LINE_BYTES`, 64 KiB), and the state is
/// sent again whenever the line grows, so the line stays far below that.
pub(crate) const LINE_MAX_BYTES: usize = 4 * 1024;

/// Reserve half the pipe line for the rest of the state, including up to 24 KiB for the
/// reply line, 2 KiB for a call's job notice and the news that waits, after JSON escaping.
const ANSWER_MAX_BYTES: usize = MAX_LINE_BYTES / 2;

/// A call's job notice is one sentence about one job, but its name and a failure's reason
/// have no bound. Its cut keeps the rest of the state inside its half of the pipe line, beside
/// a full reply line, even when JSON escapes every character at six bytes.
const NOTICE_MAX_BYTES: usize = 2 * 1024;

/// The most of each piece of news that waits for a speaker, after JSON escaping: more than a job's
/// row shows, and few enough for as many as wait (`announce::CAPACITY`) beside all the rest.
const NEWS_MAX_BYTES: usize = 384;

/// The most of a job's name in its row, after JSON escaping.
const NAME_MAX_BYTES: usize = 160;

/// The most of a greyed heard line sent, after JSON escaping: more than its two lines show.
const HEARD_MAX_BYTES: usize = 1024;

/// How long the words that were not for Eileen stay on the HUD, which is also how long a click
/// on them runs them (section 2.8, rule 6).
pub(crate) const GREYED_NS: u64 = 30_000_000_000;

/// For 20 seconds after a change of topic, only a short notice may be spoken (section 2.3).
const TOPIC_NS: u64 = 20_000_000_000;

/// What ends a line or panel cut at its limit.
const CUT: &str = " ...";

/// The latest addressed turn and the job it explicitly focused or steered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Request {
    turn: TurnId,
    at: MonoTime,
    job: Option<JobId>,
}

/// Whose text the panel shows.
#[derive(Debug, Clone, PartialEq)]
enum PanelOf {
    /// The screen part of this turn's reply, and whether it is all there: more of it may come, or
    /// it broke off.
    Reply { turn: TurnId, whole: bool },
    /// The deep answer of the job with this name, whether Eileen has told of it, and whether its
    /// name stands above it, as it does once the reply that it was under is closed.
    Job { name: String, told: bool, named: bool },
}

/// A deep answer that stays under the reply on the panel.
#[derive(Debug, Clone, PartialEq)]
struct Under {
    /// The name of its job.
    name: String,
    text: Untrusted<String>,
    /// Whether Eileen has told of it.
    told: bool,
}

/// How much of a reply's screen part there is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScreenPart {
    /// Its whole lines so far.
    Lines,
    /// All that comes of it, since the turn failed.
    CutShort,
    /// All of it.
    Whole,
}

/// What the core keeps for the HUD.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Hud {
    /// What Eileen shows instead of saying.
    line: Option<String>,
    /// What the line belongs to: text is added only to a line of the same owner.
    owner: Owner,
    /// How many bytes of its text the line had no room for. It takes no more once there are any.
    cut_off: usize,
    /// The current topic determines whether an answer stays on the screen alone.
    request: Option<Request>,
    /// The panel is independent of the fallback line for speech.
    answer: Option<Untrusted<String>>,
    /// Whose text the panel shows, while there is one.
    answer_by: Option<PanelOf>,
    /// The deep answer that stays under the reply on the panel.
    under: Option<Under>,
    /// The last turn whose reply the user closed: no more of that one comes up.
    closed: Option<TurnId>,
    /// How many deep answers the panel has shown, so a reply knows whether one came after it
    /// started.
    answers: u64,
    /// One lookup hint beside the panel, independent of a reply still streaming in.
    hint: Option<Hint>,
    /// The last click that did nothing because it may not have been the user's own.
    refused: Option<Refused>,
    /// Words that were not for Eileen, whole, while they show greyed. In memory only.
    greyed: Option<(TurnId, String)>,
    /// The latest job notice during a call, separate from the streamed reply: the job's row, and
    /// its line, which is put into words each time it is shown.
    notice: Option<(HudJob, Announcement)>,
    /// The state last sent without the panel. A panel change invalidates it.
    sent: Option<HudState>,
    /// Whether the panel last sent had the deep answer under the reply.
    sent_both: bool,
}

/// What came of the last lookup that nobody asked for, with its name.
#[derive(Debug, Clone, PartialEq)]
enum Hint {
    Found(String),
    Nothing(String),
    /// It failed for a cause outside it.
    Failed(String, Cause),
}

impl Hint {
    /// What the HUD shows of it at `now`: a cause can name a time.
    fn words(&self, now: WallTime, local: &LocalTime) -> String {
        match self {
            Self::Found(name) => format!("Also looked up {name}."),
            Self::Nothing(name) => announce::nothing_found(name),
            Self::Failed(name, cause) => announce::not_looked_up(name, &cause.why(now, local)),
        }
    }
}

/// What a click was on that a program must not make in the user's name, when nothing told whose it
/// was (`physical`, section 3.3.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Refused {
    /// "Muted", while the microphone was off with this number.
    Unmute(MuteEpoch),
    /// The greyed words of this turn.
    Heard(TurnId),
    /// An answer to this question of hers.
    Answer(ApprovalId),
}

impl Hud {
    /// `turn`, addressed to Eileen, is the current topic.
    pub(crate) const fn asked(&mut self, turn: TurnId, at: MonoTime) {
        self.request = Some(Request { turn, at, job: None });
    }

    /// The turn that is the current topic.
    #[cfg(test)]
    pub(crate) fn topic(&self) -> Option<TurnId> {
        self.request.map(|request| request.turn)
    }

    /// Shows `turn`'s words greyed: heard, but not taken as meant for Eileen.
    pub(crate) fn grey(&mut self, turn: TurnId, words: String) {
        self.greyed = Some((turn, words));
    }

    /// The greyed words have shown for long enough.
    pub(crate) fn ungrey(&mut self) {
        self.greyed = None;
    }

    /// Whether the words that show greyed are `turn`'s.
    fn shows_greyed(&self, turn: TurnId) -> bool {
        self.greyed.as_ref().is_some_and(|(shown, _)| *shown == turn)
    }

    /// The whole greyed words, once, when they are still `turn`'s.
    pub(crate) fn take_greyed(&mut self, turn: TurnId) -> Option<String> {
        self.greyed.take_if(|(shown, _)| *shown == turn).map(|(_, words)| words)
    }

    /// Only an explicit request about the job counts. Automatic refocusing does not.
    pub(crate) const fn follow(&mut self, job: JobId) {
        if let Some(request) = &mut self.request {
            request.job = Some(job);
        }
    }

    /// Whether the user is still on this job or no other request came in the last 20 seconds.
    pub(crate) fn relevant(&self, job: &Job, now: MonoTime) -> bool {
        self.request.is_none_or(|request| {
            request.turn == job.spec.authorized_by
                || request.job == Some(job.id)
                || now.0.saturating_sub(request.at.0) >= TOPIC_NS
        })
    }

    /// A title is at most four words, but any one word can be arbitrarily long.
    pub(crate) fn lookup_hint(&mut self, name: &str, found: bool) {
        let name = crate::job::cut(name, 80);
        self.hint = Some(if found { Hint::Found(name) } else { Hint::Nothing(name) });
    }

    /// A lookup that nobody asked for failed, for a cause outside it.
    pub(crate) fn lookup_failed(&mut self, name: &str, cause: Cause) {
        self.hint = Some(Hint::Failed(crate::job::cut(name, 80), cause));
    }

    /// Closes the panel, and tells whether it is empty now. A deep answer under the reply there
    /// comes up in its place: a long reply leaves no room for it on the HUD, which does not scroll.
    /// The panel is left out of the cached state, so closing it must force a refresh.
    pub(crate) fn dismiss_panel(&mut self) -> bool {
        if let Some(PanelOf::Reply { turn, .. }) = self.answer_by.take() {
            self.closed = Some(turn);
        }
        if self.answer.take().is_some() {
            self.sent = None;
        }
        if let Some(Under { name, text, told }) = self.under.take() {
            self.answer = Some(text);
            self.answer_by = Some(PanelOf::Job { name, told, named: true });
        }
        self.answer.is_none()
    }

    /// Shows the deep answer of the job `name`: the original Markdown, counting the bytes each
    /// character can take on the wire.
    pub(crate) fn show_answer(&mut self, name: &str, text: &str) {
        self.hint = None;
        self.under = None;
        let name = crate::job::cut(name, 80);
        let named = self.names_the_answer();
        self.answer_by = Some(PanelOf::Job { name, told: false, named: false });
        self.answers = self.answers.wrapping_add(1);
        self.set_answer(text, named);
    }

    /// Eileen has said what the deep answer on the panel tells, or that it is there.
    pub(crate) const fn told_of_answer(&mut self) {
        if let Some(PanelOf::Job { told, .. }) = &mut self.answer_by {
            *told = true;
        } else if let Some(under) = &mut self.under {
            under.told = true;
        }
    }

    /// Shows the screen part of `turn`'s reply on the panel, and tells whether its text changed.
    /// Unless that is the whole of it, a panel that begins with it and has more stays: a table
    /// shown twice would shrink to its first line and grow again, or stay so. A deep answer that
    /// Eileen has not told of stays under the reply: the user asked for it too and may not have
    /// seen it. So does one under a reply that was cut off, but not one under a whole reply: the
    /// user had time to see it there, or to close that reply.
    pub(crate) fn show_reply_part(&mut self, turn: TurnId, text: &str, part: ScreenPart) -> bool {
        let panel = self.answer.as_ref().map_or("", |panel| panel.get());
        let stays = match part {
            ScreenPart::Lines => panel.starts_with(text),
            ScreenPart::CutShort => panel.starts_with(text) && panel != text,
            ScreenPart::Whole => false,
        };
        if stays {
            return false;
        }
        let same = panel == text;
        let named = self.names_the_answer();
        let mut whole = part == ScreenPart::Whole;
        self.under = match self.answer_by.take() {
            Some(PanelOf::Job { name, told, .. }) => {
                whole |= same;
                let kept = self.answer.clone().filter(|_| !same && !told);
                kept.map(|text| Under { name, text, told })
            }
            Some(PanelOf::Reply { whole: all, .. }) => {
                whole |= same && all;
                self.under.take().filter(|under| same || !(all || under.told))
            }
            None => None,
        };
        self.answer_by = Some(PanelOf::Reply { turn, whole });
        self.set_answer(text, named)
    }

    /// How many deep answers the panel has shown: a reply that started before the latest leaves
    /// it in place, unless it is all for the screen.
    pub(crate) const fn answers(&self) -> u64 {
        self.answers
    }

    /// Whether the panel shows a deep answer, and no reply above it.
    pub(crate) const fn shows_a_deep_answer(&self) -> bool {
        matches!(self.answer_by, Some(PanelOf::Job { .. }))
    }

    /// Whether the panel still shows `turn`'s reply, not closed or taken by another answer.
    pub(crate) fn shows_reply_of(&self, turn: TurnId) -> bool {
        matches!(self.answer_by, Some(PanelOf::Reply { turn: by, .. }) if by == turn)
    }

    /// Whether it does, and has all of the reply.
    pub(crate) fn shows_all_of(&self, turn: TurnId) -> bool {
        matches!(self.answer_by, Some(PanelOf::Reply { turn: by, whole: true }) if by == turn)
    }

    /// Whether a deep answer stays on the panel under the reply there.
    pub(crate) const fn keeps_a_deep_answer(&self) -> bool {
        self.under.is_some()
    }

    /// Whether the user closed the panel with `turn`'s reply on it.
    pub(crate) fn closed_reply_of(&self, turn: TurnId) -> bool {
        self.closed == Some(turn)
    }

    /// Takes `turn`'s reply off the panel, as if it had not come. The user has not closed it, so
    /// more of it may.
    pub(crate) fn take_back_reply(&mut self, turn: TurnId) {
        if self.shows_reply_of(turn) {
            let closed = self.closed;
            self.dismiss_panel();
            self.closed = closed;
        }
    }

    /// Whether the answer on the panel has its job's name above it.
    const fn names_the_answer(&self) -> bool {
        matches!(self.answer_by, Some(PanelOf::Job { named: true, .. }))
    }

    /// Puts `text` on the panel, and tells whether that is another one. The HUD gets the same text
    /// again without the name that stood above it (`named`).
    fn set_answer(&mut self, text: &str, named: bool) -> bool {
        let panel = Some(Untrusted::new(escaped_within(text, ANSWER_MAX_BYTES)));
        let changed = self.answer != panel;
        if changed || named {
            self.answer = panel;
            self.sent = None;
        }
        changed
    }

    /// What the panel shows: the answer there and, for `both`, the one under it, below its name.
    fn panel(&self, both: bool) -> Option<Untrusted<String>> {
        let answer = self.answer.as_ref()?;
        let named = |name: &str, text: &Untrusted<String>| {
            format!("# {}\n{}", announce::capitalised(name), text.get())
        };
        let text = if let Some(under) = self.under.as_ref().filter(|_| both) {
            let above = fences_closed(answer.get());
            format!("{above}\n\n{}", named(&under.name, &under.text))
        } else if let Some(PanelOf::Job { name, named: true, .. }) = &self.answer_by {
            named(name, answer)
        } else {
            return Some(answer.clone());
        };
        Some(Untrusted::new(escaped_within(&text, ANSWER_MAX_BYTES)))
    }

    /// Keep the reply's owner and all its clauses when a job ends mid-answer.
    pub(crate) fn job_notice(&mut self, job: &Job, line: Announcement) {
        self.notice = Some((row(job, String::new()), line));
    }

    /// Shows `text` as a new line belonging to `owner`; empty text changes nothing.
    pub(crate) fn show(&mut self, owner: Owner, text: &str) {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        self.line = None;
        self.owner = owner;
        self.cut_off = 0;
        self.push(text);
    }

    /// Adds `text` to the line when it belongs to `owner`, and shows it as a new line
    /// otherwise.
    pub(crate) fn append(&mut self, owner: Owner, text: &str) {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        if self.line.is_none() || self.owner != owner {
            self.show(owner, text);
        } else {
            self.push(text);
        }
    }

    /// The unheard part of a stopped reply precedes any more of that reply already
    /// shown. Leave a newer reply from another turn alone.
    pub(crate) fn lead(&mut self, owner: Owner, text: &str) {
        if self.line.is_some() && self.owner != owner {
            return;
        }
        let (rest, cut_off) = (self.line.take(), self.cut_off);
        self.show(owner, text);
        if let Some(rest) = rest {
            self.push(&rest);
            self.cut_off = self.cut_off.saturating_add(cut_off);
        }
    }

    /// Shows `text` before the line when the line is `owner`'s, and as a new line otherwise.
    pub(crate) fn first(&mut self, owner: Owner, text: &str) {
        if self.has_line_of(owner) {
            self.lead(owner, text);
        } else {
            self.show(owner, text);
        }
    }

    /// Whether the line or the panel has an answer to what the user asked last, or had one there
    /// that the user closed.
    pub(crate) fn answered(&self) -> bool {
        self.request.is_some_and(|Request { turn, .. }| {
            self.has_line_of(Owner::turn(turn))
                || self.shows_reply_of(turn)
                || self.closed_reply_of(turn)
        })
    }

    /// The words of the line, without the mark of a cut.
    fn words(&self) -> Option<&str> {
        let line = self.line.as_deref()?;
        line.strip_suffix(CUT).filter(|_| self.cut_off > 0).or(Some(line))
    }

    /// Whether the line is `owner`'s.
    pub(crate) fn has_line_of(&self, owner: Owner) -> bool {
        self.line.is_some() && self.owner == owner
    }

    /// Whether the line has `text` in it, or begins with as much of it as a line holds.
    pub(crate) fn line_has(&self, text: &str) -> bool {
        let text = text.trim();
        self.words()
            .is_some_and(|line| line.contains(text) || self.cut_off > 0 && text.starts_with(line))
    }

    /// The words of the line, when all of `text` is among them.
    pub(crate) fn line_with(&self, text: &str) -> Option<&str> {
        self.words().filter(|line| line.contains(text.trim()))
    }

    /// Adds `text` after a space, cutting the line at its limit on a character boundary.
    fn push(&mut self, text: &str) {
        if self.cut_off > 0 {
            self.cut_off = self.cut_off.saturating_add(1 + text.len());
            return;
        }
        let line = self.line.get_or_insert_with(String::new);
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(text);
        if line.len() > LINE_MAX_BYTES {
            let all = line.len();
            cut_at(line, LINE_MAX_BYTES.saturating_sub(CUT.len()));
            self.cut_off = all.saturating_sub(line.len());
            line.push_str(CUT);
        }
    }

    /// Takes the last `bytes` that were put on the line off it when it is `owner`'s, counting one
    /// for the space before each text, and tells whether it had them all.
    pub(crate) fn take_back_last(&mut self, owner: Owner, bytes: usize) -> bool {
        if bytes == 0 {
            return true;
        }
        let Some(mut line) = self.words().filter(|_| self.owner == owner).map(str::to_owned) else {
            return false;
        };
        let shown = bytes.saturating_sub(self.cut_off);
        self.cut_off = self.cut_off.saturating_sub(bytes);
        // The first text there has no space before it.
        let had_all = shown <= line.len() + 1;
        let end = line.len().saturating_sub(shown);
        cut_at(&mut line, end);
        if line.is_empty() {
            self.clear();
            return had_all;
        }
        if self.cut_off > 0 {
            line.push_str(CUT);
        }
        self.line = Some(line);
        had_all
    }

    /// Takes back the line when it is `owner`'s.
    pub(crate) fn take_back(&mut self, owner: Owner) {
        if self.owner == owner {
            self.clear();
        }
    }

    /// Clears the line for a new reply.
    pub(crate) fn clear(&mut self) {
        self.line = None;
        self.cut_off = 0;
    }

    /// The line, for tests.
    #[cfg(test)]
    pub(crate) fn line(&self) -> Option<&str> {
        self.line.as_deref()
    }
}

/// Cuts `line` to `end` bytes at most, on a character boundary and with no space at its end.
fn cut_at(line: &mut String, mut end: usize) {
    while !line.is_char_boundary(end) {
        end = end.saturating_sub(1);
    }
    line.truncate(end);
    line.truncate(line.trim_end().len());
}

/// The longest prefix of `text` that takes at most `max` bytes once JSON escapes it, ending
/// with [`CUT`] when cut.
fn escaped_within(text: &str, max: usize) -> String {
    let mut room = max.saturating_sub(CUT.len());
    let mut kept = String::new();
    for c in text.chars() {
        let bytes = match c {
            '\0'..='\x1f' => 6,
            '\\' | '"' => 2,
            _ => c.len_utf8(),
        };
        let Some(left) = room.checked_sub(bytes) else {
            kept.push_str(CUT);
            break;
        };
        room = left;
        kept.push(c);
    }
    kept
}

/// `text` with its last code fence closed, or the HUD would take what follows for code. As there,
/// each fence opens or closes one, whichever its marks are.
fn fences_closed(text: &str) -> Cow<'_, str> {
    let fence = |line: &str| ["```", "~~~"].into_iter().find(|mark| line.trim().starts_with(mark));
    let open = text.lines().filter_map(fence).fold(None, |open, mark| open.xor(Some(mark)));
    open.map_or(Cow::Borrowed(text), |mark| Cow::Owned(format!("{text}\n{mark}")))
}

/// The row of `job` with news of it.
fn row(job: &Job, news: String) -> HudJob {
    HudJob {
        id: job.id,
        name: escaped_within(&job.name, NAME_MAX_BYTES),
        ordinal: job.ordinal,
        route: job.route.display_name().to_owned(),
        status: job.status,
        line: Some(Untrusted::new(news)),
        pct: job.progress_pct,
        focus: false,
        paused: false,
    }
}

/// Where and how the HUD is drawn, from settings.
const fn layout(config: HudConfig) -> HudLayout {
    HudLayout {
        corner: config.corner,
        scale_pct: config.scale_pct,
        opacity_pct: config.opacity_pct,
        show_transcript: config.show_transcript,
        high_contrast: false,
    }
}

impl Core {
    /// What the line shows, and the rows of jobs beside it. News hides no words of a reply and no
    /// other news, since the HUD may be all that the user gets of either. It takes the line, which
    /// shows more of it than a row does, only when that is free and not about to have an answer.
    fn line_and_rows(&self, now: WallTime) -> (Option<String>, Vec<HudJob>) {
        // The visual routing cue lasts until the first clause, even across release. It is all that
        // says that a question was taken when neither an earcon nor her voice can.
        let quiet = !self.can_be_heard() || self.brain_during_call();
        let mut line = self.hud.line.clone().or_else(|| {
            let thinking = quiet && self.turns.thinking().is_some() && self.brain.may_answer();
            let trying_again = self.brain.trying_again();
            trying_again.or_else(|| thinking.then_some("Thinking...")).map(str::to_owned)
        });
        let mut rows = Vec::new();
        if let Some((row, notice)) = &self.hud.notice {
            let text = notice.words(now, &self.config.local_time);
            let text = escaped_within(&text, NOTICE_MAX_BYTES);
            if line.is_some() {
                rows.push(HudJob { line: Some(Untrusted::new(text)), ..row.clone() });
            } else {
                line = Some(text);
            }
        }
        let answering = matches!(self.turns.phase(), Phase::Thinking | Phase::Speaking)
            || self.turns.waiting_for_stop();
        for news in self.announcements.lines().filter(|_| self.no_speaker) {
            let text = news.words(now, &self.config.local_time);
            let text = escaped_within(&text, NEWS_MAX_BYTES);
            let job = news.job.and_then(|job| self.jobs.registry.get(job));
            match (&mut line, job) {
                (Some(_), Some(job)) => rows.push(row(job, text)),
                (None, Some(job)) if answering => rows.push(row(job, text)),
                (None, _) => line = Some(text),
                // No single job has a row for it.
                (Some(line), None) => line.extend([" ", &text]),
            }
        }
        (line, rows)
    }

    /// The short note beside all else. Why a click did nothing goes first, for as long as the HUD
    /// shows what it was on: the user waits for something to happen there.
    fn hint(&self, cx: &Cx<'_>, approvals: &[HudApproval]) -> Option<String> {
        let refused = self.hud.refused.filter(|refused| match refused {
            Refused::Unmute(epoch) => self.turns.muted() && *epoch == self.mute_epoch,
            Refused::Heard(turn) => self.hud.shows_greyed(*turn),
            Refused::Answer(id) => approvals.iter().any(|asked| asked.id == *id),
        });
        let found =
            || self.hud.hint.as_ref().map(|hint| hint.words(cx.at, &self.config.local_time));
        refused.map(|refused| self.why_refused(refused, cx.now)).or_else(found)
    }

    /// Why the click that was `refused` did nothing, and the next step to the same end.
    fn why_refused(&self, refused: Refused, now: MonoTime) -> String {
        let (so, instead) = match refused {
            Refused::Unmute(_) => ("my microphone stays off", ""),
            Refused::Heard(_) => {
                ("I leave those words alone", "If they were for me, say them again with my name.")
            }
            Refused::Answer(_) => ("it answers nothing", self.what_answers(now)),
        };
        let why = format!("I can't tell that this click was yours, so {so}.");
        if !self.turns.muted() {
            return format!("{why} {instead}");
        }
        let deaf = match refused {
            Refused::Unmute(_) => "",
            Refused::Heard(_) | Refused::Answer(_) => {
                " I can't hear you either while my microphone is off."
            }
        };
        let turns_it_on = match self.config.mute_key {
            Some(MuteKey::Hotkey) => "The mute key turns it on.",
            Some(MuteKey::Terminal) => "Press m in my terminal to turn it on.",
            None => "Stop me and start me again to turn it on.",
        };
        format!("{why}{deaf} {turns_it_on}")
    }

    /// After every step: sends the HUD state when it changed.
    pub(crate) fn refresh_hud(&mut self, cx: &mut Cx<'_>) {
        let in_call = self.turns.mic_in_use_elsewhere();
        if !in_call {
            self.hud.notice = None;
        }
        let (speaking, jobs) = self.line_and_rows(cx.at);
        let approvals = Vec::from_iter(self.credits_row(cx));
        let hint = self.hint(cx, &approvals);
        let mut state = HudState {
            v: STATE_VERSION,
            layout: layout(self.config.config.hud),
            mic: self.mic_state(),
            // A taken press always changes `answers`, so a press that moved nothing is answered.
            mute: MuteMark { epoch: self.mute_epoch.0, answers: self.mute_answers },
            conversation: None,
            heard: self.hud.greyed.as_ref().map(|(turn, words)| HeardLine {
                text: Personal::new(escaped_within(words, HEARD_MAX_BYTES)),
                is_final: true,
                addressed: Some(false),
                turn: *turn,
            }),
            speaking,
            jobs,
            approvals,
            intent: None,
            input_lock: None,
            lease: None,
            watch: None,
            panel: None,
            hint,
            suggestions: Vec::new(),
            first_run: None,
            indicators: Indicators { name_needed: self.name_needed(), ..Indicators::default() },
        };
        // While a reply comes in, the panel only grows at its end. At any other change the HUD
        // drops a click on Close that is under way, and the console prints all of the panel again.
        let coming = self.brain.live_turn().is_some_and(|(turn, _)| self.hud.shows_reply_of(turn));
        let both = self.hud.keeps_a_deep_answer() && !coming;
        if self.hud.sent.as_ref() == Some(&state) && self.hud.sent_both == both {
            return;
        }
        // Clone the larger panel only when there is a state to send.
        (self.hud.sent, self.hud.sent_both) = (Some(state.clone()), both);
        state.panel = self.hud.panel(both).map(HudPanel::Markdown);
        cx.push(TraceCtx::default(), Effect::Hud(Box::new(state)));
    }

    /// The user clicked or typed on the HUD. Whether it was their own hand (`physical`) counts for
    /// all that a program must not do in their name. A click of that kind which may be a program's
    /// does nothing, and the HUD says so, or the button would seem broken.
    pub(crate) fn clicked(&mut self, cx: &mut Cx<'_>, input: &HudInput, physical: bool) {
        match (input, physical) {
            (HudInput::DismissPanel, _) => {
                if self.hud.dismiss_panel() {
                    self.announcements.panel_notice(None);
                }
            }
            (HudInput::Mute, _) => self.set_mute(cx, true, false),
            (HudInput::Unmute { epoch }, true) => self.unmute_click(cx, MuteEpoch(*epoch)),
            (HudInput::Unmute { epoch }, false) => {
                self.hud.refused = Some(Refused::Unmute(MuteEpoch(*epoch)));
            }
            // The greyed words run as if they had been addressed.
            (HudInput::RunHeardLine { turn }, true) => {
                if let Some(words) = self.hud.take_greyed(*turn) {
                    self.typed(cx, &words, &TurnSource::Hud);
                }
            }
            (HudInput::RunHeardLine { turn }, false) => {
                self.hud.refused = Some(Refused::Heard(*turn));
            }
            (HudInput::Approve(id), true) => self.answers_by_hand(cx, *id, true, TurnSource::Hud),
            (HudInput::Deny(id), true) => self.answers_by_hand(cx, *id, false, TurnSource::Hud),
            (HudInput::Approve(id) | HudInput::Deny(id), false) => {
                self.hud.refused = Some(Refused::Answer(*id));
            }
            // The parts of the core that the others are for do not exist yet.
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests;
