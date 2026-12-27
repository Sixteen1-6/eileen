//! How a run starts (BUILD.md sections 3.3.3, 3.3.15 and 6.4): the core takes its first step
//! before any component starts, so what a core does by itself at its start, whatever its first
//! input is, waits for nobody. It starts the speech process, whose models take 10 to 20 s to
//! load, turns capture off when it starts muted, and interrupts the jobs its snapshot held
//! unfinished.
//!
//! - **The input.** The contracts have no input for "the run has started", and [`Core::step`]
//!   is the core's one way in, so the driver sends [`RUN_STARTED`], a timer no core sets: the
//!   core does nothing for a timer it does not know. `TimerId(0)` stands for the run's start
//!   until an amendment names it; this constant is the one place that does so. It says nothing
//!   untrue about the user or the PC, as a memory reading, a key press or an empty
//!   `StoreEvent::Loaded` would, and timers are the one family the driver makes itself. It takes `seq` 1 and its time as every
//!   input does and is recorded, so a strict replay, which begins before the core's first
//!   input, takes the same first step (section 3.3.16). A trimmed scenario leaves it out with
//!   every other timer, so a replayer that starts a fresh core gives it a first step of its own.
//! - **The order.** The first step's effects are in the components' queues before the first of
//!   them starts, so the audio component finds a mute before it opens the microphone. Nobody
//!   takes them yet, so each queue has room for all of them: a snapshot's many unfinished jobs
//!   cannot hold up the start.
//! - **Once.** A [`Driver`] is used up by its run, which starts once, and a core that starts
//!   again has a driver of its own. A run asked to stop before it starts takes no step and
//!   starts nothing, and neither does one whose core panics on this step.
//!
//! Prior art read, ideas only: iced (`winit/src/lib.rs`, commit 1778a675d3) runs the task its
//! program's boot returns before it takes the first event; Bevy
//! (`crates/bevy_app/src/main_schedule.rs`, commit addd6a4822) runs its startup schedules once,
//! ahead of the first update, behind a flag; controller-runtime
//! (`pkg/internal/controller/controller.go`, commit 2d47743cb3) makes its queue before the
//! sources that fill it and refuses a second start; Home Assistant (`homeassistant/core.py`,
//! commit c26a7bc568) announces its start on its bus once its parts are up. As in those, the
//! first work waits for no event. Better here: that step is an input like any other, so a
//! recording holds it, and what it asks for is waiting before the parts it is for start.
//!
//! [`Core::step`]: eileen_core::Core::step
//! [`Driver`]: super::Driver

use std::num::NonZeroUsize;
use std::path::Path;

use eileen_contracts::core_io::{Input, TimerId};
use eileen_contracts::ids::{Envelope, MonoTime, SessionId, TraceCtx};
use eileen_contracts::ports::{Component, ComponentCtx};
use eileen_rt::channel::{self, Sender};

use super::{Effects, Flow, Inputs, Run, RunError, Task};

/// The timer that gives the core its first step. `TimerId(0)` stands for the run's start until
/// an amendment names it in the contracts: `TimerId`'s own comment says "a timer the core set",
/// and the core never set this one. The core numbers its own from 1, so 0 is never one of them.
pub(super) const RUN_STARTED: TimerId = TimerId(0);

impl Run {
    /// Steps the core for the first time, puts what it asks for in the queues of `components`
    /// (each with room for `effects`, or for all of that when it is more), then starts them.
    pub(super) async fn start(
        &mut self,
        components: Vec<Box<dyn Component>>,
        sink: Sender<Envelope<Input>>,
        data_dir: &Path,
        session: SessionId,
        effects: NonZeroUsize,
    ) -> Result<Flow, RunError> {
        if self.shutdown.is_triggered() {
            return Ok(Flow::Stop);
        }
        let mono = self.stamp(MonoTime(0));
        let first = self.advance(TraceCtx::default(), Input::Timer(RUN_STARTED), mono);
        let room = NonZeroUsize::new(first.len()).map_or(effects, |all| all.max(effects));
        let mut waiting = Vec::with_capacity(components.len());
        for component in components {
            let (outlet, effects) = channel::bounded(component.name(), room);
            self.outlets.push(Some(outlet));
            let ctx = ComponentCtx {
                inputs: Box::new(Inputs(sink.clone())),
                effects: Box::new(Effects(effects)),
                data_dir: data_dir.to_path_buf(),
                session,
                shutdown: Box::new(self.shutdown.clone()),
            };
            waiting.push((component, ctx));
        }
        if self.carry(first).await? == Flow::Stop {
            return Ok(Flow::Stop);
        }
        for (component, ctx) in waiting {
            let name = component.name();
            let handle = eileen_rt::task::spawn(name, component.start(ctx));
            self.tasks.push(Some(Task { name, handle }));
        }
        Ok(Flow::Continue)
    }
}
