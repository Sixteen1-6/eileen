//! The one native library (BUILD.md section 4.1, decisions D98 and D100): ONNX Runtime is opened at run time
//! and never linked, only the crates that may do so take `ort`, and the jobs that open it in a test
//! fetch the pinned file first. Check 15 takes the manifests over when WP0's phase B builds it.

use std::fs;

use super::{CI, has_key, job, jobs, position, steps, try_position};

/// The table `ort` belongs in: the systems the native table has an archive for.
const TABLE: &str =
    r#"cfg(any(windows, target_os = "macos", all(target_os = "linux", target_arch = "x86_64")))"#;

fn manifest(path: &str) -> toml::Table {
    let path = crate::repo_root().join(path);
    let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    toml::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The tables of a manifest that name a dependency on `ort`, such as `dev-dependencies` or a
/// target's `cfg(windows)`.
fn tables_with_ort(manifest: &toml::Table) -> Vec<String> {
    let has = |table: &toml::Table, kind: &str| {
        table.get(kind).and_then(toml::Value::as_table).is_some_and(|kind| kind.contains_key("ort"))
    };
    let mut found = Vec::new();
    for kind in ["dependencies", "dev-dependencies", "build-dependencies"] {
        if has(manifest, kind) {
            found.push(kind.to_owned());
        }
        let targets = manifest.get("target").and_then(toml::Value::as_table);
        for (target, table) in targets.into_iter().flatten() {
            if table.as_table().is_some_and(|table| has(table, kind)) {
                found.push(target.clone());
            }
        }
    }
    found
}

#[test]
fn ort_opens_onnx_runtime_and_links_nothing() {
    let root = manifest("Cargo.toml");
    let ort = &root["workspace"]["dependencies"]["ort"];
    let features: Vec<&str> =
        ort["features"].as_array().unwrap().iter().filter_map(toml::Value::as_str).collect();
    // `download-binaries` fetches a library nobody pinned, and `copy-dylibs` belongs to linking.
    assert_eq!(features, ["std", "ndarray", "load-dynamic"], "section 4.1's features");
    assert_eq!(ort["default-features"].as_bool(), Some(false), "they turn both of those on");
    // `cfg!(debug_assertions)` is what keeps a release build from reading ORT_DYLIB_PATH.
    let release = root["profile"]["release"].as_table().unwrap();
    assert!(!release.contains_key("debug-assertions"), "a release build has none");
}

#[test]
fn only_the_crates_that_run_models_take_ort_where_it_is_shipped() {
    let mut found = Vec::new();
    for entry in fs::read_dir(crate::repo_root().join("crates")).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        for table in tables_with_ort(&manifest(&format!("crates/{name}/Cargo.toml"))) {
            found.push((name.clone(), table));
        }
    }
    found.sort();
    // eileen-apps moves to the same table with the first tool that runs its face model.
    let expected = [("eileen-apps", "cfg(windows)"), ("eileen-speech", TABLE)];
    assert_eq!(found, expected.map(|(name, table)| (name.to_owned(), table.to_owned())));
}

#[test]
fn nothing_brings_sherpa_onnx_back() {
    let lock = manifest("Cargo.lock");
    let packages = lock["package"].as_array().unwrap();
    let names: Vec<&str> = packages.iter().filter_map(|package| package["name"].as_str()).collect();
    assert!(names.contains(&"ort"), "the lock was read");
    assert!(!names.iter().any(|name| name.starts_with("sherpa-onnx")), "decision D98");
}

#[test]
fn the_jobs_that_open_onnx_runtime_fetch_the_pinned_one_first() {
    let fetch = r#"run: cargo xtask fetch-native --print-env >> "$GITHUB_ENV""#;
    let opens = ["logic-linux", "logic-macos", "windows-test"];
    for name in opens {
        let steps = steps(&job(CI, name));
        let (fetch, tests) =
            (position(&steps, &[fetch]), position(&steps, &["run: cargo nextest run "]));
        assert!(fetch < tests, "{name}: fetched before the tests");
        for key in ["if:", "continue-on-error:"] {
            assert!(!has_key(&steps[fetch], key), "{name}: every run fetches it, or fails");
        }
    }
    // Everything else builds without it, which these jobs show by not having it.
    for name in jobs(CI) {
        let fetches = try_position(&steps(&job(CI, name)), &["fetch-native"]).is_some();
        assert_eq!(fetches, opens.contains(&name), "{name}");
    }
}
