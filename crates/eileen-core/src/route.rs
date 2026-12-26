//! A finished utterance through the addressee gate and the router (BUILD.md section 2.2 steps 3
//! to 6): the gate decides whether it was meant for Eileen, the resolver says what it means, and
//! the core answers the safety and control commands and "what time is it" itself; every other
//! resolution goes to the brain.
//!
//! Unmuting is for the user's hands (section 3.3.3, after `UserInput`): an `eileen say` turn,
//! which is ambient (sections 2.3 and 2.12), may mute, stop and cancel but never unmute; the
//! refusal is routed with the reason `unmute_by_hand`, since nothing is spoken while muted. The
//! safety and control commands the minimal core does not run yet are answered with a sentence
//! and never reach the brain, which could otherwise claim to have done them (section 2.4,
//! precedence 1).

use std::collections::VecDeque;

use eileen_contracts::bus::{BusEvent, CancelSource, SpeakCause, TurnRoute};
use eileen_contracts::core_io::Earcon;
use eileen_contracts::ids::{MonoTime, Personal, TurnId};
use eileen_contracts::intent::{
    CoreCommand, FollowUp, LastTurnRefs, Resolution, ResolveCtx, ToolSource,
};
use eileen_contracts::jobs::{Depth, TurnAuthority, TurnSource};
use eileen_contracts::tools::brain::JobRef;

use crate::addressee::{self, Called, Decision, Facts, GoesOn, Stripped};
use crate::beside;
use crate::brain::PAID;
use crate::control::cancel_by;
use crate::speech::{AfterStop, Cut, LastSpoken, Owner};
use crate::turn::Verdict;
use crate::{Core, Cx, clock, turn_ctx};

/// What Eileen says to a safety or control command the minimal core does not run yet.
const NOT_BUILT: &str = "I can't do that yet.";

/// How an utterance that only calls Eileen by name is routed.
const CALLED: &str = "called";

/// How many ended speech turns the core remembers, so a repeated `EndOfTurn` is not routed
/// again.
const HANDLED_KEPT: usize = 8;

/// The speech turns already routed or retired, newest last, at most
/// `HANDLED_KEPT`.
#[derive(Debug, Default)]
pub(crate) struct Handled(VecDeque<TurnId>);

impl Handled {
    /// Whether `turn` was handled already.
    pub(crate) fn contains(&self, turn: TurnId) -> bool {
        self.0.contains(&turn)
    }

    /// Records `turn`; false when it was already handled.
    pub(crate) fn first_time(&mut self, turn: TurnId) -> bool {
        if self.0.contains(&turn) {
            return false;
        }
        if self.0.len() >= HANDLED_KEPT {
            self.0.pop_front();
        }
        self.0.push_back(turn);
        true
    }
}

/// Whether `resolution` is a safety or control command (section 2.4, precedence 1) that the
/// minimal core does not run yet.
const fn safety_not_built(resolution: &Resolution) -> bool {
    let Resolution::Command { command, .. } = resolution else { return false };
    matches!(
        command,
        CoreCommand::ThatWasForYou
            | CoreCommand::Undo
            | CoreCommand::UndoFact
            | CoreCommand::Forget(_)
            | CoreCommand::SomethingWentWrong
            | CoreCommand::SaveScenario
            | CoreCommand::StopRecording
            | CoreCommand::OffTheRecord(_)
            | CoreCommand::PauseAgents
    )
}

/// The commands the minimal core answers itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Fast {
    Mute,
    Unmute,
    Stop,
    Cancel(Option<JobRef>),
    GoOn,
    WhatTime,
}

impl Fast {
    /// The command a resolution names, when the minimal core answers it.
    pub(crate) fn of(resolution: &Resolution) -> Option<Self> {
        let Resolution::Command { command, .. } = resolution else { return None };
        if let CoreCommand::Cancel { job } = command {
            return Some(Self::Cancel(job.clone()));
        }
        let simple = [
            (CoreCommand::Mute, Self::Mute),
            (CoreCommand::Unmute, Self::Unmute),
            (CoreCommand::Stop, Self::Stop),
            (CoreCommand::GoOn, Self::GoOn),
            (CoreCommand::WhatTime, Self::WhatTime),
        ];
        simple.into_iter().find(|(known, _)| known == command).map(|(_, fast)| fast)
    }

    /// The command's name, for the bus and the spans.
    pub(crate) const fn name(&self) -> &'static str {
        match self {
            Self::Mute => "mute",
            Self::Unmute => "unmute",
            Self::Stop => "stop",
            Self::Cancel(_) => "cancel",
            Self::GoOn => "go_on",
            Self::WhatTime => "what_time",
        }
    }
}

/// Whether a resolution is a full match of a built-in command (rule 4): a core command, or a
/// grammar entry that is a plain tool call. Learned templates and phrasings are not.
pub(crate) const fn is_full_command(resolution: &Resolution) -> bool {
    matches!(
        resolution,
        Resolution::Command { .. } | Resolution::Tool { source: ToolSource::Grammar, .. }
    )
}

/// Whether a resolution is a command that needs no name, which is fewer of them `beside` other
/// audio.
fn is_command(resolution: &Resolution, beside: bool) -> bool {
    if beside { beside::needs_no_name(resolution) } else { is_full_command(resolution) }
}

/// Only routed turns reach the bus. Speech heard during a call stays out of the event log, and
/// so do an unsure turn's words until the brain takes them as meant for Eileen (section 2.12).
pub(crate) fn emit_routed(cx: &mut Cx<'_>, routed: Routed<'_>, route: TurnRoute, reason: &str) {
    let ctx = turn_ctx(routed.turn);
    cx.emit(ctx, BusEvent::TurnRouted { route, reason: reason.to_owned() });
    if !routed.during_call && !routed.decision.unsure() {
        cx.emit(ctx, BusEvent::Heard { text: Personal::new(routed.text.to_owned()) });
    }
}

/// An addressed turn on its way to the router.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Routed<'t> {
    pub(crate) turn: TurnId,
    pub(crate) text: &'t str,
    pub(crate) authority: TurnAuthority,
    /// Spoken while another app used the microphone. Never record its words.
    pub(crate) during_call: bool,
    /// Who a cancel asked for in the turn is recorded as, from the turn's source; `None` when
    /// the source cannot cancel.
    pub(crate) by: Option<CancelSource>,
    /// Why the gate let it through. The brain may still decide whether it was for Eileen.
    pub(crate) decision: Decision,
}

impl<'t> Routed<'t> {
    const fn new(
        turn: TurnId,
        text: &'t str,
        source: &TurnSource,
        decision: Decision,
        during_call: bool,
    ) -> Self {
        let authority = if matches!(source, TurnSource::Cli) {
            TurnAuthority::Ambient
        } else {
            TurnAuthority::Addressed
        };
        Self { turn, text, authority, during_call, by: cancel_by(source), decision }
    }
}

impl Core {
    /// An unmatched final has no reliable call or replay history. It must not close a
    /// different turn that is still being heard.
    pub(crate) fn end_of_turn(&mut self, cx: &mut Cx<'_>, turn: TurnId, text: &str) {
        if !self.handled.first_time(turn) || self.turns.hearing() != Some(turn) {
            return;
        }
        self.partial = None;
        if !self.turns.heard_during_call(turn) {
            // The ring replays in capture order. A confirmed live turn after release
            // puts all the call audio behind the replay cursor.
            self.replay_may_include_call = false;
        }
        self.beside.ended(turn);
        self.utterance(cx, turn, text, &TurnSource::Voice);
        self.turns.end_of_turn();
    }

    /// Text typed in Eileen's own UI, or sent from the command line, as a turn of its own.
    pub(crate) fn typed(&mut self, cx: &mut Cx<'_>, text: &str, source: &TurnSource) {
        let turn = TurnId::from_parts(cx.mint(), cx.random());
        self.utterance(cx, turn, text, source);
    }

    /// The assistant's name and the calibration's aliases for it.
    pub(crate) fn names(&self) -> Vec<String> {
        let mut names = vec![self.config.config.assistant.name.clone()];
        if let Some(calibration) = &self.config.calibration {
            names.extend(calibration.name_aliases.iter().map(|alias| alias.get().clone()));
        }
        names
    }

    /// What the resolver is told: the name, and what Eileen's own last turn mentioned.
    pub(crate) fn resolve_ctx(&self, now: MonoTime) -> ResolveCtx {
        let stopping = self.turns.stopping_text().map(|text| LastSpoken {
            at: now,
            words: addressee::content_words(&text),
            heard: text,
            job: self.current.as_ref().and_then(|current| current.job),
        });
        let last_turn = stopping.as_ref().or(self.last_spoken.as_ref()).map(|last| LastTurnRefs {
            age_ms: u32::try_from(now.0.saturating_sub(last.at.0) / 1_000_000).unwrap_or(u32::MAX),
            items: Vec::new(),
            job: last.job.map(JobRef::Id),
            apps: Vec::new(),
            files: Vec::new(),
            media: Vec::new(),
            content_words: last.words.clone(),
            topic: None,
        });
        ResolveCtx {
            focused_app: None,
            media_active: false,
            dictation: false,
            awaiting: None,
            assistant_name: self.config.config.assistant.name.clone(),
            monitors: 1,
            media_history: Vec::new(),
            last_turn,
        }
    }

    /// One utterance through the gate; an addressed one goes on to the router.
    fn utterance(&mut self, cx: &mut Cx<'_>, turn: TurnId, text: &str, source: &TurnSource) {
        let voice = matches!(source, TurnSource::Voice);
        let during_call = voice && self.turns.heard_during_call(turn);
        let mut named = addressee::strip_name(text, &self.names(), during_call);
        if during_call && !named.named() {
            return;
        }
        let held = (voice && !during_call && named.only_calls())
            .then(|| self.held_for_the_name(cx, turn))
            .flatten();
        // The name said alone is for the words that wait for the judge.
        let joined = held.map(|held| {
            named.rest = addressee::words(&held).join(" ");
            format!("{held} {text}")
        });
        let text = joined.as_deref().unwrap_or(text);
        let ctx = self.resolve_ctx(cx.now);
        let resolution = self.ports.resolver.resolve(&named.rest, &ctx);
        self.spans.open_turn(turn, source);
        if voice && !during_call && self.answers_her(cx, turn, text, &named) {
            return;
        }
        let after = self.goes_on(turn, &named);
        let decision = if voice {
            let beside = self.beside.during(turn);
            let talking = self.turns.speaking().is_some() || self.turns.waiting_for_stop();
            let facts = Facts {
                called: self.name_in(&named),
                in_window: !beside && (self.window.is_open(cx.now) || talking),
                command: is_command(&resolution, beside),
                after,
            };
            addressee::decide(facts, || self.follows_up(&named.rest, &ctx))
        } else {
            Decision::Typed
        };
        if !decision.addressed() {
            if !voice || !self.may_be_for_her(cx, turn, text, &named) {
                self.spans.addressee(turn, decision.name(), decision.reason());
                self.not_addressed(cx, turn, text.to_owned());
            }
            return;
        }
        self.let_held_go(cx);
        let routed = Routed::new(turn, text, source, decision, during_call);
        self.pass(cx, source, routed);
        let live = voice && !during_call;
        if live && named.only_calls() {
            self.called(cx, routed);
        } else {
            let unsure = decision.unsure();
            if !unsure {
                self.engaged(cx.now, turn, routed.authority);
            }
            let asked = self.route(cx, routed, &resolution);
            // Words that may be the room's are no request for more of them to go on with.
            let goes_on = after == Some(GoesOn::Request) && decision != Decision::Named;
            if asked && live && (goes_on || !unsure) {
                self.floor.asked(cx.now, goes_on);
            }
        }
        self.close_routed(turn);
    }

    /// `routed` passes the gate, on its way to the router.
    fn pass(&mut self, cx: &mut Cx<'_>, source: &TurnSource, routed: Routed<'_>) {
        let Routed { turn, authority, decision, .. } = routed;
        self.spans.addressee(turn, decision.name(), decision.reason());
        self.floor.over();
        cx.emit(turn_ctx(turn), BusEvent::TurnStarted { source: source.clone(), authority });
        // The rest of an answer is only for after words that the brain may ignore.
        let of = self.cut.take().map(|cut| cut.of).or_else(|| self.answering());
        self.cut = of.filter(|_| decision.unsure()).map(|of| Cut { by: turn, of });
        if !routed.during_call {
            self.keep_taken(cx.now, source, routed);
        }
    }

    /// Spoken words without the name go to the brain all the same, which has the last word on whether
    /// they were for Eileen (`judge`). Turns that make a command only together go there too: what may
    /// be the room's runs none.
    pub(crate) fn take_unnamed(
        &mut self,
        cx: &mut Cx<'_>,
        turn: TurnId,
        text: &str,
        decision: Decision,
    ) {
        let said = addressee::words(text).join(" ");
        let resolution = self.ports.resolver.resolve(&said, &self.resolve_ctx(cx.now));
        let depth = if let Resolution::Brain { depth, .. } = resolution { depth } else { None };
        let routed = Routed::new(turn, text, &TurnSource::Voice, decision, false);
        self.pass(cx, &TurnSource::Voice, routed);
        self.route_to_brain(cx, routed, depth);
        self.close_routed(turn);
    }

    /// `turn` was not for Eileen as far as she knows: its `words` show greyed, and what she was
    /// saying goes on. On the HUD only, never on the bus (section 2.8, rule 6). What is said during a
    /// call without the name never comes this far.
    pub(crate) fn not_addressed(&mut self, cx: &mut Cx<'_>, turn: TurnId, words: String) {
        if !self.turns.barge_in() {
            self.finish_answer(cx, turn);
        } else if self.turns.hearing().is_none_or(|hearing| hearing == turn) {
            self.resolve_barge_in(cx, Verdict::Resume);
        }
        self.grey_words(cx, turn, Some(words));
        self.spans.close_turn_if_done(turn);
    }

    /// Whether the spoken `turn` only answers what she says: an "uh-huh" in the middle of it, or
    /// the yes or no to her question about paid credits.
    fn answers_her(&mut self, cx: &mut Cx<'_>, turn: TurnId, text: &str, said: &Stripped) -> bool {
        let resumes = addressee::is_backchannel(&said.rest) || self.answers_too_early(&said.rest);
        if self.turns.barge_in() && !said.named() && resumes {
            self.spans.addressee(turn, Decision::Greyed.name(), "backchannel");
            self.resolve_barge_in(cx, Verdict::Resume);
            self.spans.close_turn_if_done(turn);
            return true;
        }
        let routed = Routed::new(turn, text, &TurnSource::Voice, Decision::Window, false);
        let answers = self.answers_aloud(cx, routed, &said.rest, said.named());
        if answers {
            self.floor.over();
            self.let_held_go(cx);
            self.close_routed(turn);
        }
        answers
    }

    /// `turn` was routed, and is over unless it waits for what she is saying to stop.
    pub(crate) fn close_routed(&mut self, turn: TurnId) {
        if self.after_stop.as_ref().is_none_or(|next| next.turn() != turn) {
            self.spans.close_turn_if_done(turn);
        }
    }

    /// What `turn` goes on with, if it says something. A backchannel is no more of a request, and
    /// neither is what the microphone picked up of her answer. While questions wait for the yes to
    /// paid credits, only one that waits is gone on with.
    fn goes_on(&self, turn: TurnId, said: &Stripped) -> Option<GoesOn> {
        let says = !said.rest.is_empty() && !addressee::is_backchannel(&said.rest);
        let asks = !self.brain_waits() || self.brain.waiting_authority().is_some();
        let may = |what: &GoesOn| says && (asks || *what == GoesOn::Call);
        let after = self.floor.before(turn).filter(may)?;
        let hers = self.floor.answered().then(|| {
            let ended = || self.last_spoken.as_ref().map(|last| last.heard.clone());
            self.turns.said_so_far().or_else(ended).unwrap_or_default()
        });
        hers.is_none_or(|hers| !addressee::is_echo(&said.rest, &hers)).then_some(after)
    }

    /// How `said` calls Eileen. Whether words that only sound like her name do, the brain would
    /// say, and it is not asked before the user's yes to paid credits. Her question in the place of
    /// its answer could take a word to somebody else for that yes.
    fn name_in(&self, said: &Stripped) -> Called {
        if said.called == Called::Near && self.brain_waits() { Called::No } else { said.called }
    }

    /// Whether `said` may be a follow-up, which the brain would say too.
    fn follows_up(&self, said: &str, ctx: &ResolveCtx) -> bool {
        !self.brain_waits() && !matches!(self.ports.resolver.follow_up(said, ctx), FollowUp::None)
    }

    /// Eileen says the rest of the answer that the turn `by` cut, if it did, since that turn was not
    /// for her. While somebody talks she waits for the end of that turn, which may be for her.
    pub(crate) fn finish_answer(&mut self, cx: &mut Cx<'_>, by: TurnId) {
        let Some(cut) = self.cut.take_if(|cut| cut.by == by) else { return };
        if let Some(talking) = self.turns.hearing().filter(|talking| *talking != by) {
            self.cut = Some(Cut { by: talking, ..cut });
        } else if self.after_stop.is_none() {
            if self.turns.waiting_for_stop() {
                self.after_stop = Some(AfterStop::Finish { turn: cut.of });
            } else {
                self.says_rest(cx, cut.of, false);
            }
        }
    }

    /// Only the name was said, so there is nothing to ask the brain. Eileen stops talking and
    /// answers with the earcon, and what the user says next is for her. A reply that has not
    /// begun comes as it would have, and what they asked last stays the topic.
    fn called(&mut self, cx: &mut Cx<'_>, routed: Routed<'_>) {
        emit_routed(cx, routed, TurnRoute::FastPath, CALLED);
        self.spans.router(routed.turn, "fast_path", CALLED);
        if self.turns.speaking().is_some() || self.turns.waiting_for_stop() {
            self.drop_reply(cx);
            self.stop_speaking(cx, true);
        }
        let mut out = Vec::new();
        self.turns.earcon(Earcon::Routed, &mut out);
        self.apply(cx, out);
        self.window.addressed(cx.now);
        self.floor.called(cx.now, self.config.config.conversation.follow_up_s);
    }

    /// The user addresses Eileen with `turn`: the conversation window stays open for longer, and
    /// the turn is the current topic.
    pub(crate) fn engaged(&mut self, now: MonoTime, turn: TurnId, authority: TurnAuthority) {
        self.engaged_beside(now, turn, authority, self.news_on_the_hud());
    }

    /// The same for a turn that the user began when this much news was on the HUD
    /// ([`Self::news_on_the_hud`]).
    pub(crate) fn engaged_beside(
        &mut self,
        now: MonoTime,
        turn: TurnId,
        authority: TurnAuthority,
        news: u64,
    ) {
        self.window.addressed(now);
        self.credits.goes_on();
        if matches!(authority, TurnAuthority::Addressed) {
            // With none on the HUD at the time, the question was not asked beside any.
            if self.no_speaker && news > 0 {
                self.announcements.asked(self.hud.answered(), news);
            }
            self.hud.asked(turn, now);
        }
    }

    /// How much news had come, all told, if the HUD has what still waits of it.
    pub(crate) const fn news_on_the_hud(&self) -> u64 {
        if self.no_speaker { self.announcements.came() } else { 0 }
    }

    /// The fast path for the commands the minimal core answers, a sentence for the safety
    /// commands it does not run yet, and the brain for the rest: true for a request to the brain,
    /// though it may wait for the user's yes to paid credits.
    fn route(&mut self, cx: &mut Cx<'_>, routed: Routed<'_>, resolution: &Resolution) -> bool {
        if let Some(fast) = Fast::of(resolution) {
            self.fast_path(cx, routed, fast);
            false
        } else if safety_not_built(resolution) {
            self.not_built(cx, routed);
            false
        } else {
            let depth =
                if let Resolution::Brain { depth, .. } = resolution { *depth } else { None };
            self.route_to_brain(cx, routed, depth);
            true
        }
    }

    /// A command the turn may not give is routed under its refusal's name and changes nothing,
    /// not even the reply in flight: an ambient turn cannot unmute, and a turn whose source is
    /// not the user cannot cancel.
    fn fast_path(&mut self, cx: &mut Cx<'_>, routed: Routed<'_>, fast: Fast) {
        let refused = match fast {
            Fast::Unmute if routed.authority == TurnAuthority::Ambient => Some("unmute_by_hand"),
            Fast::Cancel(_) if routed.by.is_none() => Some("cancel_by_user_only"),
            Fast::Mute
            | Fast::Unmute
            | Fast::Stop
            | Fast::Cancel(_)
            | Fast::GoOn
            | Fast::WhatTime => None,
        };
        let name = refused.unwrap_or_else(|| fast.name());
        emit_routed(cx, routed, TurnRoute::FastPath, name);
        self.spans.router(routed.turn, "fast_path", name);
        self.spans.fast_path(routed.turn, name);
        if refused.is_some() {
            return;
        }
        // "Go on" replaces the reply in flight only when it has something to play instead.
        // Otherwise it urges that reply on, and the brain finishes it.
        let keeps_reply = match fast {
            Fast::Unmute => true,
            Fast::GoOn => !self.has_rest_to_play(routed.during_call),
            Fast::Mute | Fast::Stop | Fast::Cancel(_) | Fast::WhatTime => false,
        };
        if !keeps_reply {
            self.drop_reply(cx);
        }
        if matches!(fast, Fast::Stop | Fast::Cancel(_)) {
            self.give_up_rest();
        }
        match fast {
            Fast::Mute => self.set_mute(cx, true, routed.during_call),
            Fast::Unmute => self.set_mute(cx, false, routed.during_call),
            Fast::Stop => self.stop_speaking(cx, true),
            Fast::Cancel(job) => {
                self.stop_speaking(cx, true);
                if let Some(by) = routed.by {
                    self.cancel_spoken(cx, routed.turn, by, job.as_ref());
                }
            }
            Fast::GoOn if keeps_reply => {
                self.resolve_barge_in(cx, Verdict::Resume);
                // She does not talk over the answer that she listens for because of a program.
                let of_a_program = routed.authority == TurnAuthority::Ambient;
                if !(of_a_program && self.credits.listens(cx.now)) {
                    self.ask_again_aloud(cx, routed.turn, routed.during_call);
                }
            }
            Fast::GoOn => self.go_on(cx, routed.turn, routed.during_call),
            Fast::WhatTime => {
                self.stop_speaking(cx, true);
                let line = clock::spoken_time(cx.at, &self.config.local_time);
                self.say(cx, Owner::turn(routed.turn), SpeakCause::Reply, &line);
            }
        }
    }

    /// A safety or control command the minimal core does not run: said so, and the brain is
    /// not asked.
    fn not_built(&mut self, cx: &mut Cx<'_>, routed: Routed<'_>) {
        emit_routed(cx, routed, TurnRoute::FastPath, "not_built");
        self.spans.router(routed.turn, "fast_path", "not_built");
        self.drop_reply(cx);
        self.stop_speaking(cx, true);
        self.say(cx, Owner::turn(routed.turn), SpeakCause::Reply, NOT_BUILT);
    }

    /// The brain, with the depth the user's words set (an L1 override), if any.
    fn route_to_brain(&mut self, cx: &mut Cx<'_>, routed: Routed<'_>, depth: Option<Depth>) {
        if self.brain_waits() {
            emit_routed(cx, routed, TurnRoute::Clarify, PAID);
            self.spans.router(routed.turn, "clarify", "its answer would cost paid credits");
        } else {
            let reason = if routed.decision.unsure() { "addressee_unsure" } else { "brain" };
            emit_routed(cx, routed, TurnRoute::Brain, reason);
            self.spans.router(routed.turn, "brain", "not a core command");
        }
        self.stop_speaking(cx, true);
        self.send_brain_turn(cx, routed, depth);
    }

    /// Whether "go on" has something to play in place of the reply in flight: what the user did not
    /// hear of a reply that was stopped. While nobody can hear Eileen it has nothing to add when
    /// the reply in flight has begun on the HUD, nor, while she may not speak, when the HUD has that
    /// part already, where a mute or a call puts it with the end of its reply after it. With no
    /// speaker she tries, since one may be back unreported, and with none it comes back there. While
    /// a question of hers is open she tries with that instead, or she would never come to it.
    fn has_rest_to_play(&self, during_call: bool) -> bool {
        let rest = self.turns.rest();
        let silent = during_call || !self.can_speak();
        let on_hud = if self.brain.reply_begun() {
            silent || self.no_speaker
        } else {
            (silent || self.no_speaker && self.credits.asks())
                && rest.is_some_and(|rest| self.hud.line_has(rest))
        };
        !on_hud && (self.turns.waiting_for_stop() || rest.is_some())
    }

    /// "Go on" after a stop: the part the user did not hear is spoken again. Asked during a call,
    /// the part goes to the HUD even when the stop report arrives after the call has ended. A part
    /// that was only shown is still to be said, once Eileen can speak, and so is the end of the
    /// reply that came on the HUD after it. With no such part, her open question comes again. It
    /// does not take the place of one that the stop report has just brought on the HUD.
    pub(crate) fn go_on(&mut self, cx: &mut Cx<'_>, turn: TurnId, during_call: bool) {
        if self.turns.waiting_for_stop() {
            self.after_stop = Some(AfterStop::GoOn { turn, during_call });
        } else if !self.says_rest(cx, turn, during_call) && self.turns.rest().is_none() {
            self.ask_again_aloud(cx, turn, during_call);
        }
    }

    /// Says what the user did not hear of a reply that was stopped, and tells whether there was
    /// something.
    pub(crate) fn says_rest(&mut self, cx: &mut Cx<'_>, turn: TurnId, during_call: bool) -> bool {
        let left = self.turns.rest().filter(|_| self.has_rest_to_play(during_call));
        let Some(rest) = left.map(str::to_owned) else { return false };
        if during_call {
            self.hud.show(Owner::turn(turn), &rest);
        } else {
            let rest = self.hud.line_with(&rest).map_or(rest, str::to_owned);
            self.say(cx, Owner::turn(turn), SpeakCause::Reply, &rest);
        }
        true
    }

    /// The barge-in timer fired: a pause is decided from the latest partial transcript. A stop
    /// ends the reply in flight at once, since a mute would bring its next words on the HUD.
    pub(crate) fn barge_in_deadline(&mut self, cx: &mut Cx<'_>) {
        let mut out = Vec::new();
        if self.turns.barge_in_deadline(&mut out) {
            let (verdict, unsure) = self.verdict_from_partial(cx.now);
            if verdict == Verdict::Stop
                && let Some(speak) = self.turns.speaking()
            {
                self.cut = unsure.zip(self.answering()).map(|(by, of)| Cut { by, of });
                self.brain_reply_stopped(speak);
            }
            self.turns.resolve_barge_in(verdict, &mut out);
        }
        self.apply(cx, out);
    }

    /// Within 600 ms of a pause: an addressed partial (the name, a near miss of it with more
    /// words after it, more of what was just said to her, a full command, a follow-up)
    /// stops Eileen, except "go on"; a backchannel, unaddressed speech or nothing heard resumes.
    /// With a stop comes the turn, if its words so far may yet turn out not to be for her.
    fn verdict_from_partial(&self, now: MonoTime) -> (Verdict, Option<TurnId>) {
        const RESUME: (Verdict, Option<TurnId>) = (Verdict::Resume, None);
        let Some((turn, text)) = &self.partial else { return RESUME };
        let named = addressee::strip_name(text, &self.names(), false);
        let resumes = addressee::is_backchannel(&named.rest) || self.answers_too_early(&named.rest);
        if !named.named() && resumes {
            return RESUME;
        }
        let ctx = self.resolve_ctx(now);
        let resolution = self.ports.resolver.resolve(&named.rest, &ctx);
        if Fast::of(&resolution) == Some(Fast::GoOn) {
            return RESUME;
        }
        let beside = self.beside.during(*turn);
        if named.named() || is_command(&resolution, beside) {
            return (Verdict::Stop, None);
        }
        let maybe = self.name_in(&named) == Called::Near
            || self.goes_on(*turn, &named).is_some()
            || (!beside && self.follows_up(&named.rest, &ctx));
        if maybe { (Verdict::Stop, Some(*turn)) } else { RESUME }
    }
}
