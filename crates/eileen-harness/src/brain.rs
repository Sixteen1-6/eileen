//! Brain backends (sections 2.3 and 3.3.8): a warm session that answers, dispatches jobs and
//! runs the deterministic `act` tools, and the brain benchmark (B10).

use std::future::{Future, ready};
use std::sync::Arc;

use eileen_contracts::harness::{BrainEvent, BrainSlot, SessionSpec};
use eileen_contracts::ids::TurnId;
use eileen_contracts::jobs::Route;
use eileen_contracts::speech::LanguageSupport;
use eileen_trace::Redactor;

use crate::session::is_brain;
use crate::stream::{self, BrainAt, Line};
use crate::worker::claude::{ClaudeSession, Output};
use crate::{DriverError, HarnessConfig};

/// A vendor CLI or API that can be the brain.
pub trait BrainBackend: Send {
    /// The route this backend serves.
    fn route(&self) -> Route;
    /// The languages its resolved model handles.
    fn languages(&self) -> LanguageSupport;
    /// Sends one turn's composed message.
    fn turn(
        &mut self,
        turn: TurnId,
        message: String,
    ) -> impl Future<Output = Result<(), DriverError>> + Send;
    /// Interrupts the turn in progress.
    fn interrupt(&mut self) -> impl Future<Output = Result<(), DriverError>> + Send;
    /// Starts a fresh session carrying `summary`.
    fn recycle(&mut self, summary: String) -> impl Future<Output = Result<(), DriverError>> + Send;
    /// The next event; `None` once the backend has stopped and every event was delivered.
    fn next_event(&mut self) -> impl Future<Output = Option<BrainEvent>> + Send;
}

/// One warm Claude process. The component supplies the slot and a fresh instance number
/// when it starts the process. A failed start gives just that instance's exit.
#[derive(Debug)]
pub struct ClaudeBrain {
    cfg: Box<HarnessConfig>,
    active: Option<Box<Active>>,
    pending: Option<BrainEvent>,
}

#[derive(Debug)]
struct Active {
    cli: ClaudeSession,
    redactor: Arc<Redactor>,
    at: BrainAt,
    awaiting_init: bool,
}

impl ClaudeBrain {
    async fn start(
        &mut self,
        spec: SessionSpec,
        which: BrainSlot,
        instance: u32,
        redactor: &Arc<Redactor>,
    ) -> Result<(), DriverError> {
        if self.active.is_some() || self.pending.is_some() {
            return Err(DriverError::AlreadyStarted);
        }
        let mut cli = ClaudeSession::new();
        let started = if spec.route != Route::Claude
            || !is_brain(&spec)
            || spec.chrome
            || spec.resume_session.is_some()
            || !spec.plugin_dirs.is_empty()
            || spec.model.is_empty()
        {
            Err(DriverError::NotBrain)
        } else {
            cli.start(&spec, &self.cfg, redactor).await
        };
        if let Err(error) = started {
            let code = if let DriverError::EndedBeforeReady { code } = error { code } else { None };
            self.pending = Some(BrainEvent::Exited { which, instance, code });
            return Err(error);
        }
        self.active = Some(Box::new(Active {
            cli,
            redactor: Arc::clone(redactor),
            at: BrainAt { which, instance, turn: None },
            awaiting_init: false,
        }));
        self.pending =
            Some(BrainEvent::Ready { which, instance, route: Route::Claude, model: spec.model });
        Ok(())
    }
}

impl BrainBackend for ClaudeBrain {
    fn route(&self) -> Route {
        Route::Claude
    }

    fn languages(&self) -> LanguageSupport {
        LanguageSupport::Any
    }

    async fn turn(&mut self, turn: TurnId, message: String) -> Result<(), DriverError> {
        let active = self.active.as_mut().ok_or(DriverError::NoSession)?;
        if !active.cli.running() {
            return Err(DriverError::NoSession);
        }
        if active.at.turn.is_some() {
            return Err(DriverError::TurnInProgress);
        }
        active.cli.prompt(&message).await?;
        active.at.turn = Some(turn);
        active.awaiting_init = true;
        Ok(())
    }

    async fn interrupt(&mut self) -> Result<(), DriverError> {
        let active = self.active.as_mut().ok_or(DriverError::NoSession)?;
        active.cli.interrupt().await
    }

    fn recycle(
        &mut self,
        _summary: String,
    ) -> impl Future<Output = Result<(), DriverError>> + Send {
        ready(Err(DriverError::Unsupported { command: "recycle" }))
    }

    async fn next_event(&mut self) -> Option<BrainEvent> {
        if let Some(event) = self.pending.take() {
            return Some(event);
        }
        let active = self.active.as_mut()?;
        loop {
            match active.cli.next(&active.redactor).await? {
                Output::Exited { code } => {
                    let BrainAt { which, instance, .. } = active.at;
                    self.active = None;
                    return Some(BrainEvent::Exited { which, instance, code });
                }
                // Only workers carry the refusal to the core. A brain reports its exit.
                Output::Refused(_) => continue,
                Output::Line(line) => {
                    // A previous turn's init still tells us about interrupts, but cannot
                    // vouch for this turn's MCP connection or memory settings.
                    if matches!(line, Line::Init(_)) {
                        active.awaiting_init = false;
                    } else if active.awaiting_init
                        && matches!(
                            line,
                            Line::TextDelta(_) | Line::Result(_) | Line::Malformed { .. }
                        )
                    {
                        active.cli.kill().await;
                        continue;
                    }
                    if let Some(event) = stream::brain_events(line, active.at).pop() {
                        if matches!(event, BrainEvent::TurnDone { .. }) {
                            active.at.turn = None;
                        }
                        return Some(event);
                    }
                }
            }
        }
    }
}

/// Declares a designed slot whose calls answer `RouteUnavailable`.
macro_rules! stub_brain {
    ($(#[$doc:meta])* $name:ident, $route:expr, $languages:expr, $error:expr) => {
        $(#[$doc])*
        #[derive(Debug)]
        pub struct $name;

        impl BrainBackend for $name {
            fn route(&self) -> Route {
                $route
            }

            fn languages(&self) -> LanguageSupport {
                $languages
            }

            fn turn(
                &mut self,
                _turn: TurnId,
                _message: String,
            ) -> impl Future<Output = Result<(), DriverError>> + Send {
                ready(Err($error))
            }

            fn interrupt(&mut self) -> impl Future<Output = Result<(), DriverError>> + Send {
                ready(Err($error))
            }

            fn recycle(
                &mut self,
                _summary: String,
            ) -> impl Future<Output = Result<(), DriverError>> + Send {
                ready(Err($error))
            }

            fn next_event(&mut self) -> impl Future<Output = Option<BrainEvent>> + Send {
                ready(None)
            }
        }
    };
}

stub_brain!(
    /// The Codex brain, a designed slot.
    CodexBrain,
    Route::Codex,
    LanguageSupport::Listed(Vec::new()),
    DriverError::RouteUnavailable { route: Route::Codex }
);

stub_brain!(
    /// The `DeepSeek` brain, a designed slot (configuration only in v0.1).
    DeepSeekBrain,
    Route::DeepSeek,
    LanguageSupport::Listed(Vec::new()),
    DriverError::RouteUnavailable { route: Route::DeepSeek }
);

stub_brain!(
    /// A local model as the brain, a designed slot.
    LocalBrain,
    Route::Local,
    LanguageSupport::Listed(Vec::new()),
    DriverError::RouteUnavailable { route: Route::Local }
);

/// Every brain backend, dispatched by variant.
#[derive(Debug)]
pub enum AnyBrain {
    /// Claude.
    Claude(ClaudeBrain),
    /// Codex.
    Codex(CodexBrain),
    /// `DeepSeek`.
    DeepSeek(DeepSeekBrain),
    /// A local model.
    Local(LocalBrain),
}

impl AnyBrain {
    /// Starts one instance with its resolved model and endpoints. Read `Ready` before
    /// sending the first turn. A failed start leaves an `Exited` for that instance.
    pub async fn start(
        &mut self,
        spec: SessionSpec,
        which: BrainSlot,
        instance: u32,
        redactor: &Arc<Redactor>,
    ) -> Result<(), DriverError> {
        match self {
            Self::Claude(brain) => brain.start(spec, which, instance, redactor).await,
            Self::Codex(_) | Self::DeepSeek(_) | Self::Local(_) => {
                Err(DriverError::RouteUnavailable { route: self.route() })
            }
        }
    }

    /// Stops the process and waits for its exit. The next event carries the exit code.
    pub async fn stop(&mut self) {
        if let Self::Claude(brain) = self
            && let Some(active) = &mut brain.active
        {
            brain.pending = None;
            active.cli.kill().await;
        }
    }
}

impl BrainBackend for AnyBrain {
    fn route(&self) -> Route {
        match self {
            Self::Claude(brain) => brain.route(),
            Self::Codex(brain) => brain.route(),
            Self::DeepSeek(brain) => brain.route(),
            Self::Local(brain) => brain.route(),
        }
    }

    fn languages(&self) -> LanguageSupport {
        match self {
            Self::Claude(brain) => brain.languages(),
            Self::Codex(brain) => brain.languages(),
            Self::DeepSeek(brain) => brain.languages(),
            Self::Local(brain) => brain.languages(),
        }
    }

    async fn turn(&mut self, turn: TurnId, message: String) -> Result<(), DriverError> {
        match self {
            Self::Claude(brain) => brain.turn(turn, message).await,
            Self::Codex(brain) => brain.turn(turn, message).await,
            Self::DeepSeek(brain) => brain.turn(turn, message).await,
            Self::Local(brain) => brain.turn(turn, message).await,
        }
    }

    async fn interrupt(&mut self) -> Result<(), DriverError> {
        match self {
            Self::Claude(brain) => brain.interrupt().await,
            Self::Codex(brain) => brain.interrupt().await,
            Self::DeepSeek(brain) => brain.interrupt().await,
            Self::Local(brain) => brain.interrupt().await,
        }
    }

    async fn recycle(&mut self, summary: String) -> Result<(), DriverError> {
        match self {
            Self::Claude(brain) => brain.recycle(summary).await,
            Self::Codex(brain) => brain.recycle(summary).await,
            Self::DeepSeek(brain) => brain.recycle(summary).await,
            Self::Local(brain) => brain.recycle(summary).await,
        }
    }

    async fn next_event(&mut self) -> Option<BrainEvent> {
        match self {
            Self::Claude(brain) => brain.next_event().await,
            Self::Codex(brain) => brain.next_event().await,
            Self::DeepSeek(brain) => brain.next_event().await,
            Self::Local(brain) => brain.next_event().await,
        }
    }
}

/// The brain backend for `route`; `RouteUnavailable` for every route but Claude in v0.1. The
/// harness component holds up to three, one per `BrainSlot`, and stamps every event with its
/// process's instance.
pub fn brain_for(route: Route, cfg: &HarnessConfig) -> Result<AnyBrain, DriverError> {
    match route {
        Route::Claude => Ok(AnyBrain::Claude(ClaudeBrain {
            cfg: Box::new(cfg.clone()),
            active: None,
            pending: None,
        })),
        Route::Codex | Route::Grok | Route::DeepSeek | Route::Local => {
            Err(DriverError::RouteUnavailable { route })
        }
    }
}

/// The brain benchmark's script (B10, section 4.7): scripted turns, the brain cases of the
/// resolver golden file and interruptions mid-answer. WP3 adds the cases and interruptions.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BrainSuite {
    /// The scripted turns, in order.
    pub turns: Vec<String>,
}

/// What the brain benchmark measured; `None` where it measured nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrainBenchResult {
    /// The route benchmarked.
    pub route: Route,
    /// The resolved model id, when the backend reported one.
    pub model: Option<String>,
    /// Time to the first spoken word, median, in milliseconds.
    pub first_word_p50_ms: Option<u32>,
    /// Time to the first spoken word, 95th percentile, in milliseconds.
    pub first_word_p95_ms: Option<u32>,
    /// The golden cases answered with the right action, per thousand.
    pub right_action_per_mille: Option<u16>,
}

/// Runs the brain benchmark (`eileen bench brain`, `CheckKind::BrainBenchmark`) against
/// `brain`. The stub measures nothing.
pub fn brain_benchmark(
    brain: &mut AnyBrain,
    _suite: &BrainSuite,
) -> impl Future<Output = BrainBenchResult> + Send {
    ready(BrainBenchResult {
        route: brain.route(),
        model: None,
        first_word_p50_ms: None,
        first_word_p95_ms: None,
        right_action_per_mille: None,
    })
}
