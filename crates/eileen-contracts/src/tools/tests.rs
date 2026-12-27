use super::{
    ResultBudget, SESSION_FILE_FORMAT, SESSION_FILE_MAX_BYTES, SessionFile, SessionFileError,
};
use crate::core_io::Content;
use crate::harness::SessionToken;
use crate::ids::Untrusted;

fn text(text: &str) -> Content {
    Content::Text(Untrusted::new(text.to_owned()))
}

/// Claude Code spills a result over 25,000 tokens or about 50,000 characters, so no budget may
/// let one through that holds 20,000 characters outside ASCII or 40,000 in it.
#[test]
fn no_budget_passes_what_claude_code_would_spill() {
    for tokens in [0, 20_001, u16::MAX] {
        assert_eq!(ResultBudget::new(tokens), None, "{tokens}");
        assert!(serde_json::from_str::<ResultBudget>(&tokens.to_string()).is_err(), "{tokens}");
    }
    let most = ResultBudget::new(20_000).unwrap();
    assert_eq!(most, ResultBudget::MAX);
    assert_eq!(serde_json::from_str::<ResultBudget>("20000").unwrap(), most);
    for (letter, longest) in [("a", 40_000), ("\u{e9}", 20_000), ("\u{1f600}", 20_000)] {
        assert!(most.holds(&[text(&letter.repeat(longest))]), "{longest} of {letter}");
        assert!(!most.holds(&[text(&letter.repeat(longest + 1))]), "one more {letter}");
    }
}

#[test]
fn every_text_block_counts_and_no_image_does() {
    let image = Content::Image { mime: "image/png".to_owned(), base64: "A".repeat(90_000) };
    let three = [text("abcd"), image, text("\u{e9}")];
    assert_eq!(ResultBudget::spent(&three), 3, "two tokens, none and one");
    assert!(ResultBudget::new(3).unwrap().holds(&three));
    assert!(!ResultBudget::new(2).unwrap().holds(&three));
    assert_eq!(ResultBudget::count("abc"), 2, "half a token counts whole");
    assert_eq!(ResultBudget::count(""), 0);
}

/// The token of the session files here, which no error and no `Debug` may show.
const TOKEN: &str = "9f86d081884c7d65";

/// A session file with `rest` in place of the end of its fields.
fn session_file(rest: &str) -> String {
    format!(r#"{{"format":1,"pipe":"eileen-dispatch-owner","pid":4242{rest}"#)
}

/// The whole of what a run writes.
fn whole() -> String {
    session_file(&format!(r#","token":"{TOKEN}"}}"#))
}

#[test]
fn a_session_file_reads_as_written_and_its_debug_hides_the_token() {
    let file = SessionFile::read(whole().as_bytes()).unwrap();
    let written = SessionFile {
        format: SESSION_FILE_FORMAT,
        pipe: "eileen-dispatch-owner".to_owned(),
        pid: 4242,
        token: SessionToken::new(TOKEN.to_owned()),
    };
    assert_eq!(file, written);
    let shown = format!("{file:?}");
    assert!(shown.contains("4242") && !shown.contains(TOKEN), "{shown}");
}

/// A later build may add a field within a format, and an older shim still finds Eileen.
#[test]
fn a_session_file_may_hold_fields_this_build_does_not_know() {
    let more = session_file(&format!(r#","since":[1,{{"a":null}}],"token":"{TOKEN}"}}"#));
    assert_eq!(SessionFile::read(more.as_bytes()), SessionFile::read(whole().as_bytes()));
    assert!(SessionFile::read(more.as_bytes()).is_ok());
}

/// Another format is named, whatever else the file holds, so the reason is clear.
#[test]
fn a_session_file_of_another_format_is_refused_with_its_number() {
    let newest = format!(r#"{{"pipe":"p","format":{},"pid":1,"token":"t"}}"#, u64::MAX);
    for (text, format) in [
        (r#"{"format":2}"#, 2),
        (r#"{"format":0,"pipe":7}"#, 0),
        (whole().replace(r#""format":1"#, r#""format":65537"#).as_str(), 65_537),
        (newest.as_str(), u64::MAX),
    ] {
        assert_eq!(SessionFile::read(text.as_bytes()), Err(SessionFileError::Format(format)));
    }
    let said = SessionFileError::Format(2).to_string();
    assert!(said.contains("is of format 2") && said.contains("only format 1"), "{said}");
}

/// 1 KiB, as BUILD.md section 3.3.9 has it.
#[test]
fn a_session_file_is_read_up_to_its_bound_and_no_further() {
    let longest = format!("{:<1024}", whole());
    assert_eq!(longest.len(), SESSION_FILE_MAX_BYTES);
    assert!(SessionFile::read(longest.as_bytes()).is_ok());
    let longer = format!("{longest} ");
    assert_eq!(SessionFile::read(longer.as_bytes()), Err(SessionFileError::TooLong));
}

#[test]
fn what_is_no_session_file_is_refused_and_not_quoted() {
    let token = format!(r#","token":"{TOKEN}""#);
    for text in [
        String::new(),
        "null".to_owned(),
        "{}".to_owned(),
        TOKEN.to_owned(),
        // Cut short, with no token, with two, or with one that is no text.
        session_file(&token),
        session_file("}"),
        session_file(&format!("{token}{token}}}")),
        session_file(r#","token":7}"#),
        // Two formats, a format or a process id that is no whole number, and an id too large.
        session_file(&format!(r#"{token},"format":2}}"#)),
        whole().replace(r#""format":1"#, r#""format":"1""#),
        whole().replace(r#""format":1"#, r#""format":-1"#),
        whole().replace("4242", "4242.5"),
        whole().replace("4242", "4294967296"),
        // More after it.
        format!("{}{}", whole(), whole()),
    ] {
        let refused = SessionFile::read(text.as_bytes());
        assert_eq!(refused, Err(SessionFileError::Damaged), "{text}");
    }
    let not_text = [whole().as_bytes(), b"\xff"].concat();
    assert_eq!(SessionFile::read(&not_text), Err(SessionFileError::Damaged));
    assert!(!SessionFileError::Damaged.to_string().contains(TOKEN));
}
