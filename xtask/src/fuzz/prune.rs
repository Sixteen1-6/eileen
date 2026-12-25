//! `cargo xtask fuzz --prune <target>...`: drops from the inputs that runs have found those that
//! add nothing to the others. A run keeps every input that reaches something new, and what comes
//! later often reaches the same and more, so what several runs have found is largely of no more use.
//!
//! libFuzzer's merge does it. It goes through the inputs from the smallest to the largest, the
//! committed seeds and regressions included, and copies each one that reaches something new into
//! an empty folder, which then takes the place of what was found. If one of them fails, all stay.
//! libFuzzer would leave it out, so while a parser is broken a prune would drop what it fails on.

use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;

use super::{GROWN, LOGS, WORKSPACE, Work, fuzzer_args, installed, prepare, to_run};
use crate::cli::GuardOptions;
use crate::guard::Ran;
use crate::report::grouped;

/// Where a merge gathers what it keeps of each target's inputs, from the fuzz workspace.
const PRUNED: &str = "target/fuzz-pruned";

/// What libFuzzer writes at the end of a merge in which no input failed. It makes a new attempt
/// after each one that does.
const NONE_FAILED: &str = "MERGE-OUTER: successful in 1 attempt(s)";

/// Prunes what was found for `names`, side by side, and says how much is left.
pub(super) fn main(
    root: &Path,
    options: GuardOptions,
    names: &[String],
    out: &mut dyn Write,
) -> Result<ExitCode, String> {
    to_run(root, names)?;
    let toolchain = prepare(root)?;
    let workspace = root.join(WORKSPACE);
    clear(&workspace, names)
        .map_err(|error| format!("cannot make room for a prune in {WORKSPACE}/target: {error}"))?;
    installed(root, &toolchain, out)?;
    let line = format!("cargo xtask fuzz --prune {}", names.join(" "));
    let ran = work(root, options, names, &toolchain).run(&line, out)?;
    put(&workspace, ran, out)
        .and_then(|ran| crate::cargo_run::finish(&ran, &mut io::sink()))
        .map_err(|error| error.to_string())
}

/// The merge of what was found for each of `names`.
fn work(root: &Path, options: GuardOptions, names: &[String], toolchain: &str) -> Work {
    let exists = |path: &str| root.join(WORKSPACE).join(path).is_dir();
    let merges = names.iter().map(|name| (name, args(name, &exists), log(name)));
    Work::new(root, options, toolchain, 0, merges)
}

/// cargo-fuzz's arguments for one merge: the empty folder that takes what is kept, then what was
/// found and what is committed.
fn args(target: &str, exists: &dyn Fn(&str) -> bool) -> Vec<String> {
    let folders = [PRUNED, GROWN].map(|folder| format!("{folder}/{target}"));
    fuzzer_args(target, folders, exists, &["-merge=1"])
}

/// The log of a target's merge, from the fuzz workspace. The log of its run stays as it is.
fn log(target: &str) -> String {
    format!("{LOGS}/{target}.prune.log")
}

/// Makes the folders that a merge reads and writes, since libFuzzer does not, and empties those
/// that take what it keeps.
fn clear(workspace: &Path, targets: &[String]) -> io::Result<()> {
    match std::fs::remove_dir_all(workspace.join(PRUNED)) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        Ok(()) | Err(_) => {}
    }
    std::fs::create_dir_all(workspace.join(LOGS))?;
    for target in targets {
        for folder in [PRUNED, GROWN] {
            std::fs::create_dir_all(workspace.join(folder).join(target))?;
        }
    }
    Ok(())
}

/// Puts what each merge has kept in the place of all that was found for its target, and says how
/// many inputs those were and are. A target whose inputs all stay counts as failed.
fn put(workspace: &Path, mut ran: Ran, out: &mut dyn Write) -> io::Result<Ran> {
    if let Ran::Steps(ended) | Ran::CutShort(ended) = &mut ran {
        for (target, passed) in ended {
            let kept = keep(workspace, target, *passed);
            *passed = kept.is_ok();
            writeln!(out, "fuzz: {target}: {}", kept.unwrap_or_else(|problem| problem))?;
        }
    }
    Ok(ran)
}

fn keep(workspace: &Path, target: &str, merged: bool) -> Result<String, String> {
    let log = log(target);
    let none_failed = std::fs::read(workspace.join(&log))
        .is_ok_and(|text| String::from_utf8_lossy(&text).contains(NONE_FAILED));
    if !merged || !none_failed {
        return Err(format!(
            "all inputs stay, since the merge or one of them failed: {WORKSPACE}/{log}"
        ));
    }
    replace(workspace, target)
        .map_err(|error| format!("cannot put aside the inputs that add nothing: {error}"))
}

fn replace(workspace: &Path, target: &str) -> io::Result<String> {
    let [pruned, found] = [PRUNED, GROWN].map(|folder| workspace.join(folder).join(target));
    let count =
        |folder: &Path| std::fs::read_dir(folder).map(|files| grouped(files.count() as u64));
    let said = format!("{} inputs before, {} after", count(&found)?, count(&pruned)?);
    // Nothing is deleted before the others are in its place.
    let old = pruned.with_extension("old");
    std::fs::rename(&found, &old)?;
    std::fs::rename(&pruned, &found)?;
    std::fs::remove_dir_all(&old)?;
    Ok(said)
}

#[cfg(test)]
mod tests {
    use super::{args, clear, log, put, work};
    use crate::cli::GuardOptions;
    use crate::fuzz::{Work, host};
    use crate::guard::Ran;
    use crate::repo::mem::ScratchGit;

    /// A fuzz workspace in which runs have found the inputs `a`, `b` and `c` for `sim`, and a merge
    /// has kept these of them.
    fn merged(label: &str, kept: &[&str]) -> ScratchGit {
        let workspace = ScratchGit::new(label);
        clear(workspace.path(), &["sim".to_owned()]).unwrap();
        for input in ["a", "b", "c"] {
            workspace.write(&format!("target/fuzz-corpus/sim/{input}"), input);
        }
        for input in kept {
            workspace.write(&format!("target/fuzz-pruned/sim/{input}"), input);
        }
        workspace.write(&log("sim"), &ended_in(1));
        workspace
    }

    /// The end of a merge's log after so many attempts, as libFuzzer writes it.
    fn ended_in(attempts: u32) -> String {
        format!(
            "MERGE-OUTER: attempt {attempts}\nMERGE-OUTER: successful in {attempts} attempt(s)\n"
        )
    }

    /// Puts what the merge for `sim` has kept in place. Returns whether that went well, and what it
    /// says.
    fn told(workspace: &ScratchGit, ended_well: bool) -> (bool, String) {
        let mut out = Vec::new();
        let ran = Ran::Steps(vec![("sim".to_owned(), ended_well)]);
        let ran = put(workspace.path(), ran, &mut out).unwrap();
        (ran.passed(), String::from_utf8(out).unwrap())
    }

    fn found(workspace: &ScratchGit) -> Vec<String> {
        let files = std::fs::read_dir(workspace.path().join("target/fuzz-corpus/sim")).unwrap();
        let mut names: Vec<String> =
            files.map(|file| file.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names
    }

    #[test]
    fn a_merge_reads_all_there_is_and_writes_to_a_folder_and_a_log_of_its_own() {
        let expected = [
            "run",
            "--target",
            host(),
            "sim",
            "target/fuzz-pruned/sim",
            "target/fuzz-corpus/sim",
            "corpus/sim",
            "--",
            "-merge=1",
            "-timeout=30",
            "-rss_limit_mb=2048",
        ];
        assert_eq!(args("sim", &|path| path == "corpus/sim"), expected);
        let both = args("sim", &|_| true);
        assert_eq!(both[4..8], [expected[4], expected[5], expected[6], "regressions/sim"]);

        let root = std::path::Path::new("/repo");
        let names = ["sim".to_owned()];
        let asked = GuardOptions::default();
        let Work { options, steps, limit } = work(root, asked, &names, "nightly-x");
        assert!(options.exclusive);
        assert_eq!(limit.as_secs(), 45 * 60, "a build's");
        assert_ne!(log("sim"), crate::fuzz::log("sim"), "the run's stays as it is");
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].invocation.log, Some(root.join("fuzz").join(log("sim"))));
    }

    #[test]
    fn what_a_merge_keeps_takes_the_place_of_what_was_found() {
        let workspace = merged("fuzz-prune", &["b"]);
        assert_eq!(told(&workspace, true), (true, "fuzz: sim: 3 inputs before, 1 after\n".into()));
        assert_eq!(found(&workspace), ["b"]);
        let left = std::fs::read_dir(workspace.path().join("target/fuzz-pruned")).unwrap();
        assert_eq!(left.count(), 0, "the others are gone");
    }

    /// While a parser is broken, a merge leaves out what it fails on, which can be most of it.
    #[test]
    fn a_merge_that_fails_or_meets_a_failing_input_costs_nothing() {
        let said = "fuzz: sim: all inputs stay, since the merge or one of them failed: \
                    fuzz/target/fuzz-logs/sim.prune.log\n";
        for (ended_well, attempts) in [(false, Some(1)), (true, Some(2)), (true, None)] {
            let workspace = merged("fuzz-prune-failed", &["b"]);
            match attempts {
                Some(attempts) => workspace.write(&log("sim"), &ended_in(attempts)),
                None => std::fs::remove_file(workspace.path().join(log("sim"))).unwrap(),
            }
            assert_eq!(told(&workspace, ended_well), (false, said.to_owned()), "{attempts:?}");
            assert_eq!(found(&workspace), ["a", "b", "c"]);
        }
    }

    #[test]
    fn what_was_found_stays_if_it_cannot_be_replaced() {
        let workspace = merged("fuzz-prune-stuck", &["b"]);
        workspace.write("target/fuzz-pruned/sim.old/in-the-way", "");
        let (pruned, said) = told(&workspace, true);
        assert!(!pruned, "{said}");
        let problem = "fuzz: sim: cannot put aside the inputs that add nothing: ";
        assert!(said.starts_with(problem), "{said}");
        assert_eq!(found(&workspace), ["a", "b", "c"]);
    }

    #[test]
    fn a_prune_starts_from_an_empty_folder() {
        let workspace = merged("fuzz-prune-clear", &["left by an earlier one"]);
        clear(workspace.path(), &["sim".to_owned()]).unwrap();
        assert_eq!(found(&workspace), ["a", "b", "c"]);
        let pruned = std::fs::read_dir(workspace.path().join("target/fuzz-pruned/sim")).unwrap();
        assert_eq!(pruned.count(), 0);
    }

    /// The merge takes the committed inputs too.
    #[test]
    fn a_target_that_has_found_nothing_yet_gets_its_seeds() {
        let workspace = ScratchGit::new("fuzz-prune-new");
        clear(workspace.path(), &["sim".to_owned()]).unwrap();
        assert!(workspace.path().join("target/fuzz-logs").is_dir(), "for the merge's log");
        workspace.write("target/fuzz-pruned/sim/seed", "");
        workspace.write(&log("sim"), &ended_in(1));
        assert_eq!(told(&workspace, true), (true, "fuzz: sim: 0 inputs before, 1 after\n".into()));
        assert_eq!(found(&workspace), ["seed"]);
    }
}
