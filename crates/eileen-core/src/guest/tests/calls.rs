//! Which calls run, and which are refused.

use eileen_contracts::ids::ToolName;
use eileen_contracts::jobs::Tier;

use super::super::{Act, Connection, NotYet, Refusal, Reply};
use super::{ANSWER, Bench, CODEX, SHIM, Want, id, next_track, open, refused, render, result};

#[test]
fn a_call_that_needs_nothing_runs_at_once() {
    let mut bench = Bench::at_work();
    assert_eq!(bench.call(2, next_track()), [Act::Run(id(2))], "in the step it came in");
    assert_eq!(bench.done(2), [result(2, 2)], "and is answered when it is done");
    assert_eq!(bench.done(2), [Act::Forget(id(2))], "once");
    let look = Want { tier: Tier::Observe, ..next_track() };
    assert_eq!(bench.call(3, look), [Act::Run(id(3))], "as is one that changes nothing");
}

#[test]
fn a_call_that_no_yes_could_allow_is_refused_at_once() {
    let mut bench = Bench::codex();
    let tool = |name: &str| ToolName::new(name).unwrap();
    let click = Want { tool: tool("desktop_click"), op: String::new(), ..next_track() };
    let first = [Act::FirstCall(CODEX, SHIM), Act::JobOpened(CODEX), refused(1, Refusal::Level)];
    assert_eq!(bench.call(1, click), first, "not its level, though the agent is at work");
    let grade = Want { op: "apply_drx".to_owned(), ..render() };
    assert_eq!(bench.call(2, grade), [refused(2, Refusal::Level)], "nor is this op of a tool");
    let settings = Want { tool: tool("settings_apply"), op: String::new(), ..next_track() };
    assert_eq!(bench.call(3, settings), [refused(3, Refusal::Never)], "a tool no level has");
    let blocked = Want { tier: Tier::Blocked, ..next_track() };
    assert_eq!(bench.call(4, blocked.clone()), [refused(4, Refusal::Never)], "a tier for nobody");
    let stranger = bench.call_by(Connection(7), 5, next_track());
    assert_eq!(stranger, [refused(5, Refusal::Ended)], "a connection with no key");
    bench.call(6, next_track());
    bench.until_due(ANSWER);
    let again = bench.call(7, blocked);
    assert_eq!(again, [refused(7, Refusal::Never)], "nor does one get what is started already");
}

#[test]
fn a_call_that_needs_a_yes_is_refused_since_nobody_is_asked_yet() {
    let mut bench = Bench::at_work();
    assert_eq!(bench.call(2, render()), [refused(2, Refusal::NeedsYes)], "a yes each time");
    let page = bench.call(3, open("a.example"));
    assert_eq!(page, [refused(3, Refusal::NeedsYes)], "or one from now on");
}

#[test]
fn an_agent_is_told_in_words_that_it_can_act_on() {
    for why in [NotYet::Facts, NotYet::Input] {
        let told = Reply::NotYet(why).to_string();
        assert!(told.starts_with("not run yet"), "{why:?}: {told}");
    }
    assert!(Reply::StillRunning.to_string().starts_with("still running"), "of a run");
    let full = Reply::Refused(Refusal::Full).to_string();
    assert!(full.starts_with("busy"), "of too many: {full}");
    assert!(Refusal::Ended.to_string().contains("connect this agent again"), "of its key");
}
