//! A run's seeds on a clock that jumps from one seed's end to the next, and its report.

use super::*;
use crate::cli::GuardOptions;
use crate::repo::mem::ScratchGit;

/// Seeds 1, 2, 3 and so on for the profiles `names`, for a minute each.
fn with_seeds<T>(names: &[&str], root: &Path, use_them: impl FnOnce(&mut Seeds<'_>) -> T) -> T {
    let mut last = 0;
    let mut draw = || {
        last += 1;
        last
    };
    let names = names.iter().map(|&name| name.to_owned()).collect();
    let program = PathBuf::from("target/debug/eileen-sim");
    use_them(&mut Seeds::new(names, 1, program, root, &mut draw))
}

/// The arguments the simulator gets.
fn args(step: &Step) -> Vec<&str> {
    step.invocation.args.iter().map(|arg| arg.to_str().unwrap()).collect()
}

fn profile(step: &Step) -> &str {
    args(step)[3]
}

/// Runs the seeds on `places` processors as the guard's runner does. Each takes as long as
/// `takes` says of its profile, and `fails` says whether it fails. Gives every step in order.
fn play(
    seeds: &mut Seeds<'_>,
    places: usize,
    takes: impl Fn(&str) -> u64,
    fails: impl Fn(&str) -> bool,
) -> Vec<Step> {
    let mut steps: Vec<Step> = Vec::new();
    let mut running: Vec<(u64, usize)> = Vec::new();
    let mut now_ms = 0;
    loop {
        while running.len() < places && seeds.more(now_ms) {
            let step = seeds.next(now_ms).unwrap();
            running.push((now_ms + takes(profile(&step)), steps.len()));
            steps.push(step);
        }
        let Some(&(ends_ms, at)) = running.iter().min() else {
            return steps;
        };
        running.retain(|(_, other)| *other != at);
        now_ms = ends_ms;
        let failure = fails(profile(&steps[at])).then_some("exit status: 1");
        seeds.ended(at, failure, now_ms);
    }
}

fn failure(seed: u64, step: Option<u32>, lines: &[&str]) -> Failure {
    Failure {
        seed,
        twice: false,
        end: "exit status: 1".to_owned(),
        step,
        lines: lines.iter().map(|&line| line.to_owned()).collect(),
    }
}

/// A minute of each on four processors: sixty seeds of a second, or six of ten seconds.
#[test]
fn every_profile_has_a_processor_for_the_same_time() {
    let takes = |profile: &str| if profile == "slow" { 10_000 } else { 1_000 };
    let names = ["quick", "slow", "short"];
    let (steps, profiles) = with_seeds(&names, Path::new("nowhere"), |seeds| {
        (play(seeds, 4, takes, |_| false), seeds.profiles.clone())
    });
    for (Progress { name, started, passed, used_ms, .. }, at_least) in
        profiles.iter().zip([60, 6, 60])
    {
        // Every seed that runs when the time is up still ends.
        let most = at_least + 3;
        assert!((at_least..=most).contains(started), "{name}: {started} of {at_least} to {most}");
        assert_eq!((passed, *used_ms), (started, started * takes(name)), "{name}");
    }
    let first: Vec<&str> = steps.iter().take(4).map(profile).collect();
    assert_eq!(first, ["quick", "slow", "short", "quick"], "one of each to begin with");
}

/// The time of the seeds that still run counts too, or these would soon take every processor.
#[test]
fn seeds_that_hang_leave_the_other_profiles_a_processor() {
    let takes = |profile: &str| if profile == "hangs" { 300_000 } else { 1_000 };
    let steps = with_seeds(&["hangs", "quick"], Path::new("nowhere"), |seeds| {
        play(seeds, 4, takes, |profile| profile == "hangs")
    });
    let hung = steps.iter().filter(|step| profile(step) == "hangs").count();
    assert_eq!(hung, 2, "of {} seeds on four processors", steps.len());
}

#[test]
fn enough_failures_end_a_profile_and_the_others_have_their_time() {
    // The seeds that still run when the tenth fails go on to their own end.
    for (places, most) in [(1, ENOUGH), (4, ENOUGH + 3)] {
        let profiles = with_seeds(&["bad", "good"], Path::new("nowhere"), |seeds| {
            play(seeds, places, |_| 1_000, |profile| profile == "bad");
            seeds.profiles.clone()
        });
        let failed = profiles[0].failures.len();
        assert!((ENOUGH..=most).contains(&failed), "{failed} on {places} processors");
        assert!(profiles[1].passed >= 60, "{} on {places} processors", profiles[1].passed);
    }
}

#[test]
fn one_seed_of_a_profile_in_ten_runs_twice() {
    let steps =
        with_seeds(&["a", "b"], Path::new("nowhere"), |seeds| play(seeds, 3, |_| 900, |_| false));
    for name in ["a", "b"] {
        let twice: Vec<bool> = steps
            .iter()
            .filter(|step| profile(step) == name)
            .map(|step| args(step).contains(&"--doublecheck"))
            .collect();
        assert!(twice.len() > 60, "{}", twice.len());
        assert!(twice.iter().enumerate().all(|(at, twice)| *twice == (at % 10 == 0)), "{twice:?}");
    }
}

/// What a failed seed printed stays, and what one that passed printed goes.
#[test]
fn a_seed_is_a_process_of_its_own_and_only_a_failure_leaves_a_log() {
    let scratch = ScratchGit::new("sim-logs");
    let write = |step: &Step, text: &str| {
        std::fs::write(step.invocation.log.as_ref().unwrap(), text).unwrap();
    };
    with_seeds(&["default"], scratch.path(), |seeds| {
        seeds.begin().unwrap();
        let (one, two) = (seeds.next(0).unwrap(), seeds.next(0).unwrap());
        assert_eq!(one.invocation.program, Path::new("target/debug/eileen-sim"));
        assert_eq!(args(&one), ["--seed", "1", "--profile", "default", "--doublecheck"]);
        assert_eq!(args(&two), ["--seed", "2", "--profile", "default"]);
        write(&one, "seed 1: pass, 400 steps of profile `default`, trace 0x0\n");
        write(&two, "step 1\nseed 2: FAIL at step 1: the bus is full\nreplay: cargo\n");
        assert_eq!(seeds.progress().unwrap(), "random seeds: 0 passed and 0 failed so far");
        seeds.ended(0, None, 700);
        seeds.ended(1, Some("exit status: 1"), 900);
        assert_eq!(seeds.progress().unwrap(), "random seeds: 1 passed and 1 failed so far");
        let lines = ["step 1", "seed 2: FAIL at step 1: the bus is full"];
        assert_eq!(seeds.profiles[0].failures, [failure(2, Some(1), &lines)]);
        assert_eq!(seeds.profiles[0].used_ms, 1_600);
    });
    let logs = scratch.path().join(LOGS);
    assert!(!logs.join("default-1.log").exists() && logs.join("default-2.log").exists());
}

#[test]
fn a_failure_is_read_whatever_way_the_seed_failed() {
    let run = Running { profile: 0, seed: 9, twice: true, since_ms: 0 };
    let read = |text: &str| Failure::read(&run, "exit status: 2", text);
    let mut lines: Vec<String> = (1..=40).map(|step| format!("step {step}\n")).collect();
    lines.push("seed 9: FAIL at step 40: `one_turn`: two: turns\n".to_owned());
    let broke = read(&lines.join("\n"));
    assert_eq!(broke.step, Some(40));
    assert_eq!(broke.lines.len(), QUOTED_LINES);
    assert_eq!(broke.lines.first().map(String::as_str), Some("step 30"), "the last of them");
    assert_eq!(
        broke.lines.last().map(String::as_str),
        Some("seed 9: FAIL at step 40: 'one_turn': two: turns")
    );
    // What runs apart counts turns, and what it did or broke can name steps.
    for text in [
        "seed 9: FAIL at turn 40, after Some(Stop): `ends`: two steps late: step 2: x\n",
        "seed 9: FAIL at the end that followed turn 40, after None: `ends`: never\n",
    ] {
        assert_eq!(read(text).step, Some(40), "{text}");
    }
    for (text, last) in [
        ("seed 9: FAIL doublecheck of profile `default`, the trace hashes differ\n", "differ"),
        ("eileen-sim: the simulator thread panicked: overflow\n", "overflow"),
        ("", ""),
    ] {
        let Failure { step, lines, twice, end, .. } = read(text);
        assert_eq!((step, twice, end.as_str()), (None, true, "exit status: 2"), "{text}");
        assert!(lines.last().map_or("", String::as_str).ends_with(last), "{lines:?}");
    }
}

/// xtask uses no other Eileen crate, so what it knows of the simulator is checked against the
/// source: the words it reads, and that every kind of seed has its turn.
#[test]
fn the_simulator_has_the_words_and_the_names_this_knows() {
    let [guests, handoffs] = APART;
    for (file, words) in [
        ("cli.rs", "\"{name}: FAIL at step {step}: {violation}\""),
        ("cli.rs", "\"seed {seed}: FAIL at {broken}\""),
        ("cli.rs", "\"replay: {command}\""),
        ("cli.rs", &format!("pub const GUESTS: &str = \"{guests}\";")),
        ("cli.rs", &format!("pub const HANDOFFS: &str = \"{handoffs}\";")),
        ("cli.rs", "profile::names().into_iter().chain([HANDOFFS, GUESTS]).collect(),"),
        ("guest/seeded.rs", "{ \"the end that followed turn\" } else { \"turn\" };"),
        ("guest/seeded.rs", "\"{when} {}, after {:?}: {}\""),
        ("handoff/seeded.rs", "{ \"the end that followed turn\" } else { \"turn\" };"),
        ("handoff/seeded.rs", "\"{when} {}, after {:?}: {}\""),
    ] {
        let source = crate::repo_root().join("crates/eileen-sim/src").join(file);
        assert!(std::fs::read_to_string(source).unwrap().contains(words), "{words} in {file}");
    }
}

#[test]
fn the_profiles_are_the_simulators_and_others_are_refused() {
    let known = profiles(&crate::repo_root()).unwrap();
    assert!(known.is_sorted() && known.contains(&"default".to_owned()), "{known:?}");
    let apart = APART.map(str::to_owned);
    assert!(apart.iter().all(|name| known.contains(name)), "which have no file: {known:?}");
    assert!(!known.iter().any(|name| name.contains("schema")), "{known:?}");
    assert_eq!(chosen(known.clone(), &[]), Ok(known.clone()), "all of them unless some are named");
    let two = ["low-memory".to_owned(), "default".to_owned()];
    assert_eq!(chosen(known, &two), Ok(two.to_vec()));
    let mut out = Vec::new();
    let options =
        SeedOptions { guard: GuardOptions::default(), minutes: 1, profiles: vec!["roomy".into()] };
    main(&crate::repo_root(), &options, &mut out).unwrap();
    let out = String::from_utf8(out).unwrap();
    assert!(out.starts_with("sim: no profile `roomy`; the profiles are barge-in-heavy, "), "{out}");
}

#[test]
fn the_simulator_is_optimized_and_keeps_its_checks() {
    let build = build().invocation;
    let args: Vec<&str> = build.args.iter().map(|arg| arg.to_str().unwrap()).collect();
    assert_eq!(args, ["build", "--locked", "-p", "eileen-sim", "--bin", "eileen-sim"]);
    let env: Vec<(&str, &str)> =
        build.env.iter().map(|(k, v)| (k.to_str().unwrap(), v.to_str().unwrap())).collect();
    assert_eq!(env, [("CARGO_PROFILE_DEV_OPT_LEVEL", "3")], "the dev profile, which has them");
}

#[test]
fn an_earlier_runs_logs_and_report_are_removed() {
    let scratch = ScratchGit::new("sim-clear");
    let (logs, report) = (scratch.path().join("sim-logs"), scratch.path().join("sim-report.md"));
    clear(&logs, &report).unwrap();
    std::fs::write(logs.join("default-1.log"), "old").unwrap();
    std::fs::write(&report, "old").unwrap();
    clear(&logs, &report).unwrap();
    assert_eq!(std::fs::read_dir(&logs).unwrap().count(), 0);
    assert!(!report.exists());
}

fn ran(name: &str, passed: u64, failures: Vec<Failure>) -> Progress {
    Progress { name: name.to_owned(), passed, failures, ..Progress::default() }
}

#[test]
fn the_report_leads_with_the_result_and_replays_the_shortest_failure() {
    let late = Failure {
        twice: true,
        ..failure(7, Some(310), &["step 310", "seed 7: FAIL at step 310: late"])
    };
    let early = Failure { twice: true, ..failure(8, Some(12), &["step 12", "seed 8: FAIL"]) };
    let crashed = Failure { end: "signal: 6 (SIGABRT)".to_owned(), ..failure(9, None, &[]) };
    let profiles = [
        ran("default", 12_345, Vec::new()),
        ran("low-memory", 71, vec![crashed, late, early]),
        ran("many-jobs", 0, vec![failure(20, None, &["the thread panicked"])]),
    ];
    let expected = "\
Ran random seeds of 3 simulator profiles at `db4640902fd7`, each for 30 minutes of one processor: \
1 clean, 2 failed.

| Profile | Result | Seeds passed |
|---|---|---|
| `default` | clean | 12,345 |
| `low-memory` | **3 seeds failed** | 71 |
| `many-jobs` | **1 seed failed** | 0 |

Seed 8 of `low-memory` broke an invariant at step 12:

```text
step 12
seed 8: FAIL
```

To replay it:

```sh
cargo xtask sim --seed 8 --profile low-memory --doublecheck
```

Other seeds of `low-memory`:

- seed 9 failed (signal: 6 (SIGABRT))
- seed 7 with `--doublecheck` broke an invariant at step 310: `seed 7: FAIL at step 310: late`

Seed 20 of `many-jobs` failed (exit status: 1):

```text
the thread panicked
```

To replay it:

```sh
cargo xtask sim --seed 20 --profile many-jobs
```
";
    assert_eq!(render("`db4640902fd7`", 30, &profiles, None), expected);
}

#[test]
fn a_report_says_what_ended_a_run_early() {
    let many = (0..10).map(|seed| failure(seed, None, &[])).collect();
    let profiles = [ran("clean", 3, Vec::new()), ran("bad", 4, many), ran("late", 0, Vec::new())];
    let expected = "\
Ran random seeds of 3 simulator profiles at `0`, each for a minute of one processor: 1 clean, \
1 failed, 1 not run, stopped early by an error.

| Profile | Result | Seeds passed |
|---|---|---|
| `clean` | clean | 3 |
| `bad` | **stopped after 10 seeds failed** | 4 |
| `late` | did not run | 0 |
";
    let report = render("`0`", 1, &profiles, Some("stopped early by an error"));
    assert!(report.starts_with(expected), "{report}");
}

/// Whole runs, through the real runner, with a script in place of the simulator.
#[cfg(unix)]
mod whole {
    use std::collections::BTreeSet;
    use std::os::unix::fs::PermissionsExt as _;

    use super::*;
    use crate::guard::{NONE, RoomForTwo, run_from};

    /// A repository with the profiles `names`, an earlier run's report and log, and the script. It
    /// keeps the seed and the profile it is given in `ran`, and fails for the profile `bad`.
    fn repository(names: &[&str]) -> (ScratchGit, PathBuf) {
        let repo = ScratchGit::new("sim-run");
        for name in names {
            repo.write(&format!("{PROFILES}/{name}.toml"), "");
        }
        repo.write(".gitignore", "target\n");
        repo.commit("base");
        repo.write(REPORT, "of an earlier run\n");
        repo.write(&format!("{LOGS}/default-1.log"), "of an earlier run\n");
        let script = "#!/bin/sh\n\
             echo \"$2 $4\" >> \"${0%/*}/ran\"\n\
             [ \"$4\" = bad ] || exit 0\n\
             echo \"seed $2: FAIL at step 3: it broke\"\n\
             exit 1\n";
        repo.write("target/simulator", script);
        let program = repo.path().join("target/simulator");
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        (repo, program)
    }

    fn options(minutes: u32, names: &[&str]) -> SeedOptions {
        let guard = GuardOptions { exclusive: true, ..GuardOptions::default() };
        let profiles = names.iter().map(|&name| name.to_owned()).collect();
        SeedOptions { guard, minutes, profiles }
    }

    fn read(repo: &ScratchGit, path: &str) -> String {
        std::fs::read_to_string(repo.path().join(path)).unwrap()
    }

    #[test]
    fn a_run_tries_new_seeds_and_reports_on_them() {
        let (repo, program) = repository(&["bad", "good"]);
        let (options, mut out) = (options(1, &[]), Vec::new());
        let run_here = |work: Work, seeds: &mut Seeds<'_>, out: &mut dyn Write| {
            assert_eq!(work.line, "cargo xtask sim --minutes 1");
            assert_eq!(work.options, options.guard);
            assert_eq!((work.first.len(), work.limit), (1, SEED_LIMIT), "the build, then seeds");
            // Somebody commits while the run waits.
            repo.write("new.rs", "");
            repo.commit("meanwhile");
            let mut memory = RoomForTwo { full: || false, looks: Vec::new() };
            let (ran, said, _) = run_from("sim-seeds", &mut memory, NONE, Vec::new(), seeds);
            write!(out, "{said}")?;
            Ok(ran)
        };
        let code = run(repo.path(), &options, program, run_here, &mut out).unwrap();
        assert_eq!(code, ExitCode::from(crate::EXIT_FINDINGS));
        let (report, out) = (read(&repo, REPORT), String::from_utf8(out).unwrap());
        assert!(report.starts_with("Ran random seeds of 4 simulator profiles at `"), "{report}");
        let result = " meanwhile), each for a minute of one processor: 3 clean, 1 failed.\n";
        assert!(report.contains(result), "{report}");
        assert!(out.ends_with(&report), "it is printed too: {out}");

        let ran = read(&repo, "target/ran");
        let seeds: BTreeSet<&str> = ran.lines().collect();
        assert_eq!(seeds.len(), ran.lines().count(), "each seed is another: {ran}");
        let failed = ran.lines().filter(|line| line.ends_with(" bad")).count();
        let logs = std::fs::read_dir(repo.path().join(LOGS)).unwrap().count();
        assert!(failed > 0 && logs == failed, "{failed} failed and left {logs} logs");
    }

    #[test]
    fn a_run_that_memory_ends_says_so_and_can_be_tried_again() {
        let (repo, program) = repository(&["good"]);
        let mut out = Vec::new();
        let run_here = |_: Work, seeds: &mut Seeds<'_>, _: &mut dyn Write| {
            let ran = repo.path().join("target/ran");
            let mut memory = RoomForTwo { full: || ran.exists(), looks: Vec::new() };
            Ok(run_from("sim-full", &mut memory, NONE, Vec::new(), seeds).0)
        };
        let options = options(300, &["good"]);
        let code = run(repo.path(), &options, program, run_here, &mut out).unwrap();
        assert_eq!(code, crate::machine::exit_code(eileen_buildguard::EXIT_NO_SLOT));
        let report = read(&repo, REPORT);
        assert!(report.contains(": 1 clean, 0 failed, stopped early for want of memory.\n"));
    }

    #[test]
    fn a_run_that_an_error_ends_still_reports_what_it_found() {
        let (repo, program) = repository(&["bad"]);
        let mut out = Vec::new();
        let run_here = |_: Work, seeds: &mut Seeds<'_>, _: &mut dyn Write| {
            let mut memory = RoomForTwo { full: || false, looks: Vec::new() };
            run_from("sim-error", &mut memory, NONE, Vec::new(), seeds);
            Err(io::Error::other("the slot is gone"))
        };
        let options = options(1, &["bad"]);
        let problem = run(repo.path(), &options, program, run_here, &mut out).unwrap_err();
        assert_eq!(problem, "the slot is gone");
        let report = read(&repo, REPORT);
        assert!(report.contains(": 0 clean, 1 failed, stopped early by an error.\n"), "{report}");
    }

    /// Without a slot, and where the build leaves too little memory for even one seed.
    #[test]
    fn a_run_that_never_starts_leaves_what_the_last_one_wrote() {
        for (has_slot, expected) in [(false, Ran::NoSlot), (true, Ran::CutShort(Vec::new()))] {
            let (repo, program) = repository(&["good"]);
            let run_here = |_: Work, seeds: &mut Seeds<'_>, _: &mut dyn Write| {
                let full = repo.path().join("target/full");
                let mut memory = RoomForTwo { full: || !has_slot || full.exists(), looks: vec![] };
                let mut build = build();
                build.invocation = CargoInvocation::program("touch", [&full]);
                let ran = run_from("sim-none", &mut memory, NONE, vec![build], seeds).0;
                assert_eq!(ran, expected);
                Ok(ran)
            };
            let mut out = Vec::new();
            let code = run(repo.path(), &options(1, &[]), program, run_here, &mut out).unwrap();
            assert_eq!(code, crate::machine::exit_code(eileen_buildguard::EXIT_NO_SLOT));
            assert!(out.is_empty(), "{out:?}");
            assert_eq!(read(&repo, REPORT), "of an earlier run\n");
            assert_eq!(read(&repo, &format!("{LOGS}/default-1.log")), "of an earlier run\n");
        }
    }
}
