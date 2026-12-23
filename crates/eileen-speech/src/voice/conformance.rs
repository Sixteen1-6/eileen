//! What every voice has to keep to, whatever makes its sound: [`check`] goes through the promises
//! of [`Synth::say`] with one engine, the scripted voice here and each real one in the tests of its
//! own module (with its model, so under `owner_pc::`).
//!
//! It reads no meaning into the sound, so it tells the order of two runs by their lengths and the
//! rate by how long the words take. It says nothing of how a voice sounds.
//!
//! **What it cannot tell.** From the pace of speech it finds a rate that is off by half or more (two
//! channels, 48 kHz, 12 kHz), not a near one: a 22.05 kHz model passed on as 24 kHz plays 9 % fast
//! and passes. And it sees that each run sets a hook on its stop, not that the hook ends the model
//! soon: a hook that does nothing passes. A real engine's own test asserts its model's rate and
//! times a stop in the middle of a long run.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use eileen_contracts::ids::{MonoTime, WallTime};
use eileen_contracts::speech::LanguageSupport;
use eileen_stdx::clock::Clock;

use crate::lane::Beat;
use crate::synth::{Clause, Stop, Synth, SynthError};

/// A long sentence and a short one: at 60 ids a run several runs, of which the last is a short
/// one, and at 200 ids fewer.
const WORDS: &str = "The build on the main branch has finished and every test in it passed, \
                     so the new version is ready for you to look at whenever you like. All good.";

/// The characters of a second of speech, slow and fast. A voice at half the rate, or one with two
/// channels, is slower than that, and one at 12 kHz faster; one at 22.05 kHz is not.
const PACE: std::ops::RangeInclusive<usize> = 9..=21;

/// Counts the calls into the model, which are the times [`Beat`] looks at its clock, and stops the
/// clause as one of them begins.
#[derive(Default)]
struct Watch {
    calls: AtomicUsize,
    stop_at: Mutex<Option<(usize, Stop)>>,
}

impl Clock for Watch {
    fn mono(&self) -> MonoTime {
        let call = self.calls.fetch_add(1, Ordering::Relaxed);
        let due = self.stop_at.lock().unwrap().take_if(|(at, _)| *at == call);
        if let Some((_, stop)) = due {
            stop.stop();
        }
        MonoTime(0)
    }

    fn wall(&self) -> WallTime {
        WallTime(0)
    }
}

/// What a voice made of a clause.
struct Heard {
    how: Result<(), SynthError>,
    /// Each run's sound, and whether it was called the last.
    runs: Vec<(Vec<i16>, bool)>,
    calls: usize,
    /// Each run that was heard of had set a hook on its stop, which is still there after it.
    hooked: bool,
}

impl Heard {
    fn samples(&self) -> usize {
        self.runs.iter().map(|(samples, _)| samples.len()).sum()
    }

    fn ends_well(&self) -> bool {
        self.how.is_ok()
            && self.runs.iter().rposition(|&(_, last)| last) == self.runs.len().checked_sub(1)
            && self.runs.iter().filter(|&&(_, last)| last).count() == 1
    }

    /// Cut short after `runs` runs, which is no failure and no end.
    fn cut_after(&self, runs: usize) -> bool {
        self.how.is_ok() && self.runs.len() == runs && self.runs.iter().all(|&(_, last)| !last)
    }
}

/// A voice at work.
struct Subject<'a> {
    synth: &'a mut dyn Synth,
    voice: &'a str,
}

impl Subject<'_> {
    /// Has `text` said in runs of at most `ids_max`, of which `wanted` are wanted, and stops it as
    /// the call `stop_at` begins.
    fn say(&mut self, text: &str, ids_max: usize, wanted: usize, stop_at: Option<usize>) -> Heard {
        let stop = Stop::default();
        let watch = Arc::new(Watch::default());
        *watch.stop_at.lock().unwrap() = stop_at.map(|at| (at, stop.clone()));
        let beat = Beat::new(Arc::<Watch>::clone(&watch));
        let (mut runs, mut hooked) = (Vec::new(), true);
        let clause = Clause { text: text.to_owned(), voice: self.voice.to_owned(), ids_max };
        let how = self.synth.say(&clause, &beat, &stop, &mut |samples, last| {
            // Taken, so that the next run has to set its own.
            hooked &= stop.take_hook();
            runs.push((samples, last));
            runs.len() < wanted
        });
        Heard { how, runs, calls: watch.calls.load(Ordering::Relaxed), hooked }
    }

    fn all(&mut self, ids_max: usize) -> Heard {
        self.say(WORDS, ids_max, usize::MAX, None)
    }
}

/// Checks every promise with `synth`, which has the voice `voice`; the error names the first one
/// that was broken.
pub(crate) fn check(synth: &mut dyn Synth, voice: &str) -> Result<(), &'static str> {
    let holds = |rule, held: bool| if held { Ok(()) } else { Err(rule) };
    holds("it names its languages", synth.languages() != LanguageSupport::Listed(Vec::new()))?;
    let mut subject = Subject { synth, voice };

    let short = subject.all(60);
    holds("it speaks", short.how.is_ok() && !short.runs.is_empty())?;
    holds("the last run and no other is called the last", short.ends_well())?;
    let peak = short.runs.iter().flat_map(|(samples, _)| samples).map(|s| s.unsigned_abs()).max();
    holds("it can be heard", peak.is_some_and(|peak| peak > 1_000))?;
    let pace = WORDS.len() * 24_000 / short.samples().max(1);
    holds("its sound is about 24 kHz mono", PACE.contains(&pace))?;
    let lengths: Vec<usize> = short.runs.iter().map(|(samples, _)| samples.len()).collect();
    let within = lengths.iter().all(|&samples| samples <= 60 * 24_000 / PACE.start());
    holds("no run is longer than its limit", within)?;
    holds("its runs come in the clause's order", lengths.first() > lengths.last())?;
    holds("each run is one call of the beat", short.calls == short.runs.len())?;
    holds("a stop reaches into each run", short.hooked)?;
    let long = subject.all(200);
    holds("a higher limit gives fewer runs", long.ends_well() && long.runs.len() < lengths.len())?;

    for nothing in ["", " \n", "...", "?!"] {
        let heard = subject.say(nothing, 60, usize::MAX, None);
        holds("words that make no sound are no failure", heard.how.is_ok())?;
        holds("words that make no sound have none", heard.samples() == 0)?;
    }

    let unwanted = subject.say(WORDS, 60, 1, None);
    holds("it goes on only while more is wanted", unwanted.cut_after(1) && unwanted.calls == 1)?;
    // The second run is the one that is stopped, then the first.
    for run in [1, 0] {
        let stopped = subject.say(WORDS, 60, usize::MAX, Some(run));
        holds("a stop is no failure", stopped.how.is_ok())?;
        let cut = stopped.cut_after(run) && stopped.calls == run + 1;
        holds("nothing comes after a stop", cut)?;
    }

    let nobody = Subject { synth: &mut *subject.synth, voice: "nobody" }.all(60);
    let refused = nobody.how == Err(SynthError::NoVoice) && nobody.runs.is_empty();
    holds("a voice it does not have is refused as that", refused)?;

    let again = subject.all(60);
    let whole = again.ends_well() && again.runs.len() == lengths.len();
    let about = again.samples().abs_diff(short.samples()) <= short.samples() / 20;
    holds("a clause is whole whatever became of the last", whole && about)
}
