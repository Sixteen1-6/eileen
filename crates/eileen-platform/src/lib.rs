//! The traits every operating system implements for Eileen (BUILD.md section 3.4), a fake
//! beside each for tests, and the fleet's machine hash ([`machine`], owner answer 6).
//!
//! # Owns
//!
//! - The platform traits ([`Grounding`], [`Automation`], [`Input`], [`ShellHost`], ...) and
//!   the handle and value types only their signatures use ([`PlatformError`], [`Deadline`],
//!   [`Subscription`], ...). Among them [`PathProbe`], every OS read of the runtime's path
//!   classification (decision D86), with the two rules about a path's form that every probe
//!   applies before it reads anything, in Windows' and Linux's forms ([`PathForm`]); Windows'
//!   are also [`path_fully_qualified`] and [`path_allow_listed`]. And [`PersonCheck`], the
//!   system's own check of the person, for one question at a time (decision D108).
//! - The fakes beside each trait, under `cfg(any(test, feature = "fake"))`. The fake
//!   [`MachineProbe`] has three fixtures, each with machine facts and a week of hourly memory
//!   summaries in `memory-hours.jsonl` format (section 2.16).
//! - [`machine`]: the OS id normalisation, the machine hash and [`machine::FileMachineIdentity`];
//!   [`chord`], the grammar of a key chord, for shells that register Eileen's hotkeys and the
//!   desktop server that refuses to press them; and [`shell_component`], the rules of the
//!   shell component over any [`ShellHost`].
//!
//! # Does not own
//!
//! - Any implementation that touches the OS: those are the `-win`, `-linux` and `-mac` crates,
//!   such as `eileen-desktop-win` and `eileen-desktop-mac`.
//! - Types that cross a process: those are `eileen-contracts` (an owning package moves a type
//!   there by amendment when it starts crossing one).
//!
//! # Invariants
//!
//! - Neutral: no native dependency, no `cfg(windows)`; builds and tests on Linux (CI lanes).
//!   Only [`PathForm::NATIVE`] reads the target OS, as a value, so both forms build everywhere.
//! - One machine hash derivation for every OS, pinned by a golden vector
//!   (`it::machine::the_golden_vector_is_stable`, run on Windows and Linux).
//! - A shipped binary never enables `fake` (check 15 reads the feature lists).
//! - A path probe opens only a path on its OS's allow-list (defined by [`PathForm::allow_listed`]
//!   alone): on Windows a drive or volume path, on Linux an absolute one outside `/sys`, `/dev`
//!   and `/proc` but a process's folder. `FakePathProbe` refuses by its form's whatever a test set
//!   (`it::paths::a_pipe_a_device_and_every_unc_spelling_are_off_the_allow_list`,
//!   `it::paths::linux_kernel_folders_are_off_linuxs_allow_list`,
//!   `it::paths::a_linux_fake_applies_linuxs_form_whatever_is_set` and the unit test
//!   `a_method_that_opens_a_file_refuses_a_path_off_the_allow_list_whatever_is_set`).
//!
//! # Boundaries
//!
//! - Called by the `-win`, `-linux` and `-mac` crates (implementations), `eileen-runtime`
//!   (`SystemMemory`, `MachineIdentity`, `MachineProbe`, `machine`, `PathProbe` and the two path
//!   rules), `eileen-config` (`SecretStore`) and the sidecars' servers.
//! - May depend on `eileen-contracts`, `serde_json`, `secrecy`, `blake3` and `thiserror`, and,
//!   for the fakes only (the `fake` feature and this crate's tests), on `eileen-stdx`, whose
//!   `ManualClock` they keep simulated time on; must not depend on any `-win` crate or any
//!   other Eileen crate.
//! - Wire types: none; everything that crosses a process is a contract type.
//!
//! # Testing
//!
//! - Fast command: `cargo xtask test -p eileen-platform`.
//! - Layers: unit tests for each fake and of the chord grammar, integration tests for [`machine`]
//!   with a temporary root and for the fixture machines through `machine\facts.toml`'s format,
//!   and table tests of the two path rules, Windows' and Linux's rows each on every OS.
//! - A bug here starts as a fleet result whose machine hash changed between runs.
//!
//! # Traps
//!
//! - [`machine::machine_hash`] normalises its OS id itself: pass the raw value, and anything
//!   unusable counts as no id at all.
//! - [`HudSurface`] is the only trait that is not `Send + Sync`: it lives on the HUD's thread.
//! - [`MachineProbe::facts`] leaves the audio endpoints and the execution providers empty (their
//!   own components report them), and its caller stamps `read_at` and `probe_ms`.
//! - [`path_allow_listed`] reads a path's form only, so it is applied to
//!   [`PathProbe::full_path`]'s answer: a DOS device name inside a drive path still has a drive
//!   path's form. It and [`path_fully_qualified`] are Windows' on every OS, Linux included.
//!
//! # Logs and tracing
//!
//! - None: traits do no IO. Implementations name their spans from `eileen_trace::names`.
//!
//! # Do not change without a decision record
//!
//! - [`machine::SALT`] and the hash's encoding (every recorded fleet result would change).
//! - A trait method's signature (amendment to BUILD.md section 3.4).

#![forbid(unsafe_code)]

mod apps;
mod audio;
pub mod chord;
mod desktop;
mod error;
#[cfg(any(test, feature = "fake"))]
mod fake_util;
mod handles;
mod hud;
mod identity;
pub mod machine;
mod machine_probe;
mod memory;
mod paths;
mod person_check;
mod secrets;
mod shell;
pub mod shell_component;
mod window_control;

pub use apps::{
    AppEntry, AppHost, AppKind, AppOp, AppProcess, Apps, MediaSessions, RecentItem, RecentSources,
};
#[cfg(any(test, feature = "fake"))]
pub use apps::{FakeAppHost, FakeApps, FakeMediaSessions, FakeRecentSources};
pub use audio::{AudioEndpoints, EndpointInfo, StreamCategory, SystemVolume, VolumeState};
#[cfg(any(test, feature = "fake"))]
pub use audio::{FakeAudioEndpoints, FakeSystemVolume};
pub use desktop::{
    Automation, Capture, ElementCandidate, ElementHandle, ElementNode, ElementState, ElementTree,
    ForegroundGuard, ForegroundOutcome, Grounding, Input, InputEvent, InsertMethod, InsertOutcome,
    RestoreToken, SendOutcome, TextInsertion, TreeLimits,
};
#[cfg(any(test, feature = "fake"))]
pub use desktop::{FakeAutomation, FakeCapture, FakeGrounding, FakeInput, FakeTextInsertion};
pub use error::PlatformError;
pub use handles::{Deadline, PowerRequest, RgbaImage, Subscription, ThreadTicket};
#[cfg(any(test, feature = "fake"))]
pub use hud::FakeHudSurface;
pub use hud::{DrawItem, DrawList, HudSurface};
#[cfg(any(test, feature = "fake"))]
pub use identity::FakeMachineIdentity;
pub use identity::MachineIdentity;
#[cfg(any(test, feature = "fake"))]
pub use machine_probe::{FakeMachineProbe, FixtureMachine};
pub use machine_probe::{MachineChange, MachineProbe};
#[cfg(any(test, feature = "fake"))]
pub use memory::FakeSystemMemory;
pub use memory::SystemMemory;
#[cfg(any(test, feature = "fake"))]
pub use paths::FakePathProbe;
pub use paths::{
    FileHandler, FinalPath, PathForm, PathProbe, ShareKind, path_allow_listed, path_fully_qualified,
};
pub use person_check::{
    CheckAnswer, CheckBy, CheckQuestion, CheckWords, LONGEST_CHECK, PersonCheck,
};
#[cfg(any(test, feature = "fake"))]
pub use person_check::{FakePerson, FakePersonCheck};
pub use secrecy::SecretString;
#[cfg(any(test, feature = "fake"))]
pub use secrets::FakeSecretStore;
pub use secrets::SecretStore;
#[cfg(any(test, feature = "fake"))]
pub use shell::FakeShellHost;
pub use shell::{ShellHost, ShellInputEvent, TrayItem, TrayState, VirtualKey};
#[cfg(any(test, feature = "fake"))]
pub use window_control::{FakeWindow, FakeWindowControl};
pub use window_control::{WindowControl, WindowPlacement};
