//! The HUD's windows (BUILD.md sections 2.9 and 3.4): what `eileen-hud` asks of each operating
//! system.
//!
//! `eileen-hud` decides what shows and where. A [`HudSurface`] only shows it: it says how much
//! room a text takes ([`TextMeasure`]), draws a [`Frame`], and waits for what happens next. What
//! the HUD says, and which click counts, is therefore the same on every system and is tested
//! without one.
//!
//! The surface waits when it is asked to, rather than running a loop of its own that calls back.
//! So the loop is `eileen-hud`'s, in one place, and a test drives it one event at a time.

mod draw;

use std::fmt;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

pub use eileen_contracts::desktop::{Point, Rect};

pub use self::draw::{
    Align, Frame, Icon, Item, Keep, Layer, Line, Paged, Place, Rgba, Text, Turn, Weight,
};
use crate::PlatformError;

/// The HUD's two windows, the click-through overlay and the strip (`eileen-hud-win`,
/// `eileen-hud-mac`), driven by `eileen-hud`. Not `Send`: it lives on the thread that made it,
/// which on macOS has to be the process's first.
///
/// Whatever a frame holds, an implementation keeps to these:
///
/// - Neither window takes the keyboard or brings Eileen to the front, a click on the strip
///   included. The overlay lets every click through to what is behind it.
/// - The strip is above the overlay, so nothing the overlay draws can cover a control.
/// - Both windows stay out of screenshots, recordings and shared screens as far as the system
///   lets them.
/// - What a frame holds while an app has the monitor for itself ([`HudSurface::full_screen`]) shows
///   above that app's windows, as far as the system lets it.
/// - Nothing shows before the first [`HudSurface::draw`].
pub trait HudSurface {
    /// The engine that draws the texts, which the layout asks how much room each of them takes.
    fn text(&self) -> Rc<dyn TextMeasure>;

    /// The monitor the HUD is on, until a [`HudEvent::Screen`] says otherwise.
    fn screen(&self) -> Screen;

    /// Whether an app has that monitor for itself, which hides the HUD, all but the bar of the
    /// bypass mode, until a [`HudEvent::FullScreen`] says otherwise. A surface that cannot tell yet
    /// answers `true`: a HUD that comes a moment late is better than one that shows up on somebody's
    /// slides.
    fn full_screen(&self) -> bool;

    /// How far apart the two clicks of a double click may be, as the user set it.
    fn double_click(&self) -> Duration;

    /// Puts the frame on the screen, both windows at once, and shows them if they were hidden. It
    /// returns once the frame is on its way to the screen.
    ///
    /// A live thumbnail that the surface cannot show, such as one of a window that has closed, leaves
    /// its box empty. A frame with anything else in it that the surface cannot draw is refused whole,
    /// because a click may agree only to what shows.
    ///
    /// # Errors
    ///
    /// [`PlatformError::Unavailable`] for a frame that this surface cannot draw, where a new process
    /// would do no better, and any other error when the windows themselves failed. After either
    /// nobody knows what is on the screen.
    fn draw(&mut self, frame: &Frame) -> Result<(), PlatformError>;

    /// Takes both windows off the screen until the next [`HudSurface::draw`].
    fn hide(&mut self) -> Result<(), PlatformError>;

    /// Waits for the next event, but no longer than `timeout`, nor once a [`HudWaker`] is called.
    /// An error says that no event will come any more.
    fn wait(&mut self, timeout: Option<Duration>) -> Result<HudEvent, PlatformError>;

    /// What ends a wait from another thread.
    fn waker(&self) -> HudWaker;
}

/// Ends a [`HudSurface::wait`] from any thread: the one that runs, or else the next.
pub type HudWaker = Arc<dyn Fn() + Send + Sync>;

/// What a [`HudSurface::wait`] ended with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HudEvent {
    /// The main button went down on the strip.
    Click(HudClick),
    /// The monitor changed its size, its scale or its place, or the HUD is on another one. What
    /// shows is drawn again then, because the system may have moved the windows.
    Screen(Screen),
    /// Something else moved a window, such as a program that arranges those of every app. What shows
    /// is drawn again in its place, and the user has not seen it there yet.
    Moved,
    /// Whether an app fills the screen or presents, which hides the HUD, all but the bar of the
    /// bypass mode (BUILD.md sections 2.9 and 2.20).
    FullScreen(bool),
    /// Nothing to act on: the time is up, or a waker was called.
    Nothing,
}

/// A click on the strip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HudClick {
    /// Where the button went down, in the frame's coordinates.
    pub at: Point,
    /// Whether it passed the system's check for the user's own hand (BUILD.md section 2.9).
    pub physical: bool,
    /// How long ago the button went down, by the event's own time, since the HUD may have been
    /// busy then.
    pub age: Duration,
}

/// The monitor the HUD is drawn on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Screen {
    /// The monitor's work area (the monitor without the taskbar), physical pixels.
    pub work_area: Rect,
    /// The monitor's DPI scale, percent: 100 at 96 DPI.
    pub dpi_pct: u16,
}

/// The engine that draws the HUD's texts, as the layout asks it how much room each one takes.
///
/// The layout has no fonts. It asks how many lines each text that may wrap needs, at the width,
/// size and weight it is then drawn with. So a box is as high as its text in every font, language
/// and scale, and the layout knows of a text that does not fit before anyone can click on it. Only
/// the engine that draws can answer: an estimate from the length of a text is wrong for some font
/// or script.
pub trait TextMeasure: fmt::Debug {
    /// The room `content` takes in a font of `size` pixels when it wraps at `width` pixels, laid
    /// out as [`Text`] says, or `None` when the engine cannot lay it out. A `width` of `u32::MAX`
    /// asks for a text that wraps only at its own line breaks.
    ///
    /// The layout asks for every text again with each frame, up to ten times a second, so an
    /// engine does well to keep what it laid out until the text changes.
    fn measure(&self, content: &str, width: u32, size: u32, weight: Weight) -> Option<Extent>;
}

impl<T: TextMeasure + ?Sized> TextMeasure for Rc<T> {
    fn measure(&self, content: &str, width: u32, size: u32, weight: Weight) -> Option<Extent> {
        T::measure(self, content, width, size, weight)
    }
}

/// The room a text takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Extent {
    /// Its lines, at least one.
    pub lines: u32,
    /// The width of its widest line in pixels, rounded up so that the same text on that width
    /// takes no more lines.
    pub width: u32,
}

#[cfg(any(test, feature = "fake"))]
pub use self::fake::FakeHudSurface;

#[cfg(any(test, feature = "fake"))]
mod fake {
    use std::collections::VecDeque;
    use std::fmt;
    use std::rc::Rc;
    use std::sync::Arc;
    use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
    use std::time::Duration;

    use super::{Frame, HudEvent, HudSurface, HudWaker, Screen, TextMeasure};
    use crate::PlatformError;

    /// A surface that keeps what it drew and plays the events a test queued.
    pub struct FakeHudSurface {
        /// What it says of the texts.
        pub text: Rc<dyn TextMeasure>,
        /// The monitor it says it is on.
        pub screen: Screen,
        /// Whether it says that an app has that monitor for itself.
        pub full_screen: bool,
        /// The user's double-click time.
        pub double_click: Duration,
        /// Every frame it drew, in order.
        pub frames: Vec<Frame>,
        /// Whether the windows show.
        pub shows: bool,
        /// What the next drawings answer instead of drawing, one each.
        pub refusals: VecDeque<PlatformError>,
        /// Runs during each drawing, so that a test can have one take a while.
        pub on_draw: Box<dyn FnMut()>,
        /// What hiding and waiting answer once the windows are lost.
        pub lost: Option<PlatformError>,
        /// The events to come.
        pub events: VecDeque<HudEvent>,
        /// The timeout of every wait so far.
        pub waits: Vec<Option<Duration>>,
        /// How long a wait without a timeout goes on, so that a test in which nobody wakes the HUD
        /// fails instead of hanging.
        pub patience: Duration,
        /// Holds the one wake that a waker left.
        woken: Receiver<()>,
        waker: SyncSender<()>,
    }

    impl FakeHudSurface {
        /// A surface on `screen` that shows nothing, whose texts `text` measures.
        #[must_use]
        pub fn new(screen: Screen, text: Rc<dyn TextMeasure>) -> Self {
            let (waker, woken) = sync_channel(1);
            Self {
                text,
                screen,
                full_screen: false,
                double_click: Duration::from_millis(500),
                frames: Vec::new(),
                shows: false,
                refusals: VecDeque::new(),
                on_draw: Box::new(|| {}),
                lost: None,
                events: VecDeque::new(),
                waits: Vec::new(),
                patience: Duration::from_secs(10),
                woken,
                waker,
            }
        }
    }

    impl fmt::Debug for FakeHudSurface {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.debug_struct("FakeHudSurface")
                .field("frames", &self.frames.len())
                .field("shows", &self.shows)
                .field("events", &self.events)
                .finish_non_exhaustive()
        }
    }

    impl HudSurface for FakeHudSurface {
        fn text(&self) -> Rc<dyn TextMeasure> {
            Rc::clone(&self.text)
        }

        fn screen(&self) -> Screen {
            self.screen
        }

        fn full_screen(&self) -> bool {
            self.full_screen
        }

        fn double_click(&self) -> Duration {
            self.double_click
        }

        fn draw(&mut self, frame: &Frame) -> Result<(), PlatformError> {
            (self.on_draw)();
            if let Some(refusal) = self.refusals.pop_front() {
                return Err(refusal);
            }
            self.frames.push(frame.clone());
            self.shows = true;
            Ok(())
        }

        fn hide(&mut self) -> Result<(), PlatformError> {
            self.shows = false;
            self.lost.clone().map_or(Ok(()), Err)
        }

        /// It never waits for the time to pass: with no event and no wake it answers a wait that
        /// has a timeout at once, and one without a timeout when a waker is called. When none is,
        /// that one fails once its patience is over.
        fn wait(&mut self, timeout: Option<Duration>) -> Result<HudEvent, PlatformError> {
            self.waits.push(timeout);
            if let Some(lost) = &self.lost {
                return Err(lost.clone());
            }
            if let Some(event) = self.events.pop_front() {
                return Ok(event);
            }
            if self.woken.try_recv().is_err() && timeout.is_none() {
                let nobody = PlatformError::DeadlineExceeded { call: "the wait for a waker" };
                self.woken.recv_timeout(self.patience).map_err(|_| nobody)?;
            }
            Ok(HudEvent::Nothing)
        }

        fn waker(&self) -> HudWaker {
            let waker = self.waker.clone();
            Arc::new(move || {
                // A wake that is still there ends the same wait.
                let _already = waker.try_send(());
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;
    use std::time::Duration;

    use super::{
        Extent, FakeHudSurface, Frame, HudEvent, HudSurface as _, Layer, Rect, Screen, TextMeasure,
        Weight,
    };
    use crate::PlatformError;

    /// Says that every text takes one line of 7 pixels.
    #[derive(Debug)]
    struct Seven;

    impl TextMeasure for Seven {
        fn measure(&self, _: &str, _: u32, _: u32, _: Weight) -> Option<Extent> {
            Some(Extent { lines: 1, width: 7 })
        }
    }

    const SCREEN: Screen = Screen { work_area: Rect { x: 0, y: 0, w: 800, h: 600 }, dpi_pct: 100 };

    fn surface() -> FakeHudSurface {
        FakeHudSurface::new(SCREEN, Rc::new(Seven))
    }

    fn frame() -> Frame {
        let layer = Layer { bounds: SCREEN.work_area, opacity_pct: 90, items: Vec::new() };
        Frame { overlay: layer.clone(), strip: layer }
    }

    #[test]
    fn the_fake_shows_what_it_draws_until_it_hides() {
        let mut hud = surface();
        assert!(!hud.shows, "nothing shows before the first drawing");
        assert_eq!(hud.draw(&frame()), Ok(()));
        assert!(hud.shows);
        assert_eq!(hud.hide(), Ok(()));
        assert!(!hud.shows);
        let refusal = PlatformError::Unavailable { what: "a picture" };
        hud.refusals.push_back(refusal.clone());
        assert_eq!(hud.draw(&frame()), Err(refusal));
        assert_eq!((hud.frames.len(), hud.shows), (1, false), "a refused frame is not drawn");
        assert_eq!(hud.draw(&frame()), Ok(()));
        assert_eq!((hud.frames, hud.shows), (vec![frame(), frame()], true));
    }

    #[test]
    fn a_wait_ends_with_an_event_a_wake_or_the_time() {
        let mut hud = surface();
        let second = Some(Duration::from_secs(1));
        assert_eq!(hud.wait(second), Ok(HudEvent::Nothing), "the time is up");
        let wake = hud.waker();
        wake();
        wake();
        hud.events.push_back(HudEvent::FullScreen(true));
        assert_eq!(hud.wait(None), Ok(HudEvent::FullScreen(true)));
        assert_eq!(hud.wait(None), Ok(HudEvent::Nothing), "a wake from before the wait ends it");
        assert_eq!(hud.wait(second), Ok(HudEvent::Nothing), "two wakes in a row end one wait");
        assert_eq!(hud.waits, [second, None, None, second]);
        hud.patience = Duration::ZERO;
        let nobody = PlatformError::DeadlineExceeded { call: "the wait for a waker" };
        assert_eq!(hud.wait(None), Err(nobody));
    }

    #[test]
    fn a_fake_that_lost_its_windows_says_so() {
        let mut hud = surface();
        hud.events.push_back(HudEvent::Nothing);
        let lost = PlatformError::Os { call: "wait", code: 5 };
        hud.lost = Some(lost.clone());
        assert_eq!((hud.hide(), hud.wait(None)), (Err(lost.clone()), Err(lost)));
        assert_eq!(hud.events.len(), 1, "no event comes any more");
    }

    #[test]
    fn a_shared_engine_answers_as_the_engine_does() {
        let shared: Rc<dyn TextMeasure> = surface().text();
        let extent = shared.measure("text", 100, 12, Weight::Bold);
        assert_eq!(extent, Some(Extent { lines: 1, width: 7 }));
    }
}
