use super::*;

fn parse_strs(args: &[&str]) -> Result<Command, String> {
    parse(args.iter().map(OsString::from))
}

#[test]
fn no_arguments_prints_help() {
    assert_eq!(parse_strs(&[]), Ok(Command::Help), "bare `cargo xtask` should print usage");
}

#[test]
fn pr_meta_takes_both_flag_forms_and_defaults() {
    let parsed = parse_strs(&["pr-meta", "--body-file", "b.md", "--title=Add a check"]);
    assert_eq!(
        parsed,
        Ok(Command::PrMeta(PrMetaOptions {
            body_file: PathBuf::from("b.md"),
            title: Some("Add a check".to_owned()),
            base: "origin/main".to_owned(),
            head: "HEAD".to_owned(),
            author: String::new(),
        })),
        "flags with a space or an equals sign, base and head defaulted"
    );
}

#[test]
fn pr_meta_runs_as_documented_with_only_the_body_file() {
    let parsed = parse_strs(&["pr-meta", "--body-file", "b.md"]);
    assert!(
        matches!(parsed, Ok(Command::PrMeta(PrMetaOptions { title: None, .. }))),
        "BUILD.md section 4b.3's local form needs no title: {parsed:?}"
    );
}

#[test]
fn pr_meta_rejects_missing_repeated_and_unknown_flags() {
    let missing = parse_strs(&["pr-meta", "--title", "Add a check"]);
    assert!(missing.is_err_and(|e| e.contains("--body-file")), "body file is required");
    let twice = parse_strs(&["pr-meta", "--title", "A", "--title", "B"]);
    assert!(twice.is_err_and(|e| e.contains("twice")), "a repeated flag is an error");
    let unknown = parse_strs(&["pr-meta", "--bodyfile", "b.md"]);
    assert!(unknown.is_err_and(|e| e.contains("--bodyfile")), "a misspelt flag is named");
    let dangling = parse_strs(&["pr-meta", "--body-file"]);
    assert!(dangling.is_err_and(|e| e.contains("needs a value")), "a flag needs its value");
}

#[test]
fn unknown_command_is_named() {
    let parsed = parse_strs(&["lint-repos"]);
    assert!(parsed.is_err_and(|e| e.contains("lint-repos")), "the unknown command is named");
}

#[test]
fn guarded_commands_take_the_guards_options_and_pass_the_rest_to_cargo() {
    let parsed = parse_strs(&[
        "test",
        "-p",
        "eileen-core",
        "--wait-max",
        "5",
        "--exclusive",
        "--owner",
        "--",
        "--exclusive",
    ]);
    assert_eq!(
        parsed,
        Ok(Command::Cargo(CargoCommand {
            tool: CargoTool::Test { owner: true },
            guard: GuardOptions {
                wait_max: Duration::from_secs(300),
                exclusive: true,
                ..GuardOptions::default()
            },
            args: vec![
                "-p".to_owned(),
                "eileen-core".to_owned(),
                "--".to_owned(),
                "--exclusive".to_owned()
            ],
        })),
        "the guard's flags are taken out, and `--` with everything after it passes through"
    );
    let build = parse_strs(&["build", "--timings", "--recheck-wait-max=1"]);
    assert_eq!(
        build,
        Ok(Command::Cargo(CargoCommand {
            tool: CargoTool::Build,
            guard: GuardOptions {
                recheck_wait_max: Duration::from_secs(60),
                ..GuardOptions::default()
            },
            args: vec!["--timings".to_owned()],
        })),
        "cargo's own --timings passes through"
    );
}

#[test]
fn guard_options_need_whole_minutes_and_come_once() {
    let bad = parse_strs(&["check", "--wait-max", "soon"]);
    assert!(bad.is_err_and(|e| e.contains("whole number")), "minutes are numbers");
    let twice = parse_strs(&["clippy", "--exclusive", "--exclusive"]);
    assert!(twice.is_err_and(|e| e.contains("twice")), "a repeated guard flag is an error");
    let ci = parse_strs(&["ci", "--workspace"]);
    assert!(ci.is_err_and(|e| e.contains("--workspace")), "ci passes nothing to cargo");
}

#[test]
fn slots_has_four_forms() {
    assert_eq!(parse_strs(&["slots"]), Ok(Command::Slots(SlotsCommand::List)), "list");
    assert_eq!(
        parse_strs(&["slots", "--kill-stale"]),
        Ok(Command::Slots(SlotsCommand::KillStale)),
        "kill-stale"
    );
    assert_eq!(
        parse_strs(&["slots", "--baseline", "--hours", "8"]),
        Ok(Command::Slots(SlotsCommand::Baseline { hours: Some(8) })),
        "a baseline for eight hours"
    );
    assert_eq!(
        parse_strs(&["slots", "--pressure", "2"]),
        Ok(Command::Slots(SlotsCommand::Pressure { gb: 2 })),
        "two GB of pressure"
    );
    let both = parse_strs(&["slots", "--kill-stale", "--baseline"]);
    assert!(both.is_err(), "one form at a time");
}

#[test]
fn desktop_lock_needs_hold() {
    assert_eq!(
        parse_strs(&["desktop-lock", "--hold", "--wait-max", "2"]),
        Ok(Command::DesktopLock(DesktopLockOptions { wait_max: Duration::from_secs(120) })),
        "hold with a wait"
    );
    assert!(parse_strs(&["desktop-lock"]).is_err(), "--hold is required");
    assert!(parse_strs(&["desktop-lock", "--hold", "--exclusive"]).is_err(), "no slots");
}

#[test]
fn every_command_section_4b5_names_parses() {
    for name in COMMANDS {
        let parsed = match *name {
            "pr-meta" => parse_strs(&[name, "--body-file", "b.md"]),
            "desktop-lock" => parse_strs(&[name, "--hold"]),
            "tidy" => parse_strs(&[name, "denylist-add"]),
            "fuzz" => parse_strs(&[name, "--build"]),
            "failures" => parse_strs(&[name, "a.log"]),
            "nightly-report" | "weekly-report" => {
                parse_strs(&[name, "--repo", "owner/eileen", "--run", "7"])
            }
            _ => parse_strs(&[name]),
        };
        assert!(parsed.is_ok(), "`cargo xtask {name}` parses: {parsed:?}");
    }
    let later = parse_strs(&["codegen"]);
    assert_eq!(
        later,
        Ok(Command::Later { name: "codegen", when: "WP0 phase B" }),
        "a later command says when it arrives"
    );
}

#[test]
fn tidy_takes_names_only_on_standard_input() {
    assert_eq!(parse_strs(&["tidy", "denylist-add"]), Ok(Command::TidyDenylistAdd));
    let named = parse_strs(&["tidy", "denylist-add", "Some Name"]).unwrap_err();
    assert!(named.contains("standard input") && !named.contains("Some"), "{named}");
    assert!(parse_strs(&["tidy"]).is_err(), "a subcommand is needed");
    let other = parse_strs(&["tidy", "Zorblax"]).unwrap_err();
    assert!(!other.contains("Zorblax"), "a mistyped name is not repeated either: {other}");
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        let raw =
            vec!["tidy".into(), "denylist-add".into(), OsString::from_vec(b"Zo\xEB".to_vec())];
        let named = parse(raw).unwrap_err();
        assert!(!named.contains("Zo"), "nor one that is not UTF-8: {named}");
    }
}

#[test]
fn later_commands_are_all_in_the_command_list() {
    for (name, _) in LATER {
        assert!(COMMANDS.contains(name), "`{name}` is a section 4b.5 command");
    }
}

#[test]
fn sim_runs_random_seeds_for_minutes_and_else_passes_its_arguments_on() {
    let seeds = |guard, minutes, profiles: &[&str]| {
        let profiles = profiles.iter().map(|&name| name.to_owned()).collect();
        Ok(Command::Seeds(SeedOptions { guard, minutes, profiles }))
    };
    let default = GuardOptions::default();
    let every_slot = GuardOptions { exclusive: true, ..default };
    assert_eq!(parse_strs(&["sim", "--minutes", "30"]), seeds(every_slot, 30, &[]));
    let guard = GuardOptions { wait_max: Duration::from_secs(300), ..every_slot };
    let two = ["sim", "--profile", "default", "--minutes=1", "--wait-max", "5", "--profile=many"];
    assert_eq!(parse_strs(&two), seeds(guard, 1, &["default", "many"]));
    for passed in [&[][..], &["--seed", "3", "--profile", "default"]] {
        let args: Vec<String> = passed.iter().map(|&arg| arg.to_owned()).collect();
        let command = [&["sim"], passed].concat();
        let sim = Command::Sim(SimOptions { guard: default, args });
        assert_eq!(parse_strs(&command), Ok(sim));
    }
    for wrong in [
        &["sim", "--minutes"][..],
        &["sim", "--minutes", "0"],
        &["sim", "--minutes", "301"],
        &["sim", "--minutes", "5", "--minutes", "6"],
        &["sim", "--minutes", "5", "--seed", "3"],
        &["sim", "--minutes", "5", "default"],
        &["sim", "--minutes", "5", "--profile"],
        &["sim", "--minutes", "5", "--profile", "default", "--profile", "default"],
    ] {
        assert!(parse_strs(wrong).is_err(), "{wrong:?} is refused");
    }
}

#[test]
fn fuzz_runs_or_prunes_targets_builds_or_lists_them() {
    let run = parse_strs(&["fuzz", "sim", "hud_line", "--minutes=30", "--wait-max", "5"]);
    let Ok(Command::Fuzz(FuzzCommand::Run { guard, targets, minutes })) = run else {
        panic!("a run: {run:?}");
    };
    assert_eq!((targets, minutes), (vec!["sim".to_owned(), "hud_line".to_owned()], 30));
    assert_eq!(guard.wait_max, Duration::from_secs(300));
    assert_eq!(
        parse_strs(&["fuzz", "sim"]),
        Ok(Command::Fuzz(FuzzCommand::Run {
            guard: GuardOptions::default(),
            targets: vec!["sim".to_owned()],
            minutes: 10
        }))
    );
    let prune = parse_strs(&["fuzz", "--prune", "sim", "hud_line", "--wait-max", "5"]);
    let Ok(Command::Fuzz(FuzzCommand::Prune { guard, targets })) = prune else {
        panic!("a prune: {prune:?}");
    };
    assert_eq!(targets, ["sim", "hud_line"]);
    assert_eq!(guard.wait_max, Duration::from_secs(300));
    assert_eq!(
        parse_strs(&["fuzz", "--build"]),
        Ok(Command::Fuzz(FuzzCommand::Build(GuardOptions::default())))
    );
    assert_eq!(parse_strs(&["fuzz", "--list"]), Ok(Command::Fuzz(FuzzCommand::List)));
    assert_eq!(
        parse_strs(&["fuzz", "--touched"]),
        Ok(Command::Fuzz(FuzzCommand::Touched { base: "origin/main".to_owned() }))
    );
    assert_eq!(
        parse_strs(&["fuzz", "--touched", "--base", "abc123"]),
        Ok(Command::Fuzz(FuzzCommand::Touched { base: "abc123".to_owned() }))
    );
    for wrong in [
        &["fuzz"][..],
        &["fuzz", "sim", "--minutes", "0"],
        &["fuzz", "sim", "--minutes", "301"],
        &["fuzz", "sim", "--minutes", "ten"],
        &["fuzz", "sim", "--minutes", "5", "--minutes", "6"],
        &["fuzz", "--prune"],
        &["fuzz", "--prune=sim"],
        &["fuzz", "--prune", "sim", "--minutes", "5"],
        &["fuzz", "--prune", "sim", "--base", "abc"],
        &["fuzz", "--prune", "--list"],
        &["fuzz", "--build", "sim"],
        &["fuzz", "--build", "--list"],
        &["fuzz", "--build", "--build"],
        &["fuzz", "--build", "--touched"],
        &["fuzz", "--build", "--base", "abc"],
        &["fuzz", "--list", "sim"],
        &["fuzz", "--list", "--base", "abc"],
        &["fuzz", "--list", "--exclusive"],
        &["fuzz", "--list=sim"],
        &["fuzz", "--list", "--minutes", "5"],
        &["fuzz", "--touched", "--minutes", "5"],
        &["fuzz", "--touched", "--exclusive"],
        &["fuzz", "--touched", "sim"],
        &["fuzz", "sim", "--base", "abc"],
        &["fuzz", "../etc"],
        &["fuzz", "Sim"],
        &["fuzz", "sim", "--", "-runs=1"],
        &["fuzz", "sim", "sim"],
    ] {
        assert!(parse_strs(wrong).is_err(), "{wrong:?} is refused");
    }
}

#[test]
fn failures_takes_the_file_that_holds_the_log() {
    let log = PathBuf::from("a.log");
    assert_eq!(parse_strs(&["failures", "a.log"]), Ok(Command::Failures { log }));
    for args in [&["failures"][..], &["failures", "a.log", "b.log"], &["failures", "--log"]] {
        assert!(parse_strs(args).is_err_and(|e| e.contains("takes the file")), "{args:?}");
    }
}

/// `weekly-plan <file>` would else wait for a list on its standard input.
#[test]
fn a_command_without_options_refuses_them() {
    for name in ["help", "lint-repo", "setup", "lock", "weekly-plan"] {
        assert_eq!(parse_strs(&[name, "a"]), Err(format!("{name} does not take `a`")));
    }
}

#[test]
fn a_report_on_a_run_needs_a_repository_and_a_run() {
    let report = |mutants: Option<&str>, dry_run| RunReport {
        repo: "owner/eileen".to_owned(),
        run: 7,
        mutants: mutants.map(PathBuf::from),
        dry_run,
    };
    let args = ["nightly-report", "--repo", "owner/eileen", "--run=7"];
    assert_eq!(parse_strs(&args), Ok(Command::NightlyReport(report(None, false))));
    let args = [&["weekly-report"], &args[1..], &["--dry-run"]].concat();
    assert_eq!(parse_strs(&args), Ok(Command::WeeklyReport(report(None, true))));
    let args = [&args[..], &["--mutants", "kept"]].concat();
    assert_eq!(parse_strs(&args), Ok(Command::WeeklyReport(report(Some("kept"), true))));
    let wrong: [(&[&str], &str); 8] = [
        (&["--run", "7"], "--repo"),
        (&["--repo", "owner/eileen"], "--run"),
        (&["--repo", "owner/eileen", "--run", "last"], "not `last`"),
        (&["--run", "7", "--run", "8"], "twice"),
        (&["--dry-run", "--dry-run"], "does not take"),
        (&["--dry-run=no"], "does not take"),
        (&["--run"], "needs a value"),
        (&["--mutants", "kept"], "does not take"), // the nightly one, as all of these
    ];
    for (args, message) in wrong {
        let parsed = parse_strs(&[&["nightly-report"], args].concat());
        assert!(parsed.as_ref().is_err_and(|e| e.contains(message)), "{args:?}: {parsed:?}");
    }
}
