//! The two windows on the first display: where they go, when they are drawn, and what a click on
//! the strip hits.

use std::fmt;
use std::rc::Rc;
use std::time::Duration;

use eileen_platform::PlatformError;
use eileen_platform::hud::{
    Frame, HudClick, HudEvent, HudSurface, HudWaker, Layer, Point, Rect, Screen, TextMeasure,
};

use crate::ffi::{
    App, Area, Canvas, Display, Event, Panel, Part, Until, at_once, display, displays_changed,
    double_click, waker, wide_app_keeps_awake,
};
use crate::paint::paint;
use crate::text::CoreText;

/// How far apart the two clicks of a double click may be when the system does not say.
const DOUBLE_CLICK: Duration = Duration::from_millis(500);

/// How often the HUD looks for a film while an app is in full-screen mode. The system tells nobody
/// when one starts or ends.
const LOOKS: Duration = Duration::from_secs(2);

/// The overlay and the strip on macOS.
pub struct MacHudSurface {
    app: App,
    text: Rc<CoreText>,
    display: Display,
    overlay: Window,
    strip: Window,
    /// Whether an app in full-screen mode shows a film, and when to look again. `None` while no app
    /// is in full-screen mode.
    film: Option<(bool, Until)>,
    /// Whether the HUD was told that an app has the screen for itself.
    covered: bool,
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
    /// on the first thread of the process, which it makes an app without an icon in the Dock.
    ///
    /// # Errors
    ///
    /// [`PlatformError::Refused`] on another thread, and [`PlatformError::Unavailable`] when this
    /// session has no screen, as one over SSH has not.
    pub fn new() -> Result<Self, PlatformError> {
        let app = App::start()?;
        let display = display().ok_or(PlatformError::Unavailable { what: "a display" })?;
        Ok(Self {
            app,
            text: Rc::new(CoreText::new(display.scale)),
            display,
            overlay: Window::new(Part::Overlay)?,
            strip: Window::new(Part::Strip)?,
            film: None,
            covered: false,
        })
    }

    /// What changed about the display, or in front of the HUD, since it was last told: one thing at
    /// a time, and the next one when it asks again.
    fn change(&mut self) -> Option<HudEvent> {
        let told = displays_changed();
        // With no display at all, as while a laptop's lid is closed, the last one is as good.
        let display = display().unwrap_or(self.display);
        if told || display != self.display {
            if (display.scale - self.display.scale).abs() > f64::EPSILON {
                self.text.rescale(display.scale);
            }
            self.display = display;
            // What the windows show is where the last display had it, or where the system moved it
            // meanwhile, though the display is as it was again.
            (self.overlay.shows, self.strip.shows) = (None, None);
            return Some(HudEvent::Screen(self.screen()));
        }
        let covered = self.is_covered();
        (covered != self.covered).then(|| {
            self.covered = covered;
            HudEvent::FullScreen(covered)
        })
    }

    /// Whether an app has the screen for itself: it hides the menu bar, or it is in full-screen
    /// mode and keeps the display awake, as for a film or a call. Full-screen mode alone is where
    /// many people work all day.
    fn is_covered(&mut self) -> bool {
        if !self.app.full_screen() {
            self.film = None;
        } else if self.film.as_ref().is_none_or(|(_, look)| look.is_over()) {
            let film = wide_app_keeps_awake(self.display.whole.w);
            self.film = Until::after(Some(LOOKS)).map(|look| (film, look));
        }
        self.app.hides_the_menu_bar() || matches!(self.film, Some((true, _)))
    }
}

impl HudSurface for MacHudSurface {
    fn text(&self) -> Rc<dyn TextMeasure> {
        Rc::<CoreText>::clone(&self.text)
    }

    fn screen(&self) -> Screen {
        self.display.screen()
    }

    fn double_click(&self) -> Duration {
        double_click().unwrap_or(DOUBLE_CLICK)
    }

    fn draw(&mut self, frame: &Frame) -> Result<(), PlatformError> {
        let Self { text, display, overlay, strip, .. } = self;
        let overlay_changes = overlay.change(&frame.overlay, display, text)?;
        let strip_changes = strip.change(&frame.strip, display, text)?;
        text.drawn();
        at_once(|| {
            overlay.show(&frame.overlay, overlay_changes, display)?;
            strip.show(&frame.strip, strip_changes, display)
        })
    }

    fn hide(&mut self) -> Result<(), PlatformError> {
        at_once(|| {
            self.overlay.hide();
            self.strip.hide();
        });
        Ok(())
    }

    fn wait(&mut self, timeout: Option<Duration>) -> Result<HudEvent, PlatformError> {
        let until = Until::after(timeout);
        let until = until.ok_or(PlatformError::Unavailable { what: "the system's clock" })?;
        loop {
            // The system's news only ends a wait: what is new shows here, before the next one.
            if let Some(event) = self.change() {
                return Ok(event);
            }
            let look = self.film.as_ref().map(|(_, look)| look);
            match self.app.next(look.map_or(&until, |look| until.or_sooner(look))) {
                None if !until.is_over() => {}
                None | Some(Event::Woken) => return Ok(HudEvent::Nothing),
                Some(Event::Down { window, at, age }) if window == self.strip.panel.number() => {
                    if let Some(at) = self.strip.pixel(at, &self.display) {
                        // Nothing here can yet tell a press of the user's hand from one that a
                        // program made, so none passes for the first.
                        return Ok(HudEvent::Click(HudClick { at, physical: false, age }));
                    }
                }
                Some(Event::Down { .. } | Event::Other) => {}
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
    Show(Canvas, Rect),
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
        if layer.items.is_empty() {
            return Ok(Change::Hide);
        }
        let bounds = display.whole_points(&layer.bounds);
        Ok(Change::Show(paint(&bounds, &layer.items, text)?, bounds))
    }

    fn show(
        &mut self,
        layer: &Layer,
        change: Change,
        display: &Display,
    ) -> Result<(), PlatformError> {
        match change {
            Change::None => return Ok(()),
            Change::Hide => self.panel.hide(),
            Change::Show(picture, bounds) => {
                let strength = f64::from(layer.opacity_pct.min(100)) / 100.0;
                let shown =
                    self.panel.show(display.area(&bounds), &picture, display.scale, strength);
                shown.ok_or(PlatformError::Unavailable { what: "the HUD's picture" })?;
            }
        }
        self.shows = Some(layer.clone());
        Ok(())
    }

    fn hide(&mut self) {
        self.panel.hide();
        self.shows = None;
    }

    /// The pixel of the frame at this place, in points from the window's lower left corner, or
    /// `None` when the window shows nothing.
    fn pixel(&self, at: (f64, f64), display: &Display) -> Option<Point> {
        self.shows.as_ref().map(|layer| display.pixel(&display.whole_points(&layer.bounds), at))
    }
}

/// The frame counts the pixels of this display from its upper left corner, and the system its
/// points from the lower left one.
impl Display {
    fn screen(&self) -> Screen {
        let Area { x, y, w, h } = self.free;
        let size = |points: f64| whole(points * self.scale).unsigned_abs();
        let work_area = Rect {
            x: whole(x * self.scale),
            y: whole((self.whole.h - y - h) * self.scale),
            w: size(w),
            h: size(h),
        };
        let dpi_pct = u16::try_from(whole(self.scale * 100.0)).unwrap_or(100);
        Screen { work_area, dpi_pct }
    }

    /// The rectangle widened to whole points, which a window has to be at.
    fn whole_points(&self, rect: &Rect) -> Rect {
        let point = i64::from(whole(self.scale.ceil()).max(1));
        let out = |start: i32, length: u32| {
            let (start, end) = (i64::from(start), i64::from(start) + i64::from(length));
            let first = start.div_euclid(point) * point;
            let last = (end + point - 1).div_euclid(point) * point;
            let start = i32::try_from(first).unwrap_or(i32::MIN);
            (start, u32::try_from(last - first).unwrap_or(u32::MAX))
        };
        let ((x, w), (y, h)) = (out(rect.x, rect.w), out(rect.y, rect.h));
        Rect { x, y, w, h }
    }

    /// The pixel at this place of the window that shows `rect`, in points from its lower left
    /// corner.
    fn pixel(&self, rect: &Rect, (x, y): (f64, f64)) -> Point {
        let down = f64::from(rect.h) - y * self.scale;
        Point {
            x: rect.x.saturating_add(whole(x * self.scale)),
            y: rect.y.saturating_add(whole(down)),
        }
    }

    /// Where the rectangle is for the system.
    fn area(&self, rect: &Rect) -> Area {
        let (w, h) = (f64::from(rect.w) / self.scale, f64::from(rect.h) / self.scale);
        let (x, down) = (f64::from(rect.x) / self.scale, f64::from(rect.y) / self.scale);
        Area { x, y: self.whole.h - down - h, w, h }
    }
}

/// The whole number under this one.
const fn whole(number: f64) -> i32 {
    #[expect(clippy::cast_possible_truncation, reason = "a cast ends at the ends of the type")]
    let whole = number.floor() as i32;
    whole
}

#[cfg(test)]
mod tests;
