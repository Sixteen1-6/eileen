//! What every voice has to keep to, whatever makes its sound: [`check`] goes through the promises
//! of [`Synth::say`] with one engine, the scripted voices of `scripted` and each real one in the tests of
//! its own module (with its model, so under `owner_pc::`). It holds an engine that runs its model
//! once a run of ids, with a hook on the stop for each, as well as one that streams frames in
//! short calls and needs none: a run is a call of the sink, not of the beat.
//!
//! It reads no meaning into the sound, so it tells the order of a clause by where its sentences
//! pause and the rate by how long the words take. It says nothing of how a voice sounds.
//!
//! **What it cannot tell.** From the pace of speech it finds a rate that is off by half or more (two
//! channels, 48 kHz, 12 kHz), not a near one: a 22.05 kHz model passed on as 24 kHz plays 9 % fast
//! and passes. The stop comes as a call begins, never in its middle, and the clause has to end
//! within 0.3 s of it on the clock the suite is given; a real engine's own test asserts its model's
//! rate and times a stop in the middle of a long call. An engine whose own pauses inside a sentence
//! are longer than the one between two sentences fails the order rule.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eileen_contracts::ids::{MonoTime, WallTime};
use eileen_contracts::speech::LanguageSupport;
use eileen_stdx::clock::Clock;

use crate::lane::Beat;
use crate::synth::{Clause, Stop, Synth, SynthError};

/// A long sentence and a short one: at 60 ids a run several runs, and at 200 ids fewer. The pause
/// between them is the longest, and late in the sound.
const WORDS: &str = "The build on the main branch has finished and every test in it passed so \
                     the new version is ready for you to look at whenever you like. All good.";

/// The characters of a second of speech, slow and fast. A voice at half the rate, or one with two
/// channels, is slower than that, and one at 12 kHz faster; one at 22.05 kHz is not.
const PACE: std::ops::RangeInclusive<usize> = 9..=21;

/// How long a clause may go on after a stop, on the clock the suite is given.
const STOP_MAX: Duration = Duration::from_millis(300);

/// A hundredth of a second at 24 kHz, the window in which a pause is looked for.
const WINDOW: usize = 240;

/// Whether an engine cuts its runs by [`Clause::ids_max`]. One that streams frames need not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ids {
    Kept,
    Unused,
}

/// Counts the calls into the model, which are the times [`Beat`] looks at its clock, and stops the
/// clause as one of them begins.
struct Watch {
    clock: Arc<dyn Clock>,
    calls: AtomicUsize,
    /// The suite itself is reading the beat, which is no call.
    asking: AtomicBool,
    /// The runs the sink has had.
    heard: AtomicUsize,
    stop_at: Mutex<Option<(usize, Stop)>>,
    /// When the stop came, and the runs heard by then.
    stopped: Mutex<Option<(MonoTime, usize)>>,
}

impl Clock for Watch {
    fn mono(&self) -> MonoTime {
        let now = self.clock.mono();
        if self.asking.load(Ordering::Relaxed) {
            return now;
        }
        let call = self.calls.fetch_add(1, Ordering::Relaxed);
        let due = self.stop_at.lock().unwrap().take_if(|(at, _)| *at == call);
        if let Some((_, stop)) = due {
            *self.stopped.lock().unwrap() = Some((now, self.heard.load(Ordering::Relaxed)));
            stop.stop();
        }
        now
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
    /// A run came to the sink while a call into the model was still running.
    inside: bool,
    /// How long the clause went on after the stop, and the runs heard before it.
    stopped: Option<(Duration, usize)>,
}

impl Heard {
    fn sound(&self) -> Vec<i16> {
        self.runs.iter().flat_map(|(samples, _)| samples).copied().collect()
    }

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

/// Where the longest quiet inside `sound` begins: windows whose peak is under a twentieth of the
/// sound's, between the first and the last that are not.
fn pause(sound: &[i16]) -> Option<usize> {
    let peak = sound.iter().map(|sample| sample.unsigned_abs()).max()?;
    let quiet: Vec<bool> = sound
        .chunks(WINDOW)
        .map(|window| window.iter().all(|sample| sample.unsigned_abs() < peak / 20))
        .collect();
    let (first, last) = (quiet.iter().position(|q| !q)?, quiet.iter().rposition(|q| !q)?);
    let (mut longest, mut at) = (None::<(usize, usize)>, first);
    while at < last {
        let length = quiet[at..last].iter().take_while(|&&q| q).count();
        if length > longest.map_or(0, |(most, _)| most) {
            longest = Some((length, at));
        }
        at += length.max(1);
    }
    longest.map(|(_, at)| at * WINDOW)
}

/// A voice at work.
struct Subject<'a> {
    synth: &'a mut dyn Synth,
    voice: &'a str,
    clock: Arc<dyn Clock>,
}

impl Subject<'_> {
    /// Has `text` said in runs of at most `ids_max`, of which `wanted` are wanted, and stops it as
    /// the call `stop_at` begins.
    fn say(&mut self, text: &str, ids_max: usize, wanted: usize, stop_at: Option<usize>) -> Heard {
        let stop = Stop::default();
        let watch = Arc::new(Watch {
            clock: Arc::clone(&self.clock),
            calls: AtomicUsize::new(0),
            asking: AtomicBool::new(false),
            heard: AtomicUsize::new(0),
            stop_at: Mutex::new(stop_at.map(|at| (at, stop.clone()))),
            stopped: Mutex::new(None),
        });
        let beat = Beat::new(Arc::<Watch>::clone(&watch));
        let (mut runs, mut inside) = (Vec::new(), false);
        let clause = Clause { text: text.to_owned(), voice: self.voice.to_owned(), ids_max };
        let how = self.synth.say(&clause, &beat, &stop, &mut |samples, last| {
            watch.asking.store(true, Ordering::Relaxed);
            inside |= beat.running().is_some();
            watch.asking.store(false, Ordering::Relaxed);
            watch.heard.fetch_add(1, Ordering::Relaxed);
            runs.push((samples, last));
            runs.len() < wanted
        });
        let ended = self.clock.mono().0;
        let stopped = watch
            .stopped
            .lock()
            .unwrap()
            .map(|(at, heard)| (Duration::from_nanos(ended.saturating_sub(at.0)), heard));
        let calls = watch.calls.load(Ordering::Relaxed);
        Heard { how, runs, calls, inside, stopped }
    }

    fn all(&mut self, ids_max: usize) -> Heard {
        self.say(WORDS, ids_max, usize::MAX, None)
    }
}

/// Checks every promise with `synth`, which has the voice `voice` and cuts its runs by ids or not;
/// `clock` times how soon a stop ends a clause. The error names the first promise that was broken.
pub(crate) fn check(
    synth: &mut dyn Synth,
    voice: &str,
    ids: Ids,
    clock: Arc<dyn Clock>,
) -> Result<(), &'static str> {
    let holds = |rule, held: bool| if held { Ok(()) } else { Err(rule) };
    holds("it names its languages", synth.languages() != LanguageSupport::Listed(Vec::new()))?;
    let mut subject = Subject { synth, voice, clock };

    let short = subject.all(60);
    holds("it speaks", short.how.is_ok() && !short.runs.is_empty())?;
    holds("the last run and no other is called the last", short.ends_well())?;
    let sound = short.sound();
    let peak = sound.iter().map(|sample| sample.unsigned_abs()).max();
    holds("it can be heard", peak.is_some_and(|peak| peak > 1_000))?;
    let pace = WORDS.len() * 24_000 / sound.len().max(1);
    holds("its sound is about 24 kHz mono", PACE.contains(&pace))?;
    let longest = short.runs.iter().map(|(samples, _)| samples.len()).max().unwrap_or(0);
    let within = ids == Ids::Unused || longest <= 60 * 24_000 / PACE.start();
    holds("no run is longer than its limit", within)?;
    let late = pause(&sound).is_some_and(|at| 3 * at > 2 * sound.len());
    holds("its runs come in the clause's order", late)?;
    let beaten = short.calls > 0 && !short.inside;
    holds("its model is called through the beat, and never the sink", beaten)?;
    if ids == Ids::Kept {
        let long = subject.all(200);
        let fewer = long.ends_well() && long.runs.len() < short.runs.len();
        holds("a higher limit gives fewer runs", fewer)?;
    }

    for nothing in ["", " \n", "...", "?!"] {
        let heard = subject.say(nothing, 60, usize::MAX, None);
        holds("words that make no sound are no failure", heard.how.is_ok())?;
        holds("words that make no sound have none", heard.samples() == 0)?;
    }

    let unwanted = subject.say(WORDS, 60, 1, None);
    holds("it goes on only while more is wanted", unwanted.cut_after(1))?;
    // A call in the middle is the one that is stopped, then the first.
    for call in [short.calls / 2, 0] {
        let stopped = subject.say(WORDS, 60, usize::MAX, Some(call));
        holds("a stop is no failure", stopped.how.is_ok())?;
        let cut = stopped.stopped.is_some_and(|(_, heard)| stopped.cut_after(heard));
        holds("nothing comes after a stop", cut)?;
        let soon = stopped.stopped.is_some_and(|(after, _)| after <= STOP_MAX);
        holds("a stop ends the clause soon", soon)?;
    }

    let clock = Arc::clone(&subject.clock);
    let nobody = Subject { synth: &mut *subject.synth, voice: "nobody", clock }.all(60);
    let refused = nobody.how == Err(SynthError::NoVoice) && nobody.runs.is_empty();
    holds("a voice it does not have is refused as that", refused)?;

    let again = subject.all(60);
    let about = again.samples().abs_diff(short.samples()) <= short.samples() / 20;
    holds("a clause is whole whatever became of the last", again.ends_well() && about)
}
