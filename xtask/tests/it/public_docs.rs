//! Check 11's end-to-end fixture (BUILD.md section 4b.3, public items are documented): `cargo doc`,
//! with the `RUSTDOCFLAGS` that ci.yml's doc step gives it, over a scratch crate that has the
//! workspace's own lint table, fails on one undocumented public function and on nothing else. The
//! same crate passes with only a warning without those flags, and passes cleanly once the function
//! is documented, so the failure comes from the lint and the flags together, not from the scratch
//! build. The config assertion that every member has those lints and that the step denies warnings
//! is `workflows::tests::public_docs`. The fixture takes about a second, so it runs on every pull
//! request rather than waiting for the nightly lane.

use std::path::{Path, PathBuf};
use std::process::Command;

const CI: &str = include_str!("../../../.github/workflows/ci.yml");
const MANIFEST: &str = include_str!("../../../Cargo.toml");

/// The seeded violation: the crate is documented, its one public function is not (line 3).
const UNDOCUMENTED: &str = "//! Check 11's fixture.\n\npub fn undocumented() {}\n";
/// The control: the same crate with the function documented.
const DOCUMENTED: &str = "//! Check 11's control.\n\n/// Documented.\npub fn documented() {}\n";

/// One diagnostic that points into the crate: its level, its lint and the line of its primary
/// span in `src/lib.rs`.
type Diagnostic = (String, String, u64);

/// What one `cargo doc` run gave: whether it passed, the diagnostics that point into the crate,
/// and everything it printed, for a failure's message.
struct Documented {
    passed: bool,
    diagnostics: Vec<Diagnostic>,
    output: String,
}

/// The flags ci.yml's doc steps give rustdoc: `logic-linux` and `logic-macos` each run one, and
/// both must give the same flags, so the fixture's result holds for each.
fn ci_rustdocflags() -> &'static str {
    let flags: Vec<&str> = CI
        .lines()
        .filter_map(|line| Some(line.trim().strip_prefix("RUSTDOCFLAGS:")?.trim()))
        .collect();
    assert!(!flags.is_empty(), "ci.yml sets RUSTDOCFLAGS");
    assert!(flags.iter().all(|f| *f == flags[0]), "every doc step sets the same flags: {flags:?}");
    flags[0]
}

/// A crate under the target folder's scratch space with the workspace's `[workspace.lints]`,
/// inherited as every member inherits them, and `lib` as its library. It is its own workspace,
/// so cargo never takes it for a member of the repository's. The folder is made afresh, so an
/// earlier run's output is never reused and every run documents the crate again.
fn scratch_crate(case: &str, lib: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("public-docs").join(case);
    if dir.try_exists().unwrap() {
        std::fs::remove_dir_all(&dir).unwrap();
    }
    std::fs::create_dir_all(dir.join("src")).unwrap();
    let root: toml::Table = MANIFEST.parse().unwrap();
    let edition = root["workspace"]["package"]["edition"].as_str().unwrap();
    let mut lints = toml::Table::new();
    lints.insert("lints".to_owned(), root["workspace"]["lints"].clone());
    let mut workspace = toml::Table::new();
    workspace.insert("workspace".to_owned(), toml::Value::Table(lints));
    let manifest = format!(
        "[package]\nname = \"public-docs-{case}\"\nversion = \"0.0.0\"\nedition = \"{edition}\"\n\
         publish = false\n\n[lints]\nworkspace = true\n\n{workspace}"
    );
    std::fs::write(dir.join("Cargo.toml"), manifest).unwrap();
    std::fs::write(dir.join("src/lib.rs"), lib).unwrap();
    dir
}

/// Runs `cargo doc` over the scratch crate, offline, with `rustdocflags` as rustdoc's only
/// flags, or none. It runs from inside the repository, so the pinned toolchain and the
/// repository's cargo configuration apply as they do to the workspace.
fn document(dir: &Path, rustdocflags: Option<&str>) -> Documented {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let mut command = Command::new(cargo);
    command
        .current_dir(dir)
        .args(["doc", "--no-deps", "--offline", "--message-format", "json", "--target-dir"])
        .arg(dir.join("target"));
    // Cargo takes rustdoc's flags from CARGO_ENCODED_RUSTDOCFLAGS, else RUSTDOCFLAGS, else its
    // configuration (`build.rustdocflags` in any config file up to the user's). RUSTDOCFLAGS set,
    // even empty, keeps the configuration out, so no flags of the caller's reach the run.
    command.env_remove("CARGO_ENCODED_RUSTDOCFLAGS");
    command.env("RUSTDOCFLAGS", rustdocflags.unwrap_or_default());
    let output = command.output().unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut diagnostics = Vec::new();
    for line in stdout.lines() {
        let Ok(message) = serde_json::from_str::<serde_json::Value>(line) else { continue };
        if message["reason"] != "compiler-message" {
            continue;
        }
        let diagnostic = &message["message"];
        let Some(span) = diagnostic["spans"]
            .as_array()
            .and_then(|spans| spans.iter().find(|span| span["is_primary"] == true))
        else {
            continue;
        };
        // The path is the one cargo passed rustdoc, with the OS's separator.
        let file = span["file_name"].as_str().unwrap_or_default().replace('\\', "/");
        assert_eq!(file, "src/lib.rs", "a diagnostic outside the crate: {line}");
        diagnostics.push((
            diagnostic["level"].as_str().unwrap_or_default().to_owned(),
            diagnostic["code"]["code"].as_str().unwrap_or_default().to_owned(),
            span["line_start"].as_u64().unwrap_or_default(),
        ));
    }
    Documented {
        passed: output.status.success(),
        diagnostics,
        output: format!("{stdout}{}", String::from_utf8_lossy(&output.stderr)),
    }
}

/// The seeded function's `missing_docs` diagnostic at `level`.
fn missing_docs(level: &str) -> Diagnostic {
    (level.to_owned(), "missing_docs".to_owned(), 3)
}

#[test]
fn ci_rustdoc_fails_on_an_undocumented_public_function() {
    let run = document(&scratch_crate("undocumented", UNDOCUMENTED), Some(ci_rustdocflags()));
    assert!(!run.passed, "an undocumented public function passed: {}", run.output);
    assert_eq!(run.diagnostics, [missing_docs("error")], "only the seeded error: {}", run.output);
}

#[test]
fn without_the_ci_flags_an_undocumented_public_function_only_warns() {
    let run = document(&scratch_crate("undocumented-warn", UNDOCUMENTED), None);
    assert!(run.passed, "the lint alone failed the run: {}", run.output);
    assert_eq!(run.diagnostics, [missing_docs("warning")], "the lint is on: {}", run.output);
}

#[test]
fn ci_rustdoc_passes_the_crate_once_the_function_is_documented() {
    let run = document(&scratch_crate("documented", DOCUMENTED), Some(ci_rustdocflags()));
    assert!(run.passed, "the documented crate failed: {}", run.output);
    assert_eq!(run.diagnostics, Vec::<Diagnostic>::new(), "nothing to report: {}", run.output);
}
