//! Replay the `registry_reply`, `media_link`, `npm_lock`, `pypi_install`, `tool_list`,
//! `resolve_reply` and `resolve_settings` seeds and any minimised crashes on every OS (BUILD.md
//! section 4.7), and read the recorded replies, lockfiles and settings the way `routes_lookup`, the
//! installer (WP6 acceptance 8) and the Resolve gate will.

use std::path::{Path, PathBuf};

use eileen_apps::fuzz_entry;
use eileen_apps::install::failure::InstallFailure;
use eileen_apps::install::lock::{LockRefusal, NpmInstall, check_lock};
use eileen_apps::install::platform::Platform;
use eileen_apps::install::uv::check_list;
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
fn pypi_install_corpus_replays() {
    replay("pypi_install", fuzz_entry::pypi_install);
}

#[test]
fn tool_list_corpus_replays() {
    replay("tool_list", fuzz_entry::tool_list);
}

#[test]
fn resolve_reply_corpus_replays() {
    replay("resolve_reply", fuzz_entry::resolve_reply);
}

#[test]
fn resolve_settings_corpus_replays() {
    replay("resolve_settings", fuzz_entry::resolve_settings);
}

/// The first line of each has what was approved.
#[test]
fn a_recorded_list_of_uvs_has_the_server_and_only_packages_with_checksums() {
    let packages = |name: &str| {
        let seed = String::from_utf8(seed("pypi_install", name)).unwrap();
        let (approved, list) = seed.split_once('\n').unwrap();
        let (identifier, version) = approved.split_once("==").unwrap();
        check_list(list.as_bytes(), identifier, version).map(|install| install.packages)
    };
    for (name, count) in
        [("list.txt", 3), ("list-one-package.txt", 1), ("list-odd-versions.txt", 2)]
    {
        assert_eq!(packages(name), Ok(count), "{name}");
    }
    for name in [
        "list-another-version.txt",
        "list-another-index.txt",
        "list-from-an-address.txt",
        "list-without-checksums.txt",
        "list-with-origins.txt",
    ] {
        assert_eq!(packages(name), Err(InstallFailure::NoList), "{name}");
    }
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

/// What the installer makes of this seed, a lockfile for `package`, on a Mac.
fn install(name: &str, package: &str, version: &str) -> Result<NpmInstall, LockRefusal> {
    install_on("darwin arm64", name, package, version)
}

/// The same on a computer whose Node.js answers this.
fn install_on(
    answer: &str,
    name: &str,
    package: &str,
    version: &str,
) -> Result<NpmInstall, LockRefusal> {
    let platform = Platform::read(answer).unwrap();
    check_lock(&seed("npm_lock", name), package, version, "/eileen/mcp/files", &platform)
}

#[test]
fn recorded_lockfiles_name_the_script_that_starts_the_server() {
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
        (
            install("alias-for-all.json", "@example/files-mcp", "1.0.0"),
            "@example/files-mcp/dist/index.js",
        ),
    ];
    for (install, script) in cases {
        let install = install.unwrap();
        // Each server's own `package.json` names the script as npm's lockfile does, which stands
        // in for it here.
        let lock: serde_json::Value = serde_json::from_str(&install.lockfile).unwrap();
        let own = install.own.strip_prefix("/eileen/mcp/files").unwrap().to_str().unwrap();
        let manifest = lock["packages"][own.replace('\\', "/")].to_string();
        let script = Path::new("/eileen/mcp/files/node_modules").join(script);
        assert_eq!(install.script(manifest.as_bytes()), Some(script));
        assert_eq!(install.skipped, Vec::new());
    }
    let scripted = install("install-script.json", "esbuild", "0.24.0").unwrap();
    assert_eq!(scripted.skipped[0].name, "esbuild", "its script will not run");
}

/// npm lists the program of `sharp` for every platform, and all as optional. The one for browsers,
/// `@img/sharp-wasm32`, says of none that it is not for it, but only the one for FreeBSD needs it.
#[test]
fn a_server_gets_its_program_for_this_computer_and_no_other() {
    let cases = [
        ("darwin arm64", vec!["@img/sharp-darwin-arm64"]),
        ("win32 x64", vec!["@img/sharp-win32-x64"]),
        ("linux x64 glibc", vec!["@img/sharp-linux-x64"]),
        ("linux x64 musl", vec!["@img/sharp-linuxmusl-x64"]),
        ("freebsd x64", vec!["@img/sharp-freebsd-wasm32", "@img/sharp-wasm32"]),
        // None is listed for it, and as all are optional that shows only when the server starts.
        ("win32 arm64", vec![]),
    ];
    for (answer, programs) in cases {
        let install = install_on(answer, "sharp-platforms.json", "sharp", "0.35.6").unwrap();
        let written: serde_json::Value = serde_json::from_str(&install.lockfile).unwrap();
        let packages = written["packages"].as_object().unwrap().keys();
        let names: Vec<_> = packages.filter_map(|key| key.strip_prefix("node_modules/")).collect();
        let expected: Vec<_> = programs.into_iter().chain(["sharp"]).collect();
        assert_eq!((answer, names), (answer, expected));
    }
}

/// npm 10 writes no word of a program that it did not find, whether that is for this computer or
/// for others.
#[test]
fn a_server_is_refused_only_for_a_lost_program_that_is_for_this_computer() {
    let install = |answer| install_on(answer, "lost-npm-10.json", "@example/files-mcp", "1.0.0");
    assert_eq!(install("darwin arm64").unwrap().packages, 2);
    for answer in ["linux x64 glibc", "linux x64 musl", "win32 x64"] {
        assert_eq!(install(answer), Err(LockRefusal::LeftOut), "{answer}");
    }
    assert_eq!(install("linux arm64 glibc").unwrap().packages, 1, "it has none for this one");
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
        "Part of that server (1 of its packages) does not come from npmjs.org as it should, so \
         Eileen will not install it."
    );
    assert_eq!(refusal("bin-escapes.json"), LockRefusal::NoEntryPoint);
    assert_eq!(refusal("lockfile-v1.json"), LockRefusal::OldNpm);
    // Two versions of npm that did not find the package that an optional one needs, and one that
    // found another version of it.
    assert_eq!(refusal("lost-npm-11.6.json"), LockRefusal::LeftOut);
    assert_eq!(refusal("lost-npm-12.json"), LockRefusal::LeftOut);
    assert_eq!(refusal("another-version.json"), LockRefusal::LeftOut);
    assert_eq!(refusal("extraneous.json"), LockRefusal::Unreadable);
    assert_eq!(refusal("not-json"), LockRefusal::Unreadable);
}
