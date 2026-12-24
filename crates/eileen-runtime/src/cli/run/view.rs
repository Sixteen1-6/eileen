//! The console view of a run (`eileen run --console`, BUILD.md sections 3.5 and 6.4): the bus the
//! core's events go out on, a copy of what the core wants shown and said ([`tee`]), and
//! [`Console::follow`] on a thread of its own, since a terminal can stop taking output for as long
//! as it likes and must never hold a runtime worker.
//!
//! - **Its end.** The bus stops with the other components and the view ends once it has printed
//!   what the bus kept, so the last lines of a run are printed. A terminal that has stopped taking
//!   output is not waited for past [`LAST_LINES_WITHIN`]: the process then ends without them.
//! - **An output that is gone** (a closed pipe) ends the view with one `component.ended` line, and
//!   the run goes on.

use std::io::Write;
use std::time::Duration;

use eileen_contracts::ports::Component;
use eileen_stdx::thread::spawn_named;
use eileen_trace::names;
use tokio::runtime::Handle;
use tokio::sync::oneshot;
use tokio::time::timeout;

use crate::bus;
use crate::cli::CliError;
use crate::console::Console;

mod tee;

/// The view's thread, and the name its end is logged under. Linux keeps 15 bytes of it.
const NAME: &str = "eileen-console";

/// How long a run that has ended waits for the view to print its last lines.
const LAST_LINES_WITHIN: Duration = Duration::from_secs(1);

/// A view that is running.
#[derive(Debug)]
pub(super) struct View {
    /// Resolves when the view's thread has ended: its sender goes with it.
    over: oneshot::Receiver<()>,
}

/// Adds the bus to `components` and prints its events on `out`, from the first one on, with what
/// is new on the screen the core sends. Needs the process's tokio runtime entered.
pub(super) fn start(
    components: &mut Vec<Box<dyn Component>>,
    out: impl Write + Send + 'static,
) -> Result<View, CliError> {
    let (bus, handle) = bus::bounded(bus::CAPACITY);
    let mut events = handle.subscribe();
    let mut screen = tee::watch(components);
    let runtime = Handle::current();
    let (running, over) = oneshot::channel::<()>();
    spawn_named(NAME, move || {
        if let Err(error) = runtime.block_on(Console::new(out).follow(&mut events, &mut screen)) {
            tracing::warn!(
                name: names::COMPONENT_ENDED,
                component = NAME,
                outcome = "error",
                "pii.message" = %error,
            );
        }
        drop(running);
    })
    .map_err(|error| CliError::Start("the console", error.kind()))?;
    components.push(Box::new(bus));
    Ok(View { over })
}

impl View {
    /// Waits for the last lines of a run whose components have ended.
    pub(super) async fn finish(self) {
        // Either the thread ended, or the terminal takes no output and is left behind.
        let _printed_or_stalled = timeout(LAST_LINES_WITHIN, self.over).await;
    }
}

#[cfg(test)]
mod tests;
