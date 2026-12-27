//! What Eileen says next: the rules of her speech on the connection's task, between the core's
//! commands and the voice's thread ([`voice`](crate::voice)).
//!
//! [`Speaking`] owes the core an answer to every clause it was sent, in order: the clause's sound,
//! then its `ClauseReady`, and a `SpeakDone` after the last clause of each `Speak`. The core ends
//! a reply only once each clause was answered, so nothing here may leave one without: a clause the
//! voice cannot speak is ready with no samples, and the core shows its words on the screen.
//!
//! **One clause at a time.** The thread has one clause, and the next goes to it when that one has
//! ended and all its sound has left. A clause that is not wanted any more is stopped and still has
//! to end: what comes of it until then is thrown away.
//!
//! **The end of a clause's sound leaves with its `ClauseReady`.** Playback reports `Drained` when
//! it runs dry, and the core counts that for the clauses it knows to be ready. A clause whose
//! sound had all played by the time it was called ready would get no other `Drained`, and its
//! reply would hold the floor for good. So the last 0.1 s or more is kept back for that word. When
//! nothing is left to keep back, because the voice failed or was stopped after a run that was not
//! the clause's last, 0.1 s of silence goes instead.
//!
//! **Pace.** Playback holds 30 s and drops the rest, and it reports nothing to this process, so
//! what it still has to play is reckoned: the sound sent, less the time since, plus
//! [`PAUSE`] for each `Resume`. At most [`AHEAD_MAX`] is sent ahead of it. The same figure sizes
//! the model's runs ([`run_ids`]). The idea is that of `stream_pacer.py` in `livekit/agents`, which
//! asks a clock five times a second and counts no pause; `docs/wp/WP4-voice.md` has what else was
//! read.
//!
//! **A voice that does not work** never stops the listening: it is not `Stuck`. A run that takes
//! too long is stopped, and until it comes back every clause is ready at once with no samples;
//! then the voice is asked again, since a PC that slept or ran out of memory is no broken model.
//! After [`FAILURES_MAX`] failures in a row it is not asked any more, and [`Speaking::fit`] ends
//! the process at a quiet moment, so that the next one loads the voice again. Quiet is more than
//! no open turn and an empty outbox at that instant: an end that was said and has not left the
//! process yet would go with it ([`Unfit::Failing`](crate::lane::Unfit::Failing)).
//!
//! **The core is told once** why the process has no voice ([`VoiceEvent::VoiceLost`]): at the start
//! when none was loaded, or when the voice is not asked any more. A run that is only late can come
//! back, so nothing is said of it.

use std::cell::Cell;
use std::collections::VecDeque;
use std::future::pending;
use std::sync::Arc;
use std::time::Duration;

use eileen_contracts::ids::{SpeakId, TraceCtx};
use eileen_contracts::speech::{PcmHeader, SpeechEventFrame, VoiceEvent, VoiceLoss};
use eileen_rt::channel::Receiver;
use eileen_stdx::num;
use tokio::sync::mpsc::error::TryRecvError;
use tokio::time::{Instant, sleep};

use crate::lane::{Beat, Unfit};
use crate::pipe::Replies;
use crate::synth::{Clause, Piece, Pieces, Say, Stop, SynthError, run_ids};
use crate::voice::Voice;

/// The rate of every voice, and the only one playback takes.
const SAMPLE_RATE: u32 = 24_000;

/// The most samples one PCM frame has: 1 s, 48 KB.
const FRAME_MAX: usize = 24_000;

/// The least that leaves with a clause's `ClauseReady`: 0.1 s, longer than the core takes from the
/// one frame to the other, so playback cannot run dry between them.
pub(crate) const TAIL_MIN: usize = 2_400;

/// The most sound that is sent ahead of playback, half of what it holds.
const AHEAD_MAX: Duration = Duration::from_secs(15);

/// How long a pause is taken to have lasted when a `Resume` ends it: the core decides within that.
const PAUSE: Duration = Duration::from_millis(600);

/// The clauses owed at once. One more is answered at once, with no samples.
const CLAUSES_MAX: usize = 256;

/// The failures in a row after which the voice is not asked any more.
const FAILURES_MAX: u32 = 3;

/// The bounds of what one run of the model may take ([`run_max`]).
const RUN_WITHIN: (Duration, Duration) = (Duration::from_secs(10), Duration::from_secs(20));

/// How much longer than on a quiet PC a run may take: BUILD.md section 4.3 has 0.5 s for a short
/// clause on a quiet PC and up to 2.9 s on a busy one.
const BUSY: u32 = 6;

/// How long nothing at all may come from the thread, more than any run takes: what hangs outside
/// the model's runs is no [`Beat`]'s to tell.
const SILENT_MAX: Duration = Duration::from_secs(30);

/// How long nobody said anything when the process may end for its voice. The next clause of a reply
/// that is still being written comes sooner, and what was said before has long left: the end of
/// the process takes with it what has not, for which a write may take
/// [`WRITE_WITHIN`](crate::pipe::WRITE_WITHIN).
const QUIET_FOR: Duration = Duration::from_secs(10);

/// The voice, as the log and the connection's end name it.
const ENGINE: &str = "the voice";

/// One answer the core waits for.
enum Owed {
    Clause(Line),
    /// `SpeakDone`, after the last clause of a `Speak`.
    Done {
        ctx: TraceCtx,
        speak: SpeakId,
    },
}

impl Owed {
    const fn speak(&self) -> SpeakId {
        match self {
            Self::Clause(line) => line.speak,
            Self::Done { speak, .. } => *speak,
        }
    }
}

/// A clause of an utterance.
struct Line {
    ctx: TraceCtx,
    speak: SpeakId,
    clause: u16,
    chars: u32,
    voice: Arc<str>,
    /// Its words, until the thread has them.
    text: String,
}

/// A clause the thread has, until its end is read here.
struct Lent {
    pieces: Receiver<Piece>,
    stop: Stop,
    /// What each of its runs may take.
    run_max: Duration,
    /// Since when nothing of it was there to read.
    waits: Option<Instant>,
}

/// What the thread says of the clause it has.
enum News {
    Piece(Piece),
    Nothing,
    /// Nothing, for too long.
    Late,
    /// Nor will it: the thread is gone.
    Gone,
}

impl Lent {
    fn news(&mut self, beat: &Beat) -> News {
        match self.pieces.try_recv() {
            Ok(piece) => {
                self.waits = None;
                News::Piece(piece)
            }
            Err(TryRecvError::Disconnected) => News::Gone,
            Err(TryRecvError::Empty) => {
                self.waits.get_or_insert_with(Instant::now);
                if self.patience(beat).is_zero() { News::Late } else { News::Nothing }
            }
        }
    }

    /// How long nothing may come from now on. Only the run that goes on counts, so while none does
    /// this is the time of a whole one.
    fn patience(&self, beat: &Beat) -> Duration {
        let run = self.run_max.saturating_sub(beat.running().unwrap_or_default());
        let silent = self.waits.map_or(Duration::ZERO, |since| since.elapsed());
        run.min(SILENT_MAX.saturating_sub(silent))
    }
}

/// The first clause owed, once it was the thread's turn to speak it. The default has nothing to
/// say.
#[derive(Default)]
struct Spoken {
    /// `None` once it has ended or was taken back.
    lent: Option<Lent>,
    /// The sound that is here and not sent.
    sound: Vec<i16>,
    /// The thread sends none after it.
    last: bool,
    /// The samples sent.
    sent: usize,
}

/// What of a clause goes next, in samples.
enum Next {
    /// The thread has to say more first.
    Awaited,
    Sound(usize),
    /// The last of it, silence included, with its `ClauseReady`.
    End(usize),
}

impl Spoken {
    fn next(&self) -> Next {
        let left = self.sound.len();
        let ended = self.lent.is_none();
        if left > FRAME_MAX {
            // Never so much that too little stays for the end.
            Next::Sound(FRAME_MAX.min(left - TAIL_MIN))
        } else if ended {
            Next::End(if self.sent + left == 0 { 0 } else { left.max(TAIL_MIN) })
        } else if self.last || left == 0 {
            Next::Awaited
        } else {
            Next::Sound(left)
        }
    }
}

/// How the voice does.
#[derive(Default)]
struct Health {
    /// The failures since a clause was last spoken to its end.
    failures: u32,
    /// A clause that was taken back for taking too long has not ended yet.
    late: bool,
    /// Why the voice is not asked any more.
    broken: Option<String>,
    /// Why there is no voice from now on, until the core was told.
    untold: Option<VoiceLoss>,
}

impl Health {
    fn failed(&mut self, why: String) {
        self.failures += 1;
        tracing::warn!(why, in_a_row = self.failures, "a clause was not spoken to its end");
        if self.failures >= FAILURES_MAX {
            self.breaks(why);
        }
    }

    fn breaks(&mut self, why: String) {
        if self.broken.is_none() {
            tracing::error!(why, "the voice does not work; replies are only shown from now on");
            self.broken = Some(why);
            self.untold = Some(VoiceLoss::Stopped);
        }
    }
}

/// Eileen's speech on one connection. Dropping it stops what its voice says.
pub(crate) struct Speaking {
    /// `None` when no voice could be loaded.
    voice: Option<Voice>,
    health: Health,
    /// From when on the process may end for a voice that does not work.
    repair_from: Instant,
    /// The utterance last asked for, and the number of its next clause: the core numbers a
    /// reply's clauses on across the commands that bring them.
    numbers: Option<(SpeakId, u16)>,
    owed: VecDeque<Owed>,
    /// What there is of the first clause owed.
    spoken: Option<Spoken>,
    /// A clause that is not wanted any more and that the thread has not ended yet.
    back: Option<Lent>,
    /// The utterance whose sound was sent last, and when playback will have played it.
    playing: Option<SpeakId>,
    plays_until: Instant,
    /// When something was last answered here, or somebody else was not quiet.
    busy_at: Cell<Instant>,
    /// The last pump stopped for lack of room.
    no_room: bool,
}

impl Speaking {
    /// Speaks with `voice`; without one every reply is only shown, and the core is told why. A
    /// voice that breaks ends the process, from `repair_from` on: an hour after the last end for
    /// that reason, or after this process started when nobody knows of one, so a voice that breaks
    /// each time costs one start an hour.
    pub(crate) fn new(voice: Result<Voice, VoiceLoss>, repair_from: Instant) -> Self {
        let now = Instant::now();
        let untold = voice.as_ref().err().copied();
        Self {
            voice: voice.ok(),
            health: Health { untold, ..Health::default() },
            repair_from,
            numbers: None,
            owed: VecDeque::new(),
            spoken: None,
            back: None,
            playing: None,
            plays_until: now,
            busy_at: Cell::new(now),
            no_room: false,
        }
    }

    /// Takes a `Speak`.
    pub(crate) fn speak(
        &mut self,
        ctx: TraceCtx,
        speak: SpeakId,
        voice: &str,
        clauses: Vec<String>,
        to: &mut Replies<'_>,
    ) {
        let voice: Arc<str> = voice.into();
        let mut clause = match self.numbers {
            Some((last, next)) if last == speak => next,
            _ => 0,
        };
        let owed = self.owed.iter().filter(|owed| matches!(owed, Owed::Clause(_))).count();
        let places = CLAUSES_MAX.saturating_sub(owed);
        let waiting = clauses.len().min(places);
        if clauses.len() > places {
            tracing::warn!(speak = %speak, "too much waits to be said; the rest is only shown");
        }
        for (at, text) in clauses.into_iter().enumerate() {
            let chars = num::saturating_u32_from_usize(text.chars().count());
            let line = Line { ctx, speak, clause, chars, voice: Arc::clone(&voice), text };
            clause = clause.saturating_add(1);
            if at < waiting {
                self.owed.push_back(Owed::Clause(line));
            } else {
                ready(&line, 0, to);
            }
        }
        self.numbers = Some((speak, clause));
        // A `Speak` none of whose clauses waits is done at once. So each `SpeakDone` that waits
        // follows a clause of its own, and they are never more than the clauses and one.
        if waiting > 0 {
            self.owed.push_back(Owed::Done { ctx, speak });
        } else {
            answer(ctx, VoiceEvent::SpeakDone { speak }, to);
        }
        self.pump(to);
    }

    /// Takes a `Cancel`: nothing more of `speak` is said or answered. The core stops playback
    /// itself.
    pub(crate) fn cancel(&mut self, speak: SpeakId, to: &mut Replies<'_>) {
        if self.owed.front().is_some_and(|owed| owed.speak() == speak)
            && let Some(lent) = self.spoken.take().and_then(|spoken| spoken.lent)
        {
            self.take_back(lent);
        }
        self.owed.retain(|owed| owed.speak() != speak);
        if self.playing == Some(speak) {
            self.plays_until = Instant::now();
        }
        self.pump(to);
    }

    /// Takes a `Resume`: playback stood still for a while, so it is further from done.
    pub(crate) fn resume(&mut self, speak: SpeakId) {
        if self.playing == Some(speak) {
            self.plays_until += PAUSE;
        }
    }

    /// Waits until there is something for [`Speaking::pump`], as
    /// [`Stages::ready`](crate::pipe::Stages::ready) does. Cancel safe.
    pub(crate) async fn ready(&self) {
        let wait = self.wait();
        // Not through a timer, which is never ready when first asked: in a replay the reads are,
        // and `serve` starts anew after each.
        if wait == Some(Duration::ZERO) {
            return;
        }
        let rung = async {
            match &self.voice {
                Some(voice) => voice.bell.rung().await,
                None => pending().await,
            }
        };
        let time = async {
            match wait {
                Some(wait) => sleep(wait).await,
                None => pending().await,
            }
        };
        tokio::select! {
            () = rung => {}
            () = time => {}
        }
    }

    /// Sends what may go now, and gives the thread its next clause.
    pub(crate) fn pump(&mut self, to: &mut Replies<'_>) {
        while to.has_room() && self.step(to) {
            self.busy_at.set(Instant::now());
        }
        self.no_room = !to.has_room();
    }

    /// Whether the voice still works, for [`Stages::fit`](crate::pipe::Stages::fit). It says no
    /// only when the process should end for it, which takes with it whatever was said and has not
    /// left: when Eileen has said nothing for a while and all that time `quiet` was true, which
    /// says that no turn is open and no event waits, and nothing was owed, and when the last such
    /// end is long enough ago. Without a voice that works each clause is answered as soon as there
    /// is room, so only a pipe that is full for long keeps it.
    pub(crate) fn fit(&self, quiet: bool) -> Result<(), Unfit> {
        let now = Instant::now();
        if !quiet || !self.owed.is_empty() {
            self.busy_at.set(now);
        }
        let why = match &self.health {
            Health { broken: Some(why), .. } => why,
            Health { late: true, .. } => "a run of its model does not come back",
            Health { .. } => return Ok(()),
        };
        let silent = now.saturating_duration_since(self.plays_until.max(self.busy_at.get()));
        if silent >= QUIET_FOR && now >= self.repair_from {
            return Err(Unfit::Failing { engine: ENGINE, why: why.to_owned() });
        }
        Ok(())
    }

    /// Does the next thing there is to do, if any can be done now.
    fn step(&mut self, to: &mut Replies<'_>) -> bool {
        self.hear_back();
        // Before anything else that is owed: the core has the reason before the next clause that is
        // ready without sound.
        if let Some(why) = self.health.untold.take() {
            answer(TraceCtx::default(), VoiceEvent::VoiceLost { why }, to);
            return true;
        }
        let line = match self.owed.front_mut() {
            None => return false,
            Some(&mut Owed::Done { ctx, speak }) => {
                answer(ctx, VoiceEvent::SpeakDone { speak }, to);
                self.owed.pop_front();
                return true;
            }
            Some(Owed::Clause(line)) => line,
        };
        if self.spoken.is_none() {
            let works = self.health.broken.is_none() && !self.health.late;
            let spoken = match self.voice.as_ref().filter(|_| works) {
                None => Spoken::default(),
                Some(_) if self.back.is_some() => return false,
                Some(voice) => {
                    let ahead = self.plays_until.saturating_duration_since(Instant::now());
                    lend(voice, line, ahead).unwrap_or_else(|| {
                        self.health.breaks("its thread takes no clause".to_owned());
                        Spoken::default()
                    })
                }
            };
            self.spoken = Some(spoken);
        }
        self.hear();
        self.send(to)
    }

    /// Reads what the thread has of the first clause, until there is sound to send. What comes
    /// after that waits in the clause's channel.
    fn hear(&mut self) {
        let (Some(spoken), Some(voice)) = (&mut self.spoken, &self.voice) else { return };
        while let Some(lent) = &mut spoken.lent
            && (spoken.sound.is_empty() || spoken.last)
        {
            match lent.news(&voice.beat) {
                News::Piece(Piece::Sound { samples, last }) => {
                    spoken.sound.extend(samples);
                    spoken.last = last;
                }
                News::Piece(Piece::End(how)) => {
                    spoken.lent = None;
                    match how {
                        Ok(()) if spoken.sent + spoken.sound.len() > 0 => self.health.failures = 0,
                        // Nothing to say says nothing of the model.
                        Ok(()) => {}
                        // An answer, not a failure: loading the engine again would not help.
                        Err(why @ SynthError::NoVoice) => {
                            tracing::warn!(%why, "a clause is only shown");
                        }
                        Err(why @ SynthError::Failed(_)) => self.health.failed(why.to_string()),
                    }
                }
                News::Gone => {
                    spoken.lent = None;
                    self.health.breaks("its thread is gone".to_owned());
                }
                News::Late => {
                    if let Some(lent) = spoken.lent.take() {
                        self.take_back(lent);
                    }
                    return self.late();
                }
                News::Nothing => return,
            }
        }
    }

    /// Reads what the thread still has of a clause nobody wants, and throws it away.
    fn hear_back(&mut self) {
        while let (Some(lent), Some(voice)) = (&mut self.back, &self.voice) {
            match lent.news(&voice.beat) {
                News::Piece(Piece::Sound { .. }) => {}
                News::Piece(Piece::End(_)) => {
                    self.back = None;
                    if std::mem::take(&mut self.health.late) {
                        tracing::info!("the voice's run came back after all");
                    }
                }
                News::Gone => {
                    self.back = None;
                    self.health.breaks("its thread is gone".to_owned());
                }
                News::Late if !self.health.late => return self.late(),
                News::Late | News::Nothing => return,
            }
        }
    }

    fn take_back(&mut self, lent: Lent) {
        lent.stop.stop();
        self.back = Some(lent);
    }

    /// The clause that was taken back holds the thread for too long.
    fn late(&mut self) {
        self.health.late = true;
        self.health.failed("a run of its model takes too long".to_owned());
    }

    /// Sends the next of the first clause, when it is there and not too far ahead of playback.
    fn send(&mut self, to: &mut Replies<'_>) -> bool {
        let (Some(spoken), Some(Owed::Clause(line))) = (&mut self.spoken, self.owed.front()) else {
            return false;
        };
        let (samples, ends) = match spoken.next() {
            Next::Awaited => return false,
            Next::Sound(samples) => (samples, false),
            Next::End(samples) => (samples, true),
        };
        let now = Instant::now();
        if !too_far(self.plays_until, now, samples).is_zero() {
            return false;
        }
        if samples > 0 {
            let here = samples.min(spoken.sound.len());
            let mut sound: Vec<i16> = spoken.sound.drain(..here).collect();
            sound.resize(samples, 0);
            let Line { speak, clause, .. } = *line;
            match to.pcm(PcmHeader { speak, clause, sample_rate: SAMPLE_RATE }, sound) {
                Ok(()) => {
                    spoken.sent += samples;
                    self.playing = Some(speak);
                    self.plays_until = self.plays_until.max(now) + sounds_for(samples);
                }
                Err(why) => tracing::warn!(%why, clause, "a part of a clause was not sent"),
            }
        }
        if ends {
            ready(line, spoken.sent, to);
            self.spoken = None;
            self.owed.pop_front();
        }
        true
    }

    /// How long until there is something to do that no bell rings for.
    fn wait(&self) -> Option<Duration> {
        if self.no_room || self.health.untold.is_some() {
            return Some(Duration::ZERO);
        }
        let sound = self.spoken.as_ref().and_then(|spoken| match spoken.next() {
            Next::Awaited => None,
            Next::Sound(samples) | Next::End(samples) => {
                Some(too_far(self.plays_until, Instant::now(), samples))
            }
        });
        // While a run is late, only its end is news.
        let back = self.back.as_ref().filter(|_| !self.health.late);
        let lent = self.spoken.as_ref().and_then(|spoken| spoken.lent.as_ref()).or(back);
        let thread = lent.filter(|lent| lent.waits.is_some()).zip(self.voice.as_ref());
        let patience = thread.map(|(lent, voice)| lent.patience(&voice.beat));
        sound.into_iter().chain(patience).min()
    }
}

/// Every way out of the process stops the clause, so none has to remember it, and closes the
/// thread's queue.
impl Drop for Speaking {
    fn drop(&mut self) {
        if let Some(Spoken { lent: Some(lent), .. }) = &self.spoken {
            lent.stop.stop();
        }
    }
}

/// Gives the thread the words of `line`, when `ahead` of sound still waits to play; `None` when it
/// takes none, which only a thread that is gone does.
fn lend(voice: &Voice, line: &mut Line, ahead: Duration) -> Option<Spoken> {
    let ids_max = run_ids(ahead);
    let (out, pieces) = Pieces::new();
    let stop = Stop::default();
    let text = std::mem::take(&mut line.text);
    let clause = Clause { text, voice: line.voice.as_ref().to_owned(), ids_max };
    voice.says.try_send(Say { clause, stop: stop.clone(), out }).ok()?;
    let lent = Lent { pieces, stop, run_max: run_max(voice.cost, ids_max), waits: None };
    Some(Spoken { lent: Some(lent), ..Spoken::default() })
}

/// What one run of at most `ids_max` phoneme ids may take, when a short clause took `cost` on a
/// quiet PC: a few times its share of that. Not less than 10 s, since a PC that is short of memory
/// takes that long and still gets there, and never more than 20 s.
fn run_max(cost: Option<Duration>, ids_max: usize) -> Duration {
    let (least, most) = RUN_WITHIN;
    let ids = num::saturating_u32_from_usize(ids_max);
    let short = num::saturating_u32_from_usize(run_ids(Duration::ZERO));
    cost.map_or(most, |cost| {
        (cost.saturating_mul(ids.saturating_mul(BUSY)) / short.max(1)).clamp(least, most)
    })
}

/// How long until `samples` more are no further ahead of playback than [`AHEAD_MAX`], when what
/// was sent plays until `plays_until`.
fn too_far(plays_until: Instant, now: Instant, samples: usize) -> Duration {
    let ahead = plays_until.saturating_duration_since(now);
    if samples == 0 {
        return Duration::ZERO;
    }
    (ahead + sounds_for(samples)).saturating_sub(AHEAD_MAX)
}

/// How long `samples` play.
fn sounds_for(samples: usize) -> Duration {
    Duration::from_secs(num::saturating_u64_from_usize(samples)) / SAMPLE_RATE
}

fn ready(line: &Line, samples: usize, to: &mut Replies<'_>) {
    let Line { ctx, speak, clause, chars, .. } = *line;
    let samples = num::saturating_u32_from_usize(samples);
    answer(ctx, VoiceEvent::ClauseReady { speak, clause, chars, samples }, to);
}

/// Sends an event. There is room for it: whoever sends more than a few asks first.
fn answer(ctx: TraceCtx, event: VoiceEvent, to: &mut Replies<'_>) {
    if let Err(why) = to.event(SpeechEventFrame { ctx, span: 0, event }) {
        tracing::warn!(%why, "the core was not told how far a reply is");
    }
}

#[cfg(test)]
mod tests;
