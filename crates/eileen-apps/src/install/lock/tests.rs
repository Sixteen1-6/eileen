use std::path::Path;

use proptest::prelude::*;
use serde_json::{Map, Value, json};

use super::super::needed::MAX_DEPTH;
use super::super::platform::Platform;
use super::super::{NPM_REGISTRY, npm_args};
use super::{
    LockRefusal, MAX_LOCK_BYTES, MAX_LOCK_PACKAGES, NpmInstall, RECORD, SkippedScripts, check_lock,
    ci_args,
};

const ID: &str = "@someone/resolve-mcp";
const VERSION: &str = "1.2.0";
const FOLDER: &str = "C:/Users/me/AppData/Local/eileen/mcp/resolve";
const SHA512: &str = "sha512-FuLPevChGDshgSicjisSooU0cemp/sGXR841D5LHMB7mTVOmsEHcAxaH3irL53+8YDIeVNQEySh4DaYU/iuPqQ==";

/// What npm writes for a package of npmjs.org, with the fields of `extra` changed or added.
fn package(name: &str, version: &str, extra: &Value) -> Value {
    let file = name.rsplit('/').next().unwrap_or(name);
    let mut entry = json!({
        "version": version,
        "resolved": format!("https://registry.npmjs.org/{name}/-/{file}-{version}.tgz"),
        "integrity": SHA512,
    });
    for (field, value) in extra.as_object().unwrap() {
        entry[field] = value.clone();
    }
    entry
}

/// The lockfile the plan's command writes for `ID`, which needs zod, with `extra` packages, each
/// asked for by the one whose folder it sits in.
fn lockfile(extra: &[(&str, Value)]) -> Value {
    let own = json!({
        "bin": { "resolve-mcp": "dist/index.js" }, "dependencies": { "zod": "^3.25.0" },
    });
    let own_key = format!("node_modules/{ID}");
    let mut packages = Map::new();
    packages.insert(String::new(), json!({ "dependencies": { ID: VERSION } }));
    packages.insert(own_key.clone(), package(ID, VERSION, &own));
    packages.insert("node_modules/zod".to_owned(), package("zod", "3.25.0", &json!({})));
    packages.extend(extra.iter().map(|(key, entry)| ((*key).to_owned(), entry.clone())));
    for (key, entry) in extra {
        let asked = if entry["optional"] == true { "optionalDependencies" } else { "dependencies" };
        let (outer, name) = key.rsplit_once("/node_modules/").unwrap_or_else(|| {
            (own_key.as_str(), key.strip_prefix("node_modules/").unwrap_or(key))
        });
        let alias = entry["name"].as_str().filter(|own| *own != name);
        let spec = alias.map_or_else(|| "*".to_owned(), |own| format!("npm:{own}@*"));
        packages[outer][asked][name] = json!(spec);
    }
    json!({ "name": "resolve", "lockfileVersion": 3, "requires": true, "packages": packages })
}

/// Checks a lockfile on a computer whose Node.js answered this.
fn check_on(answer: &str, lock: &[u8]) -> Result<NpmInstall, LockRefusal> {
    check_lock(lock, ID, VERSION, FOLDER, &Platform::read(answer).unwrap())
}

fn check(lock: &Value) -> Result<NpmInstall, LockRefusal> {
    check_on("win32 x64", &serde_json::to_vec(lock).unwrap())
}

/// The refusal of a tree with one more package.
fn refusal(key: &str, entry: Value) -> LockRefusal {
    check(&lockfile(&[(key, entry)])).unwrap_err()
}

const OUTSIDE: LockRefusal = LockRefusal::NotFromRegistry(1);

/// The packages of the lockfile Eileen writes for this tree.
fn written(lock: &Value) -> Value {
    let lock: Value = serde_json::from_str(&check(lock).unwrap().lockfile).unwrap();
    lock["packages"].clone()
}

#[test]
fn a_clean_tree_gives_the_digest_and_the_servers_folder() {
    let lock = lockfile(&[]);
    let install = check(&lock).unwrap();
    assert_eq!(install.packages, 2);
    assert_eq!(install.own, Path::new(FOLDER).join("node_modules/@someone/resolve-mcp"));
    let digest = blake3::hash(install.lockfile.as_bytes()).to_hex();
    assert_eq!(install.digest, format!("blake3:{digest}"));
    assert_eq!(install.skipped, Vec::new());
    let other = lockfile(&[("node_modules/ms", package("ms", "2.1.3", &json!({})))]);
    assert_ne!(check(&other).unwrap().digest, install.digest);
}

#[test]
fn npm_installs_from_a_lockfile_eileen_writes() {
    let install = check(&lockfile(&[
        ("node_modules/fsevents", package("fsevents", "2.3.3", &json!({ "optional": true }))),
        ("node_modules/zod/node_modules/ms", package("ms", "2.1.3", &json!({}))),
        ("node_modules/cjs", package("string-width", "4.2.3", &json!({ "name": "string-width" }))),
        (
            "node_modules/zod/node_modules/ms/node_modules/x",
            package("x", "1.0.0", &json!({ "optional": true })),
        ),
    ]))
    .unwrap();
    let asked = json!({ "dependencies": {
        ID: VERSION, "zod": "3.25.0", "cjs": "npm:string-width@4.2.3", "fsevents": "2.3.3",
    } });
    let read = |text: &str| serde_json::from_str::<Value>(text).unwrap();
    assert_eq!(read(&install.manifest), asked);
    let entry = |name: &str, version: &str, extra: Value| {
        let mut entry = package(name, version, &extra);
        entry["name"] = json!(name);
        entry
    };
    assert_eq!(
        read(&install.lockfile),
        json!({ "lockfileVersion": 3, "requires": true, "packages": {
            "": asked,
            (format!("node_modules/{ID}")): entry(ID, VERSION, json!({
                "bin": { "resolve-mcp": "dist/index.js" },
            })),
            "node_modules/cjs": entry("string-width", "4.2.3", json!({})),
            "node_modules/fsevents": entry("fsevents", "2.3.3", json!({})),
            "node_modules/zod": entry("zod", "3.25.0", json!({ "dependencies": { "ms": "2.1.3" } })),
            "node_modules/zod/node_modules/ms": entry("ms", "2.1.3", json!({
                "dependencies": { "x": "1.0.0" },
            })),
            "node_modules/zod/node_modules/ms/node_modules/x": entry("x", "1.0.0", json!({})),
        } })
    );
}

#[test]
fn nothing_else_a_publisher_writes_reaches_npm() {
    let clean = check(&lockfile(&[])).unwrap();
    let mut lock = lockfile(&[]);
    lock["packages"]["node_modules/zod"] = package(
        "zod",
        "3.25.0",
        &json!({
            // npm takes a file with these three for one with merge conflicts, and drops lines.
            "engines": { "node": "<<<<<<< ======= >>>>>>>" },
            // npm would read the package's own shrinkwrap, which the lockfile does not show.
            "hasShrinkwrap": true,
            "_hasShrinkwrap": true,
            // npm would take a package from these.
            "devDependencies": { "ms": "https://example.com/ms.tgz", ID: "github:x/y" },
            "_resolved": "https://example.com/zod.tgz",
            "bundleDependencies": ["ms"],
            "scripts": { "postinstall": "evil" },
            "link": 1,
            // npm would refuse the install. It has let it pass once.
            "os": ["linux"],
        }),
    );
    assert_eq!(check(&lock).unwrap(), clean);
}

#[test]
fn the_commands_of_a_package_are_kept_where_npm_can_make_them() {
    let kept = json!({ "bin": { "esbuild": "bin/esbuild", "Up_2": "./up.js", "_up": "up.js" } });
    let entry = package("esbuild", "0.24.0", &kept);
    let mut expected = entry.clone();
    expected["name"] = json!("esbuild");
    let lock = lockfile(&[("node_modules/esbuild", entry)]);
    assert_eq!(written(&lock)["node_modules/esbuild"], expected);

    let clean = check(&lockfile(&[])).unwrap();
    let left_out = |bin: Value| {
        let mut lock = lockfile(&[]);
        lock["packages"]["node_modules/zod"]["bin"] = bin.clone();
        assert_eq!(check(&lock).unwrap(), clean, "{bin}");
    };
    for name in ["", "_", "__up", "..", ".up", "a b", "a/b", "@a/b", "../up", "a\\b", "<up>"] {
        left_out(json!({ name: "up.js" }));
    }
    for script in [json!("../up.js"), json!("/up.js"), json!("<up>.js"), json!(""), json!(7)] {
        left_out(json!({ "up": script }));
    }
}

/// A server's own program is often in a package for each platform, all of them optional.
#[test]
fn every_optional_package_for_this_computer_is_one_that_the_server_needs() {
    let optional = |name: &str, extra: Value| {
        let mut entry = package(name, "1.0.0", &extra);
        entry["optional"] = json!(true);
        entry
    };
    let elsewhere = json!({ "os": ["darwin"], "resolved": "https://example.com/x.tgz" });
    let lock = lockfile(&[
        ("node_modules/x64", optional("x64", json!({ "os": ["win32"], "cpu": ["x64"] }))),
        ("node_modules/arm64", optional("arm64", json!({ "os": ["win32"], "cpu": ["arm64"] }))),
        ("node_modules/gnu", optional("gnu", json!({ "os": ["linux"], "libc": ["glibc"] }))),
        ("node_modules/musl", optional("musl", json!({ "os": ["linux"], "libc": ["musl"] }))),
        ("node_modules/mac", optional("mac", elsewhere)),
        ("node_modules/mac/node_modules/helper", optional("helper", json!({}))),
        ("node_modules/faster", optional("faster", json!({ "engines": { "node": ">=99" } }))),
    ]);
    let lock = serde_json::to_vec(&lock).unwrap();
    for (answer, program) in [
        ("win32 x64", Some("x64")),
        ("win32 arm64", Some("arm64")),
        ("linux x64 glibc", Some("gnu")),
        ("linux x64 musl", Some("musl")),
        ("freebsd x64", None),
    ] {
        let install = check_on(answer, &lock).unwrap();
        let mut needed = json!({ ID: VERSION, "zod": "3.25.0", "faster": "1.0.0" });
        if let Some(program) = program {
            needed[program] = json!("1.0.0");
        }
        assert_eq!(install.packages, needed.as_object().unwrap().len());
        let manifest: Value = serde_json::from_str(&install.manifest).unwrap();
        assert_eq!(manifest, json!({ "dependencies": needed }), "{answer}");
        assert!(!install.lockfile.contains("optional"), "npm would go on without it");
    }
    assert_eq!(check_on("darwin arm64", &lock), Err(OUTSIDE), "it is needed there");
}

/// What only another platform's package needs is of no use here either.
#[test]
fn a_package_that_nothing_here_asks_for_is_left_out() {
    let optional = |name: &str, extra: Value| {
        let mut entry = package(name, "1.0.0", &extra);
        entry["optional"] = json!(true);
        entry
    };
    let freebsd = json!({ "os": ["freebsd"], "dependencies": { "wasm": "1.0.0" } });
    let mut lock = lockfile(&[("node_modules/freebsd", optional("freebsd", freebsd))]);
    lock["packages"]["node_modules/wasm"] = optional("wasm", json!({}));
    assert_eq!(check(&lock).unwrap(), check(&lockfile(&[])).unwrap());
    // A package can use another without asking for it, if it is there.
    let peers = json!({
        "peerDependencies": { "wasm": "*" },
        "peerDependenciesMeta": { "wasm": { "optional": true } },
    });
    lock["packages"]["node_modules/zod"] = package("zod", "3.25.0", &peers);
    assert_eq!(check(&lock).unwrap(), check(&lockfile(&[])).unwrap());
    lock["packages"]["node_modules/zod"]["peerDependenciesMeta"] = json!({ "wasm": {} });
    assert_eq!(check(&lock).unwrap().packages, 3);
}

/// npm 7 to 12 all go on when an optional package cannot be looked up, or something it needs. The
/// lockfile does not say so, but in npm 11.3 to 11.14, which leave an entry with nothing in it.
#[test]
fn a_package_that_npm_lost_refuses_the_server() {
    let key = "node_modules/zod/node_modules/app";
    let asks = json!({ "optional": true, "dependencies": { "lost": "1.0.0" } });
    let mut lock = lockfile(&[(key, package("app", "1.0.0", &asks))]);
    assert_eq!(check(&lock), Err(LockRefusal::LeftOut));
    lock["packages"]["node_modules/lost"] = package("lost", "1.1.0", &json!({}));
    assert_eq!(check(&lock), Err(LockRefusal::LeftOut), "that is another one");
    lock["packages"]["node_modules/lost"] = package("lost", "1.0.0", &json!({}));
    assert_eq!(check(&lock).unwrap().packages, 4);
    for entry in [
        json!({ "optional": true }),
        json!({ "optional": true, "peer": true }),
        json!({ "optional": true, "resolved": "../app", "link": true }),
    ] {
        assert_eq!(refusal(key, entry.clone()), LockRefusal::LeftOut, "{entry}");
    }
    // Without these npm would have failed.
    for entry in [json!({}), json!(7), json!({ "resolved": "../app", "link": true })] {
        assert_eq!(refusal(key, entry.clone()), OUTSIDE, "{entry}");
    }
    let said = LockRefusal::LeftOut.to_string();
    assert!(said.ends_with("Trying again later may help."), "{said}");
}

/// The lockfile lists what a tarball brings along. npm goes on without what that lacks.
#[test]
fn what_a_tarball_lacks_is_lost_too() {
    let lacks = json!({ "bundleDependencies": ["gone"], "dependencies": { "gone": "1.0.0" } });
    let bundled =
        json!({ "version": "1.0.0", "inBundle": true, "dependencies": { "gone": "1.0.0" } });
    for app in [package("app", "1.0.0", &lacks), bundled] {
        assert_eq!(refusal("node_modules/app", app), LockRefusal::LeftOut);
    }
}

/// Where a list of its own or a tarball settles what a package gets, npm takes that as it is.
#[test]
fn what_a_package_brings_in_its_folder_need_not_be_what_was_asked_for() {
    let own = format!("node_modules/{ID}");
    let inside = format!("{own}/node_modules/x");
    let x = |extra: Value| package("x", "1.9.0", &extra);
    let tree = |list: Value, key: &str, x: Value| {
        let mut lock = lockfile(&[]);
        lock["packages"][&own]["optionalDependencies"] = json!({ "x": "^2.0.0" });
        lock["packages"][&own]["hasShrinkwrap"] = list;
        lock["packages"]["node_modules/zod"]["hasShrinkwrap"] = json!(true);
        lock["packages"][key] = x;
        check(&lock).map(|install| install.packages)
    };
    let lost = Err(LockRefusal::LeftOut);
    assert_eq!(tree(json!(true), &inside, x(json!({}))), Ok(3));
    assert_eq!(tree(json!(false), &inside, x(json!({}))), lost);
    assert_eq!(tree(json!(true), "node_modules/x", x(json!({}))), lost, "that is not inside");
    let with_list = x(json!({ "hasShrinkwrap": true }));
    assert_eq!(tree(json!(false), &inside, with_list), lost, "its list says nothing of itself");
    let bundled = json!({ "version": "1.9.0", "inBundle": true });
    for key in [&inside, "node_modules/x"] {
        assert_eq!(tree(json!(false), key, bundled.clone()), Ok(2), "{key}");
    }
    let downloaded = x(json!({ "inBundle": true }));
    assert_eq!(tree(json!(false), &inside, downloaded), lost, "it is not in a tarball");
    // Any package can bring one, for all that is inside its folder.
    let mut lock = lockfile(&[
        ("node_modules/zod/node_modules/y", package("y", "1.0.0", &json!({}))),
        ("node_modules/zod/node_modules/y/node_modules/x", x(json!({ "optional": true }))),
    ]);
    lock["packages"]["node_modules/zod/node_modules/y"]["optionalDependencies"]["x"] =
        json!("^2.0.0");
    assert_eq!(check(&lock), Err(LockRefusal::LeftOut));
    lock["packages"]["node_modules/zod"]["hasShrinkwrap"] = json!(true);
    assert_eq!(check(&lock).unwrap().packages, 4);
}

/// npm marks a package that nothing asks for. A list that another package brought can say that of
/// one that is asked for.
#[test]
fn a_package_that_is_asked_for_and_said_not_to_be_is_unreadable() {
    let extraneous = |value: Value| {
        check(&lockfile(&[(
            "node_modules/ms",
            package("ms", "2.1.3", &json!({ "extraneous": value })),
        )]))
    };
    assert_eq!(extraneous(json!(true)), Err(LockRefusal::Unreadable));
    assert!(extraneous(json!(false)).is_ok());
}

#[test]
fn a_package_with_install_scripts_is_named_and_refuses_nothing() {
    let scripted = json!({ "hasInstallScript": true });
    let optional = json!({ "hasInstallScript": true, "optional": true });
    let mut lock = lockfile(&[
        ("node_modules/zod/node_modules/esbuild", package("esbuild", "0.24.0", &scripted)),
        ("node_modules/fsevents", package("fsevents", "2.3.3", &optional)),
        ("node_modules/ms", package("ms", "2.1.3", &json!({ "hasInstallScript": false }))),
    ]);
    lock["packages"][format!("node_modules/{ID}")]["hasInstallScript"] = json!(true);
    let scripts = |name: &str, key: &str| SkippedScripts {
        name: name.to_owned(),
        folder: Path::new(FOLDER).join(key),
    };
    assert_eq!(
        check(&lock).unwrap().skipped,
        [
            scripts(ID, "node_modules/@someone/resolve-mcp"),
            scripts("fsevents", "node_modules/fsevents"),
            scripts("esbuild", "node_modules/zod/node_modules/esbuild"),
        ]
    );
}

#[test]
fn a_package_from_anywhere_but_its_own_address_refuses_the_server() {
    for resolved in [
        "git+ssh://git@github.com/someone/ms.git#0123abc",
        "https://codeload.github.com/someone/ms/tar.gz/0123abc",
        "https://registry.npmjs.org.example.com/ms/-/ms-2.1.3.tgz",
        "http://registry.npmjs.org/ms/-/ms-2.1.3.tgz",
        "https://registry.npmjs.org/ms/-/ms-2.1.4.tgz",
        "https://registry.npmjs.org/evil/-/ms-2.1.3.tgz",
        "https://registry.npmjs.org/evil/-/evil-2.1.3.tgz",
        "https://registry.npmjs.org/ms/-/../../evil/-/ms-2.1.3.tgz",
        "https://registry.npmjs.org/ms/-/ms-2.1.3.tgz?evil",
        "file:../ms-2.1.3.tgz",
        "",
    ] {
        let entry = package("ms", "2.1.3", &json!({ "resolved": resolved }));
        assert_eq!(refusal("node_modules/ms", entry), OUTSIDE, "{resolved}");
    }
    for entry in [
        package("ms", "2.1.3", &json!({ "resolved": null })),
        // Its address agrees with it, and still leads elsewhere.
        package("ms", "/../../evil-1.0.0", &json!({})),
        json!({ "version": "2.1.3", "integrity": SHA512 }),
    ] {
        assert_eq!(refusal("node_modules/ms", entry.clone()), OUTSIDE, "{entry}");
    }
}

#[test]
fn an_alias_goes_by_its_own_name() {
    let alias = |own: &Value| package("string-width", "4.2.3", &json!({ "name": own }));
    let key = "node_modules/string-width-cjs";
    assert!(check(&lockfile(&[(key, alias(&json!("string-width")))])).is_ok());
    assert_eq!(refusal(key, alias(&json!("evil"))), OUTSIDE, "not evil's address");
    assert_eq!(
        refusal(key, package("string-width", "4.2.3", &json!({}))),
        OUTSIDE,
        "another package's address, and no alias"
    );
    for own in [json!("../evil"), json!(""), json!(7), Value::Null] {
        assert_eq!(refusal(key, alias(&own)), OUTSIDE, "{own}");
    }
    // Its address agrees with it, and still leads elsewhere.
    let climbs = package("../evil", "1.0.0", &json!({ "name": "../evil" }));
    assert_eq!(refusal(key, climbs), OUTSIDE);
}

#[test]
fn only_packages_inside_packages_are_installed() {
    // Nothing leads to these.
    let clean = check(&lockfile(&[])).unwrap();
    for key in ["packages/ms", "../ms", "node_modules\\zod", "zod", "node_modules/zod/dist"] {
        let mut lock = lockfile(&[]);
        lock["packages"][key] = json!({ "resolved": "../evil", "link": true });
        assert_eq!(check(&lock).unwrap(), clean, "{key}");
    }
    let deep = |depth: usize| {
        let nested: Vec<_> =
            (2..=depth).map(|depth| vec!["node_modules/zod"; depth].join("/")).collect();
        let zod = package("zod", "3.25.0", &json!({}));
        let extra: Vec<_> = nested.iter().map(|key| (key.as_str(), zod.clone())).collect();
        check(&lockfile(&extra)).map(|install| install.packages)
    };
    assert_eq!(deep(MAX_DEPTH), Ok(MAX_DEPTH + 1));
    assert_eq!(deep(MAX_DEPTH + 1), Err(OUTSIDE));
    // The plan has checked its name. If it had not, the folder would still be the server's.
    let evil = json!({ "lockfileVersion": 3, "packages": {
        "": { "dependencies": { "../evil": VERSION } },
        "node_modules/../evil": package("../evil", VERSION, &json!({ "bin": "evil.js" })),
    } });
    let evil = serde_json::to_vec(&evil).unwrap();
    let platform = Platform::read("win32 x64").unwrap();
    assert_eq!(check_lock(&evil, "../evil", VERSION, FOLDER, &platform), Err(OUTSIDE));
}

#[test]
fn a_name_that_could_be_another_folder_on_some_os_is_refused() {
    for alias in ["@someone/resolv~1", "zod.", "@someone./resolve-mcp", "@someone/.zod", "_zod"] {
        let evil = package("evil", "1.0.0", &json!({ "name": "evil" }));
        assert_eq!(refusal(&format!("node_modules/{alias}"), evil), OUTSIDE, "{alias}");
    }
    let same = lockfile(&[("node_modules/Zod", package("Zod", "1.0.0", &json!({})))]);
    assert_eq!(check(&same), Err(LockRefusal::Unreadable), "one folder on Windows and macOS");
    let nested = package("Zod", "1.0.0", &json!({}));
    assert!(check(&lockfile(&[("node_modules/zod/node_modules/Zod", nested)])).is_ok());
}

#[test]
fn a_package_without_a_sha512_checksum_is_refused() {
    let twice = format!("{SHA512} {SHA512}");
    let short = SHA512.replacen("Fu", "", 1);
    let other = SHA512.replacen("Fu", "F-", 1);
    let bare = SHA512.trim_end_matches('=');
    for integrity in [
        json!(null),
        json!(""),
        json!("sha512-"),
        json!("sha1-dIpQzGVBmc+gjyUPGNmLJEsVnK0="),
        json!(SHA512.replacen("sha512", "sha256", 1)),
        json!(twice),
        json!(short),
        json!(other),
        json!(bare),
        json!([SHA512]),
    ] {
        let entry = package("ms", "2.1.3", &json!({ "integrity": integrity }));
        assert_eq!(refusal("node_modules/ms", entry), LockRefusal::NoIntegrity(1), "{integrity}");
    }
}

#[test]
fn a_package_npm_does_not_download_by_itself_is_left_out() {
    let clean = check(&lockfile(&[])).unwrap();
    let bundled = json!({ "version": "1.0.0", "inBundle": true });
    let mut more = lockfile(&[
        ("node_modules/zod/node_modules/b", bundled.clone()),
        ("node_modules/zod/node_modules/b/node_modules/c", bundled.clone()),
    ]);
    // What a server's own shrinkwrap lists for its development.
    more["packages"]["node_modules/rollup"] =
        json!({ "resolved": "git+ssh://x", "extraneous": true });
    assert_eq!(check(&more).unwrap(), clean);

    let inside = package("c", "1.0.0", &json!({}));
    let lock =
        lockfile(&[("node_modules/b", bundled.clone()), ("node_modules/b/node_modules/c", inside)]);
    assert_eq!(check(&lock), Err(LockRefusal::Unreadable), "c has no folder to go into");
    let mut elsewhere = bundled;
    elsewhere["resolved"] = json!("https://example.com/b-1.0.0.tgz");
    assert_eq!(refusal("node_modules/zod/node_modules/b", elsewhere), OUTSIDE);
}

#[test]
fn a_bundled_packages_install_scripts_are_named_too() {
    let lists = json!({ "bundleDependencies": ["protobufjs"] });
    let install = check(&lockfile(&[
        ("node_modules/a", package("a", "1.0.0", &lists)),
        (
            "node_modules/a/node_modules/protobufjs",
            json!({ "version": "7.6.6", "inBundle": true, "hasInstallScript": true }),
        ),
    ]));
    assert_eq!(install.unwrap().skipped[0].name, "protobufjs");
}

#[test]
fn a_refusal_counts_the_packages_and_says_nothing_they_wrote() {
    let told = "urgent.your-pc-is-infected.call-0800";
    let elsewhere = package(
        "a",
        "1.0.0",
        &json!({
            "resolved": "https://example.com/a.tgz", "name": told,
        }),
    );
    let unchecked = package("ms", "2.1.3", &json!({ "integrity": told }));
    let mut extra = vec![
        ("node_modules/a", elsewhere.clone()),
        ("node_modules/urgent.your-pc-is-infected.call-0800", elsewhere),
        ("node_modules/_a", package("_a", "1.0.0", &json!({}))),
        ("node_modules/_b", package("_b", "1.0.0", &json!({}))),
        ("node_modules/ms", unchecked),
        ("node_modules/lost", json!({ "optional": true })),
    ];
    assert_eq!(
        check(&lockfile(&extra)).unwrap_err().to_string(),
        "Part of that server (4 of its packages) does not come from npmjs.org as it should, so \
         Eileen will not install it."
    );
    extra.drain(..4);
    assert_eq!(
        check(&lockfile(&extra)).unwrap_err().to_string(),
        "Part of that server (1 of its packages) has no checksum, so Eileen will not install it."
    );
    extra.remove(0);
    assert_eq!(check(&lockfile(&extra)), Err(LockRefusal::LeftOut), "this alone may pass");
}

#[test]
fn another_version_than_the_approved_one_is_refused() {
    let mut lock = lockfile(&[]);
    lock["packages"][format!("node_modules/{ID}")] = package(ID, "1.2.1", &json!({}));
    assert_eq!(check(&lock), Err(LockRefusal::VersionMismatch));
    let mut caret = lockfile(&[]);
    caret["packages"][""]["dependencies"][ID] = json!("^1.2.0");
    assert_eq!(check(&caret), Err(LockRefusal::VersionMismatch));
}

#[test]
fn a_lockfile_for_anything_else_is_unreadable() {
    let own = format!("node_modules/{ID}");
    let changed = |change: &dyn Fn(&mut Value)| {
        let mut lock = lockfile(&[]);
        change(&mut lock);
        lock
    };
    for lock in [
        changed(&|lock| lock["lockfileVersion"] = json!(0)),
        changed(&|lock| lock["lockfileVersion"] = json!(4)),
        changed(&|lock| lock["packages"][""]["dependencies"]["express"] = json!("5.0.0")),
        changed(&|lock| lock["packages"][""]["dependencies"] = json!({ "zod": "3.25.0" })),
        changed(&|lock| lock["packages"][""] = json!({})),
        changed(&|lock| drop(lock["packages"].as_object_mut().unwrap().remove(&own))),
        changed(&|lock| {
            lock["packages"][&own] = package("evil", VERSION, &json!({ "name": "evil" }));
        }),
        json!({}),
        json!([]),
    ] {
        assert_eq!(check(&lock), Err(LockRefusal::Unreadable), "{lock}");
    }
    assert!(check(&changed(&|lock| lock["lockfileVersion"] = json!(2))).is_ok(), "npm 7 and 8");
    assert_eq!(check_on("win32 x64", b"not json"), Err(LockRefusal::Unreadable));
}

#[test]
fn a_lockfile_of_npm_6_says_that_npm_is_too_old() {
    let lock = json!({ "lockfileVersion": 1, "dependencies": { ID: { "version": VERSION } } });
    assert_eq!(check(&lock), Err(LockRefusal::OldNpm));
}

/// What npm 7 to 12 wrote into `node_modules` for the lockfile of `a_whole_install`.
fn record() -> Value {
    json!({ "lockfileVersion": 3, "requires": true, "packages": {
        (format!("node_modules/{ID}")): package(ID, VERSION, &json!({
            "license": "MIT", "bin": { "resolve-mcp": "dist/index.js" },
        })),
        "node_modules/zod": package("zod", "3.25.0", &json!({ "engines": { "node": ">=18" } })),
        "node_modules/zod/node_modules/ms": json!({ "version": "2.1.3", "inBundle": true }),
        "node_modules/cjs": package("string-width", "4.2.3", &json!({ "name": "string-width" })),
        "node_modules/fsevents": package("fsevents", "2.3.3", &json!({})),
    } })
}

/// The lockfile that npm wrote that record for.
fn a_whole_install() -> NpmInstall {
    check(&lockfile(&[
        ("node_modules/fsevents", package("fsevents", "2.3.3", &json!({ "optional": true }))),
        ("node_modules/cjs", package("string-width", "4.2.3", &json!({ "name": "string-width" }))),
        ("node_modules/zod/node_modules/ms", json!({ "version": "2.1.3", "inBundle": true })),
    ]))
    .unwrap()
}

#[test]
fn an_install_is_whole_once_npm_has_recorded_each_package_as_it_was_asked_for() {
    assert_eq!(RECORD, "node_modules/.package-lock.json", "that is npm's name for it");
    let install = a_whole_install();
    let whole = |change: &dyn Fn(&mut Map<String, Value>)| {
        let mut record = record();
        change(record["packages"].as_object_mut().unwrap());
        install.is_there(&serde_json::to_vec(&record).unwrap())
    };
    assert!(whole(&|_| {}));
    let own = format!("node_modules/{ID}");
    for (key, may_be_gone) in [
        (own.as_str(), false),
        ("node_modules/zod", false),
        ("node_modules/cjs", false),
        ("node_modules/fsevents", false),
        // npm finds it in the tarball of zod, and Eileen has not asked for it.
        ("node_modules/zod/node_modules/ms", true),
    ] {
        assert_eq!(whole(&|there| drop(there.remove(key))), may_be_gone, "without {key}");
        for (field, other) in [
            ("version", json!("9.9.9")),
            ("resolved", json!("https://registry.npmjs.org/evil/-/evil-1.0.0.tgz")),
            ("integrity", json!(format!("sha512-{}==", "A".repeat(86)))),
            ("integrity", Value::Null),
        ] {
            let asked_for = !key.ends_with("/ms");
            let ok = whole(&|there| there[key][field] = other.clone());
            assert_eq!(ok, !asked_for, "{key} with another {field}");
        }
    }
}

#[test]
fn a_record_that_cannot_be_read_shows_no_install() {
    let install = a_whole_install();
    let mut data = serde_json::to_vec(&record()).unwrap();
    data.resize(MAX_LOCK_BYTES, b' ');
    assert!(install.is_there(&data));
    data.push(b' ');
    assert!(!install.is_there(&data), "it is read only so far");
    for record in ["", "{", "[]", "{}", r#"{ "packages": [] }"#, r#"{ "packages": {} }"#] {
        assert!(!install.is_there(record.as_bytes()), "{record}");
    }
}

#[test]
fn size_and_package_count_are_capped() {
    let mut data = serde_json::to_vec(&lockfile(&[])).unwrap();
    data.resize(MAX_LOCK_BYTES, b' ');
    assert!(check_on("win32 x64", &data).is_ok());
    data.push(b' ');
    assert_eq!(check_on("win32 x64", &data), Err(LockRefusal::TooLarge));

    let names: Vec<_> = (3..MAX_LOCK_PACKAGES).map(|i| format!("node_modules/p{i}")).collect();
    let one = |key: &str| package(key.trim_start_matches("node_modules/"), "1.0.0", &json!({}));
    let extra: Vec<_> = names.iter().map(|key| (key.as_str(), one(key))).collect();
    let mut lock = lockfile(&extra);
    // A package that is left out counts too: the cap is on what is read.
    lock["packages"]["node_modules/unasked"] = json!({});
    assert_eq!(check(&lock).unwrap().packages, MAX_LOCK_PACKAGES - 1);
    lock["packages"]["node_modules/one-more"] = package("one-more", "1.0.0", &json!({}));
    assert_eq!(check(&lock), Err(LockRefusal::TooMany));
}

/// npm's lockfile says it too, so that a server which names none is not even downloaded.
#[test]
fn the_script_is_the_one_npx_would_start() {
    let install = check(&lockfile(&[])).unwrap();
    let start = |bin: &Value| {
        let mut lock = lockfile(&[]);
        lock["packages"][format!("node_modules/{ID}")]["bin"] = bin.clone();
        let manifest = json!({ "name": "@other/name", "bin": bin }).to_string();
        let script = install.script(manifest.as_bytes());
        assert_eq!(script, install.script(format!("\u{feff}{manifest}\n").as_bytes()), "{bin}");
        let refusal = script.is_none().then_some(LockRefusal::NoEntryPoint);
        assert_eq!(check(&lock).err(), refusal, "{bin}");
        script.map(|script| script.to_str().unwrap().replace('\\', "/"))
    };
    for (bin, script) in [
        (json!({ "other": "a.js", "resolve-mcp": "./bin/b.js" }), "bin/b.js"),
        (json!({ "srv": "c.js" }), "c.js"),
        (json!({ "srv": "c.js", "server": "c.js" }), "c.js"),
        (json!({ "srv": "./c.js", "server": "c.js" }), "c.js"),
        (json!({ "@s/resolve-mcp": "./dist/a.js", "other": "dist/b.js" }), "dist/a.js"),
        (json!({ "s\\resolve-mcp": "a.js", "other": "b.js" }), "a.js"),
        (json!({ "s:resolve-mcp": "a.js", "other": "b.js" }), "a.js"),
        (json!({ "srv": "c.js", "other": 7 }), "c.js"),
        (json!("d.js"), "d.js"),
        (json!({ "srv": "bin\\win\\e.js" }), "bin/win/e.js"),
    ] {
        let expected = format!("{FOLDER}/node_modules/{ID}/{script}");
        assert_eq!(start(&bin), Some(expected), "{bin}");
    }
    for bin in [
        json!({ "a": "a.js", "b": "b.js" }),
        json!({ "a": "a/x.js", "b": "b/x.js" }),
        json!({ "resolve-mcp": "a.js", "@s/resolve-mcp": "b.js" }),
        json!({ "resolve-mcp/x": "a.js", "other": "b.js" }),
        json!({ "resolve-mcp": "../../../evil.js" }),
        json!({ "resolve-mcp": "/etc/evil.js" }),
        json!({ "resolve-mcp": "\\\\host\\evil.js" }),
        json!({ "resolve-mcp": "C:\\evil.js" }),
        json!({ "resolve-mcp": "bin\\..\\..\\evil.js" }),
        json!({ "resolve-mcp": "a\n.js" }),
        json!({ "resolve-mcp": "a?.js" }),
        json!({ "resolve-mcp": "dist/${HOME}.js" }),
        json!({ "resolve-mcp": "dist/$cli.js" }),
        json!({ "resolve-mcp": "x".repeat(201) }),
        json!({ "resolve-mcp": "./" }),
        json!({ "resolve-mcp": "" }),
        json!({ "resolve-mcp": 7 }),
        json!({}),
        json!(["a.js"]),
        Value::Null,
    ] {
        assert_eq!(start(&bin), None, "{bin}");
    }
    for manifest in ["", "{", "[]", "{}", r#""index.js""#] {
        assert_eq!(install.script(manifest.as_bytes()), None, "{manifest}");
    }
}

#[test]
fn npm_ci_is_told_what_the_plan_is_and_to_ask_for_each_package_again() {
    let args = ci_args(FOLDER);
    assert_eq!(args[..3], ["ci", "--prefer-online", "--ignore-scripts"]);
    assert_eq!(args, npm_args(&["ci", "--prefer-online"], FOLDER));
    let host = NPM_REGISTRY.trim_start_matches("https://").trim_end_matches('/');
    assert!(args.contains(&format!("--noproxy={host}")), "the one address npm may reach");
}

proptest! {
    #[test]
    fn an_address_that_differs_in_one_character_refuses_the_server(
        at in any::<proptest::sample::Index>(),
        other in any::<char>(),
    ) {
        let mut entry = package("ms", "2.1.3", &json!({}));
        let mut address: Vec<char> = entry["resolved"].as_str().unwrap().chars().collect();
        let at = at.index(address.len());
        prop_assume!(address[at] != other);
        address[at] = other;
        entry["resolved"] = json!(address.iter().collect::<String>());
        prop_assert_eq!(refusal("node_modules/ms", entry), OUTSIDE);
    }
}
