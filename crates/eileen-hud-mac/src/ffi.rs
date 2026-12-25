//! The calls into macOS' frameworks: Core Foundation's objects (`cf`), Core Text's fonts and lines
//! (`text`), the picture that Core Graphics draws in (`canvas`), and through the Objective-C
//! runtime (`objc`) `AppKit`'s symbols (`symbol`), windows (`panel`), events (`app`), what the app
//! in front does with the screen (`front`) and news of the system (`news`). Each becomes a safe
//! function.

mod app;
mod canvas;
mod cf;
mod front;
mod news;
mod objc;
mod panel;
mod symbol;
mod text;

pub(crate) use app::{App, Display, Event, Until, display, double_click, waker};
pub(crate) use canvas::{Area, Canvas};
pub(crate) use front::wide_app_keeps_awake;
pub(crate) use news::displays_changed;
pub(crate) use panel::{Panel, Part, at_once};
pub(crate) use symbol::symbol;
pub(crate) use text::{Font, Line, Paragraph};
