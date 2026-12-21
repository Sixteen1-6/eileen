use super::ResultBudget;
use crate::core_io::Content;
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
