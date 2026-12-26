//! How long the user has left the keyboard and the pointer alone, for `eileen-platform`'s `Input`.

use std::time::Duration;

use eileen_platform::{
    ForegroundGuard, ForegroundOutcome, Input, InputEvent, PlatformError, RestoreToken, SendOutcome,
};

use crate::ffi;

/// How long ago the user last touched the keyboard or a pointing device.
///
/// Eileen presses no key and moves no pointer on a Mac (decision D112), so the rest of `Input` has the
/// answer `Unavailable`.
#[derive(Debug, Default)]
pub struct MacInput(());

impl MacInput {
    /// The keyboard and the pointing devices of the Mac that this process runs on.
    #[must_use]
    pub const fn system() -> Self {
        Self(())
    }
}

/// The answer to what Eileen never does.
const fn never<T>() -> Result<T, PlatformError> {
    Err(PlatformError::Unavailable { what: "taking the keyboard or the mouse" })
}

impl Input for MacInput {
    /// Whoever holds a mouse button or a key such as Command is at it, though that makes no event.
    fn user_idle_ms(&self) -> Result<u32, PlatformError> {
        if ffi::holds_something() {
            return Ok(0);
        }
        idle(ffi::seconds_since_input())
    }

    fn take_foreground(&self, _: i64) -> Result<ForegroundOutcome, PlatformError> {
        never()
    }

    fn send(
        &self,
        _: i64,
        _: &[InputEvent],
        _: ForegroundGuard,
    ) -> Result<SendOutcome, PlatformError> {
        never()
    }

    fn restore(&self, _: RestoreToken, _: bool) -> Result<(), PlatformError> {
        never()
    }
}

/// The time in milliseconds, or an error when macOS gives none that can be.
fn idle(seconds: f64) -> Result<u32, PlatformError> {
    let idle = Duration::try_from_secs_f64(seconds).map_err(|_| PlatformError::Unavailable {
        what: "how long the user has not touched the keyboard or the mouse",
    })?;
    Ok(u32::try_from(idle.as_millis()).unwrap_or(u32::MAX))
}

#[cfg(test)]
mod tests {
    use super::idle;

    #[test]
    fn a_time_that_cannot_be_is_an_error() {
        let told = [0.0, 1.999_9, 86_400.0, 1e12].map(idle);
        assert_eq!(told, [Ok(0), Ok(1_999), Ok(86_400_000), Ok(u32::MAX)]);
        for wrong in [-1.0, f64::NAN, f64::INFINITY] {
            idle(wrong).unwrap_err();
        }
    }
}
