//! What is on the screen, for `eileen-platform`'s `Grounding`.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, PoisonError};

use eileen_contracts::desktop::{
    DesktopChange, ElementInfo, Monitor, Point, PresentationState, Selection, WindowInfo, WindowRef,
};
use eileen_platform::{Deadline, Grounding, PlatformError, Subscription};
use eileen_stdx::clock::{Clock as _, system};

use crate::browsers::{self, Browser, Mark, PRIVATE_TITLE, SAFARI};
use crate::ffi::{self, Numbered, Silence};
use crate::listing::App;
use crate::patience::{Hung, Patience};
use crate::presenting::{fills_a_display, is_in_a_call};
use crate::seen::Seen;
use crate::{listing, names, screens};

/// This Mac's screen, read anew for each question.
///
/// The window server says which windows are where, and each app what its windows are called. That takes
/// the permission for Accessibility, without which the windows are not listed. An app that does not
/// answer in time has windows without titles, and is not asked again for a while. What the crate does
/// not read yet has the answer `Unavailable`.
#[derive(Debug, Default)]
pub struct MacGrounding {
    hung: Hung,
    /// How the Safari that this process is marks a private window.
    marks: Mutex<Option<(u32, Arc<[Mark]>)>>,
    /// What the last list had. Only one list is made at a time: an older one would forget what a newer
    /// one has found.
    seen: Mutex<Seen>,
}

/// The answer to a question that the user has not allowed yet.
pub(crate) const NOT_ALLOWED: PlatformError = PlatformError::Refused {
    what: "reading what is open",
    reason: "macOS asks for the user's permission first: System Settings, Privacy & Security, \
             Accessibility, which macOS 27 calls Device Control and Data Access, and 27.3 System & App \
             Protection Override",
};

impl MacGrounding {
    /// The screen of the user that this process runs for.
    #[must_use]
    pub const fn system() -> Self {
        Self { hung: Hung::new(), marks: Mutex::new(None), seen: Mutex::new(Seen::new()) }
    }

    /// Which window is in front, as far as there is time to ask its app.
    pub(crate) fn front(
        &self,
        patience: &Patience<'_>,
    ) -> Result<Option<WindowRef>, PlatformError> {
        let front = ffi::front_process()?;
        let app = front.and_then(|pid| Some((pid, App::new(&ffi::program(pid)?))));
        let apps = self.asked(app.into_iter().collect(), patience)?;
        let (on_screen, nobody) = (ffi::on_screen()?, Seen::new());
        let windows = listing::windows(&[], &on_screen, front, &apps, &nobody, &BTreeSet::new());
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
        for (pid, app) in apps.iter_mut().filter(|(_, app)| app.is_asked()) {
            let says = self.answer(*pid, || ffi::said(*pid, numbered, patience));
            app.says = says.unwrap_or_default();
        }
        Ok(apps.into_iter().collect())
    }

    /// The answer of an app, which is not asked for a while once it had none.
    fn answer<T>(
        &self,
        pid: u32,
        question: impl FnOnce() -> Result<T, Silence>,
    ) -> Result<T, Silence> {
        let clock = system();
        if self.hung.has(pid, clock.mono()) {
            return Err(Silence::Unasked);
        }
        question().inspect_err(|silence| {
            if *silence == Silence::Late {
                self.hung.note(pid, clock.mono());
            }
        })
    }

    /// Whether the app in front is in full-screen mode. Beside a notch that does not cover the whole
    /// display.
    fn is_full_screen(&self) -> Result<bool, PlatformError> {
        if !ffi::is_allowed() {
            return Err(NOT_ALLOWED);
        }
        let Some(front) = ffi::front_process()? else { return Ok(false) };
        if !ffi::program(front).is_some_and(|program| App::new(&program).is_asked()) {
            return Ok(false);
        }
        let patience = Patience::new(system());
        self.answer(front, || ffi::is_full_screen(front, &patience))
            .map_err(|silence| silence.error("AXFullScreen"))
    }

    /// How a Safari marks a private window, in every language. An update can change the words, and the
    /// Safari that runs keeps those that it started with.
    fn marks(&self, pid: u32) -> Arc<[Mark]> {
        let mut known = self.marks.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, marks)) = known.as_ref().filter(|(of, _)| *of == pid) {
            return Arc::clone(marks);
        }
        let titles: Vec<_> =
            SAFARI.iter().flat_map(|folder| ffi::words(folder, PRIVATE_TITLE)).collect();
        let marks = browsers::marks(&titles);
        *known = Some((pid, Arc::clone(&marks)));
        marks
    }
}

/// The answer to what this crate does not read yet.
pub(crate) const fn not_yet<T>(what: &'static str) -> Result<T, PlatformError> {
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
        let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        let everywhere = ffi::everywhere()?;
        let front = ffi::front_process()?;
        // Most programs that have windows and show none are helpers, which never do.
        let is_asked =
            |(pid, shows): &(u32, bool)| *shows || ffi::is_regular(*pid) || seen.has_app(*pid);
        let owners = listing::owners(&everywhere, &seen).filter(is_asked).map(|(pid, _)| pid);
        // The user waits for the one in front first.
        let behind = owners.filter(|pid| Some(*pid) != front);
        let openers = ffi::openers()?;
        let app = |pid| {
            let program = ffi::program(pid)?;
            let browser = match ffi::bundle_id(pid) {
                Some(id) => Browser::find(&id, &openers, || self.marks(pid)),
                // An app that does not say which one it is may be a browser.
                None => names::app(&program).map(|_| Browser::Other),
            };
            Some((pid, App { browser, ..App::new(&program) }))
        };
        let apps = front.into_iter().chain(behind).filter_map(app).collect();
        let patience = Patience::new(system());
        let mut apps = self.asked(apps, &patience)?;
        seen.complete(&mut apps, |pid, window| self.answer(pid, || window.again(&patience)));
        let on_screen = ffi::on_screen()?;
        let unnamed = listing::unnamed(&everywhere, &on_screen, &apps, &seen);
        let elsewhere = listing::elsewhere(&ffi::marks(unnamed));
        // An app that has windows on other levels alone is not asked, but known by its name: macOS asks
        // for the user's finger or password there, also while another app is in front. So is a helper whose
        // only window is on another desktop.
        let away = everywhere.iter().filter(|window| elsewhere.contains(&window.number));
        for pid in on_screen.iter().chain(away).map(|window| window.pid) {
            apps.entry(pid).or_insert_with(|| app(pid).map(|(_, app)| app).unwrap_or_default());
        }
        let mut windows =
            listing::windows(&everywhere, &on_screen, front, &apps, &seen, &elsewhere);
        seen.keep(&windows, &apps);
        drop(seen);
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

    /// Somebody films the screen, or an app has a whole display. macOS does not tell slides from another
    /// app that does.
    fn presentation_state(&self) -> Result<PresentationState, PlatformError> {
        if ffi::is_filmed()? {
            return Ok(PresentationState::Recording);
        }
        let has_a_display = fills_a_display(&ffi::on_screen()?, &ffi::places()?, ffi::is_regular);
        Ok(if has_a_display || self.is_full_screen()? {
            PresentationState::FullScreen
        } else {
            PresentationState::Normal
        })
    }

    fn mic_in_use_elsewhere(&self) -> Result<bool, PlatformError> {
        is_in_a_call()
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
