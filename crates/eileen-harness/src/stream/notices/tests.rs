use eileen_trace::Redactor;
use serde_json::{Value, json};

use super::{Compaction, CompactionTrigger, LoadError, MAX_LOAD_ERRORS};
use crate::stream::{Line, parse, worker_events};

/// The documented shapes (the Agent SDK's `SDKCompactBoundaryMessage` and `SDKSystemMessage`, read
/// 2026-12-23), until a recorded run replaces them.
#[test]
fn a_compaction_is_typed_even_without_its_numbers_and_gives_no_event() {
    let read = |line: &str| {
        let parsed = parse(line.as_bytes(), &Redactor::new());
        assert!(worker_events(parsed.clone()).is_empty(), "the driver logs it");
        let Line::Compacted(compaction) = parsed else { panic!("{parsed:?}") };
        compaction
    };
    assert_eq!(
        read(
            r#"{"type":"system","subtype":"compact_boundary","uuid":"u","session_id":"s","compact_metadata":{"trigger":"auto","pre_tokens":155000,"post_tokens":9000}}"#
        ),
        Compaction {
            trigger: CompactionTrigger::Auto,
            pre_tokens: Some(155_000),
            post_tokens: Some(9_000)
        }
    );
    let none =
        Compaction { trigger: CompactionTrigger::Unknown, pre_tokens: None, post_tokens: None };
    assert_eq!(read(r#"{"type":"system","subtype":"compact_boundary"}"#), none);
    let odd = r#"{"type":"system","subtype":"compact_boundary","compact_metadata":{"trigger":"C:\\x","pre_tokens":-1}}"#;
    assert_eq!(read(odd), none, "no text of the CLI's is kept");
}

#[test]
fn an_init_names_what_the_cli_did_not_load_without_its_messages() {
    let errors = |extra: Value| {
        let mut line =
            json!({"type": "system", "subtype": "init", "session_id": "s", "model": "m"});
        line.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        let parsed = parse(line.to_string().as_bytes(), &Redactor::new());
        let Line::Init(init) = parsed else { panic!("{parsed:?}") };
        init.load_errors
    };
    assert_eq!(errors(json!({})), [], "the keys are left out when nothing failed");
    let failed = errors(json!({
        "plugin_errors": [{"plugin": "eileen-learned@inline", "type": "manifest-invalid",
                           "message": "bad /Users/someone/plugin.json", "path": "/Users/someone"}],
        "mcp_server_errors": [{"name": "/Users/someone/x", "type": "two words", "message": "m"}, 7],
    }));
    let error = |part, name: &str, kind: &str| LoadError {
        part,
        name: name.to_owned(),
        kind: kind.to_owned(),
    };
    assert_eq!(
        failed,
        [
            error("plugin", "eileen-learned@inline", "manifest-invalid"),
            error("mcp_server", "unreadable", "unreadable"),
            error("mcp_server", "unreadable", "unreadable"),
        ]
    );
    let many = errors(json!({
        "plugin_errors": vec![json!({"plugin": "p", "type": "t"}); 100],
        "mcp_server_errors": [{"name": "eileen", "type": "invalid-config"}],
    }));
    assert_eq!(many.len(), MAX_LOAD_ERRORS + 1, "bounded, and no list hides the other");
}
