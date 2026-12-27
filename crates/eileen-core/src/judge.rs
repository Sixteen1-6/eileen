//! Speech without the name (BUILD.md section 2.8, "Speech without the name", decision D113): what
//! rules 1 to 5 leave undecided is held for a moment while a small model in the speech process, the
//! judge, says whether it was meant for Eileen. After a no the words are greyed and never leave the
//! computer. After a yes or a not sure they go to the brain marked `[addressee: unsure]`, which may
//! still ignore them (`brain::unsure`).
//!
//! Only the newest request counts. A turn that ends while words are held joins them under its own
//! ID, and an answer for any other ID is dropped. An answer that does not come in time is a not sure,
//! and a judge that is late too often gets a minute's rest, in which the name is needed.
//!
//! The judge also reads the last few lines before the words. They are kept in memory only, and only
//! while it can be asked, so a computer without it keeps none.
//!
//! Not here yet: the brake while the user's bypass mode is on, since `eileen run` has no such mode
//! yet, and the level that the voice is measured against when there is no calibration (rule 5).

use std::collections::VecDeque;

use eileen_contracts::config::UnnamedSpeech;
use eileen_contracts::core_io::Effect;
use eileen_contracts::hud::JudgeGap;
use eileen_contracts::ids::{MonoTime, Personal, TurnId};
use eileen_contracts::jobs::TurnSource;
use eileen_contracts::speech::{
    JUDGE_CHARS, JUDGE_LINES, JudgeState, Judgement, SaidBefore, SaidBy, SpeechCmd,
};

use crate::addressee::{self, Decision, Stripped};
use crate::route::Routed;
use crate::{Core, Cx, TimerKind, turn_ctx};

/// How long held words wait for the judge's answer, ns.
pub(crate) const WAIT_NS: u64 = 600_000_000;
/// The most turns that are judged together.
const TURNS_MAX: u8 = 3;
/// How long before the words a line may have been said, ns.
const BEFORE_NS: u64 = 60_000_000_000;
/// How long after she said it a turn that repeats her may be her own voice, ns.
const ECHO_NS: u64 = 5_000_000_000;
/// The latest answers that count towards a rest, and how many of them may not be late.
const ANSWERS: usize = 10;
const LATE_MAX: usize = 3;
/// How long the judge rests after that, ns.
const REST_NS: u64 = 60_000_000_000;
/// After this many turns in a row that the judge let through and the brain ignored, only a yes goes
/// on, for this long.
const IGNORED_MAX: u8 = 5;
const ONLY_YES_NS: u64 = 600_000_000_000;

/// What the core knows of the judge, and the words that wait for it.
#[derive(Debug, Default)]
pub(crate) struct Judge {
    /// What the speech process said last; `None` until it did.
    state: Option<JudgeState>,
    /// The turn being heard, or the last one.
    heard: Option<Heard>,
    held: Option<Held>,
    /// The lines said last, the oldest first, at most [`JUDGE_LINES`].
    lines: VecDeque<Line>,
    /// Whether each of the last answers was late, at most [`ANSWERS`].
    answers: VecDeque<bool>,
    rests_until: Option<MonoTime>,
    /// How many judged turns in a row the brain has ignored.
    ignored: u8,
    only_yes_until: Option<MonoTime>,
}

/// How a turn was heard.
#[derive(Debug, Clone, Copy)]
struct Heard {
    turn: TurnId,
    began: MonoTime,
    /// None of it came from the speech ring.
    live: bool,
    /// Its speech was quieter than the user is when they talk to Eileen.
    quiet: bool,
}

/// Words that wait for the judge.
#[derive(Debug)]
struct Held {
    /// The newest turn in them, which the judge was asked about.
    turn: TurnId,
    words: String,
    turns: u8,
    /// When the first turn in them began, and the last one ended.
    began: MonoTime,
    ended: MonoTime,
    quiet: bool,
}

/// Something said lately.
#[derive(Debug)]
struct Line {
    turn: Option<TurnId>,
    by: SaidBy,
    text: String,
    at: MonoTime,
}

/// The last [`JUDGE_CHARS`] characters of `text`.
fn tail(text: &str) -> &str {
    let start = text.char_indices().rev().nth(JUDGE_CHARS - 1).map_or(0, |(at, _)| at);
    text.get(start..).unwrap_or(text)
}

impl Judge {
    /// `turn` starts, or goes on after a pause, `replayed` from the speech ring or live.
    pub(crate) fn hears(&mut self, turn: TurnId, replayed: bool, now: MonoTime) {
        match self.heard.as_mut().filter(|heard| heard.turn == turn) {
            Some(heard) => heard.live &= !replayed,
            None => {
                self.heard = Some(Heard { turn, began: now, live: !replayed, quiet: false });
            }
        }
    }

    /// Whether words wait for its answer.
    pub(crate) const fn holds(&self) -> bool {
        self.held.is_some()
    }

    /// The brain gets the words of `old`, which it has not answered, as part of `turn`: they are for
    /// the same person.
    pub(crate) fn joined(&mut self, old: TurnId, turn: TurnId) {
        for line in self.lines.iter_mut().filter(|line| line.turn == Some(old)) {
            line.turn = Some(turn);
        }
    }

    /// `turn` was meant for Eileen, and `judged` if the brain said so of words that the judge had let
    /// through.
    pub(crate) fn was_for_eileen(&mut self, turn: TurnId, judged: bool) {
        for line in self.lines.iter_mut().filter(|line| line.turn == Some(turn)) {
            line.by = SaidBy::ToEileen;
        }
        if judged {
            self.ignored = 0;
            self.only_yes_until = None;
        }
    }

    /// The brain ignored a turn that the judge had let through.
    pub(crate) const fn was_ignored(&mut self, now: MonoTime) {
        self.ignored = self.ignored.saturating_add(1);
        if self.ignored >= IGNORED_MAX {
            self.only_yes_until = Some(MonoTime(now.0.saturating_add(ONLY_YES_NS)));
        }
    }

    /// Counts an answer that came, or was `late`. Too many late ones start a rest until the instant
    /// returned.
    fn answered(&mut self, now: MonoTime, late: bool) -> Option<MonoTime> {
        if self.answers.len() >= ANSWERS {
            self.answers.pop_front();
        }
        self.answers.push_back(late);
        if self.answers.iter().filter(|late| **late).count() < LATE_MAX {
            return None;
        }
        self.answers.clear();
        self.lines.clear();
        self.rests_until = Some(MonoTime(now.0.saturating_add(REST_NS)));
        self.rests_until
    }
}

impl Core {
    /// Whether the judge can be asked now.
    fn judges(&self) -> bool {
        self.config.config.conversation.unnamed == UnnamedSpeech::Judge
            && self.judge.state == Some(JudgeState::Ready)
            && self.judge.rests_until.is_none()
            && !self.turns.muted()
    }

    /// Why the name is needed even in quiet, for the screen; `None` while it is not.
    pub(crate) fn name_needed(&self) -> Option<JudgeGap> {
        match self.config.config.conversation.unnamed {
            UnnamedSpeech::Window => Some(JudgeGap::TurnedOff),
            UnnamedSpeech::Brain | UnnamedSpeech::Judge if self.brain_waits() => {
                Some(JudgeGap::Credits)
            }
            UnnamedSpeech::Brain => None,
            UnnamedSpeech::Judge => match self.judge.state {
                None => Some(JudgeGap::Unknown),
                Some(JudgeState::Ready) => self.judge.rests_until.map(|_| JudgeGap::Late),
                Some(JudgeState::FilesMissing) => Some(JudgeGap::FilesMissing),
                Some(JudgeState::NotLoaded) => Some(JudgeGap::NotLoaded),
            },
        }
    }

    /// The speech process says whether the judge can be asked. Words already held keep their time.
    pub(crate) fn judge_state(&mut self, state: JudgeState) {
        self.judge.state = Some(state);
        if !self.judges() {
            self.judge.lines.clear();
        }
    }

    /// The speech process went down, and starts without the judge.
    pub(crate) fn judge_lost(&mut self, cx: &mut Cx<'_>) {
        self.let_held_go(cx);
        self.timers.cancel(cx, TimerKind::Judge);
        self.judge.state = None;
        self.judge.rests_until = None;
        self.judge.answers.clear();
        self.judge.lines.clear();
    }

    /// The user muted Eileen: nothing said before counts for what is said after.
    pub(crate) fn judge_muted(&mut self, cx: &mut Cx<'_>) {
        self.let_held_go(cx);
        self.judge.lines.clear();
    }

    /// The speech level of `turn`, which has ended. Without a calibration nothing is quiet.
    pub(crate) fn judge_level(&mut self, turn: TurnId, level_db: i16) {
        let margin = i16::from(self.config.config.conversation.level_margin_db);
        let quiet = self
            .config
            .calibration
            .as_ref()
            .is_some_and(|voice| level_db < voice.level_ref_db.saturating_sub(margin));
        if let Some(heard) = self.judge.heard.as_mut().filter(|heard| heard.turn == turn) {
            heard.quiet = quiet;
        }
    }

    /// Whether `turn` was heard live and in quiet, so that its words may be kept for the judge.
    fn heard_in_quiet(&self, turn: TurnId) -> Option<Heard> {
        self.judge
            .heard
            .filter(|heard| heard.turn == turn && heard.live && !self.beside.during(turn))
    }

    /// `turn` has the words `text` and nothing that says whom they were for. Tells whether they may
    /// be for Eileen all the same, and then holds them for the judge or gives them to the brain.
    pub(crate) fn may_be_for_her(
        &mut self,
        cx: &mut Cx<'_>,
        turn: TurnId,
        text: &str,
        said: &Stripped,
    ) -> bool {
        let Some(heard) = self.heard_in_quiet(turn) else { return false };
        let says = !said.rest.is_empty() && !addressee::is_backchannel(&said.rest);
        if !says || self.brain_waits() || self.is_her_voice(cx.now, &said.rest) {
            return false;
        }
        match self.config.config.conversation.unnamed {
            UnnamedSpeech::Judge if self.judges() => self.ask_judge(cx, heard, text),
            UnnamedSpeech::Judge | UnnamedSpeech::Window => return false,
            UnnamedSpeech::Brain => self.take_unnamed(cx, turn, text, Decision::Unjudged),
        }
        true
    }

    /// Whether `said` is mostly what she says now, or said a moment ago, in her order.
    fn is_her_voice(&self, now: MonoTime, said: &str) -> bool {
        let last = || {
            let last = self.last_spoken.as_ref()?;
            (now.0.saturating_sub(last.at.0) < ECHO_NS).then(|| last.heard.clone())
        };
        self.turns.said_so_far().or_else(last).is_some_and(|hers| addressee::is_echo(said, &hers))
    }

    /// Asks the judge about the words of `heard`, together with those that it has not answered yet.
    fn ask_judge(&mut self, cx: &mut Cx<'_>, heard: Heard, text: &str) {
        let Heard { turn, began, quiet, .. } = heard;
        if let Some(full) = self.judge.held.take_if(|held| held.turns >= TURNS_MAX) {
            self.judged_as(cx, full, Judgement::Unsure);
        }
        let words = text.to_owned();
        let mut held = Held { turn, words, turns: 1, began, ended: cx.now, quiet };
        if let Some(old) = self.judge.held.take() {
            self.join(old.turn, turn);
            held.words = format!("{} {text}", old.words);
            held.turns = old.turns.saturating_add(1);
            held.began = old.began;
            held.quiet |= old.quiet;
        }
        let ask = SpeechCmd::Judge {
            turn,
            said: Personal::new(tail(&held.words).to_owned()),
            before: self.said_before(held.began),
        };
        self.judge.held = Some(held);
        cx.push(turn_ctx(turn), Effect::Speech(ask));
        self.timers.set(cx, TimerKind::Judge, MonoTime(cx.now.0.saturating_add(WAIT_NS)));
    }

    /// The words of the turn `old` go on as part of the turn `new`.
    fn join(&mut self, old: TurnId, new: TurnId) {
        self.spans.addressee(old, "joined", "the next turn ended before it was judged");
        self.spans.close_turn_if_done(old);
        if let Some(cut) = self.cut.as_mut().filter(|cut| cut.by == old) {
            cut.by = new;
        }
    }

    /// The lines of the minute before `began`, the last one what she says now.
    fn said_before(&self, began: MonoTime) -> Vec<SaidBefore> {
        let ago = |line: &Line| began.0.saturating_sub(line.at.0);
        let lines = self.judge.lines.iter().filter(|line| ago(line) <= BEFORE_NS);
        let mut before: Vec<SaidBefore> = lines
            .map(|line| SaidBefore {
                by: line.by,
                text: Personal::new(line.text.clone()),
                ms_ago: u32::try_from(ago(line) / 1_000_000).unwrap_or(u32::MAX),
            })
            .collect();
        if let Some(now) = self.turns.said_so_far().filter(|now| !now.is_empty()) {
            let text = Personal::new(tail(&now).to_owned());
            before.push(SaidBefore { by: SaidBy::Eileen, text, ms_ago: 0 });
        }
        let over = before.len().saturating_sub(JUDGE_LINES);
        before.drain(..over);
        before
    }

    /// Keeps `text`, said `at` as part of `turn`, for the judge to read before later words.
    pub(crate) fn keep_line(&mut self, turn: Option<TurnId>, by: SaidBy, text: &str, at: MonoTime) {
        if !self.judges() || self.beside.playing() || text.trim().is_empty() {
            return;
        }
        let lines = &mut self.judge.lines;
        lines.retain(|line| at.0.saturating_sub(line.at.0) <= BEFORE_NS);
        if lines.len() >= JUDGE_LINES {
            lines.pop_front();
        }
        lines.push_back(Line { turn, by, text: tail(text).to_owned(), at });
    }

    /// Keeps the words of `routed`, which passed the gate, if they came from the user. Whether an
    /// unsure turn was for Eileen comes later ([`Judge::was_for_eileen`]).
    pub(crate) fn keep_taken(&mut self, now: MonoTime, source: &TurnSource, routed: Routed<'_>) {
        let Routed { turn, text, decision, .. } = routed;
        // A judged turn was heard in quiet, though another may have begun since.
        let heard = matches!(source, TurnSource::Voice)
            && (decision.judged() || self.heard_in_quiet(turn).is_some());
        if heard || matches!(source, TurnSource::Typed) {
            let by = if decision.unsure() { SaidBy::Someone } else { SaidBy::ToEileen };
            self.keep_line(Some(turn), by, text, now);
        }
    }

    /// The judge answers. An answer for words that wait no more changes nothing.
    pub(crate) fn judged(&mut self, cx: &mut Cx<'_>, turn: TurnId, verdict: Judgement) {
        let Some(held) = self.judge.held.take_if(|held| held.turn == turn) else { return };
        self.timers.cancel(cx, TimerKind::Judge);
        self.judge.answered(cx.now, false);
        self.judged_as(cx, held, verdict);
    }

    /// The judge's timer fired: its answer is late, or its rest is over.
    pub(crate) fn judge_timer(&mut self, cx: &mut Cx<'_>) {
        self.judge.rests_until = None;
        let Some(held) = self.judge.held.take() else { return };
        let rests = self.judge.answered(cx.now, true);
        self.judged_as(cx, held, Judgement::Unsure);
        if let Some(until) = rests {
            self.timers.set(cx, TimerKind::Judge, until);
        }
    }

    /// What becomes of held words after `verdict`.
    fn judged_as(&mut self, cx: &mut Cx<'_>, held: Held, verdict: Judgement) {
        let decision = match verdict {
            Judgement::Yes if !self.brain_waits() => Decision::JudgeYes,
            Judgement::Unsure if !self.brain_waits() && !self.only_a_yes(cx.now, &held) => {
                Decision::JudgeUnsure
            }
            Judgement::Yes | Judgement::Unsure => Decision::Greyed,
            Judgement::No => Decision::JudgeNo,
        };
        if decision.addressed() {
            self.take_unnamed(cx, held.turn, &held.words, decision);
        } else {
            self.not_for_her(cx, held, decision);
        }
    }

    /// Held words are greyed with `decision`, and what she was saying goes on.
    fn not_for_her(&mut self, cx: &mut Cx<'_>, held: Held, decision: Decision) {
        self.spans.addressee(held.turn, decision.name(), decision.reason());
        self.keep_line(Some(held.turn), SaidBy::Someone, &held.words, held.ended);
        self.not_addressed(cx, held.turn, held.words);
    }

    /// Whether a not sure is not enough for `held`.
    fn only_a_yes(&self, now: MonoTime, held: &Held) -> bool {
        held.quiet
            || self.answer_is_due()
            || self.judge.only_yes_until.is_some_and(|until| now < until)
    }

    /// Something else was said to Eileen, or she can hear nothing now: words that wait for the judge
    /// are greyed.
    pub(crate) fn let_held_go(&mut self, cx: &mut Cx<'_>) {
        let Some(held) = self.judge.held.take() else { return };
        self.timers.cancel(cx, TimerKind::Judge);
        let decision = Decision::Greyed;
        self.spans.addressee(held.turn, decision.name(), "something else came before its answer");
        self.keep_line(Some(held.turn), SaidBy::Someone, &held.words, held.ended);
        self.grey_words(cx, held.turn, Some(held.words));
        self.spans.close_turn_if_done(held.turn);
    }

    /// Other audio begins: from now on the name is needed, for words that wait too.
    pub(crate) fn held_beside(&mut self, cx: &mut Cx<'_>) {
        if let Some(held) = self.judge.held.take() {
            self.timers.cancel(cx, TimerKind::Judge);
            self.not_for_her(cx, held, Decision::Greyed);
        }
    }

    /// Another app takes the microphone. Words from just before it may be the call's first ones, so
    /// nothing shows or keeps them.
    pub(crate) fn judge_in_call(&mut self, cx: &mut Cx<'_>) {
        self.judge.lines.clear();
        if let Some(held) = self.judge.held.take() {
            self.timers.cancel(cx, TimerKind::Judge);
            self.spans.addressee(held.turn, "dropped", "a call began");
            self.spans.close_turn_if_done(held.turn);
        }
    }

    /// The words that wait for the judge, for the name said alone in `turn` right after them.
    pub(crate) fn held_for_the_name(&mut self, cx: &mut Cx<'_>, turn: TurnId) -> Option<String> {
        let held = self.judge.held.take()?;
        self.timers.cancel(cx, TimerKind::Judge);
        self.join(held.turn, turn);
        Some(held.words)
    }
}
