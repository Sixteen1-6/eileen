//! Replay the `registry_reply`, `media_link`, `npm_lock`, `resolve_reply` and `resolve_settings`
//! seeds and any minimised crashes on every OS (BUILD.md section 4.7), and read the recorded
//! replies, lockfiles and settings the way `routes_lookup`, the installer (WP6 acceptance 8) and
//! the Resolve gate will.

use std::path::{Path, PathBuf};

use eileen_apps::fuzz_entry;
use eileen_apps::install::lock::{LockRefusal, NpmInstall, check_lock};
use eileen_apps::resolve::settings::{Scripting, scripting};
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

fn seed(target: &str, name: &str) -> Vec<u8> {
    std::fs::read(fuzz_dir().join("corpus").join(target).join(name)).unwrap()
}

/// What a lookup of Resolve gives when this seed is its one page.
fn look_up(name: &str) -> Lookup {
    let vendors = AppVendors::builtin().unwrap();
    let mut search = Search::new("resolve", &vendors).unwrap();
    search.read_page(&seed("registry_reply", name)).unwrap();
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
fn npm_lock_corpus_replays() {
    replay("npm_lock", fuzz_entry::npm_lock);
}

#[test]
fn resolve_reply_corpus_replays() {
    replay("resolve_reply", fuzz_entry::resolve_reply);
}

#[test]
fn resolve_settings_corpus_replays() {
    replay("resolve_settings", fuzz_entry::resolve_settings);
}

#[test]
fn the_settings_files_say_whether_scripting_is_local() {
    let says = |name: &str| scripting(&seed("resolve_settings", name));
    for local in ["local", "no-spaces-and-crlf", "invalid-utf8"] {
        assert_eq!(says(local), Scripting::Local, "{local}");
    }
    for other in ["set-twice", "other-value", "key-without-value"] {
        assert_eq!(says(other), Scripting::NotLocal, "{other}");
    }
    assert_eq!(says("longer-key"), says("fresh"), "another key");
    assert_eq!(says("not-settings"), Scripting::Unknown);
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

/// What the installer makes of this seed, a lockfile for `package`.
fn install(name: &str, package: &str, version: &str) -> Result<NpmInstall, LockRefusal> {
    check_lock(&seed("npm_lock", name), package, version, "/eileen/mcp/files")
}

#[test]
fn recorded_lockfiles_start_with_node_from_their_folder() {
    let cases = [
        (
            install(
                "server-filesystem.json",
                "@modelcontextprotocol/server-filesystem",
                "2025.8.21",
            ),
            "@modelcontextprotocol/server-filesystem/dist/index.js",
        ),
        (
            install("bundled.json", "@mindstone/mcp-server-slack", "0.3.16"),
            "@mindstone/mcp-server-slack/dist/index.js",
        ),
        (install("alias.json", "@apigit/cli", "0.9.4"), "@apigit/cli/dist/bin.js"),
    ];
    for (install, script) in cases {
        let install = install.unwrap();
        assert_eq!(install.command, "node");
        let script = Path::new("/eileen/mcp/files/node_modules").join(script);
        assert_eq!(install.args.iter().map(Path::new).collect::<Vec<_>>(), [script]);
        assert_eq!(install.skipped, Vec::new());
    }
    let scripted = install("install-script.json", "esbuild", "0.24.0").unwrap();
    assert_eq!(scripted.skipped[0].name, "esbuild", "its script will not run");
}

/// npm takes this file for one with merge conflicts, drops some of its lines, and then reads
/// another address for `ws`.
#[test]
fn a_lockfile_npm_reads_in_another_way_never_reaches_npm() {
    let install = install("conflict-markers.json", "@example/files-mcp", "1.0.0").unwrap();
    assert!(!install.lockfile.contains("example.com"), "{}", install.lockfile);
    assert!(!install.lockfile.contains("<<<<<<<"), "{}", install.lockfile);
}

#[test]
fn lockfiles_that_break_the_rules_are_refused_with_a_sentence() {
    let refusal = |name: &str| install(name, "@example/files-mcp", "1.0.0").unwrap_err();
    assert_eq!(refusal("git-dependency.json"), LockRefusal::NotFromRegistry(1));
    assert_eq!(refusal("shrinkwrap-lies.json"), LockRefusal::NotFromRegistry(1));
    assert_eq!(
        refusal("linked-folder.json").to_string(),
        "Part of that server (2 of its packages) does not come from npmjs.org as it should, so \
         Eileen will not install it."
    );
    assert_eq!(refusal("bin-escapes.json"), LockRefusal::NoEntryPoint);
    assert_eq!(refusal("lockfile-v1.json"), LockRefusal::Unreadable);
    assert_eq!(refusal("not-json"), LockRefusal::Unreadable);
}
