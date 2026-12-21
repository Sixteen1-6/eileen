//! The speech process's connections for the audio component (BUILD.md sections 6.4 and 6.6,
//! decision D81): `eileen_audio::SpeechTransport` over `eileen_runtime::speech`'s
//! [`Connections`], since only the composition root sees both crates.
//!
//! - **One run, two ends.** [`parts`] gives the run the component that starts and ends
//!   `eileen-speech` as the core says, and the audio component the connections that come of it,
//!   from one pipe. Where the OS has no pipes for Eileen there is neither, and the run goes on
//!   without speech.
//! - **Accepting.** A wait ends at its deadline with the transport as it was, or as soon as
//!   the component has ended, with `Shutdown`. A connection is taken, numbered and returned in
//!   one step, so a wait dropped before its end has taken none.
//! - **Closing.** Dropping a connection closes it and does no more: the speech process leaves
//!   when its connection ends, and whether another starts is the core's decision.
//!
//! Prior art read: Wyoming Satellite (`wyoming_satellite/satellite.py`, commit 7a3ba2bc23) and
//! Home Assistant's Wyoming satellite (`homeassistant/components/wyoming/assist_satellite.py`,
//! commit 5532f00772), whose audio loops connect to their helper, and in the first case start
//! it, themselves. docs/wp/WP2-runtime.md says what was taken and what is better here.

use std::fmt;
use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use eileen_audio::transport::IoFuture;
use eileen_audio::{
    AcceptError, ByteRead, ByteWrite, ConnectionId, SpeechConnection, SpeechTransport,
};
use eileen_runtime::Component;
use eileen_runtime::cli::{CliError, Root};
use eileen_runtime::speech::{Connections, Sidecars};
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};

/// What a run has of speech: both parts, or neither where the OS has no pipes for Eileen.
#[derive(Default)]
pub struct Speech {
    /// The connections, for `AudioConfig::speech`.
    pub transport: Option<Arc<dyn SpeechTransport>>,
    /// The component that starts and ends the speech process.
    pub sidecars: Option<Box<dyn Component>>,
}

impl fmt::Debug for Speech {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Speech")
            .field("transport", &self.transport.is_some())
            .field("sidecars", &self.sidecars.is_some())
            .finish()
    }
}

impl Speech {
    /// Speech from the two ends of one pipe.
    #[must_use]
    pub fn over(sidecars: Sidecars, connections: Connections) -> Self {
        let transport = Transport { connections, taken: AtomicU64::new(0) };
        Self { transport: Some(Arc::new(transport)), sidecars: Some(Box::new(sidecars)) }
    }
}

/// The speech of the run `root` describes, hearing the lines of `stub` when there is one, made
/// and not started.
///
/// # Errors
///
/// As `eileen_runtime::cli::speech`: a pipe that could not be made, a stub where the OS has no
/// pipes, or an executable with no name.
pub fn parts(root: &Root<'_>, stub: Option<&Path>) -> Result<Speech, CliError> {
    let made = eileen_runtime::cli::speech(root, stub)?;
    Ok(made.map_or_else(Speech::default, |(sidecars, connections)| {
        Speech::over(sidecars, connections)
    }))
}

/// The audio component's side of the speech pipe.
struct Transport {
    connections: Connections,
    /// How many connections the audio component has taken, the newest one's number.
    taken: AtomicU64,
}

impl SpeechTransport for Transport {
    fn accept(
        &self,
        within: Duration,
    ) -> Pin<Box<dyn Future<Output = Result<SpeechConnection, AcceptError>> + Send + '_>> {
        Box::pin(async move {
            match tokio::time::timeout(within, self.connections.next()).await {
                Err(_elapsed) => Err(AcceptError::TimedOut { within }),
                Ok(None) => Err(AcceptError::Shutdown),
                Ok(Some(stream)) => {
                    let id = self.taken.fetch_add(1, Ordering::Relaxed).saturating_add(1);
                    let (read, write) = tokio::io::split(stream);
                    let (read, write) = (Box::new(Half(read)), Box::new(Half(write)));
                    Ok(SpeechConnection::new(ConnectionId::new(id), read, write))
                }
            }
        })
    }

    fn close(&self, connection: SpeechConnection) {
        // The stream closes with the last of its two halves.
        drop(connection);
    }
}

/// One half of a connection's bytes.
struct Half<T>(T);

impl<T: AsyncRead + Send + Unpin> ByteRead for Half<T> {
    fn read<'a>(&'a mut self, buf: &'a mut [u8]) -> IoFuture<'a, usize> {
        Box::pin(self.0.read(buf))
    }
}

impl<T: AsyncWrite + Send + Unpin> ByteWrite for Half<T> {
    fn write<'a>(&'a mut self, buf: &'a [u8]) -> IoFuture<'a, usize> {
        Box::pin(self.0.write(buf))
    }
}

#[cfg(test)]
mod tests;
