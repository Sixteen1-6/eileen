//! The calls into macOS, each made a safe function: Core Foundation's objects (`cf`), the
//! Objective-C runtime (`objc`), the window server (`window_server`), processes (`process`) and what
//! an app says of itself (`accessibility`).

mod accessibility;
mod cf;
mod objc;
mod process;
mod window_server;

pub(crate) use accessibility::{Numbered, Said, SaidWindow, Silence, is_allowed, said};
pub(crate) use process::{bundle_id, is_regular, program};
use window_server::found;
pub(crate) use window_server::{Described, Frame, everywhere, front_process, on_screen};
