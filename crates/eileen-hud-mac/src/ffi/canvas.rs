//! Core Graphics: the picture a window shows, and what is drawn into it.

use std::ffi::c_void;
use std::ptr;

use eileen_platform::hud::Rgba;

use super::cf::{Owned, Ref};
use super::text::Line;

/// `CGRect`, whose origin is its lower left corner, as the picture's is.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Area {
    /// Its left edge.
    pub(crate) x: f64,
    /// Its lower edge.
    pub(crate) y: f64,
    /// Its width, never negative.
    pub(crate) w: f64,
    /// Its height, never negative.
    pub(crate) h: f64,
}

/// `CGAffineTransform`.
#[repr(C)]
struct Transform([f64; 6]);

const AS_IT_IS: Transform = Transform([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

// CoreGraphics/CGBitmapContext.h, CGColorSpace.h, CGColor.h, CGPath.h and CGContext.h.
#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    static kCGColorSpaceSRGB: Ref;
    fn CGColorSpaceCreateWithName(name: Ref) -> Ref;
    fn CGColorCreateSRGB(red: f64, green: f64, blue: f64, alpha: f64) -> Ref;
    fn CGBitmapContextCreate(
        data: *mut c_void,
        width: usize,
        height: usize,
        bits_per_component: usize,
        bytes_per_row: usize,
        space: Ref,
        bitmap_info: u32,
    ) -> Ref;
    fn CGBitmapContextCreateImage(context: Ref) -> Ref;
    fn CGPathCreateWithRoundedRect(
        rect: Area,
        corner_width: f64,
        corner_height: f64,
        transform: *const Transform,
    ) -> Ref;
    fn CGContextSaveGState(context: Ref);
    fn CGContextRestoreGState(context: Ref);
    fn CGContextSetFillColorWithColor(context: Ref, colour: Ref);
    fn CGContextAddPath(context: Ref, path: Ref);
    fn CGContextEOFillPath(context: Ref);
    fn CGContextFillRect(context: Ref, rect: Area);
    fn CGContextClipToRect(context: Ref, rect: Area);
    fn CGContextTranslateCTM(context: Ref, x: f64, y: f64);
    fn CGContextScaleCTM(context: Ref, x: f64, y: f64);
    fn CGContextSetTextMatrix(context: Ref, matrix: Transform);
    fn CGContextSetTextPosition(context: Ref, x: f64, y: f64);
    fn CGContextSetShouldSmoothFonts(context: Ref, smooth: bool);
    fn CGContextSetBlendMode(context: Ref, mode: i32);
    fn CGContextBeginTransparencyLayerWithRect(context: Ref, rect: Area, info: Ref);
    fn CGContextEndTransparencyLayer(context: Ref);
}

// CoreText/CTLine.h, linked by `text`.
unsafe extern "C" {
    fn CTLineDraw(line: Ref, context: Ref);
}

/// Where a picture is drawn. It starts out clear, with 8 bits a channel in sRGB and the origin in
/// its lower left corner. What draws in it gives `None` when Core Graphics had no memory for it.
pub(crate) struct Canvas {
    context: Owned,
}

/// What was drawn, a `CGImage` that a window can show.
pub(crate) struct Picture(Owned);

impl Canvas {
    /// One of this many pixels, or `None` when there are none or no memory for them.
    pub(crate) fn new(width: u32, height: u32) -> Option<Self> {
        /// `kCGImageAlphaPremultipliedFirst | kCGBitmapByteOrder32Little`: the bytes are blue,
        /// green, red and alpha, which the screen takes as they are.
        const BGRA: u32 = 2 | 2 << 12;
        let (width, height) = (usize::try_from(width).ok()?, usize::try_from(height).ok()?);
        // SAFETY: a constant that the framework sets as it loads.
        let name = unsafe { kCGColorSpaceSRGB };
        // SAFETY: the name of a colour space.
        let space = Owned::new(unsafe { CGColorSpaceCreateWithName(name) })?;
        // SAFETY: with null for its memory the context makes and frees its own, whose rows it lays
        // out itself for a width of 0. It gives null for a size it cannot have.
        let context = unsafe {
            CGBitmapContextCreate(ptr::null_mut(), width, height, 8, 0, space.as_ptr(), BGRA)
        };
        let canvas = Self { context: Owned::new(context)? };
        // Smoothing thickens the letters, for a background it takes to be opaque.
        // SAFETY: a context.
        unsafe { CGContextSetShouldSmoothFonts(canvas.as_ptr(), false) };
        Some(canvas)
    }

    /// Fills a rectangle whose corners have this radius, or the largest that fits.
    pub(crate) fn fill(&self, area: Area, radius: f64, colour: Rgba) -> Option<()> {
        let colour = srgb(colour)?;
        self.add(area, radius)?;
        self.fill_paths(&colour);
        Some(())
    }

    /// Fills the edge of a rectangle, `width` pixels of it to the inside.
    pub(crate) fn stroke(&self, area: Area, radius: f64, width: f64, colour: Rgba) -> Option<()> {
        let colour = srgb(colour)?;
        let inner = Area {
            x: area.x + width,
            y: area.y + width,
            w: 2.0_f64.mul_add(-width, area.w).max(0.0),
            h: 2.0_f64.mul_add(-width, area.h).max(0.0),
        };
        self.add(area, radius)?;
        // What lies in both paths stays as it is.
        self.add(inner, (radius - width).max(0.0))?;
        self.fill_paths(&colour);
        Some(())
    }

    /// Draws a line of text from `x` on at the height `baseline`, `scale` pixels for each of its
    /// points, but nothing outside `within`.
    pub(crate) fn text(
        &self,
        line: &Line,
        (x, baseline): (f64, f64),
        scale: f64,
        colour: Rgba,
        within: Area,
    ) -> Option<()> {
        let Some(line) = line.as_ptr() else { return Some(()) };
        let colour = srgb(colour)?;
        let _state = self.state();
        let context = self.as_ptr();
        // SAFETY: a context, as in every call below.
        unsafe { CGContextClipToRect(context, within) };
        // SAFETY: as above.
        unsafe { CGContextTranslateCTM(context, x, baseline) };
        // SAFETY: as above.
        unsafe { CGContextScaleCTM(context, scale, scale) };
        // SAFETY: as above. The matrix and the position are what the last line left.
        unsafe { CGContextSetTextMatrix(context, AS_IT_IS) };
        // SAFETY: as above.
        unsafe { CGContextSetTextPosition(context, 0.0, 0.0) };
        // SAFETY: a context and a colour, which it keeps.
        unsafe { CGContextSetFillColorWithColor(context, colour.as_ptr()) };
        // SAFETY: a line and a context.
        unsafe { CTLineDraw(line, context) };
        Some(())
    }

    /// Gives what `draw` draws within `area` this one colour, as strongly as it was drawn.
    pub(crate) fn tinted(
        &self,
        area: Area,
        colour: Rgba,
        draw: impl FnOnce(&Self) -> Option<()>,
    ) -> Option<()> {
        /// `kCGBlendModeSourceIn`: the colour, where something is already.
        const SOURCE_IN: i32 = 18;
        let colour = srgb(colour)?;
        let _state = self.state();
        let context = self.as_ptr();
        // SAFETY: a context; null is no more to say. It is ended below.
        unsafe { CGContextBeginTransparencyLayerWithRect(context, area, ptr::null()) };
        let drawn = draw(self);
        // SAFETY: a context.
        unsafe { CGContextSetBlendMode(context, SOURCE_IN) };
        // SAFETY: a context and a colour, which it keeps.
        unsafe { CGContextSetFillColorWithColor(context, colour.as_ptr()) };
        // SAFETY: a context.
        unsafe { CGContextFillRect(context, area) };
        // SAFETY: the layer begun above.
        unsafe { CGContextEndTransparencyLayer(context) };
        drawn
    }

    /// What is drawn by now, or `None` when Core Graphics had no memory for it.
    pub(crate) fn picture(&self) -> Option<Picture> {
        // SAFETY: a context that draws into memory.
        Owned::new(unsafe { CGBitmapContextCreateImage(self.as_ptr()) }).map(Picture)
    }

    pub(super) const fn as_ptr(&self) -> Ref {
        self.context.as_ptr()
    }

    /// The picture row by row from the top, each pixel as red, green, blue and alpha, the first
    /// three as strong as the last says.
    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn rows(&self) -> Vec<Vec<[u8; 4]>> {
        // CoreGraphics/CGBitmapContext.h.
        unsafe extern "C" {
            fn CGBitmapContextGetData(context: Ref) -> *const u8;
            fn CGBitmapContextGetWidth(context: Ref) -> usize;
            fn CGBitmapContextGetHeight(context: Ref) -> usize;
            fn CGBitmapContextGetBytesPerRow(context: Ref) -> usize;
        }
        let context = self.as_ptr();
        // SAFETY: a bitmap context, as in the three calls below.
        let width = unsafe { CGBitmapContextGetWidth(context) };
        // SAFETY: as above.
        let height = unsafe { CGBitmapContextGetHeight(context) };
        // SAFETY: as above.
        let stride = unsafe { CGBitmapContextGetBytesPerRow(context) };
        // SAFETY: as above.
        let data = unsafe { CGBitmapContextGetData(context) };
        // SAFETY: the context's own memory, `height` rows of `stride` bytes, which nothing draws
        // into while it is borrowed here.
        let bytes = unsafe { std::slice::from_raw_parts(data, stride * height) };
        let pixel = |[blue, green, red, alpha]: &[u8; 4]| [*red, *green, *blue, *alpha];
        let row = |bytes: &[u8]| bytes.as_chunks().0.iter().take(width).map(pixel).collect();
        bytes.chunks_exact(stride).map(row).collect()
    }

    /// Adds a rectangle with round corners to the paths of the next fill, unless there is nothing in
    /// it.
    fn add(&self, area: Area, radius: f64) -> Option<()> {
        if area.w > 0.0 && area.h > 0.0 {
            let path = rounded(area, radius)?;
            // SAFETY: a context and a path, which it copies.
            unsafe { CGContextAddPath(self.as_ptr(), path.as_ptr()) };
        }
        Some(())
    }

    /// Fills what lies in an odd number of the paths added since the last fill.
    fn fill_paths(&self, colour: &Owned) {
        // SAFETY: a context and a colour, which it keeps.
        unsafe { CGContextSetFillColorWithColor(self.as_ptr(), colour.as_ptr()) };
        // SAFETY: a context, whose paths this takes away.
        unsafe { CGContextEOFillPath(self.as_ptr()) };
    }

    /// Keeps how the context draws until what this gives goes.
    fn state(&self) -> State<'_> {
        // SAFETY: a context; `State` restores it once.
        unsafe { CGContextSaveGState(self.as_ptr()) };
        State(self)
    }
}

/// How a context drew, which it takes up again when this goes.
struct State<'a>(&'a Canvas);

impl Drop for State<'_> {
    fn drop(&mut self) {
        // SAFETY: the state that `Canvas::state` saved, after every one saved later went.
        unsafe { CGContextRestoreGState(self.0.as_ptr()) };
    }
}

impl Picture {
    pub(super) const fn as_ptr(&self) -> Ref {
        self.0.as_ptr()
    }
}

/// The path of a rectangle that has something in it, with round corners.
fn rounded(area: Area, radius: f64) -> Option<Owned> {
    // The function ends the process for a radius that does not fit.
    let radius = radius.min(area.w / 2.0).min(area.h / 2.0).max(0.0);
    // SAFETY: a rectangle with something in it and corners that fit; null is no transform.
    Owned::new(unsafe { CGPathCreateWithRoundedRect(area, radius, radius, ptr::null()) })
}

fn srgb(Rgba(channels): Rgba) -> Option<Owned> {
    let [red, green, blue, alpha] = channels.map(|channel| f64::from(channel) / 255.0);
    // SAFETY: four numbers from 0 to 1.
    Owned::new(unsafe { CGColorCreateSRGB(red, green, blue, alpha) })
}
