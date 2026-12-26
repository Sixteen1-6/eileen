//! The text form of a frame that the layout's insta snapshots pin: one line per layer and per
//! item, positions first, so a diff shows what moved.

use std::fmt::Write as _;

use super::{Align, Frame, Item, Keep, Layer, Rect, Weight};
use crate::pages::{Line, Paged};

/// The frame as snapshot text.
pub(crate) fn render(frame: &Frame) -> String {
    let mut out = String::new();
    layer(&mut out, "overlay", &frame.overlay);
    layer(&mut out, "strip", &frame.strip);
    out
}

fn layer(out: &mut String, name: &str, layer: &Layer) {
    writeln!(out, "{name} {} opacity {}%", rect(&layer.bounds), layer.opacity_pct).unwrap();
    for item in &layer.items {
        let line = match item {
            Item::Fill { rect: at, radius, colour } => {
                format!("fill {} r{radius} {colour:?}", rect(at))
            }
            Item::Stroke { rect: at, radius, width, colour } => {
                format!("stroke {} r{radius} w{width} {colour:?}", rect(at))
            }
            Item::Text(text) => {
                let weight = match text.weight {
                    Weight::Regular => "",
                    Weight::Bold => " bold",
                };
                let align = match text.align {
                    Align::Start => "",
                    Align::Centre => " centre",
                };
                let keep = match text.keep {
                    Keep::First => String::new(),
                    Keep::Last => " last".to_owned(),
                    Keep::From(line) => format!(" from {line}"),
                };
                format!(
                    "text {} {}px{weight}{align} {:?}{keep} lines {} {:?}",
                    rect(&text.rect),
                    text.size,
                    text.colour,
                    text.max_lines,
                    text.content,
                )
            }
            Item::Icon { rect: at, icon, colour } => {
                format!("icon {} {icon:?} {colour:?}", rect(at))
            }
            Item::Image { rect: at, blob } => format!("image {} {blob}", rect(at)),
            Item::Thumbnail { rect: at, hwnd } => format!("thumbnail {} hwnd {hwnd}", rect(at)),
            Item::Hit { rect: at, input } => {
                format!("hit {} {}", rect(at), serde_json::to_string(input).unwrap())
            }
            Item::Turn { rect: at, turn } => {
                let to = if turn.next { "next" } else { "back" };
                let who = if turn.by_hand { " by hand" } else { "" };
                let Line { block, line } = turn.to.line;
                let of = match turn.text {
                    Paged::Panel => String::new(),
                    Paged::Question(id) => format!(" of {id}"),
                };
                format!("turn {} {to}{of} to block {block} line {line}{who}", rect(at))
            }
        };
        writeln!(out, "  {line}").unwrap();
    }
}

fn rect(rect: &Rect) -> String {
    format!("{},{} {}x{}", rect.x, rect.y, rect.w, rect.h)
}
