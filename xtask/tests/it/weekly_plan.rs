//! `weekly-plan` as `weekly.yml` starts it, on this file. The compiler itself says which of these
//! lines it compiles.

use std::io::Write;
use std::process::{Command, Stdio};

use serde_json::{Value, json};

#[cfg(windows)]
const COMPILED: usize = line!() as usize;
#[cfg(not(windows))]
const COMPILED: usize = line!() as usize;

/// The exit code for a list, what is printed, and what is said beside it.
fn weekly_plan(list: &str) -> (Option<i32>, String, String) {
    let mut xtask = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .arg("weekly-plan")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    xtask.stdin.take().unwrap().write_all(list.as_bytes()).unwrap();
    let output = xtask.wait_with_output().unwrap();
    let [printed, said] = [output.stdout, output.stderr].map(|of| String::from_utf8(of).unwrap());
    (output.status.code(), printed, said)
}

#[test]
fn only_the_changes_to_what_is_compiled_are_printed() {
    let name = |line| format!("xtask/tests/it/weekly_plan.rs:{line}:1: replace line! with b");
    let change = |from, to| {
        json!({
            "name": name(from),
            "file": "xtask/tests/it/weekly_plan.rs",
            "span": {"start": {"line": from}, "end": {"line": to}},
        })
    };
    let last = include_str!("weekly_plan.rs").lines().count();
    // The attribute goes with what stands under it.
    let other = if cfg!(windows) { COMPILED + 1 } else { COMPILED - 3 };
    let changes = Value::from([
        change(other, other + 1),
        change(COMPILED, COMPILED),
        change(other + 1, other + 1),
        change(other, last),
        change(other, other),
    ]);
    let kept = format!("{}\n{}\n", name(COMPILED), name(other));
    let on = std::env::consts::OS;
    let said = format!("xtask: 3 of 5 changes are to code that is not compiled on {on}\n");
    assert_eq!(weekly_plan(&changes.to_string()), (Some(0), kept, said));
}

#[test]
fn a_problem_is_not_taken_for_a_change() {
    let (code, printed, said) = weekly_plan("a.rs:1:1: replace a with b\n");
    assert_eq!((code, printed), (Some(2), String::new()));
    assert!(said.starts_with("xtask: this is not a list of changes: "), "{said}");
}
