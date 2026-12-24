//! Check 17: the fuzz targets and the simulator's regressions (BUILD.md sections 4b.3 and 4.7).
//!
//! Every target `fuzz/fuzz_targets/<target>.rs` is a `[[bin]]` of `fuzz/Cargo.toml` with that
//! name and path, and every `[[bin]]` has its file. The target's code (comments do not count)
//! calls `<crate>::fuzz_entry::<target>`, where `<crate>` is one of the manifest's path
//! dependencies, and that crate defines `fn <target>` in its `fuzz_entry` module:
//! `src/fuzz_entry.rs`, `src/fuzz_entry/mod.rs` or a `mod fuzz_entry` block in `src/lib.rs`.
//!
//! An entry whose input parameter starts with `_` reads nothing: a stub its package has not filled
//! in yet (`fuzz/README.md`), which clippy's `used_underscore_binding` keeps honest. A real entry
//! has a seed corpus, `fuzz/corpus/<target>/` with at least one seed (a `README.md` or a dotfile
//! is not one), and its crate's `tests/it/fuzz_corpus.rs`, declared in `tests/it/main.rs`, calls
//! `fuzz_entry::<target>` to replay it on every OS. Every corpus stays a minimised set: no seed
//! over [`MAX_SEED`] bytes and at most [`MAX_CORPUS`] per target, since the corpus fuzzing grows
//! is kept as an artifact. A folder under `fuzz/corpus/` or `fuzz/regressions/` belongs to a
//! target.
//!
//! Every simulator regression, `crates/eileen-sim/regressions/<name>.toml`, is in the form
//! `eileen-sim` writes a `SimRegression` (section 3.3.16), which is stricter than what it decodes:
//! a non-empty `profile` and `invariant`, an optional `seed` written as a decimal string that fits
//! 64 bits, the `found_at_commit` as 7 to 64 hex digits, `inputs` as strings that each hold one
//! JSON object, `faults` as tables of exactly `seq`, `site` and `fault`, and no other key. xtask
//! does not link the contracts, so this reads the form; `eileen-sim`'s `regressions` test decodes
//! and replays each file.

use std::collections::{BTreeMap, BTreeSet};
use std::io;

use super::lexer::lex;
use super::{Check, Finding, Tree, TreeError, has_extension};

/// The largest seed, in bytes.
pub(crate) const MAX_SEED: u64 = 16 * 1024;

/// The largest seed corpus of one target, in bytes.
pub(crate) const MAX_CORPUS: u64 = 128 * 1024;

/// The fuzz workspace's manifest.
const MANIFEST: &str = "fuzz/Cargo.toml";

/// Where the targets live.
const TARGETS: &str = "fuzz/fuzz_targets/";

/// Where the seed corpora live.
const CORPUS: &str = "fuzz/corpus/";

/// Where the simulator's regressions live.
const SIM_REGRESSIONS: &str = "crates/eileen-sim/regressions/";

/// How to fix a regression's form.
const SHAPE: &str = "write it as `eileen-sim` writes a `SimRegression` (BUILD.md section \
     3.3.16): `profile`, an optional decimal-string `seed`, `found_at_commit`, `inputs` (one JSON \
     object per string), `faults` (`seq`, `site`, `fault`) and `invariant`";

/// How to fix a target's call or entry.
const ENTRY: &str = "call `<crate>::fuzz_entry::<target>` in the crate BUILD.md section 4.7 \
     names, a path dependency of fuzz/Cargo.toml, and define the function there, in \
     `src/fuzz_entry.rs` or a `mod fuzz_entry` in `src/lib.rs`";

/// What the fuzz workspace's manifest declares.
struct Manifest {
    /// Each `[[bin]]`'s path, by name.
    bins: BTreeMap<String, String>,
    /// Each path dependency's folder from the root, by its name in code (`-` as `_`).
    crates: BTreeMap<String, String>,
}

/// Runs check 17.
pub(crate) fn check(tree: &dyn Tree, findings: &mut Vec<Finding>) -> Result<(), TreeError> {
    let files: BTreeSet<&str> = tree.files().iter().map(String::as_str).collect();
    let targets: BTreeSet<&str> = files
        .iter()
        .filter_map(|path| path.strip_prefix(TARGETS)?.strip_suffix(".rs"))
        .filter(|name| !name.contains('/'))
        .collect();
    if (!targets.is_empty() || files.contains(MANIFEST))
        && let Some(manifest) = manifest(tree, findings)?
    {
        bins(&manifest, &files, &targets, findings);
        for target in &targets {
            entry(tree, &files, &manifest, target, findings)?;
        }
    }
    for folder in [CORPUS, "fuzz/regressions/"] {
        let owners: BTreeSet<&str> = files
            .iter()
            .filter_map(|path| path.strip_prefix(folder)?.split_once('/'))
            .map(|(name, _)| name)
            .collect();
        for owner in &owners {
            if !targets.contains(owner) {
                findings.push(finding(
                    &format!("{folder}{owner}"),
                    format!("`{owner}` is not a fuzz target, so nothing reads this folder"),
                    "rename it to its target's name, or remove it with the target it belonged to",
                ));
            } else if folder == CORPUS {
                caps(tree, &files, owner, findings)?;
            }
        }
    }
    for path in files.iter().filter(|path| path.starts_with(SIM_REGRESSIONS)) {
        let name = path.get(SIM_REGRESSIONS.len()..).unwrap_or_default();
        if name.contains('/') || !has_extension(name, "toml") {
            continue;
        }
        let text = tree.read(path)?.unwrap_or_default();
        if let Some(problem) = regression(&text) {
            findings.push(finding(path, problem, SHAPE));
        }
    }
    Ok(())
}

/// What a fuzz target runs, for `cargo xtask fuzz`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    /// The folder, from the repository root, of the crate whose `fuzz_entry` it calls.
    pub(crate) folder: String,
    /// Whether that function reads its input. A stub does not, so fuzzing it proves nothing.
    pub(crate) reads: bool,
}

/// Each fuzz target with its entry; `None` when the call, the crate or the function is missing,
/// which [`check`] reports.
pub(crate) fn entries(tree: &dyn Tree) -> Result<BTreeMap<String, Option<Entry>>, TreeError> {
    let crates = manifest(tree, &mut Vec::new())?.map(|manifest| manifest.crates);
    let mut entries = BTreeMap::new();
    for path in tree.files() {
        let target = path.strip_prefix(TARGETS).and_then(|name| name.strip_suffix(".rs"));
        let Some(target) = target.filter(|name| !name.contains('/')) else {
            continue;
        };
        let source = lex(&tree.read(path)?.unwrap_or_default()).code;
        let krate = caller(&source, target);
        let folder = krate.and_then(|krate| crates.as_ref()?.get(krate));
        let param = folder.map_or(Ok(None), |folder| defined(tree, folder, target))?;
        let entry = folder.zip(param).map(|(folder, param)| Entry {
            folder: folder.clone(),
            reads: !param.starts_with('_'),
        });
        entries.insert(target.to_owned(), entry);
    }
    Ok(entries)
}

/// A finding of this check, on a whole file or folder.
fn finding(path: &str, problem: String, fix: &str) -> Finding {
    Finding::new(Check::Fuzz, path, None, problem, fix)
}

/// The manifest's bins and path dependencies, or `None` (reported) when it is not TOML.
fn manifest(tree: &dyn Tree, findings: &mut Vec<Finding>) -> Result<Option<Manifest>, TreeError> {
    let text = tree.read(MANIFEST)?.unwrap_or_default();
    let table = match text.parse::<toml::Table>() {
        Ok(table) => table,
        Err(error) => {
            findings.push(finding(
                MANIFEST,
                format!("the fuzz workspace's manifest is not TOML: {error}"),
                "fix the manifest, which cargo-fuzz reads",
            ));
            return Ok(None);
        }
    };
    let bins = table
        .get("bin")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|bin| {
            let name = bin.get("name")?.as_str()?;
            Some((name.to_owned(), bin.get("path")?.as_str()?.to_owned()))
        })
        .collect();
    let crates = table
        .get("dependencies")
        .and_then(toml::Value::as_table)
        .into_iter()
        .flatten()
        .filter_map(|(name, spec)| {
            let path = spec.get("path")?.as_str()?;
            Some((name.replace('-', "_"), folder(path)?))
        })
        .collect();
    Ok(Some(Manifest { bins, crates }))
}

/// A path dependency's folder from the repository root, given from `fuzz/`; `None` if it climbs
/// out of the repository.
fn folder(relative: &str) -> Option<String> {
    let mut parts = vec!["fuzz"];
    for part in relative.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            other => parts.push(other),
        }
    }
    Some(parts.join("/"))
}

/// Checks that the manifest's `[[bin]]` entries and the target files match one to one.
fn bins(
    manifest: &Manifest,
    files: &BTreeSet<&str>,
    targets: &BTreeSet<&str>,
    findings: &mut Vec<Finding>,
) {
    for (name, path) in &manifest.bins {
        let expected = format!("fuzz_targets/{name}.rs");
        let problem = if *path != expected {
            format!("`[[bin]]` `{name}` builds `{path}`; a target's bin builds `{expected}`")
        } else if !files.contains(format!("fuzz/{path}").as_str()) {
            format!("`[[bin]]` `{name}` builds `{path}`, which does not exist")
        } else {
            continue;
        };
        findings.push(finding(MANIFEST, problem, "point each bin at its own target file"));
    }
    for target in targets.iter().filter(|target| !manifest.bins.contains_key(**target)) {
        findings.push(finding(
            &format!("{TARGETS}{target}.rs"),
            format!("`{target}` has no `[[bin]]` in fuzz/Cargo.toml, so cargo-fuzz cannot run it"),
            "add a `[[bin]]` with its name and path, `test = false`, `doc = false`, \
             `bench = false`",
        ));
    }
}

/// Checks one target's call, its entry and, for a real entry, its corpus and replay test.
fn entry(
    tree: &dyn Tree,
    files: &BTreeSet<&str>,
    manifest: &Manifest,
    target: &str,
    findings: &mut Vec<Finding>,
) -> Result<(), TreeError> {
    let file = format!("{TARGETS}{target}.rs");
    let source = lex(&tree.read(&file)?.unwrap_or_default()).code;
    let Some(krate) = caller(&source, target) else {
        let problem = format!("`{target}` never calls `<crate>::fuzz_entry::{target}`");
        findings.push(finding(&file, problem, ENTRY));
        return Ok(());
    };
    let Some(dir) = manifest.crates.get(krate) else {
        let problem =
            format!("`{target}` calls into `{krate}`, which fuzz/Cargo.toml does not depend on");
        findings.push(finding(&file, problem, ENTRY));
        return Ok(());
    };
    let Some(param) = defined(tree, dir, target)? else {
        let problem = format!("`{krate}::fuzz_entry` defines no `fn {target}`");
        findings.push(finding(&file, problem, ENTRY));
        return Ok(());
    };
    if param.starts_with('_') {
        return Ok(());
    }
    let prefix = format!("{CORPUS}{target}/");
    if !files.iter().any(|path| path.starts_with(&prefix) && is_seed(path)) {
        findings.push(finding(
            &format!("{CORPUS}{target}"),
            format!("`{target}` reads its input but has no seed corpus"),
            "commit a few minimised seeds under fuzz/corpus/<target>/, one input per file",
        ));
    }
    let replay = format!("{dir}/tests/it/fuzz_corpus.rs");
    let replays = tree.read(&replay)?.is_some_and(|text| names_entry(&lex(&text).code, target));
    if replays {
        let main = format!("{dir}/tests/it/main.rs");
        let declared = tree.read(&main)?.is_some_and(|text| declares(&lex(&text).code));
        if !declared {
            findings.push(finding(
                &main,
                "`tests/it/main.rs` does not declare `mod fuzz_corpus`, so the replay test never \
                 builds"
                    .to_owned(),
                "add `mod fuzz_corpus;` beside the other test modules",
            ));
        }
    } else {
        findings.push(finding(
            &replay,
            format!("nothing replays `{target}`'s corpus: no call of `fuzz_entry::{target}` here"),
            "replay `fuzz/corpus/<target>/` and `fuzz/regressions/<target>/` through the entry, \
             as the other replay tests do",
        ));
    }
    Ok(())
}

/// Whether a file in a corpus folder is a seed rather than a note about the folder.
fn is_seed(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or_default();
    !name.starts_with('.') && name != "README.md"
}

/// Whether test code declares the replay module.
fn declares(code: &str) -> bool {
    code.split([';', '{', '}'])
        .any(|item| item.split_whitespace().rev().take(2).eq(["fuzz_corpus", "mod"]))
}

/// The crate whose `fuzz_entry::<target>` the code calls, as written there.
fn caller<'a>(code: &'a str, target: &str) -> Option<&'a str> {
    let needle = format!("::fuzz_entry::{target}");
    code.match_indices(&needle).find_map(|(at, _)| {
        let after = code.get(at + needle.len()..).unwrap_or_default();
        if after.starts_with(|c: char| c.is_alphanumeric() || c == '_') {
            return None;
        }
        let before = code.get(..at).unwrap_or_default();
        let start = before
            .char_indices()
            .rev()
            .take_while(|(_, c)| c.is_ascii_alphanumeric() || *c == '_')
            .last()
            .map_or(at, |(index, _)| index);
        before.get(start..).filter(|krate| !krate.is_empty())
    })
}

/// Whether code calls `fuzz_entry::<target>`, the whole name.
fn names_entry(code: &str, target: &str) -> bool {
    let needle = format!("fuzz_entry::{target}");
    code.match_indices(&needle).any(|(at, _)| {
        let after = code.get(at + needle.len()..).unwrap_or_default();
        !after.starts_with(|c: char| c.is_alphanumeric() || c == '_')
    })
}

/// The name of the input parameter of `fn <target>` in the crate's `fuzz_entry` module, if the
/// module's code defines it.
fn defined(tree: &dyn Tree, dir: &str, target: &str) -> Result<Option<String>, TreeError> {
    let module = if let Some(text) = tree.read(&format!("{dir}/src/fuzz_entry.rs"))? {
        lex(&text).code
    } else if let Some(text) = tree.read(&format!("{dir}/src/fuzz_entry/mod.rs"))? {
        lex(&text).code
    } else {
        let lib = lex(&tree.read(&format!("{dir}/src/lib.rs"))?.unwrap_or_default()).code;
        lib.find("mod fuzz_entry").and_then(|at| lib.get(at..)).unwrap_or_default().to_owned()
    };
    let needle = format!("fn {target}");
    Ok(module.match_indices(&needle).find_map(|(at, _)| {
        let after = module.get(at + needle.len()..)?;
        if after.starts_with(|c: char| c.is_alphanumeric() || c == '_') {
            return None;
        }
        let params = after.get(after.find('(')? + 1..)?;
        let first = params.get(..params.find(':')?)?.trim();
        let name = first.strip_prefix("mut ").unwrap_or(first).trim();
        let plain = !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_');
        plain.then(|| name.to_owned())
    }))
}

/// Checks that a target's seed corpus stays within the caps.
fn caps(
    tree: &dyn Tree,
    files: &BTreeSet<&str>,
    target: &str,
    findings: &mut Vec<Finding>,
) -> Result<(), TreeError> {
    let prefix = format!("{CORPUS}{target}/");
    let fix = "minimise it (`cargo fuzz tmin` for a seed, `cmin` for the set); what fuzzing finds \
         stays out of here, in `fuzz/target/fuzz-corpus/`";
    let mut total = 0_u64;
    for seed in files.iter().copied().filter(|path| path.starts_with(&prefix)) {
        let size = size(tree, seed)?;
        total = total.saturating_add(size);
        if size > MAX_SEED {
            let problem = format!("a seed over the {MAX_SEED}-byte cap");
            findings.push(finding(seed, problem, fix));
        }
    }
    if total > MAX_CORPUS {
        let problem = format!("seeds of at least {total} bytes, over the {MAX_CORPUS}-byte cap");
        findings.push(finding(&format!("{CORPUS}{target}"), problem, fix));
    }
    Ok(())
}

/// A file's size in bytes, read no further than one byte past the corpus cap.
fn size(tree: &dyn Tree, path: &str) -> Result<u64, TreeError> {
    let reader = tree.reader(path)?;
    let limit = MAX_CORPUS.max(MAX_SEED).saturating_add(1);
    io::copy(&mut io::Read::take(reader, limit), &mut io::sink())
        .map_err(|error| TreeError(format!("cannot read {path}: {error}")))
}

/// What is wrong with a simulator regression's text, if anything.
fn regression(text: &str) -> Option<String> {
    let table: toml::Table = match text.parse() {
        Ok(table) => table,
        Err(error) => return Some(format!("not TOML: {error}")),
    };
    let known = ["profile", "seed", "found_at_commit", "inputs", "faults", "invariant"];
    if let Some(key) = table.keys().find(|key| !known.contains(&key.as_str())) {
        return Some(format!("`{key}` is not a field of a regression"));
    }
    let text_of = |key: &str| table.get(key).and_then(toml::Value::as_str);
    for key in ["profile", "invariant"] {
        if text_of(key).is_none_or(str::is_empty) {
            return Some(format!("`{key}` is missing or empty"));
        }
    }
    if let Some(seed) = table.get("seed") {
        let fits = seed.as_str().is_some_and(|text| {
            !text.is_empty()
                && text.bytes().all(|b| b.is_ascii_digit())
                && text.parse::<u64>().is_ok()
        });
        if !fits {
            return Some("`seed` is not a decimal string that fits 64 bits".to_owned());
        }
    }
    let commit = text_of("found_at_commit").unwrap_or_default();
    if !(7..=64).contains(&commit.len()) || !commit.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Some("`found_at_commit` is not a commit hash of 7 to 64 hex digits".to_owned());
    }
    let Some(inputs) = table.get("inputs").and_then(toml::Value::as_array) else {
        return Some("`inputs` is missing or not a list".to_owned());
    };
    for (index, input) in inputs.iter().enumerate() {
        let object = input
            .as_str()
            .and_then(|line| serde_json::from_str::<serde_json::Value>(line).ok())
            .is_some_and(|value| value.is_object());
        if !object {
            return Some(format!("input {} is not one JSON object in a string", index + 1));
        }
    }
    let Some(faults) = table.get("faults").and_then(toml::Value::as_array) else {
        return Some("`faults` is missing or not a list".to_owned());
    };
    for (index, fault) in faults.iter().enumerate() {
        let whole = fault.get("seq").and_then(toml::Value::as_integer).is_some_and(|seq| seq >= 0)
            && fault.get("site").and_then(toml::Value::as_str).is_some()
            && fault.get("fault").and_then(toml::Value::as_str).is_some()
            && fault.as_table().is_some_and(|table| table.len() == 3);
        if !whole {
            return Some(format!(
                "fault {} is not a table of `seq`, `site` and `fault`",
                index + 1
            ));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::{MAX_CORPUS, MAX_SEED};
    use crate::lint_repo::mem::{GOOD_CRATE_DOC, GOOD_FUZZ_CARGO, MemTree};
    use crate::lint_repo::{Check, Finding, run};

    const REGRESSION: &str = "crates/eileen-sim/regressions/found.toml";

    const GOOD_REGRESSION: &str = "# A minimised failure.\nprofile = \"default\"\n\
         seed = \"18446744073709551615\"\nfound_at_commit = \"cca93ca\"\ninputs = [\n    \
         '{\"seq\":1,\"input\":{}}',\n]\n\
         faults = [{ seq = 1, site = \"bus.drop\", fault = \"dropped\" }]\n\
         invariant = \"heard_prefix_matches_playback\"\n";

    const STUB: &str = "fuzz/fuzz_targets/demo_stub.rs";

    const ENTRIES: &str = "crates/demo/src/fuzz_entry.rs";

    const REPLAY: &str = "crates/demo/tests/it/fuzz_corpus.rs";

    #[test]
    fn each_target_has_the_crate_of_its_entry_and_whether_it_reads() {
        let mut tree = MemTree::clean();
        tree.set("fuzz/fuzz_targets/lost.rs", "fn main() {}\n");
        let entries = super::entries(&tree).unwrap();
        let entry = |reads| Some(super::Entry { folder: "crates/demo".to_owned(), reads });
        assert_eq!(entries.get("demo_real"), Some(&entry(true)));
        assert_eq!(entries.get("demo_stub"), Some(&entry(false)), "a stub reads nothing");
        assert_eq!(entries.get("lost"), Some(&None), "a target that calls no entry");
        assert_eq!(entries.len(), 3);
    }

    fn findings(tree: &MemTree) -> Vec<Finding> {
        run(tree).unwrap().into_iter().filter(|f| f.check == Check::Fuzz).collect()
    }

    fn places(tree: &MemTree) -> Vec<String> {
        findings(tree).into_iter().map(|f| f.path).collect()
    }

    fn cap(bytes: u64) -> usize {
        usize::try_from(bytes).unwrap()
    }

    #[test]
    fn the_fixture_targets_pass() {
        assert_eq!(findings(&MemTree::clean()), Vec::new(), "a real target and a stub");
        let mut tree = MemTree::clean();
        tree.set(REGRESSION, GOOD_REGRESSION);
        assert_eq!(findings(&tree), Vec::new(), "a regression in the written form");
    }

    #[test]
    fn a_target_and_its_bin_go_together() {
        let mut tree = MemTree::clean();
        tree.remove(STUB);
        assert_eq!(places(&tree), ["fuzz/Cargo.toml"], "a bin with no file");
        let mut tree = MemTree::clean();
        tree.set("fuzz/fuzz_targets/extra.rs", "fn main() { demo::fuzz_entry::extra(&[]); }\n");
        let found = findings(&tree);
        let problems: Vec<&str> = found.iter().map(|f| f.problem.as_str()).collect();
        assert_eq!(found.len(), 2, "{problems:?}");
        assert!(problems.iter().any(|p| p.contains("no `[[bin]]`")), "{problems:?}");
        assert!(problems.iter().any(|p| p.contains("defines no `fn extra`")), "{problems:?}");
        let mut tree = MemTree::clean();
        let moved = GOOD_FUZZ_CARGO.replace("fuzz_targets/demo_stub.rs", "fuzz_targets/other.rs");
        tree.set("fuzz/Cargo.toml", &moved);
        assert_eq!(places(&tree), ["fuzz/Cargo.toml"], "a bin's path is its name's");
    }

    #[test]
    fn a_target_calls_its_own_entry_in_code_in_a_crate_that_defines_it() {
        let mut tree = MemTree::clean();
        tree.set(STUB, "fn main() { demo::fuzz_entry::demo_real(&[]); }\n");
        assert_eq!(places(&tree), [STUB], "another target's entry");
        tree.set(STUB, "//! Calls `demo::fuzz_entry::demo_stub`.\nfn main() { demo::x(); }\n");
        assert_eq!(places(&tree), [STUB], "a comment is not a call");
        tree.set(STUB, "fn main() { gone::fuzz_entry::demo_stub(&[]); }\n");
        assert_eq!(places(&tree), [STUB], "not a dependency of the fuzz workspace");
        let mut tree = MemTree::clean();
        tree.set(
            ENTRIES,
            "pub fn demo_real(data: &[u8]) {}\n// pub fn demo_stub(_data: &[u8]) {}\n",
        );
        assert_eq!(places(&tree), [STUB], "an entry only in a comment");
        let mut tree = MemTree::clean();
        tree.remove(ENTRIES);
        let inline = format!(
            "{GOOD_CRATE_DOC}\npub mod fuzz_entry {{\n    \
             pub fn demo_real<'a>(mut data: &'a [u8]) {{}}\n    \
             pub fn demo_stub (_data: &[u8]) {{}}\n}}\n"
        );
        tree.set("crates/demo/src/lib.rs", &inline);
        assert_eq!(findings(&tree), Vec::new(), "an inline module, generics, `mut`, a space");
    }

    #[test]
    fn a_dependency_names_the_crate_folder() {
        let mut tree = MemTree::clean();
        let manifest = format!("{GOOD_FUZZ_CARGO}demo-kit = {{ path = \"../crates/kit\" }}\n");
        tree.set("fuzz/Cargo.toml", &manifest);
        tree.set(STUB, "fn main() { demo_kit::fuzz_entry::demo_stub(&[]); }\n");
        tree.set("crates/kit/Cargo.toml", "[package]\nname = \"demo-kit\"\n");
        tree.set("crates/kit/src/lib.rs", GOOD_CRATE_DOC);
        tree.set("crates/kit/src/fuzz_entry/mod.rs", "pub fn demo_stub(_data: &[u8]) {}\n");
        assert_eq!(findings(&tree), Vec::new(), "a hyphenated name in another folder, mod.rs");
    }

    #[test]
    fn a_real_entry_needs_a_seed_corpus_and_a_declared_replay_test() {
        let mut tree = MemTree::clean();
        tree.remove("fuzz/corpus/demo_real/seed");
        tree.set("fuzz/corpus/demo_real/README.md", "Seeds.\n");
        tree.set("fuzz/corpus/demo_real/.gitkeep", "");
        assert_eq!(places(&tree), ["fuzz/corpus/demo_real"], "no seed, only notes");
        let mut tree = MemTree::clean();
        tree.set(REPLAY, "// demo::fuzz_entry::demo_real(b\"x\")\n#[test]\nfn none() {}\n");
        assert_eq!(places(&tree), [REPLAY], "a replay only in a comment");
        let mut tree = MemTree::clean();
        tree.set("crates/demo/tests/it/main.rs", "//! Tests.\n\n// mod fuzz_corpus;\n");
        assert_eq!(places(&tree), ["crates/demo/tests/it/main.rs"], "a replay that never builds");
        let mut tree = MemTree::clean();
        let quoted = "/// Was `fn demo_real(_data: &[u8])`.\npub fn demo_real(data: &[u8]) {}\n\
             pub fn demo_stub(_data: &[u8]) {}\n";
        tree.set(ENTRIES, quoted);
        tree.remove("fuzz/corpus/demo_real/seed");
        assert_eq!(places(&tree), ["fuzz/corpus/demo_real"], "a quoted stub stays a real entry");
        let mut tree = MemTree::clean();
        tree.set(ENTRIES, "pub fn demo_real(data: &[u8]) {}\npub fn demo_stub(data: &[u8]) {}\n");
        assert_eq!(places(&tree), [REPLAY, "fuzz/corpus/demo_stub"], "a stub filled in");
    }

    #[test]
    fn every_corpus_stays_under_the_caps() {
        let mut tree = MemTree::clean();
        tree.set("fuzz/corpus/demo_real/big", &"x".repeat(cap(MAX_SEED) + 1));
        assert_eq!(places(&tree), ["fuzz/corpus/demo_real/big"], "a seed over the cap");
        let mut tree = MemTree::clean();
        for n in 0..=MAX_CORPUS / MAX_SEED {
            tree.set(&format!("fuzz/corpus/demo_stub/s{n}"), &"y".repeat(cap(MAX_SEED)));
        }
        let found = findings(&tree);
        assert_eq!(
            found.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(),
            ["fuzz/corpus/demo_stub"]
        );
        assert!(found.iter().all(|f| f.problem.contains("cap")), "a stub's corpus too: {found:?}");
    }

    #[test]
    fn a_corpus_or_regression_folder_belongs_to_a_target() {
        let mut tree = MemTree::clean();
        tree.set("fuzz/corpus/gone/seed", "x");
        tree.set("fuzz/regressions/gone/crash", "y");
        tree.set("fuzz/corpus/README.md", "Seeds.\n");
        assert_eq!(places(&tree), ["fuzz/corpus/gone", "fuzz/regressions/gone"]);
    }

    #[test]
    fn a_simulator_regression_is_in_the_written_form() {
        let good = GOOD_REGRESSION;
        let fault = "{ seq = 1, site = \"bus.drop\", fault = \"dropped\" }";
        let input = "{\"seq\":1,\"input\":{}}";
        let cases = [
            ("not TOML", "profile = \n".to_owned()),
            ("invariant", good.replace("invariant = \"heard_prefix_matches_playback\"\n", "")),
            ("profile", good.replace("profile = \"default\"", "profile = \"\"")),
            ("seed", good.replace("18446744073709551615", "18446744073709551616")),
            ("seed", good.replace("\"18446744073709551615\"", "7")),
            ("found_at_commit", good.replace("cca93ca", "main")),
            ("found_at_commit", good.replace("cca93ca", &"a".repeat(65))),
            ("input 1", good.replace(input, "{seq")),
            ("input 1", good.replace(input, "[1]")),
            ("`inputs`", good.replace(&format!("inputs = [\n    '{input}',\n]"), "inputs = 3")),
            ("`faults`", good.replace(&format!("faults = [{fault}]\n"), "")),
            ("fault 1", good.replace("site = \"bus.drop\", ", "")),
            ("fault 1", good.replace("seq = 1,", "seq = -1,")),
            ("fault 1", good.replace("fault = \"dropped\"", "fault = \"dropped\", why = \"x\"")),
            ("`extra`", format!("{good}extra = 1\n")),
        ];
        for (what, text) in cases {
            let mut tree = MemTree::clean();
            tree.set(REGRESSION, &text);
            let found = findings(&tree);
            assert_eq!(found.len(), 1, "{what}: {found:?}");
            assert!(
                found.iter().all(|f| f.path == REGRESSION && f.problem.contains(what)),
                "{found:?}"
            );
        }
        let mut tree = MemTree::clean();
        tree.set(REGRESSION, &good.replace("seed = \"18446744073709551615\"\n", ""));
        tree.set("crates/eileen-sim/regressions/README.md", "Failures.\n");
        assert_eq!(findings(&tree), Vec::new(), "the seed is optional, and only TOML is read");
    }
}
