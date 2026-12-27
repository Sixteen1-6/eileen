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
//! - **What could lose work, send something or delete it waits for a yes.** Such a call does
//!   nothing and brings back what to ask the user (`consent`).
//! - **The user can stop what they are shown.** What is about to be pressed is shown first, and the
//!   core says when they speak ([`Server::hold`]).
//!
//! What is in a window is read for one caller and kept for its next calls (`inside`).

use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use eileen_contracts::bus::BusEvent;
use eileen_contracts::core_io::{Content, Rung, ToolResult, Verification};
use eileen_contracts::desktop::{WindowInfo, sanitize};
use eileen_contracts::ids::{MonoTime, ToolName, TurnId, Untrusted};
use eileen_contracts::jobs::{CallOrigin, ObservedSource};
use eileen_contracts::tools::desktop::{DesktopClickElement, DesktopSetValue, LAUNCH_WAIT_MAX_MS};
use eileen_platform::{
    Apps, Automation, Grounding, Input, PlatformError, SystemVolume, WindowControl,
};
use eileen_rt::task;
use eileen_stdx::clock::Clock;
use eileen_trace::redact::Redactor;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::time::timeout;

use crate::categories::{AppCategories, CategoriesError, Category, WindowFacts, process_key};
use crate::guard::{Guard, Refusal};
use crate::hangs::NotAnswering;
use crate::keys::KeyPolicy;
use crate::placement::SnapError;
use crate::recheck::{DecidingWords, Misnamed, Stale};
use crate::selection::{MAX_SELECTION_CHARS, NoSelection};
use crate::send_like::{SendLikeWords, WordsError};
use crate::show::ShowRefusal;
use crate::snapshots::{SnapshotError, Snapshots};
use crate::specs::LONGEST;
use crate::tiers::{Reason, TierRules};
use crate::tree::{self, TreeError};
use crate::wait::{Cannot, WaitError};

mod consent;
mod desk;
mod inside;
mod launch;
mod look;
mod notice;
mod press;
mod value;
mod volume;
mod waiting;
mod window;
mod words;

use consent::{Asker, Changes};
pub use consent::{Control, Deed, Question, Yes};
use desk::Desk;
use notice::Notices;
use press::Raisers;
use value::LONGEST_TEXT;

/// How much of why a call has no answer the model reads, in characters. It can repeat an argument,
/// or what the system says.
const LONGEST_REASON: usize = 300;

/// Where the server says what the user is to see.
pub type Events = Arc<dyn Fn(BusEvent) + Send + Sync>;

/// What the server works with.
pub struct Setup {
    /// What is on screen.
    pub grounding: Arc<dyn Grounding>,
    /// What is in a window.
    pub automation: Arc<dyn Automation>,
    /// Where a window is and how it stands.
    pub control: Arc<dyn WindowControl>,
    /// How loud the computer is.
    pub volume: Arc<dyn SystemVolume>,
    /// Asked for one thing alone: since when the user has touched neither keyboard nor mouse.
    pub input: Arc<dyn Input>,
    /// The apps of the computer, and what opens one.
    pub apps: Arc<dyn Apps>,
    /// The time.
    pub clock: Arc<dyn Clock>,
    /// The process's own, which knows the secrets that are registered with it.
    pub redactor: Arc<Redactor>,
    /// The apps in `permissions.private_apps`.
    pub private_apps: Vec<String>,
    /// The apps in `permissions.desktop_apps`, which others than the user may control too.
    pub desktop_apps: Vec<String>,
    /// Who shows the user what is about to be pressed ([`crate::intent`]).
    pub events: Events,
    /// How long that is shown first, in milliseconds (`desktop.visible_intent_ms`).
    pub visible_intent_ms: u16,
    /// A random number, from which states and reads are counted, so that a number from before a
    /// restart does not come to mean another one.
    pub first: u32,
}

impl fmt::Debug for Setup {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Setup").finish_non_exhaustive()
    }
}

/// Why there is no server: a list that is compiled into it is broken, which its tests rule out.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SetupError {
    /// That of the apps.
    #[error(transparent)]
    Categories(#[from] CategoriesError),
    /// That of the words on what sends or decides something.
    #[error(transparent)]
    Words(#[from] WordsError),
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
    /// The user's yes to what an earlier [`Answer`] to the same call asked. Only the core says so.
    pub yes: Option<Yes>,
}

/// What a call gave.
#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    /// The result.
    pub result: ToolResult,
    /// What it counts as having seen (section 2.12).
    pub observed: Option<ObservedSource>,
    /// What to ask the user first. Nothing was done then.
    pub question: Option<Question>,
    /// What Eileen says with it. It has an app's name, and nothing of a title or a model's text.
    pub says: Option<String>,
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
    #[error(
        "that window is hidden or on another desktop, where it can be neither read nor changed"
    )]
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
    #[error("{}: the user has to say yes first, so nothing was done", words::reasons(.0))]
    Asks(Box<Question>),
    #[error(
        "what the user said yes to has changed: they have to be asked again, so nothing was done"
    )]
    AsksAgain(Box<Question>),
    #[error("{0}, so nothing gets in their way now: try again later")]
    InTheWay(#[from] ShowRefusal),
    #[error(
        "the system is asking the user for their finger or password, so nothing comes in front of \
         that and nothing is pressed: try again when they have answered"
    )]
    PersonCheck,
    #[error("the system keeps another window in front, and that one is open behind it")]
    Behind,
    #[error("the app did not do that: it may not allow it")]
    Kept,
    #[error("nothing says what that window was before, so it stays as it is: move or snap it")]
    NoWayBack,
    #[error("{0}, so nobody knows what came of the change: look before you retry")]
    Unsure(String),
    #[error("a window needs a width and a height")]
    NoSize,
    #[error(transparent)]
    Snap(#[from] SnapError),
    #[error(transparent)]
    Misnamed(#[from] Misnamed),
    #[error("say which element: the snapshot_id of a read, and its index there")]
    NoElement,
    #[error("a recorded step cannot be done again here yet: read the window and give the element")]
    Recorded,
    #[error(transparent)]
    Stale(#[from] Stale),
    #[error("that element cannot be pressed, at least not now: those with \"click\" can")]
    NotPressable,
    #[error("that element cannot be set, at least not now: those with \"set\" can")]
    NotSettable,
    #[error("{}, so nothing was done: ask the user to type it themselves", .0.why())]
    TheirsToType(Reason),
    #[error("at most {LONGEST_TEXT} characters go into a field at once")]
    TooLong,
    #[error("{}", .0.text)]
    LookAgain(Box<Again>),
    #[error("the user said stop when they saw it, so nothing was done: ask them what they want")]
    Stopped,
    #[error(
        "somebody spoke just then, and nobody knew in time whether that was a no, so nothing was \
         done: try again"
    )]
    Unheard,
    #[error("no app here is called {}: ask the user what it is called", words::said(.0))]
    NoApp(String),
    #[error("a launch waits at most {LAUNCH_WAIT_MAX_MS} ms, and this one asks for {0} ms")]
    TooPatient(u32),
    #[error(
        "the system has not said whether it opened that app: it may be asking the user about it, so \
         look at the windows, and do not ask for the app again before they have answered"
    )]
    Unopened,
    #[error("the volume goes from 0 to 100, not to {0}")]
    TooLoud(u8),
    #[error("the computer is muted, and only the user has it sound again: ask them")]
    Muted,
    #[error(
        "the sound output stayed as it was: it may have a fixed level, or move only in larger \
         steps"
    )]
    SameVolume,
    #[error("{0}")]
    Platform(PlatformError),
    #[error("something went wrong inside Eileen's desktop control")]
    Broken,
}

/// What is there now instead of what a call named.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Again {
    /// Why nothing was done, and an outline of what is there.
    text: String,
    seen: Option<ObservedSource>,
}

impl Failure {
    /// The words for the model, on one line, since some can come from the system or from the call.
    fn told(&self) -> String {
        if let Self::LookAgain(again) = self {
            return again.text.clone();
        }
        tree::clean(&words::joined(&self.to_string()), LONGEST_REASON)
    }

    /// What they count as having seen.
    fn observed(&self) -> Option<ObservedSource> {
        if let Self::LookAgain(again) = self { again.seen } else { None }
    }

    /// What to ask the user first, if that is why.
    fn question(self) -> Option<Question> {
        if let Self::Asks(question) | Self::AsksAgain(question) = self {
            Some(*question)
        } else {
            None
        }
    }
}

impl From<PlatformError> for Failure {
    fn from(error: PlatformError) -> Self {
        let is_late = matches!(error, PlatformError::DeadlineExceeded { .. });
        if is_late { Self::NoAnswer } else { Self::Platform(error) }
    }
}

/// Why nobody knows what came of a change whose time was up.
const LATE: &str = "no answer came in time";

/// Why a change has no answer. The platform refuses one before it makes it, but whatever else goes
/// wrong can do so after it.
fn unsure(error: PlatformError) -> Failure {
    match error {
        PlatformError::NotFound { .. }
        | PlatformError::Refused { .. }
        | PlatformError::Unavailable { .. }
        | PlatformError::Invalid { .. } => error.into(),
        PlatformError::DeadlineExceeded { .. } => Failure::Unsure(LATE.to_owned()),
        PlatformError::Os { .. } | PlatformError::Io { .. } => Failure::Unsure(error.to_string()),
    }
}

/// What a handler gives.
struct Reply {
    text: String,
    output: Value,
    rung: Rung,
    observed: Option<ObservedSource>,
    /// What was checked after a change, and what that showed.
    checked: Option<Verification>,
    /// What Eileen says with it.
    says: Option<String>,
}

impl Reply {
    fn new(text: String, output: &impl Serialize, (observed, rung): Seen) -> Result<Self, Failure> {
        let mut output = serde_json::to_value(output).map_err(|_| Failure::Broken)?;
        clean(&mut output);
        Ok(Self { text, output, rung, observed, checked: None, says: None })
    }

    /// The same after a check of what a change led to.
    fn checked(self, kind: &str, saw: Value) -> Self {
        let checked = Verification { kind: kind.to_owned(), observed: Untrusted::new(saw) };
        Self { checked: Some(checked), ..self }
    }
}

/// Takes out of every text what hides it from the user ([`sanitize`]). An ellipsis stands for the
/// end of a long one.
fn clean(value: &mut Value) {
    match value {
        Value::String(text) => {
            let whole = sanitize(text, usize::MAX).into_inner();
            *text = words::shortened(whole, MAX_SELECTION_CHARS);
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
    control: Arc<dyn WindowControl>,
    volume: Arc<dyn SystemVolume>,
    /// Held while the volume is changed.
    volume_turn: tokio::sync::Mutex<()>,
    input: Arc<dyn Input>,
    apps: Arc<dyn Apps>,
    clock: Arc<dyn Clock>,
    redactor: Arc<Redactor>,
    categories: AppCategories,
    /// What makes a press one that needs the user's yes.
    rules: TierRules,
    /// The words of a control for which all that its window shows counts.
    deciding: DecidingWords,
    /// The apps that others than the user may control, by process.
    desktop_apps: Vec<String>,
    snapshots: Mutex<Snapshots>,
    /// What the user is being shown before it is pressed.
    notices: Arc<Notices>,
    /// What has brought a window forward when it was pressed.
    raisers: Mutex<Raisers>,
    changes: Arc<Changes>,
}

impl Server {
    /// A server that works with what `setup` brings.
    ///
    /// # Errors
    ///
    /// [`SetupError`], which this crate's tests rule out.
    pub fn new(setup: Setup) -> Result<Self, SetupError> {
        let Setup { grounding, automation, control, volume, input, .. } = setup;
        let Setup { clock, redactor, private_apps, desktop_apps, .. } = setup;
        let Setup { apps, events, visible_intent_ms, first, .. } = setup;
        let guard = Guard::new(&private_apps);
        let desk = Desk::new(grounding, Arc::clone(&clock), Arc::clone(&redactor), guard, first);
        // No tool sends keys yet, so nobody asks for the hotkeys in the settings.
        let sends = SendLikeWords::builtin()?;
        let rules = TierRules::new(KeyPolicy::default(), sends, Arc::clone(&redactor));
        Ok(Self(Arc::new(Shared {
            desk,
            categories: AppCategories::builtin()?,
            rules,
            deciding: DecidingWords::builtin()?,
            desktop_apps: desktop_apps.iter().map(|app| process_key(app)).collect(),
            snapshots: Mutex::new(Snapshots::new(first)),
            notices: Arc::new(Notices::new(Arc::clone(&clock), events, visible_intent_ms)),
            raisers: Mutex::default(),
            changes: Arc::default(),
            automation,
            control,
            volume,
            volume_turn: tokio::sync::Mutex::default(),
            input,
            apps,
            clock,
            redactor,
        })))
    }

    /// Answers a call. When the future is dropped or its time is up, the platform may still be busy
    /// with what it was asked, and nobody uses the answer. No change begins after that, but one that
    /// has begun goes on.
    pub async fn call(&self, call: Call) -> Answer {
        let began = self.0.now();
        let reply = self.answer(call).await;
        let nanos = self.0.now().0.saturating_sub(began.0);
        let duration_ms = u32::try_from(nanos / 1_000_000).unwrap_or(u32::MAX);
        let told = |text: String| vec![Content::Text(Untrusted::new(text))];
        match reply {
            Ok(Reply { text, output, rung, observed, checked, says }) => {
                let result = ToolResult {
                    content: told(text),
                    is_error: false,
                    verification: checked,
                    output: Some(Untrusted::new(output)),
                    duration_ms,
                    rung: Some(rung),
                };
                Answer { result, observed, question: None, says }
            }
            Err(failure) => {
                let result = ToolResult {
                    content: told(failure.told()),
                    is_error: true,
                    verification: None,
                    output: None,
                    duration_ms,
                    rung: None,
                };
                let observed = failure.observed();
                Answer { result, observed, question: failure.question(), says: None }
            }
        }
    }

    /// Somebody began to speak, and `turn` is what the core has to judge. Whatever the user is being
    /// shown before it is done waits for that, a second at most, and then it is not done.
    pub fn hold(&self, turn: TurnId) {
        self.0.notices.hold(turn);
    }

    /// `turn` was not meant for Eileen, so what waited for that goes on.
    pub fn release(&self, turn: TurnId) {
        self.0.notices.release(turn);
    }

    /// The user said stop. Of what they are being shown nothing is done that has not begun. Says
    /// whether there was anything.
    #[must_use]
    pub fn stop(&self) -> bool {
        self.0.notices.cancel()
    }

    async fn answer(&self, call: Call) -> Result<Reply, Failure> {
        let Call { caller, tool, args, yes } = call;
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
            "desktop_click_element" => {
                let args: DesktopClickElement = read(args)?;
                self.0.act_on(caller, yes, args.into()).await
            }
            "desktop_set_value" => {
                let args: DesktopSetValue = read(args)?;
                self.0.act_on(caller, yes, args.try_into()?).await
            }
            "desktop_window" => {
                let args = read(args)?;
                self.0.act(caller, yes, move |shared, by| shared.window(args, by)).await
            }
            "desktop_launch_app" => self.0.launch(caller, read(args)?).await,
            "desktop_volume" => {
                let args = read(args)?;
                self.0.act(caller, yes, move |shared, by| shared.volume(args, by)).await
            }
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

    /// Does `work`, which changes something, in the same way. It begins no change once nobody waits
    /// for the call any more, and when the time is up after one has begun, that is what is said.
    async fn act<T: Send + 'static>(
        self: &Arc<Self>,
        caller: CallOrigin,
        yes: Option<Yes>,
        work: impl FnOnce(&Self, &Asker) -> Result<T, Failure> + Send + 'static,
    ) -> Result<T, Failure> {
        let (by, waits) = Asker::new(caller, yes);
        waits.ended(self.apart(move |shared| work(shared, &by)).await)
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
        let source = if is_from_others { ObservedSource::Web } else { ObservedSource::Tree };
        (Some(source), Rung::Uia)
    }
}

/// What an answer counts as having seen, if anything, and the way it took there.
type Seen = (Option<ObservedSource>, Rung);

/// That of one that holds nothing but Eileen's own values.
const NOTHING: Seen = (None, Rung::AppApi);

/// A lock whose holder panicked still guards whole values: each change here is made at once.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn nanos(time: Duration) -> u64 {
    u64::try_from(time.as_nanos()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests;
