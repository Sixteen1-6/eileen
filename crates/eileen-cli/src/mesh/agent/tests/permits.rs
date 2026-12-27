//! What an agent has to ask its person for: which calls wait, what the person reads of them, what
//! an answer does, and that every call has one, whatever closes its request.

use eileen_contracts::mesh::{
    MAX_WANT_BYTES, MAX_WANT_ITEMS, PermitBy, PermitEnd, WantCovers, WantNeed, WantReason, WantText,
};
use eileen_core::shell::{self, Line};
use eileen_trace::test_support::capture;

use super::*;
use crate::mesh::agent::permits::{MAX_AGAIN, MAX_ASKS};

/// How long the person has.
const ANSWER_WITHIN: Duration = Duration::from_mins(30);
/// How long the bypass mode has.
pub(super) const MODE_WITHIN: Duration = Duration::from_secs(20);
const TICK: Duration = Duration::from_nanos(1);

/// A line that needs a yes, since Eileen does not know its program.
pub(super) const UNKNOWN: &str = "frobnicate all";

pub(super) const GO_ON: &str = "Do not try the same in another way. Go on without it, or ask with ask_user what \
                     to do instead.";

/// What the agent hears of a call with too many reasons.
pub(super) const SPLIT: &str = "This needs a person's yes and does too many things at once for a \
                                person to judge, so nobody was asked. Split it into several calls.";

/// The input of a line that sends so many files away. Eileen gives a reason for each of them when
/// nothing says where the paths of a line lead, as on a node today.
pub(super) fn sends(files: usize) -> Value {
    let files: Vec<_> = (0..files).map(|file| format!("-T f{file}")).collect();
    json!({ "command": format!("curl {} https://example.com/", files.join(" ")) })
}

/// The session is about to run the shell line in `input`. All its paths are the agent's own.
pub(super) fn shell_use(number: u64, input: Value) -> HookRequest {
    let line = shell::bash(input["command"].as_str().unwrap());
    let marks = line.iter().flat_map(Line::marks);
    let paths = marks.map(|mark| path(&mark.name, PathClass::JobFolder)).collect();
    use_of(number, "Bash", input, paths)
}

/// What the CLI gives `approve` for use `number`, which is one of `tool`.
pub(super) fn asks_for(number: u64, tool: &str, input: &Value) -> Value {
    json!({ "tool_name": tool, "input": input, "tool_use_id": used(number) })
}

/// What the CLI hears about its call for a permission: the input that runs, or why nothing does.
pub(super) fn permission(reply: &str) -> Result<Value, String> {
    let mut reply: Value = serde_json::from_str(reply).unwrap();
    match reply["behavior"].as_str() {
        Some("allow") => Ok(reply["updatedInput"].take()),
        Some("deny") => Err(reply["message"].as_str().unwrap().to_owned()),
        _ => panic!("the CLI knows no such answer: {reply}"),
    }
}

impl Bench {
    pub(super) fn uses(&mut self, hook: HookRequest) {
        self.agent.heard(Heard::Hook(hook), self.now, &mut self.out);
    }

    pub(super) fn runs(&mut self, number: u64, line: &str) {
        self.uses(shell_use(number, json!({ "command": line })));
    }

    pub(super) fn approve(&mut self, number: u64, line: &str) {
        self.call(number, APPROVE, asks_for(number, "Bash", &json!({ "command": line })));
    }

    /// The session wants to run `line` and has to wait. Gives what the person reads.
    pub(super) fn wants(&mut self, number: u64, line: &str) -> Want {
        self.runs(number, line);
        assert_eq!(self.acts(), [Act::Asks(number)], "{line}");
        self.approve(number, line);
        let acts = self.acts();
        let [Act::Want(want, _)] = acts.as_slice() else { panic!("{line}: {acts:?}") };
        want.clone()
    }

    pub(super) fn permit(&mut self, request: u64, allowed: Option<WantCovers>, by: PermitBy) {
        self.told(Told::Permit { request, allowed, by, words: None });
    }

    fn yes(&mut self, request: u64) {
        self.permit(request, Some(WantCovers::ThisCall), PermitBy::Person);
    }

    /// The person lets the same call run again too.
    fn lasting_yes(&mut self, request: u64) {
        self.permit(request, Some(WantCovers::SameCall), PermitBy::Person);
    }

    fn no(&mut self, request: u64) {
        self.permit(request, None, PermitBy::Person);
    }

    /// The answer to the CLI's call `number`, when that is all that happened.
    pub(super) fn answer(&mut self, number: u64) -> Result<Value, String> {
        let acts = self.acts();
        let [Act::Reply(call, reply, true)] = acts.as_slice() else { panic!("{acts:?}") };
        assert_eq!(*call, call_id(number));
        permission(reply)
    }

    pub(super) fn denial(&mut self, number: u64) -> String {
        self.answer(number).expect_err("it was not allowed")
    }
}

#[test]
fn a_call_waits_for_the_persons_yes_and_then_runs_as_it_was_shown() {
    let mut bench = Bench::working();
    let input = json!({ "command": "cargo fetch", "description": "Gets crates", "timeout": 9 });
    bench.uses(shell_use(1, input.clone()));
    assert_eq!(bench.acts(), [Act::Asks(1)]);
    // The model reads this if the CLI asks nobody, so it says that nothing ran.
    let why = "This needs a person's yes, and nobody can give one now. It uses the network: \
               \"cargo fetch\".";
    assert_eq!(bench.out.why, format!("{why} {GO_ON}"));
    assert_eq!(bench.agent.due(), None, "nobody was asked yet");
    bench.pass(TICK);
    bench.call(1, APPROVE, asks_for(1, "Bash", &input));
    let shown = [
        ("command", "cargo fetch"),
        ("the agent says", "Gets crates"),
        ("other settings", "{\"timeout\":9}"),
    ];
    let want = Want {
        tool: words("Bash"),
        folder: words("/there/cwd"),
        shows: shown.map(|(what, text)| WantText { what: words(what), text: words(text) }).into(),
        needs: vec![WantNeed::Yes],
        covers: WantCovers::ThisCall,
        why: vec![WantReason {
            rule: words("network"),
            text: words("It uses the network."),
            about: Some(words("cargo fetch")),
        }],
        waits_s: 1_800,
    };
    assert_eq!(bench.acts(), [Act::Want(want, 1)]);
    assert_eq!(bench.agent.due(), Some(TICK + ANSWER_WITHIN));
    bench.yes(1);
    assert_eq!(bench.answer(1), Ok(input));
    assert_eq!(bench.agent.due(), None);
}

#[test]
fn nobody_is_asked_about_anything_but_a_use_that_was_held_back() {
    let mut bench = Bench::working();
    let input = json!({ "command": UNKNOWN });
    bench.runs(1, UNKNOWN);
    bench.runs(2, "frobnicate one");
    bench.acts();
    let others = [
        asks_for(2, "Bash", &input),
        asks_for(3, "Bash", &input),
        asks_for(1, "Write", &input),
        asks_for(1, "Bash", &json!({ "command": "frobnicate  all" })),
        asks_for(1, "Bash", &json!({ "command": UNKNOWN, "timeout": 1 })),
        json!({ "tool_name": "Bash", "input": input }),
        Value::Null,
    ];
    for args in others {
        let ((), logged) = capture(|| bench.call(9, APPROVE, args.clone()));
        let why = bench.denial(9);
        assert!(why.starts_with("Nobody was asked about this call"), "{args}: {why}");
        let [line] = logged.events.as_slice() else { panic!("{args}: {logged:?}") };
        assert_eq!((line.level.as_str(), &line.fields["in_turn"]), ("WARN", &json!(true)));
        assert!(!format!("{line:?}").contains("frobnicate"), "the log has the input: {line:?}");
    }
    bench.approve(1, UNKNOWN);
    assert!(matches!(bench.acts().as_slice(), [Act::Want(_, 1)]), "that one still waits");
    bench.approve(1, UNKNOWN);
    assert!(bench.denial(1).starts_with("Nobody was asked about this call"), "a use asks once");

    // A tool can have any name that the model gave it. The log has the start, in whole characters.
    let name = format!("a{}", "\u{e9}".repeat(100));
    let ((), logged) = capture(|| bench.call(9, APPROVE, asks_for(9, &name, &Value::Null)));
    let [line] = logged.events.as_slice() else { panic!("{logged:?}") };
    assert_eq!(line.fields["tool"], format!("a{}", "\u{e9}".repeat(63)));
}

#[test]
fn an_answer_is_for_the_one_request_it_names_and_counts_once() {
    let mut bench = Bench::working();
    bench.wants(1, "frobnicate one");
    bench.wants(2, "frobnicate two");
    bench.ask(3, "Which one?");
    assert_eq!(bench.acts(), [asked("Which one?", 3)]);
    for request in [0, 3, 4] {
        bench.yes(request);
        assert_eq!(bench.acts(), [], "no request has the number {request}");
    }
    bench.no(2);
    assert!(bench.denial(2).starts_with("The person said no to this"));
    bench.yes(2);
    assert_eq!(bench.acts(), [], "that one was settled");
    bench.yes(1);
    assert_eq!(bench.answer(1), Ok(json!({ "command": "frobnicate one" })));
}

#[test]
fn whatever_closes_a_request_its_call_has_one_answer_and_the_home_hears_of_it() {
    type Close = fn(&mut Bench);
    let closes: [(&str, Close, bool); 7] = [
        ("its time", |bench| bench.pass(ANSWER_WITHIN), true),
        ("its use", |bench| bench.did(result(1, false)), false),
        ("its turn", |bench| bench.did(done(false, "Done.")), false),
        ("an interrupt", |bench| bench.told(Told::Interrupt), false),
        ("a stop", |bench| bench.agent.end(AgentEnd::Stopped, bench.now, &mut bench.out), false),
        ("the session's exit", |bench| bench.did(WorkerEvent::Exited { code: None }), false),
        (
            "a message too many",
            |bench| (0..=MAX_WAITING).for_each(|_| bench.message("more")),
            false,
        ),
    ];
    for (what, close, expired) in closes {
        let mut bench = Bench::working();
        bench.wants(1, UNKNOWN);
        close(&mut bench);
        let (how, words) = if expired {
            (PermitEnd::Expired, "The person did not answer in time, so this did not run.")
        } else {
            (PermitEnd::Withdrawn, "This was withdrawn before the person answered")
        };
        let acts = bench.acts();
        let at = acts.iter().position(|act| matches!(act, Act::GivesUp(..))).expect(what);
        assert_eq!(acts[at], Act::GivesUp(1, how), "{what}");
        let Act::Reply(call, reply, true) = &acts[at + 1] else { panic!("{what}: {acts:?}") };
        assert_eq!(*call, call_id(1), "{what}");
        assert!(permission(reply).unwrap_err().starts_with(words), "{what}: {reply}");
        bench.yes(1);
        bench.pass(ANSWER_WITHIN);
        let about_it = |act: &&Act| matches!(act, Act::Reply(..) | Act::GivesUp(..));
        assert_eq!(bench.acts().iter().find(about_it), None, "{what}");
    }

    let mut bench = Bench::working();
    bench.wants(1, UNKNOWN);
    bench.pass(ANSWER_WITHIN.saturating_sub(TICK));
    assert_eq!(bench.acts(), []);
    bench.yes(1);
    assert!(bench.answer(1).is_ok(), "all of that time is the person's");

    // Nor does it end by itself. The next look at the clock ends it, and until then an answer counts.
    let mut bench = Bench::working();
    bench.wants(1, UNKNOWN);
    bench.now += ANSWER_WITHIN + TICK;
    bench.yes(1);
    assert!(bench.answer(1).is_ok());
}

#[test]
fn the_request_with_the_least_time_is_closed_first() {
    let mut bench = Bench::working();
    bench.wants(1, UNKNOWN);
    bench.wants(2, "sudo ls");
    bench.wants(3, UNKNOWN);
    for (time, over) in [(MODE_WITHIN, &[2][..]), (ANSWER_WITHIN, &[1, 3])] {
        assert_eq!(bench.agent.due(), Some(time));
        bench.pass(time.saturating_sub(bench.now));
        let mut acts = bench.acts();
        acts.retain(|act| matches!(act, Act::GivesUp(..)));
        let over = over.iter().map(|request| Act::GivesUp(*request, PermitEnd::Expired));
        assert!(acts.iter().cloned().eq(over), "{acts:?}");
    }
    assert_eq!(bench.agent.due(), None);
}

#[test]
fn an_answer_that_came_just_before_the_time_was_over_counts() {
    let of_time = |time: Duration, line: &str| {
        let mut bench = Bench::working();
        bench.wants(1, line);
        bench.out.answered = true;
        bench.pass(time);
        assert_eq!(bench.acts(), [Act::GivesUp(1, PermitEnd::Expired)], "{line}");
        // It is not looked at again and again until the answer is there.
        assert_eq!(bench.agent.due(), None, "{line}");
        bench.pass(time);
        assert_eq!(bench.acts(), [], "{line}");
        bench
    };
    let mut bench = of_time(ANSWER_WITHIN, UNKNOWN);
    bench.yes(1);
    assert!(bench.answer(1).is_ok());
    let mut bench = of_time(MODE_WITHIN, "sudo ls");
    bench.permit(1, Some(WantCovers::ThisCall), PermitBy::Bypass);
    assert!(bench.answer(1).is_ok());
    let mut bench = of_time(ANSWER_WITHIN, UNKNOWN);
    bench.permit(1, None, PermitBy::Person);
    assert!(bench.denial(1).starts_with("The person said no to this"));

    // Nothing waits for one any more once its turn is over, so that closes at once.
    let mut bench = of_time(ANSWER_WITHIN, UNKNOWN);
    bench.did(done(false, "Done."));
    assert!(bench.acts().contains(&Act::GivesUp(1, PermitEnd::Withdrawn)));
    bench.yes(1);
    assert_eq!(bench.acts(), []);
}

#[test]
fn what_a_turn_or_a_use_left_behind_asks_nobody() {
    let leaves: [fn(&mut Bench); 3] = [
        |bench| {
            bench.did(done(false, "Done."));
            bench.message("more");
        },
        |bench| bench.told(Told::Interrupt),
        |bench| bench.did(result(1, false)),
    ];
    for leave in leaves {
        let mut bench = Bench::working();
        bench.runs(1, UNKNOWN);
        leave(&mut bench);
        bench.acts();
        bench.approve(1, UNKNOWN);
        assert!(bench.denial(1).starts_with("Nobody was asked about this call"));
    }
}

#[test]
fn a_yes_to_a_build_holds_for_the_same_one_until_the_agent_ends() {
    let mut bench = Bench::working();
    let want = bench.wants(1, "cargo test");
    assert_eq!((want.covers, want.why.len()), (WantCovers::SameCall, 1));
    bench.no(1);
    bench.denial(1);
    bench.wants(2, "cargo test");
    bench.lasting_yes(2);
    assert!(bench.answer(2).is_ok());
    bench.did(done(false, "Done."));
    bench.message("more");
    bench.acts();
    let same = [
        json!({ "command": "cargo test" }),
        json!({ "command": "cargo test", "description": "Tests it" }),
        json!({ "command": "cargo test", "description": "Tests it again" }),
    ];
    for (number, input) in (3..).zip(same) {
        bench.uses(shell_use(number, input));
        assert_eq!(bench.acts(), [Act::Hook(number, true)], "in a later turn too");
    }
    let others = [
        json!({ "command": "cargo  test" }),
        json!({ "command": "cargo test " }),
        json!({ "command": "cargo test --all" }),
        json!({ "command": "cargo test", "timeout": 1 }),
        json!({ "command": "cargo test", "run_in_background": true }),
        json!({ "command": "cargo test", "description": 1 }),
        json!({ "command": "cargo test", "the agent says": "Tests it" }),
    ];
    for (number, input) in (6..).zip(others) {
        bench.uses(shell_use(number, input.clone()));
        assert_eq!(bench.acts(), [Act::Asks(number)], "{input} is another call");
    }
    Bench::working().wants(1, "cargo test");

    // Only so many are remembered.
    let mut bench = Bench::working();
    let line = |number| format!("cargo test t{number}");
    for number in 1..=MAX_AGAIN as u64 + 1 {
        bench.wants(number, &line(number));
        bench.lasting_yes(number);
        bench.acts();
    }
    bench.runs(100, &line(MAX_AGAIN as u64));
    bench.runs(101, &line(MAX_AGAIN as u64 + 1));
    assert_eq!(bench.acts(), [Act::Hook(100, true), Act::Asks(101)]);

    // What ended before the agent did takes no place of what comes after it.
    bench.uses(hook(102, "Read", PathClass::Toolchain));
    bench.acts();
    bench.wants(103, "cargo test");
    bench.lasting_yes(MAX_AGAIN as u64 + 2);
    bench.acts();
    bench.runs(104, "cargo test");
    assert_eq!(bench.acts(), [Act::Hook(104, true)]);
}

/// A build runs what the agent wrote, and that could send out what the agent has read since.
#[test]
fn a_yes_that_was_to_last_ends_once_the_agent_may_have_read_what_is_not_its_own() {
    type Reads = fn(&mut Bench);
    let reads: [(&str, Reads); 2] = [
        ("one that needs nobody's yes", |bench| {
            bench.uses(hook(9, "Read", PathClass::Toolchain));
            assert_eq!(bench.acts(), [Act::Hook(9, true)]);
        }),
        ("one that a person allowed", |bench| {
            bench.uses(hook(9, "Read", PathClass::Elsewhere));
            bench.call(9, APPROVE, asks_for(9, "Read", &json!({ "file_path": "a.rs" })));
            assert!(matches!(bench.acts().as_slice(), [Act::Asks(9), Act::Want(_, 2)]));
            bench.yes(2);
            assert!(bench.answer(9).is_ok());
        }),
    ];
    let says = "The agent may have read something outside its folder before, and could pass it on.";
    let says = WantReason { rule: words("has_read"), text: words(says), about: None };
    for (what, read) in reads {
        let mut bench = Bench::working();
        let before = bench.wants(1, "cargo test");
        bench.lasting_yes(1);
        bench.acts();
        bench.runs(2, "cargo test");
        assert_eq!(bench.acts(), [Act::Hook(2, true)], "{what}");
        read(&mut bench);
        let after = bench.wants(3, "cargo test");
        assert_eq!((after.covers, after.why.len()), (WantCovers::SameCall, 2), "{what}");
        assert_eq!((&after.why[0], &after.why[1]), (&before.why[0], &says), "{what}");
        bench.lasting_yes(bench.out.asked);
        bench.acts();
        bench.uses(hook(4, "Read", PathClass::Toolchain));
        bench.runs(5, "cargo test");
        let both = [Act::Hook(4, true), Act::Hook(5, true)];
        assert_eq!(bench.acts(), both, "{what}: the person knew this time");
    }

    // One that was on its way when the agent read it does not last either.
    let mut bench = Bench::working();
    bench.wants(1, "cargo test");
    bench.uses(hook(2, "Read", PathClass::Toolchain));
    bench.acts();
    bench.lasting_yes(1);
    assert!(bench.answer(1).is_ok());
    bench.runs(3, "cargo test");
    assert_eq!(bench.acts(), [Act::Asks(3)]);
}

/// One that is left out may be the one that matters.
#[test]
fn a_person_reads_every_reason_or_nobody_is_asked() {
    let mut bench = Bench::working();
    // Its folder, the option, the address and that it uses the network are reasons too.
    let most = MAX_WANT_ITEMS - 4;
    let input = sends(most);
    bench.uses(use_of(1, "Bash", input.clone(), vec![]));
    bench.call(1, APPROVE, asks_for(1, "Bash", &input));
    let acts = bench.acts();
    let [Act::Asks(1), Act::Want(want, 1)] = acts.as_slice() else { panic!("{acts:?}") };
    let mut rules: Vec<_> = want.why.iter().map(|why| &**why.rule.get()).collect();
    assert_eq!(rules.len(), MAX_WANT_ITEMS);
    rules.dedup();
    assert_eq!(rules, ["unplaced", "network"]);

    bench.uses(use_of(2, "Bash", sends(most + 1), vec![]));
    assert_eq!(bench.acts(), [Act::Hook(2, false)]);
    assert_eq!(bench.out.why, SPLIT);
    // Smaller pieces would not help one that no yes allows, so that hears why.
    let line = sends(MAX_WANT_ITEMS)["command"].as_str().unwrap().replace("curl", "sudo curl");
    bench.uses(use_of(3, "Bash", json!({ "command": line }), vec![]));
    assert_eq!(bench.acts(), [Act::Hook(3, false)]);
    let why = &bench.out.why;
    assert!(why.starts_with("An agent may not do this. It takes the rights of another"), "{why}");
    assert!(why.ends_with(&format!("more. {GO_ON}")), "{why}");
}

/// The mode's yes to a build must not outlive the mode.
#[test]
fn a_build_that_was_allowed_once_asks_again() {
    for by in [PermitBy::Bypass, PermitBy::Person] {
        let mut bench = Bench::working();
        for number in 1..=3 {
            let want = bench.wants(number, "cargo test");
            assert_eq!(want.covers, WantCovers::SameCall, "a person may say more");
            bench.permit(number, Some(WantCovers::ThisCall), by);
            assert!(bench.answer(number).is_ok(), "{by:?}");
        }
    }
}

/// What it did when the person let it run again is not what it does now.
#[test]
fn a_build_that_does_more_by_now_asks_again() {
    let mut bench = Bench::working();
    let builds = |number, class| {
        let input = json!({ "command": "cargo test > log.txt" });
        let marks = shell::bash("cargo test > log.txt").unwrap().marks();
        let paths = marks.iter().map(|mark| path(&mark.name, class)).collect();
        use_of(number, "Bash", input, paths)
    };
    let asks = asks_for(1, "Bash", &json!({ "command": "cargo test > log.txt" }));
    bench.uses(builds(1, PathClass::JobFolder));
    bench.call(1, APPROVE, asks);
    bench.lasting_yes(1);
    bench.acts();
    bench.uses(builds(2, PathClass::JobFolder));
    bench.uses(builds(3, PathClass::Elsewhere));
    assert_eq!(bench.acts(), [Act::Hook(2, true), Act::Asks(3)]);

    let more = Bench::working().wants(1, "cargo test && cargo fetch");
    assert_eq!(more.covers, WantCovers::ThisCall, "that does more than to run the project");
}

#[test]
fn every_shell_line_asks_where_the_cli_may_read_it_in_its_own_way() {
    let old = Place { reads_as_judged: false, ..place() };
    let mut bench = Bench::working_on(Begin { place: old, ..begin() }, None);
    let rules = |want: &Want| -> Vec<String> {
        want.why.iter().map(|why| why.rule.get().clone()).collect()
    };
    let want = bench.wants(1, "ls");
    assert_eq!((&*want.needs, want.waits_s), (&[WantNeed::Yes][..], 1_800));
    assert_eq!(rules(&want), ["old_cli"]);

    // Even one that a person could let run again, and one that no yes allows.
    let build = bench.wants(2, "cargo test");
    assert_eq!((build.covers, rules(&build).len()), (WantCovers::ThisCall, 2));
    assert_eq!(bench.wants(3, "sudo ls").needs, [WantNeed::Bypass]);

    // Its own tools have no such line.
    bench.hook(4, "Read");
    assert_eq!(bench.acts(), [Act::Hook(4, true)]);
    let mut bench = Bench::working();
    bench.runs(1, "ls");
    assert_eq!(bench.acts(), [Act::Hook(1, true)], "a later one leaves it to the shell");
}

/// The rule knows by itself where the home folder and Eileen's files are.
#[test]
fn what_wipes_takes_the_finger_each_time() {
    let never = Some(WantCovers::ThisCall);
    for (line, needs, by) in [
        ("rm -rf ~", vec![WantNeed::Finger], PermitBy::Person),
        ("rm -rf $MINE", vec![WantNeed::Finger], PermitBy::Person),
        ("sudo rm -rf /", vec![WantNeed::Bypass, WantNeed::Finger], PermitBy::Bypass),
    ] {
        let mut bench = Bench::working();
        for number in 1..=2 {
            let want = bench.wants(number, line);
            assert_eq!((&want.needs, want.waits_s), (&needs, 1_800), "{line}: a person reads it");
            assert_eq!(want.covers, WantCovers::ThisCall, "{line}");
            assert_eq!(want.why[0].rule, words("wipe"), "{line}: that matters most");
            bench.permit(number, never, by);
            assert!(bench.answer(number).is_ok(), "{line}");
        }
        // The person was asked, whatever it takes.
        bench.wants(3, line);
        bench.pass(ANSWER_WITHIN);
        let acts = bench.acts();
        let Some(Act::Reply(_, reply, true)) = acts.last() else { panic!("{line}: {acts:?}") };
        let said = permission(reply).unwrap_err();
        assert!(said.starts_with("The person did not answer in time"), "{line}: {said}");
    }

    // One that wipes only by accident has a better way to be written.
    let mut bench = Bench::working();
    bench.out.cannot = Some(CannotAsk::Nobody);
    bench.runs(1, "rm -rf \"$DIR\"/*");
    bench.acts();
    let instead = "To go on without the person's finger, write the path out, or ${NAME:?} in place of \
                   the variable.";
    assert!(bench.out.why.ends_with(instead), "{}", bench.out.why);
    // One that is sure has none, and what is refused anyway needs none.
    for (number, line) in [(2, "rm -rf ~"), (3, "sudo rm -rf /")] {
        bench.runs(number, line);
        bench.acts();
        assert!(bench.out.why.ends_with(GO_ON), "{line}: {}", bench.out.why);
    }
}

#[test]
fn nobody_is_asked_about_a_line_that_can_be_written_better() {
    let mut bench = Bench::working();
    for (number, line, better) in [
        (1, "cd src && ls", "Write `cd ./x` for `cd x`"),
        (2, "git checkout main", "Write `git switch` for a branch"),
        (3, "make V=1", "Write `'a=b'` for `a=b`"),
    ] {
        bench.runs(number, line);
        assert_eq!(bench.acts(), [Act::Hook(number, false)], "{line}");
        let why = &bench.out.why;
        assert!(why.starts_with("This did not run, and nobody was asked about it. "), "{why}");
        assert!(why.contains(better), "{line}: {why}");
    }
    // That would not help one that is refused anyway.
    assert_eq!(bench.wants(4, "cd src && sudo ls").needs, [WantNeed::Bypass]);
}

#[test]
fn what_no_yes_allows_is_for_the_bypass_mode_alone() {
    let never =
        format!("An agent may not do this. It takes the rights of another user: \"sudo\". {GO_ON}");
    let mut bench = Bench::working();
    let want = bench.wants(1, "sudo ls");
    assert_eq!((want.needs, want.waits_s), (vec![WantNeed::Bypass], 20));
    bench.permit(1, Some(WantCovers::ThisCall), PermitBy::Bypass);
    assert_eq!(bench.answer(1), Ok(json!({ "command": "sudo ls" })));

    bench.wants(2, "sudo ls");
    bench.pass(MODE_WITHIN.saturating_sub(TICK));
    assert_eq!(bench.acts(), []);
    bench.pass(TICK);
    let acts = bench.acts();
    let [Act::GivesUp(2, PermitEnd::Expired), Act::Reply(_, reply, true)] = acts.as_slice() else {
        panic!("{acts:?}")
    };
    assert_eq!(permission(reply), Err(never.clone()));

    // A home without that mode, or without any permission, cannot be asked.
    for cannot in [CannotAsk::NoBypass, CannotAsk::Nobody, CannotAsk::TooLong] {
        bench.out.cannot = Some(cannot);
        bench.runs(3, "sudo ls");
        bench.acts();
        bench.approve(3, "sudo ls");
        assert_eq!(bench.denial(3), never, "{cannot:?}");
    }

    // Nothing opens what is Eileen's own.
    bench.uses(hook(4, "Read", PathClass::EileenData));
    assert_eq!(bench.acts(), [Act::Hook(4, false)]);
    let why = "An agent may not do this. It uses Eileen's own files: \"somewhere\".";
    assert_eq!(bench.out.why, format!("{why} {GO_ON}"));
    // Nor what the line says of them where nobody has looked its paths up, nor its programs.
    for (number, line) in [
        (5, "cat ~/.eileen/settings.toml | frobnicate"),
        (6, "frobnicate \"$MINE/.eileen\""),
        (7, "cp ./mine /opt/eileen/eileen"),
        (8, "sudo cat ~/.eileen/mesh/roster.json"),
    ] {
        bench.uses(use_of(number, "Bash", json!({ "command": line }), vec![]));
        assert_eq!(bench.acts(), [Act::Hook(number, false)], "{line}");
        let why = &bench.out.why;
        let start = "An agent may not do this. It uses Eileen's own files. ";
        assert!(why.starts_with(start) && why.ends_with(GO_ON), "{line}: {why}");
    }
}

#[test]
fn a_no_tells_the_agent_what_to_do_instead() {
    let denied = |by, words: Option<&str>| {
        let mut bench = Bench::working();
        bench.wants(1, UNKNOWN);
        let words = words.map(str::to_owned);
        bench.told(Told::Permit { request: 1, allowed: None, by, words });
        bench.denial(1)
    };
    let no = format!("The person said no to this, so it did not run. {GO_ON}");
    assert_eq!(denied(PermitBy::Person, None), no);
    let with_words = denied(PermitBy::Person, Some("Use the copy."));
    assert_eq!(with_words, format!("{no} They say: Use the copy."));
    let nobody = format!(
        "This needs a person's yes, and nobody can give one now. Eileen does not know this \
         command: \"frobnicate all\". {GO_ON}"
    );
    let by_itself = denied(PermitBy::Rule, Some("It asked too often."));
    assert_eq!(by_itself, format!("{nobody} The computer you work for says: It asked too often."));

    let cannot = |why| {
        let mut bench = Bench::working();
        bench.out.cannot = Some(why);
        bench.runs(1, UNKNOWN);
        bench.acts();
        bench.approve(1, UNKNOWN);
        bench.denial(1)
    };
    assert_eq!(cannot(CannotAsk::Nobody), nobody);
    assert!(cannot(CannotAsk::TooLong).contains("too long for a person to read"));
    assert!(cannot(CannotAsk::TooMany).starts_with("Too many of your calls wait"));
    assert!(cannot(CannotAsk::Ended).starts_with("This was withdrawn"));
}

#[test]
fn a_call_that_is_too_long_for_a_person_is_refused_at_once() {
    let mut bench = Bench::working();
    let write = |number, length, class| {
        let input = json!({ "file_path": "a", "content": "x".repeat(length) });
        use_of(number, "Write", input, vec![path("file_path", class)])
    };
    bench.uses(write(1, MAX_WANT_BYTES, PathClass::Elsewhere));
    assert_eq!(bench.acts(), [Act::Hook(1, false)]);
    assert!(bench.out.why.contains("too long for a person to read"), "{}", bench.out.why);
    bench.uses(write(2, MAX_WANT_BYTES / 2, PathClass::Elsewhere));
    bench.uses(write(3, MAX_WANT_BYTES, PathClass::JobFolder));
    assert_eq!(bench.acts(), [Act::Asks(2), Act::Hook(3, true)], "nobody has to read that one");

    // Smaller steps would not help one that no yes allows, so that hears why.
    let input = json!({ "command": "sudo ls", "description": "x".repeat(MAX_WANT_BYTES) });
    bench.uses(shell_use(4, input));
    assert_eq!(bench.acts(), [Act::Hook(4, false)]);
    let why = "An agent may not do this. It takes the rights of another user: \"sudo\".";
    assert_eq!(bench.out.why, format!("{why} {GO_ON}"));
}

#[test]
fn only_so_many_calls_wait_at_once_and_none_twice() {
    let mut bench = Bench::working();
    let all = MAX_ASKS as u64;
    bench.wants(1, UNKNOWN);
    for number in 2..=all {
        bench.runs(number, UNKNOWN);
        assert_eq!(bench.acts(), [Act::Asks(number)]);
    }
    bench.runs(all + 1, UNKNOWN);
    assert_eq!(bench.acts(), [Act::Hook(all + 1, false)]);
    assert!(bench.out.why.starts_with("Too many of your calls wait"), "{}", bench.out.why);
    bench.yes(1);
    bench.acts();
    bench.runs(all + 2, UNKNOWN);
    assert_eq!(bench.acts(), [Act::Asks(all + 2)], "there is room again");

    let mut bench = Bench::working();
    bench.runs(1, UNKNOWN);
    bench.acts();
    bench.wants(2, UNKNOWN);
    for number in [1, 2] {
        bench.acts();
        bench.runs(number, UNKNOWN);
        assert_eq!(bench.acts(), [Act::Hook(number, false)]);
        assert!(bench.out.why.contains("waits for a person's yes already"), "{}", bench.out.why);
    }
}

#[test]
fn what_an_agent_read_outside_its_folder_counts_once_that_ran() {
    let fetch = |number| {
        let input = json!({ "url": "https://example.com/", "prompt": "What is it?" });
        use_of(number, "WebFetch", input, vec![])
    };
    let mut bench = Bench::working();
    let reads = |bench: &mut Bench, number| {
        bench.uses(hook(number, "Read", PathClass::Elsewhere));
        bench.call(number, APPROVE, asks_for(number, "Read", &json!({ "file_path": "a.rs" })));
        bench.acts();
    };
    reads(&mut bench, 1);
    bench.no(1);
    bench.acts();
    bench.uses(fetch(2));
    assert_eq!(bench.acts(), [Act::Hook(2, true)], "it read nothing");
    reads(&mut bench, 3);
    bench.yes(2);
    bench.acts();
    bench.uses(fetch(4));
    let input = json!({ "url": "https://example.com/", "prompt": "What is it?" });
    bench.call(4, APPROVE, asks_for(4, "WebFetch", &input));
    let acts = bench.acts();
    let [Act::Asks(4), Act::Want(want, _)] = acts.as_slice() else { panic!("{acts:?}") };
    let rules: Vec<_> = want.why.iter().map(|why| &**why.rule.get()).collect();
    assert_eq!(rules, ["web_after_private"], "that says it already");

    // One that needs nobody's yes counts too.
    let mut bench = Bench::working();
    bench.uses(hook(1, "Read", PathClass::Toolchain));
    bench.uses(fetch(2));
    assert_eq!(bench.acts(), [Act::Hook(1, true), Act::Asks(2)]);
}
