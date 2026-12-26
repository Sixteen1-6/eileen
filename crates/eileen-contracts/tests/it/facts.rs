//! What a fact about a path or a git repository is taken to say when it leaves something out
//! (BUILD.md section 2.12): the answer that asks the user.

use eileen_contracts::core_io::{GitFact, PathFact};
use serde_json::json;

#[test]
fn a_repository_that_nobody_vouches_for_may_name_a_program() {
    let fact = json!({ "command": 1, "git_dir": "/r/.git", "job_repo": true, "has_hooks": false });
    let fact: GitFact = serde_json::from_value(fact).unwrap();
    assert_eq!((fact.folder, fact.names_programs), (0, true));
}

#[test]
fn a_path_that_nobody_vouches_for_may_name_what_starts_a_program() {
    let fact = json!({
        "arg": "file_path", "class": "elsewhere", "access": "write", "canonical": "/home/u/a",
        "runs_code": false, "opens_web": false, "git_component": false
    });
    assert!(serde_json::from_value::<PathFact>(fact).unwrap().program_settings);
}
