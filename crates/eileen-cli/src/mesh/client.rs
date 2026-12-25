//! `eileen mesh mcp`: the MCP server by which a session of the person's own reaches this
//! computer's node (BUILD.md section 6.13). It is `eileen-shim` with the role `session`, and this
//! only knows which file names the node.

use std::ffi::OsString;

use eileen_runtime::cli::{CliError, shim_path};
use eileen_supervisor::{ChildSpec, run_in_place};

use super::MeshError;
use super::folder::Folder;

/// `eileen mesh mcp`. On Unix this returns only when the shim could not start.
pub(super) fn mcp() -> Result<(), MeshError> {
    let failed = |why: String| MeshError::Eileen(CliError::Wiring(why));
    let file = Folder::usual()?.session_file();
    let shim = shim_path().map_err(|error| failed(error.to_string()))?;
    let args = ["--role", "session", "--file"].map(OsString::from);
    let spec = ChildSpec::new("eileen-shim", shim).args(args).args([file]);
    let ended = run_in_place(&spec).map_err(|error| failed(error.to_string()))?;
    if ended.success() { Ok(()) } else { Err(failed(format!("eileen-shim ended: {ended}"))) }
}
