//! [`AudioServerError`]: what a failed exchange with the audio server means, as
//! `eileen-platform`'s `PlatformError` says it.

use std::io;

use eileen_platform::PlatformError;

/// What errors name when the socket is the subject.
pub(crate) const SERVER: &str = "the audio server";

/// What went wrong with the audio server. The variants are [`PlatformError`]'s field for field,
/// and `From` maps each to its twin, so a trait implementation answers with `?`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AudioServerError {
    /// No audio server: no socket named, nothing listening at it, or a command it does not have.
    #[error("{what} is not available here")]
    Unavailable {
        /// What was asked for.
        what: &'static str,
    },
    /// The caller's deadline passed first.
    #[error("{call} passed its deadline")]
    DeadlineExceeded {
        /// The call that ran too long.
        call: &'static str,
    },
    /// The server refused, for the reason its error code gives.
    #[error("{what} was refused: {reason}")]
    Refused {
        /// What was refused.
        what: &'static str,
        /// Why, in a few words.
        reason: &'static str,
    },
    /// The server has no such sink, source, client or stream.
    #[error("{what} was not found")]
    NotFound {
        /// What was looked for.
        what: &'static str,
    },
    /// The server sent what this client cannot read, or refused what it sent as invalid.
    #[error("invalid {what}: {detail}")]
    Invalid {
        /// The call, as a bare noun.
        what: &'static str,
        /// What is wrong.
        detail: String,
    },
    /// The socket failed, or the server failed in a way its code does not narrow.
    #[error("{what}: {detail}")]
    Io {
        /// The call.
        what: &'static str,
        /// The error's kind, or the server's code.
        detail: String,
    },
}

impl AudioServerError {
    /// What the server's error reply to `what`, of code `code`, means (`PulseAudio`'s
    /// `pa_error_code_t` in `pulse/def.h`, which `pipewire-pulse` answers too).
    #[must_use]
    pub fn from_code(what: &'static str, code: u32) -> Self {
        let refused = |reason| Self::Refused { what, reason };
        match code {
            1 => refused("access denied"),
            // An unknown command, a connection refused, and an operation not supported, an
            // extension missing, obsolete or not implemented.
            2 | 6 | 19 | 21..=23 => Self::Unavailable { what },
            3 => Self::Invalid { what, detail: "the server called an argument invalid".to_owned() },
            4 => refused("it exists already"),
            5 => Self::NotFound { what },
            7 => Self::Invalid { what, detail: "the server saw a protocol error".to_owned() },
            8 => Self::DeadlineExceeded { call: what },
            9 => refused("no authentication key"),
            17 => refused("the protocol versions are incompatible"),
            26 => refused("busy"),
            other => Self::Io { what, detail: format!("the server's error {other}") },
        }
    }

    /// What a failed connect to the socket means: nothing there, or nothing listening, is no
    /// server; a socket the user may not open is refused.
    pub(crate) fn connecting(error: &io::Error) -> Self {
        let kind = error.kind();
        if matches!(kind, io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused) {
            Self::Unavailable { what: SERVER }
        } else if kind == io::ErrorKind::PermissionDenied {
            Self::Refused { what: SERVER, reason: "the socket's permissions" }
        } else {
            Self::Io { what: SERVER, detail: kind.to_string() }
        }
    }

    /// A socket error during `what`, for `map_err`.
    pub(crate) fn io(what: &'static str) -> impl FnOnce(io::Error) -> Self {
        move |error| Self::Io { what, detail: error.kind().to_string() }
    }

    /// What the server sent for `what` that does not read, for `map_err`.
    pub(crate) fn invalid<E: std::error::Error>(what: &'static str) -> impl FnOnce(E) -> Self {
        move |error| Self::Invalid { what, detail: error.to_string() }
    }
}

impl From<AudioServerError> for PlatformError {
    fn from(error: AudioServerError) -> Self {
        match error {
            AudioServerError::Unavailable { what } => Self::Unavailable { what },
            AudioServerError::DeadlineExceeded { call } => Self::DeadlineExceeded { call },
            AudioServerError::Refused { what, reason } => Self::Refused { what, reason },
            AudioServerError::NotFound { what } => Self::NotFound { what },
            AudioServerError::Invalid { what, detail } => Self::Invalid { what, detail },
            AudioServerError::Io { what, detail } => Self::Io { what, detail },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_server_code_means_its_platform_error() {
        let what = "a call";
        let cases = [
            (1, AudioServerError::Refused { what, reason: "access denied" }),
            (2, AudioServerError::Unavailable { what }),
            (5, AudioServerError::NotFound { what }),
            (8, AudioServerError::DeadlineExceeded { call: what }),
            (
                17,
                AudioServerError::Refused {
                    what,
                    reason: "the protocol versions are incompatible",
                },
            ),
            (26, AudioServerError::Refused { what, reason: "busy" }),
            (19, AudioServerError::Unavailable { what }),
            (10, AudioServerError::Io { what, detail: "the server's error 10".to_owned() }),
            (99, AudioServerError::Io { what, detail: "the server's error 99".to_owned() }),
        ];
        for (code, expected) in cases {
            assert_eq!(AudioServerError::from_code(what, code), expected, "code {code}");
        }
        let gone = io::Error::from(io::ErrorKind::NotFound);
        let what = SERVER;
        assert_eq!(AudioServerError::connecting(&gone), AudioServerError::Unavailable { what });
        let stale = io::Error::from(io::ErrorKind::ConnectionRefused);
        let unavailable = AudioServerError::Unavailable { what };
        assert_eq!(AudioServerError::connecting(&stale), unavailable, "nothing listening");
        let denied = io::Error::from(io::ErrorKind::PermissionDenied);
        let refused = AudioServerError::Refused { what, reason: "the socket's permissions" };
        assert_eq!(
            AudioServerError::connecting(&denied),
            refused,
            "a socket the user may not open"
        );
    }
}
