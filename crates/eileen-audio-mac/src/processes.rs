//! Which processes capture or play now.

use crate::{CoreAudioError, ffi};

/// The bundle that macOS' own listener for Siri and dictation, `corespeechd`, is a part of.
const LISTENER: &str = "com.apple.CoreSpeech";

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

impl AudioProcess {
    /// Whether it captures as a call or a recording does.
    fn uses_the_microphone(&self) -> bool {
        let is_it = |bundle: &str| bundle.eq_ignore_ascii_case(LISTENER);
        self.input && !self.bundle.as_deref().is_some_and(is_it)
    }
}

/// Every process that captures or plays at this moment, Eileen's own among them: the caller knows
/// which those are. It opens nothing and asks the user nothing.
///
/// macOS' own listener is a process like any other, so whoever takes a capturing one for a call asks
/// for the [`microphone_users`].
///
/// # Errors
///
/// When the list cannot be read, as before macOS 14.2. An empty list always means nobody.
pub fn audio_processes() -> Result<Vec<AudioProcess>, CoreAudioError> {
    ffi::processes()
}

/// Every process that captures at this moment as in a call, Eileen's own among them. macOS' own
/// listener is left out, since it can capture all day for "Hey Siri".
///
/// # Errors
///
/// As [`audio_processes`].
pub fn microphone_users() -> Result<Vec<AudioProcess>, CoreAudioError> {
    let mut users = audio_processes()?;
    users.retain(AudioProcess::uses_the_microphone);
    Ok(users)
}

#[cfg(test)]
mod tests {
    use super::AudioProcess;

    fn process(bundle: Option<&str>, input: bool) -> AudioProcess {
        AudioProcess { pid: 7, bundle: bundle.map(str::to_owned), input, output: !input }
    }

    #[test]
    fn whoever_captures_uses_the_microphone_but_for_macos_own_listener() {
        for (bundle, input, uses) in [
            (Some("us.zoom.xos"), true, true),
            (Some("us.zoom.xos"), false, false),
            // Where FaceTime's sound goes, and a program in no bundle.
            (Some("com.apple.avconferenced"), true, true),
            (None, true, true),
            (Some("com.apple.CoreSpeech"), true, false),
            (Some("com.apple.corespeech"), true, false),
            (Some("com.apple.CoreSpeech.other"), true, true),
        ] {
            assert_eq!(process(bundle, input).uses_the_microphone(), uses, "{bundle:?} {input}");
        }
    }
}
