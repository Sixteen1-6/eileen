//! The calls into macOS' frameworks: Core Foundation's objects (`cf`), Core Text's fonts,
//! paragraphs and lines (`text`), the picture that Core Graphics draws in (`canvas`), and through
//! the Objective-C runtime (`objc`) `AppKit`'s events and display (`app`), what other apps do with
//! that display (`front`), news of the system (`news`), windows (`panel`) and symbols (`symbol`).
//! What a press came from says `source`. Each becomes a safe function.

mod app;
mod canvas;
mod cf;
mod front;
mod news;
mod objc;
mod panel;
mod source;
mod symbol;
mod text;

pub(crate) use app::{App, Display, Event, Until, display, double_click, waker};
pub(crate) use canvas::{Area, Canvas, Picture};
pub(crate) use front::wide_app_keeps_awake;
pub(crate) use objc::Pool;
pub(crate) use panel::{Panel, Part, at_once};
pub(crate) use source::Source;
pub(crate) use symbol::symbol;
pub(crate) use text::{Font, Line, Paragraph};
