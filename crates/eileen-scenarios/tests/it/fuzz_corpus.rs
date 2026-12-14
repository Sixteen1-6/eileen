//! Replay the `scenario_file` seeds, minimised crashes and repository scenarios on every OS
//! (BUILD.md section 4.7). Only open files in the tree, never a path from a scenario.

use std::collections::BTreeSet;
use std::fs;
use std::io::{ErrorKind, Read as _};
use std::path::{Component, Path, PathBuf};

use eileen_contracts::scenario::Scenario;
use eileen_scenarios::fuzz_entry;
use eileen_trace::privacy::MAX_TEXT_BYTES;

const MAX_SEED_BYTES: usize = 4096;

/// Areas such as `apps/resolve` can span more than one folder.
fn files(root: &Path, relative: &str) -> BTreeSet<PathBuf> {
    let mut paths = BTreeSet::new();
    // Check each component before descending. The optional regressions folder or
    // one of its parents could itself be a link.
    let mut folder = root.to_owned();
    for part in relative.split('/') {
        folder.push(part);
        match folder.symlink_metadata() {
            Ok(meta) if meta.is_symlink() => return paths,
            Err(error) if error.kind() == ErrorKind::NotFound => return paths,
            result => assert!(result.unwrap().is_dir(), "expected a directory at {folder:?}"),
        }
    }
    let folder = folder.canonicalize().unwrap();
    assert!(folder.starts_with(root), "{folder:?} is outside the repository");
    let mut folders = vec![folder];
    while let Some(dir) = folders.pop() {
        for entry in fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            // DirEntry::metadata reports the link itself.
            let meta = entry.metadata().unwrap();
            if meta.is_symlink() {
                continue;
            }
            if meta.is_dir() {
                folders.push(entry.path());
            } else if meta.is_file() {
                paths.insert(entry.path());
            }
        }
    }
    paths
}

fn read(path: &Path, limit: usize) -> Vec<u8> {
    let mut data = Vec::new();
    let file = fs::File::open(path).unwrap();
    file.take(u64::try_from(limit + 1).unwrap()).read_to_end(&mut data).unwrap();
    assert!(data.len() <= limit, "{} exceeds {limit} bytes", path.display());
    data
}

fn replay(path: &Path, data: &[u8]) {
    assert_eq!(fuzz_entry::scenario_file(data), Ok(()), "{}", path.display());
}

fn replay_scenarios(root: &Path, mut submit: impl FnMut(&Path, &[u8])) {
    let paths = files(root, "scenarios");
    let mut inputs = BTreeSet::new();
    for path in &paths {
        if path.ends_with("inputs.jsonl") {
            inputs.insert(path);
        }
        if !path.ends_with("scenario.toml") {
            continue;
        }
        let data = read(path, MAX_TEXT_BYTES);
        submit(path, &data);
        let Some(sim) = toml::from_slice::<Scenario>(&data).ok().and_then(|s| s.sim) else {
            continue;
        };
        // Match the privacy check's separators and leading ./, then use the
        // declaration only as a lookup key into the files we already found.
        let name = sim.inputs.replace('\\', "/");
        let relative = Path::new(name.strip_prefix("./").unwrap_or(&name));
        if relative.components().all(|part| matches!(part, Component::Normal(_)))
            && let Some(found) = paths.get(&path.parent().unwrap().join(relative))
        {
            inputs.insert(found);
        }
    }
    for path in inputs {
        submit(path, &read(path, MAX_TEXT_BYTES));
    }
}

#[test]
fn scenario_file_corpus_replays() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap();
    let corpus = files(&root, "fuzz/corpus/scenario_file");
    assert!(!corpus.is_empty(), "fuzz/corpus/scenario_file/ has no seeds");
    for seed in corpus {
        replay(&seed, &read(&seed, MAX_SEED_BYTES));
    }
    for path in files(&root, "fuzz/regressions/scenario_file") {
        replay(&path, &read(&path, MAX_TEXT_BYTES + 1));
    }
    replay_scenarios(&root, replay);
}

struct Fixture(PathBuf);

impl Fixture {
    fn new(name: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("scenario-{name}-{}", std::process::id()));
        // Require a fresh directory so cleanup only removes files this test created.
        fs::DirBuilder::new().create(&dir).unwrap();
        Self(dir.canonicalize().unwrap())
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ignored = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn custom_inputs_replay_only_in_the_declaring_scenario() {
    let root = Fixture::new("inputs");
    let area = root.0.join("scenarios/apps/resolve");
    let example = include_str!("../../../../fuzz/corpus/scenario_file/resolve-goto-timecode.toml");
    let turns = include_bytes!("../../../../fuzz/corpus/scenario_file/inputs.jsonl");
    for (id, inputs) in [
        ("custom", "replay/turns.jsonl"),
        ("normalised", r"./replay\\turns.jsonl"),
        ("default", "replay/inputs.jsonl"),
        ("sibling", "../default/replay/turns.jsonl"),
    ] {
        let dir = area.join(id);
        fs::create_dir_all(dir.join("replay")).unwrap();
        fs::write(dir.join("scenario.toml"), example.replace("replay/inputs.jsonl", inputs))
            .unwrap();
        fs::write(dir.join("replay/turns.jsonl"), turns).unwrap();
    }
    fs::write(area.join("default/replay/inputs.jsonl"), turns).unwrap();
    let mut inputs = Vec::new();
    replay_scenarios(&root.0, |path, data| {
        replay(path, data);
        if !path.ends_with("scenario.toml") {
            assert_eq!(data, turns, "the selected file reached the fuzz entry");
            inputs.push(path.strip_prefix(&area).unwrap().to_owned());
        }
    });
    inputs.sort();
    assert_eq!(
        inputs,
        [
            Path::new("custom/replay/turns.jsonl"),
            Path::new("default/replay/inputs.jsonl"),
            Path::new("normalised/replay/turns.jsonl"),
        ],
        "only the two declared files and one default replay"
    );
}

#[cfg(unix)]
#[test]
fn symlinked_roots_and_ancestors_are_not_walked() {
    use std::os::unix::fs::symlink;

    let fixture = Fixture::new("links");
    let root = fixture.0.join("repo");
    let outside = fixture.0.join("elsewhere");
    fs::create_dir_all(root.join("fuzz/regressions")).unwrap();
    fs::create_dir_all(outside.join("scenario_file")).unwrap();
    fs::write(outside.join("scenario_file/seed"), b"outside").unwrap();
    symlink(&outside, root.join("fuzz/regressions/scenario_file")).unwrap();
    symlink(&outside, root.join("fuzz/corpus")).unwrap();
    fs::create_dir_all(root.join("scenarios")).unwrap();
    symlink(&outside, root.join("scenarios/linked")).unwrap();
    symlink(outside.join("scenario_file/seed"), root.join("scenarios/inputs.jsonl")).unwrap();
    assert!(files(&root, "fuzz/regressions/scenario_file").is_empty(), "link at the root");
    assert!(files(&root, "fuzz/corpus/scenario_file").is_empty(), "link in a parent");
    assert!(files(&root, "scenarios").is_empty(), "links below the root");
}
