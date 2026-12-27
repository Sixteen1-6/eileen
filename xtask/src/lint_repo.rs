//! `cargo xtask lint-repo`: the fast repository checks of BUILD.md section 4b.3, each over
//! the working tree in seconds and with no compilation:
//!
//! - check 1, every crate's guidance in its crate doc ([`crate_docs`]);
//! - check 2, nested `AGENTS.md` only where section 4b.4 lists one, and the root pair
//!   ([`guidance`]);
//! - check 4, every `cargo xtask <command>` a guidance file names exists ([`guidance`]);
//! - check 6, the house style's character rules and the hashed denylist ([`style`]);
//! - check 10, unsafe code only in `ffi` modules, the workspace lints that hold the rest, and a
//!   native `#[link]` only for Apple's frameworks in a `-mac` crate's `ffi` module, with no link
//!   from a build script or cargo's configuration ([`code`]);
//! - check 12, the decision log's records in the grammar of the existing ones ([`decisions`]);
//! - check 14, the credential boundary, process spawns and the sanctioned
//!   `#[expect(clippy::disallowed_methods)]` sites ([`code`]);
//! - check 16, no ignored, panicking or sleeping tests, and modules over 800 lines only with a
//!   reason ([`code`]);
//! - check 17, every fuzz target's bin, entry, seed corpus and replay test, and the simulator
//!   regressions' shape ([`fuzz`]);
//! - check 20, actions pinned to a commit SHA and a read-only token in every workflow, with
//!   jobs naming the scopes they write ([`actions`]);
//! - check 21, every span and named event in code takes a constant `eileen_trace::names`
//!   declares with its kind ([`spans`]);
//! - check 29, the playbook's sections each cite a source and its relative links resolve
//!   ([`playbook`]).
//!
//! Their data lives in `xtask/tidy/`, read through the same [`Tree`] as the code, so every
//! check runs over an in-memory tree in the tests. The problems `main` already had are listed in
//! `xtask/tidy/baseline.toml` ([`baseline`]): those pass, a new one fails, and a fixed one fails
//! until its entry is removed.

mod actions;
mod baseline;
mod code;
mod crate_docs;
mod decisions;
mod fuzz;
mod guidance;
pub(crate) mod lexer;
#[cfg(test)]
pub(crate) mod mem;
mod playbook;
mod spans;
mod style;
mod tidy;

pub(crate) use fuzz::Entry as FuzzEntry;
pub(crate) use style::{MAX_PHRASE, entry_hash, word_count};

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fmt;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// Directories never walked: build output, git's own folder and installed packages.
const SKIPPED_DIRS: [&str; 3] = ["target", ".git", "node_modules"];

/// The checks `lint-repo` runs, named by their number in BUILD.md section 4b.3.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Check {
    /// Check 1: every crate's guidance is in its crate doc.
    CrateDocs,
    /// Check 2: nested guidance files only where section 4b.4 lists them.
    Guidance,
    /// Check 4: every `cargo xtask` command a guidance file names exists.
    Commands,
    /// Check 6: the house style.
    Style,
    /// Check 10: unsafe code and native links only in `ffi` modules.
    Unsafe,
    /// Check 12: decision records follow the grammar of the log.
    Decisions,
    /// Check 14: the credential boundary and process spawns.
    CredentialBoundary,
    /// Check 16: tests and module sizes.
    Tests,
    /// Check 17: fuzz targets and simulator regressions.
    Fuzz,
    /// Check 20: pinned actions and read-only workflow permissions.
    Actions,
    /// Check 21: span and event names come from `eileen_trace::names`.
    Spans,
    /// Check 29: the playbook cites its sources.
    Playbook,
}

impl Check {
    /// The check's number in section 4b.3.
    const fn number(self) -> u8 {
        match self {
            Self::CrateDocs => 1,
            Self::Guidance => 2,
            Self::Commands => 4,
            Self::Style => 6,
            Self::Unsafe => 10,
            Self::Decisions => 12,
            Self::CredentialBoundary => 14,
            Self::Tests => 16,
            Self::Fuzz => 17,
            Self::Actions => 20,
            Self::Spans => 21,
            Self::Playbook => 29,
        }
    }
}

/// One problem: the check, the file and line, what is wrong and how to fix it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Finding {
    /// The check that found it.
    pub(crate) check: Check,
    /// The file, from the repository root with `/` separators.
    pub(crate) path: String,
    /// The line (1-based), when the problem sits on one.
    pub(crate) line: Option<usize>,
    /// What is wrong.
    pub(crate) problem: String,
    /// How to fix it.
    pub(crate) fix: String,
}

impl Finding {
    /// A finding at `path`, on `line` when one is known.
    pub(crate) fn new(
        check: Check,
        path: &str,
        line: Option<usize>,
        problem: impl Into<String>,
        fix: impl Into<String>,
    ) -> Self {
        Self { check, path: path.to_owned(), line, problem: problem.into(), fix: fix.into() }
    }
}

/// The tree could not be read: the checks could not run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TreeError(pub(crate) String);

impl fmt::Display for TreeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// What the checks may know about the repository: its files and their text.
pub(crate) trait Tree {
    /// Every file, from the repository root with `/` separators, sorted.
    fn files(&self) -> &[String];
    /// A file's text, or `None` when it does not exist or is not UTF-8 (a binary file).
    fn read(&self, path: &str) -> Result<Option<String>, TreeError>;
    /// A byte stream for checks that need to bound their input before decoding it.
    fn reader(&self, path: &str) -> Result<Box<dyn Read + '_>, TreeError>;
}

/// The working tree on disk, walked once when opened.
#[derive(Debug)]
pub(crate) struct FsTree {
    root: PathBuf,
    files: Vec<String>,
}

impl FsTree {
    /// Walks the tree at `root`, skipping build output and `.git`. Symbolic links are not
    /// followed.
    fn open(root: &Path) -> Result<Self, TreeError> {
        let mut files = Vec::new();
        walk(root, "", &mut files)?;
        files.sort();
        Ok(Self { root: root.to_path_buf(), files })
    }
}

fn walk(root: &Path, prefix: &str, files: &mut Vec<String>) -> Result<(), TreeError> {
    let dir = root.join(prefix);
    let entries = fs::read_dir(&dir)
        .map_err(|error| TreeError(format!("cannot list {}: {error}", dir.display())))?;
    for entry in entries {
        let entry =
            entry.map_err(|error| TreeError(format!("cannot list {}: {error}", dir.display())))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let kind = entry
            .file_type()
            .map_err(|error| TreeError(format!("cannot stat {prefix}{name}: {error}")))?;
        let path = format!("{prefix}{name}");
        if kind.is_dir() {
            if !SKIPPED_DIRS.contains(&name.as_str()) {
                walk(root, &format!("{path}/"), files)?;
            }
        } else if !kind.is_symlink() {
            files.push(path);
        }
    }
    Ok(())
}

impl Tree for FsTree {
    fn files(&self) -> &[String] {
        &self.files
    }

    fn read(&self, path: &str) -> Result<Option<String>, TreeError> {
        match fs::read(self.root.join(path)) {
            Ok(bytes) => Ok(String::from_utf8(bytes).ok()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(TreeError(format!("cannot read {path}: {error}"))),
        }
    }

    fn reader(&self, path: &str) -> Result<Box<dyn Read + '_>, TreeError> {
        let file = self.root.join(path);
        let failed = |error| TreeError(format!("cannot read {path}: {error}"));
        if !file.symlink_metadata().map_err(failed)?.is_file() {
            return Err(TreeError(format!("cannot scan {path}: expected a regular file")));
        }
        Ok(Box::new(fs::File::open(file).map_err(failed)?))
    }
}

/// Each fuzz target of the working tree at `root` with its entry, as check 17 reads them.
pub(crate) fn fuzz_entries(root: &Path) -> Result<BTreeMap<String, Option<FuzzEntry>>, TreeError> {
    fuzz::entries(&FsTree::open(root)?)
}

/// Runs every check over `tree` and returns the findings, sorted by check, file and line.
pub(crate) fn run(tree: &dyn Tree) -> Result<Vec<Finding>, TreeError> {
    let tidy = tidy::Tidy::load(tree)?;
    let mut findings = Vec::new();
    crate_docs::check(tree, &mut findings)?;
    guidance::check_nested(tree, &tidy, &mut findings)?;
    guidance::check_commands(tree, &tidy, &mut findings)?;
    style::check(tree, &tidy, &mut findings)?;
    code::check(tree, &tidy, &mut findings)?;
    decisions::check(tree, &tidy, &mut findings)?;
    fuzz::check(tree, &mut findings)?;
    actions::check(tree, &mut findings)?;
    spans::check(tree, &mut findings)?;
    playbook::check(tree, &mut findings)?;
    findings.sort_by(|a, b| (a.check, &a.path, a.line).cmp(&(b.check, &b.path, b.line)));
    Ok(findings)
}

/// Runs `cargo xtask lint-repo` over the tree at `root` and writes its report.
pub(crate) fn main(root: &Path, out: &mut dyn Write) -> io::Result<ExitCode> {
    let outcome = FsTree::open(root).and_then(|tree| {
        let known = baseline::load(&tree)?;
        Ok((tree.files.len(), baseline::sort(run(&tree)?, &known)))
    });
    match outcome {
        Ok((files, sorted)) => {
            let annotate = annotates(std::env::var_os("GITHUB_ACTIONS").as_deref());
            render(files, &sorted, annotate, out)?;
            Ok(if sorted.new.is_empty() && sorted.fixed.is_empty() {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(crate::EXIT_FINDINGS)
            })
        }
        Err(error) => {
            writeln!(out, "lint-repo: could not run: {error}")?;
            Ok(ExitCode::from(crate::EXIT_ERROR))
        }
    }
}

/// Writes the report: each finding with its check, place and fix, and the command that
/// reproduces it, then each fixed baseline entry and how many problems the baseline still lists.
/// On GitHub Actions each finding is also an error annotation on its line.
fn render(
    files: usize,
    sorted: &baseline::Sorted,
    annotate: bool,
    out: &mut dyn Write,
) -> io::Result<()> {
    writeln!(
        out,
        "lint-repo: checks 1, 2, 4, 6, 10, 12, 14, 16, 17, 20, 21 and 29 over {}",
        crate::count(files, "file", "files")
    )?;
    let findings = &sorted.new;
    for finding in findings {
        let number = finding.check.number();
        let place = match finding.line {
            Some(line) => format!("{}:{line}", finding.path),
            None => finding.path.clone(),
        };
        writeln!(out, "check {number} failed at {place}: {}", finding.problem)?;
        writeln!(out, "  fix: {}", finding.fix)?;
        if annotate {
            let message = format!("{} Fix: {}", finding.problem, finding.fix);
            let line = finding.line.map(|line| format!(",line={line}")).unwrap_or_default();
            writeln!(
                out,
                "::error file={}{line},title=lint-repo check {number}::{}",
                finding.path,
                escape_annotation(&message)
            )?;
        }
    }
    let file = baseline::BASELINE;
    for entry in &sorted.fixed {
        let what = format!("check {} at {}: {}", entry.check, entry.path, entry.problem);
        writeln!(out, "fixed: {what}")?;
        writeln!(out, "  fix: remove its entry from {file}, so the problem cannot come back")?;
        if annotate {
            let message = format!("Fixed: {what}. Remove its entry, so it cannot come back.");
            writeln!(
                out,
                "::error file={file},title=lint-repo baseline::{}",
                escape_annotation(&message)
            )?;
        }
    }
    if sorted.known > 0 {
        let known = crate::count(sorted.known, "known problem", "known problems");
        writeln!(out, "lint-repo: {known} in {file} not counted; fix one, then remove its entry")?;
    }
    if findings.is_empty() && sorted.fixed.is_empty() {
        writeln!(out, "lint-repo: passed")
    } else {
        writeln!(out, "reproduce: cargo xtask lint-repo")?;
        let fixed = crate::count(sorted.fixed.len(), "fixed entry", "fixed entries");
        writeln!(
            out,
            "lint-repo: {}, {fixed} to remove",
            crate::count(findings.len(), "problem", "problems")
        )
    }
}

/// Whether each finding is also an error annotation, by what `GITHUB_ACTIONS` holds: only a step
/// there can show them.
pub(crate) fn annotates(github_actions: Option<&OsStr>) -> bool {
    github_actions.is_some_and(|value| value == "true")
}

fn escape_annotation(text: &str) -> String {
    text.replace('%', "%25").replace('\r', "%0D").replace('\n', "%0A")
}

/// The 1-based line of byte `offset` in `text`.
pub(crate) fn line_of(text: &str, offset: usize) -> usize {
    text.get(..offset).map_or(1, |before| before.matches('\n').count() + 1)
}

/// Whether `path` has the extension `extension` (without its dot), in any case.
pub(crate) fn has_extension(path: &str, extension: &str) -> bool {
    Path::new(path).extension().is_some_and(|ext| ext.eq_ignore_ascii_case(extension))
}

/// Whether `path` is the file or directory `dir` (written without a trailing `/`) or lies
/// under it.
pub(crate) fn under(path: &str, dir: &str) -> bool {
    let dir = dir.trim_end_matches('/');
    dir.is_empty()
        || path == dir
        || path.strip_prefix(dir).is_some_and(|rest| rest.starts_with('/'))
}

#[cfg(test)]
mod tests {
    use super::mem::MemTree;
    use super::{Check, FsTree, Tree, annotates, baseline, render, run, under};

    #[test]
    fn the_clean_fixture_passes_every_check() {
        let tree = MemTree::clean();
        assert_eq!(run(&tree), Ok(Vec::new()), "the clean fixture has no findings");
    }

    #[test]
    fn a_report_names_the_check_the_place_the_fix_and_the_command() {
        let mut tree = MemTree::clean();
        tree.set("docs/a.md", "one\ntwo \u{2014} three\n");
        let findings = run(&tree).unwrap();
        assert_eq!(findings.first().map(|f| f.check), Some(Check::Style), "check 6");
        let mut out = Vec::new();
        let sorted = baseline::sort(findings, &[]);
        render(3, &sorted, true, &mut out).unwrap();
        let report = String::from_utf8(out).unwrap();
        assert!(report.contains("check 6 failed at docs/a.md:2"), "check and place: {report}");
        assert!(report.contains("  fix: "), "a fix: {report}");
        assert!(
            report.contains("::error file=docs/a.md,line=2,title=lint-repo check 6::"),
            "an annotation: {report}"
        );
        assert!(report.contains("reproduce: cargo xtask lint-repo"), "the command: {report}");
    }

    #[test]
    fn findings_are_annotated_on_github_only() {
        let annotated =
            [None, Some("false"), Some("true")].map(|v| annotates(v.map(AsRef::as_ref)));
        assert_eq!(annotated, [false, false, true], "without the variable, `false` and `true`");
    }

    #[test]
    fn the_working_tree_is_walked_without_build_output() {
        let root = std::env::temp_dir().join(format!("xtask-lint-walk-{}", std::process::id()));
        let _stale: std::io::Result<()> = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("target/debug")).unwrap();
        std::fs::create_dir_all(root.join("docs")).unwrap();
        std::fs::write(root.join("target/debug/x.md"), "built").unwrap();
        std::fs::write(root.join("docs/a.md"), "text").unwrap();
        std::fs::write(root.join("blob.bin"), [0xff_u8, 0xfe, 0x00]).unwrap();
        let tree = FsTree::open(&root).unwrap();
        assert_eq!(tree.files(), ["blob.bin".to_owned(), "docs/a.md".to_owned()], "no target/");
        assert_eq!(tree.read("docs/a.md").unwrap().as_deref(), Some("text"), "text is read");
        assert_eq!(tree.read("blob.bin").unwrap(), None, "a binary file reads as none");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn under_matches_whole_path_components() {
        assert!(under("docs/research/a.md", "docs/research"), "a file in the folder");
        assert!(under("docs/research/a.md", "docs/research/"), "with a trailing slash");
        assert!(!under("docs/researchers.md", "docs/research"), "not a longer name");
        assert!(under("a.rs", "a.rs"), "the file itself");
    }
}
