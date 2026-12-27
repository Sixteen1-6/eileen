//! Invariant 3 over the audio path (BUILD.md section 4.7): what the brain is told the user heard of
//! an utterance that was stopped, against the samples the device was handed. A watch over the
//! records of [`super::audio`], as the others there are.
//!
//! A device that is gone may never say where it stopped, so nobody knows how much of its last
//! samples was heard. What counts then lies between its last report and what it was handed.

use std::cmp::Ordering;

use eileen_contracts::bus::BusEvent;
use eileen_contracts::core_io::{Effect, Input, PlaybackEvent};
use eileen_contracts::harness::BrainCmd;
use eileen_contracts::ids::SpeakId;
use eileen_contracts::speech::{SpeechCmd, VoiceEvent};

use super::Violation;
use super::audio::{AudioEvent, AudioRecord};

/// What comes before the heard prefix in a brain turn's message, up to the closing quote at
/// the end of its line. `eileen-core`'s brain module writes it; the simulator's barge-in tests
/// read it from the real core's message, so a change of wording fails there first.
pub const HEARD_MARKER: &str = "[interrupted] they heard: \"";

/// Invariant 3 over a trace: what the brain is told the user heard of an interrupted
/// utterance, and the `heard_chars` of its `SpeakingStopped`, equal the text mapped from the
/// samples handed to the device: the clauses played in full, then the playing clause's
/// characters in proportion to its samples played (section 2.8, "What was heard").
pub fn heard_prefix_matches_playback(records: &[AudioRecord]) -> Result<(), Violation> {
    let mut watch = HeardWatch::default();
    for record in records {
        watch.see(&record.event)?;
    }
    Ok(())
}

/// One clause of the utterance on the floor, as invariant 3 follows it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Clause {
    text: String,
    /// Its samples, once the speech process reported it ready.
    samples: Option<u32>,
    /// Its samples handed to the device so far.
    handed: u32,
    /// How many of them the device last reported as played.
    reported: u32,
}

/// Invariant 3, record by record.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct HeardWatch {
    floor: Option<SpeakId>,
    clauses: Vec<Clause>,
    /// The device is gone since the utterance on the floor began.
    lost: bool,
    /// What the next brain turn must be told the user heard, after an interruption.
    owed: Option<String>,
}

impl HeardWatch {
    const N: u8 = 3;
    pub(crate) const NAME: &'static str = "heard_prefix_matches_playback";

    fn fail(detail: String) -> Result<(), Violation> {
        Err(Violation::new(Self::N, Self::NAME, detail))
    }

    /// Follows one record.
    pub fn see(&mut self, event: &AudioEvent) -> Result<(), Violation> {
        match event {
            AudioEvent::Effect(Effect::Emit(BusEvent::Speaking { speak, .. })) => {
                *self = Self { floor: Some(*speak), ..Self::default() };
            }
            AudioEvent::Effect(Effect::Speech(SpeechCmd::Speak { speak, clauses, .. }))
                if self.floor == Some(*speak) =>
            {
                self.clauses.extend(clauses.iter().map(|text| Clause {
                    text: text.clone(),
                    samples: None,
                    handed: 0,
                    reported: 0,
                }));
            }
            AudioEvent::Input(Input::Voice(VoiceEvent::ClauseReady {
                speak,
                clause,
                samples,
                ..
            })) if self.floor == Some(*speak) => {
                if let Some(entry) = self.clauses.get_mut(usize::from(*clause)) {
                    entry.samples = Some(*samples);
                }
            }
            AudioEvent::Callback(handed) => {
                for part in handed.iter().filter(|part| self.floor == Some(part.speak)) {
                    if let Some(entry) = self.clauses.get_mut(usize::from(part.clause)) {
                        entry.handed = entry.handed.saturating_add(part.samples);
                    }
                }
            }
            AudioEvent::Input(Input::Playback(event)) => self.report(event),
            AudioEvent::Effect(Effect::Emit(BusEvent::SpeakingStopped {
                speak,
                heard_chars,
                interrupted,
                ..
            })) if self.floor == Some(*speak) => {
                let handed = self.heard(|clause| clause.handed);
                let most = handed.chars().count();
                let reported = self.lost.then(|| self.heard(|clause| clause.reported));
                let least = reported.map_or(most, |text| text.chars().count());
                *self = Self::default();
                if *interrupted {
                    let count = usize::try_from(*heard_chars).unwrap_or(usize::MAX);
                    if !(least..=most).contains(&count) {
                        let from =
                            if least < most { format!("{least} to ") } else { String::new() };
                        return Self::fail(format!(
                            "{speak} stopped with {heard_chars} characters heard, and the \
                             samples handed to the device carry {from}{most}"
                        ));
                    }
                    let heard: String = handed.chars().take(count).collect();
                    self.owed = Some(heard).filter(|heard| !heard.is_empty());
                }
            }
            AudioEvent::Effect(Effect::Brain(BrainCmd::Turn { message, .. })) => {
                let told = told_heard(message);
                let owed = self.owed.take();
                if told != owed.as_deref() {
                    return Self::fail(format!(
                        "the brain was told the user heard {told:?}, and the samples handed to \
                         the device carry {owed:?}"
                    ));
                }
            }
            AudioEvent::Input(_) | AudioEvent::Effect(_) => {}
        }
        Ok(())
    }

    /// Follows what the device says of the utterance on the floor, or that it is gone.
    fn report(&mut self, event: &PlaybackEvent) {
        match event {
            PlaybackEvent::Played { speak, clause, samples_played }
            | PlaybackEvent::Paused { speak, clause, samples_played }
            | PlaybackEvent::Stopped { speak, clause, samples_played }
                if self.floor == Some(*speak) =>
            {
                if let Some(entry) = self.clauses.get_mut(usize::from(*clause)) {
                    entry.reported = *samples_played;
                }
            }
            PlaybackEvent::Stalled => self.lost = true,
            PlaybackEvent::Played { .. }
            | PlaybackEvent::Paused { .. }
            | PlaybackEvent::Stopped { .. }
            | PlaybackEvent::Drained { .. }
            | PlaybackEvent::DeviceChanged => {}
        }
    }

    /// The text mapped from the samples that `played` counts of each clause: the clauses before the
    /// one playing in full, then the playing clause's characters in proportion to its samples.
    fn heard(&self, played: impl Fn(&Clause) -> u32) -> String {
        let playing = self.clauses.iter().rposition(|clause| played(clause) > 0).unwrap_or(0);
        let mut pieces: Vec<String> = Vec::new();
        for (index, clause) in self.clauses.iter().enumerate() {
            match index.cmp(&playing) {
                Ordering::Less => pieces.push(clause.text.clone()),
                Ordering::Equal => {
                    let chars = clause.text.chars().count();
                    let cut = in_proportion(chars, played(clause), clause.samples);
                    pieces.push(clause.text.chars().take(cut).collect());
                }
                Ordering::Greater => break,
            }
        }
        join(&pieces)
    }
}

/// The heard prefix a brain turn's message carries, if any.
fn told_heard(message: &str) -> Option<&str> {
    let start = message.find(HEARD_MARKER)?.saturating_add(HEARD_MARKER.len());
    let line = message.get(start..)?.lines().next()?;
    let end = line.rfind('"')?;
    line.get(..end)
}

/// The characters of a clause of `chars` characters heard after `played` of its `total`
/// samples, in proportion to time.
fn in_proportion(chars: usize, played: u32, total: Option<u32>) -> usize {
    let Some(total) = total.filter(|total| *total > 0) else { return 0 };
    let chars = u64::try_from(chars).unwrap_or(u64::MAX);
    let heard = chars.saturating_mul(u64::from(played.min(total))) / u64::from(total);
    usize::try_from(heard).unwrap_or(usize::MAX)
}

/// The non-empty pieces, trimmed, joined with single spaces.
fn join(pieces: &[String]) -> String {
    let kept: Vec<&str> =
        pieces.iter().map(|piece| piece.trim()).filter(|piece| !piece.is_empty()).collect();
    kept.join(" ")
}
