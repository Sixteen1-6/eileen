//! The HUD state the minimal core assembles (BUILD.md sections 2.3, 3.3.6 and 6.3): the
//! microphone, the line Eileen shows when she cannot speak, a lookup hint and the deep answer
//! panel. Speech clears only the line. The state goes out only when it changed.

use eileen_contracts::bus::BusEvent;
use eileen_contracts::config::HudConfig;
use eileen_contracts::core_io::Effect;
use eileen_contracts::hud::{HudLayout, HudPanel, HudState, Indicators, MAX_LINE_BYTES};
use eileen_contracts::ids::{JobId, MonoTime, TraceCtx, TurnId, Untrusted};
use eileen_contracts::jobs::{Job, TurnAuthority};

use crate::speech::Owner;
use crate::{Core, Cx};

/// The HUD state's own version (section 3.3.6).
const STATE_VERSION: u16 = 1;

/// The longest line the HUD shows, in bytes. Model text has no bound, the whole state must fit
/// one line of the HUD pipe (`eileen_contracts::hud::MAX_LINE_BYTES`, 64 KiB), and the state is
/// sent again whenever the line grows, so the line stays far below that.
pub(crate) const LINE_MAX_BYTES: usize = 4 * 1024;

/// Reserve half the pipe line for the rest of the state, including up to 24 KiB for the
/// reply line after JSON escaping.
const ANSWER_MAX_BYTES: usize = MAX_LINE_BYTES / 2;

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

/// What the core keeps for the HUD.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Hud {
    /// What Eileen shows instead of saying.
    line: Option<String>,
    /// What the line belongs to: text is added only to a line of the same owner.
    owner: Owner,
    /// The line was cut at its limit and takes no more.
    full: bool,
    /// The current topic determines whether an answer stays on the screen alone.
    request: Option<Request>,
    /// The panel is independent of the fallback line for speech.
    answer: Option<Untrusted<String>>,
    /// One lookup hint beside the panel, independent of a reply still streaming in.
    hint: Option<String>,
    /// The state last sent without the panel. A panel change invalidates it.
    sent: Option<HudState>,
}

impl Hud {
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
        self.hint = Some(if found {
            format!("Also looked up {name}.")
        } else {
            format!("I couldn't find an answer for {name}.")
        });
    }

    /// The panel is left out of the cached state, so closing it must force a refresh.
    pub(crate) fn dismiss_panel(&mut self) {
        if self.answer.take().is_some() {
            self.sent = None;
        }
    }

    /// Keep the original Markdown, counting the bytes each character can take on the wire.
    pub(crate) fn show_answer(&mut self, text: &str) {
        self.hint = None;
        let mut room = ANSWER_MAX_BYTES.saturating_sub(CUT.len());
        let mut answer = String::new();
        for c in text.chars() {
            let bytes = match c {
                '\0'..='\x1f' => 6,
                '\\' | '"' => 2,
                _ => c.len_utf8(),
            };
            let Some(left) = room.checked_sub(bytes) else {
                answer.push_str(CUT);
                break;
            };
            room = left;
            answer.push(c);
        }
        let panel = Some(Untrusted::new(answer));
        if self.answer != panel {
            self.answer = panel;
            self.sent = None;
        }
    }

    /// Shows `text` as a new line belonging to `owner`; empty text changes nothing.
    pub(crate) fn show(&mut self, owner: Owner, text: &str) {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        self.line = None;
        self.owner = owner;
        self.full = false;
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

    /// Puts `text` in front of the line when it belongs to `owner`, and shows it as a new line
    /// otherwise.
    pub(crate) fn lead(&mut self, owner: Owner, text: &str) {
        match self.line.take() {
            Some(old) if self.owner == owner => {
                self.show(owner, text);
                self.push(&old);
            }
            old => {
                self.line = old;
                self.show(owner, text);
            }
        }
    }

    /// Adds `text` after a space, cutting the line at its limit on a character boundary.
    fn push(&mut self, text: &str) {
        if self.full {
            return;
        }
        let line = self.line.get_or_insert_with(String::new);
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(text);
        if line.len() > LINE_MAX_BYTES {
            let mut end = LINE_MAX_BYTES.saturating_sub(CUT.len());
            while !line.is_char_boundary(end) {
                end = end.saturating_sub(1);
            }
            line.truncate(end);
            let kept = line.trim_end().len();
            line.truncate(kept);
            line.push_str(CUT);
            self.full = true;
        }
    }

    /// Clears the line: Eileen speaks aloud again.
    pub(crate) fn clear(&mut self) {
        self.line = None;
        self.full = false;
    }

    /// The line, for tests.
    #[cfg(test)]
    pub(crate) fn line(&self) -> Option<&str> {
        self.line.as_deref()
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
    /// After every step: sends the HUD state when it changed.
    pub(crate) fn refresh_hud(&mut self, cx: &mut Cx<'_>) {
        // Follow addressed requests from both routes, including fast commands. The caller
        // may reuse the output vector, so look only at events emitted by this step.
        let added = usize::try_from(cx.seq.saturating_sub(self.seq)).unwrap_or_default();
        for effect in cx.effects.iter().rev().take(added) {
            if let Effect::Emit(BusEvent::TurnStarted {
                authority: TurnAuthority::Addressed, ..
            }) = &effect.body
                && let Some(turn) = effect.ctx.turn
            {
                self.hud.request = Some(Request { turn, at: cx.now, job: None });
                break;
            }
        }
        let mut state = HudState {
            v: STATE_VERSION,
            layout: layout(self.config.config.hud),
            mic: self.mic_state(),
            conversation: None,
            heard: None,
            speaking: self.hud.line.clone(),
            jobs: Vec::new(),
            approvals: Vec::new(),
            intent: None,
            input_lock: None,
            lease: None,
            watch: None,
            panel: None,
            suggestions: self.hud.hint.iter().cloned().collect(),
            first_run: None,
            indicators: Indicators::default(),
        };
        if self.hud.sent.as_ref() == Some(&state) {
            return;
        }
        // Clone the larger panel only when there is a state to send.
        self.hud.sent = Some(state.clone());
        state.panel = self.hud.answer.clone().map(HudPanel::Markdown);
        cx.push(TraceCtx::default(), Effect::Hud(Box::new(state)));
    }
}

#[cfg(test)]
mod tests;
