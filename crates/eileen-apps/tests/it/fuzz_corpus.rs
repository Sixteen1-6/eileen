//! Replay the `registry_reply` and `media_link` seeds and any minimised crashes on every OS
//! (BUILD.md section 4.7), and read the recorded replies the way `routes_lookup` will (WP6
//! acceptance 8).

use std::path::{Path, PathBuf};

use eileen_apps::fuzz_entry;
use eileen_apps::routes::{AppVendors, Lookup, Namespace, Search};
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

/// What a lookup of Resolve gives when this seed is its one page.
fn look_up(name: &str) -> Lookup {
    let vendors = AppVendors::builtin().unwrap();
    let mut search = Search::new("resolve", &vendors).unwrap();
    search.read_page(&seed(name)).unwrap();
    search.finish().unwrap()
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
    let lookup = look_up("maker-and-squatter.json");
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
                "com.blackmagicdesign/resolve-mcp@21.1.0",
                "blackmagicdesign.com".to_owned(),
                PublisherKind::Domain,
                true
            ),
            (
                "io.github.someone/resolve-mcp@1.2.0",
                "GitHub user someone".to_owned(),
                PublisherKind::GitHub,
                false
            ),
        ],
        "the maker's comes first"
    );
    let vendors = AppVendors::builtin().unwrap();
    assert_eq!(vendors.vendor("resolve").unwrap().name(), "Blackmagic Design");
    let maker = &lookup.output.servers[0];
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
    let lookup = look_up("bookkeeping-claims.json");
    let [server] = lookup.output.servers.as_slice() else { panic!("one entry") };
    assert_eq!(server.namespace, "io.github.blackmagicdesign");
    assert!(!server.from_app_vendor, "neither its name, text nor _meta makes it the maker");
    let publisher = Namespace::parse(&server.namespace).unwrap().publisher();
    assert_eq!(publisher.display, "GitHub user blackmagicdesign");
}

#[test]
fn a_page_of_mostly_resolvers_gives_the_servers_for_resolve() {
    let lookup = look_up("mostly-resolvers.json");
    let ids: Vec<_> = lookup.output.servers.iter().map(|s| s.registry_id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "io.github.someone/colour-bridge@0.4.0",
            "io.github.someone/davinci-editor@1.0.0+7",
            "com.example/entity-resolve@2.0.1",
        ]
    );
    assert_eq!((lookup.dropped, lookup.whole), (2, false), "it names a next page");
}

#[test]
fn malformed_and_remote_only_seeds_read_as_expected() {
    let lookup = look_up("malformed-entries.json");
    let ids: Vec<_> = lookup.output.servers.iter().map(|s| s.registry_id.as_str()).collect();
    assert_eq!((ids.as_slice(), lookup.dropped), (["com.example/resolve-ok@1.0.0"].as_slice(), 7));
    let remote = look_up("remote-only.json");
    assert!(remote.output.servers[0].packages.is_empty(), "nothing to install");
    let older = look_up("older-schema.json");
    assert_eq!(older.output.servers[0].status.get(), "deprecated");
}
