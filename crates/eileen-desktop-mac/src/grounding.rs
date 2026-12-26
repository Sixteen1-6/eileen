//! What is on the screen, for `eileen-platform`'s `Grounding`.

use eileen_contracts::desktop::{
    DesktopChange, ElementInfo, Monitor, Point, PresentationState, Selection, WindowInfo, WindowRef,
};
use eileen_platform::{Deadline, Grounding, PlatformError, Subscription};

use crate::{ffi, listing};

/// This Mac's screen, read anew for each question.
///
/// The windows come from the window server, which waits for no app and needs no permission. It gives
/// only those on the screen, without their titles. What the crate does not read yet has the answer
/// `Unavailable`.
#[derive(Debug, Clone, Copy, Default)]
pub struct MacGrounding(());

impl MacGrounding {
    /// The screen of the user that this process runs for.
    #[must_use]
    pub const fn system() -> Self {
        Self(())
    }
}

/// The answer to what this crate does not read yet.
const fn not_yet<T>(what: &'static str) -> Result<T, PlatformError> {
    Err(PlatformError::Unavailable { what })
}

impl Grounding for MacGrounding {
    fn monitors(&self) -> Result<Vec<Monitor>, PlatformError> {
        not_yet("the screens")
    }

    fn windows(&self, _include_minimized: bool) -> Result<Vec<WindowInfo>, PlatformError> {
        let all = ffi::described()?;
        Ok(listing::windows(all, ffi::front_process()?, ffi::program))
    }

    fn foreground(&self) -> Result<Option<WindowRef>, PlatformError> {
        let front = self.windows(false)?.into_iter().find(|window| window.is_foreground);
        Ok(front.map(|WindowInfo { hwnd, pid, .. }| WindowRef { hwnd, pid }))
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
