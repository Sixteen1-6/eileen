//! What every `system/init` of a worker or a brain must show before the session may run on, and
//! what the driver logs about the session the CLI gave.

use eileen_contracts::harness::WorkerRefusal;
use eileen_contracts::ids::WorkerSessionId;
use eileen_trace::names;

use crate::locate::{ClaudeVersion, MIN_CLI};
use crate::session::EILEEN_SERVER;
use crate::stream::{Compaction, Init};
use crate::tools;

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

/// Logs what the CLI did not load. The CLI repeats its init at every turn, so an error the
/// session's last init had already is not logged again.
pub(super) fn log_load_errors(id: WorkerSessionId, last: Option<&Init>, init: &Init) {
    let known = last.map_or(&[][..], |last| &last.load_errors);
    for error in init.load_errors.iter().filter(|error| !known.contains(error)) {
        tracing::warn!(
            name: names::WORKER_LOAD_FAILED,
            ws_id = %id,
            part = error.part,
            part_name = %error.name,
            error_type = %error.kind,
        );
    }
}

/// Logs how many tools the session has that nobody has sorted yet. One of them could start agents or
/// move the session to another folder, and a session that has every tool gets it with a new CLI.
pub(super) fn log_unsorted_tools(id: WorkerSessionId, init: &Init) {
    let count = tools::unsorted(&init.tools).count();
    if count > 0 {
        let fault = format!("the CLI gave the session {count} tools that Eileen does not know");
        tracing::warn!(name: names::WORKER_FAULT, ws_id = %id, fault);
    }
}

/// Logs that the CLI shortened the session's context.
pub(super) fn log_compaction(id: WorkerSessionId, compaction: Compaction) {
    tracing::info!(
        name: names::WORKER_COMPACTED,
        ws_id = %id,
        trigger = compaction.trigger.as_str(),
        pre_tokens = compaction.pre_tokens,
        post_tokens = compaction.post_tokens,
    );
}
