//! The two windows on the first display: what each of them shows, when it is drawn anew, and what a
//! click on the strip hits.

use std::fmt;
use std::rc::Rc;
use std::time::Duration;

use eileen_platform::PlatformError;
use eileen_platform::hud::{
    Frame, HudClick, HudEvent, HudSurface, HudWaker, Layer, Rect, Screen, TextMeasure,
};
use eileen_trace::names;

use crate::ffi::{
    App, Display, Event, Panel, Part, Picture, Pool, Source, Until, at_once, display, double_click,
    waker,
};
use crate::paint::paint;
use crate::text::CoreText;

/// How far apart the two clicks of a double click may be when the system does not say.
const DOUBLE_CLICK: Duration = Duration::from_millis(500);

/// The overlay and the strip on macOS.
pub struct MacHudSurface {
    app: App,
    text: Rc<CoreText>,
    display: Display,
    overlay: Window,
    strip: Window,
}

/// One of the two windows and the layer it shows, if any.
struct Window {
    panel: Panel,
    shows: Option<Layer>,
}

impl fmt::Debug for MacHudSurface {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MacHudSurface").field("display", &self.display).finish_non_exhaustive()
    }
}

impl MacHudSurface {
    /// The two windows on the display with the menu bar, showing nothing yet. It has to be called
    /// once, on the first thread of the process, which it makes an app without an icon in the Dock.
    ///
    /// # Errors
    ///
    /// [`PlatformError::Refused`] on another thread or a second time, and
    /// [`PlatformError::Unavailable`] when this session has no screen, as one over SSH has not.
    pub fn new() -> Result<Self, PlatformError> {
        let _pool = Pool::new();
        let app = App::start()?;
        let display = display().ok_or(PlatformError::Unavailable { what: "a display" })?;
        Ok(Self {
            app,
            text: Rc::new(CoreText::new(display.scale)),
            display,
            overlay: Window::new(Part::Overlay)?,
            strip: Window::new(Part::Strip)?,
        })
    }

    /// Lets screenshots and screen shares show the HUD, as a demo or a test wants it.
    #[cfg(feature = "testing")]
    pub fn share(&self) {
        let _pool = Pool::new();
        self.overlay.panel.share();
        self.strip.panel.share();
    }

    /// What changed about the windows or the display since the HUD was last told: one thing at a time,
    /// and the next when it asks again.
    fn change(&mut self) -> Option<HudEvent> {
        if self.overlay.panel.has_moved() || self.strip.panel.has_moved() {
            (self.overlay.shows, self.strip.shows) = (None, None);
            return Some(HudEvent::Moved);
        }
        // With no display at all, as while a laptop's lid is closed, the last one is as good.
        let display = display().unwrap_or(self.display);
        if display == self.display {
            return None;
        }
        if (display.scale - self.display.scale).abs() > f64::EPSILON {
            self.text.rescale(display.scale);
        }
        self.display = display;
        // What the windows show is where the last display had it.
        (self.overlay.shows, self.strip.shows) = (None, None);
        Some(HudEvent::Screen(self.screen()))
    }

    /// One turn of a wait: what ends it, or `None` when it goes on.
    fn turn(&mut self, until: Until) -> Option<HudEvent> {
        let _pool = Pool::new();
        // The system's news only ends a wait: what is new shows here, before the next one.
        if let Some(event) = self.change() {
            return Some(event);
        }
        match self.app.next(until) {
            None => until.is_over().then_some(HudEvent::Nothing),
            Some(Event::Woken) => Some(HudEvent::Nothing),
            Some(Event::Down { window, at, age, source: Source { pid, device } })
                if window == self.strip.panel.number() =>
            {
                tracing::debug!(name: names::HUD_CLICK_SOURCE, pid, device);
                // Nothing here can yet tell a press of the user's hand from one that a program made,
                // so none passes for the first.
                let at = self.display.pixel(at);
                Some(HudEvent::Click(HudClick { at, physical: false, age }))
            }
            Some(Event::Down { .. } | Event::Other) => None,
        }
    }
}

impl HudSurface for MacHudSurface {
    fn text(&self) -> Rc<dyn TextMeasure> {
        Rc::<CoreText>::clone(&self.text)
    }

    fn screen(&self) -> Screen {
        self.display.screen()
    }

    /// Nothing here looks for such an app yet.
    fn full_screen(&self) -> bool {
        false
    }

    fn double_click(&self) -> Duration {
        let _pool = Pool::new();
        double_click().unwrap_or(DOUBLE_CLICK)
    }

    fn draw(&mut self, frame: &Frame) -> Result<(), PlatformError> {
        let _pool = Pool::new();
        let Self { text, display, overlay, strip, .. } = self;
        let overlay_changes = overlay.change(&frame.overlay, display, text)?;
        let strip_changes = strip.change(&frame.strip, display, text)?;
        text.drawn();
        at_once(|| {
            overlay.show(&frame.overlay, overlay_changes, display);
            strip.show(&frame.strip, strip_changes, display);
        });
        Ok(())
    }

    fn hide(&mut self) -> Result<(), PlatformError> {
        let _pool = Pool::new();
        at_once(|| {
            self.overlay.hide();
            self.strip.hide();
        });
        Ok(())
    }

    fn wait(&mut self, timeout: Option<Duration>) -> Result<HudEvent, PlatformError> {
        let until = timeout.map_or(Until::NEVER, Until::after);
        loop {
            if let Some(event) = self.turn(until) {
                return Ok(event);
            }
        }
    }

    fn waker(&self) -> HudWaker {
        waker()
    }
}

/// What a window is to do for a new layer.
enum Change {
    /// Nothing, since it shows it already.
    None,
    /// Go, since there is nothing in it.
    Hide,
    /// Show this picture in this rectangle.
    Show(Picture, Rect),
}

impl Window {
    fn new(part: Part) -> Result<Self, PlatformError> {
        let panel = Panel::new(part).ok_or(PlatformError::Unavailable { what: "a window" })?;
        Ok(Self { panel, shows: None })
    }

    /// Draws the layer, unless the window shows it.
    fn change(
        &self,
        layer: &Layer,
        display: &Display,
        text: &CoreText,
    ) -> Result<Change, PlatformError> {
        if self.shows.as_ref() == Some(layer) {
            return Ok(Change::None);
        }
        let bounds = display.whole_points(&layer.bounds);
        let Some(canvas) = paint(&bounds, &layer.items, text)? else { return Ok(Change::Hide) };
        let picture = canvas.picture();
        let picture = picture.ok_or(PlatformError::Unavailable { what: "the HUD's picture" })?;
        Ok(Change::Show(picture, bounds))
    }

    fn show(&mut self, layer: &Layer, change: Change, display: &Display) {
        match change {
            Change::None => return,
            Change::Hide => self.panel.hide(),
            Change::Show(picture, bounds) => {
                let strength = f64::from(layer.opacity_pct.min(100)) / 100.0;
                self.panel.show(display.area(&bounds), &picture, display.scale, strength);
            }
        }
        self.shows = Some(layer.clone());
    }

    fn hide(&mut self) {
        self.panel.hide();
        self.shows = None;
    }
}
