//! The layout's output: the frame that a system's windows draw (`eileen_platform::hud`), and in the
//! tests its text form, which the snapshots pin.

pub use eileen_platform::hud::{Align, Frame, Icon, Item, Keep, Layer, Rect, Rgba, Text, Weight};

#[cfg(test)]
pub(crate) mod snapshot;
