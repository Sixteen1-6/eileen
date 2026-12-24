use std::path::Path;

use proptest::prelude::*;
use serde_json::{Map, Value, json};

use super::super::{MAX_NPM_NAME, NPM_REGISTRY, npm_args};
use super::{
    LockRefusal, MAX_DEPTH, MAX_LOCK_BYTES, MAX_LOCK_PACKAGES, MAX_PLATFORM, MAX_RANGE, NpmInstall,
    SkippedScripts, check_lock, ci_args,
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

/// The lockfile the plan's command writes for `ID`, which needs zod, with `extra` packages.
fn lockfile(extra: &[(&str, Value)]) -> Value {
    let own = json!({ "bin": { "resolve-mcp": "dist/index.js" } });
    let mut packages = Map::new();
    packages.insert(String::new(), json!({ "dependencies": { ID: VERSION } }));
    packages.insert(format!("node_modules/{ID}"), package(ID, VERSION, &own));
    packages.insert("node_modules/zod".to_owned(), package("zod", "3.25.0", &json!({})));
    for (key, entry) in extra {
        packages.insert((*key).to_owned(), entry.clone());
    }
    json!({ "name": "resolve", "lockfileVersion": 3, "requires": true, "packages": packages })
}

fn check(lock: &Value) -> Result<NpmInstall, LockRefusal> {
    check_lock(&serde_json::to_vec(lock).unwrap(), ID, VERSION, FOLDER)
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
fn a_clean_tree_gives_the_digest_and_starts_with_node_from_the_folder() {
    let lock = lockfile(&[]);
    let install = check(&lock).unwrap();
    assert_eq!(install.packages, 2);
    assert_eq!(install.command, "node");
    let script = Path::new(FOLDER).join("node_modules/@someone/resolve-mcp/dist/index.js");
    assert_eq!(install.args.iter().map(Path::new).collect::<Vec<_>>(), [script]);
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
    let asked = json!({
        "dependencies": { ID: VERSION, "zod": "3.25.0", "cjs": "npm:string-width@4.2.3" },
        "optionalDependencies": { "fsevents": "2.3.3" },
    });
    let read = |text: &str| serde_json::from_str::<Value>(text).unwrap();
    assert_eq!(read(&install.manifest), asked);
    let entry = |name: &str, version: &str, extra: Value| {
        let mut entry = package(name, version, &extra);
        entry["name"] = json!(name);
        entry
    };
    let optional = |name: &str, version: &str| entry(name, version, json!({ "optional": true }));
    assert_eq!(
        read(&install.lockfile),
        json!({ "lockfileVersion": 3, "requires": true, "packages": {
            "": asked,
            (format!("node_modules/{ID}")): entry(ID, VERSION, json!({
                "bin": { "resolve-mcp": "dist/index.js" },
            })),
            "node_modules/cjs": entry("string-width", "4.2.3", json!({})),
            "node_modules/fsevents": optional("fsevents", "2.3.3"),
            "node_modules/zod": entry("zod", "3.25.0", json!({ "dependencies": { "ms": "2.1.3" } })),
            "node_modules/zod/node_modules/ms": entry("ms", "2.1.3", json!({
                "optionalDependencies": { "x": "1.0.0" },
            })),
            "node_modules/zod/node_modules/ms/node_modules/x": optional("x", "1.0.0"),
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
            // npm would replace a package with one from this address, or take it from there.
            "dependencies": { "ms": "https://example.com/ms.tgz", "resolve-mcp": "github:x/y" },
            "_resolved": "https://example.com/zod.tgz",
            "bundleDependencies": ["ms"],
            "scripts": { "postinstall": "evil" },
            "link": 1,
            "os": {},
            "cpu": ["x64", {}],
            "libc": ["a b"],
        }),
    );
    assert_eq!(check(&lock).unwrap(), clean);
}

#[test]
fn platforms_and_commands_are_kept() {
    let kept = json!({
        "optional": true,
        "os": ["darwin", "!win32"],
        "cpu": "x64",
        "libc": ["x".repeat(MAX_PLATFORM)],
        "bin": { "esbuild": "bin/esbuild", "Up_2": "./up.js", "_up": "up.js" },
    });
    let entry = package("esbuild", "0.24.0", &kept);
    let mut expected = entry.clone();
    expected["name"] = json!("esbuild");
    expected["cpu"] = json!(["x64"]);
    let lock = lockfile(&[("node_modules/esbuild", entry)]);
    assert_eq!(written(&lock)["node_modules/esbuild"], expected);
}

#[test]
fn the_engines_of_an_optional_package_are_kept() {
    let range = "^20.3.0 || >= 21.x";
    let engines = |engines: &Value, optional: bool| {
        let extra = json!({ "engines": engines, "optional": optional });
        let lock = lockfile(&[("node_modules/fast", package("fast", "1.0.0", &extra))]);
        written(&lock)["node_modules/fast"]["engines"].clone()
    };
    let fits = json!({ "node": range, "npm": ">=7.0.0" });
    assert_eq!(engines(&fits, true), fits);
    assert_eq!(
        engines(&json!({ "node": range, "vscode": "^1.90.0" }), true)["vscode"],
        json!(null)
    );
    assert_eq!(engines(&fits, false), json!(null), "npm installs any other package all the same");
    let longest = "1".repeat(MAX_RANGE);
    assert_eq!(engines(&json!({ "node": longest }), true)["node"], json!(longest));
    let longer = "1".repeat(MAX_RANGE + 1);
    for bad in ["<<<<<<<", ">>1", "==1", "1\n", "1;2", longer.as_str()] {
        assert_eq!(engines(&json!({ "node": bad }), true), json!(null), "{bad:?}");
    }
    assert_eq!(engines(&json!(["node >= 6.0"]), true), json!(null));
}

#[test]
fn a_platform_or_a_command_that_is_not_a_plain_word_is_left_out() {
    let clean = check(&lockfile(&[])).unwrap();
    let left_out = |field: &str, value: Value| {
        let mut lock = lockfile(&[]);
        lock["packages"]["node_modules/zod"][field] = value.clone();
        assert_eq!(check(&lock).unwrap(), clean, "{value}");
    };
    for platform in ["", "!", "!!linux", "li/nux", &"x".repeat(MAX_PLATFORM + 1)] {
        left_out("os", json!([platform]));
        left_out("os", json!(["linux", platform]));
    }
    for name in ["", "_", "__up", "..", ".up", "a b", "a/b", "@a/b", "../up", "a\\b", "<up>"] {
        left_out("bin", json!({ name: "up.js" }));
    }
    for script in [json!("../up.js"), json!("/up.js"), json!("<up>.js"), json!(""), json!(7)] {
        left_out("bin", json!({ "up": script }));
    }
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
            scripts("esbuild", "node_modules/zod/node_modules/esbuild"),
        ],
        "npm can do without an optional package"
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
        json!({ "resolved": "../evil", "link": true }),
        package("ms", "2.1.3", &json!({ "resolved": null })),
        package("ms", "2.1.3", &json!({ "version": null })),
        // Its address agrees with it, and still leads elsewhere.
        package("ms", "/../../evil-1.0.0", &json!({})),
        json!({ "version": "2.1.3", "integrity": SHA512 }),
        json!({}),
        json!(7),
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
}

#[test]
fn a_key_that_is_not_packages_inside_packages_is_refused() {
    let deep = |depth: usize| vec!["node_modules/zod"; depth].join("/");
    for key in [
        "packages/ms",
        "../ms",
        "node_modules/../../x/node_modules/zod",
        "node_modules/zod/node_modules/../../../evil",
        "node_modules/zod/../evil",
        "node_modules/zod/dist",
        "node_modules\\zod",
        "node_modules/",
        "node_modules/zod/node_modules/",
        "node_modules/zod/node_modules/@node_modules",
        &deep(MAX_DEPTH + 1),
    ] {
        let entry = package("zod", "3.25.0", &json!({}));
        assert_eq!(refusal(key, entry), OUTSIDE, "{key}");
    }
    let nested: Vec<_> =
        (2..=MAX_DEPTH).map(|depth| (deep(depth), package("zod", "3.25.0", &json!({})))).collect();
    let nested: Vec<_> = nested.iter().map(|(key, entry)| (key.as_str(), entry.clone())).collect();
    assert_eq!(check(&lockfile(&nested)).unwrap().packages, MAX_DEPTH + 1);
    let scope = "@x-node_modules/y";
    let scoped = package(scope, "1.0.0", &json!({}));
    assert!(check(&lockfile(&[(format!("node_modules/{scope}").as_str(), scoped)])).is_ok());
    for old in ["JSONStream", "-", "@Old/-g"] {
        let key = format!("node_modules/{old}");
        assert!(check(&lockfile(&[(&key, package(old, "1.3.5", &json!({})))])).is_ok(), "{old}");
    }
    let named = |length: usize| {
        let name = "a".repeat(length);
        let entry = package(&name, "1.0.0", &json!({}));
        check(&lockfile(&[(format!("node_modules/{name}").as_str(), entry)])).map(|_| ())
    };
    assert_eq!(named(MAX_NPM_NAME), Ok(()));
    assert_eq!(named(MAX_NPM_NAME + 1), Err(OUTSIDE));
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
    // What a server's own shrinkwrap lists for its development.
    let extraneous = json!({ "resolved": "git+ssh://x", "extraneous": true });
    let more = lockfile(&[
        ("node_modules/zod/node_modules/b", bundled.clone()),
        ("node_modules/zod/node_modules/b/node_modules/c", bundled.clone()),
        ("node_modules/rollup", extraneous.clone()),
    ]);
    assert_eq!(check(&more).unwrap(), clean);

    for outer in [&bundled, &extraneous] {
        let inside = package("c", "1.0.0", &json!({}));
        let lock = lockfile(&[
            ("node_modules/b", outer.clone()),
            ("node_modules/b/node_modules/c", inside),
        ]);
        assert_eq!(check(&lock), Err(LockRefusal::Unreadable), "c has no folder to go into");
    }
    let named = json!({ "resolved": "https://example.com/b-1.0.0.tgz" });
    let mut elsewhere = bundled;
    elsewhere["resolved"] = named["resolved"].clone();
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
    let elsewhere = json!({ "resolved": "https://example.com/a.tgz", "name": told });
    let unchecked = package("ms", "2.1.3", &json!({ "integrity": told }));
    let mut extra = vec![
        ("node_modules/a", elsewhere.clone()),
        (told, elsewhere),
        ("node_modules/ms", unchecked),
    ];
    assert_eq!(
        check(&lockfile(&extra)).unwrap_err().to_string(),
        "Part of that server (2 of its packages) does not come from npmjs.org as it should, so \
         Eileen will not install it."
    );
    extra.drain(..2);
    assert_eq!(
        check(&lockfile(&extra)).unwrap_err().to_string(),
        "Part of that server (1 of its packages) has no checksum, so Eileen will not install it."
    );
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
        changed(&|lock| lock["lockfileVersion"] = json!(1)),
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
    assert_eq!(check_lock(b"not json", ID, VERSION, FOLDER), Err(LockRefusal::Unreadable));
}

#[test]
fn size_and_package_count_are_capped() {
    let mut data = serde_json::to_vec(&lockfile(&[])).unwrap();
    data.resize(MAX_LOCK_BYTES, b' ');
    assert!(check_lock(&data, ID, VERSION, FOLDER).is_ok());
    data.push(b' ');
    assert_eq!(check_lock(&data, ID, VERSION, FOLDER), Err(LockRefusal::TooLarge));

    let mut lock = lockfile(&[]);
    // A package that is left out counts too: the cap is on what is read.
    lock["packages"]["node_modules/bundled"] = json!({ "inBundle": true });
    for i in 3..MAX_LOCK_PACKAGES {
        let name = format!("p{i}");
        lock["packages"][format!("node_modules/{name}")] = package(&name, "1.0.0", &json!({}));
    }
    assert_eq!(check(&lock).unwrap().packages, MAX_LOCK_PACKAGES - 1);
    lock["packages"]["node_modules/one-more"] = package("one-more", "1.0.0", &json!({}));
    assert_eq!(check(&lock), Err(LockRefusal::TooMany));
}

#[test]
fn the_script_is_the_one_npx_would_start() {
    let start = |bin: &Value| {
        let mut lock = lockfile(&[]);
        lock["packages"][format!("node_modules/{ID}")]["bin"] = bin.clone();
        check(&lock).map(|install| install.args[0].replace('\\', "/"))
    };
    for (bin, script) in [
        (json!({ "other": "a.js", "resolve-mcp": "./bin/b.js" }), "bin/b.js"),
        (json!({ "srv": "c.js" }), "c.js"),
        (json!({ "srv": "c.js", "server": "c.js" }), "c.js"),
        (json!("d.js"), "d.js"),
        (json!({ "srv": "bin\\win\\e.js" }), "bin/win/e.js"),
    ] {
        let expected = format!("{FOLDER}/node_modules/{ID}/{script}");
        assert_eq!(start(&bin), Ok(expected), "{bin}");
    }
    for bin in [
        json!({ "a": "a.js", "b": "b.js" }),
        json!({ "resolve-mcp": "../../../evil.js" }),
        json!({ "resolve-mcp": "/etc/evil.js" }),
        json!({ "resolve-mcp": "\\\\host\\evil.js" }),
        json!({ "resolve-mcp": "C:\\evil.js" }),
        json!({ "resolve-mcp": "bin\\..\\..\\evil.js" }),
        json!({ "resolve-mcp": "a\n.js" }),
        json!({ "resolve-mcp": "a?.js" }),
        json!({ "resolve-mcp": "x".repeat(201) }),
        json!({ "resolve-mcp": "./" }),
        json!({ "resolve-mcp": "" }),
        json!({ "resolve-mcp": 7 }),
        json!({}),
        json!(["a.js"]),
        Value::Null,
    ] {
        assert_eq!(start(&bin), Err(LockRefusal::NoEntryPoint), "{bin}");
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
