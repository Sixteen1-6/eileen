//! The two windows on the first display: what each of them shows, when it is drawn anew, when an app
//! has the display for itself, and what a click on the strip hits.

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
    waker, wide_app_keeps_awake,
};
use crate::paint::paint;
use crate::text::CoreText;

/// How far apart the two clicks of a double click may be when the system does not say.
const DOUBLE_CLICK: Duration = Duration::from_millis(500);

/// How often the HUD looks for a film while an app in full-screen mode has the display. The system
/// tells nobody when one starts or ends.
const LOOKS: Duration = Duration::from_secs(2);

/// The overlay and the strip on macOS.
pub struct MacHudSurface {
    app: App,
    text: Rc<CoreText>,
    display: Display,
    overlay: Window,
    strip: Window,
    /// Whether the app in full-screen mode shows a film, and when to look again. `None` while no such
    /// app has the display.
    film: Option<(bool, Until)>,
    /// Whether the HUD was told that an app has the display for itself. It is until the first wait,
    /// since the system takes a moment to say that none has.
    covered: bool,
    /// Whether a click with both marks of the user's own hand counts as one. Without the feature
    /// `testing` none does, whatever this is.
    by_marks: bool,
}

/// One of the two windows and the layer it shows, if any.
struct Window {
    panel: Panel,
    shows: Option<Layer>,
}

impl fmt::Debug for MacHudSurface {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MacHudSurface")
            .field("display", &self.display)
            .field("covered", &self.covered)
            .finish_non_exhaustive()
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
        app.settle();
        let display = display().ok_or(PlatformError::Unavailable { what: "a display" })?;
        Ok(Self {
            app,
            text: Rc::new(CoreText::new(display.scale)),
            display,
            overlay: Window::new(Part::Overlay)?,
            strip: Window::new(Part::Strip)?,
            film: None,
            covered: true,
            by_marks: false,
        })
    }

    /// Lets screenshots and screen shares show the HUD, as a demo or a test wants it.
    #[cfg(feature = "testing")]
    pub fn share(&self) {
        let _pool = Pool::new();
        self.overlay.panel.share();
        self.strip.panel.share();
    }

    /// Has a click count as the user's own when it has both marks of that (docs/MACOS.md section 4).
    /// Whether they are right shows only on a Mac that somebody sits at, which is what the demo is
    /// for. Until then the HUD itself makes no use of this, and every click on it counts as a
    /// program's.
    #[cfg(feature = "testing")]
    pub const fn go_by_marks(&mut self) {
        self.by_marks = true;
    }

    /// What changed about the windows, the display or who has it since the HUD was last told: one thing
    /// at a time, and the next when it asks again.
    fn change(&mut self) -> Option<HudEvent> {
        if self.overlay.panel.has_moved() || self.strip.panel.has_moved() {
            (self.overlay.shows, self.strip.shows) = (None, None);
            return Some(HudEvent::Moved);
        }
        // With no display at all, as while a laptop's lid is closed, the last one is as good.
        let display = display().unwrap_or(self.display);
        if display != self.display {
            if (display.scale - self.display.scale).abs() > f64::EPSILON {
                self.text.rescale(display.scale);
            }
            self.display = display;
            self.app.follow();
            // What the windows show is where the last display had it.
            (self.overlay.shows, self.strip.shows) = (None, None);
            return Some(HudEvent::Screen(self.screen()));
        }
        let covered = self.is_covered();
        (covered != self.covered).then(|| {
            self.covered = covered;
            HudEvent::FullScreen(covered)
        })
    }

    /// Whether an app has the display for itself: the one in front hides the menu bar, or one in
    /// full-screen mode keeps the display awake, as for a film. Full-screen mode alone is where many
    /// people work all day.
    fn is_covered(&mut self) -> bool {
        if !self.app.follows(&self.display) {
            self.app.follow();
        }
        if !self.app.full_screen() {
            self.film = None;
        } else if self.film.is_none_or(|(_, look)| look.is_over()) {
            self.film = Some((wide_app_keeps_awake(self.display.whole), Until::after(LOOKS)));
        }
        self.app.hides_the_menu_bar() || matches!(self.film, Some((true, _)))
    }

    /// One turn of a wait: what ends it, or `None` when it goes on.
    fn turn(&mut self, until: Until) -> Option<HudEvent> {
        let _pool = Pool::new();
        // The system's news only ends a wait: what is new shows here, before the next one.
        if let Some(event) = self.change() {
            return Some(event);
        }
        let look = self.film.map_or(until, |(_, look)| until.min(look));
        match self.app.next(look, cfg!(feature = "testing") && self.by_marks) {
            None => until.is_over().then_some(HudEvent::Nothing),
            Some(Event::Woken) => Some(HudEvent::Nothing),
            Some(Event::Down { window, at, age, source })
                if window == self.strip.panel.number() =>
            {
                let physical = source.as_ref().is_some_and(Source::is_a_hand);
                if let Some(Source { pid, device, sender, chain }) = source {
                    let (device, sender) = (device.as_str(), format_args!("{sender:#x}"));
                    tracing::debug!(name: names::HUD_CLICK_SOURCE, pid, device, sender, chain);
                }
                let at = self.display.pixel(at);
                Some(HudEvent::Click(HudClick { at, physical, age }))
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

    fn full_screen(&self) -> bool {
        self.covered
    }

    fn double_click(&self) -> Duration {
        let _pool = Pool::new();
        double_click().unwrap_or(DOUBLE_CLICK)
    }

    fn draw(&mut self, frame: &Frame) -> Result<(), PlatformError> {
        let _pool = Pool::new();
        let Self { text, display, overlay, strip, covered, .. } = self;
        let overlay_changes = overlay.change(&frame.overlay, display, text)?;
        let strip_changes = strip.change(&frame.strip, display, text)?;
        text.drawn();
        at_once(|| {
            overlay.show(&frame.overlay, overlay_changes, display);
            strip.show(&frame.strip, strip_changes, display);
        });
        // What still shows over an app that has the display is the bar of the bypass mode, and the
        // app's window must not cover it.
        strip.panel.rise(*covered);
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
        let no_memory = PlatformError::Os { call: "CGBitmapContextCreateImage", code: 0 };
        Ok(Change::Show(canvas.picture().ok_or(no_memory)?, bounds))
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
