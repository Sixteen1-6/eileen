//! The quiet before and after a clause, cut to the pause a person makes there.
//!
//! A voice model reads each clause as a text of its own: quiet, the words, quiet. Phonon's quiet
//! is 0.07 to 0.19 s before the words and 0.43 to 0.85 s after them, so two clauses stood about
//! 0.7 s apart, where the same voice, given both in one text, leaves 0.14 to 0.18 s at a comma and
//! 0.25 to 0.35 s between sentences (`docs/wp/WP4-voice.md`, `wp4/clause-pauses`). [`Edges`]
//! sits between the engine and the clause's channel and leaves as much as the clause's last mark
//! asks for, less the [`LEAD`] the next one keeps.
//!
//! - **Only quiet goes.** What no ear hears at any usual volume ([`LOUDEST_QUIET`]) and what is
//!   beyond the first and the last sound of the clause. Quiet between two words stays as the model
//!   made it, up to [`INSIDE_MAX`].
//! - **It never adds.** An engine that leaves less quiet than the pause keeps what it has.
//! - **What it costs.** Quiet is held until a sound follows or the clause ends, so it leaves a
//!   run later. The first run is held until it has [`START`] of sound, up to four frames more
//!   of the model's: the quiet before it gave a slow PC the time to make the next, and that is
//!   gone. The first word is heard sooner all the same, by the quiet it no longer waits for.
//! - **A clause that is quiet throughout** keeps a [`LEAD`] of it, so whoever counts its samples
//!   does not take it for one that was not spoken.
//!
//! # Prior art
//!
//! `RealtimeTTS` 0.8.10 (MIT) trims each sentence in `engines/base_engine.py`: windows under a
//! level at both ends, with a fade where it cut, from the engine's whole output; the pause after a
//! sentence or a comma is then silence the caller asks for, none by default. Taken: both ends, and
//! a pause by the last mark. Better here: it works on a stream and holds no word back, and since
//! nothing louder than a rounding error is cut, no fade is needed. Pipecat 1.19.0 and `LiveKit`
//! Agents 1.9.7 leave each sentence as the engine made it.

use crate::speaking::TAIL_MIN;

/// The loudest sample that is still quiet, 60 dB under full scale. Phonon's quiet stays under 13;
/// the breath of its softest "th" and "f" goes over it.
const LOUDEST_QUIET: u16 = 32;

/// The quiet kept before a clause's first sound, 30 ms: the soft start of an "h" or an "f".
const LEAD: usize = ms(30);

/// The least of a clause that leaves first, unless it is shorter.
const START: usize = ms(120);

/// The most quiet kept from one run to the next, so a model that falls silent for long does not
/// hold up the reply, nor fill the memory.
const INSIDE_MAX: usize = ms(1_000);

/// The pause after a sentence, from its last sound to the next clause's first.
const SENTENCE: usize = ms(300);
/// After a comma.
const COMMA: usize = ms(160);
/// After any other mark, and where a clause was cut without one.
const OTHER: usize = ms(200);

const _: () = assert!(
    COMMA - LEAD >= TAIL_MIN,
    "what is left after a clause is all its end needs, so no silence is added there"
);

/// `millis` in samples of 24 kHz.
const fn ms(millis: usize) -> usize {
    millis * 24
}

/// One clause's sound on its way out.
pub(crate) struct Edges {
    /// What has not left: the quiet after the last sound so far, or before the first one, or a
    /// first run that is too short yet.
    held: Vec<i16>,
    /// A sound has come.
    begun: bool,
    /// A sound has left.
    left: bool,
    /// How much of the quiet after the last sound is kept.
    after: usize,
}

impl Edges {
    /// For a clause that says `text`.
    pub(crate) fn of(text: &str) -> Self {
        let after = pause_after(text).saturating_sub(LEAD);
        Self { held: Vec::new(), begun: false, left: false, after }
    }

    /// Takes a run of the clause's sound, the `last` one or not, and gives what may be sent now.
    /// `None` when all of it waits for what follows, never for the last run.
    pub(crate) fn take(&mut self, run: &[i16], last: bool) -> Option<Vec<i16>> {
        let mut sound = std::mem::take(&mut self.held);
        sound.extend_from_slice(run);
        if !self.begun {
            let first = sound.iter().position(|sample| loud(*sample));
            self.begun = first.is_some();
            sound.drain(..first.unwrap_or(sound.len()).saturating_sub(LEAD));
        }
        let sounds = sound.iter().rposition(|sample| loud(*sample)).map_or(0, |at| at + 1);
        if last {
            sound.truncate(if self.begun { sounds + self.after } else { LEAD });
            return Some(sound);
        }
        sound.truncate(sounds + INSIDE_MAX);
        let leaves = if self.left || sounds >= START { sounds } else { 0 };
        self.held = sound.split_off(leaves);
        self.left |= leaves > 0;
        (leaves > 0).then_some(sound)
    }
}

/// Whether a sample is a sound.
const fn loud(sample: i16) -> bool {
    sample.unsigned_abs() > LOUDEST_QUIET
}

/// How long a person pauses after a clause that says `text`, in samples: by its last mark, past
/// what closes a quote or a bracket.
fn pause_after(text: &str) -> usize {
    let closes = |c: char| c.is_whitespace() || "\"'\u{201d}\u{2019}\u{bb})]}*_`".contains(c);
    match text.trim_end_matches(closes).chars().next_back() {
        Some('.' | '!' | '?' | '\u{2026}') => SENTENCE,
        Some(',') => COMMA,
        _ => OTHER,
    }
}

#[cfg(test)]
mod tests {
    use super::{COMMA, Edges, INSIDE_MAX, LEAD, OTHER, SENTENCE, START, ms, pause_after};

    /// What leaves of a clause that says `text`, whose sound comes in `runs`, run by run.
    fn leaves(text: &str, runs: &[Vec<i16>]) -> Vec<Option<Vec<i16>>> {
        let mut edges = Edges::of(text);
        let last = runs.len() - 1;
        runs.iter().enumerate().map(|(at, run)| edges.take(run, at == last)).collect()
    }

    /// Quiet, `sound` samples of sound and quiet again.
    fn clause(before: usize, sound: usize, after: usize) -> Vec<i16> {
        [vec![3; before], vec![900; sound], vec![-3; after]].concat()
    }

    #[test]
    fn two_clauses_stand_as_far_apart_as_the_mark_between_them_says() {
        for (text, pause) in [
            ("The capital of France is Paris,", COMMA),
            ("You won't need a jacket.", SENTENCE),
            ("Is it?", SENTENCE),
            ("\"It is late.\"", SENTENCE),
            ("(It is *late*!)", SENTENCE),
            ("Well\u{2026}", SENTENCE),
            ("Two things:", OTHER),
            ("I'd start with the login page", OTHER),
            ("", OTHER),
        ] {
            assert_eq!(pause_after(text), pause, "{text:?}");
            let sound = clause(ms(120), ms(500), ms(600));
            let [Some(left)] = &leaves(text, &[sound])[..] else { panic!("{text:?}") };
            let after = left.iter().rev().take_while(|s| **s == -3).count();
            let before = left.iter().take_while(|s| **s == 3).count();
            assert_eq!(after + before, pause, "{text:?}");
            assert_eq!(left.len(), pause + ms(500), "every sound of {text:?} is there");
        }
    }

    #[test]
    fn a_sound_leaves_with_its_run_and_the_quiet_after_it_waits() {
        let left = leaves(
            "One, two.",
            &[
                vec![0; ms(80)],
                clause(ms(40), ms(120), 0),
                clause(0, ms(30), ms(50)),
                vec![0; ms(80)],
                clause(ms(20), ms(60), ms(10)),
                vec![0; ms(600)],
            ],
        );
        let lengths: Vec<Option<usize>> =
            left.iter().map(|run| run.as_ref().map(Vec::len)).collect();
        assert_eq!(
            lengths,
            [
                None,
                Some(LEAD + ms(120)),
                Some(ms(30)),
                None,
                // The pause inside the clause is whole.
                Some(ms(50 + 80 + 20 + 60)),
                Some(SENTENCE - LEAD),
            ]
        );
    }

    #[test]
    fn the_first_run_that_leaves_is_long_enough_to_play_while_the_next_is_made() {
        let short = START - LEAD - 1;
        let runs = [clause(ms(190), short, 0), clause(0, 1, ms(80)), vec![0; ms(600)]];
        let lengths = |runs: &[Vec<i16>]| -> Vec<Option<usize>> {
            leaves("Yes.", runs).iter().map(|run| run.as_ref().map(Vec::len)).collect()
        };
        assert_eq!(lengths(&runs), [None, Some(START), Some(SENTENCE - LEAD)]);
        let whole = [clause(ms(190), short, 0), vec![0; ms(600)]];
        assert_eq!(lengths(&whole), [None, Some(LEAD + short + SENTENCE - LEAD)], "a short word");
    }

    /// The breath of a soft "f" is a sound, and the model's own hiss is not.
    #[test]
    fn a_soft_consonant_is_a_sound_and_what_is_softer_is_quiet() {
        let soft = |height: i16| [vec![height; ms(100)], vec![900; ms(300)]].concat();
        for (height, stays) in [(32, LEAD), (-32, LEAD), (33, ms(100)), (-33, ms(100))] {
            let [Some(left)] = &leaves("Five.", &[soft(height)])[..] else { panic!("{height}") };
            assert_eq!(left.len(), stays + ms(300), "{height}");
        }
    }

    #[test]
    fn a_clause_without_quiet_around_it_stays_as_it_is() {
        let sound = clause(0, ms(300), 0);
        assert_eq!(leaves("Yes.", std::slice::from_ref(&sound)), [Some(sound)]);
        let short = clause(ms(10), ms(300), ms(20));
        assert_eq!(leaves("Yes.", std::slice::from_ref(&short)), [Some(short)]);
        // Its last run has nothing left to bring, and still says that it is the last.
        assert_eq!(
            leaves("Yes.", &[vec![900; START], vec![]]),
            [Some(vec![900; START]), Some(vec![])]
        );
    }

    #[test]
    fn a_clause_that_is_quiet_throughout_is_still_a_clause() {
        let left = leaves("Hm.", &[vec![0; ms(80)], vec![0; ms(900)]]);
        assert_eq!(left, [None, Some(vec![0; LEAD])]);
    }

    #[test]
    fn a_model_that_falls_silent_holds_the_reply_up_for_no_longer_than_a_second() {
        // A first word that is too short to leave alone waits no longer either.
        for first in [ms(400), ms(100)] {
            let mut runs = vec![clause(0, first, 0)];
            runs.extend(std::iter::repeat_n(vec![0; ms(800)], 20));
            runs.push(clause(0, ms(100), ms(600)));
            let left: usize = leaves("One, two.", &runs).iter().flatten().map(Vec::len).sum();
            assert_eq!(left, first + INSIDE_MAX + ms(100) + SENTENCE - LEAD);
        }
    }

    #[test]
    fn what_leaves_is_the_same_however_the_sound_is_cut_into_runs() {
        let mut whole = vec![0; ms(130)];
        for (height, sound, quiet) in
            [(1_000, 3_000, 900), (1_001, 1, 700), (1_002, 7_000, 9_600), (1_003, 500, 12_000)]
        {
            whole.extend(std::iter::repeat_n(height, sound));
            whole.extend(std::iter::repeat_n(0, quiet));
        }
        let one = leaves("Yes.", std::slice::from_ref(&whole)).into_iter().flatten().flatten();
        let one: Vec<i16> = one.collect();
        assert_eq!(one.len(), whole.len() - (ms(130) - LEAD) - (12_000 - (SENTENCE - LEAD)));
        for size in [1, 7, 239, 240, 721, 1_680, 3_000, 3_001, 5_000, 20_000] {
            let runs: Vec<Vec<i16>> = whole.chunks(size).map(<[i16]>::to_vec).collect();
            let left = leaves("Yes.", &runs);
            assert!(left.last().is_some_and(Option::is_some), "the last run says so");
            let left: Vec<i16> = left.into_iter().flatten().flatten().collect();
            assert!(left == one, "in runs of {size}: {} samples for {}", left.len(), one.len());
        }
    }
}
