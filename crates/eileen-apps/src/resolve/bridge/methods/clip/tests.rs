use serde_json::json;

use super::{
    AddVersion, Added, ApplyDrx, DeleteFusionComp, FusionComps, Graded, ImportFusionComp, Imported,
    LoadFusionComp, LoadVersion, Nothing, Versions,
};
use crate::resolve::bridge::Failure;
use crate::resolve::bridge::methods::tests::{assert_sent, names, read, sent};
use crate::resolve::bridge::methods::{BadArgument, Current, line};

/// The clip that every request here is about.
fn item() -> String {
    "5f2c-01".to_owned()
}

fn add(name: &str) -> AddVersion {
    AddVersion { item: item(), name: name.to_owned() }
}

fn import(name: &str) -> ImportFusionComp {
    let file = "/tmp/j7/sharpen.setting".to_owned();
    ImportFusionComp { item: item(), file, name: name.to_owned() }
}

fn delete(name: &str) -> DeleteFusionComp {
    DeleteFusionComp { item: item(), name: name.to_owned() }
}

fn grade(version: &str, all_layers: bool) -> ApplyDrx {
    let (version, file) = (version.to_owned(), "/tmp/j7/sharpen.drx".to_owned());
    ApplyDrx { item: item(), version, file, all_layers }
}

fn list(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

#[test]
fn each_request_names_its_clip() {
    let first = || "Version 1".to_owned();
    assert_sent(&[
        (sent(&Versions { item: item() }), ("versions\t5f2c-01", 10)),
        (sent(&add("eileen-j7")), ("add_version\t5f2c-01\teileen-j7", 10)),
        (
            sent(&LoadVersion { item: item(), name: first() }),
            ("load_version\t5f2c-01\tVersion 1", 10),
        ),
        (sent(&FusionComps { item: item() }), ("fusion_comps\t5f2c-01", 10)),
        (
            sent(&import("eileen-j7")),
            ("import_fusion_comp\t5f2c-01\t/tmp/j7/sharpen.setting\teileen-j7", 10),
        ),
        (
            sent(&LoadFusionComp { item: item(), name: first() }),
            ("load_fusion_comp\t5f2c-01\tVersion 1", 10),
        ),
        (sent(&delete("eileen-j7")), ("delete_fusion_comp\t5f2c-01\teileen-j7", 10)),
        (
            sent(&grade("eileen-j7", true)),
            ("apply_drx\t5f2c-01\teileen-j7\t/tmp/j7/sharpen.drx\ttrue", 10),
        ),
        (
            sent(&grade("eileen-j7", false)),
            ("apply_drx\t5f2c-01\teileen-j7\t/tmp/j7/sharpen.drx\tfalse", 10),
        ),
    ]);
    // Without a clip, a request would be about whichever one is under the playhead by then.
    assert_eq!(line(&Versions { item: String::new() }), Err(BadArgument::Text));
}

#[test]
fn only_what_is_eileens_own_is_imported_deleted_or_graded() {
    for name in ["Composition 1", "Version 1", "eileen-", "Eileen-j7", "", "my eileen-j7"] {
        assert_eq!(line(&import(name)), Err(BadArgument::NotOwn), "{name}");
        assert_eq!(line(&delete(name)), Err(BadArgument::NotOwn), "{name}");
        assert_eq!(line(&grade(name, true)), Err(BadArgument::NotOwn), "{name}");
    }
    // The user may ask for a version under a name of their own.
    assert_eq!(sent(&add("warm")).0, "add_version\t5f2c-01\twarm");
}

#[test]
fn versions_and_compositions_are_listed() {
    let versions = json!({ "names": ["Version 1", "warm"], "current": "warm" });
    let both = names(&["Version 1", "warm"], Some("warm"));
    assert_eq!(read(&Versions { item: item() }, versions), Ok(both));
    let two = json!({ "names": ["Composition 1", "Composition 2"] });
    let both = names(&["Composition 1", "Composition 2"], None);
    assert_eq!(read(&FusionComps { item: item() }, two), Ok(both));
}

#[test]
fn a_version_counts_only_when_it_is_new_and_current_and_there_is_a_way_back() {
    let shown = |before: &[&str], previous: &str, current: &str| json!({ "before": before, "previous": previous, "current": current });
    let (previous, current) = ("warm".to_owned(), "eileen-j7".to_owned());
    let added = Added { before: list(&["Version 1", "warm"]), previous, current };
    let result = shown(&["Version 1", "warm"], "warm", "eileen-j7");
    assert_eq!(read(&add("eileen-j7"), result), Ok(added));
    for (before, previous, current) in [
        (&["Version 1"][..], "Version 1", "Version 1"),
        (&["Version 1", "eileen-j7"], "Version 1", "eileen-j7"),
        (&["Version 1", "eileen-j7"], "eileen-j7", "eileen-j7"),
        (&["Version 1"], "Remote 1", "eileen-j7"),
    ] {
        let read = read(&add("eileen-j7"), shown(before, previous, current));
        assert_eq!(read, Err(Failure::Unconfirmed), "{before:?}, {previous}, {current}");
    }
    let none = json!({ "before": {}, "previous": "Remote 1", "current": "eileen-j7" });
    assert_eq!(read(&add("eileen-j7"), none), Err(Failure::Unconfirmed), "as Lua may write it");

    let load = LoadVersion { item: item(), name: "Version 1".to_owned() };
    let current = |name: &str| json!({ "current": name });
    let loaded = Current { current: "Version 1".to_owned() };
    assert_eq!(read(&load, current("Version 1")), Ok(loaded));
    assert_eq!(read(&load, current("eileen-j7")), Err(Failure::Unconfirmed));
}

#[test]
fn an_imported_composition_counts_only_when_its_name_is_new() {
    let import = import("eileen-j7");
    let shown = |before: &[&str], names: &[&str]| json!({ "before": before, "names": names });
    let (one, both) = (["Composition 1"], ["Composition 1", "eileen-j7"]);
    let imported = Imported { before: list(&one), names: list(&both) };
    assert_eq!(read(&import, shown(&one, &both)), Ok(imported));
    // Lua may write a list of none as an empty map.
    let first = json!({ "before": {}, "names": ["eileen-j7"] });
    assert!(read(&import, first).is_ok(), "the clip had none");
    let none = json!({ "before": {}, "names": {} });
    assert_eq!(read(&import, none), Err(Failure::Unconfirmed), "it still has none");
    for (before, names) in [
        (&one[..], &["Composition 1", "Composition 2"][..]),
        (&both, &both),
        (&both, &["Composition 1", "eileen-j7", "Composition 2"]),
    ] {
        assert_eq!(read(&import, shown(before, names)), Err(Failure::Unconfirmed), "{names:?}");
    }
}

#[test]
fn a_composition_counts_as_deleted_once_it_is_gone() {
    let left = |names: &[&str]| json!({ "names": names });
    let one = ["Composition 1"];
    assert_eq!(read(&delete("eileen-j7"), left(&one)), Ok(names(&one, None)));
    assert_eq!(read(&delete("eileen-j7"), left(&[])), Ok(names(&[], None)));
    let both = left(&["Composition 1", "eileen-j7"]);
    assert_eq!(read(&delete("eileen-j7"), both), Err(Failure::Unconfirmed));
}

#[test]
fn a_grade_counts_only_when_its_own_version_shows_its_label() {
    let shown = |before: &[&str], labels: &[&str], current: &str| json!({ "before": before, "labels": labels, "current": current });
    let grade = grade("eileen-j7", true);
    let current = "eileen-j7".to_owned();
    let graded = Graded { before: list(&["", "Skin"]), labels: list(&["eileen-j7"]), current };
    let result = shown(&["", "Skin"], &["eileen-j7"], "eileen-j7");
    assert_eq!(read(&grade, result), Ok(graded));
    let empty = json!({ "before": {}, "labels": ["eileen-j7"], "current": "eileen-j7" });
    assert!(read(&grade, empty).is_ok(), "the clip had no node");
    for (before, labels, current) in [
        // It went somewhere else, as to the graph of the clip's colour group.
        (&["", "Skin"][..], &["", "Skin"][..], "eileen-j7"),
        (&[], &[], "eileen-j7"),
        // It was there before, so nothing shows whether this one is.
        (&["eileen-j7"], &["eileen-j7"], "eileen-j7"),
        // It took the place of the user's own.
        (&["", "Skin"], &["eileen-j7"], "Version 1"),
    ] {
        let read = read(&grade, shown(before, labels, current));
        assert_eq!(read, Err(Failure::Unconfirmed), "{before:?}, {labels:?}, {current}");
    }
    let none = json!({ "before": {}, "labels": {}, "current": "eileen-j7" });
    assert_eq!(read(&grade, none), Err(Failure::Unconfirmed), "as Lua may write it");
}

#[test]
fn what_resolve_cannot_show_is_an_empty_result_and_nothing_else() {
    let load = LoadFusionComp { item: item(), name: "Composition 1".to_owned() };
    for empty in [json!({}), json!([])] {
        assert_eq!(read(&load, empty), Ok(Nothing));
    }
    for other in [json!(null), json!(false), json!(true), json!({ "loaded": false }), json!([1])] {
        let read = read(&load, other.clone());
        assert!(matches!(read, Err(Failure::Unreadable(_))), "{other}: {read:?}");
    }
}
