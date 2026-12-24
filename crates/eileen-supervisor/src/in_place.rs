//! Another program in this process's place, for a command that is only another name for it, as
//! `eileen mesh mcp` is for the shim (BUILD.md section 6.13).

use std::io;
use std::process::ExitStatus;

use crate::SupervisorError;
use crate::child::{ChildSpec, base_command};

/// Runs `spec` in this process's place: it has this process's standard input, output and errors,
/// and whoever started this process and waits for it waits for the program. Of `spec` only the
/// program, its arguments, its environment and its folder count.
///
/// On Unix the program takes over the process, with its id, so this returns only when it could not
/// start. Windows cannot do that. There it is a child in no job, which this waits for and says how
/// it ended. When only this process is ended there, the program goes on until its input closes.
///
/// # Errors
///
/// [`SupervisorError::Spawn`] when the OS refuses to start it.
pub fn run_in_place(spec: &ChildSpec) -> Result<ExitStatus, SupervisorError> {
    replaced(&mut base_command(spec)).map_err(|source| SupervisorError::Spawn {
        program: spec.program.display().to_string(),
        source,
    })
}

#[cfg(unix)]
fn replaced(command: &mut std::process::Command) -> io::Result<ExitStatus> {
    Err(std::os::unix::process::CommandExt::exec(command))
}

#[cfg(not(unix))]
fn replaced(command: &mut std::process::Command) -> io::Result<ExitStatus> {
    command.status()
}
