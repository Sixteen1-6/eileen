use std::collections::BTreeMap;
use std::path::Path;
use std::process::ExitCode;

use super::{
    CARGO_FUZZ, REPORT, TAIL_LINES, Work, building, channel, clear, commit, fuzzable, installed,
    log, prepare, report_on, run_args, targets, touched, work,
};
use crate::cli::{FuzzCommand, GuardOptions};
use crate::lint_repo::FuzzEntry;
use crate::repo::mem::ScratchGit;

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|&name| name.to_owned()).collect()
}

/// A repository with a lockfile and a pinned nightly.
fn scratch(label: &str) -> ScratchGit {
    let repo = ScratchGit::new(label);
    repo.write("Cargo.lock", "version = 4\n");
    repo.write("fuzz/rust-toolchain.toml", "[toolchain]\nchannel = \"nightly-x\"\n");
    repo
}

/// cargo-fuzz builds the manifest's bins, so the build would miss a target that is none of them.
#[test]
fn the_build_misses_no_target_file() {
    let root = crate::repo_root();
    let manifest = std::fs::read_to_string(root.join("fuzz/Cargo.toml")).unwrap();
    let manifest: toml::Table = manifest.parse().unwrap();
    let bins = manifest["bin"].as_array().unwrap().iter();
    let mut bins: Vec<&str> = bins.map(|bin| bin["path"].as_str().unwrap()).collect();
    bins.sort_unstable();
    let targets = crate::lint_repo::fuzz_entries(&root).unwrap();
    let files: Vec<String> =
        targets.keys().map(|target| format!("fuzz_targets/{target}.rs")).collect();
    assert_eq!(bins, files);
}

#[test]
fn a_run_grows_its_own_corpus_from_the_committed_one() {
    let seeds_only = |path: &str| path == "corpus/sim";
    assert_eq!(
        run_args("sim", 10, &seeds_only),
        [
            "run",
            "--target",
            super::host(),
            "sim",
            "target/fuzz-corpus/sim",
            "corpus/sim",
            "--",
            "-max_total_time=600",
            "-timeout=30",
            "-rss_limit_mb=2048",
            "-print_final_stats=1"
        ]
    );
    let both = |_: &str| true;
    let args = run_args("hud_line", 1, &both);
    let corpora = ["target/fuzz-corpus/hud_line", "corpus/hud_line", "regressions/hud_line"];
    assert_eq!(args[4..7], corpora);
    assert!(args.contains(&"-max_total_time=60".to_owned()), "{args:?}");
}

#[test]
fn cargo_fuzz_runs_in_the_fuzz_workspace_under_its_nightly() {
    let pins =
        std::fs::read_to_string(crate::repo_root().join("fuzz/rust-toolchain.toml")).unwrap();
    let toolchain = channel(&pins).unwrap();
    assert!(toolchain.starts_with("nightly-"), "a nightly pinned by date: {toolchain}");
    assert_eq!(channel("[toolchain]\nprofile = \"minimal\"\n"), None);

    let step = building(Path::new("/repo"), &toolchain);
    let args: Vec<String> =
        step.invocation.args.iter().map(|arg| arg.to_string_lossy().into_owned()).collect();
    assert_eq!(args, ["fuzz", "build", "--dev", "--target", super::host()]);
    assert_eq!(step.invocation.cwd.as_deref(), Some(Path::new("/repo/fuzz")));
    assert_eq!(step.invocation.env, [("RUSTUP_TOOLCHAIN".into(), toolchain.into())]);
}

#[test]
fn a_run_takes_every_slot_and_gives_each_target_a_log_and_a_limit() {
    let asked = GuardOptions::default();
    let Work { options, steps, limit } =
        work(Path::new("/repo"), asked, &names(&["sim", "hud_line"]), 10, "nightly-x");
    assert_eq!(options, GuardOptions { exclusive: true, ..asked });
    assert_eq!(limit.as_secs(), 55 * 60, "its own ten minutes and the build's");
    let labels: Vec<&str> = steps.iter().map(|step| step.label.as_str()).collect();
    assert_eq!(labels, ["sim", "hud_line"], "the report finds a result by its target's name");
    for step in &steps {
        let file = Path::new("/repo/fuzz").join(log(&step.label));
        assert_eq!(step.invocation.log, Some(file), "and a log where it looks for one");
        let plain = ("CARGO_TERM_COLOR".into(), "never".into());
        assert!(step.invocation.env.contains(&plain), "{:?}", step.invocation.env);
    }
}

#[test]
fn a_missing_cargo_fuzz_is_told_before_anything_runs() {
    let build = std::fs::read_to_string(crate::repo_root().join("docs/BUILD.md")).unwrap();
    let row = build.lines().find_map(|line| line.strip_prefix("| cargo-fuzz | ")).unwrap();
    assert_eq!(row.split_whitespace().next(), Some(CARGO_FUZZ), "section 4.1's version");

    let repo = scratch("fuzz-missing");
    let mut out = Vec::new();
    let problem = installed(repo.path(), "no-such-toolchain", &mut out).unwrap_err();
    assert!(!out.is_empty(), "the first start can take minutes, so it says what it does");
    assert!(problem.starts_with("cargo-fuzz does not run under no-such-toolchain"), "{problem}");
    assert!(problem.contains(&format!("`cargo binstall cargo-fuzz@{CARGO_FUZZ}`")), "{problem}");
}

#[test]
fn a_run_names_only_known_targets_that_read_their_input() {
    let entry = |folder: &str, reads| Some(FuzzEntry { folder: format!("crates/{folder}"), reads });
    let entries = BTreeMap::from([
        ("shell_command".to_owned(), entry("eileen-shell", false)),
        ("sim".to_owned(), entry("eileen-sim", true)),
        ("lost".to_owned(), None),
    ]);
    assert_eq!(
        targets(&entries, &names(&["sim"])),
        Ok(vec![("sim".to_owned(), "eileen-sim".to_owned())])
    );
    assert_eq!(
        targets(&entries, &names(&["sim", "simm"])),
        Err("no fuzz target `simm`; the targets are lost, shell_command, sim".to_owned())
    );
    let stub = targets(&entries, &names(&["shell_command"])).unwrap_err();
    assert!(stub.contains("is a stub: its entry in eileen-shell does not read"), "{stub}");
    let lost = targets(&entries, &names(&["lost"])).unwrap_err();
    assert!(lost.contains("cargo xtask lint-repo"), "check 17 says what is wrong: {lost}");
}

#[test]
fn the_list_is_the_repository_s_targets_that_read_their_input() {
    let root = crate::repo_root();
    let list = fuzzable(&root).unwrap();
    assert!(list.contains(&"hud_line".to_owned()), "a parser that is written: {list:?}");
    assert!(list.is_sorted(), "in name order: {list:?}");
    let entries = crate::lint_repo::fuzz_entries(&root).unwrap();
    assert!(targets(&entries, &list).is_ok(), "a run takes every one of them");
}

#[test]
fn the_changes_since_a_commit_touch_the_targets_whose_code_they_edit() {
    const LOCK: &str = "[[package]]\nname = \"a\"\nsource = \"registry\"\n";
    let repo = scratch("fuzz-since");
    repo.write("Cargo.lock", LOCK);
    repo.write("Cargo.toml", "[workspace.dependencies]\nshared = { path = \"crates/shared\" }\n");
    let fuzz = "one = { path = \"../crates/one\" }\ntwo = { path = \"../crates/two\" }\n";
    repo.write("fuzz/Cargo.toml", &format!("[dependencies]\n{fuzz}"));
    for (krate, dependencies) in [("one", "shared.workspace = true\n"), ("two", "")] {
        let call = format!("{krate}::fuzz_entry::{krate}_line(data)");
        let target = format!("fuzz_target!(|data: &[u8]| {call});\n");
        repo.write(&format!("fuzz/fuzz_targets/{krate}_line.rs"), &target);
        let manifest = format!("[dependencies]\n{dependencies}");
        repo.write(&format!("crates/{krate}/Cargo.toml"), &manifest);
        // `two` is a stub.
        let input = if krate == "two" { "_data" } else { "data" };
        let entry = format!("pub fn {krate}_line({input}: &[u8]) {{}}\n");
        repo.write(&format!("crates/{krate}/src/fuzz_entry.rs"), &entry);
        repo.write(&format!("crates/{krate}/src/lib.rs"), "");
    }
    repo.write("crates/shared/src/lib.rs", "");
    repo.commit("base");
    let changes = [
        ("crates/two/src/lib.rs", "// changed\n", &["two_line"][..]),
        ("crates/shared/src/lib.rs", "// changed\n", &["one_line"]),
        ("docs/BUILD.md", "changed\n", &[]),
        ("Cargo.lock", &format!("{LOCK}version = \"2.0.0\"\n"), &["one_line", "two_line"]),
        ("Cargo.lock", &format!("{LOCK}[[package]]\nname = \"one\"\n"), &[]),
    ];
    for (at, (path, text, _)) in changes.iter().enumerate() {
        repo.branch(&format!("change-{at}"));
        repo.write(path, text);
        repo.commit(path);
        repo.checkout("main");
    }
    // What the base gains after a branch left it is not the branch's change.
    repo.write("Cargo.lock", &format!("{LOCK}version = \"3.0.0\"\n"));
    repo.commit("meanwhile");
    for (at, (path, text, expected)) in changes.into_iter().enumerate() {
        repo.checkout(&format!("change-{at}"));
        assert_eq!(touched::since(repo.path(), "main"), Ok(names(expected)), "{path}: {text}");
        let mut out = Vec::new();
        let command = FuzzCommand::Touched { base: "main".to_owned() };
        assert_eq!(super::main(repo.path(), &command, &mut out).unwrap(), ExitCode::SUCCESS);
        let printed = if expected.contains(&"one_line") { "one_line\n" } else { "" };
        assert_eq!(String::from_utf8(out).unwrap(), printed, "{path}: no stub to fuzz");
    }
    let unknown = touched::since(repo.path(), "no-such-commit").unwrap_err();
    assert!(unknown.contains("`no-such-commit` is not a commit"), "{unknown}");
}

#[test]
fn a_run_starts_with_the_root_lockfile_and_no_earlier_report() {
    let repo = scratch("fuzz-prepare");
    let root = repo.path();
    assert_eq!(prepare(root), Ok("nightly-x".to_owned()));
    let lock = std::fs::read_to_string(root.join("fuzz/Cargo.lock")).unwrap();
    assert_eq!(lock, "version = 4\n", "the root lockfile, copied");

    clear(root, &names(&["sim"])).unwrap();
    for folder in ["fuzz/target/fuzz-corpus/sim", "fuzz/target/fuzz-logs"] {
        assert!(root.join(folder).is_dir(), "{folder} exists before cargo-fuzz starts");
    }
    let (report, grown) = (format!("fuzz/{REPORT}"), "fuzz/target/fuzz-corpus/sim/input");
    for file in [&report, grown] {
        repo.write(file, "from the last run");
    }
    clear(root, &names(&["sim"])).unwrap();
    assert!(!root.join(report).exists(), "it could pass for this run's");
    assert!(root.join(grown).exists(), "the inputs earlier runs found stay");
}

#[test]
fn a_run_ends_with_the_failed_logs_and_the_report() {
    const FOUND: &str = "crash-000102030405060708090a0b0c0d0e0f10111213";
    let repo = scratch("fuzz-report");
    let all = names(&["good", "bad", "gone", "late"]);
    clear(repo.path(), &all).unwrap();
    let workspace = repo.path().join("fuzz");
    // An input found again has the name it had, so it is the log that says what this run found.
    repo.write(&format!("fuzz/artifacts/bad/{FOUND}"), "found by this run");
    repo.write("fuzz/artifacts/good/crash-0102030405060708090a0b0c0d0e0f1011121314", "an old one");
    repo.write(&format!("fuzz/{}", log("good")), "#500\tDONE   cov: 7 ft: 9\n");
    let stack = "    #0 0x0 in frame\n".repeat(TAIL_LINES - 2);
    let text = format!(
        "#40\tpulse  cov: 5 ft: 6\n==1== ERROR: libFuzzer: deadly signal\n{stack}\
         \x1b[2Jby the input\nartifact_prefix='a/'; Test unit written to a/{FOUND}\n"
    );
    repo.write(&format!("fuzz/{}", log("bad")), &text);
    let targets: Vec<(String, String)> =
        all.into_iter().map(|name| (name, "demo".to_owned())).collect();
    let ended = BTreeMap::from([("bad", false), ("gone", false), ("good", true)]);
    let mut out = Vec::new();
    report_on(&workspace, "`0123456789ab`", 10, &targets, &ended, &mut out).unwrap();

    let out = String::from_utf8(out).unwrap();
    let (tail, printed) = out.split_once("\nFuzzed ").unwrap();
    assert!(tail.starts_with("\nxtask: the end of fuzz/target/fuzz-logs/bad.log:\n"), "{tail}");
    assert!(tail.contains(&stack) && !tail.contains("pulse"), "only the log's end: {tail}");
    assert!(tail.contains("\n?[2Jby the input\n"), "which steers no terminal: {tail}");
    assert!(!tail.contains("DONE"), "a clean target's log is not printed: {tail}");
    let written = std::fs::read_to_string(workspace.join(REPORT)).unwrap();
    assert_eq!(written, format!("Fuzzed {printed}"), "the report is printed and kept");
    assert!(written.starts_with("Fuzzed 4 targets for 10 minutes each at `0123456789ab`"));
    assert!(written.contains("| `good` | clean | 500 | 7 |"), "{written}");
    assert!(written.contains(&format!("`bad` fails on `{FOUND}`")), "{written}");
    assert!(written.contains("echo Zm91bmQgYnkgdGhpcyBydW4= | base64 --decode"), "{written}");
    assert!(written.contains("\ncannot read fuzz/target/fuzz-logs/gone.log: "), "{written}");
    assert!(written.contains("| `late` | **not started** |"), "{written}");
}

#[test]
fn the_report_names_the_commit_and_says_when_the_tree_has_more() {
    let repo = scratch("fuzz-commit");
    assert_eq!(commit(repo.path()), "an unknown commit", "nothing is committed yet");
    repo.commit("base");
    let clean = commit(repo.path());
    assert!(clean.starts_with('`') && clean.ends_with('`') && clean.len() == 14, "{clean}");
    repo.write("new.rs", "");
    assert_eq!(commit(repo.path()), format!("{clean} with uncommitted changes"));
}
