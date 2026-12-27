//! The folder each kind of job's session is given (BUILD.md sections 2.5 and 2.15), and what of a
//! title's words reaches its name. That a general job has one of its own, named for the day and
//! its task, is in `jobs`; that a reroute keeps it, in `steering`.

use serde_json::json;

use super::jobs::{BRAIN, addressed, dispatch_from, start_spec, started_session};
use super::{Harness, ask_brain};

/// The working folder of the first session of a job of `kind` with the title `title`, and what
/// that session's own folder in Eileen's data folder would be.
fn folder(kind: &str, title: &str) -> (String, String) {
    let mut h = Harness::new();
    let turn = ask_brain(&mut h, "Eileen, do that for me");
    let args = json!({ "kind": kind, "task": "do it", "title_hint": title });
    let effects = h.step(dispatch_from(BRAIN, addressed(turn), args));
    let session = started_session(&effects).expect("a session");
    let cwd = start_spec(&effects).expect("its spec").cwd;
    let named = cwd.strip_prefix(&format!("jobs/{session}/")).map(str::to_owned);
    (named.unwrap_or(cwd), format!("run/{session}/cwd"))
}

#[test]
fn only_a_general_job_has_a_folder_in_the_jobs_folder() {
    assert_eq!(folder("general", "the report").0, "2026-01-01-report");
    for kind in ["coding", "computer_use", "research", "deep_answer", "continue_session"] {
        let (given, own) = folder(kind, "the report");
        assert_eq!(given, own, "{kind}: its session's own, in Eileen's data folder");
    }
}

#[test]
fn a_title_reaches_the_folders_name_only_as_plain_words() {
    let long = "x".repeat(300);
    let cut = "x".repeat(40);
    for (title, name) in [
        ("../../.ssh/authorized_keys", "ssh-authorized-keys"),
        ("..\\..\\NUL.txt", "nul-txt"),
        ("/etc/passwd; rm -rf ~", "etc-passwd-rm-rf"),
        ("CON", "con"),
        (".hidden", "hidden"),
        ("C:\\Users\\x", "c-users-x"),
        ("a\u{0}b\u{7}\u{202e}c", "b-c"),
        ("\u{0}\u{202e}", "job"),
        ("..", "job"),
        ("日本語", "job"),
        ("", "job"),
        (&long, &cut),
    ] {
        assert_eq!(folder("general", title).0, format!("2026-01-01-{name}"), "{title:?}");
    }
}
