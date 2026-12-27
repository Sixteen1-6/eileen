//! Which `claude` a process starts now. Claude Code updates itself while Eileen runs, and an update
//! can put it in another folder and take the old release away, so where it was as Eileen started
//! does not hold for as long as she runs. Someone may install it only then, too.
//!
//! So every start looks again. That costs a few file lookups beside a process that takes seconds
//! to get ready, and a session then runs the release the user has by now. The path from Eileen's
//! start is kept for a search that finds nothing usable: a new release can come in a layout this
//! module does not know yet, and the one before it often still runs.

use std::path::PathBuf;

use tokio::time::timeout;

use super::locate_claude;
use crate::HarnessConfig;

/// The path of the `claude` to start now: what [`HarnessConfig::search`] finds, and
/// [`HarnessConfig::claude_exe`] when that is nothing, is not to be searched, or takes longer than
/// a session may to get ready, as with a folder on a network drive that does not answer.
pub(crate) async fn current(cfg: &HarnessConfig) -> PathBuf {
    let at_start = || cfg.claude_exe.clone();
    let Some(env) = cfg.search.clone() else { return at_start() };
    let search = eileen_rt::task::spawn_blocking("harness.locate", move || locate_claude(&env));
    match timeout(cfg.init_deadline, search).await {
        Ok(Ok(Ok(install))) => install.exe,
        Ok(Ok(Err(_)) | Err(_)) | Err(_) => at_start(),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use super::current;
    use crate::HarnessConfig;
    use crate::locate::LocateEnv;
    use crate::locate::tests::Scratch;

    /// A config that found `claude_exe` as Eileen started, and looks in `scratch`'s home since.
    fn config(scratch: &Scratch, claude_exe: PathBuf) -> HarnessConfig {
        let home = Some(scratch.path().join("home"));
        let search = Some(LocateEnv { home, windows: true, ..LocateEnv::default() });
        HarnessConfig { claude_exe, search, ..HarnessConfig::default() }
    }

    const NATIVE: &str = "home/.local/bin/claude.exe";

    #[tokio::test]
    async fn a_claude_that_an_update_moved_is_found_where_it_is_now() {
        let scratch = Scratch::new();
        let gone = scratch.path().join("npm").join("claude.exe");
        let moved = scratch.file(NATIVE, "MZ");
        assert_eq!(current(&config(&scratch, gone)).await, moved);
    }

    #[tokio::test]
    async fn a_claude_installed_since_eileen_started_is_found() {
        let scratch = Scratch::new();
        let cfg = config(&scratch, PathBuf::new());
        assert_eq!(current(&cfg).await, PathBuf::new(), "none yet");
        let installed = scratch.file(NATIVE, "MZ");
        assert_eq!(current(&cfg).await, installed);
    }

    #[tokio::test]
    async fn an_update_eileen_cannot_read_leaves_her_the_claude_she_had() {
        let scratch = Scratch::new();
        let had = scratch.file("had/claude.exe", "MZ");
        // A folder where the program was: no layout she knows.
        fs::create_dir_all(scratch.path().join(NATIVE)).unwrap();
        assert_eq!(current(&config(&scratch, had.clone())).await, had);
    }

    #[tokio::test]
    async fn a_run_that_names_its_claude_never_searches() {
        let scratch = Scratch::new();
        scratch.file(NATIVE, "MZ");
        let named = scratch.path().join("stub");
        let cfg = HarnessConfig { search: None, ..config(&scratch, named.clone()) };
        assert_eq!(current(&cfg).await, named);
    }
}
