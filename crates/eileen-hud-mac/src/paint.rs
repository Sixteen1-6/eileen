//! A layer of a frame drawn into a picture of its window, pixel for pixel.

use std::ffi::CStr;

use eileen_platform::PlatformError;
use eileen_platform::hud::{Icon, Item, Rect, Text};

use crate::ffi::{Area, Canvas, symbol};
use crate::text::CoreText;

/// The most pixels a window has on a side: what the screen's processor takes as one picture.
const LARGEST: u32 = 16_384;

/// Draws the items in order for a window at `window`, or gives `None` when there are none. It refuses
/// them all when one cannot be drawn: a click may agree only to what shows. Only the system's own
/// refusal of a picture may be another at the next try.
pub(crate) fn paint(
    window: &Rect,
    items: &[Item],
    text: &CoreText,
) -> Result<Option<Canvas>, PlatformError> {
    if items.is_empty() {
        return Ok(None);
    }
    let Rect { w, h, .. } = *window;
    let fits = |side: u32| (1..=LARGEST).contains(&side);
    if !(fits(w) && fits(h)) {
        return Err(PlatformError::Unavailable { what: "a HUD window of this size" });
    }
    let no_memory = PlatformError::Os { call: "CGBitmapContextCreate", code: 0 };
    let canvas = Canvas::new(w, h).ok_or(no_memory)?;
    for item in items {
        let area = area(item.rect(), window);
        let (what, drawn) = match item {
            Item::Fill { radius, colour, .. } => {
                ("a shape", canvas.fill(area, f64::from(*radius), *colour))
            }
            Item::Stroke { radius, width, colour, .. } => {
                ("a shape", canvas.stroke(area, f64::from(*radius), f64::from(*width), *colour))
            }
            Item::Text(words) => ("a text", write(&canvas, words, area, text)),
            Item::Icon { icon, colour, .. } => {
                let draw = |canvas: &Canvas| symbol(canvas, name(*icon), area);
                ("a symbol", canvas.tinted(area, *colour, draw))
            }
            Item::Image { .. } => ("a picture on the HUD", None),
            // A place to click has nothing to show of its own, and the box of a thumbnail that
            // cannot be shown stays empty.
            Item::Hit { .. } | Item::Turn { .. } | Item::Thumbnail { .. } => continue,
        };
        drawn.ok_or(PlatformError::Unavailable { what })?;
    }
    Ok(Some(canvas))
}

/// Draws the lines of a text that show.
fn write(canvas: &Canvas, words: &Text, area: Area, text: &CoreText) -> Option<()> {
    let top = area.y + area.h;
    for placed in text.place(words)? {
        let at = (area.x + placed.x, top - placed.baseline);
        canvas.text(&placed.line, at, text.scale(), words.colour, area)?;
    }
    Some(())
}

/// Where a rectangle of the screen is in the picture of the window at `window`, whose origin is its
/// lower left corner and not its upper left one.
fn area(rect: &Rect, window: &Rect) -> Area {
    let (left, top) = (f64::from(rect.x) - f64::from(window.x), f64::from(rect.y));
    let h = f64::from(rect.h);
    let lower = f64::from(window.y) + f64::from(window.h) - top - h;
    Area { x: left, y: lower, w: f64::from(rect.w), h }
}

/// The system's symbol for an icon, each of them older than macOS 15.
const fn name(icon: Icon) -> &'static CStr {
    match icon {
        Icon::Mic => c"mic.fill",
        Icon::MicOff => c"mic.slash.fill",
        Icon::Hourglass => c"hourglass",
        Icon::Keyboard => c"keyboard",
        Icon::Learning => c"book.fill",
        Icon::Recording => c"record.circle",
        Icon::OffTheRecord => c"eye.slash.fill",
        Icon::Gauge => c"gauge.medium",
        Icon::Warming => c"flame.fill",
        Icon::Voice => c"waveform",
        Icon::Paused => c"pause.fill",
        Icon::Machine => c"cpu",
        Icon::Tick => c"checkmark",
    }
}

#[cfg(test)]
mod tests;
