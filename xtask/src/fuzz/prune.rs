//! `cargo xtask fuzz --prune <target>...`: drops from the inputs that runs have found those that
//! add nothing to the others. A run keeps every input that reaches something new, and what comes
//! later often reaches the same and more, so what several runs have found is largely of no more use.
//!
//! libFuzzer's merge finds them. It goes through the inputs from the smallest to the largest and
//! copies each one that reaches something new into an empty folder. What has no copy there is
//! deleted, unless
//!
//! - an input fails: libFuzzer leaves it out and goes on, so while a parser is broken a prune would
//!   drop all that it fails on;
//! - not all that libFuzzer has kept is there: it does not look whether it could write a file.
//!
//! The committed seeds and regressions stay out of it. A run often finds one of them again, and of
//! two copies libFuzzer can keep both, since the first input of all and the odd later one reach a
//! little more or less each time. It counts two then and writes one, since it names a file by what
//! is in it, so the second reason would hold with nothing wrong.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;

use super::{GROWN, LOGS, WORKSPACE, Work, fuzzer_args, installed, prepare, to_run};
use crate::cli::GuardOptions;
use crate::guard::Ran;
use crate::report::grouped;

/// Where a merge gathers what it keeps of each target's inputs, from the fuzz workspace.
const PRUNED: &str = "target/fuzz-pruned";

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
    let merges = names.iter().map(|name| (name, args(name), log(name)));
    Work::new(root, options, toolchain, 0, merges)
}

/// cargo-fuzz's arguments for one merge: the empty folder that takes what is kept, then what was
/// found, without what is committed.
fn args(target: &str) -> Vec<String> {
    let folders = [PRUNED, GROWN].map(|folder| format!("{folder}/{target}"));
    fuzzer_args(target, folders, &["-merge=1"])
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

/// Deletes what the merge of each target has not kept, and says how many inputs there were and
/// are. A target whose inputs all have to stay counts as failed.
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
    let [found, pruned] = [GROWN, PRUNED].map(|folder| workspace.join(folder).join(target));
    let problem = |error: io::Error| format!("cannot drop the inputs that add nothing: {error}");
    let (before, after) = (inputs(&found).map_err(problem)?, inputs(&pruned).map_err(problem)?);
    // libFuzzer has nothing to say then.
    if merged && before.is_empty() {
        return Ok("no inputs found yet".to_owned());
    }
    let log = log(target);
    let text = std::fs::read(workspace.join(&log)).unwrap_or_default();
    let Some(kept) = kept(&String::from_utf8_lossy(&text)).filter(|_| merged) else {
        return Err(format!(
            "all inputs stay, since the merge or one of them failed: {WORKSPACE}/{log}"
        ));
    };
    if after.is_empty() || after.len() != kept {
        let there = format!("{} in {WORKSPACE}/{PRUNED}/{target}", after.len());
        return Err(format!("all inputs stay, since the merge kept {kept} and there are {there}"));
    }
    replace(&found, &pruned, &before, &after).map_err(problem)?;
    let [before, after] = [before, after].map(|inputs| grouped(inputs.len() as u64));
    Ok(format!("{before} inputs before, {after} after"))
}

/// How many inputs a merge has kept, by its log, if none of them failed. After each one that does,
/// libFuzzer makes another attempt.
fn kept(log: &str) -> Option<usize> {
    let said = || log.lines().filter_map(|line| line.strip_prefix("MERGE-OUTER: "));
    said().find(|line| *line == "successful in 1 attempt(s)")?;
    said().find_map(|line| line.split_once(" new files with ")?.0.parse().ok())
}

/// The names of the inputs in a folder, which libFuzzer makes from what is in them. It skips empty
/// ones, so an empty one there is what a full disk has left of another.
fn inputs(folder: &Path) -> io::Result<BTreeSet<OsString>> {
    let mut names = BTreeSet::new();
    for file in std::fs::read_dir(folder)? {
        let file = file?;
        let about = file.metadata()?;
        if about.is_file() && about.len() > 0 {
            names.insert(file.file_name());
        }
    }
    Ok(names)
}

/// Deletes the inputs that are only `before` the merge, and brings in those that are only `after`
/// it, which had a name that libFuzzer did not give them. They come first, so that an end in
/// between leaves too much and never too little.
fn replace(
    found: &Path,
    pruned: &Path,
    before: &BTreeSet<OsString>,
    after: &BTreeSet<OsString>,
) -> io::Result<()> {
    for name in after.difference(before) {
        std::fs::rename(pruned.join(name), found.join(name))?;
    }
    for name in before.difference(after) {
        std::fs::remove_file(found.join(name))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{args, clear, kept, log, put, work};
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
            workspace.write(&format!("target/fuzz-pruned/sim/{input}"), "a copy");
        }
        workspace.write(&log("sim"), &ended_in(1, kept.len()));
        workspace
    }

    /// The end of a merge's log after so many attempts, as libFuzzer writes it.
    fn ended_in(attempts: u32, kept: usize) -> String {
        format!(
            "MERGE-OUTER: attempt {attempts}\n\
             MERGE-INNER: 378 total files; 0 processed earlier; will process 378 files now\n\
             MERGE-OUTER: successful in {attempts} attempt(s)\n\
             MERGE-OUTER: the control file has 42500 bytes\n\
             MERGE-OUTER: {kept} new files with 988 new features added; 204 new coverage edges\n"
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

    /// The folders of the committed inputs are not among them.
    #[test]
    fn a_merge_reads_what_was_found_and_writes_to_a_folder_and_a_log_of_its_own() {
        let expected = [
            "run",
            "--target",
            host(),
            "sim",
            "target/fuzz-pruned/sim",
            "target/fuzz-corpus/sim",
            "--",
            "-merge=1",
            "-timeout=30",
            "-rss_limit_mb=2048",
        ];
        assert_eq!(args("sim"), expected);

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

    /// It has kept `b`, and one that somebody had put there by another name.
    #[test]
    fn what_a_merge_has_not_kept_is_dropped() {
        let workspace = merged("fuzz-prune", &["b", "s"]);
        assert_eq!(told(&workspace, true), (true, "fuzz: sim: 3 inputs before, 2 after\n".into()));
        assert_eq!(found(&workspace), ["b", "s"]);
        let read = |input: &str| {
            std::fs::read_to_string(workspace.path().join("target/fuzz-corpus/sim").join(input))
        };
        assert_eq!(read("b").unwrap(), "b", "as it was found, whatever became of the copy");
        assert_eq!(read("s").unwrap(), "a copy");
    }

    /// While a parser is broken, a merge leaves out what it fails on, which can be most of it.
    #[test]
    fn a_merge_that_fails_or_meets_a_failing_input_costs_nothing() {
        let said = "fuzz: sim: all inputs stay, since the merge or one of them failed: \
                    fuzz/target/fuzz-logs/sim.prune.log\n";
        for (ended_well, attempts) in [(false, Some(1)), (true, Some(2)), (true, None)] {
            let workspace = merged("fuzz-prune-failed", &["b"]);
            match attempts {
                Some(attempts) => workspace.write(&log("sim"), &ended_in(attempts, 1)),
                None => std::fs::remove_file(workspace.path().join(log("sim"))).unwrap(),
            }
            assert_eq!(told(&workspace, ended_well), (false, said.to_owned()), "{attempts:?}");
            assert_eq!(found(&workspace), ["a", "b", "c"]);
        }
    }

    /// libFuzzer goes on when the disk is full or somebody empties the folder, and says nothing.
    #[test]
    fn a_merge_that_leaves_less_than_it_says_it_has_kept_costs_nothing() {
        for (kept, there, empty) in [(2, 1, false), (2, 1, true), (1, 2, false), (0, 0, false)] {
            let workspace = merged("fuzz-prune-cut", &["b", "c"][..there]);
            workspace.write(&log("sim"), &ended_in(1, kept));
            if empty {
                workspace.write("target/fuzz-pruned/sim/c", "");
            }
            let said = format!(
                "fuzz: sim: all inputs stay, since the merge kept {kept} and there are {there} in \
                 fuzz/target/fuzz-pruned/sim\n"
            );
            assert_eq!(told(&workspace, true), (false, said));
            assert_eq!(found(&workspace), ["a", "b", "c"]);
        }
    }

    /// Should a later libFuzzer say it in other words, its merges count as failed.
    #[test]
    fn what_a_merge_says_it_has_kept_is_read_from_its_log() {
        assert_eq!(kept(&ended_in(1, 367)), Some(367));
        assert_eq!(kept(&ended_in(2, 367)), None);
        assert_eq!(kept(&ended_in(11, 367)), None);
        assert_eq!(kept("MERGE-OUTER: successful in 1 attempt(s)\nMERGE-OUTER: "), None, "killed");
    }

    #[test]
    fn nothing_is_dropped_before_all_that_was_kept_is_in_place() {
        let workspace = merged("fuzz-prune-stuck", &["b", "s"]);
        workspace.write("target/fuzz-corpus/sim/s/in-the-way", "");
        let (pruned, said) = told(&workspace, true);
        assert!(!pruned, "{said}");
        let problem = "fuzz: sim: cannot drop the inputs that add nothing: ";
        assert!(said.starts_with(problem), "{said}");
        assert_eq!(found(&workspace), ["a", "b", "c", "s"]);
    }

    #[test]
    fn a_prune_starts_from_an_empty_folder() {
        let workspace = merged("fuzz-prune-clear", &["left by an earlier one"]);
        clear(workspace.path(), &["sim".to_owned()]).unwrap();
        assert_eq!(found(&workspace), ["a", "b", "c"]);
        let pruned = std::fs::read_dir(workspace.path().join("target/fuzz-pruned/sim")).unwrap();
        assert_eq!(pruned.count(), 0);
    }

    /// libFuzzer ends well then, without a word on how many it has kept.
    #[test]
    fn a_target_that_has_found_nothing_yet_has_nothing_to_drop() {
        let workspace = ScratchGit::new("fuzz-prune-new");
        clear(workspace.path(), &["sim".to_owned()]).unwrap();
        assert!(workspace.path().join("target/fuzz-logs").is_dir(), "for the merge's log");
        workspace.write(&log("sim"), "INFO: -merge=1\n");
        assert_eq!(told(&workspace, true), (true, "fuzz: sim: no inputs found yet\n".into()));
        assert!(!told(&workspace, false).0, "a target that does not build, say");
    }
}
