//! A layer of a frame drawn into a picture of its window, pixel for pixel.

use std::ffi::CStr;

use eileen_platform::PlatformError;
use eileen_platform::hud::{Icon, Item, Rect};

use crate::ffi::{Area, Canvas, symbol};
use crate::text::CoreText;

/// The most pixels a window has on a side: what the screen's processor takes as one picture.
const LARGEST: u32 = 16_384;

/// Draws the items in order into the picture of a window at `window`, or nothing when one of them
/// cannot be drawn: a click may only agree to what shows.
pub(crate) fn paint(
    window: &Rect,
    items: &[Item],
    text: &CoreText,
) -> Result<Canvas, PlatformError> {
    let Rect { w, h, .. } = *window;
    let canvas = (w <= LARGEST && h <= LARGEST).then(|| Canvas::new(w, h)).flatten();
    let canvas = canvas.ok_or_else(|| PlatformError::Invalid {
        what: "a HUD window's size",
        detail: format!("{w} by {h} pixels"),
    })?;
    for item in items {
        let area = area(item.rect(), window);
        match item {
            Item::Fill { radius, colour, .. } => canvas.fill(area, f64::from(*radius), *colour),
            Item::Stroke { radius, width, colour, .. } => {
                canvas.stroke(area, f64::from(*radius), f64::from(*width), *colour);
            }
            Item::Text(words) => {
                let lines = text.place(words);
                let lines = lines.ok_or(PlatformError::Unavailable { what: "a text" })?;
                let top = area.y + area.h;
                for placed in lines {
                    let at = (area.x + placed.x, top - placed.baseline);
                    canvas.text(&placed.line, at, text.scale(), words.colour, area);
                }
            }
            Item::Icon { icon, colour, .. } => {
                let mut drawn = None;
                canvas.tinted(area, *colour, |canvas| drawn = symbol(canvas, name(*icon), area));
                drawn.ok_or(PlatformError::Unavailable { what: "a symbol" })?;
            }
            Item::Image { .. } => {
                return Err(PlatformError::Unavailable { what: "a picture on the HUD" });
            }
            Item::Thumbnail { .. } => {
                return Err(PlatformError::Unavailable { what: "a live thumbnail" });
            }
            // A place to click has nothing to show of its own.
            Item::Hit { .. } => {}
        }
    }
    Ok(canvas)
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
