//! The calls into macOS, each made a safe function: Core Foundation's objects (`cf`), the
//! Objective-C runtime (`objc`), the window server (`window_server`), processes (`process`), the apps
//! that open web pages (`openers`), what an app says of itself (`accessibility`), a window that it
//! changes (`window`), what its bundle says (`bundle`), the words that it shows (`words`), the displays
//! (`displays`), the thread that they are asked on (`first_thread`), what the sound goes to (`volume`)
//! and what the user touches (`input`).

mod accessibility;
mod bundle;
mod cf;
mod displays;
mod element;
mod first_thread;
mod input;
mod objc;
mod openers;
mod process;
mod volume;
mod window;
mod window_server;
mod words;

pub(crate) use accessibility::{Numbered, Said, SaidWindow, Silence, is_allowed, said};
pub(crate) use bundle::{bundle, edits_documents};
pub(crate) use displays::{Display, displays, places};
pub(crate) use element::Element;
pub use first_thread::beside_the_screens;
pub(crate) use input::{holds_something, seconds_since_input, seconds_since_press};
pub(crate) use openers::openers;
pub(crate) use process::{bundle_id, folder, is_regular, program, running};
pub(crate) use volume::Output;
pub(crate) use window::{Stand, Window, is_full_screen};
use window_server::found;
pub(crate) use window_server::{
    Described, Frame, Marks, bring_forward, everywhere, front_process, is_filmed, marks, on_screen,
};
pub(crate) use words::words;
