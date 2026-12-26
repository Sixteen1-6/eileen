//! `weekly.yml`'s mutation run (BUILD.md section 4.6). A mistake in its scripts would only show in
//! an issue that says less than there is to say, so they are run here with stand-ins for cargo.

use std::collections::BTreeSet;

use super::nightly::WEEKLY;
use super::{BashStep, bash_step_of, job, position, steps};
use crate::repo::mem::ScratchGit;
use crate::weekly::mutants::{EVERY, OWN, PLAN};

/// What a script did: its exit code, and what it said, errors last.
type Did = (Option<i32>, String);

fn run(scratch: &ScratchGit, step: &mut BashStep) -> Did {
    let output = step.current_dir(scratch.path()).env("RUNNER_TEMP", "temp").output().unwrap();
    (output.status.code(), String::from_utf8([output.stdout, output.stderr].concat()).unwrap())
}

/// What a script has written into a file of the scratch directory.
fn written(scratch: &ScratchGit, file: &str) -> String {
    std::fs::read_to_string(scratch.path().join(file)).unwrap_or_default()
}

#[test]
fn the_run_before_is_the_last_scheduled_one_that_went_well() {
    let scratch = ScratchGit::new("mutants-last");
    let last = |answer: &str| {
        let setup = format!(
            "gh() {{
  [ \"$1 $2 $3\" = 'api repos/o/r/actions/workflows/weekly.yml/runs?event=schedule&status=success&per_page=1 --jq' ] &&
    jq --raw-output \"$4\" <<< '{answer}'
}}"
        );
        let mut step = bash_step_of(WEEKLY, "plan", "id: last\n", &setup);
        assert_eq!(run(&scratch, step.env("GH_REPO", "o/r")), (Some(0), String::new()));
        std::fs::read_to_string(scratch.path().join("outputs")).unwrap()
    };
    assert_eq!(last(r#"{"workflow_runs": []}"#), "commit=\n", "none yet");
    let one = r#"{"workflow_runs": [{"head_sha": "abc"}]}"#;
    assert!(last(one).ends_with("\ncommit=abc\n"));
}

#[test]
fn what_does_not_ship_or_only_another_system_compiles_is_left_out() {
    let scratch = ScratchGit::new("mutants-files");
    let left_out = [
        "a-mac/src/lib.rs",
        "a-win/src/lib.rs",
        "a/src/fuzz_entry.rs",
        "a/src/fuzz_entry/b.rs",
        "a/src/mac.rs",
    ];
    let left_out = left_out.map(|file| format!("crates/{file}"));
    for file in left_out.iter().map(String::as_str).chain(["crates/a/src/lib.rs", "crates/a.txt"]) {
        scratch.write(file, "");
    }
    scratch.commit("Add files");
    scratch.write("crates/a/src/not-committed.rs", "");
    // What the compiler writes for make: each file that it has read.
    let compiled = "mkdir -p target/debug/deps &&
        printf '%s\\n' 'target/a.d: crates/a/src/lib.rs' '' /registry/serde.rs: \
          crates/a/src/{lib,fuzz_entry,fuzz_entry/b}.rs: '# env-dep:A' > target/debug/deps/a.d &&
        echo crates/a-mac/src/lib.rs: > target/debug/deps/b.d &&
        echo crates/a-win/src/lib.rs: > target/debug/deps/c.d";
    let leave_out = |then: &str| {
        let check = "check --workspace --exclude eileen-e2e --exclude eileen-sim \
                     --exclude eileen-stub-harness --locked";
        let cargo = format!("cargo() {{ [ \"$*\" = '{check}' ] && {then}; }}");
        let label = "name: Leave out what does not ship or is not compiled here\n";
        run(&scratch, &mut bash_step_of(WEEKLY, "plan", label, &cargo))
    };
    assert_eq!(leave_out("return 101"), (Some(101), String::new()));
    assert_eq!(written(&scratch, "mutants.toml"), "");
    assert_eq!(leave_out(compiled), (Some(0), String::new()));
    let config: toml::Table = written(&scratch, "mutants.toml").parse().unwrap();
    let list = |key: &str| config[key].as_array().unwrap().iter().map(|one| one.as_str().unwrap());
    assert!(list("exclude_globs").eq(left_out), "{config}");
    assert!(list("exclude_re").eq(["<impl [a-z:]*Debug for "]));
}

/// The plan for what `main` got since a commit, if cargo-mutants can make these changes to it.
struct Plan {
    code: Option<i32>,
    outputs: String,
    /// What it says of itself: the commit, and how many changes there are.
    says: serde_json::Value,
    /// Those that are made.
    changes: Vec<String>,
    /// The part of the code that cargo-mutants was asked for.
    given: String,
}

fn plan(asked_for: &str, last: &str, changes: &[String]) -> Plan {
    let scratch = ScratchGit::new("mutants-plan");
    for line in ["first", "second", "third", "fourth"] {
        scratch.write("a.rs", &format!("{line}\n"));
        scratch.write("a.txt", &format!("not Rust: {line}\n"));
        scratch.commit(line);
    }
    scratch.write("all", &(changes.join("\n") + if changes.is_empty() { "" } else { "\n" }));
    let setup = "git() {
  case \"$*\" in
    'rev-list -1 --first-parent --before=7 days ago HEAD') command git rev-parse HEAD~3 ;;
    *) command git \"$@\" ;;
  esac
}
cargo() {
  case \"$*\" in
    'mutants --list --json --config mutants.toml --in-diff new.diff')
      jq --raw-input --null-input '[inputs | {name: .}]' all ;;
    '--locked xtask weekly-plan')
      jq --raw-output '.[].name | select(contains(\"/windows.rs:\") | not)
        | if contains(\"gone.rs\") then error else . end' ;;
    *) return 2 ;;
  esac
}";
    let mut step = bash_step_of(WEEKLY, "plan", "id: plan\n", setup);
    step.env("ASKED_FOR", asked_for).env("LAST", last).env("MOST", "3").env("SIZE", "200");
    let (code, said) = run(&scratch, &mut step);
    assert!(code != Some(0) || said == written(&scratch, "plan/plan.json"), "{said}");
    Plan {
        code,
        outputs: written(&scratch, "outputs"),
        says: serde_json::from_str(&said).unwrap_or_default(),
        changes: written(&scratch, "plan/changes").lines().map(str::to_owned).collect(),
        given: written(&scratch, "new.diff"),
    }
}

/// So many changes, each to a line of its own.
fn changes(count: u32) -> Vec<String> {
    (0..count).map(|line| format!("crates/a/src/lib.rs:{line}:5: replace a with b")).collect()
}

#[test]
fn what_main_got_since_the_last_scheduled_run_is_changed() {
    for (asked_for, last, since) in
        [("", "", "first"), ("", "HEAD~2", "second"), ("HEAD~1", "HEAD~2", "third")]
    {
        let plan = plan(asked_for, last, &changes(1));
        assert_eq!(plan.code, Some(0));
        let given = plan.given;
        assert!(given.ends_with(&format!("\n-{since}\n+fourth\n")), "{given}");
        assert!(!given.contains("not Rust"), "{given}");
        assert_eq!(plan.says["since"].as_str().map(str::len), Some(40), "{}", plan.says);
    }
    let wrong = plan("no-such-commit", "", &changes(1));
    assert_eq!((wrong.code, wrong.outputs.as_str()), (Some(128), ""));
}

#[test]
fn the_changes_are_split_over_as_many_runners_as_there_may_be() {
    for (count, made, parts) in [
        (0, 0, "[]"),
        (1, 1, "[0]"),
        (200, 200, "[0]"),
        (201, 201, "[0,1]"),
        (600, 600, "[0,1,2]"),
        (601, 600, "[0,1,2]"),
    ] {
        let plan = plan("", "", &changes(count));
        assert_eq!(plan.code, Some(0));
        assert_eq!(plan.outputs, format!("parts={parts}\n"));
        assert_eq!((plan.changes.len(), &plan.says["changes"]), (made, &count.into()));
        assert!(plan.changes.is_sorted(), "neighbors go together: {:?}", plan.changes);
    }
}

#[test]
fn a_change_to_what_linux_does_not_compile_is_none() {
    let mut all = changes(601);
    all.extend((0..100).map(|line| format!("crates/a/src/windows.rs:{line}:5: replace a with b")));
    let plan = plan("", "", &all);
    assert_eq!((plan.code, &plan.says["changes"]), (Some(0), &601.into()));
    assert_eq!(plan.changes.len(), 600);
    assert!(plan.changes.iter().all(|change| !change.contains("windows")), "{:?}", plan.changes);
}

/// Or the run would say that there was nothing to change.
#[test]
fn a_list_that_cannot_be_read_ends_the_run() {
    let plan = plan("", "", &["crates/a/src/gone.rs:1:5: replace a with b".to_owned()]);
    assert_eq!((plan.code, plan.outputs.as_str()), (Some(5), ""));
}

/// What is said of one of them is mostly what is to say of the others too.
#[test]
fn one_change_is_made_to_each_line_and_it_can_be_any() {
    let mut all = Vec::new();
    for line in 0..100 {
        for file in ["a.rs", "b.rs"] {
            for what in ["with: x", "with: y"] {
                all.push(format!("{file}:{line}:{}: replace {what}", all.len()));
            }
        }
    }
    let changes = plan("", "", &all).changes;
    let place = |change: &String| change.rsplitn(3, ": ").last().unwrap().to_owned();
    let line = |change: &String| place(change).rsplit_once(':').unwrap().0.to_owned();
    assert_eq!(changes.iter().map(line).collect::<BTreeSet<_>>().len(), 200);
    assert_eq!(changes.len(), 200);
    let first = changes.iter().filter(|change| change.ends_with('x')).count();
    assert!((50..150).contains(&first), "{first} of 200 are the first one of their line");
    let more: Vec<String> = (0..700).map(|line| format!("{line:03}.rs:1:1: replace")).collect();
    let made = plan("", "", &more).changes;
    assert!(made[0].as_str() < "050" && made[599].as_str() > "650", "from anywhere: {made:?}");
}

/// Stand-ins for what the fence is made of. Those that it calls itself, as a program of its own,
/// are in its environment. `unshare` is a file in the scratch directory.
const FENCE: &str = r#"
unset TMPDIR
unshare() { :; }
awk() { echo 'MemTotal: 16000 kB' | command awk "$1"; }
sudo() {
  [ "$1" = tee ] || { echo "sudo $*" >&2; return; }
  read -r value
  echo "$value"
  echo "$2: $value" >&2
  [ "$2" != "$REFUSED" ]
}
git() { echo "git $*" >&2; return 1; } # A test has left a folder that nobody may open.
mkdir() { if [ "$1" = /tmp/fence ]; then echo "mkdir $*" >&2; else command mkdir "$@"; fi; }
setsid() { "$@"; }
cargo() { printf '<%s>' "$TMPDIR" "$@" >&2; return 7; }
export -f sudo git mkdir setsid cargo
"#;

/// Only a runner can show that nothing gets out. What is behind the fence, and what a command there
/// is given, shows here.
#[test]
fn a_test_can_take_neither_all_of_the_memory_nor_the_runner() {
    let scratch = ScratchGit::new("mutants-fence");
    let unshare = "#!/usr/bin/env bash
echo \"${*:1:7}: $$\" >&2
shift 4
unset TMPDIR # as the loader does for a program with a capability
exec \"$@\"
";
    for (file, content) in [("unshare", unshare), ("target/tmp/left", ""), ("temp/plan", "")] {
        scratch.write(file, content);
    }
    // A command there: what is done for it, up to where its number shows, and what comes after that.
    let entered = |did: &Did| -> (Vec<String>, String) {
        assert_eq!(did.0, Some(7), "as the command ends: {}", did.1);
        let (before, after) = did.1.split_once("cgroup.procs: ").unwrap();
        let (number, after) = after.split_once('\n').unwrap();
        // Without its `trap` the first process would not hear that the tests take too long.
        let first = r#"bash -c trap exit TERM; TMPDIR=/tmp/fence setsid "$@" & wait $!"#;
        let expected = format!("--pid --fork --kill-child --mount-proc {first}: {number}\n");
        let after = after.strip_prefix(&expected).unwrap_or_else(|| panic!("{}", did.1));
        (before.lines().map(str::to_owned).collect(), after.to_owned())
    };
    let label = "name: Fence in what the tests start\n";
    let mut step = bash_step_of(WEEKLY, "mutants", label, FENCE);
    let (made, version) = entered(&run(&scratch, &mut step));
    let empties = [
        "git clean -dfq",
        "sudo rm -rf /tmp/fence target/tmp/left",
        "mkdir /tmp/fence",
        "/sys/fs/cgroup/fence/",
    ];
    let expected = [
        "12000K",
        "0",
        "10000",
        "sudo setcap cap_sys_admin+ep temp/fence/unshare",
        "sudo mkdir /sys/fs/cgroup/fence",
        "/sys/fs/cgroup/fence/memory.max: 12000K",
        "/sys/fs/cgroup/fence/memory.swap.max: 0",
        "/sys/fs/cgroup/fence/pids.max: 10000",
    ];
    assert_eq!(made, [expected.as_slice(), &empties].concat());
    assert_eq!(version, "</tmp/fence><--version>");

    let command = |refused: &str| {
        let script = format!("{FENCE}\ntemp/fence/cargo nextest 'a b' '' '$(c)'");
        let mut command = std::process::Command::new("bash");
        command.args(["-c", &script]).env("REFUSED", refused);
        run(&scratch, &mut BashStep(command))
    };
    // cargo-mutants reads what cargo prints, so nothing else may be printed.
    let (before, after) = entered(&command(""));
    assert_eq!(before, empties);
    assert_eq!(after, "</tmp/fence><nextest><a b><><$(c)>");
    // Better no command than one that has all of the memory.
    let refused = command("/sys/fs/cgroup/fence/cgroup.procs");
    assert_eq!((refused.0, refused.1.contains("nextest")), (Some(1), false), "{}", refused.1);
}

/// Stand-ins for what the step that makes the changes calls. Each run of cargo-mutants says for
/// which folder it is, in how many seconds it has to end, whether it is in CI and with which tests,
/// and then what it changes. It takes `TAKES` seconds and ends with the code that the file `codes`
/// has for the folder. As one that is killed does, it leaves its last change behind.
const STAND_INS: &str = r#"
unset SECONDS # which stops the clock
SECONDS=0
temp/fence/cargo() { behind=fence cargo "$@"; }
cargo-mutants() { if [ "$CARGO" = temp/fence/cargo ]; then behind=fence cargo "$@"; fi; }
timeout() {
  [ "$1 $2 $3" = '--foreground --signal=INT --kill-after=2m' ] || return 99
  limit=$4
  SECONDS=$((SECONDS + TAKES))
  "${@:5}"
}
ends() { return "$(grep "^$1 " codes | cut -d ' ' -f 2 | grep . || echo 0)"; }
cargo() {
  case "$*" in
    'tree --workspace --invert '*' --prefix none --locked')
      printf '%s v0.0.0 (/repo)\n' "$4" $(cat "users/$4")
      ends tree ;;
    'mutants --list --colors never --package '*)
      grep -E "^(crates/)?$6/" known | sort > all
      if [ "$7 $8" = '--iterate --output' ]; then comm -23 all "$9/mutants.out/caught.txt"
      else cat all; fi ;;
    'mutants --iterate --output '*' --package '*' --shuffle --in-place --test-tool nextest '\
'--timeout 900 --annotations none --cargo-arg=--locked'*)
      [ "$behind" = fence ] || return 96
      [ -z "$(git status --short)" ] || return 98
      if [ -z "$CI" ]; then
        [ ! -e target/debug/eileen ] || return 98
        mkdir -p target/debug
        echo > target/debug/eileen
      fi
      made="$(cargo mutants --list --colors never --package "$6" --iterate --output "$4")"
      echo "${4#temp/} $limit ${CI:-local}" "${@:16}"
      sed 's/^/  /' <<< "$made"
      sort missed | comm -12 - <(echo "$made") > "$4/mutants.out/missed.txt"
      echo >> code.rs
      ends "${4#temp/}" ;;
    'nextest run --workspace --locked --status-level slow')
      [ "$behind" = fence ] || return 96
      [ -z "$(git status --short)" ] || return 98
      echo "all 0 ${CI:-local}"
      ends all ;;
    *) return 97 ;;
  esac
}
"#;

/// The crates that use each one, as the stand-in for cargo names them.
const USERS: [(&str, &str); 7] = [
    ("eileen-a", "eileen-a-b"),
    ("eileen-a-b", ""),
    ("eileen-cli", ""),
    ("eileen-core", "eileen-cli eileen-sim eileen-cli"),
    ("eileen-shim", ""),
    ("eileen-speech", ""),
    ("xtask", ""),
];

/// A change to a line of a crate.
fn of(crate_: &str, line: u32) -> String {
    let folder = if crate_ == "xtask" { "" } else { "crates/" };
    let what = r#"replace <impl A for B<'_>>::c[0] -> Option<&str> with Some("\d") | ^x$"#;
    format!("{folder}{crate_}/src/crates/xtask/a.rs:{line}:5: {what}")
}

/// A runner for a plan with these changes. cargo knows one more of each crate.
fn runner(planned: &[String]) -> ScratchGit {
    let scratch = ScratchGit::new("mutants-part");
    scratch.write("code.rs", "");
    scratch.write(".gitignore", "all\ncodes\nknown\nmissed\noutputs\ntarget\ntemp\nusers\n");
    scratch.commit("Add code");
    let mut known = planned.to_vec();
    for (crate_, users) in USERS {
        scratch.write(&format!("users/{crate_}"), users);
        known.push(of(crate_, 999));
    }
    scratch.write("known", &(known.join("\n") + "\n"));
    scratch.write("temp/plan/changes", &(planned.join("\n") + "\n"));
    scratch
}

/// One run of cargo-mutants: its folder, the seconds that it had, whether it was in CI and with
/// which tests, and its changes. All of the tests without a change are one too, `all`.
type Run = (String, u32, String, Vec<String>);

/// Runs the step for the first six changes. The tests of their own crate do not notice `missed`.
fn mutate(scratch: &ScratchGit, missed: &[String], codes: &str, takes: u32) -> (Did, Vec<Run>) {
    mutate_part(0, scratch, missed, codes, takes)
}

fn mutate_part(
    part: u32,
    scratch: &ScratchGit,
    missed: &[String],
    codes: &str,
    takes: u32,
) -> (Did, Vec<Run>) {
    for folder in ["temp/own", "temp/every", "target"] {
        std::fs::remove_dir_all(scratch.path().join(folder)).unwrap_or_default();
    }
    scratch.write("missed", &(missed.join("\n") + "\n"));
    scratch.write("codes", codes);
    let label = "name: Make each change and run the tests\n";
    let mut step = bash_step_of(WEEKLY, "mutants", label, STAND_INS);
    step.env("PART", part.to_string()).env("SIZE", "6").env("CI", "true");
    let did = run(scratch, step.env("TAKES", takes.to_string()));
    let mut runs = Vec::<Run>::new();
    for line in did.1.lines() {
        let words: Vec<&str> = line.splitn(3, ' ').collect();
        match (line.strip_prefix("  "), words.as_slice()) {
            (Some(change), _) => runs.last_mut().unwrap().3.push(change.to_owned()),
            (None, [folder, seconds, with]) if seconds.parse::<u32>().is_ok() => {
                runs.push(((*folder).into(), seconds.parse().unwrap(), (*with).into(), vec![]));
            }
            _ => {}
        }
    }
    (did, runs)
}

#[test]
fn what_the_own_tests_of_a_crate_miss_is_tried_with_all_that_can_notice() {
    let [a, a_b, cli, core, other, xtask] = [
        of("eileen-a", 1),
        of("eileen-a-b", 2),
        of("eileen-cli", 3),
        of("eileen-core", 4),
        of("eileen-core", 5),
        of("xtask", 6),
    ];
    let scratch = runner(&[
        a.clone(),
        a_b.clone(),
        cli.clone(),
        core.clone(),
        other.clone(),
        xtask.clone(),
        of("eileen-shim", 7),
    ]);
    let missed = [&a, &cli, &core, &xtask].map(Clone::clone);
    let (did, mut runs) = mutate(&scratch, &missed, "", 100);
    assert_eq!(did.0, Some(0), "{}", did.1);
    let seconds: Vec<u32> = runs.iter().map(|run| run.1).collect();
    let expected = [10_800, 10_700, 10_600, 10_500, 10_400, 0, 17_500, 17_400, 17_300];
    assert_eq!(seconds, expected, "{}", did.1);

    let again = |tests: &str| {
        let tests: Vec<String> =
            tests.split(' ').map(|name| format!("package(eileen-{name})")).collect();
        format!("true --baseline=skip --test-workspace=true -- -E {}", tests.join("|"))
    };
    let (own, every) = runs.split_at_mut(5);
    own.sort();
    every[1..].sort();
    let expected = [
        // Nothing uses these two, so their own tests are all that there are.
        ("every/eileen-a-b", "local".to_owned(), vec![a_b]),
        ("every/xtask", "local".to_owned(), vec![xtask]),
        ("own/eileen-a", "local".to_owned(), vec![a.clone()]),
        ("own/eileen-cli", "local".to_owned(), vec![cli.clone()]),
        ("own/eileen-core", "local".to_owned(), vec![core.clone(), other]),
        ("all", "true".to_owned(), vec![]),
        ("every/eileen-a", again("a a-b"), vec![a]),
        // Tests of other crates start the programs that these are part of.
        ("every/eileen-cli", again("cli shell-linux speech"), vec![cli]),
        ("every/eileen-core", again("cli core shell-linux sim speech"), vec![core]),
    ];
    let runs: Vec<_> = runs.into_iter().map(|(at, _, with, changes)| (at, with, changes)).collect();
    let expected = expected.map(|(at, with, changes)| (at.to_owned(), with, changes));
    assert_eq!(runs, expected);

    let (did, runs) = mutate(&scratch, &[], "", 100);
    assert_eq!((did.0, runs.len()), (Some(0), 5), "all is noticed: {}", did.1);
    let next = mutate_part(1, &scratch, &[], "", 100).1;
    let expected = ("own/eileen-shim", 10_800, "local", vec![of("eileen-shim", 7)]);
    assert_eq!(next, [(expected.0.into(), expected.1, expected.2.into(), expected.3)]);
}

#[test]
fn what_goes_wrong_with_one_crate_does_not_keep_the_others_from_being_tried() {
    let planned = [of("eileen-a", 1), of("eileen-core", 2), of("xtask", 3)];
    let scratch = runner(&planned);
    let failed = |did: &Did| -> BTreeSet<String> {
        let (_, crates) = did.1.split_once("::error::Not all changes could be tried in ").unwrap();
        crates.split_whitespace().map(str::to_owned).collect()
    };
    // Unnoticed, tests that did not end, and no time left are what the run is for.
    let codes = "own/eileen-a 2\nevery/xtask 3\nevery/eileen-core 124\n";
    let (did, runs) = mutate(&scratch, &planned, codes, 60);
    assert_eq!((did.0, runs.len()), (Some(0), 6), "{}", did.1);
    // The tests fail without a change, for one.
    for (codes, crates) in [
        ("own/eileen-a 4", vec!["eileen-a"]),
        (
            "every/eileen-a 1\nevery/xtask 137\nown/eileen-core 101",
            vec!["eileen-a", "eileen-core", "xtask"],
        ),
    ] {
        let (did, runs) = mutate(&scratch, &planned, codes, 60);
        assert_eq!((did.0, runs.len()), (Some(1), 6), "{}", did.1);
        assert!(failed(&did).iter().eq(crates), "{}", did.1);
    }
    // cargo-mutants does not know one of the changes.
    let known = written(&scratch, "known");
    scratch.write("known", &known.replace(&(planned[0].clone() + "\n"), ""));
    let (did, runs) = mutate(&scratch, &planned, "", 60);
    assert_eq!((did.0, runs.len()), (Some(1), 4), "{}", did.1);
    assert!(did.1.contains(&format!("\n< {}\n", planned[0])), "{}", did.1);
    assert!(failed(&did).iter().eq(["eileen-a"]), "{}", did.1);
}

/// The tests fail as they are, or cargo does not say who uses a crate.
#[test]
fn a_run_that_cannot_tell_what_a_test_notices_ends() {
    let planned = [of("eileen-a", 1), of("eileen-core", 2)];
    let scratch = runner(&planned);
    for (codes, code, runs_) in [("all 100", 100, 3), ("tree 101", 101, 0)] {
        let (did, runs) = mutate(&scratch, &planned, codes, 60);
        assert_eq!((did.0, runs.len()), (Some(code), runs_), "{}", did.1);
    }
}

/// A runner with changes to so many crates, none of which their own tests notice.
fn busy_runner() -> (ScratchGit, [String; 5]) {
    let planned = ["eileen-a", "eileen-cli", "eileen-core", "eileen-shim", "eileen-speech"];
    let planned = planned.map(|crate_| of(crate_, 1));
    (runner(&planned), planned)
}

#[test]
fn no_change_is_begun_in_the_last_minute() {
    let (scratch, planned) = busy_runner();
    let seconds = |takes: u32| -> Vec<u32> {
        let (did, runs) = mutate(&scratch, &planned, "", takes);
        assert_eq!(did.0, Some(0), "{}", did.1);
        runs.iter().map(|run| run.1).collect()
    };
    assert_eq!(seconds(5_370)[..3], [10_800, 5_430, 60]);
    assert_eq!(seconds(5_371)[..3], [10_800, 5_429, 0]);
    assert_eq!(seconds(8_970), [10_800, 1_830, 0, 60]);
    assert_eq!(seconds(8_971), [10_800, 1_829, 0]);
}

#[test]
fn what_there_is_no_time_for_is_not_the_same_every_week() {
    let (scratch, planned) = busy_runner();
    let order = || {
        let (_, runs) = mutate(&scratch, &planned, "", 100);
        runs.iter().map(|run| run.0.clone()).collect::<Vec<_>>()
    };
    let (one, other) = (order(), order());
    assert_eq!(one.iter().collect::<BTreeSet<_>>(), other.iter().collect());
    assert!(one != other || one != order(), "{one:?}");
}

/// A test asks for `CI`, which always has it, where a program of another crate may not be built.
#[test]
fn a_change_to_a_program_is_tried_with_the_tests_that_start_it() {
    let root = crate::repo_root();
    let crates: Vec<String> = std::fs::read_dir(root.join("crates"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    let tests = |crate_: &str| -> String {
        let mut folders = vec![root.join("crates").join(crate_).join("tests")];
        let mut sources = String::new();
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
                match std::fs::read_to_string(entry.path()) {
                    Ok(source) => sources.push_str(&source),
                    Err(_) => folders.push(entry.path()),
                }
            }
        }
        sources
    };
    let starts: BTreeSet<&String> =
        crates.iter().filter(|crate_| tests(crate_).contains("var_os(\"CI\")")).collect();
    let started: BTreeSet<&str> = crates
        .iter()
        .filter(|crate_| root.join("crates").join(crate_).join("src/main.rs").exists())
        .filter(|program| {
            let quoted = format!("\"{}\"", program.trim_end_matches("-cli"));
            starts.iter().any(|crate_| crate_ != program && tests(crate_).contains(&quoted))
        })
        .map(|program| program.strip_prefix("eileen-").unwrap())
        .collect();
    let script = job(WEEKLY, "mutants").join("\n");
    let started =
        format!("grep -qxE 'eileen-({})'", started.into_iter().collect::<Vec<_>>().join("|"));
    assert!(script.contains(&started), "{started}");
    let starts: Vec<&str> = starts.into_iter().map(String::as_str).collect();
    let starts = format!("users+=$'\\n{}'", starts.join("\\n"));
    assert!(script.contains(&starts), "{starts}");
}

/// GitHub keeps nothing of a job that reaches its limit.
#[test]
fn a_runner_ends_well_before_github_stops_it() {
    let mutants = job(WEEKLY, "mutants");
    let mut minutes =
        mutants.iter().filter_map(|line| line.trim().strip_prefix("timeout-minutes: "));
    let limit: u32 = minutes.next().unwrap().parse().unwrap();
    let until = mutants.iter().filter_map(|line| line.trim().strip_prefix("left=$(("));
    let until = until.map(|line| line.split(' ').next().unwrap().parse::<u32>().unwrap());
    let until = until.max().unwrap() / 60;
    // To get ready takes ten minutes, and to stop two.
    assert!(limit >= until + 30, "{limit} minutes, and the last change begins after {until}");
}

#[test]
fn each_job_takes_up_what_the_one_before_leaves() {
    let lines = |name| -> Vec<&str> { job(WEEKLY, name).iter().map(|line| line.trim()).collect() };
    for (name, line) in [
        ("plan", "parts: ${{ steps.plan.outputs.parts }}"),
        ("plan", "ASKED_FOR: ${{ inputs.since }}"),
        ("plan", "LAST: ${{ steps.last.outputs.commit }}"),
        ("mutants", "needs: [plan]"),
        ("mutants", "if: needs.plan.outputs.parts != '[]'"),
        ("mutants", "fail-fast: false # each has changes of its own"),
        ("mutants", "part: ${{ fromJSON(needs.plan.outputs.parts) }}"),
        ("mutants", "PART: ${{ matrix.part }}"),
        // nextest fails where there are none, which would pass for a test that fails.
        ("mutants", "NEXTEST_NO_TESTS: pass # a crate without tests notices nothing"),
        ("mutants", "NEXTEST_RETRIES: 1 # nor does a test that fails now and then"),
    ] {
        assert!(lines(name).contains(&line), "{name}: {line}");
    }
    assert_eq!(WEEKLY.matches(" SIZE: ").count(), 1, "a part is as long as the plan has it");
    let (plan, mutants) = (steps(&job(WEEKLY, "plan")), steps(&job(WEEKLY, "mutants")));
    // Without all of the history there is nothing to compare with.
    position(&plan, &["uses: actions/checkout@", "\nfetch-depth: 0 #"]);
    // A name that one version gives a change may be nothing to another.
    for steps in [&plan, &mutants] {
        position(steps, &["tool: cargo-mutants@27.1.0"]);
    }
    let keeps = |steps: &[String], what: String| {
        steps[position(steps, &["uses: actions/upload-artifact@", &what])].clone()
    };
    keeps(&plan, format!("\nname: {PLAN}\npath: plan/\n"));
    let taken = format!("--name {PLAN} \\\n--dir \"$RUNNER_TEMP/plan\"\n");
    assert_eq!(position(&mutants, &["gh run download \"$GITHUB_RUN_ID\" ", &taken]), 0);
    // An artifact begins at the folder that all of its paths have in common.
    let folders = "\npath: |\n${{ runner.temp }}/own/\n${{ runner.temp }}/every/\n";
    let kept = keeps(&mutants, "\nname: mutants-${{ matrix.part }}".to_owned() + folders);
    assert!(kept.contains("\nif: ${{ !cancelled() }}\n"), "also after a failure: {kept}");
    assert_eq!([OWN, EVERY], ["own", "every"]);
}

#[test]
fn the_report_is_made_whatever_the_mutation_run_has_kept() {
    let scratch = ScratchGit::new("mutants-report");
    let said = |planned: &str, download: i32| {
        let setup = format!(
            "gh() {{ echo \"$*\" > asked; return {download}; }}\ncargo() {{ echo \"$*\"; }}"
        );
        let mut step = bash_step_of(WEEKLY, "report", "GH_TOKEN: ${{ github.token }}\n", &setup);
        step.env("PLANNED", planned);
        run(&scratch, step.env("GITHUB_REPOSITORY", "o/r").env("GITHUB_RUN_ID", "7"))
    };
    let without = "--locked xtask weekly-report --repo o/r --run 7";
    for planned in ["failure", "cancelled", "skipped"] {
        assert_eq!(said(planned, 1), (Some(0), format!("{without}\n")));
        assert_eq!(written(&scratch, "asked"), "");
    }
    // Told of all the same, and then the job fails.
    for download in [0, 1] {
        let with = format!("{without} --mutants mutants\n");
        assert_eq!(said("success", download), (Some(download), with));
        let asked = "run download 7 --repo o/r --pattern mutants-* --dir mutants\n";
        assert_eq!(written(&scratch, "asked"), asked);
    }
    let report = steps(&job(WEEKLY, "report"));
    position(&report, &["\nPLANNED: ${{ needs.plan.result }}\n"]);
}
