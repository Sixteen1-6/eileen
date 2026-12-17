//! The names the index gives apps: a desktop entry's `Name`, which any package, Flatpak or Snap
//! app, or the user can write, cleaned before the trait's `AppEntry` carries it as a plain
//! `String`, so that the name the HUD shows, a speech engine reads and the app-name scorer
//! matches reads the same to each, on one line and within a bound.
//!
//! [`clean`] reads the `Name` value the locales pick, resolving its escapes as it goes, and:
//!
//! - turns whitespace (Unicode's `White_Space`, which `char::is_whitespace` reads: the ASCII
//!   blanks, U+0085, U+00A0, U+1680, U+2000 to U+200A, U+2028, U+2029, U+202F, U+205F and
//!   U+3000) and the braille blank U+2800, which shows as one, into spaces, each run one space
//!   and none at either end, so a name is one line;
//! - drops every other control character (general category Cc: U+0000 to U+001F and U+007F to
//!   U+009F);
//! - drops every format character (general category Cf, [`FORMAT`]), each of which changes how
//!   the text around it shows or reads, or hides text from a reader: the soft hyphen U+00AD;
//!   the direction marks U+061C, U+200E and U+200F, the embeddings and overrides U+202A to
//!   U+202E and the isolates U+2066 to U+2069; the zero width space U+200B, the word joiner
//!   and invisible operators U+2060 to U+2064 and the byte order mark U+FEFF; the deprecated
//!   shaping controls U+206A to U+206F; the signs that span the digits after them (U+0600 to
//!   U+0605, U+06DD, U+070F, U+0890, U+0891, U+08E2, U+110BD and U+110CD); the Mongolian vowel
//!   separator U+180E; the interlinear annotation marks U+FFF9 to U+FFFB; the Egyptian
//!   hieroglyph, shorthand and musical format controls (U+13430 to U+1343F, U+1BCA0 to
//!   U+1BCA3, U+1D173 to U+1D17A); and the tags U+E0001 and U+E0020 to U+E007F;
//! - drops every other default ignorable code point ([`IGNORABLE`]), which a renderer shows
//!   nothing for: the Hangul fillers U+115F, U+1160, U+3164 and U+FFA0, the combining grapheme
//!   joiner U+034F, the Khmer inherent vowels U+17B4 and U+17B5, and the unassigned ones;
//! - but keeps a variation selector ([`VARIATION_SELECTORS`]) right after a character outside
//!   ASCII that the name keeps, one at most, so an emoji keeps its colour form and an ideograph
//!   its variant, and no run of them hides text in a name;
//! - and keeps the zero width non-joiner U+200C and joiner U+200D, Cf too, only where Unicode
//!   gives them a job, between two characters the name keeps, the second outside ASCII: either
//!   joiner after a virama ([`VIRAMAS`]), for a conjunct's form, and the non-joiner between two
//!   characters of a script whose letters join ([`JOINING_SCRIPTS`]), as RFC 5892's rules for
//!   the joiners have them; and the joiner of an emoji sequence, after a pictograph
//!   ([`PICTOGRAPHS`]), an emoji modifier or U+FE0F after a pictograph, and before a pictograph
//!   (UAX #29's rule GB11). Anywhere else, as inside a Latin, Cyrillic or Chinese word, at an
//!   end, beside a space or beside another joiner, a joiner joins nothing, and is dropped;
//! - and keeps at most [`MAX_NAME_CHARS`], 256 characters, cut at a character boundary, and
//!   drops the joiner or space a cut leaves at the end. A Windows app's display name holds 1 to
//!   256 characters (the app manifest's `uap:VisualElements`), so the trait's names have one
//!   bound on both OSes. [`clean`] stops reading once the name is full, so making a name costs
//!   no more than that, however much of its 1 MiB an entry gives it, which the parsed entry
//!   holds as written.
//!
//! A name nothing is left of is no name: its entry is not an application entry, so it does not
//! decide its desktop file ID, as an entry without a `Name` does not. What stays is every
//! letter, mark, number, punctuation mark and symbol, and private-use characters; a name of
//! combining marks alone stays, since a renderer shows them, on a dotted circle when nothing
//! carries them. The rule drops more than `eileen_contracts::desktop::sanitize`, which keeps
//! line breaks, tabs, the zero width space and every joiner, for screen text.

mod tables;

use tables::{FORMAT, IGNORABLE, JOINING_SCRIPTS, PICTOGRAPHS, VARIATION_SELECTORS, VIRAMAS};

/// The most characters a name keeps; the module's doc says why 256.
pub(crate) const MAX_NAME_CHARS: usize = 256;

/// The zero width non-joiner.
const ZWNJ: char = '\u{200c}';
/// The zero width joiner.
const ZWJ: char = '\u{200d}';
/// The variation selector that asks for an emoji's colour form.
const EMOJI_FORM: char = '\u{fe0f}';

/// What comes between the last character a name kept and the next one.
#[derive(Clone, Copy)]
enum Between {
    /// Nothing: the next character follows at once.
    Nothing,
    /// A run of whitespace, which becomes one space.
    Space,
    /// A joiner right after a kept character, kept if the next character gives it a job.
    Joiner(char),
}

/// `raw`, a `Name` value's characters with its escapes resolved, cleaned by the module's rule;
/// `None` when nothing is left of it. It reads `raw` only until the name is full.
pub(crate) fn clean(raw: impl IntoIterator<Item = char>) -> Option<String> {
    let mut name = String::new();
    let mut kept = 0_usize;
    let mut between = Between::Nothing;
    for c in raw.into_iter().filter(|&c| !dropped(c)) {
        if is_blank(c) {
            if kept > 0 {
                between = Between::Space;
            }
            continue;
        }
        if is_joiner(c) {
            between = match between {
                Between::Nothing if kept > 0 => Between::Joiner(c),
                // A joiner at the start, or after a joiner: neither joins anything.
                Between::Joiner(_) | Between::Nothing => Between::Nothing,
                Between::Space => Between::Space,
            };
            continue;
        }
        if is_variation_selector(c) && !(matches!(between, Between::Nothing) && selects(&name)) {
            continue;
        }
        let lead = match between {
            Between::Space => Some(' '),
            Between::Joiner(joiner) if joined(&name, joiner, c) => Some(joiner),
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
    (kept > 0).then_some(name)
}

/// Whether `name` is what [`clean`] gives: not empty, at most [`MAX_NAME_CHARS`] characters,
/// no control or default ignorable character, no whitespace but single spaces inside it, no
/// variation selector but one right after a character outside ASCII, and no format character
/// but a joiner with a job.
pub(crate) fn is_clean(name: &str) -> bool {
    let chars: Vec<(usize, char)> = name.char_indices().collect();
    let fits = !chars.is_empty() && chars.len() <= MAX_NAME_CHARS;
    fits && chars.iter().enumerate().all(|(at, &(offset, c))| {
        let before = at.checked_sub(1).and_then(|before| chars.get(before)).map(|&(_, c)| c);
        let after = chars.get(at + 1).map(|&(_, c)| c);
        let kept = name.get(..offset).unwrap_or_default();
        if is_blank(c) {
            let word = |side: Option<char>| side.is_some_and(|side| side != ' ');
            c == ' ' && word(before) && word(after)
        } else if is_joiner(c) {
            after.is_some_and(|after| joined(kept, c, after))
        } else if is_variation_selector(c) {
            selects(kept)
        } else {
            !dropped(c)
        }
    })
}

/// Whether `c` is a format character, general category Cf ([`FORMAT`]).
pub(crate) fn is_format(c: char) -> bool {
    !c.is_ascii() && within(&FORMAT, c)
}

/// Whether [`clean`] drops `c` wherever it stands: a control character that is not whitespace,
/// or a format or default ignorable character that is neither a joiner nor a variation
/// selector.
fn dropped(c: char) -> bool {
    let ignorable = is_format(c) || (!c.is_ascii() && within(&IGNORABLE, c));
    (c.is_control() && !c.is_whitespace())
        || (ignorable && !is_joiner(c) && !is_variation_selector(c))
}

/// Whitespace, and the braille blank, which shows as a space.
const fn is_blank(c: char) -> bool {
    c.is_whitespace() || c == '\u{2800}'
}

/// The zero width non-joiner and joiner.
const fn is_joiner(c: char) -> bool {
    matches!(c, ZWNJ | ZWJ)
}

/// Whether `c` is a variation selector ([`VARIATION_SELECTORS`]).
fn is_variation_selector(c: char) -> bool {
    !c.is_ascii() && within(&VARIATION_SELECTORS, c)
}

/// Whether a variation selector may follow `kept`, what a name holds so far: it ends in a
/// character outside ASCII that is no space, joiner or variation selector.
fn selects(kept: &str) -> bool {
    kept.chars().next_back().is_some_and(|last| {
        !last.is_ascii() && !is_blank(last) && !is_joiner(last) && !is_variation_selector(last)
    })
}

/// Whether `joiner`, after `kept`, what a name holds so far, and before `after`, has a job: the
/// module's doc lists them.
fn joined(kept: &str, joiner: char, after: char) -> bool {
    let mut back = kept.chars().rev();
    let Some(before) = back.next() else {
        return false;
    };
    let shows = |c: char| !is_blank(c) && !is_joiner(c) && !is_variation_selector(c);
    if after.is_ascii() || !shows(after) || is_blank(before) || is_joiner(before) {
        return false;
    }
    let pictograph = |c: char| within(&PICTOGRAPHS, c);
    let emoji = joiner == ZWJ
        && pictograph(after)
        && (pictograph(before)
            || matches!(before, '\u{1f3fb}'..='\u{1f3ff}')
            || (before == EMOJI_FORM && back.next().is_some_and(pictograph)));
    let cursive =
        joiner == ZWNJ && within(&JOINING_SCRIPTS, before) && within(&JOINING_SCRIPTS, after);
    within(&VIRAMAS, before) || cursive || emoji
}

/// Whether `c` is in `table`, inclusive ranges in order.
fn within(table: &[(char, char)], c: char) -> bool {
    table
        .binary_search_by(|&(low, high)| {
            if high < c {
                std::cmp::Ordering::Less
            } else if low > c {
                std::cmp::Ordering::Greater
            } else {
                std::cmp::Ordering::Equal
            }
        })
        .is_ok()
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use proptest::sample::Index;
    use proptest::string::string_regex;

    use super::{
        FORMAT, IGNORABLE, JOINING_SCRIPTS, MAX_NAME_CHARS, PICTOGRAPHS, VARIATION_SELECTORS,
        VIRAMAS, is_clean, is_format, within,
    };

    /// A woman, the zero width joiner and a laptop: the emoji "woman technologist".
    const TECHNOLOGIST: &str = "\u{1f469}\u{200d}\u{1f4bb}";

    /// Any character no rule changes, outside ASCII.
    const OUTSIDE_ASCII: &str =
        "[^\\x00-\\x7f\\p{Cc}\\p{Cf}\\p{Default_Ignorable_Code_Point}\\s\\x{2800}]";

    /// The letters of the scripts whose letters join, but their presentation forms and the
    /// Arabic mathematical letters, which stand outside the scripts' blocks.
    const JOINING_LETTERS: &str = "[\\p{L}&&[\\p{Arabic}\\p{Syriac}\\p{Nko}\\p{Mandaic}\
        \\p{Mongolian}\\p{Phags_Pa}\\p{Manichaean}\\p{Psalter_Pahlavi}\\p{Hanifi_Rohingya}\
        \\p{Sogdian}\\p{Old_Uyghur}\\p{Chorasmian}\\p{Adlam}]--[\\x{fb50}-\\x{feff}\
        \\x{1ee00}-\\x{1eeff}]]";

    /// Letters of scripts that no joiner joins without a virama, but the default ignorable
    /// ones (Hangul's fillers U+115F, U+1160, U+3164 and U+FFA0 are letters too), which the
    /// rule drops wherever they stand.
    const OTHER_LETTERS: &str = "[[\\p{L}&&[\\p{Latin}\\p{Greek}\\p{Cyrillic}\\p{Armenian}\
        \\p{Hebrew}\\p{Georgian}\\p{Han}\\p{Hangul}\\p{Hiragana}\\p{Katakana}\\p{Thai}\
        \\p{Ethiopic}\\p{Devanagari}\\p{Tamil}]]--\\p{Default_Ignorable_Code_Point}]";

    /// The rule over a `&str`, as most cases write it.
    fn clean(raw: &str) -> Option<String> {
        super::clean(raw.chars())
    }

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
                let want = if c.is_whitespace() {
                    "a b".to_owned()
                } else if within(&IGNORABLE, c) {
                    "ab".to_owned()
                } else {
                    around.clone()
                };
                assert_eq!(clean(&around), Some(want), "U+{:04X}", u32::from(c));
            }
        }
        assert_eq!(count, 170, "Cf, as of Unicode 16.0");
    }

    #[test]
    fn the_other_tables_are_in_order_and_hold_unicode_16s_counts() {
        // The counts of Unicode 16.0's DerivedCoreProperties.txt, PropList.txt, emoji-data.txt
        // and DerivedCombiningClass.txt (class 9), and the joining scripts' blocks' sizes; the
        // property tests below compare each of Unicode's tables with the property as
        // regex-syntax has it.
        let tables: [(&[(char, char)], u32); 5] = [
            (&IGNORABLE, 4174),
            (&VARIATION_SELECTORS, 260),
            (&VIRAMAS, 69),
            (&PICTOGRAPHS, 3537),
            (&JOINING_SCRIPTS, 1392),
        ];
        for (table, want) in tables {
            let ordered = table.windows(2).all(|pair| pair[0].1 < pair[1].0);
            assert!(ordered && table.iter().all(|&(low, high)| low <= high), "{table:?}");
            let count: u32 =
                table.iter().map(|&(low, high)| u32::from(high) - u32::from(low) + 1).sum();
            assert_eq!(count, want, "{table:?}");
        }
    }

    #[test]
    fn controls_are_dropped_and_whitespace_is_one_space_inside_the_name() {
        let raw =
            " \tText\t\tEditor\n\r\u{85}\u{2028}x\u{7}\u{1b}[0m\u{9f}\u{a0}\u{3000}y\u{2800} ";
        assert_eq!(clean(raw).as_deref(), Some("Text Editor x[0m y"), "one line");
        assert_eq!(clean("Files\u{2800}\u{2800}App").as_deref(), Some("Files App"), "braille");
    }

    #[test]
    fn a_joiner_stays_only_where_unicode_gives_it_a_job() {
        let clean = |raw: &str| clean(raw).unwrap();
        let terminal = format!("{TECHNOLOGIST} Terminal");
        assert_eq!(clean(&terminal), terminal, "an emoji sequence");
        let toned = "\u{1f469}\u{1f3fd}\u{200d}\u{1f4bb}";
        assert_eq!(clean(toned), toned, "after an emoji modifier");
        let fire = "\u{2764}\u{fe0f}\u{200d}\u{1f525}";
        assert_eq!(clean(fire), fire, "after an emoji's colour form");
        let persian = "\u{645}\u{6cc}\u{200c}\u{62e}\u{648}\u{627}\u{647}\u{645}";
        assert_eq!(clean(persian), persian, "Persian's non-joiner");
        let conjunct = "\u{915}\u{94d}\u{200d}\u{937}";
        assert_eq!(clean(conjunct), conjunct, "a joiner after a virama");
        let half = "\u{915}\u{94d}\u{200c}\u{937}";
        assert_eq!(clean(half), half, "a non-joiner after a virama");
        for (raw, want, where_) in [
            ("Fire\u{200d}fox\u{200c}", "Firefox", "in a Latin word, at the end"),
            (
                "\u{424}\u{430}\u{200d}\u{439}\u{43b}\u{44b}",
                "\u{424}\u{430}\u{439}\u{43b}\u{44b}",
                "Cyrillic",
            ),
            ("\u{6771}\u{200c}\u{4eac}", "\u{6771}\u{4eac}", "Chinese"),
            ("\u{e9}\u{200d}\u{e8}", "\u{e9}\u{e8}", "accented Latin"),
            ("\u{3b1}\u{200c}\u{3b2}", "\u{3b1}\u{3b2}", "Greek"),
            ("\u{915}\u{200d}\u{937}", "\u{915}\u{937}", "Devanagari with no virama"),
            ("\u{645}\u{6cc}\u{200d}\u{62e}", "\u{645}\u{6cc}\u{62e}", "a joiner in Persian"),
            ("\u{1f469}\u{200c}\u{1f4bb}", "\u{1f469}\u{1f4bb}", "a non-joiner in an emoji"),
            ("\u{645}\u{200c}\u{424}", "\u{645}\u{424}", "Arabic before Cyrillic"),
            ("\u{94d}\u{200d}a", "\u{94d}a", "a virama before ASCII"),
            ("\u{200d}\u{1f469}", "\u{1f469}", "at the start"),
            ("\u{1f469}\u{200d} \u{1f4bb}", "\u{1f469} \u{1f4bb}", "beside a space"),
            ("\u{1f469}\u{200d}\u{200c}\u{1f4bb}", "\u{1f469}\u{1f4bb}", "beside another joiner"),
            ("\u{1f469}\u{200d}\u{202e}\u{1f4bb}", TECHNOLOGIST, "once the override is dropped"),
        ] {
            assert_eq!(clean(raw), want, "{where_}");
        }
        assert!(is_format('\u{200c}') && is_format('\u{200d}'), "both are format characters");
        assert!(!is_clean("\u{6771}\u{200c}\u{4eac}") && is_clean(TECHNOLOGIST), "as is_clean");
    }

    #[test]
    fn a_variation_selector_stays_once_after_a_character_outside_ascii() {
        let clean = |raw: &str| clean(raw).unwrap();
        assert_eq!(clean("\u{2764}\u{fe0f} Love"), "\u{2764}\u{fe0f} Love", "an emoji's form");
        assert_eq!(clean("\u{8fbb}\u{e0100}"), "\u{8fbb}\u{e0100}", "an ideograph's variant");
        let hidden: String = (0xe0100..0xe01c8).filter_map(char::from_u32).collect();
        assert_eq!(clean(&format!("F{hidden}")), "F", "none after ASCII");
        let east = format!("\u{6771}{hidden}");
        assert_eq!(clean(&east), "\u{6771}\u{e0100}", "one, not a run that hides text");
        assert_eq!(clean("\u{fe0f}x \u{fe0f}y"), "x y", "at the start, after a space");
        assert!(!is_clean("F\u{fe0f}") && is_clean("\u{2764}\u{fe0f}"), "as is_clean has it");
    }

    #[test]
    fn a_name_nothing_is_left_of_is_no_name() {
        for raw in [
            "",
            "   ",
            "\n\t",
            "\u{202e}\u{2066}\u{feff}",
            "\u{200d}",
            "\u{200c} \u{200d}",
            "\u{3164}\u{3164}",
            "\u{115f}\u{1160}\u{ffa0}\u{34f}",
            "\u{2800}",
            "\u{fe0f}\u{e0100}",
        ] {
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
        let endless = super::clean(std::iter::repeat('a')).map(|name| name.len());
        assert_eq!(endless, Some(MAX_NAME_CHARS), "it stops reading once the name is full");
    }

    /// A name, often made of what the rule changes: Latin, Cyrillic, Devanagari and Persian
    /// letters, an emoji pair, joiners, spaces and line breaks, an override and an isolate,
    /// fillers, variation selectors, and any control, format or default ignorable character;
    /// sometimes mostly letters, spaces and joiners, long enough to be cut; sometimes anything.
    fn name() -> impl Strategy<Value = String> {
        let parts = "a-z\u{424}\u{430}\u{915}\u{94d}\u{937}\u{645}\u{6cc}\u{1f469}\u{1f4bb} \t\n\
                     \u{85}\u{a0}\u{2028}\u{2800}\u{3164}\u{200c}\u{200d}\u{202e}\u{2066}\u{fe0f}\
                     \u{e0100}\\p{Cc}\\p{Cf}\\p{Default_Ignorable_Code_Point}";
        let short = string_regex(&format!("[{parts}]{{0,24}}")).unwrap();
        let long = string_regex("[a-z\u{6771}\u{1f469}\u{1f4bb} \u{a0}\u{200d}\u{202e}]{300,420}");
        let long = long.unwrap();
        prop_oneof![short, long, any::<String>()]
    }

    /// One character no rule changes: of no category but Cc and Cf, not default ignorable, and
    /// not blank.
    fn kept() -> impl Strategy<Value = String> {
        prop_oneof!["[a-z]", "[^\\p{Cc}\\p{Cf}\\p{Default_Ignorable_Code_Point}\\s\\x{2800}]"]
    }

    /// A name's characters but blanks, controls, format and default ignorable characters.
    fn shown(text: &str) -> String {
        let hidden = |c: char| c.is_control() || is_format(c) || within(&IGNORABLE, c);
        text.chars().filter(|&c| !c.is_whitespace() && c != '\u{2800}' && !hidden(c)).collect()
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
            dropped in "[[\\p{Cc}\\p{Cf}\\p{Default_Ignorable_Code_Point}]--\
                        [\\s\\p{Join_Control}\\p{Variation_Selector}]]",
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
            prop_assert_eq!(clean(&around), Some(around));
            let spaced = clean(&format!("a{space}b"));
            prop_assert_eq!(spaced.as_deref(), Some("a b"));
        }

        #[test]
        fn a_variation_selector_stays_once_right_after_a_kept_character_outside_ascii(
            base in kept(),
            first in "\\p{Variation_Selector}",
            second in "\\p{Variation_Selector}",
        ) {
            let want = if base.is_ascii() { format!("a{base}") } else { format!("a{base}{first}") };
            prop_assert_eq!(clean(&format!("a{base}{first}{second}")), Some(want));
            prop_assert_eq!(clean(&format!("{first}{base}")), Some(base));
        }

        #[test]
        fn either_joiner_stays_after_a_virama(
            virama in "\\p{Grapheme_Link}",
            joiner in "\\p{Join_Control}",
            right in OUTSIDE_ASCII,
        ) {
            let joined = format!("{virama}{joiner}{right}");
            prop_assert_eq!(clean(&joined), Some(joined));
        }

        #[test]
        fn the_joiner_and_not_the_non_joiner_stays_between_pictographs(
            left in "[\\p{Extended_Pictographic}\\p{Emoji_Modifier}]",
            form in any::<bool>(),
            right in "\\p{Extended_Pictographic}",
        ) {
            let modifier = left.chars().all(|c| matches!(c, '\u{1f3fb}'..='\u{1f3ff}'));
            let left = if form && !modifier {
                format!("{left}\u{fe0f}")
            } else {
                left
            };
            let joined = format!("{left}\u{200d}{right}");
            prop_assert_eq!(clean(&joined), Some(joined));
            prop_assert_eq!(clean(&format!("{left}\u{200c}{right}")), Some(format!("{left}{right}")));
        }

        #[test]
        fn the_non_joiner_and_not_the_joiner_stays_between_letters_that_join(
            left in JOINING_LETTERS,
            right in JOINING_LETTERS,
        ) {
            let apart = format!("{left}\u{200c}{right}");
            prop_assert_eq!(clean(&apart), Some(apart));
            prop_assert_eq!(clean(&format!("{left}\u{200d}{right}")), Some(format!("{left}{right}")));
        }

        #[test]
        fn a_joiner_between_letters_of_other_scripts_or_beside_ascii_is_dropped(
            (left, right) in prop_oneof![
                (OTHER_LETTERS, OTHER_LETTERS),
                ("[!-~]", OUTSIDE_ASCII),
                (OUTSIDE_ASCII, "[!-~]"),
            ],
            joiner in "\\p{Join_Control}",
        ) {
            prop_assert_eq!(clean(&format!("{left}{joiner}{right}")), Some(format!("{left}{right}")));
        }
    }

    /// The draw that once failed the property above: a Hangul filler is a letter of Hangul but
    /// default ignorable, so it goes with the joiner, and only the Greek letter is left.
    #[test]
    fn a_hangul_filler_beside_a_joiner_goes_with_it() {
        assert_eq!(clean("\u{3a9}\u{200c}\u{ffa0}"), Some("\u{3a9}".to_owned()));
    }
}
