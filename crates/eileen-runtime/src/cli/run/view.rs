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
//! - **The mute key.** On macOS, in a terminal of the run's own, `m` mutes and unmutes
//!   ([`keys`], [`tty`]). The muted line names it, and so does the core where a click may not
//!   unmute. The terminal gets its modes back when the view ends, however the run ends.

use std::io::Write;
use std::sync::Arc;
use std::time::Duration;

use eileen_contracts::ports::Component;
use eileen_core::{CoreConfig, MuteKey};
use eileen_stdx::clock::Clock;
use eileen_stdx::thread::spawn_named;
use eileen_trace::names;
use tokio::runtime::Handle;
use tokio::sync::{oneshot, watch};
use tokio::time::timeout;

use crate::bus;
use crate::cli::CliError;
use crate::console::Console;

pub(crate) mod keys;
mod tee;
#[cfg(target_os = "macos")]
mod tty;

/// The view's thread, and the name its end is logged under. Linux keeps 15 bytes of it.
const NAME: &str = "eileen-console";

/// How long a run that has ended waits for the view to print its last lines.
const LAST_LINES_WITHIN: Duration = Duration::from_secs(1);

/// A view that is running.
pub(super) struct View {
    /// Resolves when the view's thread has ended: its sender goes with it.
    over: oneshot::Receiver<()>,
    /// Keeps the terminal in the key's mode; dropped last.
    held: Option<Box<dyn Send>>,
}

impl std::fmt::Debug for View {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("View").field("keys", &self.held.is_some()).finish_non_exhaustive()
    }
}

/// The mute key of the terminal the run is in, where there is one: on macOS only, where nothing
/// else unmutes yet ([`keys`] says why).
#[cfg(target_os = "macos")]
pub(super) fn terminal_keys(clock: &Arc<dyn Clock>) -> Option<keys::KeySource> {
    let (held, pressed) = tty::open()?;
    Some(keys::KeySource { pressed, held: Box::new(held), clock: Arc::clone(clock) })
}

/// None: the shell's hotkey mutes and unmutes here.
#[cfg(not(target_os = "macos"))]
pub(super) const fn terminal_keys(_clock: &Arc<dyn Clock>) -> Option<keys::KeySource> {
    None
}

/// Adds the bus to `components` and prints its events on `out`, from the first one on, with what
/// is new on the screen the core sends, and with `keys` a press of the mute key, of which the core
/// hears through its `config`. With `words` it prints the words that were not for Eileen, which
/// only a terminal may get. Needs the process's tokio runtime entered.
pub(super) fn start(
    components: &mut Vec<Box<dyn Component>>,
    config: &mut CoreConfig,
    out: impl Write + Send + 'static,
    keys: Option<keys::KeySource>,
    words: bool,
) -> Result<View, CliError> {
    let (bus, handle) = bus::bounded(bus::CAPACITY);
    let mut events = handle.subscribe();
    let mut screen = tee::watch(components);
    let (mut console, held) = match keys {
        Some(keys::KeySource { pressed, held, clock }) => {
            let (printed, seen) = watch::channel(None);
            components.push(Box::new(keys::Keys { pressed, printed: seen, clock }));
            config.mute_key = Some(MuteKey::Terminal);
            (Console::new(out).with_keys(printed), Some(held))
        }
        None => (Console::new(out), None),
    };
    if words {
        console = console.with_words();
    }
    let runtime = Handle::current();
    let (running, over) = oneshot::channel::<()>();
    spawn_named(NAME, move || {
        if let Err(error) = runtime.block_on(console.follow(&mut events, &mut screen)) {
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
    Ok(View { over, held })
}

impl View {
    /// Waits for the last lines of a run whose components have ended.
    pub(super) async fn finish(self) {
        let Self { over, held } = self;
        // Either the thread ended, or the terminal takes no output and is left behind.
        let _printed_or_stalled = timeout(LAST_LINES_WITHIN, over).await;
        // Then the terminal gets its modes back.
        drop(held);
    }
}

#[cfg(test)]
mod tests;
