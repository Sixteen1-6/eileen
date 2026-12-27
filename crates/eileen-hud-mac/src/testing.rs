//! The text engine and the painting without a window, for the tests of the crate that makes the
//! frames.

use std::fmt;

use eileen_platform::PlatformError;
use eileen_platform::hud::{Layer, TextMeasure};

use crate::paint::paint;
use crate::text::CoreText;

/// What draws the HUD's windows, on pictures.
pub struct Painter(CoreText);

impl fmt::Debug for Painter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Painter").field(&self.0).finish()
    }
}

impl Painter {
    /// For a screen with this many pixels for each of its points.
    #[must_use]
    pub fn new(scale: f64) -> Self {
        Self(CoreText::new(scale))
    }

    /// The engine that lays out the texts.
    #[must_use]
    pub const fn text(&self) -> &dyn TextMeasure {
        &self.0
    }

    /// The picture of a layer, row by row from the top, each pixel as red, green, blue and alpha,
    /// the first three as strong as the last says. There are no rows for a layer with nothing in it.
    /// The layer's own opacity is the window's to give.
    ///
    /// # Errors
    ///
    /// As `HudSurface::draw`.
    pub fn paint(&self, layer: &Layer) -> Result<Vec<Vec<[u8; 4]>>, PlatformError> {
        let picture = paint(&layer.bounds, &layer.items, &self.0)?;
        Ok(picture.map(|picture| picture.rows()).unwrap_or_default())
    }
}
