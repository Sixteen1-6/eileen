//! What a text holds that nobody sees. The user agrees to a text by reading it, but an app or a
//! model reads its invisible characters as well: a package with a zero-width joiner in its name is
//! another package, and a row of variation selectors can spell out a whole message.

/// Whether `content` shows nothing: it has only spaces and characters that draw nothing by
/// themselves.
pub(super) fn blank(content: &str) -> bool {
    content.chars().all(|c| c.is_whitespace() || unseen(c).is_some())
}

/// Whether `content` has characters that nobody sees and that an app or a model still reads: one
/// that no script is written with, one with letters on both its sides that need none, spaces
/// aside, or more than two between the same two letters.
pub(super) fn hides(content: &str) -> bool {
    // Whether the last character that draws something can need an unseen one beside it, how many
    // came since, and whether one of those still waits for the next character to need it.
    let (mut before, mut row, mut waits) = (None, 0, false);
    for c in content.chars() {
        match unseen(c) {
            Some(Unseen::Hides) => return true,
            Some(kind) => {
                row += 1;
                waits |= kind == Unseen::Joins && before != Some(true);
            }
            None if c.is_whitespace() => {}
            None => {
                let needs = needs_unseen(c);
                if waits && !needs {
                    return true;
                }
                (before, row, waits) = (Some(needs), 0, false);
            }
        }
        if row > 2 {
            return true;
        }
    }
    waits && before.is_some()
}

/// A character that draws nothing by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Unseen {
    /// It joins, parts, shapes or orders the characters beside it, as emoji and several scripts
    /// need, though never more than two in a row.
    Joins,
    /// A space of a width of its own, which nobody tells from another one, or a braille one.
    Space,
    /// A control, or a mark that no app should show or send as part of a text.
    Hides,
}

/// What `c` is when it draws nothing by itself: a control character, or one that Unicode says may
/// be ignored in display (`Default_Ignorable_Code_Point`), or an annotation mark, or a mark for an
/// object that is not there, or an unusual space.
const fn unseen(c: char) -> Option<Unseen> {
    match c {
        '\n' | '\r' | '\t' => None,
        '\u{ad}'
        | '\u{34f}'
        | '\u{61c}'
        | '\u{180b}'..='\u{180f}'
        | '\u{200b}'..='\u{200f}'
        | '\u{2066}'
        | '\u{2068}'
        | '\u{2069}'
        | '\u{fe00}'..='\u{fe0f}'
        | '\u{e0100}'..='\u{e01ef}' => Some(Unseen::Joins),
        '\u{2000}'..='\u{200a}' | '\u{202f}' | '\u{205f}' | '\u{2800}' => Some(Unseen::Space),
        '\u{115f}'
        | '\u{1160}'
        | '\u{17b4}'
        | '\u{17b5}'
        | '\u{202a}'..='\u{202e}'
        | '\u{2060}'..='\u{206f}'
        | '\u{3164}'
        | '\u{feff}'
        | '\u{ffa0}'
        | '\u{fff0}'..='\u{fffc}'
        | '\u{1bca0}'..='\u{1bca3}'
        | '\u{1d173}'..='\u{1d17a}'
        | '\u{e0000}'..='\u{e0fff}' => Some(Unseen::Hides),
        c if c.is_control() => Some(Unseen::Hides),
        _ => None,
    }
}

/// Whether `c` is an emoji or of a script that is written with unseen characters. Latin, Greek,
/// Cyrillic and Armenian letters, digits and everyday punctuation need none.
const fn needs_unseen(c: char) -> bool {
    !matches!(c, '\0'..='\u{a8}' | '\u{aa}'..='\u{ad}' | '\u{af}'..='\u{58f}' | '\u{1e00}'..='\u{203b}')
}

#[cfg(test)]
mod tests {
    use eileen_contracts::desktop::sanitize;

    use super::*;

    #[test]
    fn nothing_that_the_hud_leaves_out_of_a_text_goes_unnoticed() {
        for c in char::MIN..=char::MAX {
            let dropped = sanitize(&c.to_string(), 1).get().is_empty();
            assert!(!dropped || hides(&format!("a{c}b")), "{c:?}");
            assert!(!dropped || blank(&c.to_string()), "{c:?}");
        }
    }

    #[test]
    fn emoji_and_scripts_keep_the_unseen_characters_that_they_need() {
        for text in [
            "an ordinary sentence, with a\ttab and\r\ntwo lines",
            "a family \u{1f469}\u{200d}\u{1f467} and a flag \u{1f3f3}\u{fe0f}\u{200d}\u{1f308}",
            "press 1\u{fe0f}\u{20e3} \u{a9}\u{fe0f} 2026",
            "\u{645}\u{6cc}\u{200c}\u{62e}\u{648}\u{627}\u{647}\u{645}",
            "PDF\u{200c}\u{647}\u{627}",
            "(PDF)\u{200e} \u{5d7}\u{5d3}\u{5e9}",
            "Reply to \u{2068}\u{5d3}\u{5e0}\u{5d4}\u{2069} in the chat",
            "\u{5e9}\u{200f}!",
            "\u{8fbb}\u{e0100}",
            "10\u{202f}000 \u{20ac} \u{ab}\u{202f}en tout\u{202f}\u{bb}",
            "\u{2800}\u{281e}\u{2801}\u{2809}\u{2800}\u{280a}",
        ] {
            assert!(!hides(text) && !blank(text), "{text:?}");
        }
    }

    #[test]
    fn an_unseen_character_that_no_letter_beside_it_needs_is_hidden() {
        for text in [
            "resolve\u{200d}-mcp",
            "resolve-mcp\u{200b}",
            "\u{200b}resolve-mcp",
            "resolve-mcp \u{200e} 1.2.0",
            "O\u{fe01}p\u{e0102}e\u{fe03}n it",
            "caf\u{e9}\u{fe01} \u{437}\u{200c}\u{430} \u{3b1}\u{200d}\u{3b2}",
            "Donau\u{ad}dampf\u{ad}schiff",
            "Reply to \u{2068}Dana\u{2069}",
            "\u{645}\u{200c}\u{200b}\u{200c}\u{645}",
            "\u{1f469}\u{fe01}\u{fe02} \u{fe03}",
            "go\u{2003} \u{2009}\u{2003}on",
            "go\u{2800}\u{2800}\u{2800}on",
            "a\u{1b}[8mb",
            "a\u{2062}b",
            "\u{645}\u{fffc}\u{645}",
            "\u{202a}C:\\Users",
            "\u{feff}a",
        ] {
            assert!(hides(text), "{text:?}");
        }
        assert!(!hides("\u{200b} \u{200d}"), "a text with nothing else says nothing");
    }
}
