//! Check 11 of BUILD.md section 4b.3 delegates public documentation to Rust.

use std::fs;
use std::path::Path;

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()
}

#[test]
fn every_member_inherits_the_public_docs_lint() {
    let manifest: toml::Table = toml::from_str(include_str!("../../../Cargo.toml")).unwrap();
    let workspace = &manifest["workspace"];
    assert_eq!(workspace["lints"]["rust"]["missing_docs"].as_str(), Some("warn"));

    // Section 3.1 has one glob for the product crates and literal paths for the tools.
    let mut members = Vec::new();
    for member in workspace["members"].as_array().unwrap() {
        match member.as_str().unwrap() {
            "crates/*" => {
                for entry in fs::read_dir(root().join("crates")).unwrap() {
                    let path = entry.unwrap().path();
                    if path.is_dir() {
                        members.push(path);
                    }
                }
            }
            path => members.push(root().join(path)),
        }
    }
    members.sort();
    for member in members {
        let path = member.join("Cargo.toml");
        let package: toml::Table = toml::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(
            package.get("lints").and_then(|t| t.get("workspace")).and_then(toml::Value::as_bool),
            Some(true),
            "{} must inherit the workspace lints",
            path.display()
        );
    }
}

#[test]
fn ci_denies_warnings_when_documenting_the_workspace() {
    let ci = include_str!("../../../.github/workflows/ci.yml");
    let lines: Vec<_> = ci.lines().map(str::trim).collect();
    assert!(
        lines.windows(2).any(|pair| {
            pair == ["RUSTDOCFLAGS: -D warnings", "run: cargo doc --workspace --no-deps --locked"]
        }),
        "ci.yml must deny warnings on the cargo doc step"
    );
}

#[test]
fn nightly_checks_an_undocumented_public_item() {
    let workflow = root().join(".github/workflows/nightly.yml");
    let nightly = fs::read_to_string(workflow).unwrap_or_default();
    for line in ["schedule:", "run: bash xtask/tests/it/public-docs.sh"] {
        assert!(nightly.lines().any(|s| s.trim() == line), "nightly.yml needs `{line}`");
    }
    assert!(root().join("xtask/tests/it/public-docs.sh").is_file(), "missing check 11 fixture");
}

// The Linux job must distinguish the seeded error from a broken build or a disabled lint.
#[cfg(unix)]
#[test]
fn only_the_seeded_error_counts_as_evidence() {
    for (case, passes) in [
        ("missing_docs", true),
        ("unused_imports", false),
        ("success", false),
        ("broken_control", false),
    ] {
        let result = std::process::Command::new("timeout")
            .current_dir(root())
            .args(["10", "bash", "-c"])
            .arg(r#"
                cargo() {
                    if grep -q '^///' "$scratch/src/lib.rs"; then
                        [[ $CASE != broken_control ]]
                        return
                    fi
                    if [[ $CASE == success ]]; then return 0; fi
                    printf '{"reason":"compiler-message","message":{"level":"error","code":{"code":"%s"},"spans":[{"file_name":"src/lib.rs","line_start":2,"is_primary":true}]}}\n' "$CASE"
                    echo '{"reason":"build-finished","success":false}'
                    return 101
                }
                source xtask/tests/it/public-docs.sh
            "#)
            .env("GITHUB_ACTIONS", "true")
            .env("CASE", case)
            .output()
            .unwrap();
        assert_eq!(result.status.success(), passes, "{case}: {result:?}");
    }
}
