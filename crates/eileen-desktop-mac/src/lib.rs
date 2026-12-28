//! What Eileen sees and does on a Mac's screen, behind `eileen-platform`'s traits, for the ten tools of
//! decision D112 (BUILD.md sections 2.6 and 3.4, docs/MACOS.md section 4). The marked text is to come.
//!
//! # Owns
//!
//! - `MacGrounding`: the open windows with their titles, front to back, which of them is in front, the
//!   bundle identifier of a window's app, whether the user presents or is in a call (`presenting`), and
//!   the screens (`screens`) with what the menu bar and the Dock leave free. `beside_the_screens` does
//!   a program's work so that these can be read. `MacAutomation`: what is in a window and what can be
//!   done with it (`reading`, `pages`, `roles`, `elements`), with a number for each (`kept`), a click
//!   on it (`within`, `pressing`), a text put into it (`filling`, `documents`), and the user's cursor,
//!   lent to it for that (`cursor`, `astray`). `MacWindowControl`: where a window goes and how it
//!   stands (`standing`), bringing one to the front and closing one. `MacSystemVolume`: how loud the
//!   Mac is. `MacInput`: how long the user is away. `MacApps`: which apps there are (`bundles`),
//!   opening one for the user, and its main window.
//! - Which of the window server's windows are windows to the user (`listing`), which of a browser's may
//!   be private (`browsers`), what a process is called (`names`) and how long an app or a service of
//!   macOS is waited for (`patience`, `aside`).
//! - The private `ffi` module, every call into macOS that the crate makes.
//!
//! # Does not own
//!
//! - The traits (`eileen-platform`); the tools, their rules and the screens' numbers (`eileen-desktop`).
//! - Asking the user for a permission, a finger or a password (`eileen-shell-mac`), or who uses the
//!   microphone (`eileen-audio-mac`).
//!
//! # Invariants
//!
//! - Apple silicon only (decision D90): elsewhere the crate compiles to an empty library with no
//!   dependencies. `logic-macos` in CI builds and tests it.
//! - Unsafe code only in the private `ffi` module, one operation per block (check 10).
//! - Nothing here moves the pointer or presses a key, or changes what is behind a question of its app.
//!   One change is made in an app at a time, and the user has their cursor back after it.
//! - No look makes macOS ask the user for something, nor does a change. Opening a downloaded app can.
//! - A window in which macOS asks for the user's finger or password is always listed
//!   (`listing::tests::a_question_for_the_person_is_listed_on_any_level`), and never changed.
//! - No app that hangs keeps an answer waiting for longer than about 1.5 s, or a change for longer than
//!   its caller waits (`patience`). A change answers with what came of it.
//! - What cannot be read is an error, never an empty answer. A title that an app did not give in time
//!   is empty, a window that may be a private one says so, and so does a list with rows out of sight.
//!
//! # Boundaries
//!
//! - For `eileen-desktop` (under its macOS target table), whose server asks for each call anew.
//! - May depend on `eileen-platform`, `eileen-contracts`, `eileen-stdx`, `eileen-trace`,
//!   `eileen-supervisor`'s `user_launch` and `eileen-audio-mac`'s `audio_processes`.
//! - Must not depend on `eileen-desktop`, any other `-mac` crate or rmcp (section 3.1).
//! - Wire types: none of its own.
//!
//! # Testing
//!
//! - Fast command: `cargo xtask test -p eileen-desktop-mac` on a Mac; elsewhere it runs no test. Linux
//!   checks it with `cargo xtask clippy` and `--all-targets --target aarch64-apple-darwin`.
//! - Layers: unit tests of the rules on made-up lists, and `tests/it`, whose app of its own opens
//!   windows on the real screen. They touch no other app. nextest runs those one at a time.
//! - A bug here starts as a window that Eileen does not see, or as one that she takes for another.
//!
//! # Traps
//!
//! - An app answers a press on what is greyed out, or behind its alert, as if it had done it.
//! - `NSWorkspace.frontmostApplication` stays what it was until the process's main loop runs. So the
//!   process in front comes from `GetFrontProcess`, which asks.
//! - macOS 26 has the window server name a process only to one that may record the screen, and a
//!   program inside an app can be called anything. So a window goes by the folder of its app.
//! - Lengths are in points and not in pixels, from the upper left corner of the display with the menu
//!   bar, as the window server and Accessibility have them. `AppKit` counts from the lower left.
//! - `AppKit` tells of the screens on the process's first thread alone, and hears of a change only while
//!   that thread takes events. It ends a process that has no way to a screen.
//! - Nobody may ask an app's own element for its role: Chromium takes that for a screen reader, and
//!   builds every page's tree from then on.
//! - macOS does not say that a window of a browser is a private one. So each counts as one until its
//!   title shows that it is none, and a browser that `browsers` has no sign for keeps all of its titles.
//!
//! # Logs and tracing
//!
//! - None: errors return to the caller as `PlatformError`.
//!
//! # Do not change without a decision record
//!
//! - That Eileen takes neither the pointer nor the keyboard (decision D112).

#![cfg(all(target_os = "macos", target_arch = "aarch64"))]

mod apps;
mod aside;
mod astray;
mod automation;
mod browsers;
mod bundles;
mod control;
mod cursor;
mod documents;
mod elements;
#[expect(
    unsafe_code,
    reason = "the calls into Core Foundation, Core Graphics, AppKit and libSystem"
)]
mod ffi;
mod filling;
mod grounding;
mod input;
mod kept;
mod listing;
mod names;
mod pages;
mod patience;
mod presenting;
mod pressing;
mod reading;
mod roles;
mod screens;
mod seen;
mod standing;
mod volume;
mod within;

pub use apps::MacApps;
pub use automation::MacAutomation;
pub use control::MacWindowControl;
pub use ffi::beside_the_screens;
pub use grounding::MacGrounding;
pub use input::MacInput;
pub use volume::MacSystemVolume;
