//! Eileen without a speaker, for invariant 19 ([`super::questions`]). The one that plays her can go
//! at any moment, and a PC may have none. Then only the HUD can tell the user what she says:
//!
//! - She does not go on unheard: her speech is over once the device had its time to report where it
//!   stopped ([`STOP_WITHIN_MS`]).
//! - What she had not said by then is on the HUD's line, and what the brain still writes of that
//!   reply follows there. It stays until the user asks or tells her something newer, or she says it
//!   again. Once a speaker works, she may say something else too. Her question about paid credits
//!   she can ask again in fewer words, since the HUD has all of it in a place of its own. When the
//!   user says "go on", it may also take the place of what they could read on the line by then.
//! - News of a job waits for a speaker, whole if one went in the middle of it. Until then the HUD
//!   has it, on the line or in a row, and has it still beside what the user asks for next.
//!
//! That she tries to say an answer aloud all the same is a rule of [`super::questions`].

use eileen_contracts::core_io::PlaybackEvent;
use eileen_contracts::hud::HudState;
use eileen_contracts::ids::{JobId, SpeakId, TraceCtx, TurnId};

use super::credits::ASKS;
use super::says_something;

/// The longest that the core waits for the device to report where her speech stopped, ms.
pub(super) const STOP_WITHIN_MS: u64 = 100;

/// What she says about an answer that is on the HUD's panel, where it is without these words.
const PANEL_NOTICE: &str = "The answer is on the HUD.";

/// How she begins to say what the jobs of a call came to.
pub(super) const AFTER_A_CALL: &str = "During the call, ";

/// How many pieces of news wait at least: the core keeps four things to tell, and one of them can
/// be the notice about the panel, which goes with the speaker.
const NEWS_KEPT: usize = 3;

/// News may leave the HUD when the user has asked for something this many times beside it.
const ASKED_BESIDE_NEWS: u8 = 2;

/// What she says, from its beginning until it is over.
#[derive(Debug)]
struct Saying {
    speak: SpeakId,
    of: TraceCtx,
    /// It is news, which waited for a pause.
    news: bool,
    text: String,
    /// When the speaker went while she was on it, ms.
    lost_ms: Option<u64>,
    /// The user asked or told her something newer since.
    given_up: bool,
}

/// What a lost speaker left of something she was saying.
#[derive(Debug)]
struct Unheard {
    turn: Option<TurnId>,
    /// All that went to her voice.
    said: String,
    /// The end of it, which nobody heard.
    rest: String,
}

/// News that she has not told.
#[derive(Debug)]
struct News {
    /// None for what the jobs of a call came to.
    job: Option<JobId>,
    /// Some of its words, in small letters.
    words: String,
    /// How often the user has asked for something since.
    asked: u8,
}

impl News {
    /// Whether the HUD still has to have it.
    const fn waits(&self) -> bool {
        self.asked < ASKED_BESIDE_NEWS
    }
}

/// The speaker, as the core hears of it, and what it leaves to the HUD.
#[derive(Debug, Default)]
pub(super) struct Speaker {
    gone: bool,
    in_call: bool,
    saying: Option<Saying>,
    unheard: Option<Unheard>,
    /// The newest [`NEWS_KEPT`], the oldest first.
    news: Vec<News>,
    /// A job ended during a call, and she has not said how many did.
    counted: bool,
}

impl Speaker {
    /// Whether no speaker works: it went, and since then none came and none played anything.
    pub(super) const fn gone(&self) -> bool {
        self.gone
    }

    /// Follows a report of the device at `now_ms`. What she says is cut short only if nothing had
    /// stopped it before (`stopping`): what was left of it then was given up.
    pub(super) fn reports(&mut self, now_ms: u64, event: &PlaybackEvent, stopping: bool) {
        match event {
            PlaybackEvent::Stalled => {
                self.gone = true;
                if let Some(saying) = self.saying.as_mut().filter(|_| !stopping) {
                    saying.lost_ms.get_or_insert(now_ms);
                }
            }
            PlaybackEvent::Played { .. } | PlaybackEvent::DeviceChanged => self.gone = false,
            PlaybackEvent::Paused { .. }
            | PlaybackEvent::Stopped { .. }
            | PlaybackEvent::Drained { .. } => {}
        }
    }

    /// A call began or ended.
    pub(super) const fn call(&mut self, on: bool) {
        self.in_call = on;
    }

    /// The job of this name came to something. That is news, unless the HUD's panel has it
    /// (`shown`). After a call she says how many did, those included.
    pub(super) fn job_ended(&mut self, job: JobId, name: &str, shown: bool) {
        if self.in_call {
            self.counted = true;
        } else if !shown {
            self.waits(Some(job), name);
        }
    }

    fn waits(&mut self, job: Option<JobId>, words: &str) {
        if self.news.len() == NEWS_KEPT {
            self.news.remove(0);
        }
        self.news.push(News { job, words: words.to_lowercase(), asked: 0 });
    }

    /// The user asks or tells her something, and may read the news beside its answer.
    pub(super) fn asked(&mut self) {
        for news in self.news.iter_mut().filter(|_| self.gone) {
            news.asked = news.asked.saturating_add(1);
        }
    }

    /// What the user asked or told her takes the place of what she says or has left on the line.
    pub(super) fn gives_way(&mut self) {
        self.unheard = None;
        if let Some(saying) = &mut self.saying {
            saying.given_up = true;
        }
    }

    /// The user is told something for `turn`, which takes the place of what is left of another.
    pub(super) fn answered(&mut self, turn: TurnId) {
        self.unheard.take_if(|unheard| unheard.turn != Some(turn));
    }

    /// The user said "go on", and she says `words` then or the line has them. That is her question
    /// about paid credits when she has nothing else left.
    pub(super) fn goes_on_with(&mut self, words: &str) {
        self.unheard.take_if(|unheard| words.contains(ASKS) && !words.contains(&unheard.rest));
    }

    /// The brain gives the answer to `turn` anew, which takes the place of what is left of it.
    pub(super) fn starts_over(&mut self, turn: TurnId) {
        self.unheard.take_if(|unheard| unheard.turn == Some(turn));
    }

    /// The brain takes back what it wrote for `turn`.
    pub(super) fn takes_back(&mut self, turn: TurnId) {
        self.unheard.take_if(|unheard| unheard.turn == Some(turn));
        if let Some(saying) = self.saying.as_mut().filter(|saying| saying.of.turn == Some(turn)) {
            saying.given_up = true;
        }
    }

    /// She begins to say `speak`, which is about `of` and may be `news`.
    pub(super) fn begins(&mut self, speak: SpeakId, of: TraceCtx, news: bool) {
        if news {
            self.counted &= of.job.is_some();
            // What an earlier call came to may have left the HUD by now, and has the same words.
            let its = |news: &News| news.job == of.job;
            let waits = self.news.iter().position(|news| its(news) && news.waits());
            if let Some(told) = waits.or_else(|| self.news.iter().position(its)) {
                // She tells the oldest first, so those before it had no room to wait.
                self.news.drain(..=told);
            }
        }
        let text = String::new();
        self.saying = Some(Saying { speak, of, news, text, lost_ms: None, given_up: false });
    }

    /// `clauses` go to her voice, as a part of `speak`, which is about `of`.
    pub(super) fn says(&mut self, speak: SpeakId, of: TraceCtx, clauses: &[String]) {
        if self.saying.as_ref().is_none_or(|saying| saying.speak != speak) {
            self.begins(speak, of, false);
        }
        let Some(saying) = &mut self.saying else { return };
        for clause in clauses {
            saying.text.push_str(clause.trim());
            saying.text.push(' ');
        }
        let asks = saying.text.contains(ASKS);
        self.unheard.take_if(|unheard| {
            let again =
                saying.text.contains(&unheard.rest) || (asks && unheard.said.contains(ASKS));
            !self.gone || again
        });
    }

    /// `speak` is over, and the user heard its first `heard` characters. If the speaker went under
    /// it, the HUD has to have the rest from here on.
    pub(super) fn stopped(&mut self, speak: SpeakId, heard: u32) {
        let Some(saying) = self.saying.take_if(|saying| saying.speak == speak) else { return };
        let Saying { of, news, text, lost_ms: Some(_), given_up, .. } = saying else { return };
        let heard = usize::try_from(heard).unwrap_or(usize::MAX);
        let mut rest: String = text.chars().skip(heard).collect();
        if !says_something(&rest) {
            rest.clear();
        }
        if news && self.gone {
            // She tells it again from its beginning.
            let words = text.trim();
            if !rest.is_empty() && words != PANEL_NOTICE && self.news.len() < NEWS_KEPT {
                let words = words.to_lowercase();
                self.news.insert(0, News { job: of.job, words, asked: 0 });
            }
        } else if !given_up {
            // What was cut before its first word, such as a comma, is no loss.
            let rest = rest.trim_start_matches(|c: char| !c.is_alphanumeric()).trim_end();
            let rest = rest.to_owned();
            self.unheard = Some(Unheard { turn: of.turn, said: text, rest });
        }
    }

    /// All that went to her voice for `turn`, if the speaker went under it and the line has the
    /// rest.
    pub(super) fn cut_off(&self, turn: TurnId) -> Option<&str> {
        let unheard = self.unheard.as_ref().filter(|unheard| unheard.turn == Some(turn));
        unheard.map(|unheard| unheard.said.as_str())
    }

    /// Whether `words` are from what was being said when the speaker went or she was stopped.
    pub(super) fn was_saying(&self, words: &str) -> bool {
        self.saying.as_ref().is_some_and(|saying| saying.text.contains(words))
    }

    /// Whether the speaker left words that the line has to have.
    pub(super) fn left_words(&self) -> bool {
        self.unheard.as_ref().is_some_and(|unheard| !unheard.rest.is_empty())
    }

    /// What breaks a rule after the step at `now_ms`, with what the HUD shows then.
    pub(super) fn check(&mut self, now_ms: u64, hud: Option<&HudState>) -> Result<(), String> {
        if let Some(Saying { speak, lost_ms: Some(lost_ms), .. }) = &self.saying
            && now_ms > lost_ms.saturating_add(STOP_WITHIN_MS)
        {
            return Err(format!(
                "no speaker plays {speak} since {lost_ms} ms, and it is not over by {now_ms} ms"
            ));
        }
        let line = hud.and_then(|hud| hud.speaking.as_deref());
        if let Some(Unheard { rest, .. }) = &self.unheard
            && !line.unwrap_or_default().contains(rest)
        {
            return Err(format!("no speaker took {rest:?}, and the HUD's line is {line:?}"));
        }
        if !self.gone {
            return Ok(());
        }
        if self.counted && !self.in_call {
            self.counted = false;
            self.waits(None, AFTER_A_CALL);
        }
        let rows = || hud.into_iter().flat_map(|hud| &hud.jobs).filter_map(|row| row.line.as_ref());
        let has = |words: &str| {
            let mut shown = line.into_iter().chain(rows().map(|text| text.get().as_str()));
            shown.any(|text| text.to_lowercase().contains(words))
        };
        match self.news.iter().find(|news| news.waits() && !has(&news.words)) {
            Some(News { words, .. }) => {
                Err(format!("no speaker works, and the HUD does not have the news of {words:?}"))
            }
            None => Ok(()),
        }
    }
}
