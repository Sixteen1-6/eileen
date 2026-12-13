//! Check 11 of BUILD.md section 4b.3, public items are documented, is delegated: rustc's
//! `missing_docs` lint names an undocumented public item, and CI turns its warning into a failure.
//! This is the check's config assertion. Its rules: `[workspace.lints.rust]` turns `missing_docs`
//! on, every member inherits the workspace lints, and a job that `all-green` waits for runs
//! `cargo doc --workspace` with `RUSTDOCFLAGS: -D warnings` on the step, without `--exclude`, and
//! with nothing that could let the step pass on a failure or skip it: no `||`, no `if:` on the
//! step and no `continue-on-error:` on it or its job. A job-level `if:` stays allowed, since
//! `logic-linux` runs only when Rust changed. Each rule is shown failing alone on a fixture and
//! holding on the repository. The clippy steps' `-D warnings` is held by
//! `clippy_lints_the_shipped_configuration_as_well_as_every_target`, and the end-to-end run of
//! rustdoc over an undocumented item by the integration test `it::public_docs`.

use std::path::Path;

use super::{CI, has_key, indent_of, job, jobs, steps, try_job};

/// The line of the doc step's `env:` that makes rustdoc fail on any warning.
const DENY_WARNINGS: &str = "RUSTDOCFLAGS: -D warnings";
/// The problem when the root manifest does not turn the lint on.
const LINT_OFF: &str = "Cargo.toml: `[workspace.lints.rust]` does not turn on `missing_docs` \
                        (`warn`, `deny` or `forbid`)";
/// The problem when no step documents the workspace.
const NO_DOC_STEP: &str = "no step runs `cargo doc --workspace`";

/// Every rule of check 11's configuration that the root manifest, the members' manifests (each
/// with its path) and the workflow break, one line each; empty when they hold.
fn public_docs_problems(
    manifest: &str,
    members: &[(String, String)],
    workflow: &str,
) -> Vec<String> {
    let mut problems = Vec::new();
    if !turns_on_missing_docs(manifest) {
        problems.push(LINT_OFF.to_owned());
    }
    for (path, member) in members {
        if !inherits_workspace_lints(member) {
            problems.push(format!(
                "{path}: does not inherit the workspace lints (`[lints]` with `workspace = true`)"
            ));
        }
    }
    problems.extend(doc_step_problems(workflow));
    problems
}

/// Whether `[workspace.lints.rust]` sets `missing_docs` to a level that reports it, written
/// as a level or as a table with one.
fn turns_on_missing_docs(manifest: &str) -> bool {
    let Ok(manifest) = manifest.parse::<toml::Table>() else { return false };
    let lint = manifest
        .get("workspace")
        .and_then(|w| w.get("lints"))
        .and_then(|l| l.get("rust"))
        .and_then(|r| r.get("missing_docs"));
    let level = lint.and_then(|v| v.as_str().or_else(|| v.get("level")?.as_str()));
    matches!(level, Some("warn" | "deny" | "forbid"))
}

/// Whether a member's manifest has `[lints]` with `workspace = true`. Cargo refuses any other
/// key beside it, so a member that inherits cannot lower `missing_docs` in its manifest.
fn inherits_workspace_lints(member: &str) -> bool {
    let Ok(member) = member.parse::<toml::Table>() else { return false };
    member.get("lints").and_then(|l| l.get("workspace")).and_then(toml::Value::as_bool)
        == Some(true)
}

/// The words of a step's `cargo doc` command over the whole workspace, if it has one.
fn workspace_doc_command(step: &str) -> Option<Vec<&str>> {
    step.lines().find_map(|line| {
        let command = line.trim_start_matches("- ").trim_start_matches("run: ");
        let words: Vec<&str> = command.split_whitespace().collect();
        (words.starts_with(&["cargo", "doc"]) && words.contains(&"--workspace")).then_some(words)
    })
}

/// Whether a job's own keys, not its steps' or a comment, include `key`.
fn job_has_key(job: &[&str], key: &str) -> bool {
    job.iter().any(|line| indent_of(line) == 4 && line.trim().starts_with(key))
}

/// The jobs `all-green` waits for, from its `needs:` line, as a list or one name.
fn blocking_jobs(workflow: &str) -> Vec<&str> {
    let Some(job) = try_job(workflow, "all-green") else { return Vec::new() };
    let Some(needs) = job.iter().find_map(|line| line.trim().strip_prefix("needs:")) else {
        return Vec::new();
    };
    let needs = needs.split(" #").next().unwrap_or_default().trim();
    let needs = needs.strip_prefix('[').and_then(|n| n.strip_suffix(']')).unwrap_or(needs);
    needs.split(',').map(str::trim).filter(|name| !name.is_empty()).collect()
}

/// The doc steps' rules: there is one, and each denies warnings on the step itself, has no
/// `if:`, `continue-on-error:` (its job neither), `||` or `--exclude`, and sits in a job
/// `all-green` waits for.
fn doc_step_problems(workflow: &str) -> Vec<String> {
    let blocking = blocking_jobs(workflow);
    let mut problems = Vec::new();
    let mut found = false;
    for name in jobs(workflow) {
        let job = job(workflow, name);
        for step in steps(&job) {
            let Some(command) = workspace_doc_command(&step) else { continue };
            found = true;
            let first = step.lines().next().unwrap_or_default();
            if !step.lines().any(|line| line.trim_start_matches("- ") == DENY_WARNINGS) {
                problems.push(format!("{name}: `{first}` runs rustdoc without `{DENY_WARNINGS}`"));
            }
            for key in ["if:", "continue-on-error:"] {
                if has_key(&step, key) {
                    problems.push(format!("{name}: `{first}` has `{key}`, so it may skip or pass"));
                }
            }
            if step.contains("||") {
                problems.push(format!("{name}: `{first}` has `||`, so it may pass on a failure"));
            }
            if command.contains(&"--exclude") {
                problems.push(format!("{name}: `{first}` leaves members out with `--exclude`"));
            }
            if job_has_key(&job, "continue-on-error:") {
                problems.push(format!("{name}: the job has `continue-on-error:`, so it may pass"));
            }
            if !blocking.contains(&name) {
                problems.push(format!("{name}: `all-green` does not wait for the job"));
            }
        }
    }
    if !found {
        problems.push(NO_DOC_STEP.to_owned());
    }
    problems
}

/// The manifest of every workspace member, by its path from the root, in order: `members`
/// entries are literal paths or a folder followed by `/*`, and `exclude` takes a path out.
fn member_manifests(root: &Path, manifest: &str) -> Vec<(String, String)> {
    let manifest: toml::Table = manifest.parse().unwrap();
    let workspace = &manifest["workspace"];
    let list = |key: &str| -> Vec<String> {
        workspace.get(key).and_then(toml::Value::as_array).map_or_else(Vec::new, |entries| {
            entries.iter().map(|entry| entry.as_str().unwrap().to_owned()).collect()
        })
    };
    let excluded = list("exclude");
    let mut folders = Vec::new();
    for member in list("members") {
        if let Some(parent) = member.strip_suffix("/*") {
            for entry in std::fs::read_dir(root.join(parent)).unwrap() {
                let name = entry.unwrap().file_name().into_string().unwrap();
                folders.push(format!("{parent}/{name}"));
            }
        } else {
            folders.push(member);
        }
    }
    for folder in &folders {
        assert!(!folder.contains(['*', '?', '[']), "teach member_manifests the glob `{folder}`");
    }
    folders.retain(|folder| !excluded.contains(folder));
    folders.sort();
    folders
        .into_iter()
        .map(|folder| format!("{folder}/Cargo.toml"))
        .filter(|path| root.join(path).is_file())
        .map(|path| {
            let text = std::fs::read_to_string(root.join(&path)).unwrap();
            (path, text)
        })
        .collect()
}

#[test]
fn the_workspace_turns_check_11_on() {
    let root = crate::repo_root();
    let manifest = std::fs::read_to_string(root.join("Cargo.toml")).unwrap();
    let members = member_manifests(&root, &manifest);
    let paths: Vec<&str> = members.iter().map(|(path, _)| path.as_str()).collect();
    assert!(paths.contains(&"xtask/Cargo.toml"), "the literal member is read: {paths:?}");
    assert!(
        paths.contains(&"crates/eileen-contracts/Cargo.toml"),
        "the members under crates/ are read: {paths:?}"
    );
    assert_eq!(public_docs_problems(&manifest, &members, CI), Vec::<String>::new());
}

/// A root manifest that turns the lint on; each case of `BROKEN_RULES` may edit it.
const MANIFEST: &str = r#"[workspace]
members = ["crates/*", "xtask"]

[workspace.lints.rust]
unsafe_code = "deny"
missing_docs = "warn"
"#;

/// Two members' manifests that inherit the workspace lints.
const MEMBERS: [(&str, &str); 2] = [
    (
        "crates/one/Cargo.toml",
        "[package]\nname = \"one\"\nedition.workspace = true\n\n[lints]\nworkspace = true\n",
    ),
    (
        "xtask/Cargo.toml",
        "[package]\nname = \"xtask\"\nedition.workspace = true\n\n[lints]\nworkspace = true\n",
    ),
];

/// A workflow whose doc step denies warnings and blocks; each case may edit it.
const WORKFLOW: &str = r"name: example
on: pull_request
jobs:
  lint:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v0
      - name: Clippy, warnings denied
        run: cargo clippy --workspace --all-targets -- -D warnings
      - name: Docs, warnings denied
        # A comment is not part of the step.
        env:
          RUSTDOCFLAGS: -D warnings
        run: cargo doc --workspace --no-deps --locked
  all-green:
    needs: [lint]
    if: always()
    runs-on: ubuntu-latest
    steps:
      - run: echo done
";

/// One edit to the fixture: a text found once in the manifest, a member or the workflow, and
/// what replaces it.
type Edit = (&'static str, &'static str);

/// Each case: what it breaks, its edits to the fixture, and the one problem it gives.
const BROKEN_RULES: [(&str, &[Edit], &str); 14] = [
    ("the lint allowed", &[("missing_docs = \"warn\"", "missing_docs = \"allow\"")], LINT_OFF),
    ("the lint left out", &[("missing_docs = \"warn\"\n", "")], LINT_OFF),
    (
        "the lint as a table without a level",
        &[("missing_docs = \"warn\"", "missing_docs = { priority = 1 }")],
        LINT_OFF,
    ),
    (
        "a member without the workspace lints",
        &[("name = \"one\"\nedition.workspace = true\n\n[lints]\nworkspace = true\n", "")],
        "crates/one/Cargo.toml: does not inherit the workspace lints (`[lints]` with \
         `workspace = true`)",
    ),
    (
        "a member that turns inheritance off",
        &[(
            "name = \"xtask\"\nedition.workspace = true\n\n[lints]\nworkspace = true\n",
            "[lints]\nworkspace = false\n",
        )],
        "xtask/Cargo.toml: does not inherit the workspace lints (`[lints]` with \
         `workspace = true`)",
    ),
    (
        "rustdoc without the flags",
        &[("        env:\n          RUSTDOCFLAGS: -D warnings\n", "")],
        "lint: `- name: Docs, warnings denied` runs rustdoc without `RUSTDOCFLAGS: -D warnings`",
    ),
    (
        "rustdoc only warning",
        &[("RUSTDOCFLAGS: -D warnings", "RUSTDOCFLAGS: -W warnings")],
        "lint: `- name: Docs, warnings denied` runs rustdoc without `RUSTDOCFLAGS: -D warnings`",
    ),
    (
        "a doc step that may pass on a failure",
        &[(
            "        run: cargo doc --workspace",
            "        continue-on-error: true\n        run: cargo doc --workspace",
        )],
        "lint: `- name: Docs, warnings denied` has `continue-on-error:`, so it may skip or pass",
    ),
    (
        "a doc step that may be skipped",
        &[(
            "        run: cargo doc --workspace",
            "        if: github.event_name == 'push'\n        run: cargo doc --workspace",
        )],
        "lint: `- name: Docs, warnings denied` has `if:`, so it may skip or pass",
    ),
    (
        "a doc command that may pass on a failure",
        &[("--no-deps --locked\n", "--no-deps --locked || true\n")],
        "lint: `- name: Docs, warnings denied` has `||`, so it may pass on a failure",
    ),
    (
        "a doc command that leaves a member out",
        &[("--workspace --no-deps", "--workspace --exclude one --no-deps")],
        "lint: `- name: Docs, warnings denied` leaves members out with `--exclude`",
    ),
    (
        "a doc job that may pass on a failure",
        &[("  lint:\n    runs-on:", "  lint:\n    continue-on-error: true\n    runs-on:")],
        "lint: the job has `continue-on-error:`, so it may pass",
    ),
    (
        "a doc job all-green does not wait for",
        &[("needs: [lint]", "needs: [other]")],
        "lint: `all-green` does not wait for the job",
    ),
    (
        "one crate documented, not the workspace",
        &[("cargo doc --workspace --no-deps", "cargo doc -p one --no-deps")],
        NO_DOC_STEP,
    ),
];

#[test]
fn the_fixture_holds_check_11() {
    let members: Vec<(String, String)> =
        MEMBERS.iter().map(|(path, text)| ((*path).to_owned(), (*text).to_owned())).collect();
    assert_eq!(public_docs_problems(MANIFEST, &members, WORKFLOW), Vec::<String>::new());
}

#[test]
fn each_broken_rule_of_check_11_is_named() {
    for (case, edits, problem) in BROKEN_RULES {
        let mut manifest = MANIFEST.to_owned();
        let mut members: Vec<(String, String)> =
            MEMBERS.iter().map(|(path, text)| ((*path).to_owned(), (*text).to_owned())).collect();
        let mut workflow = WORKFLOW.to_owned();
        for (from, to) in edits {
            let mut texts: Vec<&mut String> = vec![&mut manifest, &mut workflow];
            texts.extend(members.iter_mut().map(|(_, text)| text));
            let found: Vec<&mut String> =
                texts.into_iter().filter(|text| text.matches(from).count() == 1).collect();
            assert_eq!(found.len(), 1, "{case}: `{from}` is in exactly one fixture file, once");
            for text in found {
                *text = text.replacen(from, to, 1);
            }
        }
        assert_eq!(
            public_docs_problems(&manifest, &members, &workflow),
            [problem],
            "{case}: one problem"
        );
    }
}
