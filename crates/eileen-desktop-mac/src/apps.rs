//! Which apps are on this Mac, opening one for the user and its main window, for `eileen-platform`'s
//! `Apps`.

use std::collections::BTreeSet;
use std::env;
use std::path::Path;
use std::time::Duration;

use eileen_contracts::desktop::WindowRef;
use eileen_contracts::ids::Personal;
use eileen_platform::{AppEntry, Apps, Deadline, PlatformError};
use eileen_stdx::clock::system;
use eileen_supervisor::user_launch::{UserLaunchError, open_app};

use crate::bundles::Bundle;
use crate::ffi::{Numbered, Silence};
use crate::grounding::{NOT_ALLOWED, not_yet};
use crate::patience::Patience;
use crate::{bundles, ffi, listing};

/// How long the system may take to say whether it opens an app. It takes about a second at most, but
/// asks the user first about one that they have downloaded.
const OPENS: Duration = Duration::from_secs(4);

/// How long an app may take to run once the system has opened it.
const RUNS: Duration = Duration::from_secs(2);

/// Nothing opens now: what comes to the front could get what the user types there.
const ASKED: PlatformError = PlatformError::Refused {
    what: "opening an app",
    reason: "macOS asks the user for their finger or password now",
};

/// The apps of this Mac.
///
/// They are looked for anew for each list, in the folders in which macOS and the user keep them, and
/// none of them is started or asked for that. The system opens an app, as it does for a click in the
/// Dock: one that runs already comes to the front as it is. Its window takes the permission for
/// Accessibility, and opening it does not. Nothing opens while macOS asks for the user's finger or
/// password.
#[derive(Debug, Default)]
pub struct MacApps(());

impl MacApps {
    /// The apps of the Mac that this process runs on.
    #[must_use]
    pub const fn system() -> Self {
        Self(())
    }
}

impl Apps for MacApps {
    fn index(&self) -> Result<Vec<AppEntry>, PlatformError> {
        let home = env::home_dir();
        let bundle = |(path, is_open): (String, bool)| {
            if is_open { ffi::bundle(&path) } else { Some(Bundle { path, ..Bundle::default() }) }
        };
        let apps = bundles::entries(
            bundles::find(home.as_deref()).into_iter().filter_map(bundle).collect(),
        );
        // The Finder at least is on every Mac.
        if apps.is_empty() { not_yet("the list of apps") } else { Ok(apps) }
    }

    fn launch(&self, app: &AppEntry) -> Result<u32, PlatformError> {
        let folder = app.path.as_ref().map(Personal::get);
        let folder = folder.ok_or(PlatformError::NotFound { what: "the app" })?;
        if listing::asks_for_the_person(&ffi::on_screen()?, ffi::program) {
            return Err(ASKED);
        }
        let place = bundles::real(folder);
        open_app(Path::new(folder), OPENS).map_err(|error| match error {
            UserLaunchError::NotAsked(_) => PlatformError::Unavailable { what: "/usr/bin/open" },
            UserLaunchError::NotOpened { said } => {
                let detail = bundles::why(&said, &[folder, &place], &app.name);
                PlatformError::Invalid { what: "app", detail }
            }
            UserLaunchError::NoAnswer => PlatformError::DeadlineExceeded { call: "open" },
        })?;
        // One that does not say which app it is runs under no identifier.
        let id = Some(app.id.as_str()).filter(|id| id != folder);
        let patience = Patience::until(system(), RUNS);
        loop {
            let front = ffi::front_process().ok().flatten();
            let mut running = id.map_or_else(|| with_a_window(front), ffi::running);
            for (_, folder) in &mut running {
                *folder = bundles::real(folder);
            }
            if let Some(pid) = bundles::process(&running, &place, front) {
                return Ok(pid);
            }
            if !patience.rest() {
                // It has handed over to another copy of it that runs, or to another app and has ended.
                let other = running.first().filter(|_| id.is_some());
                return Ok(other.map_or(0, |(pid, _)| *pid));
            }
        }
    }

    fn main_window(
        &self,
        pid: u32,
        deadline: Deadline,
    ) -> Result<Option<WindowRef>, PlatformError> {
        let patience = Patience::until(system(), deadline.budget()).briefly();
        let numbered = Numbered::find()?;
        let mut last = Ok(None);
        loop {
            if ffi::program(pid).is_none() {
                return Err(PlatformError::NotFound { what: "the app's process" });
            }
            if !ffi::is_allowed() {
                return Err(NOT_ALLOWED);
            }
            match ffi::said(pid, numbered, &patience) {
                Ok(says) => {
                    let main = says.as_ref().and_then(listing::main_window);
                    if let Some(number) = main {
                        return Ok(Some(WindowRef { hwnd: number.into(), pid }));
                    }
                    last = Ok(None);
                }
                Err(silence @ Silence::Forbidden) => return Err(silence.error("AXWindows")),
                Err(silence @ Silence::Late) => last = Err(silence.error("AXWindows")),
                Err(Silence::Unasked) => return last,
            }
            if !patience.rest() {
                return last;
            }
        }
    }

    fn open_url(&self, _: &str) -> Result<(), PlatformError> {
        not_yet("opening a web address")
    }

    fn open_uri(&self, _: &str) -> Result<(), PlatformError> {
        not_yet("opening an address")
    }

    fn open_path(&self, _: &str, _: Option<&AppEntry>) -> Result<(), PlatformError> {
        not_yet("opening a file")
    }
}

/// The apps that have a window, and the one in front, each with its folder.
fn with_a_window(front: Option<u32>) -> Vec<(u32, String)> {
    let windows = ffi::everywhere().unwrap_or_default();
    let apps: BTreeSet<u32> = windows.iter().map(|window| window.pid).chain(front).collect();
    apps.into_iter().filter_map(|pid| Some((pid, ffi::folder(pid)?))).collect()
}
