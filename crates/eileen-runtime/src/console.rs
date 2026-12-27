//! The view `eileen run --console` prints (BUILD.md sections 3.5 and 6.4): what is heard, what
//! Eileen says, the jobs, and what she is doing or why not, since until the HUD is built this is
//! the only screen she has. It reads the bus, and beside it [`Screen`], the state the core sends
//! for the HUD.
//!
//! - **Lines.** An event gives one line, or none. What Eileen answers and an error's sentence with
//!   its fix are printed on as many rows as they need instead. She starts; speech loads,
//!   listens, is muted, stops and starts again, with the reason; the brain is ready, stops, with
//!   the reason in the core's error, or is still starting, or starting again after it stopped,
//!   when a question comes for it (the core says nothing at a retry that fails for the same
//!   reason). When a speech model or ONNX Runtime is missing, the reason says what to run, whole,
//!   and once: not at each start that fails for it. A line comes only when one of these changes. A
//!   lag notice gives one too, so a console that fell behind says so. A job is shown by the name
//!   its `JobAccepted` gave it, and by its id when the view never saw that event.
//! - **An answer** is printed as it grows, each part once: `says` for what is sent to be said
//!   aloud, `shows` for what the core sends to the screen instead (muted, in a call, with no
//!   speech process, the part of a reply that is only for the screen, a deep answer, a lookup's
//!   hint). Words printed as `says` that then go to the screen because they made no sound (speech
//!   went down or is silent, a mute cut them short) are not printed again: one line says how many
//!   of the words above were not said aloud. Until `SpeakingStopped` comes only the end of the
//!   last utterance, from a word on, can be such words; after it, whole words of it in their order
//!   (a clause in its middle can come back with no sound), no longer than the part it says was not
//!   heard. Any other text on the screen is printed whole, a later answer made of words she said
//!   included. What is
//!   sent to be said is printed whole, up to an hour of speech. What goes to the screen is
//!   printed as far as the core's state for the HUD holds it: a line up to its 4 KiB, after which
//!   the HUD marks it cut, and a panel up to [`MAX_ROWS`] rows.
//! - **Words that were not for her** are no bus event and never become one (invariant 6 of the
//!   core). They are in the state for the HUD, which shows them for 30 s. The console says that
//!   something was heard, how many words, and why she does not answer, not the words: a
//!   terminal keeps what it is sent and can be a file. Why is that her name was missing, or, for
//!   words the bus had routed to the brain as unsure, that the brain took them as not meant for
//!   her, or that they were left alone where in quiet the name is not needed (BUILD.md section 2.8,
//!   "Speech without the name"). The microphone's line says whether it is, and why when a model is
//!   missing, does not load or is too slow. A user who asks for the words ([`Console::with_words`],
//!   `--show-unnamed`) gets them, as untrusted text and in a terminal only: how the recognizer
//!   wrote her name is what tells a missed name from a missing one. In a call the core sends
//!   nothing at all.
//! - **Untrusted text.** A transcript, an answer, a job's narration and summary, and the names and
//!   reasons beside them can hold anything, a model's output and screen text included, and a
//!   terminal obeys what it is sent. So control characters and the characters that reorder or
//!   break a line are written as escapes, and no row is wider than [`MAX_COLUMNS`] columns: text
//!   never moves the cursor, clears the screen or sets a title, and on a terminal at least that
//!   wide the terminal never wraps it. What does not fit is cut on a one-line event. On a wrapped
//!   text it goes on in the next row, which starts with a gutter only the view writes, so no text
//!   can pad itself onto a row of its own that reads like one of the view's lines. Joiners and
//!   other invisible characters that scripts and emoji need are left as they are, and a backslash
//!   is not doubled, so the view is for reading, not for parsing.
//! - **Bounds.** The view keeps the names of at most [`MAX_NAMES`] unfinished jobs, the oldest
//!   going first, and forgets a job at its terminal event. A text takes at most [`MAX_ROWS`] rows.
//!   Of the screen only the newest is kept, so what showed and went while the terminal took no
//!   output is not printed.
//! - **Where it runs.** [`Console::show`] writes and flushes before it returns, and a
//!   terminal can stop taking output for as long as it likes (a selection in a Windows console
//!   does). So the composition root gives the view its own subscriber and runs
//!   [`Console::follow`] on a thread of its own, never on a runtime worker: a stalled terminal
//!   then holds that thread only, the bus goes on, and the view says how much it missed.
//! - **The mute key.** A view [`Console::with_keys`] names the key on the muted line and says what
//!   of the mute it has printed ([`Printed`]) only after the write and its flush, so a press of the
//!   key never names a mute the terminal did not show (`cli::run::view::keys`).
//!
//! Prior art, read in its source. Codex CLI (`openai/codex` at `e22a98b1`,
//! `codex-rs/exec/src/event_processor_with_human_output.rs` and `utils/cli/src/terminal_text.rs`)
//! prints one labelled line for each event, repeats a progress message only when it changed, and
//! strips control sequences from an answer. Aider (`Aider-AI/aider` at `5dc9490b`,
//! `aider/mdstream.py`) prints of a growing answer only the lines it has not printed. The Wyoming
//! satellite (`rhasspy/wyoming-satellite` at `7a3ba2bc`, `wyoming_satellite/satellite.py`) says
//! "Waiting for wake word" each time it is ready again. All three are taken. Better here: Codex
//! drops what it strips and lets reordering characters and a warning's text through, where the view
//! escapes both; and Pipecat (`pipecat-ai/pipecat` at `f5ebf3e3`,
//! `src/pipecat/turns/user_start/wake_phrase_user_turn_start_strategy.py`), as the satellite, drops
//! speech with no wake phrase in silence, which is the very thing a person cannot tell from a
//! broken microphone.

use std::collections::BTreeMap;
use std::fmt;
use std::io::{self, Write};

use eileen_contracts::bus::{
    BusEvent, CancelSource, FixAction, QueueReason, TurnRoute, UserError, UserErrorKind,
};
use eileen_contracts::connectors::SidecarId;
use eileen_contracts::hud::MuteSeen;
use eileen_contracts::ids::{Envelope, JobId, PressId, TurnId};
use eileen_contracts::jobs::{JobKind, Route};
use tokio::sync::watch;

use self::screen::Told;
use self::text::{fit, plain, wrap};
use crate::bus::Subscriber;

mod screen;
mod text;

#[cfg(test)]
pub(crate) use self::screen::MUTED_KEYS;
pub use self::screen::Screen;
pub use self::text::{MAX_COLUMNS, MAX_ROWS};

/// The most unfinished jobs whose names the view keeps.
pub const MAX_NAMES: usize = 256;

/// The view's first line, before the core says anything.
const STARTING: &str = "starting: speech and the brain load first, up to a minute";

/// Why the view stopped.
#[derive(Debug, thiserror::Error)]
pub enum ConsoleError {
    /// The output refused a line.
    #[error("the console could not be written")]
    Write(#[source] io::Error),
}

/// The core's mute as the console has printed it: the mute and its number, and the last press the
/// core took. A key in the terminal says what the person saw from this.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Printed {
    /// The mute the microphone's line shows, by its number.
    pub mark: MuteSeen,
    /// The last press the core took (`MuteMark::answers`).
    pub answers: Option<PressId>,
}

/// The console view over an output.
pub struct Console<W> {
    out: W,
    /// Where it says what of the mute it has printed, when a key in the terminal unmutes.
    printed: Option<watch::Sender<Option<Printed>>>,
    /// Each unfinished job's name, already made safe to print.
    names: BTreeMap<JobId, String>,
    /// What of the screen has been printed.
    told: Told,
    /// The brain, as far as the view knows.
    brain: Brain,
    /// Whether the turn whose words come next was routed to the brain.
    to_brain: bool,
    /// What the last restart asked of the person, when it asked anything.
    asked: Option<&'static str>,
}

impl<W> fmt::Debug for Console<W> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Console").field("jobs", &self.names.len()).finish_non_exhaustive()
    }
}

impl<W: Write> Console<W> {
    /// A view that writes to `out`.
    #[must_use]
    pub fn new(out: W) -> Self {
        let told = Told::default();
        let (names, brain) = (BTreeMap::new(), Brain::Starting);
        Self { out, printed: None, names, told, brain, to_brain: false, asked: None }
    }

    /// The view where a key in the terminal mutes and unmutes: the muted line names the key, and
    /// `printed` gets the mute once its line is written and flushed, never before.
    #[must_use]
    pub fn with_keys(mut self, printed: watch::Sender<Option<Printed>>) -> Self {
        self.told.keys = true;
        self.printed = Some(printed);
        self
    }

    /// The view for a user who asked to see the words that were not for Eileen, each once, in
    /// place of how many there were. `out` must be a terminal: such words go into no file (BUILD.md
    /// section 2.12).
    #[must_use]
    pub const fn with_words(mut self) -> Self {
        self.told.words = true;
        self
    }

    /// Writes the lines `event` gives, if it gives any, and flushes them.
    pub fn show(&mut self, event: &Envelope<BusEvent>) -> Result<(), ConsoleError> {
        let lines = self.lines(event);
        self.write(&lines)
    }

    /// Says that Eileen starts, then shows every event `events` gives, and what is new on
    /// `screen`, until the bus stops. Each line is a blocking write, so this runs on a thread of
    /// its own (the module doc says why).
    pub async fn follow(
        &mut self,
        events: &mut Subscriber,
        screen: &mut watch::Receiver<Screen>,
    ) -> Result<(), ConsoleError> {
        self.write(&[fit("eileen", STARTING)])?;
        loop {
            // The bus goes first, so that what the screen adds to an event comes after it. Once
            // the screen's senders are gone it says nothing more, and the bus alone is awaited.
            let running = tokio::select! {
                biased;
                event = events.recv() => match event {
                    Some(event) => {
                        self.show(&event)?;
                        true
                    }
                    None => false,
                },
                Ok(()) = screen.changed() => true,
            };
            // The senders wait for this borrow, so it ends before anything is written.
            let (news, mute) = {
                let screen = screen.borrow_and_update();
                (self.told.news(&screen), screen.mute())
            };
            self.write(&news)?;
            // Written and flushed: the terminal shows this mute now.
            if let (Some(printed), Some((mark, answers))) = (&self.printed, mute) {
                let now = Some(Printed { mark, answers });
                printed.send_if_modified(|old| std::mem::replace(old, now) != now);
            }
            if !running {
                return Ok(());
            }
        }
    }

    fn write(&mut self, lines: &[String]) -> Result<(), ConsoleError> {
        if lines.is_empty() {
            return Ok(());
        }
        lines
            .iter()
            .try_for_each(|line| writeln!(self.out, "{line}"))
            .and_then(|()| self.out.flush())
            .map_err(ConsoleError::Write)
    }

    /// The output, with everything written to it.
    #[must_use]
    pub fn into_inner(self) -> W {
        self.out
    }

    /// The lines for one event, without their line ends. The match names every event, so a new
    /// one fails to build here until someone decides whether the console shows it.
    fn lines(&mut self, Envelope { ctx, body, .. }: &Envelope<BusEvent>) -> Vec<String> {
        let (label, text) = match body {
            BusEvent::Heard { text } => return self.heard(text.get()),
            BusEvent::Speaking { speak, text, .. } => {
                self.told.started(*speak, text);
                return wrap("says", text);
            }
            BusEvent::SpeakingStopped { speak, heard_chars, .. } => {
                self.told.stopped(*speak, *heard_chars);
                return Vec::new();
            }
            BusEvent::UserError(error) => return self.error(error),
            BusEvent::TurnRouted { route, .. } => return self.routed(*route, ctx.turn),
            BusEvent::BrainReady { model } => {
                self.brain = Brain::Ready;
                ("brain", format!("ready: {}", plain(model)))
            }
            BusEvent::SidecarRestarted { which, reason } => return self.restarted(*which, reason),
            BusEvent::JobAccepted { job, name, kind, route, .. } => {
                let name = self.remember(*job, name);
                ("job", format!("{name} accepted: {} on {}", kind_words(*kind), route_name(route)))
            }
            BusEvent::JobQueued { job, reason } => {
                ("job", format!("{} queued: waiting for {}", self.name(*job), awaited(*reason)))
            }
            BusEvent::JobStarted { job, warm } => {
                let session = if *warm { " in a warm session" } else { "" };
                ("job", format!("{} started{session}", self.name(*job)))
            }
            BusEvent::JobNarration { job, line } => {
                ("job", format!("{}: {}", self.name(*job), plain(line.get())))
            }
            BusEvent::JobProgressed { job, line, pct } => {
                ("job", self.progress(*job, line.get(), *pct))
            }
            BusEvent::JobBlocked { job, reason } => {
                ("job", format!("{} blocked: {}", self.name(*job), plain(reason)))
            }
            BusEvent::JobCompleted { job, summary, .. } => {
                ("job", format!("{} completed: {}", self.forget(*job), plain(summary.get())))
            }
            BusEvent::JobFailed { job, error } => {
                ("job", format!("{} failed: {}", self.forget(*job), plain(error)))
            }
            BusEvent::JobCancelled { job, by } => {
                ("job", format!("{} cancelled {}", self.forget(*job), canceller(*by)))
            }
            BusEvent::JobInterrupted { job } => {
                ("job", format!("{} interrupted", self.forget(*job)))
            }
            BusEvent::Lagged { missed } => {
                // Its `BrainReady` may be among them.
                self.brain = Brain::Ready;
                ("lagged", format!("events the console missed: {missed}"))
            }
            // The microphone's line comes from the screen's state, which also knows a mute the run
            // started with and never misses the last change.
            BusEvent::MuteChanged { .. }
            | BusEvent::TurnStarted { .. }
            | BusEvent::ConversationWindow { .. }
            | BusEvent::ApprovalRequested { .. }
            | BusEvent::ApprovalResolved { .. }
            | BusEvent::ApprovalExpired { .. }
            | BusEvent::DesktopIntent { .. }
            | BusEvent::InputLock { .. }
            | BusEvent::ForegroundLease { .. }
            | BusEvent::UserTookOver { .. }
            | BusEvent::DesktopJobsPaused { .. }
            | BusEvent::PlanUsage(_)
            | BusEvent::Learn(_)
            | BusEvent::SettingChanged { .. }
            | BusEvent::FirstRun(_)
            | BusEvent::RecordingChanged { .. }
            | BusEvent::IncidentCaptured { .. }
            | BusEvent::MachinePlanChanged { .. } => return Vec::new(),
        };
        vec![fit(label, &text)]
    }

    /// What was heard, and that the brain is not ready when the words are for it.
    fn heard(&mut self, text: &str) -> Vec<String> {
        let mut lines = vec![fit("heard", &plain(text))];
        let waiting = match self.brain {
            Brain::Starting => Some("still starting: the answer comes once it is ready"),
            Brain::Down => {
                Some("stopped, starting again: the answer, or why there is none, comes next")
            }
            Brain::Ready => None,
        };
        if std::mem::take(&mut self.to_brain)
            && let Some(waiting) = waiting
        {
            lines.push(fit("brain", waiting));
        }
        lines
    }

    /// The rows of an error. Its kind says whether the brain stopped, not its fix, which another
    /// error can share.
    fn error(&mut self, error: &UserError) -> Vec<String> {
        if error.kind == UserErrorKind::BrainStopped {
            self.brain = Brain::Down;
        }
        wrap("error", &self.error_words(error))
    }

    /// A part that is started again, and why. What the person can put right is said once: a start
    /// fails for it until they have, and a process that ran goes down for another reason first.
    fn restarted(&mut self, which: SidecarId, reason: &str) -> Vec<String> {
        let ask = to_put_right(reason);
        let before = std::mem::replace(&mut self.asked, ask);
        match ask {
            Some(_) if before == ask => Vec::new(),
            Some(ask) => wrap(part(which), &format!("starting again: {ask}")),
            None => vec![fit(part(which), &format!("starting again: {}", why_down(reason)))],
        }
    }

    /// A turn was routed: no line, but whether its words are for the brain, and that the bus
    /// routed it.
    fn routed(&mut self, route: TurnRoute, turn: Option<TurnId>) -> Vec<String> {
        self.to_brain = route == TurnRoute::Brain;
        if let Some(turn) = turn {
            self.told.routed(turn);
        }
        Vec::new()
    }

    /// A job's progress line, with its share done when it has one.
    fn progress(&self, job: JobId, line: &str, pct: Option<u8>) -> String {
        let name = self.name(job);
        let line = plain(line);
        match pct {
            Some(pct) => format!("{name} {pct}%: {line}"),
            None => format!("{name}: {line}"),
        }
    }

    /// An error's sentence, and its fix as something the user can do.
    fn error_words(&self, UserError { sentence, fix, .. }: &UserError) -> String {
        let fix = match fix {
            Some(FixAction::OpenUri { uri }) => format!(" To fix it, open {uri}"),
            Some(FixAction::Doctor { area }) => {
                format!(" To check it, run: eileen doctor {area}")
            }
            Some(FixAction::Setting { change }) => {
                format!(" To fix it, set {} to {}", change.key, change.value)
            }
            Some(FixAction::Retry { job }) => {
                format!(" To fix it, ask her to try {} again", self.name(*job))
            }
            Some(FixAction::Explain { .. }) => " To find out why, say: explain that".to_owned(),
            None => String::new(),
        };
        format!("{sentence}{fix}")
    }

    /// Keeps an accepted job's name, dropping the oldest job's when the view holds too many,
    /// and gives the name as the lines show it.
    fn remember(&mut self, job: JobId, name: &str) -> String {
        let name = plain(name);
        if self.names.len() >= MAX_NAMES && !self.names.contains_key(&job) {
            // Job ids sort by the time they were minted, so the first is the oldest.
            let _oldest = self.names.pop_first();
        }
        self.names.insert(job, name.clone());
        name
    }

    /// A job as the lines show it: its name, or its id when the view never saw it accepted.
    fn name(&self, job: JobId) -> String {
        self.names.get(&job).cloned().unwrap_or_else(|| job.to_string())
    }

    /// [`Self::name`] for a job's last line, after which its name is no longer kept.
    fn forget(&mut self, job: JobId) -> String {
        self.names.remove(&job).unwrap_or_else(|| job.to_string())
    }
}

/// The brain, as far as the view knows.
#[derive(Debug, Clone, Copy)]
enum Brain {
    /// Not ready yet since the run began.
    Starting,
    /// It stopped by itself, and the core starts it again. A retry that fails for the same reason
    /// is not told.
    Down,
    /// Ready, or the view missed what would say otherwise.
    Ready,
}

/// The label of a part that runs in its own process.
const fn part(which: SidecarId) -> &'static str {
    match which {
        SidecarId::Speech => "speech",
        SidecarId::Desktop => "desk",
        SidecarId::Apps => "apps",
        SidecarId::Hud => "hud",
    }
}

/// Why a part is started again, in plain words for the reasons the core gives (`life.rs`).
fn why_down(reason: &str) -> String {
    match reason {
        "missed heartbeat" => "it stopped answering".to_owned(),
        "not ready within 120 s" => "it was not ready after two minutes".to_owned(),
        "exited" => "it ended by itself".to_owned(),
        other => plain(other),
    }
}

/// The reasons of `life.rs` that the person can put right, as what is wrong and what to run, in
/// rows that keep a command whole. The programs are named without their folder, which can hold the
/// person's own name.
fn to_put_right(reason: &str) -> Option<&'static str> {
    match reason {
        "speech models missing" => Some(
            "the speech models are missing.\n\
             To fetch them, run `eileen-speech setup` (the program is beside eileen).\n\
             If you gave this run a data folder, set EILEEN_DATA_DIR to it for setup.",
        ),
        "ONNX Runtime missing" => Some(
            "the ONNX Runtime library is missing beside eileen-speech.\n\
             In a development build, run `cargo xtask fetch-native` and copy the file\n\
             it names there, beside eileen and eileen-speech.",
        ),
        _ => None,
    }
}

const fn kind_words(kind: JobKind) -> &'static str {
    match kind {
        JobKind::Coding => "coding",
        JobKind::ComputerUse => "computer use",
        JobKind::General => "a general task",
        JobKind::Research => "research",
        JobKind::DeepAnswer => "a deep answer",
        JobKind::Librarian => "the librarian",
        JobKind::Replay => "a replay",
        JobKind::ContinueSession => "a continued session",
        JobKind::AppTask => "an app task",
        JobKind::Act => "an action",
        JobKind::MlProject => "an ML project",
    }
}

/// The route's name inside a sentence.
fn route_name(route: &Route) -> &str {
    if *route == Route::LOCAL { "a local model" } else { route.display_name() }
}

const fn awaited(reason: QueueReason) -> &'static str {
    match reason {
        QueueReason::Memory => "memory",
        QueueReason::BuildSlot => "a build slot",
        QueueReason::Plan => "the plan's limits",
    }
}

const fn canceller(by: CancelSource) -> &'static str {
    match by {
        CancelSource::Voice => "by voice",
        CancelSource::Typed => "by typing",
        CancelSource::Hud => "on the HUD",
        CancelSource::Hotkey => "by hotkey",
        CancelSource::Tray => "from the tray",
        CancelSource::Cli => "from the command line",
        CancelSource::Parent => "with its parent",
        CancelSource::Shutdown => "at shutdown",
    }
}

#[cfg(test)]
pub(crate) mod tests;
