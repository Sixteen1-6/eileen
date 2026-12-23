//! What the core would have on the screen, as the console tells it. [`Screen`] is the newest of
//! it, taken from the effects the core sends anyway: its HUD state (`Effect::Hud`), the only place
//! that says whether she loads, listens or is muted and holds the words that were not for her, and
//! the clauses the speech process gets (`Effect::Speech`), since `Speaking` on the bus carries only
//! an answer's first ones. [`Told`] is what of it the console has printed, so that only news is.

use std::collections::VecDeque;
use std::fmt;

use eileen_contracts::core_io::Effect;
use eileen_contracts::hud::{HudPanel, HudState, MicState};
use eileen_contracts::ids::{SpeakId, TurnId};
use eileen_contracts::speech::SpeechCmd;

use super::text::{fit, wrap};

/// The most bytes kept of one utterance, an hour of speech: past it the rest is not printed.
const MAX_SAID: usize = 64 * 1024;

/// The most routed turns kept, far more than are greyed within the HUD's 30 s.
const MAX_ROUTED: usize = 16;

/// How the core marks words it cut on the HUD (`hud.rs`).
const HUD_CUT: &str = " ...";

/// The newest the core wants shown and said. It holds one state and one utterance, so a console
/// that fell behind finds the newest and nothing piles up.
#[derive(Default)]
pub struct Screen {
    state: Option<Box<HudState>>,
    /// The utterance the speech process got last, with all its clauses so far.
    pub(super) saying: Option<(SpeakId, String)>,
}

/// Without what it holds: words that were not for Eileen must reach no log.
impl fmt::Debug for Screen {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Screen").field("state", &self.state.is_some()).finish_non_exhaustive()
    }
}

impl Screen {
    /// Takes what `effect` shows or says; whether it was one that does.
    pub fn see(&mut self, effect: &Effect) -> bool {
        if let Effect::Hud(state) = effect {
            self.state = Some(state.clone());
        } else if let Effect::Speech(SpeechCmd::Speak { speak, whole_line, .. }) = effect {
            match &mut self.saying {
                Some((saying, text)) if saying == speak => {
                    if text.len() < MAX_SAID {
                        text.push(' ');
                        text.push_str(whole_line);
                    }
                }
                Some(_) | None => self.saying = Some((*speak, whole_line.clone())),
            }
        } else {
            return false;
        }
        true
    }
}

/// What of the screen has been printed.
#[derive(Debug, Default)]
pub(super) struct Told {
    /// The line of the microphone's state.
    mic: Option<Mic>,
    /// The turn whose words were not for Eileen.
    greyed: Option<TurnId>,
    /// The newest turns the bus routed, so sent on although she was unsure of them.
    routed: VecDeque<TurnId>,
    /// The utterance the bus said she started, and how many bytes of it are printed.
    said: Option<(SpeakId, usize)>,
    /// The line, the panel and the hint she shows instead of saying them.
    line: Grown,
    panel: Grown,
    hint: Grown,
}

impl Told {
    /// `Speaking` came, and `text`, the first clauses of `speak`, is printed.
    pub(super) const fn started(&mut self, speak: SpeakId, text: &str) {
        self.said = Some((speak, text.len()));
    }

    /// The bus routed `turn`: if its words are greyed later, the brain took them as not for her.
    pub(super) fn routed(&mut self, turn: TurnId) {
        if self.routed.len() >= MAX_ROUTED {
            let _oldest = self.routed.pop_front();
        }
        self.routed.push_back(turn);
    }

    /// The lines for what `screen` has and the console has not printed.
    pub(super) fn news(&mut self, screen: &Screen) -> Vec<String> {
        let mut lines = Vec::new();
        if let (Some((said, printed)), Some((saying, text))) = (&mut self.said, &screen.saying)
            && said == saying
            && let Some(more) = text.get(*printed..).filter(|more| !more.is_empty())
        {
            lines.extend(wrap("says", more.trim_start()));
            *printed = text.len();
        }
        // What of the utterance is printed as said: what of it then goes to the screen was
        // sent to be said and never was (section 2.8: speech down or silent, a mute).
        let said = match (&self.said, &screen.saying) {
            (Some((said, printed)), Some((saying, text))) if said == saying => text.get(..*printed),
            _ => None,
        };
        let Some(state) = &screen.state else { return lines };
        let mic = Mic::of(&state.mic);
        if self.mic.replace(mic) != Some(mic) {
            let (label, text) = mic.words();
            lines.push(fit(label, text));
        }
        if let Some(heard) = state.heard.as_ref().filter(|heard| heard.addressed == Some(false))
            && self.greyed.replace(heard.turn) != Some(heard.turn)
        {
            let took = self.routed.contains(&heard.turn);
            lines.push(fit("heard", &nameless(heard.text.get(), took)));
        }
        let panel = state.panel.as_ref().and_then(|panel| {
            if let HudPanel::Markdown(text) = panel { Some(text.get().as_str()) } else { None }
        });
        let hint = state.suggestions.join(" ");
        let line = self.line.news(state.speaking.as_deref());
        if !line.is_empty() && said.is_some_and(|said| squeezed(said).contains(&squeezed(line))) {
            let count = line.split_whitespace().count();
            lines.push(fit("shows", &format!("{count} of the words above, not said aloud")));
        } else {
            lines.extend(wrap("shows", line));
        }
        lines.extend(wrap("shows", self.panel.news(panel)));
        lines.extend(wrap("shows", self.hint.news(Some(hint.as_str()))));
        lines
    }
}

/// What the line about words that were not for her says: how many there were, why, and what to
/// do, never the words. The HUD shows those for 30 s and forgets them; a terminal keeps what it is
/// sent, and can be a file, and they are never written to one (BUILD.md section 2.12). `took` is
/// whether they went to the brain, which took them as not meant for her; if not, the gate held
/// them back for want of her name. The HUD's copy of them is cut at 1 KiB and marked, and the mark
/// is not counted.
fn nameless(text: &str, took: bool) -> String {
    let (text, more) = text.strip_suffix(HUD_CUT).map_or((text, ""), |text| (text, "+"));
    let count = text.split_whitespace().count();
    let words = if count == 1 && more.is_empty() { "word" } else { "words" };
    if took {
        format!(
            "{count}{more} {words} she took as not meant for her: if they were, say her name first"
        )
    } else {
        format!(
            "{count}{more} {words} without her name, so she does not answer: say her name first"
        )
    }
}

/// `text` with every run of white space one space, so that clauses joined two ways compare.
fn squeezed(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The microphone, as far as the console tells its states apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mic {
    Loading,
    Listening,
    Muted,
    Dictating,
    Stopped,
}

impl Mic {
    const fn of(state: &MicState) -> Self {
        match state {
            MicState::LoadingSpeech => Self::Loading,
            // The level changes several times a second.
            MicState::Listening | MicState::Hearing { .. } => Self::Listening,
            MicState::Muted => Self::Muted,
            MicState::Dictating { .. } => Self::Dictating,
            MicState::SpeechRestarting => Self::Stopped,
        }
    }

    const fn words(self) -> (&'static str, &'static str) {
        match self {
            Self::Loading => ("speech", "loading: she hears nothing until it is ready"),
            Self::Listening => ("mic", "listening: say her name, then what you want"),
            Self::Muted => ("mic", "muted: she hears nothing until you unmute her"),
            Self::Dictating => ("mic", "dictating: what you say is typed, not answered"),
            Self::Stopped => ("speech", "stopped: she hears nothing until it runs again"),
        }
    }
}

/// A text that grows on the screen, as it was last printed.
#[derive(Debug, Default)]
struct Grown(String);

impl Grown {
    /// What of `now` is not printed: the new end of a text that only grew, the new start of one
    /// that grew in front (the core puts the unheard part of a reply before the rest), or all of
    /// another.
    fn news<'t>(&mut self, now: Option<&'t str>) -> &'t str {
        let now = now.unwrap_or_default();
        let old = self.0.as_str();
        let news = now
            .strip_prefix(old)
            .or_else(|| now.strip_suffix(old).filter(|_| !old.is_empty()))
            .unwrap_or(now);
        if !news.is_empty() || now.is_empty() {
            now.clone_into(&mut self.0);
        }
        news.trim()
    }
}
