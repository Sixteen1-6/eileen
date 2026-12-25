//! What no speaker takes of Eileen's words, for invariant 19 ([`super::questions`]): whether one
//! works, and what she had not said when it went.

use eileen_contracts::core_io::PlaybackEvent;
use eileen_contracts::ids::SpeakId;

use super::says_something;

/// What she says, from the `Speak` that brings it until her speech is over.
#[derive(Debug)]
struct Saying {
    speak: SpeakId,
    text: String,
    /// The speaker went while she was on it.
    cut: bool,
}

/// The speaker, as the core hears of it.
#[derive(Debug, Default)]
pub(super) struct Speaker {
    gone: bool,
    saying: Option<Saying>,
}

impl Speaker {
    /// Whether no speaker works: it went, and since then none came and none played anything.
    pub(super) const fn gone(&self) -> bool {
        self.gone
    }

    /// Follows a report of the device. What she says is cut short only if nothing had stopped it
    /// before (`stopping`): what was left of it then was given up.
    pub(super) fn reports(&mut self, event: &PlaybackEvent, stopping: bool) {
        match event {
            PlaybackEvent::Stalled => {
                self.gone = true;
                if let Some(saying) = self.saying.as_mut().filter(|_| !stopping) {
                    saying.cut = true;
                }
            }
            PlaybackEvent::Played { .. } | PlaybackEvent::DeviceChanged => self.gone = false,
            PlaybackEvent::Paused { .. }
            | PlaybackEvent::Stopped { .. }
            | PlaybackEvent::Drained { .. } => {}
        }
    }

    /// The user asked or told her something newer, which takes the place of what she says: what is
    /// left of it is given up, though its end is still to be reported.
    pub(super) const fn gives_way(&mut self) {
        if let Some(saying) = &mut self.saying {
            saying.cut = false;
        }
    }

    /// `clauses` go to her voice, as a part of `speak`.
    pub(super) fn says(&mut self, speak: SpeakId, clauses: &[String]) {
        self.saying.take_if(|saying| saying.speak != speak);
        let new = || Saying { speak, text: String::new(), cut: false };
        let text = &mut self.saying.get_or_insert_with(new).text;
        for clause in clauses {
            text.push_str(clause.trim());
            text.push(' ');
        }
    }

    /// `speak` is over, and the user heard its first `heard` characters: what is left of it, if the
    /// speaker went under it.
    pub(super) fn stopped(&mut self, speak: SpeakId, heard: u32) -> Option<String> {
        let Saying { text, cut, .. } = self.saying.take_if(|saying| saying.speak == speak)?;
        let heard = usize::try_from(heard).unwrap_or(usize::MAX);
        let rest: String = text.chars().skip(heard).collect();
        Some(rest.trim().to_owned()).filter(|rest| cut && says_something(rest))
    }
}
