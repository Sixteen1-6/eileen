//! What a session that starts under the user's bypass mode gets (BUILD.md section 2.20), and that
//! every other session starts with what it always did.

use std::collections::BTreeMap;

use eileen_contracts::harness::SessionSpec;

use super::{all_three, coding_worker, files, librarian, portable_argv};
use crate::session::SessionFiles;

/// One session of each kind that is started today.
fn every_kind() -> Vec<(&'static str, SessionSpec)> {
    all_three().into_iter().chain([("librarian", librarian())]).collect()
}

/// The environment a session starts with, without the id of the process that runs this test.
fn environment(files: &SessionFiles) -> Vec<String> {
    let own = std::process::id().to_string();
    let shown = |value: &str| if value == own { "<own pid>" } else { value }.to_owned();
    files.env.vars().map(|(name, value)| format!("{name}={}", shown(value))).collect()
}

/// The snapshots beside this one's parent hold the arguments of the other three and the settings,
/// which every kind shares.
#[test]
fn a_session_outside_the_mode_starts_with_what_it_always_did() {
    let settings = files(&coding_worker()).settings;
    let mut starts = BTreeMap::new();
    for (kind, spec) in every_kind() {
        let files = files(&spec);
        assert_eq!(files.settings, settings, "{kind}: the settings are the coding worker's");
        starts.insert(format!("{kind}: environment"), environment(&files));
    }
    starts.insert("librarian: arguments".to_owned(), portable_argv(&files(&librarian())));
    insta::assert_json_snapshot!("outside_the_mode", starts);
}
