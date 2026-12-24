//! Which fuzz targets a change touches, so a pull request fuzzes and builds only those.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::lint_repo::fuzz_entries;
use crate::repo::{GitRepo, Repo};

/// The files whose change touches every target, unless [`narrowed`] finds that it touches less:
/// the root manifest, which gives the crates their dependencies' features, the lockfile the build
/// copies, cargo's settings, and the fuzz workspace's own manifest and toolchain.
const EVERY_TARGET: [&str; 5] = [
    ".cargo/config.toml",
    "Cargo.lock",
    "Cargo.toml",
    "fuzz/Cargo.toml",
    "fuzz/rust-toolchain.toml",
];

/// The targets of the working tree at `root` that the commits since `base` touch, in name order.
pub(super) fn since(root: &Path, base: &str) -> Result<Vec<String>, String> {
    let table = |path: &str, text: &str| -> Result<toml::Table, String> {
        text.parse().map_err(|error| format!("{path} is not TOML: {error}"))
    };
    let repo = GitRepo::open(root, base, "HEAD").map_err(|error| error.to_string())?;
    let mut changed = Vec::new();
    for change in repo.changed_files().map_err(|error| error.to_string())? {
        if EVERY_TARGET.contains(&change.path.as_str()) {
            let [before, after] =
                [repo.read_fork_point(&change.path), repo.read_head(&change.path)]
                    .map(|text| text.map_err(|error| error.to_string()));
            let before = table(&change.path, &before?.unwrap_or_default())?;
            let after = table(&change.path, &after?.unwrap_or_default())?;
            changed.extend(narrowed(&change.path, before, after));
        } else {
            changed.push(change.path);
        }
    }
    let entries = fuzz_entries(root).map_err(|error| error.to_string())?;
    let read = |path: &str| -> Result<toml::Table, String> {
        let text = std::fs::read_to_string(root.join(path))
            .map_err(|error| format!("cannot read {path}: {error}"))?;
        table(path, &text)
    };
    let workspace = read("Cargo.toml")?;
    let mut folders = BTreeMap::new();
    for (target, entry) in entries {
        let mut list = Vec::new();
        if let Some(entry) = entry {
            let manifest = read(&format!("{}/Cargo.toml", entry.folder))?;
            list.extend(path_dependencies(&workspace, &entry.folder, &manifest));
            list.push(entry.folder);
        }
        folders.insert(target, list);
    }
    Ok(touched(&changed, &folders))
}

/// The paths that a change of one of [`EVERY_TARGET`] stands for: the file itself, unless its
/// content says that it touches less. A target that is new in the fuzz manifest stands for its
/// file. A lockfile that moves no third-party version stands for nothing, since what it says of
/// the repository's crates comes from their own manifests, and neither does a comment.
fn narrowed(path: &str, mut before: toml::Table, mut after: toml::Table) -> Vec<String> {
    let mut targets = Vec::new();
    match path {
        "fuzz/Cargo.toml" => {
            let bins = |manifest: &mut toml::Table| match manifest.remove("bin") {
                Some(toml::Value::Array(bins)) => bins,
                _ => Vec::new(),
            };
            let known = bins(&mut before);
            targets = bins(&mut after);
            targets.retain(|target| !known.contains(target));
        }
        "Cargo.lock" => {
            for lock in [&mut before, &mut after] {
                if let Some(toml::Value::Array(packages)) = lock.get_mut("package") {
                    packages.retain(|package| package.get("source").is_some());
                }
            }
        }
        _ => {}
    }
    if before != after {
        return vec![path.to_owned()];
    }
    let file = |target: &toml::Value| Some(format!("fuzz/{}", target.get("path")?.as_str()?));
    targets.iter().filter_map(file).collect()
}

/// The folders of the repository's crates that the crate in `folder` depends on directly, by a
/// path or through the workspace's own dependency table, for its normal dependencies on every
/// platform. A parser often lives in one of them (`speech_frame`'s, in `eileen-contracts`).
pub(super) fn path_dependencies(
    workspace: &toml::Table,
    folder: &str,
    manifest: &toml::Table,
) -> Vec<String> {
    let shared = workspace.get("workspace").and_then(|w| w.get("dependencies"));
    let targets = manifest.get("target").and_then(toml::Value::as_table);
    let tables = std::iter::once(manifest.get("dependencies"))
        .chain(targets.into_iter().flatten().map(|(_, target)| target.get("dependencies")))
        .flatten()
        .filter_map(toml::Value::as_table);
    let mut folders = BTreeSet::new();
    for (name, spec) in tables.flatten() {
        let path = match spec.get("path").and_then(toml::Value::as_str) {
            Some(path) => normalised(&format!("{folder}/{path}")),
            None if spec.get("workspace").and_then(toml::Value::as_bool) == Some(true) => {
                let path = shared.and_then(|s| s.get(name)).and_then(|d| d.get("path"));
                path.and_then(toml::Value::as_str).and_then(normalised)
            }
            None => None,
        };
        folders.extend(path);
    }
    folders.into_iter().collect()
}

/// A relative path with `.` and `..` resolved; `None` when it climbs out of the repository.
pub(super) fn normalised(path: &str) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            part => parts.push(part),
        }
    }
    Some(parts.join("/"))
}

/// The targets that the changed paths touch, in name order. `folders` gives, for each target,
/// the crate folders whose change touches it: its entry crate (the crate whose `fuzz_entry` it
/// calls) and the repository's crates that one depends on directly. Its target file, seeds and
/// regressions touch it too, and [`EVERY_TARGET`] touches every target.
pub(super) fn touched(changed: &[String], folders: &BTreeMap<String, Vec<String>>) -> Vec<String> {
    let every = changed.iter().any(|path| EVERY_TARGET.contains(&path.as_str()));
    let touches = |target: &str, crates: &[String]| {
        let file = format!("fuzz/fuzz_targets/{target}.rs");
        let mut prefixes =
            vec![format!("fuzz/corpus/{target}/"), format!("fuzz/regressions/{target}/")];
        prefixes.extend(crates.iter().map(|folder| format!("{folder}/")));
        changed.iter().any(|path| *path == file || prefixes.iter().any(|p| path.starts_with(p)))
    };
    folders
        .iter()
        .filter(|(target, crates)| every || touches(target, crates))
        .map(|(target, _)| target.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::{narrowed, normalised, path_dependencies, touched};

    fn paths(list: &[&str]) -> Vec<String> {
        list.iter().map(|&path| path.to_owned()).collect()
    }

    #[test]
    fn a_change_touches_the_targets_of_its_files_and_entry_crate() {
        let folders: BTreeMap<String, Vec<String>> = [
            ("sim", &["crates/eileen-sim"][..]),
            ("speech_frame", &["crates/eileen-contracts", "crates/eileen-speech"]),
            ("dispatch_line", &["crates/eileen-mcp"]),
            ("mcp_handshake", &["crates/eileen-mcp"]),
            ("broken", &[]),
        ]
        .into_iter()
        .map(|(target, list)| (target.to_owned(), paths(list)))
        .collect();
        let every = ["broken", "dispatch_line", "mcp_handshake", "sim", "speech_frame"];
        let cases: [(&[&str], &[&str]); 12] = [
            (&["crates/eileen-mcp/src/dispatch.rs"], &["dispatch_line", "mcp_handshake"]),
            (&["fuzz/fuzz_targets/sim.rs"], &["sim"]),
            (&["fuzz/corpus/speech_frame/seed-1"], &["speech_frame"]),
            (&["fuzz/regressions/broken/crash-1", "docs/BUILD.md"], &["broken"]),
            (&["crates/eileen-speech-win/src/lib.rs", "fuzz/corpus/sim-old/x"], &[]),
            (&["crates/eileen-contracts/src/speech/codec.rs"], &["speech_frame"]),
            (&["fuzz/README.md", "crates/eileen-simulator/src/lib.rs"], &[]),
            (&[".cargo/config.toml"], &every),
            (&["Cargo.lock"], &every),
            (&["Cargo.toml"], &every),
            (&["fuzz/Cargo.toml"], &every),
            (&["fuzz/rust-toolchain.toml"], &every),
        ];
        for (changed, expected) in cases {
            assert_eq!(touched(&paths(changed), &folders), paths(expected), "{changed:?}");
        }
    }

    #[test]
    fn a_shared_file_touches_every_target_only_when_its_content_can() {
        const FUZZ: &str = "[package.metadata]\ncargo-fuzz = true\n[dependencies]\na = \"1\"\n\
            [[bin]]\nname = \"sim\"\npath = \"fuzz_targets/sim.rs\"\n";
        const LOCK: &str = "version = 4\n[[package]]\nname = \"a\"\nversion = \"1.0.0\"\n\
            source = \"registry+https://example.org\"\n[[package]]\nname = \"eileen-sim\"\n";
        let new = "[[bin]]\nname = \"key\"\npath = \"fuzz_targets/key.rs\"\n";
        let cases = [
            ("fuzz/Cargo.toml", FUZZ, format!("# why\n{FUZZ}"), &[][..]),
            ("fuzz/Cargo.toml", FUZZ, format!("{FUZZ}{new}"), &["fuzz/fuzz_targets/key.rs"]),
            ("fuzz/Cargo.toml", FUZZ, FUZZ.replace("\"1\"", "\"2\"") + new, &["fuzz/Cargo.toml"]),
            ("Cargo.lock", LOCK, format!("{LOCK}dependencies = [\"a\"]\n"), &[]),
            ("Cargo.lock", LOCK, LOCK.replace("1.0.0", "1.0.1"), &["Cargo.lock"]),
            ("Cargo.toml", "[profile]\n", "[profile]\n# why\n".to_owned(), &[]),
            ("Cargo.toml", "[profile]\n", "[profile.dev]\n".to_owned(), &["Cargo.toml"]),
            ("Cargo.toml", "", "[profile]\n".to_owned(), &["Cargo.toml"]),
        ];
        for (path, before, after, expected) in cases {
            let found = narrowed(path, before.parse().unwrap(), after.parse().unwrap());
            assert_eq!(found, paths(expected), "{path}: {after}");
        }
    }

    #[test]
    fn a_target_follows_the_repository_crates_its_entry_crate_depends_on() {
        let workspace: toml::Table = "[workspace.dependencies]\n\
            eileen-contracts = { path = \"crates/eileen-contracts\" }\n\
            eileen-trace = { path = \"crates/eileen-trace\" }\n\
            serde = \"1.0.228\"\n"
            .parse()
            .unwrap();
        let manifest: toml::Table = "[dependencies]\n\
            eileen-contracts.workspace = true\n\
            serde.workspace = true\n\
            local = { path = \"../eileen-local\" }\n\
            [dev-dependencies]\n\
            eileen-trace.workspace = true\n\
            [target.'cfg(windows)'.dependencies]\n\
            eileen-audio = { path = \"../eileen-audio\" }\n\
            outside = { path = \"../../../elsewhere\" }\n"
            .parse()
            .unwrap();
        assert_eq!(
            path_dependencies(&workspace, "crates/eileen-speech", &manifest),
            ["crates/eileen-audio", "crates/eileen-contracts", "crates/eileen-local"],
            "normal dependencies on every platform, by path or through the workspace; not \
             dev-dependencies, registry crates or a path out of the repository"
        );
        assert_eq!(normalised("crates/a/./../b/").as_deref(), Some("crates/b"));
        assert_eq!(normalised("crates/../.."), None);
    }
}
