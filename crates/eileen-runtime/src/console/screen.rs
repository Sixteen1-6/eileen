//! What the core would have on the screen, as the console tells it. [`Screen`] is the newest of
//! it, taken from the effects the core sends anyway: its HUD state (`Effect::Hud`), the only place
//! that says whether she loads, listens or is muted and holds the words that were not for her, and
//! the clauses the speech process gets (`Effect::Speech`), since `Speaking` on the bus carries only
//! an answer's first ones. [`Told`] is what of it the console has printed, so that only news is,
//! with how much of the last utterance was heard, from `SpeakingStopped` on the bus.

use std::borrow::Cow;
use std::collections::VecDeque;
use std::fmt;

use eileen_contracts::core_io::Effect;
use eileen_contracts::hud::{HudPanel, HudState, JudgeGap, MicState, MuteSeen};
use eileen_contracts::ids::{PressId, SpeakId, TurnId};
use eileen_contracts::speech::SpeechCmd;

use super::text::{fit, wrap};

/// The most bytes kept of one utterance, an hour of speech: past it the rest is not printed.
const MAX_SAID: usize = 64 * 1024;

/// The most routed turns kept, far more than are greyed within the HUD's 30 s.
const MAX_ROUTED: usize = 16;

/// The muted line when a key in this terminal unmutes: it names the key.
pub(crate) const MUTED_KEYS: &str = "muted: she hears nothing until you press m here";

/// Why words that the gate held back are shown to a user who asked for them.
const WITHOUT_HER_NAME: &str = "without her name";

/// The same, of words that went to the brain.
const TAKEN_AS_NOT_HERS: &str = "taken as not for her";

/// The same, where her name was not needed.
const LEFT_ALONE: &str = "left alone";

/// The microphone's line while the name is needed, so words without it get no answer.
const SAY_HER_NAME: &str = "listening: say her name, then what you want";

/// The same while the judge of speech without the name can be asked.
const JUST_TALK: &str = "listening: just talk to her. In a call or over a video, say her name";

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

    /// The core's mute as its last state shows it, with its number and the last press it took;
    /// `None` before the first state.
    pub(crate) fn mute(&self) -> Option<(MuteSeen, Option<PressId>)> {
        self.state.as_ref().map(|state| {
            let muted = state.mic == MicState::Muted;
            (MuteSeen { muted, epoch: state.mute.epoch }, state.mute.answers)
        })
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
    /// The utterance the bus said stopped, and how many of its characters were heard.
    heard: Option<(SpeakId, usize)>,
    /// The line, the panel and the hint she shows instead of saying them.
    line: Grown,
    panel: Grown,
    hint: Grown,
    /// Whether a key in this terminal mutes and unmutes, so the muted line names it.
    pub(super) keys: bool,
    /// Whether the user asked to see the words that were not for her, not only how many.
    pub(super) words: bool,
}

impl Told {
    /// `Speaking` came, and `text`, the first clauses of `speak`, is printed.
    pub(super) const fn started(&mut self, speak: SpeakId, text: &str) {
        self.said = Some((speak, text.len()));
    }

    /// `SpeakingStopped` came: of `speak`, `chars` characters were heard.
    pub(super) fn stopped(&mut self, speak: SpeakId, chars: u32) {
        self.heard = Some((speak, usize::try_from(chars).unwrap_or(usize::MAX)));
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
        // What of the utterance is printed as said, and how many of its last characters were not
        // heard, if the bus said yet: the end of it that then goes to the screen was sent to be
        // said and never was (section 2.8: speech down or silent, a mute).
        let said = match (&self.said, &screen.saying) {
            (Some((said, printed)), Some((saying, text))) if said == saying => {
                text.get(..*printed).map(squeezed).map(|said| {
                    let heard = self.heard.filter(|(heard, _)| heard == saying);
                    let unheard = heard.map(|(_, chars)| unheard(&said, chars));
                    (said, unheard)
                })
            }
            _ => None,
        };
        let unsaid = |text: &str| {
            said.as_ref().is_some_and(|(said, unheard)| made_no_sound(said, *unheard, text))
        };
        let Some(state) = &screen.state else { return lines };
        let gap = state.indicators.name_needed;
        let mic = Mic::of(&state.mic, gap);
        if self.mic.replace(mic) != Some(mic) {
            let (label, text) = mic.words(self.keys);
            lines.extend(wrap(label, &text));
        }
        if let Some(heard) = state.heard.as_ref().filter(|heard| heard.addressed == Some(false))
            && self.greyed.replace(heard.turn) != Some(heard.turn)
        {
            let why = if self.routed.contains(&heard.turn) {
                Why::Took
            } else if gap.is_none() {
                Why::LeftAlone
            } else {
                Why::NoName
            };
            let text = heard.text.get();
            if self.words {
                let why = match why {
                    Why::Took => TAKEN_AS_NOT_HERS,
                    Why::NoName => WITHOUT_HER_NAME,
                    Why::LeftAlone => LEFT_ALONE,
                };
                lines.extend(wrap("heard", &format!("{why}: {text}")));
            } else {
                lines.push(fit("heard", &nameless(text, why)));
            }
        }
        let panel = state.panel.as_ref().and_then(|panel| {
            if let HudPanel::Markdown(text) = panel { Some(text.get().as_str()) } else { None }
        });
        let hint = state.suggestions.join(" ");
        let now = state.speaking.as_deref();
        // A front that is unsaid goes before more of the reply that is not, never before words
        // already told as unsaid: those and it together would be more than was not heard.
        let old_unsaid = unsaid(&self.line.0);
        let led = |front: &str| now.is_some_and(unsaid) || (!old_unsaid && unsaid(front));
        let line = self.line.news_led(now, led);
        if !line.is_empty() && (unsaid(line) || now.is_some_and(unsaid)) {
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

/// Why she does not answer words that were not for her.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Why {
    /// They went to the brain, which took them as not meant for her.
    Took,
    /// The gate held them back for want of her name, which was needed.
    NoName,
    /// Her name was not needed in quiet: the judge said no, or it was not quiet.
    LeftAlone,
}

/// What the line about words that were not for her says: how many there were, why, and what to
/// do, never the words. The HUD shows those for 30 s and forgets them; a terminal keeps what it is
/// sent, and can be a file, and they are never written to one (BUILD.md section 2.12). The HUD's
/// copy of them is cut at 1 KiB and marked, and the mark is not counted.
fn nameless(text: &str, why: Why) -> String {
    let (text, more) = text.strip_suffix(HUD_CUT).map_or((text, ""), |text| (text, "+"));
    let count = text.split_whitespace().count();
    let words = if count == 1 && more.is_empty() { "word" } else { "words" };
    let why = match why {
        Why::Took => "she took as not meant for her: if they were, say her name first",
        Why::NoName => "without her name, so she does not answer: say her name first",
        Why::LeftAlone => "without her name, left alone: say her name if it was for her",
    };
    format!("{count}{more} {words} {why}")
}

/// Whether `text` can be what the core shows of `said` because it made no sound. Before the bus
/// says how much was heard, that is its end from a word on: all of it when no clause made a
/// sound, or the clauses speech never synthesized. After, it is whole words of `said` in their
/// order, the rest of a muted reply or the clauses that came back with no sound wherever they
/// were, and no more of it than the `unheard` characters.
fn made_no_sound(said: &str, unheard: Option<usize>, text: &str) -> bool {
    let text = squeezed(text);
    let Some(unheard) = unheard else {
        let front = said.strip_suffix(text.as_str());
        return !text.is_empty()
            && front.is_some_and(|front| front.is_empty() || front.ends_with(' '));
    };
    let mut words = said.split_whitespace();
    let words_of_said = text.split_whitespace().all(|word| words.any(|said| said == word));
    !text.is_empty() && text.chars().count() <= unheard && words_of_said
}

/// How many characters of `said` were not heard when `heard` were. A mute counts the heard letters
/// of the word it cut, but what goes to the screen starts at that word (`split_heard` in the core),
/// so the count starts there too.
fn unheard(said: &str, heard: usize) -> usize {
    let chars: Vec<char> = said.chars().collect();
    let mut start = heard.min(chars.len());
    if start < chars.len() {
        while start > 0 && chars.get(start - 1).is_some_and(|c| !c.is_whitespace()) {
            start -= 1;
        }
    }
    chars.len() - start
}

/// `text` with every run of white space one space, so that clauses joined two ways compare.
fn squeezed(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The microphone, as far as the console tells its states apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mic {
    Loading,
    /// With why the name is needed in quiet, if it is.
    Listening(Option<JudgeGap>),
    Muted,
    Dictating,
    Stopped,
}

impl Mic {
    const fn of(state: &MicState, name_needed: Option<JudgeGap>) -> Self {
        match state {
            MicState::LoadingSpeech => Self::Loading,
            // The level changes several times a second.
            MicState::Listening | MicState::Hearing { .. } => Self::Listening(name_needed),
            MicState::Muted => Self::Muted,
            MicState::Dictating { .. } => Self::Dictating,
            MicState::SpeechRestarting => Self::Stopped,
        }
    }

    /// The line's label and words; `keys` is whether a key in this terminal unmutes.
    fn words(self, keys: bool) -> (&'static str, Cow<'static, str>) {
        let (label, words) = match self {
            Self::Muted if keys => ("mic", MUTED_KEYS),
            Self::Loading => ("speech", "loading: she hears nothing until it is ready"),
            Self::Listening(None) => ("mic", JUST_TALK),
            Self::Listening(Some(gap)) => return ("mic", listening(gap)),
            Self::Muted => ("mic", "muted: she hears nothing until you unmute her"),
            Self::Dictating => ("mic", "dictating: what you say is typed, not answered"),
            Self::Stopped => ("speech", "stopped: she hears nothing until it runs again"),
        };
        (label, Cow::Borrowed(words))
    }
}

/// The microphone's line while the name is needed, with the reason on a row of its own where the
/// user would wonder: not while the judge may still load, nor when they turned it off.
fn listening(gap: JudgeGap) -> Cow<'static, str> {
    let why = match gap {
        JudgeGap::TurnedOff | JudgeGap::Unknown => return Cow::Borrowed(SAY_HER_NAME),
        JudgeGap::FilesMissing => "The small model that can do without it is not installed.",
        JudgeGap::NotLoaded => "The small model that can do without it did not load.",
        JudgeGap::NoRoom => "The small model that can do without it found no free memory.",
        JudgeGap::Late => "The small model that can do without it is too slow just now.",
        JudgeGap::Credits => {
            "Without it nothing is answered while she waits for a yes to paid credits."
        }
    };
    Cow::Owned(format!("{SAY_HER_NAME}.\n{why}"))
}

/// A text that grows on the screen, as it was last printed.
#[derive(Debug, Default)]
struct Grown(String);

impl Grown {
    /// What of `now` is not printed: the new end of a text that only grew, or all of another.
    fn news<'t>(&mut self, now: Option<&'t str>) -> &'t str {
        self.news_led(now, |_| false)
    }

    /// [`Grown::news`], and the new start of a text that grew in front where `led` says it is the
    /// unheard part of a reply, which the core puts before the rest (`Hud::lead`). Any other text
    /// that ends with the old one is another, and all of it is news.
    fn news_led<'t>(&mut self, now: Option<&'t str>, led: impl Fn(&str) -> bool) -> &'t str {
        let now = now.unwrap_or_default();
        let old = self.0.as_str();
        let news = now
            .strip_prefix(old)
            .or_else(|| now.strip_suffix(old).filter(|front| !old.is_empty() && led(front)))
            .unwrap_or(now);
        if !news.is_empty() || now.is_empty() {
            now.clone_into(&mut self.0);
        }
        news.trim()
    }
}
