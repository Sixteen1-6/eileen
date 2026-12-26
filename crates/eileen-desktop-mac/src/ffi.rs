//! The calls into macOS, each made a safe function: Core Foundation's objects (`cf`), the
//! Objective-C runtime (`objc`), the window server (`window_server`) and processes (`process`).

mod cf;
mod objc;
mod process;
mod window_server;

pub(crate) use process::{bundle_id, program};
pub(crate) use window_server::{Described, Frame, described, front_process};
