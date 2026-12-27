//! The files a session starts with, written before its process.

use std::io;
use std::path::Component;

use crate::DriverError;
use crate::session::SessionFiles;

/// Writes the session's run folder: the settings file, the MCP config, and the working folder
/// when it is the session's scratch folder there (section 2.5: `run\<session>\cwd`). Any other
/// working folder is the job's repository, or its folder in the jobs folder, made before the
/// session, which must already be a folder: a missing or mistyped one is refused before anything
/// is written, never created empty in the user's tree.
pub(super) async fn write_files(files: &SessionFiles) -> Result<(), DriverError> {
    let failed = |what: &'static str| {
        move |error: io::Error| DriverError::Files { what, kind: error.kind() }
    };
    // A `..` could climb out of the run folder while the path still starts with it.
    let scratch = files.cwd.starts_with(&files.run_dir)
        && !files.cwd.components().any(|part| part == Component::ParentDir);
    if !scratch {
        let found = tokio::fs::metadata(&files.cwd).await.map_err(failed("working folder"))?;
        if !found.is_dir() {
            return Err(failed("working folder")(io::ErrorKind::NotADirectory.into()));
        }
    }
    tokio::fs::create_dir_all(&files.run_dir).await.map_err(failed("run folder"))?;
    if scratch {
        tokio::fs::create_dir_all(&files.cwd).await.map_err(failed("working folder"))?;
    }
    for (path, value, what) in [
        (&files.settings_path, &files.settings, "settings file"),
        (&files.mcp_path, &files.mcp_config, "MCP config"),
    ] {
        let text = serde_json::to_vec_pretty(value).map_err(|error| failed(what)(error.into()))?;
        tokio::fs::write(path, text).await.map_err(failed(what))?;
    }
    Ok(())
}
