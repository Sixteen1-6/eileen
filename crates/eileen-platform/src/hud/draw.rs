//! The draw list: a frame of the HUD, already placed and coloured, so a surface makes no layout
//! decision of its own (decision D36: layout is platform-neutral). `eileen-hud` lays it out and
//! pins it with snapshots.
//!
//! Coordinates are physical pixels of the virtual screen, as [`Rect`] is everywhere in the
//! contracts, with the monitor's DPI and the HUD's scale already applied. A [`Frame`] holds two
//! layers, one per window: the click-through overlay and the strip, the only window that takes
//! clicks. The strip's window stays above the overlay's, so nothing on the overlay can cover a
//! control. Text is placed in a box with room for the lines that the engine drawing it counted
//! ([`super::TextMeasure`]), so the layout needs no font. Each layer's items draw in order, later on
//! top.

use std::fmt;

use eileen_contracts::desktop::Rect;
use eileen_contracts::hud::HudInput;
use eileen_contracts::ids::ApprovalId;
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
    /// The live thumbnail of a window a job works in, which the renderer fills from DWM, or leaves
    /// empty when it cannot. Only the strip holds one.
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
    /// A place on the strip that turns the page of a long text when clicked, and sends nothing.
    /// Only the strip holds these.
    Turn {
        /// Where.
        rect: Rect,
        /// What a click turns to.
        turn: Turn,
    },
}

/// Text fitted into a box: centred vertically in it, and drawn from its left edge or centred
/// across it.
///
/// The layout asks the engine that draws a text how many lines it takes
/// ([`super::TextMeasure`]), so the engine draws it the way it measured it:
///
/// - It wraps at the box's width: at a line break in the text, else between words, and inside a
///   word only when the word is wider than the box.
/// - When the box has room for several lines, each takes the same part of its height, whatever
///   line height the font asks for.
/// - It draws nothing outside the box, and reads the box from left to right even when the text
///   starts with a script that does not, so another party's text never changes sides.
/// - A text that it cannot lay out shows as an ellipsis. The layout offers no click that agrees to
///   it.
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
    /// The lines the box has room for.
    pub max_lines: u32,
    /// Which lines show when the text takes more.
    pub keep: Keep,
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
            .field("keep", &self.keep)
            .field("align", &self.align)
            .finish()
    }
}

/// Which lines of a text show when it takes more than its box has room for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Keep {
    /// The first ones, the last of them ending in an ellipsis.
    First,
    /// The last ones, as live captions show them: a word that streams in joins the last line, and
    /// no word that shows moves until a new line begins.
    Last,
    /// As many as the box has room for from this one on, counted from 0, with no ellipsis: a page
    /// of the text, whose other lines are on other pages. The whole text is laid out all the same,
    /// so its lines break where they do on every other page.
    From(u32),
}

/// What a click on "Back" or "Next" under a page does. `eileen-hud` makes it and reads it; to what
/// draws the frame it is only a place that can be clicked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Turn {
    /// The text whose page it turns.
    pub text: Paged,
    /// The place that it turns to.
    pub to: Place,
    /// Whether that is the next page, and not the one before.
    pub next: bool,
    /// Whether a click agrees to what the pages say, so that nobody but the user may turn to the
    /// next one.
    pub by_hand: bool,
}

/// A text that can show in pages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Paged {
    /// The open panel.
    Panel,
    /// What this open approval would do.
    Question(ApprovalId),
}

/// Where the user reads: the first line of the page that they turned to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Place {
    /// Where a click agrees to what the text says, all that the engine was asked and had answered
    /// about it, as one number (`eileen_hud::text`).
    pub answers: Option<u64>,
    /// That line. Where rows come and go at the top of a panel, its block is counted from the end
    /// instead, from 1 on, so that it stays the same row.
    pub line: Line,
}

/// A line of one of the text's blocks, in the order that they are read in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct Line {
    /// The block, counted from 0.
    pub block: usize,
    /// The line of it, counted from 0.
    pub line: u32,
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
            | Item::Turn { .. } => None,
        })
    }

    /// Every place where a click turns a page.
    pub fn turns(&self) -> impl Iterator<Item = (&Rect, &Turn)> {
        self.items.iter().filter_map(|item| match item {
            Item::Turn { rect, turn } => Some((rect, turn)),
            Item::Fill { .. }
            | Item::Stroke { .. }
            | Item::Text(_)
            | Item::Icon { .. }
            | Item::Image { .. }
            | Item::Thumbnail { .. }
            | Item::Hit { .. } => None,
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
            | Self::Turn { rect, .. }
            | Self::Text(Text { rect, .. }) => rect,
        }
    }
}
