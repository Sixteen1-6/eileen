//! The names the index gives apps: a desktop entry's `Name`, which any package, Flatpak or Snap
//! app, or the user can write, cleaned before the trait's `AppEntry` carries it as a plain
//! `String`, so that the name the HUD shows, a speech engine reads and the app-name scorer
//! matches reads the same to each, on one line and within a bound.
//!
//! [`clean`] takes the `Name` value the locales pick, its escapes resolved, and:
//!
//! - turns whitespace (Unicode's `White_Space`, which `char::is_whitespace` reads: the ASCII
//!   blanks, U+0085, U+00A0, U+1680, U+2000 to U+200A, U+2028, U+2029, U+202F, U+205F and
//!   U+3000) into spaces, each run one space and none at either end, so a name is one line;
//! - drops every other control character (general category Cc: U+0000 to U+001F and U+007F to
//!   U+009F);
//! - drops every format character (general category Cf, [`FORMAT`] as of Unicode 16.0), each of
//!   which changes how the text around it shows or reads, or hides text from a reader: the soft
//!   hyphen U+00AD; the direction marks U+061C, U+200E and U+200F, the embeddings and overrides
//!   U+202A to U+202E and the isolates U+2066 to U+2069; the zero width space U+200B, the word
//!   joiner and invisible operators U+2060 to U+2064 and the byte order mark U+FEFF; the
//!   deprecated shaping controls U+206A to U+206F; the signs that span the digits after them
//!   (U+0600 to U+0605, U+06DD, U+070F, U+0890, U+0891, U+08E2, U+110BD and U+110CD); the
//!   Mongolian vowel separator U+180E; the interlinear annotation marks U+FFF9 to U+FFFB; the
//!   Egyptian hieroglyph, shorthand and musical format controls (U+13430 to U+1343F, U+1BCA0 to
//!   U+1BCA3, U+1D173 to U+1D17A); and the tags U+E0001 and U+E0020 to U+E007F;
//! - but keeps the zero width non-joiner U+200C and joiner U+200D, Cf too, where they join:
//!   right between two characters that are neither ASCII, nor whitespace, nor a joiner, once the
//!   characters above are dropped, as in an emoji sequence, Persian's non-joiner or an Indic
//!   conjunct. No ASCII text needs one, so a joiner inside a Latin word, at an end, beside a
//!   space or beside another joiner joins nothing, and is dropped;
//! - and keeps at most [`MAX_NAME_CHARS`], 256 characters, cut at a character boundary, and
//!   drops the joiner or space a cut leaves at the end. A Windows app's display name holds 1 to
//!   256 characters (the app manifest's `uap:VisualElements`), so the trait's names have one
//!   bound on both OSes, and a name costs the index no more than that, however much of its
//!   1 MiB an entry gives it. It reads the value only until the name is full.
//!
//! A name nothing is left of is no name: its entry is not an application entry, so it does not
//! decide its desktop file ID, as an entry without a `Name` does not. What stays is every
//! letter, mark, number, punctuation mark and symbol, private-use characters, and those of other
//! categories that show nothing, such as the Hangul fillers (Lo), the combining grapheme joiner
//! U+034F and the variation selectors (Mn), which emoji need. The rule drops more than
//! `eileen_contracts::desktop::sanitize`, which keeps line breaks, tabs, the zero width space
//! and every joiner, for screen text.

/// The most characters a name keeps; the module's doc says why 256.
pub(crate) const MAX_NAME_CHARS: usize = 256;

/// Unicode's general category Cf (format), as of Unicode 16.0: inclusive ranges, in order.
const FORMAT: [(char, char); 21] = [
    ('\u{ad}', '\u{ad}'),       // soft hyphen
    ('\u{600}', '\u{605}'),     // Arabic signs that span the digits after them
    ('\u{61c}', '\u{61c}'),     // Arabic letter mark
    ('\u{6dd}', '\u{6dd}'),     // Arabic end of ayah
    ('\u{70f}', '\u{70f}'),     // Syriac abbreviation mark
    ('\u{890}', '\u{891}'),     // Arabic pound and piastre marks above
    ('\u{8e2}', '\u{8e2}'),     // Arabic disputed end of ayah
    ('\u{180e}', '\u{180e}'),   // Mongolian vowel separator
    ('\u{200b}', '\u{200f}'),   // zero width space, non-joiner and joiner; LRM, RLM
    ('\u{202a}', '\u{202e}'),   // embeddings, pop directional formatting, overrides
    ('\u{2060}', '\u{2064}'),   // word joiner, invisible operators
    ('\u{2066}', '\u{206f}'),   // isolates; deprecated shaping controls
    ('\u{feff}', '\u{feff}'),   // byte order mark
    ('\u{fff9}', '\u{fffb}'),   // interlinear annotation marks
    ('\u{110bd}', '\u{110bd}'), // Kaithi number sign
    ('\u{110cd}', '\u{110cd}'), // Kaithi number sign above
    ('\u{13430}', '\u{1343f}'), // Egyptian hieroglyph format controls
    ('\u{1bca0}', '\u{1bca3}'), // shorthand format controls
    ('\u{1d173}', '\u{1d17a}'), // musical symbol format controls
    ('\u{e0001}', '\u{e0001}'), // language tag
    ('\u{e0020}', '\u{e007f}'), // tags
];

/// What comes between the last character a name kept and the next one.
#[derive(Clone, Copy)]
enum Between {
    /// Nothing: the next character follows at once.
    Nothing,
    /// A run of whitespace, which becomes one space.
    Space,
    /// A joiner after a character that joins, kept if the next character joins too.
    Joiner(char),
}

/// `raw`, a `Name` value with its escapes resolved, cleaned by the module's rule; `None` when
/// nothing is left of it.
pub(crate) fn clean(raw: &str) -> Option<String> {
    let mut name = String::new();
    let mut kept = 0_usize;
    let mut between = Between::Nothing;
    // The character before, among those not dropped at once.
    let mut before: Option<char> = None;
    for c in raw.chars().filter(|&c| !dropped(c)) {
        if c.is_whitespace() {
            if kept > 0 {
                between = Between::Space;
            }
        } else if is_joiner(c) {
            between = match between {
                Between::Nothing if before.is_some_and(joins) => Between::Joiner(c),
                // A joiner after a joiner: neither joins anything. One after a character that does
                // not join joins nothing either.
                Between::Joiner(_) | Between::Nothing => Between::Nothing,
                Between::Space => Between::Space,
            };
        } else {
            let lead = match between {
                Between::Space => Some(' '),
                Between::Joiner(joiner) if joins(c) => Some(joiner),
                Between::Nothing | Between::Joiner(_) => None,
            };
            let needed = 1 + usize::from(lead.is_some());
            // A cut between `lead` and `c` would leave `lead` at the end, so both go.
            if kept + needed > MAX_NAME_CHARS {
                break;
            }
            name.extend(lead);
            name.push(c);
            kept += needed;
            between = Between::Nothing;
        }
        before = Some(c);
    }
    (kept > 0).then_some(name)
}

/// Whether `name` is what [`clean`] gives: not empty, at most [`MAX_NAME_CHARS`] characters,
/// no control character, no whitespace but single spaces inside it, and no format character
/// but a joiner between two characters that join.
pub(crate) fn is_clean(name: &str) -> bool {
    let chars: Vec<char> = name.chars().collect();
    let fits = !chars.is_empty() && chars.len() <= MAX_NAME_CHARS;
    fits && chars.iter().enumerate().all(|(at, &c)| {
        let before = at.checked_sub(1).and_then(|before| chars.get(before)).copied();
        let after = chars.get(at + 1).copied();
        if c.is_whitespace() {
            let word = |side: Option<char>| side.is_some_and(|side| side != ' ');
            c == ' ' && word(before) && word(after)
        } else if is_format(c) {
            is_joiner(c) && before.is_some_and(joins) && after.is_some_and(joins)
        } else {
            !c.is_control()
        }
    })
}

/// Whether `c` is a format character, general category Cf ([`FORMAT`]).
pub(crate) fn is_format(c: char) -> bool {
    !c.is_ascii() && FORMAT.iter().any(|&(low, high)| (low..=high).contains(&c))
}

/// Whether [`clean`] drops `c` before it looks at whitespace and joiners: a control character
/// that is not whitespace, or a format character that is not a joiner.
fn dropped(c: char) -> bool {
    (c.is_control() && !c.is_whitespace()) || (is_format(c) && !is_joiner(c))
}

/// The zero width non-joiner and joiner.
const fn is_joiner(c: char) -> bool {
    matches!(c, '\u{200c}' | '\u{200d}')
}

/// Whether `c` may stand on either side of a joiner that stays: neither ASCII, nor whitespace,
/// nor a joiner. Controls and the other format characters are dropped before it is asked.
const fn joins(c: char) -> bool {
    !c.is_ascii() && !c.is_whitespace() && !is_joiner(c)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use proptest::sample::Index;
    use proptest::string::string_regex;

    use super::{FORMAT, MAX_NAME_CHARS, clean, is_clean, is_format};

    /// A woman, the zero width joiner and a laptop: the emoji "woman technologist".
    const TECHNOLOGIST: &str = "\u{1f469}\u{200d}\u{1f4bb}";

    #[test]
    fn bidirectional_controls_and_the_other_format_characters_are_dropped() {
        let clean = |raw: &str| clean(raw).unwrap();
        assert_eq!(clean("Text\u{202e} Editor\u{200f}"), "Text Editor", "an override, a mark");
        assert_eq!(clean("\u{2066}Files\u{2069}\u{61c}"), "Files", "an isolate, ALM");
        assert_eq!(clean("Fire\u{200b}fox\u{feff}\u{ad}"), "Firefox", "ZWSP, BOM, soft hyphen");
        assert_eq!(clean("ok\u{e0001}\u{e0041}\u{e007f}!"), "ok!", "the tags");
        assert_eq!(clean("a\u{2060}b\u{2064}c\u{206a}d\u{fff9}e"), "abcde", "invisible controls");
    }

    #[test]
    fn the_format_ranges_hold_unicode_16s_170_format_characters_and_nothing_beside_them() {
        // Unicode 16.0's DerivedGeneralCategory.txt counts 170 code points in Cf: a range one too
        // long or too short changes the count, and one moved drops a character beside it, none
        // of which is a control or a format character. The property tests below also compare
        // the ranges with Cf as regex-syntax, which proptest's patterns use, has it.
        let mut count = 0;
        for (low, high) in FORMAT {
            for c in (low..=high).filter(|&c| !matches!(c, '\u{200c}' | '\u{200d}')) {
                assert_eq!(
                    clean(&format!("a{c}b")).as_deref(),
                    Some("ab"),
                    "U+{:04X}",
                    u32::from(c)
                );
            }
            count += u32::from(high) - u32::from(low) + 1;
            let beside = [u32::from(low) - 1, u32::from(high) + 1];
            for c in beside.into_iter().filter_map(char::from_u32) {
                let around = format!("a{c}b");
                let want = if c.is_whitespace() { "a b".to_owned() } else { around.clone() };
                assert_eq!(clean(&around), Some(want), "U+{:04X}", u32::from(c));
            }
        }
        assert_eq!(count, 170, "Cf, as of Unicode 16.0");
    }

    #[test]
    fn controls_are_dropped_and_whitespace_is_one_space_inside_the_name() {
        let raw = " \tText\t\tEditor\n\r\u{85}\u{2028}x\u{7}\u{1b}[0m\u{9f}\u{a0}\u{3000}y ";
        assert_eq!(clean(raw).as_deref(), Some("Text Editor x[0m y"), "one line");
    }

    #[test]
    fn a_joiner_stays_only_where_it_joins() {
        let clean = |raw: &str| clean(raw).unwrap();
        let terminal = format!("{TECHNOLOGIST} Terminal");
        assert_eq!(clean(&terminal), terminal, "an emoji sequence");
        let persian = "\u{645}\u{6cc}\u{200c}\u{62e}\u{648}\u{627}\u{647}\u{645}";
        assert_eq!(clean(persian), persian, "Persian's non-joiner");
        let conjunct = "\u{915}\u{94d}\u{200d}\u{937}";
        assert_eq!(clean(conjunct), conjunct, "a joiner after a virama");
        assert_eq!(clean("Fire\u{200d}fox\u{200c}"), "Firefox", "in a Latin word, at the end");
        assert_eq!(clean("\u{200d}\u{1f469}"), "\u{1f469}", "at the start");
        let apart = "\u{1f469}\u{200d} \u{1f4bb}";
        assert_eq!(clean(apart), "\u{1f469} \u{1f4bb}", "beside a space");
        let twice = "\u{1f469}\u{200d}\u{200c}\u{1f4bb}";
        assert_eq!(clean(twice), "\u{1f469}\u{1f4bb}", "beside another joiner");
        let hidden = "\u{1f469}\u{200d}\u{202e}\u{1f4bb}";
        assert_eq!(clean(hidden), TECHNOLOGIST, "once the override between is dropped");
        assert!(is_format('\u{200c}') && is_format('\u{200d}'), "both are format characters");
        assert!(!is_clean("Fire\u{200d}fox") && is_clean(TECHNOLOGIST), "as a clean name holds");
    }

    #[test]
    fn a_name_nothing_is_left_of_is_no_name() {
        for raw in ["", "   ", "\n\t", "\u{202e}\u{2066}\u{feff}", "\u{200d}", "\u{200c} \u{200d}"]
        {
            assert_eq!(clean(raw), None, "{raw:?}");
        }
    }

    #[test]
    fn a_name_keeps_256_characters_and_no_joiner_or_space_a_cut_leaves() {
        let east = clean(&"\u{6771}".repeat(300)).unwrap();
        assert_eq!((east.chars().count(), east.len()), (256, 768), "characters, not bytes");
        let spaced = format!("{} b", "a".repeat(255));
        assert_eq!(clean(&spaced), Some("a".repeat(255)), "the space the cut leaves goes");
        let joined = format!("{}{TECHNOLOGIST}", "x".repeat(254));
        let woman = format!("{}\u{1f469}", "x".repeat(254));
        assert_eq!(clean(&joined), Some(woman), "and so does the joiner");
        let fits = format!("{}{TECHNOLOGIST}", "x".repeat(253));
        assert_eq!(clean(&fits).as_deref(), Some(fits.as_str()), "a sequence that fits stays");
        let huge = "a".repeat(1 << 20);
        assert_eq!(clean(&huge).map(|name| name.len()), Some(MAX_NAME_CHARS), "a mebibyte's");
    }

    /// A name, often made of what the rule changes: Latin, Devanagari and Persian letters, an
    /// emoji pair, joiners, spaces and line breaks, an override and an isolate, and any control
    /// or format character; sometimes mostly letters, spaces and joiners, long enough to be cut;
    /// sometimes anything.
    fn name() -> impl Strategy<Value = String> {
        let parts = "a-z\u{915}\u{94d}\u{937}\u{645}\u{6cc}\u{1f469}\u{1f4bb} \t\n\u{85}\u{a0}\
                     \u{2028}\u{200c}\u{200d}\u{202e}\u{2066}\\p{Cc}\\p{Cf}";
        let short = string_regex(&format!("[{parts}]{{0,24}}")).unwrap();
        let long = string_regex("[a-z\u{6771}\u{1f469}\u{1f4bb} \u{a0}\u{200d}\u{202e}]{250,270}");
        let long = long.unwrap();
        prop_oneof![short, long, any::<String>()]
    }

    /// One character no rule changes: of no category but Cc and Cf, and not whitespace.
    fn kept() -> impl Strategy<Value = String> {
        prop_oneof!["[a-z]", "[^\\p{Cc}\\p{Cf}\\s]"]
    }

    /// A name's characters but spaces and joiners.
    fn shown(text: &str) -> String {
        text.chars().filter(|&c| !c.is_whitespace() && !c.is_control() && !is_format(c)).collect()
    }

    proptest! {
        #[test]
        fn a_name_cleans_to_a_clean_line_that_keeps_what_shows(raw in name()) {
            let Some(name) = clean(&raw) else {
                prop_assert_eq!(shown(&raw), "", "nothing shown was dropped");
                return Ok(());
            };
            prop_assert!(is_clean(&name), "{:?} from {:?}", name, raw);
            prop_assert_eq!(clean(&name), Some(name.clone()), "cleaning it again changes nothing");
            prop_assert!(shown(&raw).starts_with(&shown(&name)), "{:?} from {:?}", name, raw);
            if name.chars().count() < MAX_NAME_CHARS - 1 {
                prop_assert_eq!(shown(&name), shown(&raw), "uncut, it keeps all that shows");
            }
        }

        #[test]
        fn a_dropped_character_changes_nothing_wherever_it_stands(
            raw in name(),
            dropped in "[[\\p{Cc}\\p{Cf}]--[\\s\\x{200c}\\x{200d}]]",
            at in any::<Index>(),
        ) {
            let mut chars: Vec<char> = raw.chars().collect();
            let dropped = dropped.chars().next().unwrap();
            chars.insert(at.index(chars.len() + 1), dropped);
            let with: String = chars.into_iter().collect();
            prop_assert_eq!(clean(&with), clean(&raw), "{:?}", dropped);
        }

        #[test]
        fn a_character_of_any_other_category_stays(c in kept(), space in "\\s") {
            let around = format!("a{c}b");
            prop_assert_eq!(clean(&around), Some(around.clone()));
            let spaced = clean(&format!("a{space}b"));
            prop_assert_eq!(spaced.as_deref(), Some("a b"));
        }

        #[test]
        fn a_joiner_stays_only_between_two_characters_outside_ascii(
            left in kept(),
            right in kept(),
            joiner in "[\\x{200c}\\x{200d}]",
        ) {
            let joined = format!("{left}{joiner}{right}");
            let joins = !left.is_ascii() && !right.is_ascii();
            let want = if joins { joined.clone() } else { format!("{left}{right}") };
            prop_assert_eq!(clean(&joined), Some(want));
        }
    }
}
