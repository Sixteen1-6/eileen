//! Clicks on a panel's controls: Close, and which panels count as the one the user saw.

use std::collections::BTreeSet;

use eileen_contracts::hud::{Corner, HudInput, HudPanel, HudState};
use eileen_contracts::ids::{JobId, TurnId};
use eileen_contracts::record::BlobRef;
use eileen_contracts::schema::catalogue;
use serde_json::{Value, json};

use super::{DESKTOP, Session, click, confirm, find, not_for_eileen, reply, show, showing};
use crate::session::{MIN_SETTLE, same_panel};
use crate::text::FixedWidth;

#[test]
fn close_stays_settled_while_its_panel_is_the_one_the_user_saw() {
    let close = HudInput::DismissPanel;
    for (seen, now, same) in [
        (confirm(1, "Which file?"), confirm(1, "Which of these files?"), true),
        (confirm(1, "Which file?"), confirm(2, "Which file?"), false),
        (reply("Three files"), confirm(1, "Which file?"), false),
    ] {
        let mut session = showing(&seen);
        show(&mut session, &now, 900);
        let at = find(&session, &close);
        assert_eq!(click(&mut session, at, 1_000).is_some(), same, "{seen:?} then {now:?}");
        assert_eq!(click(&mut session, at, 1_600), Some(close.clone()), "once it has settled");
    }

    // In a bottom corner the panel grows upwards, and Close moves with each line of a reply.
    let mut reads = String::from("- One file");
    let mut session = Session::new(DESKTOP, MIN_SETTLE, FixedWidth);
    let mut places = BTreeSet::new();
    for ms in (0..1_000).step_by(100) {
        let mut grown = reply(&reads);
        grown.layout.corner = Corner::BottomRight;
        show(&mut session, &grown, ms);
        places.insert(find(&session, &close));
        reads += "\n- and one more";
    }
    assert_eq!(places.len(), 10, "it moves with every line: {places:?}");
    let place = find(&session, &close);
    assert_eq!(click(&mut session, place, 950), Some(close));
}

#[test]
fn close_does_not_keep_its_time_where_another_control_was() {
    // In a bottom corner the greyed line lies above the panel, and the next line of the reply
    // moves Close up to where it was.
    let close = HudInput::DismissPanel;
    let reads = |text: &str| {
        let mut state = HudState { panel: reply(text).panel, ..not_for_eileen("coffee at ten") };
        state.layout.corner = Corner::BottomRight;
        state
    };
    let mut session = showing(&reads("One file"));
    let before = find(&session, &HudInput::RunHeardLine { turn: TurnId::from_parts(1, 1) });
    show(&mut session, &reads("One file\n\nand one more"), 1_000);
    let place = find(&session, &close);
    assert!((place.1 - before.1).abs() < 40, "{place:?} is on it, or by it: {before:?}");
    assert_eq!(click(&mut session, place, 1_100), None);
    assert_eq!(click(&mut session, place, 1_700), Some(close));
}

/// For each kind of panel: one, the same one with other content, and another of its kind when it
/// says what it is about.
fn panels() -> Vec<[Option<Value>; 3]> {
    let [job, other_job] = [1, 2].map(|part| JobId::from_parts(part, 1));
    let image = BlobRef::from_digest([1; 32]);
    let [first, second] = ["prop_00000000010000000000000001", "prop_00000000010000000000000002"];
    let [route, other_route] =
        ["route_00000000010000000000000001", "route_00000000010000000000000002"];
    let confirm = |id: u64, question: &str| json!({"confirm": {"image": null, "question": question, "options": ["Yes"], "id": id}});
    let sheet = |id: u64, label: &str| json!({"contact_sheet": {"items": [{"image": image, "label": label}], "id": id}});
    let diff = |job: JobId, stat: &str| json!({"diff": {"job": job, "stat": stat, "tests": ""}});
    let settings = |proposal: &str, sentence: &str| {
        json!({"settings":
            {"proposal": proposal, "diff": [], "confirm_sentence": sentence, "needs_yes": true}})
    };
    let draft = |skill: &str, text: &str| json!({"draft_review": {"skill": skill, "text": text, "held_lines": []}});
    let route_proposal = |proposal: &str, note: &str| {
        json!({"route_proposal": {
            "proposal": proposal, "app": "Resolve", "kind": "app_mcp", "server": "resolve-mcp",
            "publisher": null, "from_app_vendor": false, "verified": false, "package": null,
            "source_url": "", "note": note}})
    };
    let error = |id: u64, sentence: &str| json!({"error": {"id": id, "sentence": sentence, "fix_label": null}});
    let asks = |id: u64, question: &str| json!({"session_question": {"id": id, "repo": null, "question": question}});
    let about =
        |channel: &str| json!({"about": {"version": "0.1.0", "channel": channel, "credits": []}});
    let voices = |id: u64, voices: &[&str]| json!({"voice_picker": {"id": id, "voices": voices, "samples": []}});
    let lines = |kind: &str, lines: &[&str]| json!({kind: {"lines": lines}});
    let preview = |count: u32| json!({"scenario_preview": {"files": [], "redactions": count}});
    let machine = |summary: &str| {
        json!({"machine": {"summary": summary, "class": "tight", "choices": [], "staged": [],
            "paused": [], "facts": [], "endpoints": [], "benches": []}})
    };
    let kinds = [
        (
            json!({"markdown": "Three"}),
            json!({"markdown": "Three files"}),
            Some(json!({"markdown": "Two"})),
        ),
        (lines("learned", &["a"]), lines("learned", &["b"]), None),
        (lines("facts", &["a"]), lines("facts", &["b"]), None),
        (preview(1), preview(2), None),
        (confirm(1, "a"), confirm(1, "b"), Some(confirm(2, "a"))),
        (sheet(1, "a"), sheet(1, "b"), Some(sheet(2, "a"))),
        (diff(job, "a"), diff(job, "b"), Some(diff(other_job, "a"))),
        (settings(first, "a"), settings(first, "b"), Some(settings(second, "a"))),
        (draft("open", "a"), draft("open", "b"), Some(draft("close", "a"))),
        (
            route_proposal(route, "a"),
            route_proposal(route, "b"),
            Some(route_proposal(other_route, "a")),
        ),
        (voices(1, &["a"]), voices(1, &["b"]), Some(voices(2, &["a"]))),
        (error(1, "a"), error(1, "b"), Some(error(2, "a"))),
        (about("a"), about("b"), None),
        (asks(1, "a"), asks(1, "b"), Some(asks(2, "a"))),
        (machine("a"), machine("b"), None),
    ];
    kinds.into_iter().map(|(seen, same, other)| [Some(seen), Some(same), other]).collect()
}

#[test]
fn each_kind_of_panel_is_the_same_while_it_is_about_the_same_thing() {
    let read = |panel: &Value| serde_json::from_value::<HudPanel>(panel.clone()).unwrap();
    let name = |panel: &Value| panel.as_object().unwrap().keys().next().unwrap().clone();
    let mut kinds = BTreeSet::new();
    let mut last = None;
    for [seen, same, other] in panels() {
        let seen = seen.unwrap();
        kinds.insert(name(&seen));
        let is_same = |now: &HudPanel| same_panel(Some(&read(&seen)), Some(now));
        assert!(is_same(&read(&same.unwrap())), "{seen}");
        assert!(other.is_none_or(|other| !is_same(&read(&other))), "{seen}");
        assert!(last.is_none_or(|last| !is_same(&last)), "another kind than {seen}");
        assert!(!same_panel(Some(&read(&seen)), None) && !same_panel(None, Some(&read(&seen))));
        last = Some(read(&seen));
    }
    let contract = catalogue().modules["hud"]["HudPanel"]["oneOf"].clone();
    let all = contract.as_array().unwrap().iter().map(|kind| kind["required"][0].clone());
    assert_eq!(kinds, all.map(|kind| kind.as_str().unwrap().to_owned()).collect());
}
