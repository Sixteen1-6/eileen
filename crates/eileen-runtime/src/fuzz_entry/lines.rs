//! What the entry `shell_facts` does in one form of a path: a worker's shell line, looked up over a
//! probe on which nearly every path exists and files of git's that say the same in every folder.

use std::collections::BTreeSet;
use std::sync::Mutex;

use eileen_contracts::core_io::GitFact;
use eileen_core::shell;
use eileen_supervisor::ipc::NotRead;

use super::{DEADLINE, Echo, grounds};
use crate::paths::place::Grounds;
use crate::paths::repository::GitFiles;
use crate::paths::shell::{Facts, line_facts};
use crate::paths::{PathForm, separator};

/// The facts of the line that `data` begins with, held against what the entry says of them.
pub(super) fn looked_up(data: &[u8], form: PathForm) -> Result<Facts, &'static str> {
    let mut parts = data.split(|byte| *byte == 0xff);
    let mut part = || parts.next().unwrap_or_default();
    let line = String::from_utf8_lossy(part());
    let files = [".git", "HEAD", "commondir", "config", "index"].map(|name| (name, part()));
    let none = files.iter().skip(1).filter(|(_, text)| text.is_empty()).map(|(name, _)| *name);
    let more = ["alternates", "config.worktree", "hooks", "modules", "msys-2.0.dll"];
    let missing = none.chain(more).collect();
    let (grounds, probe) = (grounds(form), Echo::new(form, missing));
    let git = GitTexts { probe: &probe, files, strayed: Mutex::new(false) };
    let facts = line_facts(&line, &grounds.cwd, grounds.place(), (&probe, &git), DEADLINE);
    probe.kept_to_its_list()?;
    if *git.strayed.lock().map_err(|_| "the lock of git's files was poisoned")? {
        return Err("a file was read that the probe has not settled");
    }
    let line = shell::bash_as_meant(&line).ok().map(|(line, _)| line);
    let marks = line.as_ref().map(shell::Line::marks).unwrap_or_default();
    let marks: BTreeSet<_> = marks.iter().map(|mark| mark.name.as_str()).collect();
    if marks != facts.paths.iter().map(|fact| fact.arg.as_str()).collect() {
        return Err("the facts are not those of the line's paths");
    }
    let mut folders = line.as_ref().map(shell::Line::git_folders).unwrap_or_default();
    for fact in &facts.git {
        let its =
            |there: &shell::GitFolder| (there.command, there.number) == (fact.command, fact.folder);
        let Some(at) = folders.iter().position(its) else {
            return Err("a repository that no git command looks for");
        };
        folders.swap_remove(at);
        repository_found(fact, files.map(|(_, text)| text), &grounds)?;
    }
    Ok(facts)
}

/// Holds the repository of `fact` against what stood in git's files.
fn repository_found(
    fact: &GitFact,
    [dot_git, head, _, config, index]: [&[u8]; 5],
    grounds: &Grounds,
) -> Result<(), &'static str> {
    if !dot_git.is_empty() && !dot_git.starts_with(b"gitdir: ") {
        return Err("a `.git` file that names no folder led to a repository");
    }
    let commit = head.trim_ascii_end();
    let hash = matches!(commit.len(), 40 | 64) && commit.iter().all(u8::is_ascii_hexdigit);
    let names_a_ref = head.starts_with(b"ref: refs/");
    if !hash && !names_a_ref {
        return Err("a repository with a `HEAD` that git may not take");
    }
    let same = |path: &String| match grounds.form {
        PathForm::Windows => path.to_ascii_lowercase(),
        PathForm::Linux => path.clone(),
    };
    let found = same(fact.git_dir.get());
    // One of them, or below it.
    let own = |dir: &String| {
        let rest = found.strip_prefix(same(dir).as_str());
        rest.is_some_and(|rest| rest.is_empty() || rest.starts_with(separator(grounds.form)))
    };
    if fact.job_repo && !grounds.scope.git_dirs.iter().any(own) {
        return Err("another repository was taken for the job's");
    }
    if !index.is_empty() && !index.starts_with(b"DIRC") {
        return Err("a repository with an index that git may not read");
    }
    let config = String::from_utf8_lossy(config).to_ascii_lowercase();
    // The plainest way to write a setting: alone on its line.
    let sets = |names: &[&str]| {
        config.lines().any(|line| {
            let name = line.split('=').next().unwrap_or_default();
            names.contains(&name.trim_matches(|c: char| c.is_ascii_whitespace()))
        })
    };
    if sets(&["hookspath", "event", "path"]) && !fact.has_hooks {
        return Err("a setting that may name hooks was missed");
    }
    if sets(&["external", "textconv", "program", "path"]) && !fact.names_programs {
        return Err("a setting that names a program was missed");
    }
    Ok(())
}

/// Git's files by their names, the same in every folder. A `.git` with no text is a folder, and any
/// other name with none is missing.
struct GitTexts<'a> {
    probe: &'a Echo,
    files: [(&'static str, &'a [u8]); 5],
    /// Something was read that the probe had not said to exist.
    strayed: Mutex<bool>,
}

impl GitTexts<'_> {
    /// Notes whether the probe has settled `path` or, for what is asked `of_a_folder` and opens
    /// nothing, something below it.
    fn note(&self, path: &str, of_a_folder: bool) {
        let separator = separator(self.probe.form);
        let below = format!("{}{separator}", path.trim_end_matches(separator));
        let is_it = |found: &String| found == path || of_a_folder && found.starts_with(&below);
        let settled = self.probe.found.lock().is_ok_and(|found| found.iter().any(is_it));
        if !settled && let Ok(mut strayed) = self.strayed.lock() {
            *strayed = true;
        }
    }
}

impl GitFiles for GitTexts<'_> {
    fn read(&self, path: &str, longest: usize) -> Result<Vec<u8>, NotRead> {
        self.note(path, false);
        let name = path.rsplit(separator(self.probe.form)).next();
        let file = self.files.iter().find(|(file, _)| Some(*file) == name);
        match file {
            Some((_, text)) if text.len() > longest => Err(NotRead::TooLong),
            Some((_, text)) if !text.is_empty() => Ok(text.to_vec()),
            Some(_) | None => Err(NotRead::NotAFile),
        }
    }

    fn names(&self, path: &str, _most: usize) -> Result<Vec<String>, NotRead> {
        self.note(path, false);
        Ok(Vec::new())
    }

    fn is_ours(&self, path: &str) -> Result<bool, NotRead> {
        self.note(path, true);
        Ok(true)
    }

    fn disk(&self, path: &str) -> Result<u64, NotRead> {
        self.note(path, true);
        Ok(0)
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use eileen_contracts::core_io::{GitFact, PathClass};

    use super::looked_up;
    use crate::paths::PathForm;

    #[test]
    fn each_shell_seed_finds_what_it_was_written_for() {
        use PathClass::{Credential, Elsewhere, JobFolder, JobTemp, Unknown};

        let folder =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/corpus/shell_facts");
        let found = |seed: &str, form| {
            let facts = looked_up(&std::fs::read(folder.join(seed)).unwrap(), form).unwrap();
            let says = |fact: &GitFact| (fact.job_repo, fact.has_hooks, fact.names_programs);
            let git: Vec<_> = facts.git.iter().map(says).collect();
            let paths: Vec<_> = facts.paths.iter().map(|fact| fact.class).collect();
            (git, paths)
        };
        // Whether the repository is the job's, has hooks and names programs, in Windows' form and
        // in Linux's.
        let own = &[(true, false, false)][..];
        let other = &[(false, false, false)][..];
        let hooks = &[(false, true, false)][..];
        let programs = &[(false, false, true)][..];
        let both = &[(false, true, true)][..];
        let rows = [
            ("pointer-own", own, own),
            ("pointer-drive", own, other),
            ("pointer-root", &[], own),
            ("pointer-share", &[], other),
            ("pointer-device", &[], other),
            ("pointer-kernel", &[], &[]),
            ("pointer-nul", &[], &[]),
            ("commondir", other, other),
            ("commondir-outside", &[], &[]),
            ("config-hooks-path", hooks, hooks),
            ("config-include", both, both),
            ("config-hook", both, both),
            ("config-filter", programs, programs),
            ("config-lfs", other, other),
            ("head-hash", other, other),
            ("head-other", &[], &[]),
            ("index-conflict", other, other),
            ("index-in-two", &[], &[]),
        ];
        for (seed, windows, linux) in rows {
            assert_eq!(found(seed, PathForm::Windows).0, windows, "{seed} in Windows' form");
            assert_eq!(found(seed, PathForm::Linux).0, linux, "{seed} in Linux's form");
        }
        let rows = [
            ("line-cds", vec![JobFolder; 10], vec![JobFolder; 10]),
            ("line-bare-cd", vec![JobFolder; 4], vec![JobFolder; 4]),
            (
                "line-home",
                vec![JobFolder, Elsewhere, JobTemp],
                vec![JobFolder, Credential, JobTemp],
            ),
            (
                "line-drive",
                vec![JobFolder, JobFolder, Elsewhere, Unknown],
                vec![JobFolder, Elsewhere, Elsewhere, JobFolder],
            ),
            ("line-unclear", Vec::new(), Vec::new()),
        ];
        for (seed, windows, linux) in rows {
            assert_eq!(found(seed, PathForm::Windows).1, windows, "{seed} in Windows' form");
            assert_eq!(found(seed, PathForm::Linux).1, linux, "{seed} in Linux's form");
        }
    }
}
