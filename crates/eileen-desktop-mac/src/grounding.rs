//! What is on the screen, for `eileen-platform`'s `Grounding`.

use std::collections::BTreeMap;

use eileen_contracts::desktop::{
    DesktopChange, ElementInfo, Monitor, Point, PresentationState, Selection, WindowInfo, WindowRef,
};
use eileen_platform::{Deadline, Grounding, PlatformError, Subscription};
use eileen_stdx::clock::{Clock as _, system};

use crate::ffi::{self, Numbered, Silence};
use crate::listing::App;
use crate::patience::{Hung, Patience};
use crate::{browsers, listing, names, screens};

/// This Mac's screen, read anew for each question.
///
/// The window server says which windows are where, and each app what its windows are called. That takes
/// the permission for Accessibility, without which the windows are not listed. An app that does not
/// answer in time has windows without titles, and is not asked again for a while. What the crate does
/// not read yet has the answer `Unavailable`.
#[derive(Debug, Default)]
pub struct MacGrounding {
    hung: Hung,
}

/// The answer to a question that the user has not allowed yet.
pub(crate) const NOT_ALLOWED: PlatformError = PlatformError::Refused {
    what: "reading what is open",
    reason: "macOS asks for the user's permission first: System Settings, Privacy & Security, \
             Accessibility",
};

impl MacGrounding {
    /// The screen of the user that this process runs for.
    #[must_use]
    pub const fn system() -> Self {
        Self { hung: Hung::new() }
    }

    /// Which window is in front, as far as there is time to ask its app.
    pub(crate) fn front(
        &self,
        patience: &Patience<'_>,
    ) -> Result<Option<WindowRef>, PlatformError> {
        let front = ffi::front_process()?;
        let app = front.and_then(|pid| Some((pid, App::new(&ffi::program(pid)?))));
        let apps = self.asked(app.into_iter().collect(), patience)?;
        let windows = listing::windows(&[], &ffi::on_screen()?, front, &apps);
        let front = windows.into_iter().find(|window| window.is_foreground);
        Ok(front.map(|WindowInfo { hwnd, pid, .. }| WindowRef { hwnd, pid }))
    }

    /// Asks apps for their windows, in this order, as far as there is time.
    fn asked(
        &self,
        mut apps: Vec<(u32, App)>,
        patience: &Patience<'_>,
    ) -> Result<BTreeMap<u32, App>, PlatformError> {
        let numbered = Numbered::find()?;
        let clock = system();
        for (pid, app) in &mut apps {
            if !app.is_asked() || self.hung.has(*pid, clock.mono()) {
                continue;
            }
            app.says = ffi::said(*pid, numbered, patience).unwrap_or_else(|silence| {
                if silence == Silence::Late {
                    self.hung.note(*pid, clock.mono());
                }
                None
            });
        }
        Ok(apps.into_iter().collect())
    }
}

/// The answer to what this crate does not read yet.
const fn not_yet<T>(what: &'static str) -> Result<T, PlatformError> {
    Err(PlatformError::Unavailable { what })
}

impl Grounding for MacGrounding {
    fn monitors(&self) -> Result<Vec<Monitor>, PlatformError> {
        screens::system()
    }

    fn windows(&self, include_minimized: bool) -> Result<Vec<WindowInfo>, PlatformError> {
        if !ffi::is_allowed() {
            return Err(NOT_ALLOWED);
        }
        let everywhere = ffi::everywhere()?;
        let front = ffi::front_process()?;
        let is_asked =
            |(pid, shows): &(u32, bool)| *shows || include_minimized && ffi::is_regular(*pid);
        let owners = listing::owners(&everywhere).filter(is_asked).map(|(pid, _)| pid);
        // The user waits for the one in front first.
        let behind = owners.filter(|pid| Some(*pid) != front);
        let openers = ffi::openers()?;
        let app = |pid| {
            let program = ffi::program(pid)?;
            // An app that does not say which one it is may be a browser.
            let is_browser = ffi::bundle_id(pid).map_or_else(
                || names::app(&program).is_some(),
                |id| browsers::is_one(&id, &openers),
            );
            Some((pid, App { is_browser, ..App::new(&program) }))
        };
        let apps = front.into_iter().chain(behind).filter_map(app).collect();
        let mut apps = self.asked(apps, &Patience::new(system()))?;
        let on_screen = ffi::on_screen()?;
        // An app that has windows on other levels alone is not asked, but known by its name: macOS asks
        // for the user's finger or password there, also while another app is in front.
        for pid in on_screen.iter().map(|window| window.pid) {
            apps.entry(pid).or_insert_with(|| app(pid).map(|(_, app)| app).unwrap_or_default());
        }
        let mut windows = listing::windows(&everywhere, &on_screen, front, &apps);
        windows.retain(|window| include_minimized || !window.is_minimized);
        Ok(windows)
    }

    fn foreground(&self) -> Result<Option<WindowRef>, PlatformError> {
        self.front(&Patience::new(system()))
    }

    fn window_from_point(&self, _: Point) -> Result<Option<WindowRef>, PlatformError> {
        not_yet("the window at a point")
    }

    fn focused_element(&self, _: Deadline) -> Result<Option<ElementInfo>, PlatformError> {
        not_yet("what has the focus")
    }

    fn element_from_point(
        &self,
        _: Point,
        _: Deadline,
    ) -> Result<Option<ElementInfo>, PlatformError> {
        not_yet("the element at a point")
    }

    fn selection(&self, _: bool, _: Deadline) -> Result<Option<Selection>, PlatformError> {
        not_yet("the marked text")
    }

    fn presentation_state(&self) -> Result<PresentationState, PlatformError> {
        not_yet("whether the user presents something")
    }

    fn mic_in_use_elsewhere(&self) -> Result<bool, PlatformError> {
        not_yet("whether another app uses the microphone")
    }

    fn app_id(&self, window: WindowRef) -> Result<Option<String>, PlatformError> {
        Ok(ffi::bundle_id(window.pid))
    }

    fn subscribe(
        &self,
        _: Box<dyn Fn(DesktopChange) + Send + Sync>,
    ) -> Result<Subscription, PlatformError> {
        not_yet("reports of what changes on the screen")
    }
}
