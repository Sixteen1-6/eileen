//! `desktop_launch_app`: opens an app, as a click on it in the Dock or the Start menu does.
//!
//! - **Only a name that means one app opens it** ([`crate::app_name`]). When it can mean several, or
//!   merely resembles one, nothing opens and the answer has the likeliest.
//! - **It comes forward over all that the user has there,** so it is judged as a window is that
//!   comes to the front (`consent`): what they have just asked for opens at once, anybody else's idea
//!   waits for a pause of theirs, and nothing opens over a question for their password.
//! - **The answer comes with its main window,** in front when its app brings it there, so that
//!   whoever asked can go on with it.
//! - **It is opened once.** An app can take a minute to show a window, and asked again it can open a
//!   second one. So once the system has taken the request, no look for the window makes the call fail:
//!   the answer says that the app was started, and why no window is named.

use std::slice;
use std::sync::Arc;
use std::time::Duration;

use eileen_contracts::core_io::Rung;
use eileen_contracts::desktop::{WindowInfo, WindowRef};
use eileen_contracts::ids::{MonoTime, Personal, Untrusted};
use eileen_contracts::jobs::{CallOrigin, ObservedSource};
use eileen_contracts::tools::desktop::{
    DesktopLaunchApp, LAUNCH_WAIT_MAX_MS, LaunchAppOutput, LaunchCandidate, UnverifiedLaunch,
    WindowUnknown,
};
use eileen_platform::{AppEntry, Deadline, PlatformError};
use serde_json::json;
use tokio::time::sleep;

use super::consent::Asker;
use super::desk::front;
use super::waiting::may_come_back;
use super::window::IN_FRONT;
use super::{Failure, Reply, Shared, nanos, unsure, words};
use crate::app_name;
use crate::specs::LONGEST;
use crate::state::reference_to;

/// How long the call waits for the window when it does not say: as long as the brain may (BUILD.md
/// section 2.3).
const WAIT_MS: u32 = 10_000;

/// How long one look for it may take. An app that is only starting answers nothing for a while.
const GLANCE: Deadline = Deadline::after(Duration::from_secs(1));

/// How long until the next look.
const PAUSE: Duration = Duration::from_millis(100);

/// How long the app has to come forward once its window is known. One that ran before has a window
/// from the first look on.
const FORWARD: Duration = Duration::from_secs(1);

/// What an answer counts as having seen that names apps and none of their windows: the names are
/// their makers'.
const NAMES: (Option<ObservedSource>, Rung) = (Some(ObservedSource::Tree), Rung::AppApi);

/// The apps that a name can mean.
struct Likely {
    /// The one that is meant, when it is clear.
    app: Option<(AppEntry, LaunchCandidate)>,
    candidates: Vec<LaunchCandidate>,
}

/// An app that the system was asked to open.
struct Opened {
    app: LaunchCandidate,
    pid: u32,
    before: Before,
}

/// The windows that were there before, unless nobody may look at them.
type Before = Option<Vec<WindowInfo>>;

/// The app's main window, with what the look counts as having seen.
type Shown = (WindowInfo, Option<ObservedSource>);

/// Why it is not known, with what the last look said.
type Unknown = (WindowUnknown, Option<Failure>);

impl Shared {
    pub(super) async fn launch(
        self: &Arc<Self>,
        caller: CallOrigin,
        call: DesktopLaunchApp,
    ) -> Result<Reply, Failure> {
        let DesktopLaunchApp { name, dry_run, wait_main_window_ms } = call;
        let wait_ms = wait_main_window_ms.unwrap_or(WAIT_MS);
        if wait_ms > LAUNCH_WAIT_MAX_MS {
            return Err(Failure::TooPatient(wait_ms));
        }
        let said = name.clone();
        let Likely { app, candidates } = self.apart(move |shared| shared.likely(&said)).await?;
        if candidates.is_empty() {
            return Err(Failure::NoApp(name));
        }
        let Some((entry, app)) = app else { return only_named(&name, None, candidates) };
        if dry_run {
            return only_named(&name, Some(app), candidates);
        }
        let wait = Duration::from_millis(wait_ms.into());
        let (by, waits) = Asker::new(caller, None);
        // Until the call is done with, whatever comes to the front can be the app's doing.
        let opened = self.apart(move |shared| {
            let before = shared.open(&entry, &by, LONGEST + wait)?;
            Ok((before, by))
        });
        let ((pid, before), _by) = waits.ended(opened.await)?;
        let shown = self.shown(pid, wait).await;
        Opened { app, pid, before }.told(shown, wait_ms)
    }

    /// The apps that a name can mean.
    fn likely(&self, said: &str) -> Result<Likely, Failure> {
        let apps = self.apps.index()?;
        let found = app_name::find(&apps, said);
        // Copies of an app share its identifier, which means the first of them. Any other goes by its
        // place, so that whoever asks for it with that gets no other version.
        let id = |app: &AppEntry| {
            let first = apps.iter().find(|one| one.id == app.id);
            let place = app.path.clone().filter(|_| first.is_some_and(|it| it.path != app.path));
            place.unwrap_or_else(|| Personal::new(app.id.clone()))
        };
        let candidate = |&(app, score): &(&AppEntry, u16)| LaunchCandidate {
            id: id(app),
            name: Untrusted::new(app.name.clone()),
            score,
        };
        let app = found.one().cloned().zip(found.likely().first().map(candidate));
        Ok(Likely { app, candidates: found.likely().iter().map(candidate).collect() })
    }

    /// Asks the system to open an app when nobody minds, and gives its process with the windows that
    /// were there before.
    fn open(
        &self,
        app: &AppEntry,
        by: &Asker,
        longest: Duration,
    ) -> Result<(u32, Before), Failure> {
        let before = self.may_come_forward(by)?;
        self.begin_for(by, longest)?;
        let pid = self.apps.launch(app).map_err(|error| {
            let is_late = matches!(error, PlatformError::DeadlineExceeded { .. });
            if is_late { Failure::Unopened } else { unsure(error) }
        })?;
        Ok((pid, before))
    }

    /// Waits until the app shows its main window, and then a moment for that to come forward.
    async fn shown(self: &Arc<Self>, pid: u32, wait: Duration) -> Result<Shown, Unknown> {
        let after = |now: MonoTime, time| MonoTime(now.0.saturating_add(nanos(time)));
        let until = after(self.now(), wait);
        let mut forward = None;
        loop {
            let look = self.apart(move |shared| shared.main_window(pid)).await;
            let now = self.now();
            let why = match may_come_back(look) {
                Ok(Ok(Some(shown))) => {
                    let patience = forward.get_or_insert_with(|| after(now, FORWARD).min(until));
                    if shown.0.is_foreground || now >= *patience {
                        return Ok(shown);
                    }
                    None
                }
                Ok(Ok(None)) => None,
                Ok(Err(Failure::Platform(PlatformError::NotFound { .. }))) => {
                    return Err((WindowUnknown::Ended, None));
                }
                Ok(Err(failure)) => Some(failure),
                Err(failure) => return Err((WindowUnknown::NotReadable, Some(failure))),
            };
            if now >= until {
                return Err((WindowUnknown::NotInTime, why));
            }
            sleep(PAUSE).await;
        }
    }

    /// The main window of a process, when it has one that is listed.
    fn main_window(&self, pid: u32) -> Result<Option<Shown>, Failure> {
        let Some(named) = self.apps.main_window(pid, GLANCE)? else { return Ok(None) };
        let mut windows = self.desk.windows()?.into_iter();
        let window = windows.find(|window| window.hwnd == named.hwnd);
        Ok(window.map(|window| {
            let (source, _) = self.seen(slice::from_ref(&window), false);
            (window, source)
        }))
    }
}

/// The answer that names apps and has opened none.
fn only_named(
    said: &str,
    app: Option<LaunchCandidate>,
    candidates: Vec<LaunchCandidate>,
) -> Result<Reply, Failure> {
    let text = match &app {
        Some(app) => words::would_open(app),
        None => words::could_be(said, &candidates),
    };
    let output = LaunchAppOutput {
        app,
        window: None,
        newly_opened: false,
        previous_foreground: None,
        candidates,
        unverified: None,
    };
    Reply::new(text, &output, NAMES)
}

impl Opened {
    /// The answer, once the window is known or nobody waits for it any more.
    fn told(self, shown: Result<Shown, Unknown>, wait_ms: u32) -> Result<Reply, Failure> {
        let Self { app, pid, before } = self;
        // Of one that nobody could look for before, nobody knows whether it is new.
        let is_new = |window: WindowRef| {
            before.as_ref().is_some_and(|before| before.iter().all(|was| was.hwnd != window.hwnd))
        };
        let output = |window: Option<WindowRef>, unverified| LaunchAppOutput {
            app: Some(app.clone()),
            window,
            newly_opened: window.is_some_and(is_new),
            previous_foreground: before.as_deref().and_then(front).map(reference_to),
            candidates: Vec::new(),
            unverified,
        };
        match shown {
            Ok((window, source)) => {
                let named = reference_to(&window);
                let output = output(Some(named), None);
                let text = words::opened(&app, &window, output.newly_opened);
                let kind = if window.is_foreground { IN_FRONT } else { "window_open" };
                let reply = Reply::new(text, &output, (source, Rung::AppApi))?;
                Ok(reply.checked(kind, json!(named)))
            }
            Err((reason, failed)) => {
                let text = words::started(&app, (reason, failed.as_ref()), wait_ms);
                Reply::new(text, &output(None, Some(UnverifiedLaunch { pid, reason })), NAMES)
            }
        }
    }
}
