//! Replay the `registry_reply` and `media_link` seeds and any minimised crashes on every OS
//! (BUILD.md section 4.7), and read the recorded replies the way `routes_lookup` will (WP6
//! acceptance 8).

use std::path::{Path, PathBuf};

use eileen_apps::fuzz_entry;
use eileen_apps::routes::{AppVendors, Namespace, parse_reply};
use eileen_contracts::learn::PublisherKind;

const MAX_SEED_BYTES: u64 = 4096;

fn fuzz_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fuzz")
}

fn files(folder: &Path) -> Vec<PathBuf> {
    if !folder.try_exists().unwrap() {
        return Vec::new();
    }
    let mut paths: Vec<_> = std::fs::read_dir(folder).unwrap().map(|e| e.unwrap().path()).collect();
    paths.sort();
    paths
}

fn seed(name: &str) -> Vec<u8> {
    std::fs::read(fuzz_dir().join("corpus/registry_reply").join(name)).unwrap()
}

/// Runs `entry` on every seed and every minimised crash of `target`.
fn replay(target: &str, entry: fn(&[u8]) -> Result<(), &'static str>) {
    let corpus = files(&fuzz_dir().join("corpus").join(target));
    assert!(!corpus.is_empty(), "fuzz/corpus/{target}/ has no seeds");
    for seed in &corpus {
        let size = std::fs::metadata(seed).unwrap().len();
        assert!(size <= MAX_SEED_BYTES, "{} is {size} bytes, over the cap", seed.display());
    }
    let regressions = files(&fuzz_dir().join("regressions").join(target));
    for input in corpus.iter().chain(&regressions) {
        if let Err(broken) = entry(&std::fs::read(input).unwrap()) {
            panic!("{}: {broken}", input.display());
        }
    }
}

#[test]
fn registry_reply_corpus_replays() {
    replay("registry_reply", fuzz_entry::registry_reply);
}

#[test]
fn media_link_corpus_replays() {
    replay("media_link", fuzz_entry::media_link);
}

#[test]
fn a_recorded_reply_names_each_publisher_by_its_namespace() {
    let vendors = AppVendors::builtin().unwrap();
    let lookup = parse_reply(&seed("maker-and-squatter.json"), "resolve", &vendors).unwrap();
    let shown: Vec<_> = lookup
        .output
        .servers
        .iter()
        .map(|server| {
            let publisher = Namespace::parse(&server.namespace).unwrap().publisher();
            (server.registry_id.as_str(), publisher.display, publisher.kind, server.from_app_vendor)
        })
        .collect();
    assert_eq!(
        shown,
        [
            (
                "io.github.someone/resolve-mcp@1.2.0",
                "GitHub user someone".to_owned(),
                PublisherKind::GitHub,
                false
            ),
            (
                "com.blackmagicdesign/resolve-mcp@21.1.0",
                "blackmagicdesign.com".to_owned(),
                PublisherKind::Domain,
                true
            ),
        ]
    );
    assert_eq!(vendors.vendor("resolve").unwrap().name(), "Blackmagic Design");
    let maker = &lookup.output.servers[1];
    assert_eq!(maker.status.get(), "active");
    assert_eq!(maker.source_url.get(), "", "no repository in the entry");
    let package = &maker.packages[0];
    assert_eq!(
        (package.registry_type.get().as_str(), package.version.get().as_str()),
        ("mcpb", "21.1.0")
    );
}

#[test]
fn a_github_namespace_claiming_the_maker_stays_a_github_user() {
    let vendors = AppVendors::builtin().unwrap();
    let lookup = parse_reply(&seed("bookkeeping-claims.json"), "resolve", &vendors).unwrap();
    let [server] = lookup.output.servers.as_slice() else { panic!("one entry") };
    assert_eq!(server.namespace, "io.github.blackmagicdesign");
    assert!(!server.from_app_vendor, "neither its name, text nor _meta makes it the maker");
    let publisher = Namespace::parse(&server.namespace).unwrap().publisher();
    assert_eq!(publisher.display, "GitHub user blackmagicdesign");
}

#[test]
fn malformed_and_remote_only_seeds_read_as_expected() {
    let vendors = AppVendors::builtin().unwrap();
    let lookup = parse_reply(&seed("malformed-entries.json"), "resolve", &vendors).unwrap();
    let ids: Vec<_> = lookup.output.servers.iter().map(|s| s.registry_id.as_str()).collect();
    assert_eq!((ids.as_slice(), lookup.dropped), (["com.example/ok@1.0.0"].as_slice(), 7));
    let remote = parse_reply(&seed("remote-only.json"), "resolve", &vendors).unwrap();
    assert!(remote.output.servers[0].packages.is_empty(), "nothing to install");
    let older = parse_reply(&seed("older-schema.json"), "resolve", &vendors).unwrap();
    assert_eq!(older.output.servers[0].status.get(), "deprecated");
    assert!(parse_reply(&seed("not-json"), "resolve", &vendors).is_err());
}
