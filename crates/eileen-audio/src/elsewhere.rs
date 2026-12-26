//! What other programs do with sound (BUILD.md section 2.8, "During a call" and rules 3 to 5): a
//! small component beside the audio one that looks four times a second and tells the core when
//! another program starts or stops using a microphone, and when one starts or stops playing.
//!
//! - **What a look is** comes from the operating system: `programs` on a Mac, through
//!   `eileen-audio-mac`. The component knows none of it, so its rules are tested everywhere.
//! - **The first look is always told**, also when nobody uses anything, so a core that heard
//!   nothing knows that nobody looks.
//! - **A use that starts and ends.** A microphone counts at the first look that sees it, since what
//!   is said in a call must not reach a model: the core knows of it within half a second, which is
//!   what it allows for (`TAKE_GUARD` in `eileen-core`'s `call_frames`, 512 ms). Playing counts
//!   once it has gone on for a second and a half, so that a short alert does not. Either is over
//!   after a second and a half without it, so that a call that changes devices, or a gap between
//!   two songs, does not count as an end.
//! - **Looks that fail.** A look asks another process and may never return, so it runs on the
//!   blocking pool, one at a time, and one that takes longer than the time between two looks is a
//!   miss. After five seconds of misses something counts as playing, for which the core is to ask
//!   for Eileen's name (rule 3; it does not yet), and the terminal tells the person that a call
//!   cannot be told. A microphone stays as it was last seen.
//! - An input that the core's full queue refuses is sent again after the next look, as it is then.
//!
//! Prior art read (docs/wp/WP13-macos.md, "Which programs use the microphone", has what was taken):
//! donethat-electron #18, Sapphire #176, side-huddle, and Mac Note Taker's description of Core
//! Audio's process objects.

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use eileen_contracts::core_io::{ActivityEvent, EffectFamily, Input};
use eileen_contracts::ids::{Envelope, MonoTime, TraceCtx, WallTime};
use eileen_contracts::ports::{Component, ComponentCtx, ComponentError, InputSink};
use eileen_rt::task::spawn_blocking;
use eileen_trace::names;
use tokio::task::JoinHandle;
use tokio::time::{Interval, MissedTickBehavior, interval, timeout};

/// How often the component looks.
const LOOK_EVERY: Duration = Duration::from_millis(250);
/// How many looks in a row see something play before it counts: a second and a half.
const PLAYS_AFTER: u32 = 6;
/// How many looks in a row see a use gone before it is over: a second and a half.
const OVER_AFTER: u32 = 6;
/// How many misses in a row make it unknown who uses sound: five seconds.
const UNKNOWN_AFTER: u32 = 20;

/// What programs other than Eileen do with sound at one moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Uses {
    /// One uses a microphone.
    pub microphone: bool,
    /// One plays.
    pub playing: bool,
}

/// One look at what other programs do with sound; `None` when it could not be told.
pub type Look = Arc<dyn Fn() -> Option<Uses> + Send + Sync>;

/// The programs on this Mac, but for Eileen's own process and what serves macOS itself.
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[must_use]
pub fn programs() -> Look {
    Arc::new(|| {
        let own = [std::process::id()];
        let found = eileen_audio_mac::elsewhere(&own).ok()?;
        Some(Uses { microphone: found.microphone, playing: found.playing })
    })
}

/// The component that tells the core what `look` sees, for as long as it runs. It takes no effect.
#[must_use]
pub fn component(look: Look) -> Box<dyn Component> {
    Box::new(Elsewhere { look })
}

struct Elsewhere {
    look: Look,
}

impl fmt::Debug for Elsewhere {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Elsewhere").finish_non_exhaustive()
    }
}

impl Component for Elsewhere {
    fn name(&self) -> &'static str {
        "elsewhere"
    }

    fn accepts(&self) -> &'static [EffectFamily] {
        &[]
    }

    fn start(
        self: Box<Self>,
        ctx: ComponentCtx,
    ) -> Pin<Box<dyn Future<Output = Result<(), ComponentError>> + Send>> {
        Box::pin(async move {
            // Kept to the end, though nothing is routed here.
            let ComponentCtx { inputs, shutdown, effects: _effects, .. } = ctx;
            let mut stop = shutdown.wait();
            let mut watch = Watch::new(self.look);
            loop {
                tokio::select! {
                    biased;
                    () = &mut stop => break,
                    () = watch.next(&*inputs) => {}
                }
            }
            Ok(())
        })
    }
}

/// The looks, one after the other.
struct Watch {
    look: Look,
    every: Interval,
    /// A look that did not answer in time and is still out.
    slow: Option<JoinHandle<Option<Uses>>>,
    heard: Heard,
}

impl Watch {
    fn new(look: Look) -> Self {
        let mut every = interval(LOOK_EVERY);
        every.set_missed_tick_behavior(MissedTickBehavior::Delay);
        Self { look, every, slow: None, heard: Heard::default() }
    }

    /// The next look, and what is new in it told to the core.
    async fn next(&mut self, inputs: &dyn InputSink) {
        self.every.tick().await;
        // A look that is still out is waited for again: a second one would only hang beside it.
        let mut looking = self.slow.take().unwrap_or_else(|| {
            let look = Arc::clone(&self.look);
            spawn_blocking("audio.elsewhere", move || look())
        });
        let seen = if let Ok(done) = timeout(LOOK_EVERY, &mut looking).await {
            // One that panicked is logged by the task and counts as a miss.
            done.ok().flatten()
        } else {
            self.slow = Some(looking);
            None
        };
        self.heard.look(seen);
        self.heard.tell(inputs);
    }
}

/// What the looks so far came to, and what the core was told of it.
#[derive(Debug, Default)]
struct Heard {
    microphone: Use,
    playing: Use,
    misses: u32,
}

/// One use of sound.
#[derive(Debug, Default)]
struct Use {
    /// Whether it is on; `None` before the first look that could tell.
    on: Option<bool>,
    /// How many looks in a row saw the opposite.
    against: u32,
    /// What the core was told last.
    told: Option<bool>,
}

impl Heard {
    fn look(&mut self, seen: Option<Uses>) {
        let Some(seen) = seen else {
            self.misses = self.misses.saturating_add(1);
            if self.misses == UNKNOWN_AFTER {
                self.playing.set(true);
                let said = if self.microphone.on == Some(true) {
                    "Eileen cannot tell any more whether the call in another program goes on, so \
                     she stays quiet. If it is over, start her again."
                } else {
                    "Eileen cannot tell whether another program is in a call, so mute her while \
                     you are in one."
                };
                tracing::warn!(
                    name: names::SOUND_DEVICE,
                    device = "microphone",
                    state = "unknown",
                    "{said}",
                );
            }
            return;
        };
        if self.misses >= UNKNOWN_AFTER {
            tracing::warn!(
                name: names::SOUND_DEVICE,
                device = "microphone",
                state = "known",
                "Eileen can tell again whether another program is in a call.",
            );
        }
        self.misses = 0;
        self.microphone.see(seen.microphone, 1);
        self.playing.see(seen.playing, PLAYS_AFTER);
    }

    /// Tells the core what it does not know yet, in words for a person too where it changes what
    /// Eileen does.
    fn tell(&mut self, inputs: &dyn InputSink) {
        if let Some(on) = self.microphone.news()
            && send(inputs, ActivityEvent::MicInUseElsewhere(on))
        {
            let before = self.microphone.told.replace(on);
            if on {
                tracing::warn!(
                    name: names::SOUND_DEVICE,
                    device = "microphone",
                    state = "elsewhere",
                    "Another program uses the microphone, so Eileen takes it for a call: she says \
                     nothing aloud, and listens only to what begins with her name. `eileen doctor \
                     audio` says which program it is.",
                );
            } else if before.is_some() {
                tracing::warn!(
                    name: names::SOUND_DEVICE,
                    device = "microphone",
                    state = "ours",
                    "No other program uses the microphone any more: Eileen speaks again.",
                );
            }
        }
        if let Some(playing) = self.playing.news()
            && send(inputs, ActivityEvent::OtherAudio { playing })
        {
            self.playing.told = Some(playing);
            tracing::info!(playing, "another program plays sound");
        }
    }
}

impl Use {
    /// Takes one look: `on_after` in a row turn it on, [`OVER_AFTER`] off. The first counts as it
    /// is.
    const fn see(&mut self, seen: bool, on_after: u32) {
        match self.on {
            Some(on) if on != seen => {
                self.against = self.against.saturating_add(1);
                if self.against >= if seen { on_after } else { OVER_AFTER } {
                    self.set(seen);
                }
            }
            Some(_) => self.against = 0,
            None => self.set(seen),
        }
    }

    const fn set(&mut self, on: bool) {
        self.on = Some(on);
        self.against = 0;
    }

    fn news(&self) -> Option<bool> {
        self.on.filter(|_| self.on != self.told)
    }
}

/// Whether the core's queue took `event`.
fn send(inputs: &dyn InputSink, event: ActivityEvent) -> bool {
    let input = Envelope {
        seq: 0,
        at: WallTime(0),
        mono: MonoTime(0),
        ctx: TraceCtx::default(),
        body: Input::Activity(event),
    };
    inputs.send(input).is_ok()
}
