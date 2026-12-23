//! What every voice has to keep to, whatever makes its sound: [`check`] goes through the promises
//! of [`Synth::say`] with one engine, the scripted voices of `scripted` and each real one in the tests of
//! its own module (with its model, so under `owner_pc::`). It holds an engine that runs its model
//! once a run of ids, with a hook on the stop for each, as well as one that streams frames in
//! short calls and needs none: a run is a call of the sink, not of the beat.
//!
//! It reads no meaning into the sound, so it tells the order of a clause by where its sentences
//! pause: the two longest pauses have to fall, each within a tenth of the sound, where the text's
//! two sentence ends are, one early and one late, so that a run moved before or after another
//! moves one of them. It tells the rate by how long the words take. It says nothing of how a voice
//! sounds.
//!
//! Every model call goes through the beat, and no run reaches the sink before the first call or
//! inside one; an engine that runs its model over ids (`Ids::Kept`) makes a call for each run at
//! least. A stop is tried as each call of the clause begins, also the one that ends a stream and
//! the one that lets it go, and after it no run may come and the clause has to end within 0.75 s
//! on the clock the suite is given.
//!
//! **Held to a real voice.** Phonon runs through it in `phonon::tests::owner_pc` with its model.
//! The suite first asked 0.3 s of a stop, a guess. Phonon cannot keep that: the call a stop finds
//! running waits for the decode it is in, and letting the stream go joins `ptts`'s workers after
//! the next, up to 0.50 s in all on two threads, and `ptts` has no way to break into either
//! (decision D101 accepts that wait). What is heard stops sooner anyway, since playback pauses on
//! barge-in whatever the voice's thread is doing; the stop only frees that thread for the next
//! clause. So the rule, not the engine, was wrong, and it now asks for what Phonon measured with
//! half again as headroom. The two other rules Phonon broke were its own faults and were fixed
//! there: it gave one to three seconds of breath for punctuation alone, and sent its last piece
//! though a stop came in the call that ended its stream.
//!
//! **What it cannot tell.** From the pace of speech it finds a rate that is off by half or more (two
//! channels, 48 kHz, 12 kHz), not a near one: a 22.05 kHz model passed on as 24 kHz plays 9 % fast
//! and passes. The stop comes as a call begins, never in its middle; a real engine's own test
//! asserts its model's rate and times a stop in the middle of a long call. A streaming engine that
//! makes some of its calls outside the beat passes, as long as one comes before its first run. An
//! engine whose own pauses inside a sentence are longer than those between sentences, or whose
//! pace changes by more than a tenth across the clause, fails the order rule. A run swapped with
//! one of the same sound and no pause is not seen.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eileen_contracts::ids::{MonoTime, WallTime};
use eileen_contracts::speech::LanguageSupport;
use eileen_stdx::clock::Clock;

use crate::lane::Beat;
use crate::synth::{Clause, Stop, Synth, SynthError};

/// Three sentences: at 60 ids several runs, and at 200 ids fewer. The two pauses between them are
/// the longest, one early in the sound and one late, so runs out of order move one of them.
const WORDS: &str = "The build is done. The tests on the main branch have all passed so the new \
                     version is ready for you to look at whenever you like. All good.";

/// The characters of a second of speech, slow and fast. A voice at half the rate, or one with two
/// channels, is slower than that, and one at 12 kHz faster; one at 22.05 kHz is not.
const PACE: std::ops::RangeInclusive<usize> = 9..=21;

/// How long a clause may go on after a stop, on the clock the suite is given. Phonon, measured on
/// two threads, took up to 0.50 s: the call the stop finds waits for the decode it is in (about
/// 0.23 s for 16 frames) and letting the stream go waits for one more. Half that again is the
/// headroom. The scripted voice with no hook on its stop still fails it.
const STOP_MAX: Duration = Duration::from_millis(750);

/// A hundredth of a second at 24 kHz, the window in which a pause is looked for.
const WINDOW: usize = 240;

/// How far, in thousandths of the spoken sound, a pause may fall from where its text is. Phonon's
/// two longest pauses fell 1 and 74 thousandths from the text's sentence ends, the late one early
/// because the closing "All good." takes more than its share of letters; a tenth leaves a quarter
/// over that, and two runs swapped move a pause by far more.
const PAUSE_OFF: usize = 100;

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
    /// A run came to the sink before the first call into the model, or while one was running.
    unbeaten: bool,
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

/// Where the quiet stretches inside `sound` begin, the longest first, in thousandths of the sound
/// from its first loud window to its last: windows whose peak is under a twentieth of the sound's.
fn pauses(sound: &[i16]) -> Vec<usize> {
    let peak = sound.iter().map(|sample| sample.unsigned_abs()).max().unwrap_or(0);
    let quiet: Vec<bool> = sound
        .chunks(WINDOW)
        .map(|window| window.iter().all(|sample| sample.unsigned_abs() < peak / 20))
        .collect();
    let (Some(first), Some(last)) = (quiet.iter().position(|q| !q), quiet.iter().rposition(|q| !q))
    else {
        return Vec::new();
    };
    let (mut found, mut at) = (Vec::new(), first);
    while at < last {
        let length = quiet[at..last].iter().take_while(|&&q| q).count();
        if length > 0 {
            found.push((length, (at - first) * 1_000 / (last - first)));
        }
        at += length.max(1);
    }
    found.sort_by_key(|&(length, _)| std::cmp::Reverse(length));
    found.into_iter().map(|(_, at)| at).collect()
}

/// Whether the longest pauses of `sound` fall, in order, where the sentences of [`WORDS`] end.
fn in_order(sound: &[i16]) -> bool {
    let ends: Vec<usize> =
        WORDS.match_indices(". ").map(|(at, _)| at * 1_000 / WORDS.len()).collect();
    let mut found: Vec<usize> = pauses(sound).into_iter().take(ends.len()).collect();
    found.sort_unstable();
    found.len() == ends.len()
        && found.iter().zip(&ends).all(|(at, end)| at.abs_diff(*end) <= PAUSE_OFF)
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
        let (mut runs, mut unbeaten) = (Vec::new(), false);
        let clause = Clause { text: text.to_owned(), voice: self.voice.to_owned(), ids_max };
        let how = self.synth.say(&clause, &beat, &stop, &mut |samples, last| {
            watch.asking.store(true, Ordering::Relaxed);
            unbeaten |= beat.running().is_some() || watch.calls.load(Ordering::Relaxed) == 0;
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
        Heard { how, runs, calls, unbeaten, stopped }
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
    holds("its runs come in the clause's order", in_order(&sound))?;
    // An engine that runs its model over ids makes a call for each run at least.
    let each = ids == Ids::Unused || short.calls >= short.runs.len();
    let beaten = !short.unbeaten && each;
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
    // A stop may come as any call begins, also one after the last run.
    for call in 0..short.calls {
        let stopped = subject.say(WORDS, 60, usize::MAX, Some(call));
        holds("a stop is no failure", stopped.how.is_ok())?;
        // The call a stop waits for never came: the clause is shorter than it was the first time.
        holds("a clause is whole whatever became of the last", stopped.stopped.is_some())?;
        let cut = stopped.stopped.is_some_and(|(_, heard)| stopped.runs.len() == heard);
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
