//! Which processes capture or play now.

use crate::{CoreAudioError, ffi};

/// A process that captures or plays.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioProcess {
    /// Its process id. An app often runs its audio in a helper process of its own.
    pub pid: u32,
    /// Its bundle identifier, such as `com.google.Chrome.helper`; `None` for a program that is in
    /// no bundle, as a command line tool is.
    pub bundle: Option<String>,
    /// It has a stream open on a microphone, or on another device with an input.
    pub input: bool,
    /// It has a stream open to play, which may be silent.
    pub output: bool,
}

/// Every process that captures or plays at this moment, Eileen's own among them: the caller knows
/// which those are. It opens nothing and asks the user nothing.
///
/// macOS' own listeners are processes like any other, so a caller that takes a capturing one for a
/// call has to know those by their bundle identifiers.
///
/// # Errors
///
/// When the list cannot be read, as before macOS 14.2. An empty list always means nobody.
pub fn audio_processes() -> Result<Vec<AudioProcess>, CoreAudioError> {
    ffi::processes()
}
