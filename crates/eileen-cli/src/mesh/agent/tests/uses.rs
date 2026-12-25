//! A tool that ran although Eileen had not let it: the agent is ended, and its home hears why.

use eileen_contracts::mesh::{PermitBy, WantCovers};
use eileen_trace::test_support::capture;

use super::permits::{asks_for, shell_use};
use super::*;
use crate::mesh::agent::uses::{MAX_USES, Unasked, Uses};

/// A line that needs a yes, and what the session sends of it.
const UNKNOWN: &str = "frobnicate all";

const WHY: &str = "Claude ran a tool that Eileen had not allowed, so it was ended. The settings of \
                   its CLI on the agent's computer may keep Eileen from seeing what an agent does \
                   before it does it. Look there for disableAllHooks, allowManagedHooksOnly and \
                   allowedHttpHookUrls.";

/// The session wants to run a line that needs a yes. Its hook hears `ask`.
fn waits(bench: &mut Bench) {
    let hook = shell_use(1, json!({ "command": UNKNOWN }));
    bench.agent.heard(Heard::Hook(hook), bench.now, &mut bench.out);
    assert_eq!(bench.acts(), [Act::Asks(1)]);
}

/// The same, and the CLI has asked for the permission.
fn wants(bench: &mut Bench) {
    waits(bench);
    bench.call(1, APPROVE, asks_for(1, "Bash", &json!({ "command": UNKNOWN })));
    assert!(matches!(bench.acts().as_slice(), [Act::Want(_, 1)]));
}

fn permits(bench: &mut Bench, allowed: Option<WantCovers>) {
    let by = PermitBy::Person;
    bench.told(Told::Permit { request: 1, allowed, by, words: None });
}

#[test]
fn an_agent_whose_tool_ran_unasked_is_ended_and_its_home_hears_why() {
    type Before = fn(&mut Bench);
    let befores: [(&str, Before); 7] = [
        ("no hook asked", |_| {}),
        ("it was refused", |bench| bench.hook(1, "mcp__eileen__report")),
        ("it waits, and the CLI asks nobody", waits),
        ("it waits for a yes", wants),
        ("the person said no", |bench| {
            wants(bench);
            permits(bench, None);
        }),
        ("the turn was interrupted before it", |bench| {
            bench.told(Told::Interrupt);
            bench.hook(1, "Write");
        }),
        ("no turn is under way", |bench| bench.did(done(false, "Done."))),
    ];
    for (what, before) in befores {
        let mut bench = Bench::working();
        bench.did(tool_use(1, "Bash", json!({ "command": UNKNOWN })));
        bench.acts();
        before(&mut bench);
        bench.acts();
        let ((), log) = capture(|| bench.did(result(1, true)));
        let mut acts = bench.acts();
        let tells = Act::Report(AgentEvent::ToolDone { id: words(&used(1)), ok: true });
        assert!(acts.contains(&tells), "{what}: {acts:?}");
        assert_eq!(acts.pop(), Some(Act::Command(WorkerCmd::Cancel)), "{what}");
        assert_eq!(failure(&acts), WHY, "{what}");
        let [line] = log.events.as_slice() else { panic!("{what}: {log:?}") };
        assert_eq!((line.level.as_str(), &line.fields["tool"]), ("ERROR", &json!("Bash")));
        assert!(!format!("{line:?}").contains("frobnicate"), "the log has the input: {line:?}");

        // Nothing runs any more, and it is gone with its session.
        bench.hook(2, "Write");
        assert_eq!(bench.acts(), [Act::Hook(2, false)], "{what}");
        bench.did(WorkerEvent::Exited { code: None });
        assert_eq!(bench.agent.over(), Some(AgentEnd::Stopped), "{what}");
    }

    // Before the first init nothing is let run, so what ran is one of these too.
    let mut bench = Bench::new();
    bench.did(WorkerEvent::Ready { pid: 1 });
    bench.hook(1, "Write");
    bench.acts();
    bench.did(result(1, true));
    let mut acts = bench.acts();
    assert_eq!(acts.pop(), Some(Act::Hook(1, false)), "what still waited has its answer");
    assert_eq!(acts.pop(), Some(Act::Command(WorkerCmd::Cancel)));
    assert_eq!(failure(&acts), WHY);
}

#[test]
fn an_agent_works_on_after_each_result_that_it_may_have() {
    type Before = fn(&mut Bench);
    let befores: [(&str, Before); 7] = [
        ("it needs no yes", |bench| bench.hook(1, "Write")),
        ("the hook's answer had words beside it", |bench| {
            bench.told(Told::Mode(Covered::UntilOff));
            bench.hook(1, "Write");
            assert!(bench.out.beside.is_some(), "it hears of the mode");
        }),
        ("a person said yes", |bench| {
            wants(bench);
            permits(bench, Some(WantCovers::ThisCall));
        }),
        ("the home answered it", |bench| {
            bench.ask(1, "Which one?");
            bench.told(Told::Answer(1, vec!["this one".to_owned()]));
        }),
        ("it was let run before the interrupt", |bench| {
            bench.hook(1, "Write");
            bench.told(Told::Interrupt);
        }),
        ("it outlasts its turn", |bench| {
            bench.hook(1, "Write");
            bench.did(done(false, "Done."));
            bench.message("more");
        }),
        ("the hook came before the session told of it", |bench| {
            bench.hook(1, "Write");
            bench.did(tool_use(1, "Write", Value::Null));
        }),
    ];
    let tells = |ok| Act::Report(AgentEvent::ToolDone { id: words(&used(1)), ok });
    for (what, before) in befores {
        let mut bench = Bench::working();
        before(&mut bench);
        bench.acts();
        bench.did(result(1, true));
        assert_eq!(bench.acts(), [tells(true)], "{what}");
    }
    // The CLI answers a tool that does not exist, or a wrong input, without a hook.
    let mut bench = Bench::working();
    bench.did(tool_use(1, "Frobnicate", Value::Null));
    bench.acts();
    bench.did(result(1, false));
    assert_eq!(bench.acts(), [tells(false)]);
    bench.hook(2, "Write");
    assert_eq!(bench.acts(), [Act::Hook(2, true)]);
}

#[test]
fn each_use_is_let_run_once_and_only_so_many_are_remembered() {
    let unasked = |tool: Option<&str>| Some(Unasked { tool: tool.map(str::to_owned) });
    let mut uses = Uses::default();
    uses.told("a", "Bash");
    uses.told("b", "Write");
    uses.may_run("b".to_owned());
    assert_eq!(uses.done("c", true), unasked(None), "nobody told of that one");
    assert_eq!(uses.done("a", true), unasked(Some("Bash")));
    assert_eq!(uses.done("b", true), None);
    assert_eq!(uses.done("b", true), unasked(None), "that yes was for one");
    uses.may_run("d".to_owned());
    assert_eq!((uses.done("d", false), uses.done("d", true)), (None, unasked(None)));
    for _ in 0..2 {
        uses.may_run("e".to_owned());
    }
    assert_eq!((uses.done("e", true), uses.done("e", true)), (None, unasked(None)));

    let mut uses = Uses::default();
    for number in 0..=MAX_USES as u64 {
        uses.told(&used(number), "Bash");
        uses.may_run(used(number));
    }
    assert_eq!(uses.done(&used(1), true), None);
    assert_eq!(uses.done(&used(0), true), unasked(None));
}
