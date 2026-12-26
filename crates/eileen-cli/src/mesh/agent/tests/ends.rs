//! How an agent ends, by itself or because somebody ends it, and what its home hears of it.

use eileen_contracts::harness::AccountProblem;

use super::*;

#[test]
fn a_session_that_exits_ends_its_agent_with_why() {
    let mut bench = Bench::new();
    bench.message("more");
    bench.hook(1, "Write");
    bench.acts();
    bench.did(WorkerEvent::Exited { code: Some(3) });
    let mut acts = bench.acts();
    assert_eq!(acts.pop(), Some(Act::Hook(1, false)), "what still waited has its answer");
    assert!(failure(&acts).starts_with("Claude did not start (exit code 3)."), "{acts:?}");
    assert_eq!(bench.agent.over(), Some(AgentEnd::NotStarted));

    let mut bench = Bench::new();
    bench.acts();
    bench.did(WorkerEvent::Refused { reason: WorkerRefusal::EileenNotConnected });
    bench.did(WorkerEvent::Exited { code: None });
    let why = "Claude could not go on: the worker could not reach Eileen's tools.";
    assert_eq!(failure(&bench.acts()), why);
    assert_eq!(bench.agent.over(), Some(AgentEnd::NotStarted));

    let mut bench = Bench::working();
    bench.ask(1, "Which one?");
    bench.acts();
    bench.did(WorkerEvent::Exited { code: Some(1) });
    let acts = bench.acts();
    assert_eq!(acts[..2], [refused(1, WITHDRAWN), unanswered(1)]);
    assert_eq!(failure(&acts), "Claude ended in the middle of its turn (exit code 1).");
    assert_eq!(bench.agent.over(), Some(AgentEnd::Exited));

    let mut bench = Bench::working();
    bench.did(WorkerEvent::MemoryLimit { limit_mb: 2048 });
    bench.did(WorkerEvent::Exited { code: None });
    let why = "Claude could not go on: it reached its memory limit of 2048 MB.";
    assert_eq!(failure(&bench.acts()), why);

    let mut bench = Bench::idle();
    bench.did(WorkerEvent::Exited { code: Some(0) });
    assert_eq!((bench.acts(), bench.agent.over()), (vec![], Some(AgentEnd::Exited)));
    bench.message("still there?");
    bench.hook(2, "Write");
    assert_eq!(bench.acts(), [Act::Hook(2, false)], "nothing begins any more");
}

#[test]
fn a_missing_sign_in_ends_the_agent_and_says_what_to_do() {
    // A CLI that nobody signed in to may write no init at all.
    let mut without_init = Bench::new();
    without_init.did(WorkerEvent::Ready { pid: 1 });
    without_init.acts();
    for mut bench in [Bench::working(), without_init] {
        bench.did(WorkerEvent::AuthFailed { message: words("Please run /login") });
        let mut acts = bench.acts();
        assert_eq!(acts.pop(), Some(Act::Command(WorkerCmd::Cancel)));
        assert!(failure(&acts).starts_with("Claude is not signed in on the agent's computer"));
        bench.did(done(true, "Please run /login"));
        assert_eq!((bench.acts(), bench.agent.over()), (vec![], None));
        bench.did(WorkerEvent::Exited { code: None });
        assert_eq!((bench.acts(), bench.agent.over()), (vec![], Some(AgentEnd::SignIn)));
    }
}

#[test]
fn what_is_wrong_with_an_account_is_said_of_the_agents_own_vendor() {
    let codex = || {
        let mut bench = Bench::new();
        bench.agent.route = Route::CODEX;
        bench.acts();
        bench
    };
    let mut bench = codex();
    let reason = WorkerRefusal::Account(AccountProblem::OnHold);
    bench.did(WorkerEvent::Refused { reason });
    bench.did(WorkerEvent::Exited { code: None });
    let why = "Codex could not go on: your Codex account is on hold.";
    assert_eq!(failure(&bench.acts()), why);

    let mut bench = codex();
    bench.did(WorkerEvent::AuthFailed { message: words("401") });
    let mut acts = bench.acts();
    assert_eq!(acts.pop(), Some(Act::Command(WorkerCmd::Cancel)));
    assert!(failure(&acts).starts_with("Codex is not signed in on the agent's computer"));
}

#[test]
fn an_agent_that_is_ended_is_over_when_its_session_is_gone() {
    let mut bench = Bench::working();
    bench.ask(1, "Which one?");
    bench.message("more");
    bench.acts();
    bench.agent.end(AgentEnd::Stopped, bench.now, &mut bench.out);
    bench.agent.end(AgentEnd::Exited, bench.now, &mut bench.out);
    let cancel = Act::Command(WorkerCmd::Cancel);
    assert_eq!(bench.acts(), [cancel, refused(1, WITHDRAWN), unanswered(1)]);
    bench.message("still there?");
    bench.told(Told::Interrupt);
    bench.did(WorkerEvent::Text { delta: words("Yes") });
    bench.did(done(false, "Yes"));
    assert_eq!(bench.acts(), []);
    bench.hook(2, "Write");
    bench.call(3, ASK_USER, json!({"question": "Really?"}));
    assert_eq!(bench.acts(), [Act::Hook(2, false), refused(3, NOT_NOW)]);
    assert_eq!(bench.agent.over(), None);
    bench.did(WorkerEvent::Exited { code: None });
    assert_eq!((bench.acts(), bench.agent.over()), (vec![], Some(AgentEnd::Stopped)));

    // One whose exit never comes does not stay for ever.
    let mut bench = Bench::new();
    bench.hook(1, "Write");
    bench.acts();
    bench.agent.end(AgentEnd::Stopped, bench.now, &mut bench.out);
    assert_eq!(bench.acts(), [Act::Command(WorkerCmd::Cancel), Act::Hook(1, false)]);
    bench.hook(2, "Write");
    assert_eq!(bench.acts(), [Act::Hook(2, false)], "nothing waits for an init any more");
    assert_eq!(bench.agent.due(), Some(GONE_WITHIN));
    bench.pass(GONE_WITHIN);
    assert_eq!(bench.agent.over(), Some(AgentEnd::Stopped));
}
