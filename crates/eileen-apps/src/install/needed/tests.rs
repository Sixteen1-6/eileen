use serde_json::{Map, Value, json};

use super::super::MAX_NPM_NAME;
use super::super::platform::Platform;
use super::{MAX_DEPTH, Needed, folder_name};

const OWN: &str = "node_modules/srv";

/// A tree of these packages, by their folders. Each says what it asks for, and the version is
/// 1.0.0 unless it says another.
fn tree(packages: &Value) -> Map<String, Value> {
    let mut tree = Map::new();
    for (place, package) in packages.as_object().unwrap() {
        let mut package = package.clone();
        if package.get("version").is_none() {
            package["version"] = json!("1.0.0");
        }
        tree.insert(format!("node_modules/{}", place.replace(" > ", "/node_modules/")), package);
    }
    tree
}

/// What `srv` needs on Windows: the folders, those from elsewhere, and whether one is lost.
fn needed(packages: &Value) -> (Vec<String>, Vec<String>, bool) {
    needed_of(&tree(packages), |_, _| false)
}

fn needed_of(
    tree: &Map<String, Value>,
    is_settled: impl Fn(&str, &Value) -> bool,
) -> (Vec<String>, Vec<String>, bool) {
    let needed = Needed::of(tree, OWN, &Platform::read("win32 x64").unwrap(), is_settled);
    let short = |key: &str| key.replace("/node_modules/", " > ").replace("node_modules/", "");
    let packages = needed.packages.keys().filter(|key| **key != OWN).map(|key| short(key));
    let elsewhere = needed.elsewhere.iter().map(|key| short(key)).collect();
    (packages.collect(), elsewhere, needed.lost)
}

fn all(packages: &[&str]) -> (Vec<String>, Vec<String>, bool) {
    (packages.iter().map(|place| (*place).to_owned()).collect(), Vec::new(), false)
}

fn lost(packages: &[&str]) -> (Vec<String>, Vec<String>, bool) {
    (all(packages).0, Vec::new(), true)
}

fn asks(spec: &str) -> Value {
    json!({ "dependencies": { "x": spec } })
}

/// npm goes on without this one if it has to.
fn may_ask(spec: &str) -> Value {
    json!({ "optionalDependencies": { "x": spec } })
}

#[test]
fn a_package_is_found_where_node_looks_for_it() {
    let packages = json!({
        "srv": { "dependencies": { "a": "*", "b": "*" } },
        "srv > a": { "dependencies": { "b": "*" } },
        "a": {},
        "b": { "dependencies": { "a": "*", "srv": "*" } },
        "srv > a > c": {},
    });
    assert_eq!(needed(&packages), all(&["a", "b", "srv > a"]), "each has its own a");
    let mut deeper = packages;
    deeper["srv > b"] = json!({});
    assert_eq!(needed(&deeper), all(&["srv > a", "srv > b"]));
    deeper["srv > a > b"] = json!({});
    assert_eq!(needed(&deeper), all(&["srv > a", "srv > a > b", "srv > b"]));
    let empty = Map::new();
    assert_eq!(needed_of(&empty, |_, _| false), all(&[]), "the server itself is not there");
}

/// npm puts a package that needs another version into the folder of the one that asks for it. If
/// it lost that one, Node.js would find the one further out.
#[test]
fn a_package_in_a_version_that_nobody_asked_for_takes_the_place_of_none() {
    for (spec, found, fits) in [
        ("^2.0.0", json!({ "version": "2.7.1" }), true),
        ("^2.0.0", json!({ "version": "1.9.0" }), false),
        ("1.0 || ^2.1", json!({ "version": "2.0.9" }), false),
        ("2.7.1", json!({ "version": "2.7.2" }), false),
        ("", json!({ "version": "0.0.1" }), true),
        ("latest", json!({ "version": "0.0.1" }), true),
        ("npm:y@^2.0.0", json!({ "name": "y", "version": "2.7.1" }), true),
        ("npm:y@^2.0.0", json!({ "name": "y", "version": "3.0.0" }), false),
        ("npm:@s/y@^2.0.0", json!({ "name": "@s/y", "version": "3.0.0" }), false),
        ("npm:@s/y", json!({ "name": "@s/y", "version": "3.0.0" }), true),
        ("npm:y", json!({ "name": "y", "version": "3.0.0" }), true),
        ("NPM:y@^2.0.0", json!({ "name": "y", "version": "2.7.1" }), true),
        ("NPM:y@^2.0.0", json!({ "name": "y", "version": "3.0.0" }), false),
        // npm leaves this of one that it did not find.
        ("*", json!({ "optional": true, "version": null }), false),
    ] {
        let answer = needed(&json!({ "srv": may_ask(spec), "x": found }));
        let expected = if fits { all(&["x"]) } else { lost(&[]) };
        assert_eq!(answer, expected, "{spec:?} and {found}");
    }
    assert_eq!(needed(&json!({ "srv": may_ask("*") })), lost(&[]));
}

/// npm fails when it does not get a package that somebody has to have. So another version of one
/// is npm's own choice, as for a peer on which two packages do not agree.
#[test]
fn a_version_that_npm_chose_itself_will_do() {
    for list in ["dependencies", "peerDependencies"] {
        let two = json!({ list: { "x": "^2.0.0" } });
        assert_eq!(needed(&json!({ "srv": two, "x": {} })), all(&["x"]), "{list}");
        assert_eq!(needed(&json!({ "srv": two })), lost(&[]), "{list}: none at all is none");
        let mut below = json!({
            "srv": { "optionalDependencies": { "app": "*" }, "dependencies": { "ui": "*" } },
            "app": two,
            "ui": {},
            "x": {},
        });
        assert_eq!(needed(&below), lost(&["app", "ui"]), "{list}: only an optional one asks");
        below["ui"] = json!({ "dependencies": { "app": "*" } });
        assert_eq!(needed(&below), all(&["app", "ui", "x"]), "{list}: app is needed too");
    }
}

/// `react` can be `npm:@preact/compat` for a whole tree, as npm goes by the version alone.
#[test]
fn a_package_under_an_alias_serves_everyone_once_somebody_asks_for_the_alias() {
    let compat = json!({ "name": "@preact/compat", "version": "17.1.2" });
    let one = json!({ "dependencies": { "react": "npm:@preact/compat@^17.0.0", "ui": "*" } });
    let ui = json!({ "peerDependencies": { "react": "^16 || ^17" } });
    let tree = |srv: &Value, ui: &Value| needed(&json!({ "srv": srv, "ui": ui, "react": compat }));
    assert_eq!(tree(&one, &ui), all(&["react", "ui"]));
    assert_eq!(tree(&json!({ "dependencies": { "ui": "*" } }), &one), all(&["react", "ui"]));
    let plain = json!({ "dependencies": { "react": "^17.0.0", "ui": "*" } });
    assert_eq!(tree(&plain, &ui), lost(&["react", "ui"]), "nobody asks for that one");
    let other = json!({ "dependencies": { "react": "npm:preact@^17.0.0", "ui": "*" } });
    assert_eq!(tree(&other, &ui), lost(&["react", "ui"]), "another alias");
}

#[test]
fn a_package_that_is_settled_is_taken_as_it_is() {
    let tree = |spec: &str, found: Value| tree(&json!({ "srv": may_ask(spec), "x": found }));
    let is_x = |key: &str, entry: &Value| key == "node_modules/x" && entry["version"] != "9.9.9";
    for (spec, found) in [
        ("^2.0.0", json!({ "version": "1.0.0" })),
        ("^2.0.0", json!({ "version": null })),
        ("github:s/x", json!({})),
        ("file:../x", json!({ "name": "y" })),
    ] {
        let tree = tree(spec, found);
        assert_eq!(needed_of(&tree, is_x), all(&["x"]), "{spec}");
        assert_ne!(needed_of(&tree, |_, _| false), all(&["x"]), "{spec}");
    }
    assert_eq!(needed_of(&tree("^2.0.0", json!({ "version": "9.9.9" })), is_x), lost(&[]));
    let other_os = tree("^2.0.0", json!({ "os": ["linux"] }));
    assert_eq!(needed_of(&other_os, is_x), all(&[]), "it is of no use all the same");
}

#[test]
fn a_package_that_is_asked_for_by_where_it_is_comes_from_elsewhere() {
    for spec in ["github:s/x", "s/x", "https://example.com/x.tgz", "file:../x", "workspace:*"] {
        for list in ["dependencies", "optionalDependencies"] {
            let asks = json!({ list: { "x": spec } });
            let gone = needed(&json!({ "srv": asks }));
            assert_eq!(gone, (Vec::new(), vec!["x".to_owned()], false), "{list} {spec}");
            let there = json!({ "srv": asks, "y": asks, "srv > y": asks, "x": {} });
            assert_eq!(needed(&there), gone, "{list} {spec}: npmjs.org has another x");
            let two = json!({
                "srv": { "dependencies": { "x": "*", "y": "*" } },
                "x": asks,
                "x > x": {},
                "y": asks,
            });
            assert_eq!(needed(&two).1, ["x", "x > x"], "{list} {spec}: each counts");
        }
    }
    let other_os = json!({ "optionalDependencies": { "x-linux-arm64": "github:s/x" } });
    assert_eq!(needed(&json!({ "srv": other_os })), all(&[]), "it is not for this computer");
}

/// A name could lead out of the folder, or past what npm would find.
#[test]
fn a_name_that_no_package_has_is_not_looked_for() {
    for name in ["../x", "x/dist", "x/node_modules/y", "", ".x", "_x", "x.", "@x", "x~1", "a\\b"] {
        for spec in ["*", "npm:x@*"] {
            let asks = json!({ "dependencies": { name: spec } });
            let packages = json!({ "srv": asks, "x": {}, "x > y": {}, name: {} });
            let (packages, elsewhere, lost) = needed(&packages);
            assert_eq!(packages, [""; 0], "{name} {spec}");
            assert_eq!((elsewhere.len(), lost), (1, false), "{name} {spec}");
        }
        let called = json!({ "srv": asks("npm:y@*"), "x": { "name": name } });
        assert_eq!(needed(&called).1, ["x"], "it calls itself {name}");
    }
}

#[test]
fn a_package_is_asked_for_as_npm_reads_its_lists() {
    let lists = json!({
        "peerDependencies": { "x": "npm:peer@*" },
        "peerDependenciesMeta": { "x": { "optional": true } },
        "dependencies": { "x": "npm:dependency@*" },
        "optionalDependencies": { "x": "npm:optional@*" },
    });
    let without = |gone: &[&str]| {
        let mut lists = lists.clone();
        lists.as_object_mut().unwrap().retain(|list, _| !gone.contains(&list.as_str()));
        lists
    };
    for (gone, asked) in [
        (&[][..], "optional"),
        (&["peerDependenciesMeta"], "optional"),
        (&["optionalDependencies"], "dependency"),
        (&["optionalDependencies", "peerDependenciesMeta"], "dependency"),
        (&["optionalDependencies", "dependencies", "peerDependenciesMeta"], "peer"),
    ] {
        for own in ["optional", "dependency", "peer"] {
            let answer = needed(&json!({ "srv": without(gone), "x": { "name": own } }));
            let expected = if own == asked { all(&["x"]) } else { lost(&["x"]) };
            assert_eq!(answer, expected, "{asked}, not {own}, without {gone:?}");
        }
    }
    let other_os = json!({ "name": "optional", "os": ["linux"] });
    assert_eq!(needed(&json!({ "srv": lists, "x": other_os })), all(&[]), "it is optional");
    for (optional, is_needed) in [
        (json!(true), false),
        (json!("yes"), false),
        (json!(1), false),
        (json!({}), false),
        (json!(false), true),
        (json!(null), true),
        (json!(0), true),
        (json!(-0.0), true),
        (json!(""), true),
    ] {
        let peers = json!({
            "peerDependencies": { "x": "1.0.0" },
            "peerDependenciesMeta": { "x": { "optional": optional } },
        });
        let answer = needed(&json!({ "srv": peers, "x": {} }));
        assert_eq!(answer, all(if is_needed { &["x"] } else { &[] }), "{optional}");
    }
    for odd in [json!({ "dependencies": ["x"] }), json!({ "dependencies": "x" }), json!({})] {
        assert_eq!(needed(&json!({ "srv": odd, "x": {} })), all(&[]), "{odd}");
    }
}

/// npm 7 to 10 do not list an optional package that they did not find. Its name can say that it is
/// not for this computer, and then nothing is missing.
#[test]
fn an_optional_package_for_other_platforms_is_passed_over() {
    let srv = |list: &str| json!({ list: { "x-win32-x64": "*", "x-linux-x64": "*" } });
    let tree = |list: &str, linux: Value| {
        needed(&json!({ "srv": srv(list), "x-win32-x64": {}, "x-linux-x64": linux }))
    };
    let linux = json!({ "os": ["linux"] });
    assert_eq!(tree("optionalDependencies", linux.clone()), all(&["x-win32-x64"]));
    let both = all(&["x-linux-x64", "x-win32-x64"]);
    assert_eq!(tree("optionalDependencies", json!({})), both, "whatever its name says");
    assert_eq!(tree("dependencies", linux), both, "npm would refuse the install");
    let gone = |list: &str| needed(&json!({ "srv": srv(list), "x-win32-x64": {} }));
    assert_eq!(gone("optionalDependencies"), all(&["x-win32-x64"]));
    assert_eq!(gone("dependencies"), lost(&["x-win32-x64"]));
    let neither = json!({ "srv": srv("optionalDependencies") });
    assert_eq!(needed(&neither), lost(&[]), "the one for this computer");
}

/// npm leaves out both. The one that needs the other is of no use then, and harms nothing.
#[test]
fn a_package_that_an_optional_one_needs_is_needed_whatever_it_is_for() {
    let packages = json!({
        "srv": { "optionalDependencies": { "x": "*" } },
        "x": { "dependencies": { "y": "*" } },
        "y": { "os": ["linux"] },
    });
    assert_eq!(needed(&packages), all(&["x", "y"]));
}

#[test]
fn a_key_says_where_a_package_is() {
    let deep = |depth: usize| vec!["node_modules/zod"; depth].join("/");
    for (key, name) in [
        ("node_modules/zod", Some("zod")),
        ("node_modules/a/node_modules/@s/b", Some("@s/b")),
        ("node_modules/@x-node_modules/y", Some("@x-node_modules/y")),
        ("node_modules/JSONStream", Some("JSONStream")),
        ("node_modules/-", Some("-")),
        ("node_modules/@Old/-g", Some("@Old/-g")),
        (&deep(MAX_DEPTH), Some("zod")),
        (&deep(MAX_DEPTH + 1), None),
        ("", None),
        ("zod", None),
        ("packages/ms", None),
        ("../ms", None),
        ("node_modules\\zod", None),
        ("node_modules/", None),
        ("node_modules/../../x/node_modules/zod", None),
        ("node_modules/zod/node_modules/../../../evil", None),
        ("node_modules/zod/../evil", None),
        ("node_modules/zod/dist", None),
        ("node_modules/zod/node_modules/", None),
        ("node_modules/node_modules\\zod", None),
        ("node_modules/zod/node_modules/@node_modules", None),
        // Windows could take these for other folders.
        ("node_modules/@someone/resolv~1", None),
        ("node_modules/zod.", None),
        ("node_modules/@someone./x", None),
        ("node_modules/@someone/.zod", None),
        ("node_modules/_zod", None),
    ] {
        assert_eq!(folder_name(key), name, "{key}");
    }
    let named =
        |length: usize| folder_name(&format!("node_modules/{}", "a".repeat(length))).is_some();
    assert!(named(MAX_NPM_NAME) && !named(MAX_NPM_NAME + 1));
}
