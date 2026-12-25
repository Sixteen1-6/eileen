//! Logs as GitHub and nextest 0.9.148 write them, cut to the lines that matter.

use super::{
    LAST_LINES, MOST_BYTES, NAMED, QUOTED, REPORT_CHARS, SAID_LINES, describe, failed, is_heading,
    main, status, tests,
};
use crate::report::FOLLOWS;

/// The line that ends a step which failed.
const ERROR: &str = "##[error]Process completed with exit code 1.\n";

/// A log's lines as GitHub keeps them, each with the date it was printed at.
fn dated(log: &str, end: &str) -> String {
    let dated = |line| format!("2026-12-23T16:26:12.6122222Z {line}{end}");
    log.lines().map(dated).collect()
}

/// A step with a script, as GitHub writes it before what the step prints.
fn step(script: &str, printed: &str) -> String {
    let first = script.lines().next().unwrap();
    let script = script.replace('\n', "\u{1b}[0m\n\u{1b}[36;1m");
    format!(
        "##[group]Run {first}\n\u{1b}[36;1m{script}\u{1b}[0m\nshell: /usr/bin/bash -e {{0}}\nenv:\n  \
         CI: true\n##[endgroup]\n{printed}"
    )
}

/// `windows-test` on `main`, with the colors that nextest prints on GitHub. The ci profile prints
/// what a test said at once and again after the summary.
const ON_WINDOWS: &str = "\u{1b}[32;1m Nextest run\u{1b}[0m ID 6f4e with nextest profile: ci
        \u{1b}[32;1mPASS\u{1b}[0m [   0.012s] (   1/3071) \u{1b}[35;1meileen-cli::it\u{1b}[0m args
        \u{1b}[31;1mFAIL\u{1b}[0m [   0.850s] ( 540/3071) \u{1b}[35;1meileen-cli::it\u{1b}[0m \
\u{1b}[36mrun::e2e\u{1b}[0m\u{1b}[36m::\u{1b}[0m\u{1b}[34;1ma_capture_alone_hears_nobody\u{1b}[0m
  stdout ───

    running 1 test
    test run::e2e::a_capture_alone_hears_nobody ... FAILED

    failures:

    failures:
        run::e2e::a_capture_alone_hears_nobody

    test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 24 filtered out
    \u{1b}[0m
  stderr ───

    thread 'run::e2e::a_capture_alone_hears_nobody' (1716) panicked at crates\\it\\e2e.rs:370:5:
    assertion `left == right` failed: the log says that nothing is heard
      left: []
     right: [\"microphone\"]
    stack backtrace:
       0: std::panicking::panic_handler
                 at /rustc/b940084/library\\std\\src\\panicking.rs:679

        PASS [   0.012s] (3071/3071) xtask cli::tests::help
────────────
     Summary [ 182.081s] 3071 tests run: 3070 passed, 1 failed, 8 skipped
        FAIL [   0.850s] ( 540/3071) eileen-cli::it run::e2e::a_capture_alone_hears_nobody
  stderr ───

    thread 'run::e2e::a_capture_alone_hears_nobody' (1716) panicked at crates\\it\\e2e.rs:370:5:
    said again after the summary

error: test run failed
##[error]Process completed with exit code 1.
";

#[test]
fn a_jobs_log_on_github_says_which_test_failed_and_why() {
    let log = format!("\u{feff}{}", dated(ON_WINDOWS, "\r\n"));
    let expected = "1 test of 3,071 failed.

`eileen-cli::it run::e2e::a_capture_alone_hears_nobody` failed:

````text
panicked at crates\\it\\e2e.rs:370:5:
assertion `left == right` failed: the log says that nothing is heard
  left: []
 right: [\"microphone\"]
````
";
    assert_eq!(describe(&log), expected);
    assert_eq!(describe(ON_WINDOWS), expected, "a log that was never on GitHub");
    let tests: Vec<_> = tests(&log).into_iter().collect();
    assert_eq!(tests.len(), 1);
    assert_eq!(tests[0].0, "eileen-cli::it run::e2e::a_capture_alone_hears_nobody");
    assert_eq!(tests[0].1[0], "panicked at crates\\it\\e2e.rs:370:5:");
}

/// The nightly profile prints what a try said only when it fails: a test that then passes is
/// named after the summary, without it.
const REPEATED: &str = " Nextest run ID bc71 with nextest profile: nightly
────────────
 Stress test iteration 1 (00:00:00/00:25:00 elapsed so far, 00:25:00 remaining)
  TRY 1 FAIL [   0.005s] [1] (───) demo always
  stderr ───

    thread 'always' (1) panicked at src/a.rs:1:1:
    never works
    note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace

  TRY 1 FAIL [   0.007s] [1] (───) demo sometimes
  stderr ───

    thread 'sometimes' (2) panicked at src/a.rs:2:2:
    the first time

  TRY 2 PASS [   0.006s] [1] (1/4) demo sometimes
           - test configured to fail if flaky
  TRY 1 SLOW [> 10.000s] [1] (───) demo hangs
TRY 1 TRMNTG [> 30.000s] [1] (───) demo hangs
   TRY 1 TMT [  30.005s] [1] (───) demo hangs
  stdout ───

    running 1 test

    (test timed out)

 Stress test [  90.020s] iteration 1: 4 tests run: 1 passed, 3 failed, 319 skipped
────────────
 Stress test iteration 2 (00:01:30/00:25:00 elapsed so far, 00:23:30 remaining)
  TRY 1 FAIL [   0.007s] [2] (───) demo sometimes
  stderr ───

    thread 'sometimes' (2) panicked at src/a.rs:2:2:
    the second time

────────────
     Summary [1500.018s] 1200 stress run iterations: 0 passed, 1200 failed
  TRY 3 FAIL [   0.005s] [1] (2/4) demo always
 FLKY-FL 2/3 [   0.006s] [1] (1/4) demo sometimes
   TRY 3 TMT [  30.004s] [1] (4/4) demo hangs
  TRY 3 FAIL [   0.005s] [2] (2/4) demo always
 FLKY-FL 2/3 [   0.006s] [2] (1/4) demo sometimes
  TRY 3 FAIL [   0.007s] [3] (1/4) demo sometimes
error: test run failed
";

#[test]
fn a_repeated_run_says_how_often_a_test_failed_and_whether_trying_again_helped() {
    let expected = "3 tests failed in 1,200 rounds of the same tests.

`demo always` failed in 2 of 1,200 rounds:

````text
panicked at src/a.rs:1:1:
never works
````

`demo sometimes` failed in 3 of 1,200 rounds, and passed in 2 of them when it was tried again:

````text
panicked at src/a.rs:2:2:
the first time
````

`demo hangs` failed in 1 of 1,200 rounds:

````text
(test timed out)
````
";
    assert_eq!(describe(REPEATED), expected);
    // A number of rounds instead of a time: `2/2`.
    let twice = REPEATED.replace("1200 stress", "2/2 stress");
    assert!(describe(&twice).contains("`demo always` failed in every round:"), "{twice}");
    let broken = "  TRY 3 FAIL [   0.007s] [3] (1/4)";
    let flaky = REPEATED.replace(broken, " FLKY-FL 2/3 [   0.007s] [3] (1/4)");
    let again = "failed in 3 of 1,200 rounds, and passed when it was tried again:";
    assert!(describe(&flaky).contains(again));
    // Where a flaky test passes, nextest has another word for it.
    let once = flaky.replace("1200 stress run iterations", "4 tests run");
    let once = describe(&once.replace(" FLKY-FL 2/3", "   FLAKY 2/3"));
    assert!(once.contains("`demo sometimes` failed, and passed when it was tried again:"));
    let round = REPEATED.replace("1200 stress run iterations", "1 stress run iteration");
    assert!(describe(&round).starts_with("3 tests failed in 1 round of the same tests.\n"));
    // Two runs in one log, as when every test runs once before they are repeated.
    let runs = format!("{REPEATED}{}", REPEATED.replace("the first time", "in the next run"));
    assert_eq!(tests(&runs)["demo sometimes"].last().unwrap(), "the first time");
}

/// nextest does not name the tests again after a summary then.
#[test]
fn a_run_that_was_interrupted_does_not_count_what_nobody_counted() {
    let (run, _) = REPEATED.split_once("  TRY 3 FAIL").unwrap();
    let run = run.replace("1200 failed", "1 failed; cancelled due to interrupt");
    assert!(describe(&run).contains("\n`demo always` failed:\n"), "{run}");
}

/// The default profile stops at the first failure.
#[test]
fn a_run_that_stops_early_counts_what_it_ran() {
    let log = ON_WINDOWS.replace("3071 tests run", "540/3071 tests run");
    assert!(describe(&log).starts_with("1 test of 540 failed.\n"));
}

/// The job as a whole: every test once, and then repeats that its time limit stopped.
#[test]
fn a_run_that_is_stopped_keeps_what_failed_until_then_and_shows_what_it_was_doing() {
    let (before, _) = REPEATED.split_once("  TRY 1 FAIL [   0.007s] [2]").unwrap();
    let stopped = "        SLOW [>120.000s] [2] (───) demo waits
##[error]The operation was canceled.
Post job cleanup.
";
    let log = format!("{ON_WINDOWS}{before}{stopped}");
    assert_eq!(tests(&log).len(), 4);
    let text = describe(&log);
    assert!(text.starts_with("1 test of 3,071 failed.\n"), "{text}");
    assert!(text.contains("\n3 tests had failed when the run was stopped.\n"), "{text}");
    assert!(text.contains("\n`demo sometimes` failed:\n\n````text\npanicked at"), "{text}");
    let last = "elapsed so far, 00:23:30 remaining)
        SLOW [>120.000s] [2] (---) demo waits
##[error]The operation was canceled.
````
";
    assert!(text.ends_with(last), "{text}");
}

/// What a run whose `demo test` fails says of it after those lines, in the block of its own.
fn said(lines: &str) -> String {
    let indented = |line| format!("{}{line}\n", if is_heading(line) { "" } else { "    " });
    let lines: String = lines.lines().map(indented).collect();
    let log = format!(
        " Nextest run ID 1\n        FAIL [   0.1s] (1/1) demo test\n  stderr ───\n\n{lines}\n\
         ────────────\n     Summary [   0.1s] 1 test run: 0 passed, 1 failed, 0 skipped\n"
    );
    let text = describe(&log);
    let (_, text) = text.split_once("````text\n").unwrap_or(("", "nothing"));
    text.split("\n````").next().unwrap().to_owned()
}

fn many_lines() -> String {
    let line = |n| format!("line {n}\n");
    (0..99).map(line).collect()
}

#[test]
fn a_tests_own_panic_goes_before_another_threads() {
    let other = "thread 'tokio-rt-worker' (3) panicked at src/b.rs:9:9:\nlost\n";
    let own =
        "thread 'test' (2) panicked at src/a.rs:1:1:\nits own\n\n  a detail\nstdout is empty\n";
    let own_said = "panicked at src/a.rs:1:1:\nits own\n\n  a detail\nstdout is empty";
    assert_eq!(said(&format!("{own}{other}")), own_said);
    assert_eq!(said(&format!("{other}{own}")), own_said);
    assert_eq!(said(other), "panicked at src/b.rs:9:9:\nlost");
    assert_eq!(said(&format!("{own}  stderr \u{2500}\nthe other stream\n")), own_said);
}

/// The last is why it failed when it expected the others, and the first is when the others came
/// from values that were dropped.
#[test]
fn a_test_that_panicked_more_than_once_is_quoted_with_as_many_as_fit() {
    let panic = |n, more: &str| {
        format!(
            "thread 'test' (2) panicked at src/a.rs:{n}:1:\npanic {n}\n{more}stack backtrace:\n"
        )
    };
    let three = format!("{}{}{}", panic(1, ""), panic(2, ""), panic(3, ""));
    let at = |n| format!("panicked at src/a.rs:{n}:1:\npanic {n}");
    assert_eq!(said(&three), [at(1), at(2), at(3)].join("\n"));
    let long = |lines| "a detail\n".repeat(lines);
    let two = |lines| said(&format!("{}{}", panic(1, ""), panic(2, &long(lines))));
    let last = |lines| format!("{}\n{}", at(2), long(lines).trim_end());
    assert_eq!(two(SAID_LINES - 4), format!("{}\n{}", at(1), last(SAID_LINES - 4)));
    assert_eq!(two(SAID_LINES - 3), last(SAID_LINES - 3));
}

/// Its panics alone would be a wrong reason: this test passed, and one of its threads panicked.
#[test]
fn a_test_that_did_not_end_by_a_panic_is_quoted_with_how_it_ended() {
    let panic = "(test data)\nthread 'worker' (3) panicked at src/b.rs:9:9:\nas the table\n(test 3) \
                 says\nit does\n";
    let gist = "panicked at src/b.rs:9:9:\nas the table\n(test 3) says\nit does";
    let leaked = "(test failed: exited with code 0, but leaked handles)";
    for end in ["", "\n", "note: run with `RUST_BACKTRACE=1`\n", "stack backtrace:\n   0: f\n\n"] {
        assert_eq!(said(&format!("{panic}{end}")), gist, "{end}");
        assert_eq!(said(&format!("{panic}{end}{leaked}\n")), format!("{gist}\n{leaked}"), "{end}");
    }
    for long in [format!("{panic}{}", many_lines()), many_lines()] {
        let last = said(&format!("{long}{leaked}\n"));
        assert_eq!((last.lines().count(), last.lines().last()), (SAID_LINES, Some(leaked)));
    }
}

#[test]
fn a_test_that_does_not_panic_is_quoted_by_its_last_lines() {
    let frame = "running 1 test\ntest test ... FAILED\n\nfailures:\n\nfailures:\n    test\n\n\
                 test result: FAILED. 0 passed; 1 failed\n";
    assert_eq!(said(&format!("{frame}Error: Closed\n")), "Error: Closed");
    assert_eq!(said(frame), "nothing");
    // It could not be started, on a terminal without the line that the headings end with.
    let start = "  execfail -\nerror spawning child process\n";
    assert_eq!(said(start), "error spawning child process");
    let many = many_lines();
    let last = said(&many);
    assert_eq!(last.lines().count(), SAID_LINES);
    assert!(last.ends_with("line 98"), "{last}");
    let panic = format!("thread 'test' (2) panicked at src/a.rs:1:1:\n{many}");
    assert_eq!(said(&panic).lines().count(), SAID_LINES);
}

#[test]
fn a_run_with_many_failures_quotes_some_and_names_more() {
    let failed = QUOTED + NAMED + 2;
    let status = |n: usize| format!("        FAIL [   0.1s] ({n}/99) demo test_{n:02}\n");
    let tries: String =
        (0..failed).map(|n| status(n) + "  stderr ───\n\n    Error: x\n\n").collect();
    let names: String = (0..failed).map(status).collect();
    let summary = "────────────\n     Summary [   0.1s] 99 tests run: 0 passed, 99 failed\n";
    let text = describe(&format!(" Nextest run ID 1\n{tries}{summary}{names}"));
    assert_eq!(text.matches("````text\nError: x\n````").count(), QUOTED, "{text}");
    assert_eq!(text.matches("\n- `demo test_").count(), NAMED, "{text}");
    assert!(text.ends_with("\n- and 2 more, which the log names\n"), "{text}");
}

#[test]
fn a_status_has_a_word_a_time_a_count_and_a_name() {
    for line in [
        "        FAIL [   0.1s] (1/1) demo a::test",
        "  TRY 1 FAIL [   0.1s] [3] (───) demo a::test",
        "        FAIL [> 10.0s] (  1/99) demo a::test",
    ] {
        assert_eq!(status(line).map(|(_, name)| name), Some("demo a::test"), "{line}");
    }
    for line in [
        "        FAIL [   0.1s] (1/1) ",
        "        FAIL [   0.1s] demo a::test",
        "        FAIL [   soon] (1/1) demo a::test",
        "        FAIL (1/1) demo a::test",
        "            FAIL [   0.1s] (1/1) demo a::test",
    ] {
        assert_eq!(status(line), None, "{line}");
    }
}

#[test]
fn nextests_word_says_whether_a_try_failed() {
    for word in ["FAIL", "TRY 1 FAIL", "TRY 3 TMT", "TIMEOUT", "SIGSEGV", "TRY 2 SEGV", "ABORT"] {
        assert!(failed(word), "{word}");
    }
    for word in ["LEAK-FAIL", "TRY 1 LKFAIL", "FAIL + LEAK", "FLKY-FL 2/3", "FLAKY 2/3", "XFAIL"] {
        assert!(failed(word), "{word}");
    }
    let passed = ["PASS", "TRY 2 PASS", "LEAK", "SLOW + LEAK", "TIMEOUT-PASS", "TRY 2 TMPASS"];
    let runs_or_not = ["SLOW", "TRY 2 SLOW", "TERMINATING", "TRY 1 TRMNTG", "SKIP"];
    for word in passed.iter().chain(&runs_or_not) {
        assert!(!failed(word), "{word}");
    }
}

/// It says how to replay what it found, which nothing else in the log does as well.
#[test]
fn the_report_of_a_long_run_is_quoted_whole() {
    let report = "Fuzzed 2 targets for 10 minutes each at `5f9eb48158b4`: 1 clean, 1 failed.\n\n\
                  ```text\n::std::process::abort::\n##[error]it said\nerror: x\n```\n";
    let printed = format!(
        "::stop-commands::***\n{FOLLOWS}an older run\n{FOLLOWS}fuzz/target/fuzz-report.md:\n\n\
         {report}"
    );
    let quoted = format!("A long run ended with this report:\n\n````text\n{report}````\n");
    let summary = step("cat fuzz/target/fuzz-report.md", "no such file\n");
    let on_windows = "error: process didn't exit successfully: `xtask.exe` (exit code: 1)\n";
    for after in ["", ERROR, on_windows, "::***::\n"] {
        let run = step("cargo xtask fuzz", &format!("{printed}{after}{ERROR}"));
        assert_eq!(describe(&dated(&format!("{run}{summary}"), "\n")), quoted, "{after}");
        assert_eq!(describe(&format!("{printed}{after}")), quoted, "{after} on this computer");
    }
    // The step goes on after the run, or has a report that is not there.
    let last = "`cargo xtask fuzz` printed last:\n\n````text\n";
    let more = step("cargo xtask fuzz", &format!("{printed}::***::\nno more\n{ERROR}"));
    assert_eq!(describe(&more), format!("{quoted}\n{last}::***::\nno more\n{ERROR}````\n"));
    let stopped = "##[error]The operation was canceled.\n";
    let text = describe(&step("cargo xtask fuzz", &format!("{printed}{stopped}")));
    assert_eq!(text, format!("{quoted}\n{last}{stopped}````\n"));
    let none = step("cargo xtask fuzz", &format!("{FOLLOWS}a file:\n\n{ERROR}"));
    assert!(describe(&none).starts_with(last), "{none}");
    // The run passed, and the next step failed.
    let run = step("cargo xtask fuzz", &format!("{FOLLOWS}a file:\n\n2 clean.\n::***::\n"));
    let text = describe(&format!("{run}{summary}{ERROR}"));
    let expected = "`cat fuzz/target/fuzz-report.md` printed last:\n\n````text\nno such file\n";
    assert!(text.starts_with(expected), "{text}");
}

#[test]
fn a_step_without_a_failed_test_is_quoted_from_its_error_back() {
    let before = step("cargo fmt --check", "formatted\n");
    let deny = "##[group]Fetch\nerror[vulnerability]: Use of `x`\u{2026}\n##[endgroup]\nFAILED\n";
    let end = format!("{ERROR}Post job cleanup.\nremoved\n");
    let said = format!(
        "printed last:\n\n````text\n##[group]Fetch\nerror[vulnerability]: Use of `x`\\u{{2026}}\n\
         ##[endgroup]\nFAILED\n{ERROR}````\n"
    );
    let log = |script| format!("{before}{}{end}", step(script, deny));
    let one = describe(&dated(&log("  cargo deny `x`"), "\n"));
    assert_eq!(one, format!("`cargo deny 'x'` {said}"));
    let script = describe(&dated(&log("\ngit fetch\ncargo deny"), "\n"));
    assert_eq!(script, format!("The step that begins with `git fetch` {said}"));
    let action = format!("{before}##[group]Run a/b@v1\nwith:\n  c: d\n##[endgroup]\n{deny}{end}");
    assert_eq!(describe(&action), format!("`a/b@v1` {said}"));
    // A log that was cut, or is from this computer, has no step.
    assert_eq!(describe(&format!("{deny}{end}")), format!("What it {said}"));

    let text = describe(&format!("{}{end}", step("cargo test", &many_lines())));
    assert_eq!(text.lines().count(), LAST_LINES + 4, "{text}");
    assert!(text.contains("\nline 98\n##[error]Process"), "{text}");
    assert_eq!(describe(""), "The log is empty.\n");
    // Nothing says that a step failed, so it is the last before the job ends.
    let lost = format!("{before}{}Post job cleanup.\nremoved\n", step("cargo deny", "FAILED\n"));
    assert_eq!(describe(&lost), "`cargo deny` printed last:\n\n````text\nFAILED\n````\n");
}

/// The first is the reason more often than the last, such as an upload of what is not there.
#[test]
fn every_step_that_failed_is_described() {
    let tests = " Nextest run ID 1\n        FAIL [   0.1s] (1/1) demo test\n     Summary [   \
                 0.1s] 1 test run: 0 passed, 1 failed\nerror: test run failed\n";
    let upload = "##[group]Run upload@v7\nwith:\n##[endgroup]\n##[error]No files were found.\n";
    let log = format!(
        "{}{}{upload}Post job cleanup.\n##[error]No cache\n",
        step("cargo nextest run", &format!("{tests}{ERROR}")),
        step("cargo test --doc", &format!("error: a doctest failed\n{ERROR}")),
    );
    let expected = "1 test of 1 failed.

`demo test` failed. The log does not show what it said.

`cargo test --doc` printed last:

````text
error: a doctest failed
##[error]Process completed with exit code 1.
````

`upload@v7` printed last:

````text
##[error]No files were found.
````

What it printed last:

````text
Post job cleanup.
##[error]No cache
````
";
    assert_eq!(describe(&dated(&log, "\n")), expected);
}

#[test]
fn a_failure_that_no_test_explains_is_quoted_as_well() {
    let run = |passed: &str| {
        format!(
            " Nextest run ID 1\n  TRY 1 FAIL [   0.1s] (1/2) demo test\n     Summary [   1.0s] 2 \
             tests run: {passed}\n   FLAKY 2/2 [   0.1s] (1/2) demo test\n"
        )
    };
    let (flaky, failed) = (run("2 passed (1 flaky), 0 skipped"), run("1 passed, 1 timed out"));
    let last = format!("printed last:\n\n````text\nerror: a doctest failed\n{ERROR}````\n");
    let docs = step("cargo test --doc", &format!("error: a doctest failed\n{ERROR}"));
    let text = describe(&format!("{}{docs}", step("cargo nextest run", &flaky)));
    assert_eq!(text, format!("`cargo test --doc` {last}"), "what passed failed nothing");
    assert_eq!((tests(&flaky).len(), tests(&failed).len()), (0, 1));
    // The same step goes on after its tests.
    let ci = |tests: &str, after: &str| {
        describe(&step("cargo xtask ci", &format!("{tests}{after}{ERROR}")))
    };
    let text = ci(&flaky, "error: a doctest failed\n");
    assert!(text.starts_with("`cargo xtask ci` printed last:\n"), "{text}");
    let text = ci(&failed, "error: test run failed\nxtask: doc\nerror: a doctest failed\n");
    assert!(text.starts_with("1 test of 2 failed.\n"), "{text}");
    let after = "`cargo xtask ci` printed last:\n\n````text\nerror: test run failed\nxtask: doc\n";
    assert!(text.ends_with(&format!("\n{after}error: a doctest failed\n{ERROR}````\n")), "{text}");
    // Nothing more than that the tests failed.
    let fewer = "warning: 9/99 tests were not run due to test failure (run with --no-fail-fast)\n";
    for after in ["", "error: test run failed\n\nxtask: nextest failed (exit status: 100)\n"] {
        let text = ci(&failed, &format!("{fewer}{after}"));
        assert!(!text.contains("printed last"), "{text}");
    }
    // It ended with its tests, and its shell says what it does then.
    let ended = |more: &str, code| {
        let end = format!("error: test run failed\nclosing the session\n{more}");
        let error = format!("##[error]Process completed with exit code {code}.\n");
        describe(&step("cargo nextest run", &format!("{failed}{end}{error}")))
    };
    assert!(!ended("", 100).contains("printed last"), "{}", ended("", 100));
    for (more, code) in [("", 101), ("##[error]no bus\n", 100)] {
        assert!(ended(more, code).contains("printed last"), "{more}{code}");
    }
    // The reason is before the summary, but no test is.
    let setup = "  SETUP FAIL [   0.1s] prepare: ./a.sh\n  stderr ───\n\n    no disk\n";
    let summary = "     Summary [   0.1s] 0/3 tests run: 0 passed, 0 skipped\nerror: setup\n";
    let text = ci(&format!(" Nextest run ID 1\n{setup}{summary}"), "");
    assert!(text.contains("\n    no disk\n") && text.contains("\nerror: setup\n"), "{text}");
    let text = ci(&failed, "warning: 9/99 tests were not run due to interrupt\n");
    assert!(
        text.contains("````text\nwarning: 9/99 tests were not run due to interrupt\n"),
        "{text}"
    );
}

#[test]
fn a_text_that_an_issue_has_no_room_for_is_cut() {
    let line = |n| format!("{n:03} {}\n", "x".repeat(200));
    let report: String = (0..200).map(line).collect();
    let text = describe(&format!("{FOLLOWS}a file:\n\n{report}"));
    assert!(text.len() < MOST_BYTES + 100, "{}", text.len());
    assert!(text.contains("\n000 x") && text.contains("x\n````\n\nThere is more, "), "{text}");
    let text = describe(&format!("{FOLLOWS}a file:\n\n{}\nits end\n", "x".repeat(MOST_BYTES)));
    assert_eq!(text.matches('x').count(), REPORT_CHARS + 1, "{text}");
    assert!(text.ends_with("x\nits end\n````\n"), "{text}");
}

/// The tests here do, when they fail.
#[test]
fn a_test_that_prints_what_nextest_does_is_not_taken_for_it() {
    let own = " Nextest run ID 2\n        FAIL [   0.1s] (1/1) demo inner\n     Summary [   0.1s] \
               9 tests run: 0 passed, 9 failed";
    let said = format!("  stdout \u{2500}\n    {}\n\n", own.replace('\n', "\n    "));
    let run = format!(
        " Nextest run ID 1\n        FAIL [   0.1s] (1/2) demo test\n{said}        \
         PASS [   0.1s] (2/2) demo prints\n{said}"
    );
    let quoted = format!("`demo test` failed:\n\n````text\n{own}\n````\n");
    assert_eq!(
        describe(&format!("{run}     Summary [   0.1s] 2 tests run: 1 passed, 1 failed\n")),
        format!("1 test of 2 failed.\n\n{quoted}")
    );
    let text = describe(&format!("{run}##[error]The operation was canceled.\n"));
    let stopped = "1 test had failed when the run was stopped.";
    assert!(text.starts_with(&format!("{stopped}\n\n{quoted}")), "{text}");
}

#[test]
fn a_file_that_cannot_be_read_is_an_error() {
    let scratch = crate::repo::mem::ScratchGit::new("failures-file");
    let mut out = Vec::new();
    let code = main(&scratch.path().join("no.log"), &mut out).unwrap();
    assert_eq!(code, std::process::ExitCode::from(crate::EXIT_ERROR));
    // As Windows PowerShell keeps what a command prints, too.
    let utf_16: Vec<u8> = "\u{feff}it broke".encode_utf16().flat_map(u16::to_le_bytes).collect();
    for log in [b"it broke".as_slice(), &utf_16] {
        std::fs::write(scratch.path().join("a.log"), log).unwrap();
        out.clear();
        let code = main(&scratch.path().join("a.log"), &mut out).unwrap();
        assert_eq!(code, std::process::ExitCode::SUCCESS);
        let text = std::str::from_utf8(&out).unwrap();
        assert_eq!(text, "What it printed last:\n\n````text\nit broke\n````\n");
    }
}
