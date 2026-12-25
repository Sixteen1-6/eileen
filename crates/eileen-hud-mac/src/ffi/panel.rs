//! One of the HUD's two windows, an `NSPanel` that shows a picture.

use std::cell::Cell;
use std::ffi::{CStr, c_char, c_void};
use std::ptr::null_mut;

use super::canvas::{Area, Canvas};
use super::cf::{Owned, Ref};
use super::objc::{Held, Object, Pool, class, messages, method};

messages! {
    DOES: fn();
    GIVES: fn() -> Object;
    GIVES_INTEGER: fn() -> isize;
    TAKES: fn(Object);
    TAKES_BOOL: fn(u8);
    TAKES_INTEGER: fn(isize);
    TAKES_NUMBER: fn(f64);
    TAKES_AREA: fn(Area, u8);
    MAKES_A_WINDOW: fn(Area, usize, usize, u8) -> Object;
}

// QuartzCore/CALayer.h.
#[link(name = "QuartzCore", kind = "framework")]
unsafe extern "C" {
    static kCAGravityTopLeft: Object;
}

// dlfcn.h, in libSystem, which every process links.
unsafe extern "C" {
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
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
    /// What keeps it out of captures, for the size it has now.
    exclusion: Option<Exclusion>,
    size: Cell<(f64, f64)>,
}

/// Keeps a window out of what other programs capture of the screen: since macOS 15 a program that
/// uses `ScreenCaptureKit` gets a window whose sharing is off all the same. No header lists these
/// functions, which Chromium calls too, so a macOS may come without them.
struct Exclusion {
    /// This process's connection to the window server.
    connection: u32,
    region: unsafe extern "C" fn(Area) -> Ref,
    exclude: unsafe extern "C" fn(u32, isize, Ref) -> i32,
}

impl Panel {
    /// A window that shows nothing yet, or `None` when there can be none. Only on the first thread
    /// of a process that is an app (`App::start`).
    pub(crate) fn new(part: Part) -> Option<Self> {
        /// `NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel`.
        const STYLE: usize = 1 << 7;
        /// `NSBackingStoreBuffered`.
        const BUFFERED: usize = 2;
        const NOTHING: Area = Area { x: 0.0, y: 0.0, w: 1.0, h: 1.0 };
        let _pool = Pool::new();
        // SAFETY: every class has `alloc`; what it gives goes to an `init` at once, which takes
        // over its reference.
        let new = unsafe { GIVES(class(c"NSPanel")?, method(c"alloc")) };
        let init = method(c"initWithContentRect:styleMask:backing:defer:");
        // SAFETY: a new panel, with a style and a store of the header's, made at once.
        let window = Held::new(unsafe { MAKES_A_WINDOW(new, init, NOTHING, STYLE, BUFFERED, 0) })?;
        let panel = window.as_ptr();
        for (set, value) in part.looks() {
            // SAFETY: an `NSPanel`, each of whose setters here takes a `BOOL`.
            unsafe { TAKES_BOOL(panel, method(set), value) };
        }
        let trial = std::env::var("EILEEN_HUD_TRIAL").unwrap_or_default();
        for (set, value) in part.places() {
            let shared = trial == "shared" || trial == "stays";
            let value = if shared && set == c"setSharingType:" { 1 } else { value };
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
        let exclusion = if trial.is_empty() { Exclusion::find() } else { None };
        Some(Self { window, layer, number, exclusion, size: Cell::default() })
    }

    /// The number that an event names the window by.
    pub(crate) const fn number(&self) -> isize {
        self.number
    }

    /// Shows the picture at `area` of the display, `scale` pixels of it for each point, this much
    /// of it from 0 to 1 as strong as it is drawn. `None` when the picture could not be taken.
    pub(crate) fn show(
        &self,
        area: Area,
        picture: &Canvas,
        scale: f64,
        strength: f64,
    ) -> Option<()> {
        let image = picture.image()?;
        let (window, layer) = (self.window.as_ptr(), self.layer.as_ptr());
        // SAFETY: a `CALayer`, whose contents may be a `CGImage`, which it keeps.
        unsafe { TAKES(layer, method(c"setContents:"), image.as_ptr().cast_mut()) };
        // SAFETY: a `CALayer`, whose property is a number.
        unsafe { TAKES_NUMBER(layer, method(c"setContentsScale:"), scale) };
        // SAFETY: an `NSPanel`, whose property is a number.
        unsafe { TAKES_NUMBER(window, method(c"setAlphaValue:"), strength) };
        // SAFETY: an `NSPanel`, which takes a frame and a `BOOL`: nothing is left to draw.
        unsafe { TAKES_AREA(window, method(c"setFrame:display:"), area, 0) };
        if let Some(exclusion) = &self.exclusion
            && self.size.replace((area.w, area.h)) != (area.w, area.h)
        {
            exclusion.apply(self.number, (area.w, area.h));
        }
        // SAFETY: an `NSPanel`, which this shows without bringing the app to the front.
        unsafe { DOES(window, method(c"orderFrontRegardless")) };
        Some(())
    }

    /// Takes the window off the screen.
    pub(crate) fn hide(&self) {
        // SAFETY: an `NSPanel`; nil is no sender.
        unsafe { TAKES(self.window.as_ptr(), method(c"orderOut:"), null_mut()) };
    }
}

impl Exclusion {
    /// `None` on a macOS without it.
    fn find() -> Option<Self> {
        type Connection = unsafe extern "C" fn() -> u32;
        type Region = unsafe extern "C" fn(Area) -> Ref;
        type Exclude = unsafe extern "C" fn(u32, isize, Ref) -> i32;
        let [connection, region, exclude] =
            [c"CGSMainConnectionID", c"CGRegionCreateWithRect", c"CGSSetWindowCaptureExcludeShape"]
                .map(function);
        // SAFETY: null, or the function of this name, whose type is the one Chromium declares, as
        // for the two below.
        let connection =
            unsafe { std::mem::transmute::<*mut c_void, Option<Connection>>(connection) }?;
        // SAFETY: as above.
        let region = unsafe { std::mem::transmute::<*mut c_void, Option<Region>>(region) }?;
        // SAFETY: as above.
        let exclude = unsafe { std::mem::transmute::<*mut c_void, Option<Exclude>>(exclude) }?;
        // SAFETY: it takes nothing.
        Some(Self { connection: unsafe { connection() }, region, exclude })
    }

    /// Leaves out all of this process's window of this number and size, until it has another size.
    fn apply(&self, window: isize, (w, h): (f64, f64)) {
        // SAFETY: a rectangle, for which it gives a region.
        let Some(whole) = Owned::new(unsafe { (self.region)(Area { x: 0.0, y: 0.0, w, h }) })
        else {
            return;
        };
        // SAFETY: this process's connection, a window of its own and a region, which it copies.
        let error = unsafe { (self.exclude)(self.connection, window, whole.as_ptr()) };
        said(error);
    }
}

impl Drop for Panel {
    fn drop(&mut self) {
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
            (c"setReleasedWhenClosed:", 0),
            (c"setBecomesKeyOnlyIfNeeded:", 1),
        ];
        // Even a no here would have the strip take the clicks on what it leaves clear.
        let through = (self == Self::Overlay).then_some((c"setIgnoresMouseEvents:", 1));
        both.into_iter().chain(through)
    }

    /// The setters that take a number, with what they are set to.
    const fn places(self) -> [(&'static CStr, isize); 4] {
        /// `NSStatusWindowLevel`: above every app's windows, the Dock and the menu bar, and under
        /// open menus.
        const LEVEL: isize = 25;
        /// `NSWindowCollectionBehaviorCanJoinAllSpaces`, `...Stationary`, `...IgnoresCycle` and
        /// `...FullScreenAuxiliary`.
        const EVERYWHERE: isize = 1 | 1 << 4 | 1 << 6 | 1 << 8;
        /// `NSWindowAnimationBehaviorNone`.
        const AT_ONCE: isize = 2;
        /// `NSWindowSharingNone`.
        const NOT_SHARED: isize = 0;
        let level = match self {
            Self::Overlay => LEVEL,
            Self::Strip => LEVEL + 1,
        };
        [
            (c"setLevel:", level),
            (c"setCollectionBehavior:", EVERYWHERE),
            (c"setAnimationBehavior:", AT_ONCE),
            (c"setSharingType:", NOT_SHARED),
        ]
    }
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

/// Has what `work` does to the windows show at once, without an animation, and on its way to the
/// screen when this returns.
pub(crate) fn at_once<T>(work: impl FnOnce() -> T) -> T {
    let _pool = Pool::new();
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

/// The function of this name in what the process has loaded, or null.
pub(super) fn function(name: &CStr) -> *mut c_void {
    /// `RTLD_DEFAULT`, -2.
    const EVERY_LIBRARY: *mut c_void = std::ptr::without_provenance_mut(usize::MAX - 1);
    // SAFETY: the handle for every library, and a C string.
    unsafe { dlsym(EVERY_LIBRARY, name.as_ptr()) }
}

#[expect(clippy::print_stderr, reason = "a trial")]
fn said(error: i32) {
    eprintln!("exclusion: {error}");
}
