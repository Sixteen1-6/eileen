//! The calls into macOS' frameworks: Core Foundation's objects (`cf`), Core Text's fonts,
//! paragraphs and lines (`text`), the picture that Core Graphics draws in (`canvas`), and through
//! the Objective-C runtime (`objc`) `AppKit`'s application and display (`app`), windows (`panel`)
//! and symbols (`symbol`). Each becomes a safe function.

mod app;
mod canvas;
mod cf;
mod objc;
mod panel;
mod symbol;
mod text;

pub(crate) use app::{Display, display, start_app};
pub(crate) use canvas::{Area, Canvas, Picture};
pub(crate) use objc::Pool;
pub(crate) use panel::{Panel, Part, at_once};
pub(crate) use symbol::symbol;
pub(crate) use text::{Font, Line, Paragraph};
