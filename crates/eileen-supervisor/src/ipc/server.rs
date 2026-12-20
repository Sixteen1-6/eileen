//! Who serves a connection: the facts a client reads before it sends anything secret.

use std::env::consts::EXE_SUFFIX;
use std::path::Path;

use super::{IpcError, Moment, Peer, PipeConn};

/// What the OS says of the process that serves a connection, beside the same of this process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerFacts {
    /// Its process id.
    pub pid: u32,
    /// The full path of its executable, when the OS names one.
    pub image: Option<String>,
    /// The full path of this process's executable, named the same way.
    pub ours: Option<String>,
}

impl ServerFacts {
    /// A question to the OS about the process that serves `conn`: the connection is read now,
    /// and the answer is found when the question is called.
    ///
    /// Calling it can block for as long as a file system does ([`Peer::image`]), so call it on
    /// the blocking pool, bound the wait, and end the runtime without waiting for the pool
    /// (`Runtime::shutdown_background`).
    ///
    /// # Errors
    ///
    /// [`PipeConn::server_pid`]'s, and the question's are [`Peer::open`]'s and
    /// [`Peer::image`]'s.
    pub fn ask(
        conn: &PipeConn,
    ) -> Result<impl FnOnce() -> Result<Self, IpcError> + Send + 'static, IpcError> {
        let (pid, since) = (conn.server_pid()?, conn.since());
        Ok(move || Self::look(pid, since))
    }

    /// The facts of the process `pid`, which must have run since before `since`: an id can pass
    /// to a new process while the connection of the old one is still open.
    pub(crate) fn look(pid: u32, since: Moment) -> Result<Self, IpcError> {
        let ours = Peer::open(std::process::id(), Moment::now())?.image()?;
        Ok(Self { pid, image: Peer::open(pid, since)?.image()?, ours })
    }

    /// Whether it runs `program` (a name without `.exe`) from this process's own folder, and
    /// false when either path is unknown.
    ///
    /// Windows paths are compared without regard to ASCII case, since a process may be started
    /// by any spelling of one; any other difference is a different program.
    #[must_use]
    pub fn runs_beside_us(&self, program: &str) -> bool {
        let (Some(image), Some(ours)) = (&self.image, &self.ours) else { return false };
        let expected = Path::new(ours).with_file_name(format!("{program}{EXE_SUFFIX}"));
        let Some(expected) = expected.to_str() else { return false };
        if cfg!(windows) { expected.eq_ignore_ascii_case(image) } else { expected == image }
    }
}
