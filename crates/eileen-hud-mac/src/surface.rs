//! The two windows on the first display: what each of them shows, and where.

use std::fmt;

use eileen_platform::PlatformError;
use eileen_platform::hud::{Frame, Layer, Rect, Screen, TextMeasure};

use crate::ffi::{Canvas, Display, Panel, Part, at_once, display, start_app};
use crate::paint::paint;
use crate::text::CoreText;

/// The overlay and the strip on macOS.
pub struct MacHudSurface {
    text: CoreText,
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
    /// on the first thread of the process, which it makes an app without an icon in the Dock.
    ///
    /// # Errors
    ///
    /// [`PlatformError::Refused`] on another thread, and [`PlatformError::Unavailable`] when this
    /// session has no screen, as one over SSH has not.
    pub fn new() -> Result<Self, PlatformError> {
        start_app()?;
        let display = display().ok_or(PlatformError::Unavailable { what: "a display" })?;
        Ok(Self {
            text: CoreText::new(display.scale),
            display,
            overlay: Window::new(Part::Overlay)?,
            strip: Window::new(Part::Strip)?,
        })
    }

    /// The engine that draws the texts.
    #[must_use]
    pub const fn text(&self) -> &dyn TextMeasure {
        &self.text
    }

    /// Where the frames go.
    #[must_use]
    pub fn screen(&self) -> Screen {
        self.display.screen()
    }

    /// Shows this frame. When a part of it cannot be drawn, both windows stay as they are.
    ///
    /// # Errors
    ///
    /// The part that could not be drawn, or the window that did not take its picture.
    pub fn draw(&mut self, frame: &Frame) -> Result<(), PlatformError> {
        let Self { text, display, overlay, strip } = self;
        let overlay_changes = overlay.change(&frame.overlay, display, text)?;
        let strip_changes = strip.change(&frame.strip, display, text)?;
        text.drawn();
        at_once(|| {
            overlay.show(&frame.overlay, overlay_changes, display)?;
            strip.show(&frame.strip, strip_changes, display)
        })
    }

    /// Takes both windows off the screen until the next frame.
    pub fn hide(&mut self) {
        at_once(|| {
            self.overlay.hide();
            self.strip.hide();
        });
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
}
