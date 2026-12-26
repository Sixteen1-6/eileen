//! `AppKit`'s images of the system's own symbols.

use std::ffi::{CStr, c_char};
use std::ptr::null_mut;

use super::canvas::{Area, Canvas};
use super::cf::Ref;
use super::objc::{Object, Pool, class, messages, method};

/// `NSSize`.
#[repr(C)]
#[derive(Clone, Copy)]
struct Size {
    w: f64,
    h: f64,
}

messages! {
    DOES: fn();
    TAKES: fn(Object);
    TAKES_AREA: fn(Area);
    GIVES_SIZE: fn() -> Size;
    FROM_TEXT: fn(*const c_char) -> Object;
    FROM_ONE: fn(Object) -> Object;
    FROM_TWO: fn(Object, Object) -> Object;
    FROM_NUMBERS: fn(f64, f64) -> Object;
    FROM_CONTEXT: fn(Ref, u8) -> Object;
}

/// Draws the system's symbol of this name in black into the middle of `area`, as large as the
/// others of its family are at this height. `None` when the system has no such symbol.
pub(crate) fn symbol(canvas: &Canvas, name: &CStr, area: Area) -> Option<()> {
    /// The font size, for each pixel of height, beside which the tallest symbols just fit.
    const POINTS: f64 = 0.8;
    /// `NSFontWeightMedium`.
    const WEIGHT: f64 = 0.23;
    let _pool = Pool::new();
    let (texts, images) = (class(c"NSString")?, class(c"NSImage")?);
    let (looks, graphics) = (class(c"NSImageSymbolConfiguration")?, class(c"NSGraphicsContext")?);
    // SAFETY: `NSString` has this method, which copies a C string. What it gives is in the pool,
    // like every object below.
    let name = unsafe { FROM_TEXT(texts, method(c"stringWithUTF8String:"), name.as_ptr()) };
    let find = method(c"imageWithSystemSymbolName:accessibilityDescription:");
    // SAFETY: `NSImage` has this method, which takes a name, and nil for no description.
    let image = unsafe { FROM_TWO(images, find, name, null_mut()) };
    let configure = method(c"configurationWithPointSize:weight:");
    // SAFETY: the class has this method, which takes a size and a weight.
    let look = unsafe { FROM_NUMBERS(looks, configure, area.h * POINTS, WEIGHT) };
    // SAFETY: an `NSImage`, or nil, which answers nil.
    let image = unsafe { FROM_ONE(image, method(c"imageWithSymbolConfiguration:"), look) };
    if image.is_null() {
        return None;
    }
    // SAFETY: an `NSImage`.
    let size = unsafe { GIVES_SIZE(image, method(c"size")) };
    let fits = (area.w / size.w).min(area.h / size.h).min(1.0);
    let (w, h) = (size.w * fits, size.h * fits);
    let middle = Area { x: area.x + (area.w - w) / 2.0, y: area.y + (area.h - h) / 2.0, w, h };
    // SAFETY: the class has this method. What it saves is restored below.
    unsafe { DOES(graphics, method(c"saveGraphicsState")) };
    let make = method(c"graphicsContextWithCGContext:flipped:");
    // SAFETY: the class has this method, which takes a context and a `BOOL`, and keeps the context.
    let context = unsafe { FROM_CONTEXT(graphics, make, canvas.as_ptr(), 0) };
    // SAFETY: the class has this method, which takes one of its objects, for this thread.
    unsafe { TAKES(graphics, method(c"setCurrentContext:"), context) };
    // SAFETY: an `NSImage`, which this draws into the current context.
    unsafe { TAKES_AREA(image, method(c"drawInRect:"), middle) };
    // SAFETY: as for `saveGraphicsState`.
    unsafe { DOES(graphics, method(c"restoreGraphicsState")) };
    Some(())
}
