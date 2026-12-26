//! One of the HUD's two windows, an `NSPanel` that shows a picture.

use std::ffi::CStr;
use std::ptr::null_mut;

use super::canvas::{Area, Picture};
use super::objc::{Held, Object, Pool, class, messages, method};

messages! {
    DOES: fn();
    GIVES: fn() -> Object;
    GIVES_INTEGER: fn() -> isize;
    GIVES_AREA: fn() -> Area;
    TAKES: fn(Object);
    TAKES_BOOL: fn(u8);
    TAKES_INTEGER: fn(isize);
    TAKES_NUMBER: fn(f64);
    TAKES_AREA: fn(Area, u8);
    MAKES_A_WINDOW: fn(Area, usize, usize, u8) -> Object;
}

// CoreGraphics/CGDirectDisplay.h, linked by `canvas`.
unsafe extern "C" {
    fn CGShieldingWindowLevel() -> i32;
}

// QuartzCore/CALayer.h.
#[link(name = "QuartzCore", kind = "framework")]
unsafe extern "C" {
    static kCAGravityTopLeft: Object;
}

/// Which of the two windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Part {
    /// The one that lets every click through.
    Overlay,
    /// The one that takes clicks, above the other.
    Strip,
}

/// A window with neither frame, background nor shadow, above those of every app, on every space.
/// It never takes the keyboard or brings Eileen to the front.
pub(crate) struct Panel {
    window: Held,
    layer: Held,
    number: isize,
    part: Part,
    /// Whether it stands above whatever any app shows.
    risen: bool,
    /// Where it was put, unless it is hidden.
    put: Option<Area>,
}

impl Panel {
    /// A window that shows nothing yet, or `None` when there can be none. Only on the first thread
    /// of a process that is an app (`App::start`).
    pub(crate) fn new(part: Part) -> Option<Self> {
        /// `NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel`.
        const STYLE: usize = 1 << 7;
        let window = without_frame(c"NSPanel", STYLE)?;
        let panel = window.as_ptr();
        for (set, value) in part.looks() {
            // SAFETY: an `NSPanel`, each of whose setters here takes a `BOOL`.
            unsafe { TAKES_BOOL(panel, method(set), value) };
        }
        for (set, value) in part.places() {
            // SAFETY: an `NSPanel`, each of whose setters here takes a number of the header's.
            unsafe { TAKES_INTEGER(panel, method(set), value) };
        }
        // SAFETY: `NSColor` has this method.
        let clear = unsafe { GIVES(class(c"NSColor")?, method(c"clearColor")) };
        // SAFETY: an `NSPanel`, whose background is a colour.
        unsafe { TAKES(panel, method(c"setBackgroundColor:"), clear) };
        let layer = hosted(panel)?;
        // SAFETY: an `NSPanel` that was not deferred, so it has a number.
        let number = unsafe { GIVES_INTEGER(panel, method(c"windowNumber")) };
        Some(Self { window, layer, number, part, risen: false, put: None })
    }

    /// The number that an event names the window by.
    pub(crate) const fn number(&self) -> isize {
        self.number
    }

    /// Shows the picture at `area` of the display, `scale` pixels of it for each point, and as
    /// strong as this much of it, from 0 to 1.
    pub(crate) fn show(&mut self, area: Area, picture: &Picture, scale: f64, strength: f64) {
        let (window, layer) = (self.window.as_ptr(), self.layer.as_ptr());
        // SAFETY: a `CALayer`, whose contents may be a `CGImage`, which it keeps.
        unsafe { TAKES(layer, method(c"setContents:"), picture.as_ptr().cast_mut()) };
        // SAFETY: a `CALayer`, whose property is a number.
        unsafe { TAKES_NUMBER(layer, method(c"setContentsScale:"), scale) };
        // SAFETY: an `NSPanel`, whose property is a number.
        unsafe { TAKES_NUMBER(window, method(c"setAlphaValue:"), strength) };
        // SAFETY: an `NSPanel`, which takes a frame and a `BOOL`: nothing is left to draw.
        unsafe { TAKES_AREA(window, method(c"setFrame:display:"), area, 0) };
        // SAFETY: an `NSPanel`, which this shows without bringing the app to the front.
        unsafe { DOES(window, method(c"orderFrontRegardless")) };
        // The system may give it another place than `area`, which is no move of something else's.
        self.put = Some(self.area());
    }

    /// Has the window stand above whatever any app shows, or in its place above the windows of apps
    /// again. An app that has the display for itself may put its own window above every level that is
    /// for something else.
    pub(crate) fn rise(&mut self, above_all: bool) {
        if above_all == self.risen {
            return;
        }
        // SAFETY: a function that takes nothing and only gives a number.
        let shield = unsafe { CGShieldingWindowLevel() };
        let own = self.part.level();
        let above = isize::try_from(shield.saturating_add(1)).unwrap_or(own);
        let level = if above_all { above } else { own };
        // SAFETY: an `NSPanel`, whose setter takes a number of the header's.
        unsafe { TAKES_INTEGER(self.window.as_ptr(), method(c"setLevel:"), level) };
        self.risen = above_all;
    }

    /// Whether something else has moved it since it was shown. Nobody can drag it, but a program that
    /// the user lets control the computer can move the windows of every app.
    pub(crate) fn has_moved(&self) -> bool {
        self.put.is_some_and(|put| put != self.area())
    }

    /// Where it is.
    fn area(&self) -> Area {
        // SAFETY: an `NSPanel`, whose property is a rectangle.
        unsafe { GIVES_AREA(self.window.as_ptr(), method(c"frame")) }
    }

    /// Lets screenshots and screen shares show the window.
    #[cfg(feature = "testing")]
    pub(crate) fn share(&self) {
        /// `NSWindowSharingReadOnly`.
        const SHARED: isize = 1;
        // SAFETY: an `NSPanel`, whose setter takes a number of the header's.
        unsafe { TAKES_INTEGER(self.window.as_ptr(), method(c"setSharingType:"), SHARED) };
    }

    /// Takes the window off the screen.
    pub(crate) fn hide(&mut self) {
        // SAFETY: an `NSPanel`; nil is no sender.
        unsafe { TAKES(self.window.as_ptr(), method(c"orderOut:"), null_mut()) };
        self.put = None;
    }
}

impl Drop for Panel {
    fn drop(&mut self) {
        let _pool = Pool::new();
        // SAFETY: an `NSPanel`, which this takes off the screen and does not free.
        unsafe { DOES(self.window.as_ptr(), method(c"close")) };
    }
}

impl Part {
    /// The setters that take a `BOOL`, with what they are set to.
    fn looks(self) -> impl Iterator<Item = (&'static CStr, u8)> {
        let both = [
            (c"setOpaque:", 0),
            (c"setHasShadow:", 0),
            (c"setMovable:", 0),
            (c"setCanHide:", 0),
            (c"setHidesOnDeactivate:", 0),
            (c"setBecomesKeyOnlyIfNeeded:", 1),
        ];
        // Even a no here would have the strip take the clicks on what it leaves clear.
        let through = (self == Self::Overlay).then_some((c"setIgnoresMouseEvents:", 1));
        both.into_iter().chain(through)
    }

    /// Where the window stands among those of other apps.
    const fn level(self) -> isize {
        /// `NSStatusWindowLevel`: above every app's windows, the Dock and the menu bar, and under
        /// open menus.
        const LEVEL: isize = 25;
        match self {
            Self::Overlay => LEVEL,
            Self::Strip => LEVEL + 1,
        }
    }

    /// The setters that take a number, with what they are set to.
    const fn places(self) -> [(&'static CStr, isize); 4] {
        /// `NSWindowCollectionBehaviorCanJoinAllSpaces`, `...Stationary`, `...IgnoresCycle` and
        /// `...FullScreenAuxiliary`.
        const EVERYWHERE: isize = 1 | 1 << 4 | 1 << 6 | 1 << 8;
        /// `NSWindowAnimationBehaviorNone`.
        const AT_ONCE: isize = 2;
        /// `NSWindowSharingNone`.
        const NOT_SHARED: isize = 0;
        [
            (c"setLevel:", self.level()),
            (c"setCollectionBehavior:", EVERYWHERE),
            (c"setAnimationBehavior:", AT_ONCE),
            (c"setSharingType:", NOT_SHARED),
        ]
    }
}

/// A new window of this class and of a style that has neither frame nor title, which does not show
/// yet, or `None` when there can be none.
pub(super) fn without_frame(kind: &CStr, style: usize) -> Option<Held> {
    /// `NSBackingStoreBuffered`.
    const BUFFERED: usize = 2;
    const NOTHING: Area = Area { x: 0.0, y: 0.0, w: 1.0, h: 1.0 };
    // SAFETY: every class has `alloc`; what it gives goes to an `init` at once, which takes over
    // its reference.
    let new = unsafe { GIVES(class(kind)?, method(c"alloc")) };
    let init = method(c"initWithContentRect:styleMask:backing:defer:");
    // SAFETY: a new window, with a store of the header's, made at once.
    let window = Held::new(unsafe { MAKES_A_WINDOW(new, init, NOTHING, style, BUFFERED, 0) })?;
    // SAFETY: an `NSWindow`, whose one reference is the one that this holds.
    unsafe { TAKES_BOOL(window.as_ptr(), method(c"setReleasedWhenClosed:"), 0) };
    Some(window)
}

/// Gives the window's view a layer whose contents are the HUD's to set, and the view never draws.
fn hosted(panel: Object) -> Option<Held> {
    // SAFETY: `CALayer` has this method.
    let layer = unsafe { GIVES(class(c"CALayer")?, method(c"layer")) };
    // SAFETY: a layer in the caller's pool, or nil.
    let layer = unsafe { Held::keep(layer) }?;
    // SAFETY: a constant that the framework sets as it loads.
    let gravity = unsafe { kCAGravityTopLeft };
    // SAFETY: a `CALayer`, whose property is one of these names.
    unsafe { TAKES(layer.as_ptr(), method(c"setContentsGravity:"), gravity) };
    // SAFETY: an `NSPanel`, which has a view.
    let view = unsafe { GIVES(panel, method(c"contentView")) };
    // SAFETY: an `NSView`, which keeps the layer. It is the HUD's own since it is set first.
    unsafe { TAKES(view, method(c"setLayer:"), layer.as_ptr()) };
    // SAFETY: an `NSView`, whose property is a `BOOL`.
    unsafe { TAKES_BOOL(view, method(c"setWantsLayer:"), 1) };
    Some(layer)
}

/// Has what `work` does to the windows' layers show in one step, without an animation, and on its
/// way to the screen when this returns. Apple promises that of layers alone, and not of a window's
/// place, strength and order.
pub(crate) fn at_once<T>(work: impl FnOnce() -> T) -> T {
    let Some(transaction) = class(c"CATransaction") else { return work() };
    // SAFETY: `CATransaction` has this method. It is committed below.
    unsafe { DOES(transaction, method(c"begin")) };
    // SAFETY: `CATransaction` has this method, which takes a `BOOL`.
    unsafe { TAKES_BOOL(transaction, method(c"setDisableActions:"), 1) };
    let done = work();
    // SAFETY: the transaction begun above.
    unsafe { DOES(transaction, method(c"commit")) };
    // SAFETY: `CATransaction` has this method, which does not wait for the run loop.
    unsafe { DOES(transaction, method(c"flush")) };
    done
}
