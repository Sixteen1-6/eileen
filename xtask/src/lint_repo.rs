//! `cargo xtask lint-repo`: the fast repository checks of BUILD.md sections 4b.3 and 6.13,
//! each over the working tree in seconds and with no compilation:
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
//!   ([`playbook`]);
//! - `mesh-hosts`, the host inventory and company domains under `mesh/` ([`mesh_hosts`]).
//!
//! The numbered checks read `xtask/tidy/` through the same [`Tree`] as the code. The Mesh
//! lane can run just `--check mesh-hosts`, without loading the rest of the tree.

mod actions;
mod code;
mod crate_docs;
mod decisions;
mod fuzz;
mod guidance;
mod lexer;
#[cfg(test)]
pub(crate) mod mem;
pub(crate) mod mesh_hosts;
mod playbook;
mod spans;
mod style;
mod tidy;

pub(crate) use fuzz::Entry as FuzzEntry;
pub(crate) use style::{MAX_PHRASE, entry_hash, word_count};

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scope {
    All,
    MeshHosts,
}

/// The checks `lint-repo` runs.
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
    /// Section 6.13, M0: no company hosts under `mesh/`.
    MeshHosts,
}

impl Check {
    /// Section 4b.3 assigns numbers. The Mesh lane names its check directly.
    const fn id(self) -> &'static str {
        match self {
            Self::CrateDocs => "1",
            Self::Guidance => "2",
            Self::Commands => "4",
            Self::Style => "6",
            Self::Unsafe => "10",
            Self::Decisions => "12",
            Self::CredentialBoundary => "14",
            Self::Tests => "16",
            Self::Fuzz => "17",
            Self::Actions => "20",
            Self::Spans => "21",
            Self::Playbook => "29",
            Self::MeshHosts => "mesh-hosts",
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
    /// Walks the selected part of the tree at `root` without following symbolic links.
    fn open(root: &Path, scope: Scope) -> Result<Self, TreeError> {
        let mut files = Vec::new();
        walk(root, "", scope, &mut files)?;
        files.sort();
        Ok(Self { root: root.to_path_buf(), files })
    }
}

fn walk(root: &Path, prefix: &str, scope: Scope, files: &mut Vec<String>) -> Result<(), TreeError> {
    let dir = root.join(prefix);
    let entries = fs::read_dir(&dir)
        .map_err(|error| TreeError(format!("cannot list {}: {error}", dir.display())))?;
    for entry in entries {
        let entry =
            entry.map_err(|error| TreeError(format!("cannot list {}: {error}", dir.display())))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if scope == Scope::MeshHosts && prefix.is_empty() && name != "mesh" {
            continue;
        }
        let kind = entry
            .file_type()
            .map_err(|error| TreeError(format!("cannot stat {prefix}{name}: {error}")))?;
        let path = format!("{prefix}{name}");
        if kind.is_dir() {
            // Only the host inventory needs imported directories named target. Cargo puts its
            // output beside the manifest or marks a custom output directory with a cache tag.
            let build_output = name == "target"
                && (scope == Scope::All
                    || dir.join("Cargo.toml").is_file()
                    || entry.path().join("CACHEDIR.TAG").is_file()
                    || entry.path().join(".rustc_info.json").is_file());
            if !build_output && !matches!(name.as_str(), "node_modules" | ".git") {
                walk(root, &format!("{path}/"), scope, files)?;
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

#[derive(Debug)]
struct Report {
    scope: Scope,
    files: usize,
    findings: Vec<Finding>,
    hosts: BTreeMap<String, usize>,
}

#[derive(Debug)]
enum LintError<'a> {
    UnknownCheck(&'a str),
    Tree(TreeError),
}

/// Findings from the entire suite for the individual checks' fixture tests.
#[cfg(test)]
pub(crate) fn run(tree: &impl Tree) -> Result<Vec<Finding>, TreeError> {
    Ok(inspect(tree, Some(tree))?.findings)
}

/// Each fuzz target of the working tree at `root` with its entry, as check 17 reads them.
pub(crate) fn fuzz_entries(root: &Path) -> Result<BTreeMap<String, Option<FuzzEntry>>, TreeError> {
    fuzz::entries(&FsTree::open(root, Scope::All)?)
}

/// The numbered checks keep their own view of the tree, excluding every target directory.
fn inspect<T: Tree>(mesh: &T, numbered: Option<&T>) -> Result<Report, TreeError> {
    let mut findings = Vec::new();
    let hosts = mesh_hosts::check(mesh, &mut findings)?;
    let mut files = mesh.files().iter().filter(|path| path.starts_with("mesh/")).count();
    let scope = if let Some(tree) = numbered {
        files += tree.files().iter().filter(|path| !path.starts_with("mesh/")).count();
        let tidy = tidy::Tidy::load(tree)?;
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
        Scope::All
    } else {
        Scope::MeshHosts
    };
    findings.sort_by(|a, b| (a.check, &a.path, a.line).cmp(&(b.check, &b.path, b.line)));
    Ok(Report { scope, files, findings, hosts })
}

fn check_tree<'a>(root: &Path, only: Option<&'a str>) -> Result<Report, LintError<'a>> {
    let numbered = match only {
        None => Some(FsTree::open(root, Scope::All).map_err(LintError::Tree)?),
        Some(name) if name == Check::MeshHosts.id() => None,
        Some(name) => return Err(LintError::UnknownCheck(name)),
    };
    let mesh = FsTree::open(root, Scope::MeshHosts).map_err(LintError::Tree)?;
    inspect(&mesh, numbered.as_ref()).map_err(LintError::Tree)
}

/// Runs `cargo xtask lint-repo` over the tree at `root` and writes its report.
pub(crate) fn main(root: &Path, only: Option<&str>, out: &mut dyn Write) -> io::Result<ExitCode> {
    match check_tree(root, only) {
        Ok(report) => {
            let annotate = std::env::var_os("GITHUB_ACTIONS").is_some_and(|value| value == "true");
            render(&report, annotate, out)?;
            Ok(if report.findings.is_empty() {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(crate::EXIT_FINDINGS)
            })
        }
        Err(LintError::UnknownCheck(name)) => {
            writeln!(out, "xtask: unknown check `{name}`")?;
            Ok(ExitCode::from(crate::EXIT_ERROR))
        }
        Err(LintError::Tree(error)) => {
            writeln!(out, "lint-repo: could not run: {error}")?;
            Ok(ExitCode::from(crate::EXIT_ERROR))
        }
    }
}

/// Writes the report: each finding with its check, place and fix, and the command that
/// reproduces it. On GitHub Actions each finding is also an error annotation on its line.
fn render(report: &Report, annotate: bool, out: &mut dyn Write) -> io::Result<()> {
    let checks = match report.scope {
        Scope::All => "checks 1, 2, 4, 6, 10, 12, 14, 16, 17, 20, 21, 29 and mesh-hosts",
        Scope::MeshHosts => "check mesh-hosts",
    };
    writeln!(out, "lint-repo: {checks} over {}", crate::count(report.files, "file", "files"))?;
    for (host, count) in &report.hosts {
        writeln!(out, "{host} {count}")?;
    }
    for finding in &report.findings {
        let id = finding.check.id();
        let place = match finding.line {
            Some(line) => format!("{}:{line}", finding.path),
            None => finding.path.clone(),
        };
        writeln!(out, "check {id} failed at {place}: {}", finding.problem)?;
        writeln!(out, "  fix: {}", finding.fix)?;
        if annotate {
            let message = format!("{} Fix: {}", finding.problem, finding.fix);
            let line = finding.line.map(|line| format!(",line={line}")).unwrap_or_default();
            writeln!(
                out,
                "::error file={}{line},title=lint-repo check {id}::{}",
                finding.path,
                escape_annotation(&message)
            )?;
        }
    }
    if report.findings.is_empty() {
        writeln!(out, "lint-repo: passed")
    } else {
        let flag = if report.scope == Scope::MeshHosts { " --check mesh-hosts" } else { "" };
        writeln!(out, "reproduce: cargo xtask lint-repo{flag}")?;
        writeln!(out, "lint-repo: {}", crate::count(report.findings.len(), "problem", "problems"))
    }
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
    use super::{Check, FsTree, Scope, Tree, inspect, render, run, under};

    #[test]
    fn the_clean_fixture_passes_every_check() {
        let tree = MemTree::clean();
        assert_eq!(run(&tree), Ok(Vec::new()), "the clean fixture has no findings");
    }

    #[test]
    fn a_report_names_the_check_the_place_the_fix_and_the_command() {
        let mut tree = MemTree::clean();
        tree.set("docs/a.md", "one\ntwo \u{2014} three\n");
        let result = inspect(&tree, Some(&tree)).unwrap();
        assert_eq!(result.findings.first().map(|f| f.check), Some(Check::Style), "check 6");
        let mut out = Vec::new();
        render(&result, true, &mut out).unwrap();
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
    fn the_working_tree_is_walked_without_build_output() {
        let root = std::env::temp_dir().join(format!("xtask-lint-walk-{}", std::process::id()));
        let _stale: std::io::Result<()> = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("target/debug")).unwrap();
        std::fs::create_dir_all(root.join("docs")).unwrap();
        std::fs::write(root.join("target/debug/x.md"), "built").unwrap();
        std::fs::write(root.join("docs/a.md"), "text").unwrap();
        std::fs::write(root.join("blob.bin"), [0xff_u8, 0xfe, 0x00]).unwrap();
        let tree = FsTree::open(&root, Scope::All).unwrap();
        assert_eq!(tree.files(), ["blob.bin".to_owned(), "docs/a.md".to_owned()], "no target/");
        assert_eq!(tree.read("docs/a.md").unwrap().as_deref(), Some("text"), "text is read");
        assert_eq!(tree.read("blob.bin").unwrap(), None, "a binary file reads as none");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn only_mesh_scans_imported_target_sources_and_neither_scans_cargo_output() {
        let root = std::env::temp_dir().join(format!("xtask-mesh-walk-{}", std::process::id()));
        let fixture = MemTree::clean();
        for path in fixture.files() {
            let file = root.join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, fixture.read(path).unwrap().unwrap()).unwrap();
        }
        for path in ["mesh/tui/target/debug/build", "mesh/cli/src/target"] {
            std::fs::create_dir_all(root.join(path)).unwrap();
        }
        std::fs::write(root.join("mesh/tui/Cargo.toml"), "[package]\nname = 'tui'").unwrap();
        std::fs::write(
            root.join("mesh/tui/target/debug/build/out.rs"),
            "unsafe {} // https://generated.autonomous.ai",
        )
        .unwrap();
        let source = "mesh/cli/src/target/config.rs";
        std::fs::write(root.join(source), "unsafe {} // https://source.autonomous.ai").unwrap();
        for only in [None, Some("mesh-hosts")] {
            let report = super::check_tree(&root, only).unwrap();
            assert_eq!(report.hosts.len(), 1, "{report:?}");
            assert_eq!(report.findings.len(), 1, "{report:?}");
            assert_eq!(report.findings[0].check, Check::MeshHosts);
            assert_eq!(report.findings[0].path, source);
        }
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
