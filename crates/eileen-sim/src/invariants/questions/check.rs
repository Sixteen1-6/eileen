//! What invariant 19 looks at after each step, over what [`QuestionWatch`] followed in it.

use eileen_contracts::core_io::Input;

use super::{
    ASKED_WITHIN_MS, Asked, CUE, QuestionWatch, Routed, Step, TRYING, cause, is_waiting, line_of,
    panel_of, words,
};
use crate::invariants::Violation;
use crate::invariants::service::trying;
use crate::parts::Due;

impl QuestionWatch {
    /// Invariant 19 after the step at `now_ms`: `waiting` lists the turns whose `brain.turn` span
    /// is open, and `due` holds what the simulated parts have still to send.
    pub(crate) fn check(
        &mut self,
        now_ms: u64,
        waiting: &[String],
        due: &Due,
    ) -> Result<(), Violation> {
        let step = std::mem::take(&mut self.step);
        let holds = self.holds(now_ms, &step, waiting, due);
        holds.map_err(|detail| Violation::new(Self::N, Self::NAME, detail))
    }

    fn holds(
        &mut self,
        now_ms: u64,
        step: &Step,
        waiting: &[String],
        due: &Due,
    ) -> Result<(), String> {
        let panel = self.hud.as_ref().and_then(panel_of);
        if let Some(asked) = &mut self.asked {
            if step.sent {
                asked.panel_before = panel.map(str::to_owned);
            } else if asked.panel_before.as_deref() != panel {
                asked.panel_before = None;
            }
        }
        self.ends(now_ms, step)?;
        if let Some((wrong, turn)) = step.wrong {
            return Err(format!("the answer to {turn} {wrong}: {:?}", step.words));
        }
        self.nothing_is_left(step)?;
        if let Some(turn) = step.unspoken {
            return Err(format!("the HUD's line has an answer to {turn} that she did not say"));
        }
        self.is_taken(step)?;
        if step.goes_on
            && let Some(line) = self.hud.as_ref().and_then(line_of)
        {
            self.speaker.goes_on_with(line);
        }
        self.speaker.check(now_ms, self.hud.as_ref())?;
        self.is_asked(step, waiting, due)?;
        self.says_it_is_tried(now_ms)?;
        match self.routed {
            Some(Routed { turn, at_ms, .. }) if now_ms > at_ms.saturating_add(ASKED_WITHIN_MS) => {
                Err(format!("{turn} was for the brain at {at_ms} ms and not asked by {now_ms} ms"))
            }
            Some(_) | None => Ok(()),
        }
    }

    /// The question that ended in the step got an answer or the reason why there is none, in time.
    fn ends(&mut self, now_ms: u64, step: &Step) -> Result<(), String> {
        let line = self.hud.as_ref().and_then(line_of);
        // Taken back for no other question or command: the core gave up on it.
        let given_up = step.taken_back.as_ref().filter(|asked| !step.replaces(asked));
        if let Some(Asked { turn, calls, .. }) = given_up
            && !calls.are_over(now_ms)
        {
            return Err(format!(
                "{turn} was taken back from the brain for nothing else at {now_ms} ms: {calls:?}"
            ));
        }
        let Some(ended) = step.ended.as_ref().or(given_up) else { return Ok(()) };
        let turn = ended.turn;
        let there = ended.unsure && line.is_some_and(|line| ended.is_told_by(line))
            || self.hud.as_ref().and_then(panel_of).is_some_and(|p| ended.is_shown_by_older(p));
        // The first answer was, and the second had nothing to tell.
        let first_only = ended.messages.any_lost() && !ended.has_an_answer();
        if !ended.told && !there && !first_only {
            return Err(format!("the brain is done with {turn} and the user was told nothing"));
        }
        if ended.calls.are_late(now_ms) {
            return Err(format!("{turn} still waited at {now_ms} ms: {:?}", ended.calls));
        }
        let gave_up = given_up.is_some() || (step.failed && ended.calls.are_given_up());
        let spoken = if gave_up { ended.whole_sentences() } else { ended.spoken() };
        if let Some(said) = self.speaker.cut_off(turn)
            && let Some(more) = spoken.strip_prefix(&words(said.lines()))
            && !words(line.unwrap_or_default().lines()).contains(more.trim())
        {
            return Err(format!(
                "no speaker took the answer to {turn}, and {more:?} did not follow on the line"
            ));
        }
        let Some(problem) = ended.calls.problem().filter(|_| gave_up) else { return Ok(()) };
        let known = self.outage.is_some_and(|outage| outage.is_known(problem));
        if let Some(wrong) = step.misses(ended, problem, known) {
            return Err(format!("{turn} {wrong} {:?}", step.words));
        }
        if let Some(outage) = self.outage.as_mut().filter(|_| step.words.contains(cause(problem))) {
            outage.tells(problem);
        }
        Ok(())
    }

    /// Nothing is told any more of a message that came anew.
    fn nothing_is_left(&self, step: &Step) -> Result<(), String> {
        let line = self.hud.as_ref().and_then(line_of);
        let panel = self.hud.as_ref().and_then(panel_of);
        for asked in self.asked.iter().chain(&step.ended).filter(|asked| !asked.is_stopped()) {
            let panel = panel.filter(|panel| !asked.is_older(panel));
            let shown = [Some(step.words.as_str()), line, panel].into_iter().flatten();
            let mut left = shown.filter_map(|shown| asked.messages.left_in(&asked.text, shown));
            if let Some(left) = left.next() {
                let turn = asked.turn;
                return Err(format!("the answer to {turn} came anew, and {left:?} is still told"));
            }
        }
        Ok(())
    }

    /// A question that the step routed to the brain got a sign that it was taken.
    fn is_taken(&mut self, step: &Step) -> Result<(), String> {
        let line = self.hud.as_ref().and_then(line_of);
        if let Some(turn) = step.taken.filter(|_| step.silent && step.earcon) {
            return Err(format!("she beeps at {turn}, which may be talk in the room"));
        }
        if let Some(turn) = step.taken
            && (self.speaker.gone() || !step.earcon)
        {
            let cued = line == Some(CUE);
            // How many jobs ended in a call may be all that the line has.
            let has_line = self.hud.as_ref().is_some_and(|hud| hud.speaking.is_some());
            let older_stays = step.unsure && step.earcon && has_line;
            let hers = line.is_some_and(|line| self.speaker.was_saying(line));
            let older_stays = older_stays && (!step.shown || (step.unsaid && !hers));
            if !cued && !older_stays && !step.silent {
                return Err(format!("{turn} was taken for the brain and nothing said so"));
            }
            if let Some(routed) = &mut self.routed {
                routed.cued = cued;
            }
        }
        if let (Some(routed), Some(_), Some(calls)) = (&mut self.routed, step.taken, step.calls) {
            routed.calls = calls;
        }
        Ok(())
    }

    /// The core waits for the question it sent last, whose end is on its way, and no older words
    /// came in the cue's place.
    fn is_asked(&self, step: &Step, waiting: &[String], due: &Due) -> Result<(), String> {
        let line = self.hud.as_ref().and_then(line_of);
        // For talk that may not be for Eileen, the words that nobody heard are worth more.
        let may_give_way = self.asked.as_ref().is_some_and(|asked| asked.unsure);
        let gives_way = may_give_way && self.speaker.left_words();
        if step.cued && !gives_way && line.is_some_and(|line| line != CUE) {
            return Err(format!("a question is asked with {line:?} in place of the cue"));
        }
        let asked = self.asked.as_ref().map(|asked| asked.turn.to_string());
        if !waiting.iter().eq(asked.iter()) {
            return Err(format!(
                "the core waits for {waiting:?}, and the brain was asked {asked:?}"
            ));
        }
        if step.sent
            && let Some(asked) = &self.asked
            && !due.any(|input| matches!(input, Input::Brain(event) if asked.ended_by(event)))
        {
            let Asked { turn, instance, .. } = asked;
            return Err(format!("{turn} went to brain process {instance}, which never ends it"));
        }
        Ok(())
    }

    /// The HUD says that the question's calls are tried again while they are, and no longer.
    fn says_it_is_tried(&self, now_ms: u64) -> Result<(), String> {
        let line = self.hud.as_ref().and_then(line_of);
        let mut trying_again = None;
        if let Some(asked @ Asked { turn, calls, .. }) = &self.asked {
            if calls.last_too_long(now_ms) {
                return Err(format!("{turn} still waits for an answer at {now_ms} ms: {calls:?}"));
            }
            let tries = calls.go_on() && !asked.is_stopped();
            trying_again = calls.problem().filter(|_| tries).map(trying);
            // Her own words are worth more, and may be older for talk that is not for Eileen.
            let words = asked.in_words || asked.unsure;
            let has_words = line.is_some_and(|line| words && !is_waiting(line));
            if trying_again.is_some() && line != trying_again && !has_words {
                return Err(format!("{line:?} does not say that {turn} is tried again: {calls:?}"));
            }
        }
        if line.is_some_and(|line| line.ends_with(TRYING)) && line != trying_again {
            return Err(format!("the HUD says {line:?}, and nothing is tried again for that"));
        }
        Ok(())
    }
}
