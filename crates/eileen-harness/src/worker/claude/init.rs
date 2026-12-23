//! What every `system/init` of a worker or a brain must show before the session may run on.

use eileen_contracts::harness::WorkerRefusal;

use crate::locate::{ClaudeVersion, MIN_CLI};
use crate::session::EILEEN_SERVER;
use crate::stream::Init;

/// Whether a session may run on: a CLI whose guard hook blocks when it fails, `eileen`
/// connected (section 2.5) and no auto-memory folder reported (D77: every session runs with
/// vendor memory off until the memory gate passes).
pub(super) fn check_init(init: &Init) -> Result<(), WorkerRefusal> {
    let version = init.cli_version.as_deref().and_then(ClaudeVersion::parse);
    if version.is_none_or(|version| version < MIN_CLI) {
        return Err(WorkerRefusal::CliTooOld);
    }
    if !init.connected(EILEEN_SERVER) {
        return Err(WorkerRefusal::EileenNotConnected);
    }
    if init.memory_path.is_some() {
        return Err(WorkerRefusal::MemoryPathReported);
    }
    Ok(())
}
