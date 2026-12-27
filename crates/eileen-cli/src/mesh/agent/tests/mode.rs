//! The bypass mode as one agent has it: when its model hears of the mode, whether its session is in
//! the CLI's own bypass, and what becomes of a call that only the mode allows. The words themselves
//! are tested beside them.

use eileen_contracts::mesh::{
    MAX_WANT_BYTES, MAX_WANT_ITEMS, PermitBy, PermitEnd, WantCovers, WantNeed, WantReason,
};

use super::permits::{GO_ON, SPLIT, UNKNOWN, asks_for, permission, sends, shell_use};
use super::*;
use crate::mesh::agent::permits::{MAX_ASKS, MAX_PASSED};

const HOUR: Covered = Covered::For(Duration::from_hours(1));
const BEGINS: &str = "has turned on the bypass mode for you, for 1 hour from now.";
const IS_OVER: &str = "the bypass mode is over.";

const fn set_bypass(on: bool) -> Act {
    Act::Command(WorkerCmd::SetBypass { on })
}

impl Bench {
    /// An agent at work whose session started under the mode.
    fn covered() -> Self {
        Self::working_on(begin(), Some(HOUR))
    }

    /// The home says so of the mode, and so it is when the agent looks.
    pub(super) fn mode(&mut self, covered: Covered) {
        self.out.mode = Some(covered);
        self.told(Told::Mode(covered));
    }

    /// The session uses a tool that needs nobody's yes. Gives what its model reads beside the result,
    /// which comes if it `ends`.
    fn hears(&mut self, number: u64, ends: bool) -> String {
        self.hook(number, "Write");
        assert_eq!(self.acts(), [Act::Hook(number, true)]);
        if ends {
            self.result(number, true);
        }
        self.out.beside.take().unwrap_or_default()
    }

    fn result(&mut self, number: u64, ok: bool) {
        self.did(result(number, ok));
        self.acts();
    }
}

#[test]
fn an_agent_that_starts_under_the_mode_is_in_the_clis_bypass_and_hears_so_with_its_task() {
    let mut bench = Bench::of(begin(), Some(HOUR));
    let started = SessionSpec { bypass: true, ..spec() };
    assert_eq!(bench.acts(), [Act::Command(WorkerCmd::Start(Box::new(started)))]);
    bench.did(WorkerEvent::Ready { pid: 1 });
    let acts = bench.acts();
    let [Act::Command(WorkerCmd::Bind(task))] = acts.as_slice() else { panic!("{acts:?}") };
    assert!(task.task.contains(BEGINS) && task.task.ends_with("\n\nfix the test"), "{task:?}");
    bench.did(init());
    bench.acts();
    assert_eq!(bench.hears(1, true), "", "it knows that by now");

    bench.mode(Covered::No);
    assert_eq!(bench.acts(), [set_bypass(false)]);
    assert!(bench.hears(2, true).contains(IS_OVER));
    bench.mode(HOUR);
    assert_eq!(bench.acts(), [set_bypass(true)]);
    let again = bench.hears(3, true);
    assert!(again.contains(BEGINS) && !again.contains("Claude Code"), "{again}");
}

#[test]
fn a_session_that_was_there_before_the_mode_goes_on_as_it_was() {
    let mut bench = Bench::working();
    bench.mode(HOUR);
    assert_eq!(bench.acts(), [], "it cannot enter the CLI's bypass");
    let words = bench.hears(1, true);
    assert!(
        words.contains(BEGINS) && words.contains("Claude Code itself still refuses"),
        "{words}"
    );
    bench.mode(Covered::No);
    assert_eq!(bench.acts(), []);
    assert!(bench.hears(2, true).contains(IS_OVER));
}

#[test]
fn the_model_hears_of_the_mode_beside_its_next_call_whatever_becomes_of_that() {
    let mut bench = Bench::working();
    bench.mode(HOUR);
    bench.runs(1, UNKNOWN);
    assert_eq!(bench.acts(), [Act::Asks(1)]);
    assert!(bench.out.beside.take().unwrap().contains(BEGINS));
    assert!(!bench.out.why.contains("bypass"), "nor does the CLI show it as a reason");
    bench.result(1, false);
    assert_eq!(bench.hears(2, true), "");

    bench.mode(Covered::No);
    bench.hook(3, "mcp__eileen__report");
    assert_eq!(bench.acts(), [Act::Hook(3, false)]);
    assert!(bench.out.why.starts_with(NO_TOOL) && bench.out.why.contains(IS_OVER));

    // In no turn it reads nothing, not even why.
    bench.did(done(false, "Done."));
    bench.mode(HOUR);
    bench.acts();
    bench.hook(4, "Write");
    assert_eq!((bench.acts(), &*bench.out.why), (vec![Act::Hook(4, false)], NO_TURN));
    bench.message("more");
    let acts = bench.acts();
    let [Act::Command(WorkerCmd::Prompt { text })] = acts.as_slice() else { panic!("{acts:?}") };
    assert!(text.contains(BEGINS) && text.ends_with("\n\nmore"), "{text}");
    assert_eq!(bench.hears(5, true), "");
}

#[test]
fn what_an_interrupt_may_have_lost_is_said_again() {
    let mut bench = Bench::working();
    bench.mode(HOUR);
    assert!(bench.hears(1, false).contains(BEGINS));
    bench.told(Told::Interrupt);
    // The CLI still gives the use a result, which says that it was interrupted.
    bench.result(1, false);
    bench.did(done(true, "[a diagnostic]"));
    bench.message("more");
    let Some(Act::Command(WorkerCmd::Prompt { text })) = bench.acts().pop() else { panic!() };
    assert!(text.contains(BEGINS), "{text}");

    // A turn can end without the result too.
    let mut bench = Bench::working();
    bench.mode(HOUR);
    bench.hears(1, false);
    bench.did(done(true, "It broke."));
    bench.acts();
    bench.message("more");
    let acts = bench.acts();
    let [Act::Command(WorkerCmd::Prompt { text })] = acts.as_slice() else { panic!("{acts:?}") };
    assert!(text.contains(BEGINS), "{text}");
}

/// The host does not say that a mode which goes on was given more time.
#[test]
fn the_model_hears_how_long_the_mode_lasts_by_then() {
    let mut bench = Bench::idle();
    bench.mode(Covered::For(Duration::from_mins(1)));
    bench.out.mode = Some(HOUR);
    bench.message("more");
    let acts = bench.acts();
    let [Act::Command(WorkerCmd::Prompt { text })] = acts.as_slice() else { panic!("{acts:?}") };
    assert!(text.contains(BEGINS), "{text}");

    // It is on again this moment, and the host is about to say so.
    let mut bench = Bench::covered();
    bench.did(done(false, "Done."));
    bench.mode(Covered::No);
    bench.acts();
    bench.out.mode = Some(HOUR);
    bench.message("more");
    assert_eq!(bench.acts(), [set_bypass(true), prompt("more")], "it knows what holds");
    bench.told(Told::Mode(HOUR));
    assert_eq!(bench.acts(), [], "that was no news");
}

#[test]
fn what_the_cli_asks_for_by_itself_in_its_bypass_is_for_the_mode_alone() {
    let input = json!({ "command": "ls", "description": "Lists" });
    let ask = |bench: &mut Bench, number| {
        bench.uses(shell_use(number, input.clone()));
        assert_eq!(bench.acts(), [Act::Hook(number, true)], "Eileen lets it run");
        bench.call(number, APPROVE, asks_for(number, "Bash", &input));
    };
    let mut bench = Bench::covered();
    ask(&mut bench, 1);
    let acts = bench.acts();
    let [Act::Want(want, 1)] = acts.as_slice() else { panic!("{acts:?}") };
    let shown: Vec<_> = want.shows.iter().map(|part| part.text.get().as_str()).collect();
    assert_eq!((shown, want.folder.get().as_str()), (vec!["ls", "Lists"], "/there/cwd"));
    assert_eq!((&*want.needs, want.waits_s), (&[WantNeed::Bypass][..], 20));
    let why = "Claude Code itself asks before it does this.";
    let reason = WantReason { rule: words("cli_asks"), text: words(why), about: None };
    assert_eq!((&*want.why, want.covers), (&[reason][..], WantCovers::ThisCall));
    bench.permit(1, Some(WantCovers::ThisCall), PermitBy::Bypass);
    assert_eq!(bench.answer(1).as_ref(), Ok(&input));
    bench.call(1, APPROVE, asks_for(1, "Bash", &input));
    assert!(bench.denial(1).starts_with("Nobody was asked about this call"), "a use asks once");
    bench.result(1, true);

    // The mode is over by then.
    ask(&mut bench, 2);
    bench.acts();
    bench.permit(2, None, PermitBy::Bypass);
    assert_eq!(bench.denial(2), format!("An agent may not do this. {why} {GO_ON}"));

    // What was not judged as it is now is another call, and so is one that has its result.
    bench.runs(3, "ls");
    bench.acts();
    bench.approve(3, "ls -a");
    assert!(bench.denial(3).starts_with("Nobody was asked about this call"));
    bench.result(3, true);
    bench.approve(3, "ls");
    assert!(bench.denial(3).starts_with("Nobody was asked about this call"));

    // Outside its bypass the CLI asks for nothing by itself.
    let mut bench = Bench::working();
    ask(&mut bench, 1);
    assert!(bench.denial(1).starts_with("Nobody was asked about this call"));
}

#[test]
fn only_the_latest_calls_wait_for_what_the_cli_may_ask_and_not_too_many_at_once() {
    let mut bench = Bench::covered();
    for number in 0..=MAX_PASSED as u64 {
        bench.runs(number, "ls");
    }
    bench.acts();
    bench.approve(0, "ls");
    assert!(bench.denial(0).starts_with("Nobody was asked about this call"));
    for number in 1..=MAX_ASKS as u64 {
        bench.approve(number, "ls");
        assert!(matches!(bench.acts().as_slice(), [Act::Want(_, asked)] if *asked == number));
    }
    bench.approve(MAX_PASSED as u64, "ls");
    assert!(bench.denial(MAX_PASSED as u64).starts_with("Too many of your calls wait"));

    // What an earlier turn let run is over with that.
    let mut bench = Bench::covered();
    bench.runs(1, "ls");
    bench.did(done(false, "Done."));
    bench.message("more");
    bench.acts();
    bench.approve(1, "ls");
    assert!(bench.denial(1).starts_with("Nobody was asked about this call"));

    // One that nobody can be asked about still runs, unless the CLI asks.
    let mut bench = Bench::covered();
    let long = json!({ "file_path": "a", "content": "x".repeat(MAX_WANT_BYTES) });
    bench.uses(use_of(1, "Write", long.clone(), vec![path("file_path", PathClass::JobFolder)]));
    assert_eq!(bench.acts(), [Act::Hook(1, true)]);
    bench.call(1, APPROVE, asks_for(1, "Write", &long));
    assert!(bench.denial(1).starts_with("Nobody was asked about this call"));
}

/// The mode does not give it.
#[test]
fn a_wipe_takes_the_finger_in_the_mode_too_each_time() {
    let wipes = [
        ("rm -rf ~", vec![WantNeed::Finger]),
        ("sudo rm -rf /", vec![WantNeed::Bypass, WantNeed::Finger]),
    ];
    for (line, needs) in wipes {
        let mut bench = Bench::covered();
        for number in 1..=2 {
            let input = json!({ "command": line });
            bench.uses(use_of(number, "Bash", input.clone(), vec![]));
            bench.call(number, APPROVE, asks_for(number, "Bash", &input));
            let acts = bench.acts();
            let [Act::Asks(_), Act::Want(want, asked)] = acts.as_slice() else {
                panic!("{line}: {acts:?}")
            };
            assert_eq!((&want.needs, *asked), (&needs, number), "{line}");
            assert_eq!((want.covers, want.waits_s), (WantCovers::ThisCall, 1_800), "{line}");
            bench.permit(number, Some(WantCovers::ThisCall), PermitBy::Person);
            assert_eq!(bench.answer(number), Ok(input), "{line}");
        }
    }
}

/// There is no person to spare.
#[test]
fn what_can_be_written_better_runs_in_the_mode_as_it_is() {
    for (mode, runs) in [(None, false), (Some(HOUR), true)] {
        let mut bench = Bench::working_on(begin(), mode);
        bench.runs(1, "git checkout main");
        let hook = if runs { Act::Asks(1) } else { Act::Hook(1, false) };
        assert_eq!(bench.acts(), [hook], "{}", bench.out.why);
    }
}

/// Nobody judges by its reasons there, of which a request cannot hold all.
#[test]
fn what_is_too_much_for_a_person_is_for_the_mode_alone() {
    let input = sends(MAX_WANT_ITEMS);
    let mut bench = Bench::working();
    bench.mode(HOUR);
    bench.uses(use_of(1, "Bash", input.clone(), vec![]));
    bench.call(1, APPROVE, asks_for(1, "Bash", &input));
    let acts = bench.acts();
    let [Act::Asks(1), Act::Want(want, 1)] = acts.as_slice() else { panic!("{acts:?}") };
    assert_eq!((&*want.needs, want.waits_s), (&[WantNeed::Bypass][..], 20));
    assert_eq!(want.shows[0].text, words(input["command"].as_str().unwrap()), "the whole call");
    // The mode is over by then, and the agent can still do it in smaller steps.
    bench.permit(1, None, PermitBy::Bypass);
    assert_eq!(bench.denial(1), SPLIT);
}

/// A yes to it would hold no answer, and nobody would see the question.
#[test]
fn the_clis_own_question_is_refused_and_the_model_hears_of_ask_user() {
    let input = json!({ "questions": [{ "question": "Which one?" }] });
    for mut bench in [Bench::covered(), Bench::working()] {
        bench.uses(use_of(1, "AskUserQuestion", input.clone(), vec![]));
        assert_eq!(bench.acts(), [Act::Hook(1, false)]);
        assert!(bench.out.why.contains("ask_user"), "{}", bench.out.why);
        bench.call(1, APPROVE, asks_for(1, "AskUserQuestion", &input));
        assert!(bench.denial(1).contains("ask_user"));
    }
}

#[test]
fn a_call_that_the_mode_allows_and_that_does_not_run_says_what_stood_in_its_way() {
    // Its home cannot be reached, so no yes comes.
    let expires = |line, mode| {
        let mut bench = Bench::working();
        bench.mode(mode);
        let want = bench.wants(1, line);
        bench.pass(Duration::from_secs(want.waits_s.into()));
        let acts = bench.acts();
        let [Act::GivesUp(1, PermitEnd::Expired), Act::Reply(_, reply, true)] = acts.as_slice()
        else {
            panic!("{acts:?}")
        };
        permission(reply).unwrap_err()
    };
    let out_of_reach = "may be out of reach";
    let unanswered = "The person did not answer in time";
    for (line, mode, says) in [
        ("sudo ls", HOUR, out_of_reach),
        ("frobnicate all", HOUR, out_of_reach),
        ("sudo ls", Covered::No, "An agent may not do this."),
        ("frobnicate all", Covered::No, unanswered),
        // The person was asked about these.
        ("rm -rf ~", HOUR, unanswered),
        ("sudo rm -rf /", HOUR, unanswered),
    ] {
        let hears = expires(line, mode);
        assert!(hears.contains(says), "{line} with {mode:?}: {hears}");
    }

    // It is too long to ask for, as is seen at once or by the host.
    let too_long = |mode| {
        let mut bench = Bench::working();
        bench.mode(mode);
        let input = json!({ "file_path": "a", "content": "x".repeat(MAX_WANT_BYTES) });
        let paths = vec![path("file_path", PathClass::Credential)];
        bench.uses(use_of(1, "Write", input, paths));
        assert_eq!(bench.acts(), [Act::Hook(1, false)]);
        let at_once = mem::take(&mut bench.out.why);
        bench.out.cannot = Some(CannotAsk::TooLong);
        bench.runs(2, "sudo ls");
        bench.acts();
        bench.approve(2, "sudo ls");
        [at_once, bench.denial(2)]
    };
    for words in too_long(HOUR) {
        assert!(words.contains("too long for the computer you work for"), "{words}");
    }
    for words in too_long(Covered::No) {
        assert!(words.starts_with("An agent may not do this."), "{words}");
    }
}
