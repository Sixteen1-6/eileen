//! The server behind the tools (BUILD.md section 2.6): a call comes in, the rules of this crate judge
//! it, the platform reads the desktop, and the answer goes back twice, as text for the model and as
//! the tool's result struct for a recipe.
//!
//! It knows no operating system and no MCP. [`Setup`] brings the platform's traits, and the sidecar
//! hands it each [`Call`]. What asks the platform something runs on the blocking pool, and nobody
//! waits for it longer than the tool may take.
//!
//! Every tool that [`crate::specs`] lists is answered here.
//!
//! - **What is told is true now.** Every call reads the desktop anew, and names what it could not
//!   read (`desk`).
//! - **A private window keeps its text.** One of a private browser window or of an app in
//!   `permissions.private_apps` is told with its app and its place, and nothing else of it reaches
//!   an answer.
//! - **An answer fits its budget.** A list holds whole lines and counts those that do not fit. A long
//!   text ends in an ellipsis.
//!
//! What is in a window is read for one caller and kept for its next calls (`inside`).

use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use eileen_contracts::core_io::{Content, Rung, ToolResult};
use eileen_contracts::desktop::{WindowInfo, sanitize};
use eileen_contracts::ids::{MonoTime, ToolName, Untrusted};
use eileen_contracts::jobs::{CallOrigin, ObservedSource};
use eileen_platform::{Automation, Grounding, PlatformError};
use eileen_rt::task;
use eileen_stdx::clock::Clock;
use eileen_trace::redact::Redactor;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::time::timeout;

use crate::categories::{AppCategories, CategoriesError, Category, WindowFacts};
use crate::guard::{Guard, Refusal};
use crate::hangs::NotAnswering;
use crate::selection::{MAX_SELECTION_CHARS, NoSelection};
use crate::snapshots::{SnapshotError, Snapshots};
use crate::specs::LONGEST;
use crate::tree::{self, TreeError};
use crate::wait::{Cannot, WaitError};

mod desk;
mod inside;
mod look;
mod waiting;
mod words;

use desk::Desk;

/// How much of why a call has no answer the model reads, in characters. It can repeat an argument,
/// or what the system says.
const LONGEST_REASON: usize = 300;

/// What the server works with.
pub struct Setup {
    /// What is on screen.
    pub grounding: Arc<dyn Grounding>,
    /// What is in a window.
    pub automation: Arc<dyn Automation>,
    /// The time.
    pub clock: Arc<dyn Clock>,
    /// The process's own, which knows the secrets that are registered with it.
    pub redactor: Arc<Redactor>,
    /// The apps in `permissions.private_apps`.
    pub private_apps: Vec<String>,
    /// A random number, from which states and reads are counted, so that a number from before a
    /// restart does not come to mean another one.
    pub first: u32,
}

impl fmt::Debug for Setup {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Setup").finish_non_exhaustive()
    }
}

/// A call of a tool.
#[derive(Debug, Clone, PartialEq)]
pub struct Call {
    /// Who makes it. What is in a window is kept for them alone.
    pub caller: CallOrigin,
    /// The tool.
    pub tool: ToolName,
    /// Its arguments, as they came.
    pub args: Untrusted<Value>,
}

/// What a call gave.
#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    /// The result.
    pub result: ToolResult,
    /// What it counts as having seen (section 2.12).
    pub observed: Option<ObservedSource>,
}

/// Why a call has no answer, in words for the model.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
enum Failure {
    #[error("there is no tool {0} here")]
    NoTool(ToolName),
    #[error("the arguments do not fit the tool: {0}")]
    Arguments(String),
    #[error("the desktop took too long to answer: try again")]
    Slow,
    #[error("no window has the hwnd {0} now: list the windows again")]
    NoWindow(i64),
    #[error("that window is hidden or on another desktop, where nothing in it can be read")]
    Hidden,
    #[error("only the window in front has marked text, and hwnd {0} is not in front")]
    NotInFront(i64),
    #[error("the desktop changed while it was read: try again")]
    Unsettled,
    #[error("what has the focus is not in the window in front, so nothing there counts as marked")]
    Elsewhere,
    #[error("the app did not answer in time: try again, or ask the user to look at it")]
    NoAnswer,
    #[error(transparent)]
    NotAnswering(#[from] NotAnswering),
    #[error(transparent)]
    Refused(#[from] Refusal),
    #[error(transparent)]
    Snapshot(#[from] SnapshotError),
    #[error(transparent)]
    Tree(#[from] TreeError),
    #[error(transparent)]
    Selection(#[from] NoSelection),
    #[error(transparent)]
    Wait(#[from] WaitError),
    #[error(transparent)]
    Cannot(#[from] Cannot),
    #[error("{0}")]
    Platform(PlatformError),
    #[error("something went wrong inside Eileen's desktop control")]
    Broken,
}

impl Failure {
    /// The words for the model, on one line, since some can come from the system or from the call.
    fn told(&self) -> String {
        let words = self.to_string();
        tree::clean(&words.split_whitespace().collect::<Vec<_>>().join(" "), LONGEST_REASON)
    }
}

impl From<PlatformError> for Failure {
    fn from(error: PlatformError) -> Self {
        let is_late = matches!(error, PlatformError::DeadlineExceeded { .. });
        if is_late { Self::NoAnswer } else { Self::Platform(error) }
    }
}

/// What a handler gives.
struct Reply {
    text: String,
    output: Value,
    rung: Rung,
    observed: Option<ObservedSource>,
}

impl Reply {
    fn new(
        text: String,
        output: &impl Serialize,
        (observed, rung): (ObservedSource, Rung),
    ) -> Result<Self, Failure> {
        let mut output = serde_json::to_value(output).map_err(|_| Failure::Broken)?;
        clean(&mut output);
        Ok(Self { text, output, rung, observed: Some(observed) })
    }
}

/// Takes out of every text what hides it from the user ([`sanitize`]). An ellipsis stands for the
/// end of a long one.
fn clean(value: &mut Value) {
    match value {
        Value::String(text) => {
            let whole = sanitize(text, usize::MAX).into_inner();
            *text = if whole.chars().nth(MAX_SELECTION_CHARS).is_some() {
                whole.chars().take(MAX_SELECTION_CHARS - 1).chain(['\u{2026}']).collect()
            } else {
                whole
            };
        }
        Value::Array(values) => values.iter_mut().for_each(clean),
        Value::Object(fields) => fields.values_mut().for_each(clean),
        Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }
}

/// The server. A clone is the same one.
#[derive(Clone)]
pub struct Server(Arc<Shared>);

impl fmt::Debug for Server {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Server").finish_non_exhaustive()
    }
}

/// What the calls share.
struct Shared {
    desk: Desk,
    automation: Arc<dyn Automation>,
    clock: Arc<dyn Clock>,
    redactor: Arc<Redactor>,
    categories: AppCategories,
    snapshots: Mutex<Snapshots>,
}

impl Server {
    /// A server that works with what `setup` brings.
    ///
    /// # Errors
    ///
    /// [`CategoriesError`] when the compiled-in list of apps is broken, which its tests rule out.
    pub fn new(setup: Setup) -> Result<Self, CategoriesError> {
        let Setup { grounding, automation, clock, redactor, private_apps, first } = setup;
        let guard = Guard::new(&private_apps);
        let desk = Desk::new(grounding, Arc::clone(&clock), Arc::clone(&redactor), guard, first);
        Ok(Self(Arc::new(Shared {
            desk,
            categories: AppCategories::builtin()?,
            snapshots: Mutex::new(Snapshots::new(first)),
            automation,
            clock,
            redactor,
        })))
    }

    /// Answers a call. When the future is dropped or its time is up, the platform may still be busy
    /// with what it was asked, and nobody uses the answer.
    pub async fn call(&self, call: Call) -> Answer {
        let began = self.0.now();
        let reply = self.answer(call).await;
        let nanos = self.0.now().0.saturating_sub(began.0);
        let duration_ms = u32::try_from(nanos / 1_000_000).unwrap_or(u32::MAX);
        let is_error = reply.is_err();
        let (text, output, rung, observed) = match reply {
            Ok(Reply { text, output, rung, observed }) => {
                (text, Some(Untrusted::new(output)), Some(rung), observed)
            }
            Err(failure) => (failure.told(), None, None, None),
        };
        let content = vec![Content::Text(Untrusted::new(text))];
        let result =
            ToolResult { content, is_error, verification: None, output, duration_ms, rung };
        Answer { result, observed }
    }

    async fn answer(&self, call: Call) -> Result<Reply, Failure> {
        let Call { caller, tool, args } = call;
        let args = args.into_inner();
        match tool.as_str() {
            "desktop_state" => {
                let args = read(args)?;
                self.0.apart(move |shared| shared.state(args)).await
            }
            "desktop_windows" => {
                let args = read(args)?;
                self.0.apart(move |shared| shared.windows(args)).await
            }
            "desktop_tree" => {
                let args = read(args)?;
                self.0.apart(move |shared| shared.tree(&caller, &args)).await
            }
            "desktop_selection" => {
                let args = read(args)?;
                self.0.apart(move |shared| shared.selection(args)).await
            }
            "desktop_wait_for" => self.0.wait_for(caller, read(args)?).await,
            _ => Err(Failure::NoTool(tool)),
        }
    }
}

/// A tool's arguments as its struct. The model reads what is wrong with them.
fn read<T: DeserializeOwned>(args: Value) -> Result<T, Failure> {
    serde_json::from_value(args).map_err(|error| Failure::Arguments(error.to_string()))
}

impl Shared {
    fn now(&self) -> MonoTime {
        self.clock.mono()
    }

    /// Does `work`, which asks the platform, on the blocking pool. A platform that hangs keeps its
    /// thread there, but not the caller.
    async fn apart<T: Send + 'static>(
        self: &Arc<Self>,
        work: impl FnOnce(&Self) -> Result<T, Failure> + Send + 'static,
    ) -> Result<T, Failure> {
        let shared = Arc::clone(self);
        let done = task::spawn_blocking("desktop.call", move || work(&shared));
        let done = timeout(LONGEST, done).await.map_err(|_elapsed| Failure::Slow)?;
        done.unwrap_or(Err(Failure::Broken))
    }

    fn category(&self, window: &WindowInfo, app: Option<&str>) -> Option<Category> {
        self.categories.classify(&WindowFacts::of(window, app))
    }

    /// What it counts as to have seen the titles of these windows, and with `shows_text` some of
    /// what is in the one in front (section 2.12): `Web` when other people may have written it.
    fn seen(&self, windows: &[WindowInfo], shows_text: bool) -> Seen {
        let mut told = windows.iter().filter(|window| !window.is_private);
        let is_from_others = told.any(|window| {
            let app = self.desk.app_id(window);
            let category = self.category(window, app.as_deref());
            let is_page = shows_text && window.is_foreground && category == Some(Category::Browser);
            is_page || category.is_some_and(Category::sends_messages)
        });
        (if is_from_others { ObservedSource::Web } else { ObservedSource::Tree }, Rung::Uia)
    }
}

/// What an answer counts as having seen, and the way it took there.
type Seen = (ObservedSource, Rung);

/// A lock whose holder panicked still guards whole values: each change here is made at once.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests;
