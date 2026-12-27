use std::collections::BTreeMap;

use serde_json::json;

use super::{ResolvedModels, SessionToken};

#[test]
fn a_token_compares_by_its_whole_text_and_never_shows_it() {
    let token = SessionToken::new("c0ffee-01".to_owned());
    assert_eq!(token, SessionToken::new("c0ffee-01".to_owned()), "the same text");
    assert_ne!(token, SessionToken::new("c0ffee-02".to_owned()), "one byte differs");
    assert_ne!(token, SessionToken::new("c0ffee-0".to_owned()), "a prefix");
    assert_ne!(token, SessionToken::new("c0ffee-011".to_owned()), "a longer token");
    assert_eq!(token.expose(), "c0ffee-01", "the deliberate accessor");
    assert_eq!(format!("{token:?}"), "SessionToken([hidden])", "Debug hides it");
    assert_eq!(serde_json::to_value(&token).unwrap(), "c0ffee-01", "the wire form");
}

#[test]
fn resolved_models_have_the_file_s_form_and_refuse_unknown_fields() {
    let resolved = ResolvedModels {
        cli_version: "2.1.316".to_owned(),
        models: BTreeMap::from([
            ("haiku".to_owned(), "claude-haiku-5-5".to_owned()),
            ("sonnet".to_owned(), "claude-sonnet-5-5".to_owned()),
        ]),
    };
    let text = json!({
        "cli_version": "2.1.316",
        "models": { "haiku": "claude-haiku-5-5", "sonnet": "claude-sonnet-5-5" },
    });
    assert_eq!(serde_json::to_value(&resolved).unwrap(), text, "the file's form");
    assert_eq!(serde_json::from_value::<ResolvedModels>(text).unwrap(), resolved, "read back");
    let extra = json!({ "cli_version": "2.1.316", "models": {}, "route": "claude" });
    assert!(serde_json::from_value::<ResolvedModels>(extra).is_err(), "an unknown field");
    let missing = json!({ "models": {} });
    assert!(serde_json::from_value::<ResolvedModels>(missing).is_err(), "no CLI version");
}
