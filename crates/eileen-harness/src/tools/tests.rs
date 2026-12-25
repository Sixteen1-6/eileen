//! How the CLI's tools are sorted.

use std::collections::BTreeSet;

use super::{KEPT_OUT_TOOLS, OTHER_TOOLS, unsorted};

#[test]
fn each_tool_of_the_cli_is_sorted_once() {
    let kept_out = KEPT_OUT_TOOLS.map(|(tool, _)| tool);
    let sorted: Vec<&str> = [&kept_out[..], &OTHER_TOOLS[..]].concat();
    let once: BTreeSet<&str> = sorted.iter().copied().collect();
    assert_eq!(once.len(), sorted.len(), "a tool stands on one of the two lists, and once");
    assert!(OTHER_TOOLS.is_sorted(), "in order, so that a new one has its place");
}

#[test]
fn a_tool_that_nobody_has_sorted_is_found_in_an_inits_list() {
    let listed = ["Bash", "Task", "EnterWorktree", "mcp__eileen__approve", "MoveSession", "Read"];
    let listed = listed.map(str::to_owned);
    assert_eq!(unsorted(&listed).collect::<Vec<_>>(), ["MoveSession"], "the CLI's own, and new");
    assert_eq!(unsorted(&[]).count(), 0, "a session without tools has none");
}
