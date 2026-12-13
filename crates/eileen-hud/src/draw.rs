//! The draw list: the layout's output, already placed and coloured, so the renderer makes no
//! layout decision of its own (decision D36: layout is platform-neutral).
//!
//! The renderer's interface today, `eileen_platform::HudSurface::draw`, takes WP0's provisional
//! `eileen_platform::DrawList`, which has no layers, strokes, icons, text boxes, thumbnails or
//! hit areas.
//! The HUD process hands this list to the surface once an amendment gives that type this shape
//! (docs/wp/WP8-hud.md, Surprises); until then the layout is pinned here by its snapshots.
//!
//! Coordinates are physical pixels of the virtual screen, as [`Rect`] is everywhere in the
//! contracts, with the monitor's DPI and the HUD's scale already applied. A [`Frame`] holds two
//! layers, one per window: the click-through overlay and the strip, the only window that takes
//! clicks. Text is placed in a box with a line limit and the renderer fits it there, trimming
//! with an ellipsis, so the layout needs no font. Each layer's items draw in order, later on top.

use std::fmt;

pub use eileen_contracts::desktop::Rect;
use eileen_contracts::hud::HudInput;
use eileen_contracts::record::BlobRef;

/// One frame of the HUD: both windows' contents.
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    /// The click-through overlay window.
    pub overlay: Layer,
    /// The strip window: the mic button, every other control a click can reach, and the live
    /// thumbnail.
    pub strip: Layer,
}

/// One window's contents.
#[derive(Debug, Clone, PartialEq)]
pub struct Layer {
    /// Where the window sits.
    pub bounds: Rect,
    /// The window's opacity, percent.
    pub opacity_pct: u8,
    /// What to draw, in order.
    pub items: Vec<Item>,
}

/// One thing to draw, or one place to click.
#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    /// A filled rectangle with rounded corners.
    Fill {
        /// Where.
        rect: Rect,
        /// The corner radius in pixels.
        radius: u32,
        /// The colour.
        colour: Rgba,
    },
    /// A rectangle's outline, drawn inside it.
    Stroke {
        /// Where.
        rect: Rect,
        /// The corner radius in pixels.
        radius: u32,
        /// The line width in pixels.
        width: u32,
        /// The colour.
        colour: Rgba,
    },
    /// Text fitted into a box.
    Text(Text),
    /// An icon filling a square box.
    Icon {
        /// Where.
        rect: Rect,
        /// Which icon.
        icon: Icon,
        /// The colour.
        colour: Rgba,
    },
    /// An image from Eileen's blob store, which the renderer fits inside the box with its
    /// aspect kept. Only panels on the strip hold these.
    Image {
        /// Where.
        rect: Rect,
        /// The image.
        blob: BlobRef,
    },
    /// The live thumbnail of a window a job works in, which the renderer fills from DWM. Only
    /// the strip holds one.
    Thumbnail {
        /// Where.
        rect: Rect,
        /// The window.
        hwnd: i64,
    },
    /// A place on the strip that sends an input when clicked. Only the strip holds these, and
    /// the strip sends the input with the click's `physical` flag.
    Hit {
        /// Where.
        rect: Rect,
        /// What a click sends.
        input: HudInput,
    },
    /// The first run's consent box and its sentence, on the strip. A physical click here flips
    /// the tick the HUD keeps and sends with the next first-run choice
    /// (`HudInput::FirstRun.consent_own_voice`); the click itself sends nothing, because
    /// `HudInput` has no input for the box alone. The HUD draws the next frame with the tick
    /// flipped in its copy of the state, until the core's own tick changes or the first run
    /// starts again (docs/wp/WP8-hud.md, Surprises).
    ConsentToggle {
        /// Where.
        rect: Rect,
    },
}

/// Text fitted into a box: centred vertically in it, wrapped at its width, and drawn from its
/// left edge or centred across it.
#[derive(Clone, PartialEq, Eq)]
pub struct Text {
    /// The box.
    pub rect: Rect,
    /// What to draw. It can be a transcript, so `Debug` leaves it out.
    pub content: String,
    /// The font size in pixels.
    pub size: u32,
    /// Bold or regular.
    pub weight: Weight,
    /// The colour.
    pub colour: Rgba,
    /// The most lines it may wrap to; past that, the renderer trims it with an ellipsis.
    pub max_lines: u8,
    /// Where the lines sit across the box.
    pub align: Align,
}

impl fmt::Debug for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Text")
            .field("rect", &self.rect)
            .field("chars", &self.content.chars().count())
            .field("size", &self.size)
            .field("weight", &self.weight)
            .field("colour", &self.colour)
            .field("max_lines", &self.max_lines)
            .field("align", &self.align)
            .finish()
    }
}

/// Where text sits across its box.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Align {
    /// From the left edge.
    Start,
    /// Centred, as on a button.
    Centre,
}

/// A font weight.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Weight {
    /// Regular.
    Regular,
    /// Bold.
    Bold,
}

/// The icons the HUD draws. The renderer owns their shapes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Icon {
    /// The microphone, listening.
    Mic,
    /// The microphone, muted.
    MicOff,
    /// The speech process is loading or restarting.
    Hourglass,
    /// Dictating into a field.
    Keyboard,
    /// The learning loop is working.
    Learning,
    /// Recording is on.
    Recording,
    /// Off the record.
    OffTheRecord,
    /// Plan usage.
    Gauge,
    /// The brain is warming up.
    Warming,
    /// A voice is rendering.
    Voice,
    /// Desktop jobs are paused.
    Paused,
    /// The machine chip: memory, a paused warm session or battery saver.
    Machine,
    /// A ticked box.
    Tick,
}

/// A colour, red, green, blue and alpha, 8 bits each.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rgba(pub [u8; 4]);

impl fmt::Debug for Rgba {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [red, green, blue, alpha] = self.0;
        write!(f, "#{red:02x}{green:02x}{blue:02x}{alpha:02x}")
    }
}

impl Layer {
    /// Every place a click can land, with what it sends.
    pub fn hits(&self) -> impl Iterator<Item = (&Rect, &HudInput)> {
        self.items.iter().filter_map(|item| match item {
            Item::Hit { rect, input } => Some((rect, input)),
            Item::Fill { .. }
            | Item::Stroke { .. }
            | Item::Text(_)
            | Item::Icon { .. }
            | Item::Image { .. }
            | Item::Thumbnail { .. }
            | Item::ConsentToggle { .. } => None,
        })
    }
}

impl Item {
    /// Where the item sits.
    #[must_use]
    pub const fn rect(&self) -> &Rect {
        match self {
            Self::Fill { rect, .. }
            | Self::Stroke { rect, .. }
            | Self::Icon { rect, .. }
            | Self::Image { rect, .. }
            | Self::Thumbnail { rect, .. }
            | Self::Hit { rect, .. }
            | Self::ConsentToggle { rect }
            | Self::Text(Text { rect, .. }) => rect,
        }
    }
}

#[cfg(test)]
pub(crate) mod snapshot;
