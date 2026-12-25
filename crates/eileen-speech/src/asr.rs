//! The recognizer's thread, `eileen-asr`: one [`Decoder`] for every source, and the
//! [`Recognizer`] that hands it one source's windows without ever waiting for it.
//!
//! **The queue.** At most [`WAITING_MAX`] items of all sources wait, the microphone's before all
//! others and each source's in their order. It is a queue of its own and not a channel, because
//! both ends have to look into it: the thread asks whether a pause it settles has already ended,
//! and a turn that is lost takes back what waits of it. Its break is not an item but a mark beside
//! the queue, one for each source, which the thread reads first, so it needs no room. A turn that
//! finds the queue full is lost and has no words; the turns before it keep theirs, and the next
//! one finds the room it left.
//!
//! **A turn's state** is about 7.7 MB with the real model. It is made at the turn's first window
//! and gone with its last answer, so between turns there is none, nor once its [`Stream`] is
//! dropped, even when the queue is full: the thread is told without a place in it. The one copy is
//! made for a settle that nothing waits behind, and dropped before its words go out. A final
//! decodes the state itself: no window can follow it.
//!
//! **Two streams of one source.** A source's new [`Stream`] replaces the old one, whose turn is
//! older: the thread takes only a turn with a larger number for a new one, and passes over what
//! comes of an older turn, so a stream that goes never touches the turn of the one after it. A
//! stream breaks a turn only once it has sent a window of it: a number with none may be larger.
//!
//! **Pauses.** A settle decodes a copy to the end, so its words are whole while the speaker may
//! still go on. When more speech comes, the copy is given up between two runs of the model, and
//! the turn goes on from the state that heard no padding; the settled words stand until new ones
//! come. When the turn ends instead, a settle that is still running is finished, since the final
//! needs the same words: the end of a turn is decoded once, whichever of the two asked first, and a
//! break gives the settle up only when it drops the turn, not for a false start after the end. If
//! the settle was done before that, [`Recognizer::finish`] answers from it at once. Settled words
//! are `current` but never `stable`: when the speaker goes on, even their last word may change.
//!
//! **A final nobody waits for** takes with it what waits of its turn: the next of its windows the
//! thread comes to looks for the turn's end behind it, and finds its receiver closed. The look
//! goes over what waits of the turn, a few microseconds at most for a turn of two minutes.
//!
//! **Failures.** An error costs its turn the words and no other. After [`FAILURES_MAX`] turns in a
//! row, and when the thread is gone, also by a panic, [`Asr::fit`] says `Failing`; it does so
//! before the turn's answer is there or its channel closes, so no end of turn can leave as if
//! nothing had been said. A call of over [`CALL_MAX`] is `Stuck` for as long as it lasts.
//!
//! **After a restart** the core replays up to 180 s: 5,625 windows that come at once and fit, in
//! about 6 MB, with room for 82 s more. No settle runs in the middle of them, since more always
//! waits behind it. The slow PC took 0.47 s for a second of audio (docs/research, 2026-10-11), so
//! ten seconds of speech have their words after 5 s. At worst all 180 s are speech: a first turn
//! of 120 s then has its words after 57 s, what was said last after 85 s, and what is said
//! meanwhile waits behind them, ever less, until the thread has caught up after 160 s. No other
//! source is heard as long as the microphone's windows wait. Two live streams take 0.94 s of each
//! second there, so the slow PC carries two and no third. These times hold for finals that are
//! awaited; a replayed turn whose final is dropped is not decoded at all.
//!
//! **Prior art.** Moshi's server, sherpa-onnx's streaming server and Handy;
//! docs/wp/WP4-voice.md says what was read, what is the same and what is better here.

use std::collections::{BTreeMap, VecDeque};
use std::convert::Infallible;
use std::io;
use std::mem::take;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use eileen_contracts::speech::{AUDIO_FRAME_SAMPLES, LanguageSupport};
use eileen_stdx::clock::Clock;
use eileen_stdx::thread::spawn_named;
use eileen_trace::names;
use tokio::sync::{oneshot, watch};

use crate::decoder::{DecodeError, Decoder, Flushed, Item, Work};
use crate::lane::{self, Beat, Bell, LoadFailed, Loading, Unfit};
use crate::listen::{Final, Heard, Partial, Recognizer};
use crate::synth::Stop;

/// The items that may wait, about 8.5 MB of windows: more than the 5,625 windows of the core's
/// ring, which a restart brings at once.
const WAITING_MAX: usize = 8_192;

/// The PC's microphone, whose items go first.
const MICROPHONE: u16 = 0;

/// The turns in a row that the decoder may fail on before it counts as broken.
const FAILURES_MAX: u32 = 3;

/// How long one call into the decoder may take. A run of the real model takes a quarter of a
/// second on the slow PC.
const CALL_MAX: Duration = Duration::from_secs(30);

/// The engine, as the log names it.
const ENGINE: &str = "speech recognition";

/// The recognizer behind every source, on a thread of its own. Dropping it stops the thread and
/// does not wait for that; [`Asr::ended`] does.
pub(crate) struct Asr {
    queue: Arc<Queue>,
    bell: Bell,
    beat: Beat,
    stop: Stop,
    languages: LanguageSupport,
    cost: Option<Duration>,
    thread: Option<Thread>,
}

/// The thread, and a channel that closes as the last thing it does.
struct Thread {
    handle: JoinHandle<()>,
    gone: oneshot::Receiver<Infallible>,
}

impl Asr {
    /// Starts the thread on `decoder`, warmed up, whose windows take `cost`. `stop` is set when
    /// the thread has to end: a decoder that hooks its runs on it is not waited for.
    #[cfg(test)]
    pub(crate) fn start<D: Decoder>(
        decoder: D,
        stop: Stop,
        cost: Option<Duration>,
        clock: Arc<dyn Clock>,
    ) -> io::Result<Self> {
        let starting = Self::spawn(move || Ok((decoder, cost)), stop, clock)?;
        starting.wait(Duration::MAX).map_err(|(why, _)| io::Error::other(why))
    }

    /// Starts the thread, which loads its decoder with `load` and warms it up there, where it will
    /// run, and gives its cost too. The thread is there when this returns; the decoder is once
    /// [`Starting::wait`] says so.
    pub(crate) fn spawn<D: Decoder>(
        load: impl FnOnce() -> Result<(D, Option<Duration>), String> + Send + 'static,
        stop: Stop,
        clock: Arc<dyn Clock>,
    ) -> io::Result<Starting> {
        let (queue, bell, beat) = (Arc::new(Queue::default()), Bell::default(), Beat::new(clock));
        let (loaded, loading) = lane::loading();
        let (last, gone) = oneshot::channel();
        let worker = (Arc::clone(&queue), bell.clone(), beat.clone());
        let handle = spawn_named("eileen-asr", move || {
            // Declared first, so dropped last, also by a panic: whoever sees this close finds the
            // decoder gone.
            let _last = last;
            let (decoder, cost) = match load() {
                Ok(engine) => engine,
                Err(why) => return loaded.say(Err(why)),
            };
            loaded.say(Ok((decoder.languages(), cost)));
            let (queue, bell, beat) = worker;
            let worker = Worker {
                decoder,
                queue,
                bell,
                beat,
                turns: BTreeMap::new(),
                answer: None,
                failures: 0,
            };
            worker.run();
        })?;
        let thread = Some(Thread { handle, gone });
        let asr =
            Self { queue, bell, beat, stop, languages: LanguageSupport::Any, cost: None, thread };
        Ok(Starting { asr, loading })
    }

    /// What one window took when the decoder was warmed up.
    pub(crate) const fn cost(&self) -> Option<Duration> {
        self.cost
    }

    /// The recognizer for `source`, once for each.
    pub(crate) fn stream(&self, source: u16) -> Stream {
        let (partials, words) = watch::channel(Words::default());
        self.queue.lock().partials.insert(source, partials);
        Stream {
            turn: self.queue.new_turn(),
            queue: Arc::clone(&self.queue),
            words,
            source,
            given: 0,
            lost: false,
            languages: self.languages.clone(),
            cost: self.cost,
        }
    }

    /// Waits until a partial has changed, a final is there or the thread is gone, as
    /// [`Stages::ready`](crate::pipe::Stages::ready) does. Cancel safe.
    pub(crate) async fn ready(&self) {
        self.bell.rung().await;
    }

    /// Whether the thread still works, as [`Stages::fit`](crate::pipe::Stages::fit) asks.
    pub(crate) fn fit(&self) -> Result<(), Unfit> {
        let over = self.queue.lock().over.clone();
        if let Some(why) = over {
            return Err(Unfit::Failing { engine: ENGINE, why });
        }
        if self.beat.running().is_some_and(|taken| taken > CALL_MAX) {
            return Err(Unfit::Stuck { engine: ENGINE });
        }
        Ok(())
    }

    /// Ends the thread, and is done once it and the decoder it dropped are gone. It has no limit
    /// of its own, since a call that hangs may never return: `run` puts one around the ends of all
    /// engines together, polled side by side so that all are stopped at once, and leaves without
    /// whichever is late.
    pub(crate) async fn ended(mut self) {
        self.stop();
        let Some(Thread { handle, gone }) = self.thread.take() else { return };
        // Nothing is sent on it: it closes.
        drop(gone.await);
        // The thread has only to return, so this does not hold up the task. If it panicked, it said
        // so on stderr then.
        drop(handle.join());
    }

    fn stop(&self) {
        // First, so that a run the hook cuts short is not taken for a failure.
        self.queue.end("it was stopped");
        self.stop.stop();
    }
}

/// The recognizer's thread while its decoder loads.
pub(crate) struct Starting {
    asr: Asr,
    loading: Loading<(LanguageSupport, Option<Duration>)>,
}

impl Starting {
    /// Waits for the decoder, for at most `within`. A load that failed, or was late, gives the
    /// thread back with why, for whoever ends the process to wait for: [`Asr::ended`] stops it,
    /// and it ends once the load returns.
    pub(crate) fn wait(self, within: Duration) -> Result<Asr, (LoadFailed, Box<Asr>)> {
        let Self { mut asr, loading } = self;
        match loading.wait(within) {
            Ok(loaded) => {
                (asr.languages, asr.cost) = loaded;
                Ok(asr)
            }
            Err(why) => Err((why, Box::new(asr))),
        }
    }
}

impl Drop for Asr {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The words of one source's turn, as far as the thread has them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Words {
    /// The turn's number; 0 is none.
    turn: u64,
    heard: Heard,
    /// How many windows they are all the words of. `None` for words that came as the windows did,
    /// which lack the turn's last half second: the model decodes 560 ms at a time.
    covers: Option<u64>,
}

/// One source's end of the thread.
pub(crate) struct Stream {
    queue: Arc<Queue>,
    words: watch::Receiver<Words>,
    source: u16,
    /// The number of the turn that is open, or that the next window opens.
    turn: u64,
    /// The turn's windows so far.
    given: u64,
    /// The queue had no room for part of the turn, or the thread is gone.
    lost: bool,
    languages: LanguageSupport,
    cost: Option<Duration>,
}

impl Stream {
    /// Sends the thread what the turn cannot do without, and says whether it did. A turn whose
    /// words can no longer be whole is not worth decoding, so it makes room for the next one.
    fn send(&mut self, work: Work) -> bool {
        let Self { source, turn, .. } = *self;
        if !self.lost && !self.queue.push(Item { source, turn, work }) {
            self.lost = true;
            self.forget();
        }
        !self.lost
    }

    /// Has the thread drop the turn, if it can hold it: a turn number the stream has sent no
    /// window of could be larger than the open turn of a stream that replaced this one.
    fn forget(&self) {
        if self.given > 0 {
            self.queue.forget(self.source, self.turn);
        }
    }

    fn next_turn(&mut self) {
        self.turn = self.queue.new_turn();
        self.given = 0;
        self.lost = false;
    }
}

impl Drop for Stream {
    /// A source that goes takes its turn with it, and its words' channel.
    fn drop(&mut self) {
        self.forget();
        let mut waiting = self.queue.lock();
        let ours = waiting.partials.get(&self.source).map(watch::Sender::subscribe);
        let partials = if ours.is_some_and(|ours| ours.same_channel(&self.words)) {
            waiting.partials.remove(&self.source)
        } else {
            None
        };
        drop(waiting);
        drop(partials);
    }
}

impl Recognizer for Stream {
    fn accept(&mut self, window: &[i16; AUDIO_FRAME_SAMPLES]) {
        self.given += 1;
        self.send(Work::Window(Box::new(*window)));
    }

    fn settle(&mut self) {
        let Self { source, turn, lost, .. } = *self;
        // Without room for it the turn's words come with its final.
        if !lost {
            self.queue.push(Item { source, turn, work: Work::Settle });
        }
    }

    /// `current` says that a settle covers every window. Words that came as the windows did are
    /// behind them, and their last one may be half a word. None are `stable`: a speaker who goes
    /// on can change even settled words, which the padding decoded as the end.
    fn partial(&mut self) -> Partial {
        let words = self.words.borrow();
        let current = words.turn == self.turn && words.covers == Some(self.given);
        let text = if words.turn == self.turn { words.heard.text.clone() } else { String::new() };
        Partial { text, stable: false, current }
    }

    fn finish(&mut self) -> Final {
        let last = self.words.borrow().clone();
        let words = if last.turn == self.turn && last.covers == Some(self.given) {
            // The thread still holds the turn's state.
            self.forget();
            Final::Ready(last.heard)
        } else {
            let (answer, words) = oneshot::channel();
            if self.send(Work::Finish(answer)) {
                Final::Awaited(words)
            } else {
                Final::Ready(Heard::default())
            }
        };
        self.next_turn();
        words
    }

    fn reset(&mut self) {
        self.forget();
        self.next_turn();
    }

    fn languages(&self) -> LanguageSupport {
        self.languages.clone()
    }

    fn measured_cost(&self) -> Option<Duration> {
        self.cost
    }
}

/// What the sources and the thread share. Its lock is held for a look and never during a call into
/// the decoder, and nothing is dropped under it that could wake a task.
#[derive(Default)]
struct Queue {
    waiting: Mutex<Waiting>,
    /// An item came, or the end.
    came: Condvar,
    /// The turns numbered so far, over all sources, so that no number comes twice.
    turns: AtomicU64,
}

#[derive(Default)]
struct Waiting {
    microphone: VecDeque<Item>,
    others: VecDeque<Item>,
    /// The items refused for want of room.
    refused: u64,
    /// Where each source's words go.
    partials: BTreeMap<u16, watch::Sender<Words>>,
    /// The last turn of each source whose state the thread is to drop. It takes no place in the
    /// queue, so a turn is freed also when the queue is full, and holds one number for each source.
    forgotten: BTreeMap<u16, u64>,
    /// Why the thread takes no more, once it does not. Nothing waits from then on.
    over: Option<String>,
}

impl Waiting {
    /// The queue that `source` waits in.
    const fn of(&mut self, source: u16) -> &mut VecDeque<Item> {
        if source == MICROPHONE { &mut self.microphone } else { &mut self.others }
    }

    /// Whether the end of the turn waits, and nobody waits for its words.
    fn given_up(&self, source: u16, turn: u64) -> bool {
        self.behind(source).take_while(|item| item.turn == turn).any(|item| match &item.work {
            Work::Finish(answer) => answer.is_closed(),
            Work::Window(_) | Work::Settle | Work::Reset => false,
        })
    }

    /// What waits of `source`, in order.
    fn behind(&self, source: u16) -> impl Iterator<Item = &Item> {
        let queue = if source == MICROPHONE { &self.microphone } else { &self.others };
        queue.iter().filter(move |item| item.source == source)
    }
}

impl Queue {
    fn lock(&self) -> MutexGuard<'_, Waiting> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn new_turn(&self) -> u64 {
        self.turns.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// Puts `item` behind the others of its kind, unless there is no room or no thread.
    fn push(&self, item: Item) -> bool {
        let mut waiting = self.lock();
        if waiting.over.is_some() {
            return false;
        }
        if waiting.microphone.len() + waiting.others.len() >= WAITING_MAX {
            waiting.refused += 1;
            let times = waiting.refused;
            drop(waiting);
            tracing::warn!(
                name: names::CHANNEL_FULL, channel = "speech.asr", capacity = WAITING_MAX, times
            );
            return false;
        }
        waiting.of(item.source).push_back(item);
        drop(waiting);
        self.came.notify_one();
        true
    }

    /// Waits for the thread's next item; `None` is the end.
    fn next(&self) -> Option<Item> {
        let nothing = |waiting: &mut Waiting| {
            waiting.over.is_none()
                && waiting.forgotten.is_empty()
                && waiting.microphone.is_empty()
                && waiting.others.is_empty()
        };
        let mut waiting =
            self.came.wait_while(self.lock(), nothing).unwrap_or_else(PoisonError::into_inner);
        if let Some((source, turn)) = waiting.forgotten.pop_first() {
            // Before all else: nothing of the turn waits any more.
            return Some(Item { source, turn, work: Work::Reset });
        }
        let mut next = waiting.microphone.pop_front().or_else(|| waiting.others.pop_front());
        if let Some(Item { source, turn, work: work @ Work::Window(_) }) = &mut next
            && waiting.given_up(*source, *turn)
        {
            // Nobody waits for the turn's words, so its windows are not worth decoding. Only its
            // closed end goes with them, which wakes nobody.
            waiting.of(*source).retain(|item| (item.source, item.turn) != (*source, *turn));
            *work = Work::Reset;
        }
        drop(waiting);
        next
    }

    /// Takes back what waits of a turn, and has the thread drop its state, full queue or not.
    fn forget(&self, source: u16, turn: u64) {
        let mut waiting = self.lock();
        waiting.of(source).retain(|item| (item.source, item.turn) != (source, turn));
        let last = waiting.forgotten.entry(source).or_default();
        *last = (*last).max(turn);
        drop(waiting);
        self.came.notify_one();
    }

    /// Whether the end of turn `number` is still worth decoding on a copy: no break drops it (one
    /// drops it as [`Worker::reset`] does), and nothing of it waits, or its final, which needs the
    /// same words.
    fn wants_settled(&self, source: u16, number: u64) -> bool {
        let waiting = self.lock();
        let mut behind = waiting.behind(source).filter(|item| !matches!(item.work, Work::Settle));
        let kept = waiting.behind(source).any(|item| item.turn == number);
        waiting.over.is_none()
            && waiting.forgotten.get(&source).is_none_or(|&forgotten| forgotten < number || kept)
            && behind.next().is_none_or(|item| match &item.work {
                Work::Finish(answer) => !answer.is_closed(),
                Work::Window(_) | Work::Settle | Work::Reset => false,
            })
    }

    /// Hands `source` its words, and says whether they are news.
    fn publish(&self, source: u16, words: Words) -> bool {
        self.lock().partials.get(&source).is_some_and(|partials| {
            partials.send_if_modified(|last| {
                let news = *last != words;
                *last = words;
                news
            })
        })
    }

    /// Ends the queue. The first reason stands, and it is there before any final that waited is
    /// refused.
    fn end(&self, why: &str) {
        let mut waiting = self.lock();
        waiting.over.get_or_insert_with(|| why.to_owned());
        let left = (take(&mut waiting.microphone), take(&mut waiting.others));
        drop(waiting);
        drop(left);
        self.came.notify_one();
    }
}

/// The turn a source has open, on the thread.
struct Turn<S> {
    number: u64,
    /// `None` once the decoder failed on it.
    state: Option<S>,
    windows: u64,
    /// What its windows came to, without the end that only a flush decodes.
    text: String,
    /// The words of a flush that covers every window.
    settled: Option<Heard>,
}

/// What runs on the thread.
struct Worker<D: Decoder> {
    decoder: D,
    queue: Arc<Queue>,
    bell: Bell,
    beat: Beat,
    /// At most one for each source.
    turns: BTreeMap<u16, Turn<D::State>>,
    /// Where the words of the turn that is being ended go. It is kept here so that a panic closes
    /// it only after [`Worker::drop`] has said that the thread is gone.
    answer: Option<oneshot::Sender<Heard>>,
    /// The turns failed since the last one that was decoded to an end.
    failures: u32,
}

impl<D: Decoder> Worker<D> {
    fn run(mut self) {
        while let Some(Item { source, turn, work }) = self.queue.next() {
            match work {
                Work::Window(window) if self.opens(source, turn) => {
                    self.window(source, turn, &window);
                }
                Work::Settle if self.open(source).is_none_or(|open| open == turn) => {
                    self.settle(source);
                }
                Work::Finish(answer) => {
                    self.answer = Some(answer);
                    if self.open(source).is_none_or(|open| open == turn) {
                        self.finish(source);
                    } else {
                        // Of a stream that a new one of the source replaced: its turn is gone.
                        self.answered(Heard::default());
                    }
                }
                Work::Reset => self.reset(source, turn),
                Work::Window(_) | Work::Settle => {}
            }
        }
    }

    /// The number of the source's open turn.
    fn open(&self, source: u16) -> Option<u64> {
        self.turns.get(&source).map(|open| open.number)
    }

    /// Whether a window of `turn` goes on: it is of the open turn, or of a new one, which ends the
    /// open one. Only a larger number is new; an older turn is of a stream that a new one of the
    /// source replaced.
    fn opens(&mut self, source: u16, turn: u64) -> bool {
        let open = self.open(source);
        if open.is_some_and(|open| open < turn) {
            self.turns.remove(&source);
        }
        open.is_none_or(|open| open <= turn)
    }

    /// Drops the source's open turn if it is no later than `turn` and its end does not wait. A
    /// reset goes before all else in the queue, so what waits of an older turn still comes.
    fn reset(&mut self, source: u16, turn: u64) {
        let Some(open) = self.open(source) else { return };
        if open <= turn && !self.queue.lock().behind(source).any(|item| item.turn == open) {
            self.turns.remove(&source);
        }
    }

    fn window(&mut self, source: u16, number: u64, window: &[i16; AUDIO_FRAME_SAMPLES]) {
        let turn = self.turns.entry(source).or_insert_with(|| Turn {
            number,
            state: Some(self.decoder.open()),
            windows: 0,
            text: String::new(),
            settled: None,
        });
        turn.settled = None;
        let Some(state) = &mut turn.state else { return };
        if let Err(error) = self.beat.call(|| self.decoder.feed(state, window)) {
            self.failed(source, &error);
            return;
        }
        turn.windows += 1;
        let heard = self.decoder.heard(state);
        // Compared with the last words that came this way and not with those of a settle, which
        // the state may take a few windows to catch up with.
        if heard.text != turn.text {
            turn.text.clone_from(&heard.text);
            self.publish(source, Words { turn: number, heard, covers: None });
        }
    }

    fn settle(&mut self, source: u16) {
        let Some(turn) = self.turns.get_mut(&source) else { return };
        let (Some(state), None) = (&turn.state, &turn.settled) else { return };
        if self.queue.lock().behind(source).next().is_some() {
            return;
        }
        let number = turn.number;
        let mut copy = state.clone();
        let mut go_on = || self.queue.wants_settled(source, number);
        match self.beat.call(|| self.decoder.flush(&mut copy, &mut go_on)) {
            Ok(Flushed::Whole) => {
                let heard = self.decoder.heard(&copy);
                drop(copy);
                self.failures = 0;
                turn.settled = Some(heard.clone());
                let covers = Some(turn.windows);
                self.publish(source, Words { turn: number, heard, covers });
            }
            Ok(Flushed::GivenUp) => {}
            Err(error) => self.failed(source, &error),
        }
    }

    /// Ends the source's turn, whose answer waits in `answer`.
    fn finish(&mut self, source: u16) {
        let Some(answer) = &self.answer else { return };
        // Kept until the words are out: a state takes a moment to free.
        let mut turn = self.turns.remove(&source);
        let mut heard = Heard::default();
        if let Some(Turn { settled: Some(settled), .. }) = &mut turn {
            heard = take(settled);
        } else if let Some(Turn { state: Some(state), .. }) = &mut turn {
            let mut go_on = || !answer.is_closed() && self.queue.lock().over.is_none();
            match self.beat.call(|| self.decoder.flush(state, &mut go_on)) {
                Ok(Flushed::Whole) => {
                    self.failures = 0;
                    heard = self.decoder.heard(state);
                }
                // Nobody waits for the words, or the thread has to end.
                Ok(Flushed::GivenUp) => return,
                Err(error) => self.failed(source, &error),
            }
        }
        self.answered(heard);
    }

    fn answered(&mut self, heard: Heard) {
        if let Some(answer) = self.answer.take() {
            // It comes back when nobody waits any more.
            drop(answer.send(heard));
            self.bell.ring();
        }
    }

    fn publish(&self, source: u16, words: Words) {
        if self.queue.publish(source, words) {
            self.bell.ring();
        }
    }

    /// Notes a failure, from which on the turn of `source` has no words.
    fn failed(&mut self, source: u16, DecodeError(why): &DecodeError) {
        if self.queue.lock().over.is_some() {
            // The thread was told to end, which cuts a run short. A final it cut has no words,
            // and is closed rather than answered as if nothing had been said.
            self.answer = None;
            return;
        }
        if let Some(turn) = self.turns.get_mut(&source) {
            turn.state = None;
        }
        self.failures += 1;
        tracing::warn!(source, why, "the recognizer failed, so this turn has no words");
        if self.failures == FAILURES_MAX {
            self.queue.end(&format!("{FAILURES_MAX} turns in a row failed, the last with: {why}"));
        }
    }
}

impl<D: Decoder> Drop for Worker<D> {
    /// Runs before any field is dropped, `answer` and the decoder among them.
    fn drop(&mut self) {
        self.queue.end("its thread is gone");
        self.bell.ring();
    }
}

#[cfg(test)]
mod tests;
