use eileen_contracts::jobs::Tier;
use eileen_core::tiers::Wiped;
use proptest::prelude::*;
use serde_json::{Map, json};

use super::*;

/// Tools with parts of their own, and others.
const TOOLS: &[&str] =
    &["Bash", "Write", "Edit", "WebFetch", "Read", "Grep", "PowerShell", "mcp__other__tool"];

/// The fields that inputs of tools have.
const FIELDS: &str = "file_path pages offset limit allow_large pattern path glob type output_mode \
     -A -B -C context head_limit -i -n multiline old_string new_string replace_all content command \
     description timeout run_in_background dangerouslyDisableSandbox url prompt query mode \
     allowed_domains blocked_domains";

fn reason(why: Why, about: &str) -> Reason {
    Reason { why, about: Untrusted::new(Personal::new(about.to_owned())) }
}

/// The input that a call of `tool` must have had, from what a person reads of it.
fn rebuilt(tool: &str, shown: &[WantText]) -> Value {
    let json = |part: &WantText| serde_json::from_str::<Value>(part.text.get()).unwrap();
    if let [whole] = shown
        && whole.what.get() == INPUT
    {
        return json(whole);
    }
    let (_, named) = PARTS.iter().find(|(of, _)| *of == tool).expect("only these have parts");
    let mut fields = Map::new();
    for part in shown {
        if part.what.get() == REST {
            let Value::Object(rest) = json(part) else { panic!("{part:?}") };
            for (field, value) in rest {
                assert_eq!(fields.insert(field, value), None, "it is shown twice");
            }
            continue;
        }
        let (field, _) = named.iter().find(|(_, what)| what == part.what.get()).unwrap();
        let text = part.text.get();
        let value = if *field == REPLACE_ALL { json!(text == "yes") } else { json!(text) };
        fields.insert((*field).to_owned(), value);
    }
    Value::Object(fields)
}

fn any_value() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::from),
        any::<i64>().prop_map(Value::from),
        ".{0,8}".prop_map(Value::from),
    ];
    leaf.prop_recursive(2, 8, 3, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..3).prop_map(Value::from),
            prop::collection::btree_map(".{0,6}", inner, 0..3)
                .prop_map(|fields| Value::Object(fields.into_iter().collect())),
        ]
    })
}

/// Mostly inputs that a tool may have, or nearly.
fn any_input() -> impl Strategy<Value = Value> {
    let known: Vec<_> = FIELDS.split_whitespace().map(str::to_owned).collect();
    let field = prop_oneof![6 => prop::sample::select(known), 1 => ".{0,6}"];
    let value = prop_oneof![
        4 => ".{0,12}".prop_map(Value::from),
        1 => any::<bool>().prop_map(Value::from),
        1 => any_value(),
    ];
    let fields = prop::collection::btree_map(field, value, 0..12);
    prop_oneof![
        9 => fields.prop_map(|fields| Value::Object(fields.into_iter().collect())),
        1 => any_value(),
    ]
}

proptest! {
    #[test]
    fn what_a_person_reads_is_the_whole_input(
        tool in prop::sample::select(TOOLS),
        input in any_input(),
    ) {
        let shown = shows(tool, &input);
        prop_assert!(!shown.is_empty() && shown.len() <= MAX_WANT_ITEMS);
        prop_assert_eq!(rebuilt(tool, &shown), input);
    }
}

#[test]
fn the_main_parts_of_a_call_have_names_and_stand_in_the_order_to_read_them() {
    let cases = [
        ("Bash", json!({"description": "Lists", "command": "ls"}), {
            vec![("command", "ls"), ("the agent says", "Lists")]
        }),
        ("PowerShell", json!({"description": "Lists", "command": "ls"}), {
            vec![("command", "ls"), ("the agent says", "Lists")]
        }),
        ("Write", json!({"content": "a\nb", "file_path": "/a"}), {
            vec![("file", "/a"), ("content", "a\nb")]
        }),
        (
            "Edit",
            json!({"file_path": "/a", "old_string": "x", "new_string": "", "replace_all": true}),
            vec![("file", "/a"), ("old text", "x"), ("new text", ""), ("replace all", "yes")],
        ),
        ("WebFetch", json!({"url": "a.b", "prompt": "Why?", "offset": 3}), {
            vec![("address", "a.b"), ("question", "Why?"), ("other settings", r#"{"offset":3}"#)]
        }),
        ("Read", json!({"file_path": "/a"}), vec![("input", r#"{"file_path":"/a"}"#)]),
        // What is not as it should be is shown as it is.
        ("Bash", json!({"command": ["ls"]}), vec![("input", r#"{"command":["ls"]}"#)]),
        ("Write", json!({"file_path": "/a", "content": null}), {
            vec![("file", "/a"), ("other settings", r#"{"content":null}"#)]
        }),
        ("Bash", json!({}), vec![("input", "{}")]),
        ("Write", json!("text"), vec![("input", r#""text""#)]),
    ];
    for (tool, input, expected) in cases {
        let shown = shows(tool, &input);
        let shown: Vec<_> =
            shown.iter().map(|part| (&**part.what.get(), &**part.text.get())).collect();
        assert_eq!(shown, expected, "{tool} {input}");
    }
}

/// The home makes the sentence of the system's own window from a command, without what the agent
/// says of it. It knows both by these names, and may run another release of Eileen. With other names
/// that window would only say less, which no other test would show.
#[test]
fn the_home_finds_a_command_by_the_names_that_it_looks_for() {
    let input = json!({"command": "cargo test", "description": "Runs the tests"});
    let shown = shows("Bash", &input);
    let shown: Vec<_> = shown.iter().map(|part| (&**part.what.get(), &**part.text.get())).collect();
    assert_eq!(shown, [("command", "cargo test"), ("the agent says", "Runs the tests")]);
    // It has 14 columns for a name there, and breaks a longer one.
    let named = PARTS.iter().flat_map(|(_, named)| named.iter().map(|(_, what)| *what));
    let long: Vec<_> = named.chain([INPUT, REST]).filter(|what| what.len() > 14).collect();
    assert_eq!(long, Vec::<&str>::new());
}

/// So many reasons, each about another command.
fn many(count: usize) -> Vec<Reason> {
    (1..=count).map(|n| reason(Why::UnknownAmongOthers, &format!("tool{n}"))).collect()
}

fn verdict(reasons: Vec<Reason>, wipes: Option<Wipe>) -> Verdict {
    let (tier, reaches_eileen) = (Tier::Consequential, false);
    Verdict { tier, by_hand: false, private_read: false, reasons, wipes, reaches_eileen }
}

fn wipe(if_empty: bool, about: &str) -> Wipe {
    let about = Untrusted::new(Personal::new(about.to_owned()));
    Wipe { what: Wiped::Home, if_empty, about }
}

/// What a person is asked about a shell command of this `length`.
fn asks(
    length: usize,
    verdict: &Verdict,
    has_read: bool,
    under_mode: bool,
) -> Result<Want, &'static str> {
    let input = json!({ "command": "x".repeat(length) });
    let around = Around { folder: "/there", has_read, under_mode };
    want("Bash", &input, verdict, vec![WantNeed::Yes], around)
}

#[test]
fn a_request_has_all_reasons_or_nobody_is_asked() {
    // That it wipes something is one of them, and that the agent has read something.
    for (wipes, has_read) in [(false, false), (true, false), (false, true), (true, true)] {
        let most = MAX_WANT_ITEMS - usize::from(wipes) - usize::from(has_read);
        let wipes = wipes.then(|| wipe(false, "rm"));
        let asks = |count| asks(1, &verdict(many(count), wipes.clone()), has_read, false);
        let all = asks(most).unwrap().why;
        assert_eq!(all.len(), MAX_WANT_ITEMS);
        let about = |at: usize| all[at].about.clone();
        assert_eq!(about(0), Some(text(if wipes.is_some() { "rm" } else { "tool1" })));
        let last = all.len() - 1 - usize::from(has_read);
        assert_eq!(about(last), Some(text(&format!("tool{most}"))));
        assert_eq!(asks(most + 1), Err(TOO_MUCH));
    }
}

/// Nobody judges by its reasons there. Some are missing, so no person may see it after the mode.
#[test]
fn in_the_bypass_mode_a_call_can_have_more_reasons_and_is_for_the_mode_alone() {
    let input = json!({ "command": "x" });
    let around = Around { folder: "/there", has_read: false, under_mode: true };
    let asks = |count, needs| {
        let verdict = verdict(many(count), None);
        let want = want("Bash", &input, &verdict, needs, around)?;
        Ok((want.why.len(), want.needs, want.waits_s))
    };
    let (yes, bypass, finger) = (WantNeed::Yes, WantNeed::Bypass, WantNeed::Finger);
    let most = MAX_WANT_ITEMS;
    assert_eq!(asks(most, vec![yes]), Ok((most, vec![yes], ANSWER_WITHIN_S)));
    assert_eq!(asks(most + 1, vec![yes]), Ok((most, vec![bypass], MODE_WITHIN_S)));
    // A person does see what takes a finger there too, so it has to name them all.
    assert_eq!(asks(most, vec![finger]), Ok((most, vec![finger], ANSWER_WITHIN_S)));
    assert_eq!(asks(most + 1, vec![finger]), Err(TOO_MUCH));
    assert_eq!(asks(most + 1, vec![bypass, finger]), Err(TOO_MUCH));
}

#[test]
fn a_request_holds_as_much_as_the_contract_takes() {
    let around = r#"Bash{"command":""}"#.len();
    let most = MAX_WANT_BYTES - around;
    let verdict = verdict(many(1), None);
    for under_mode in [false, true] {
        assert!(asks(most, &verdict, false, under_mode).is_ok());
        assert_eq!(asks(most + 1, &verdict, false, under_mode), Err(TOO_LONG));
    }
}

/// The bypass mode is no yes, and a wipe takes the finger beside it.
#[test]
fn the_home_is_asked_for_all_that_a_call_takes() {
    let takes = [
        (Takes::Nothing, None),
        (Takes::Never, None),
        (Takes::Yes(Yes::Any), Some(vec![WantNeed::Yes])),
        (Takes::Yes(Yes::ByHand), Some(vec![WantNeed::Yes])),
        (Takes::Yes(Yes::Finger), Some(vec![WantNeed::Finger])),
        (Takes::Mode { finger: false }, Some(vec![WantNeed::Bypass])),
        (Takes::Mode { finger: true }, Some(vec![WantNeed::Bypass, WantNeed::Finger])),
    ];
    for (takes, expected) in takes {
        assert_eq!(needs(takes), expected, "{takes:?}");
    }
}

/// What a reason is about is quoted, so that it is no sentence of Eileen's.
#[test]
fn an_agent_reads_the_same_reasons_and_how_many_there_are_more() {
    let reasons = vec![reason(Why::PowerShell, ""), reason(Why::Network, "curl \"x\"\ny")];
    let read = "Eileen cannot read PowerShell. It uses the network: \"curl 'x'\\ny\".";
    assert_eq!(because(&verdict(reasons.clone(), None)), read);
    let wipes = "It deletes the home folder, a folder that holds it, or all that is in one of them";
    let sure = because(&verdict(reasons.clone(), Some(wipe(false, "rm -rf ~"))));
    assert_eq!(sure, format!("{wipes}: \"rm -rf ~\". {read}"));
    let by_accident = because(&verdict(reasons.clone(), Some(wipe(true, "rm -rf $X"))));
    assert!(by_accident.starts_with(wipes) && by_accident.ends_with(read), "{by_accident}");

    // That it reaches Eileen's files matters most, and is said once.
    let reaches = |reasons| Verdict { reaches_eileen: true, ..verdict(reasons, None) };
    assert_eq!(because(&reaches(reasons)), format!("It uses Eileen's own files. {read}"));
    let named = because(&reaches(vec![reason(Why::EileenData, "x")]));
    assert_eq!(named, "It uses Eileen's own files: \"x\".");

    let all = because(&verdict(many(MAX_WANT_ITEMS), None));
    let last = format!("Eileen does not know this one of its commands: \"tool{MAX_WANT_ITEMS}\".");
    assert!(all.ends_with(&last), "{all}");
    let more = because(&verdict(many(MAX_WANT_ITEMS + 2), None));
    assert_eq!(more, format!("{all} And 2 more."));
}
