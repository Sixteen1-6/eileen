//! What the engine says of a text holds when it then places it, in every script and size.

use std::rc::Rc;

use eileen_platform::hud::{Align, Keep, Rect, Rgba, Text, TextMeasure as _, Weight};

use super::{CoreText, ELLIPSIS, KEPT, LaidOut, Placed};

/// Texts of the kinds that other parties send: scripts with other rules for a line's end, from the
/// right, with marks, with pictures for letters, without spaces and with too many.
const TEXTS: [&str; 14] = [
    "Send the email to Sam?",
    "The meeting moved to Thursday at 3, and Dana asks whether you can bring the slides along.",
    "Donaudampfschifffahrtselektrizit\u{e4}tenhauptbetriebswerkbauunterbeamtengesellschaft",
    "https://example.com/a/very/long/path?with=a&query=that&never=ends&and=has&no=spaces",
    "\u{5e9}\u{5dc}\u{5d5}\u{5dd} \u{5e2}\u{5d5}\u{5dc}\u{5dd}, this is a text that starts in Hebrew",
    "\u{645}\u{631}\u{62d}\u{628}\u{627} \u{628}\u{627}\u{644}\u{639}\u{627}\u{644}\u{645} 123 abc",
    "\u{4eca}\u{65e5}\u{306f}\u{3044}\u{3044}\u{5929}\u{6c17}\u{3067}\u{3059}\u{306d}\u{3002}\u{6563}\u{6b69}\u{306b}\u{884c}\u{304d}\u{307e}\u{3057}\u{3087}\u{3046}\u{3002}",
    "\u{e2a}\u{e27}\u{e31}\u{e2a}\u{e14}\u{e35}\u{e0a}\u{e32}\u{e27}\u{e42}\u{e25}\u{e01}\u{e41}\u{e25}\u{e30}\u{e17}\u{e38}\u{e01}\u{e04}\u{e19}",
    "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467} \u{1f44d}\u{1f3fd} \u{1f1fa}\u{1f1f8} \u{2764}\u{fe0f} done \u{1f389}\u{1f389}\u{1f389}",
    "e\u{301}\u{302}\u{303} a\u{300}\u{301} o\u{308}\u{304} combining marks on the letters",
    "one   two     three          four               five",
    "trailing spaces          ",
    "first\nsecond, which is a little longer than the first\n\nfourth",
    "\n",
];

fn text(content: &str, w: u32, h: u32, max_lines: u32) -> Text {
    Text {
        rect: Rect { x: 0, y: 0, w, h },
        content: content.to_owned(),
        size: 14,
        weight: Weight::Regular,
        colour: Rgba([255; 4]),
        max_lines,
        keep: Keep::First,
        align: Align::Start,
    }
}

fn baselines(placed: &[Placed]) -> Vec<f64> {
    placed.iter().map(|placed| placed.baseline).collect()
}

fn laid_out(engine: &CoreText, content: &str, width: u32) -> Rc<LaidOut> {
    engine.laid_out(content, width, 14, Weight::Regular).unwrap()
}

/// Where the placed lines end, in pixels.
fn ends(engine: &CoreText, placed: &[Placed]) -> Vec<f64> {
    placed.iter().map(|placed| placed.line.width().mul_add(engine.scale(), placed.x)).collect()
}

#[test]
fn a_text_has_a_line_for_each_of_its_breaks_and_one_at_the_least() {
    let engine = CoreText::new(1.0);
    for (content, lines) in [("", 1), ("a", 1), (" ", 1), ("\n", 2), ("a\n\nb", 3), ("a\n", 2)] {
        let extent = engine.measure(content, u32::MAX, 14, Weight::Regular).unwrap();
        assert_eq!(extent.lines, lines, "{content:?}");
        assert_eq!(extent.width == 0, content.trim().is_empty(), "{content:?}: {extent:?}");
    }
}

#[test]
fn a_size_of_nothing_is_the_smallest_and_not_the_systems_own() {
    let engine = CoreText::new(1.0);
    let wide = |size| engine.measure("some words", u32::MAX, size, Weight::Bold).unwrap().width;
    assert_eq!(wide(0), wide(1));
    assert!(wide(1) < wide(12) && wide(12) < wide(13), "{} {} {}", wide(1), wide(12), wide(13));
}

/// The layout makes a box as high as the lines the engine counted, and a button as wide as its
/// text. So a text placed in such a box has to take these very lines.
#[test]
fn a_text_fits_in_the_room_the_engine_says_it_takes() {
    for (scale, size) in [(1.0, 12), (1.0, 14), (1.5, 21), (2.0, 24), (2.0, 28), (2.0, 63)] {
        let engine = CoreText::new(scale);
        for content in TEXTS {
            for weight in [Weight::Regular, Weight::Bold] {
                for width in [0, 1, 40, 200, 608, u32::MAX] {
                    let extent = engine.measure(content, width, size, weight).unwrap();
                    let case = format!("{content:?} {weight:?} {size} at {scale} in {width}");
                    let again = engine.measure(content, extent.width, size, weight).unwrap();
                    assert!(again.lines <= extent.lines, "{case}: {extent:?}, then {again:?}");
                    if width >= 200 {
                        assert!(extent.width <= width, "{case}: {extent:?} is wider");
                    }
                    let room = Text {
                        rect: Rect { x: 0, y: 0, w: width, h: extent.lines * size * 2 },
                        size,
                        weight,
                        max_lines: extent.lines,
                        ..text(content, 0, 0, 0)
                    };
                    let placed = engine.place(&room).unwrap();
                    let measured = &engine.laid_out(content, width, size, weight).unwrap().rows;
                    assert_eq!(placed.len(), measured.len(), "{case}: every line shows");
                    let mut lines = placed.iter().zip(measured);
                    let same = lines.all(|(placed, row)| Rc::ptr_eq(&placed.line, &row.line));
                    assert!(same, "{case}: and is the very line that was measured");
                }
            }
        }
    }
}

/// Some letters that stand as one may never be parted, however many they are. The layout lets a
/// click agree only to a text that fits in its box, so it has to hear of one that does not.
#[test]
fn a_letter_that_is_wider_than_its_box_is_said_to_be() {
    let engine = CoreText::new(2.0);
    for letter in ["\u{1100}".repeat(40), "\u{1f468}\u{200d}".repeat(30)] {
        for width in [40, 200, 608] {
            let extent = engine.measure(&letter, width, 28, Weight::Regular).unwrap();
            assert!(extent.lines > 1 || extent.width > width, "{letter:?} in {width}: {extent:?}");
        }
    }
}

#[test]
fn no_letter_of_a_text_is_lost_between_its_lines() {
    let engine = CoreText::new(2.0);
    for content in TEXTS {
        for width in [0, 1, 40, 200, u32::MAX] {
            let laid = laid_out(&engine, content, width);
            for (at, paragraph) in content.split('\n').enumerate() {
                let mut end = 0;
                for row in laid.rows.iter().filter(|row| row.paragraph == at) {
                    assert_eq!(row.part.start, end, "{content:?} in {width}: {:?}", row.part);
                    end = row.part.end;
                }
                assert_eq!(end, paragraph.encode_utf16().count(), "{content:?} in {width}");
            }
        }
    }
}

#[test]
fn each_line_takes_the_same_part_of_the_box() {
    let engine = CoreText::new(2.0);
    let three = |max_lines| engine.place(&text("a\nb\nc", 200, 120, max_lines)).unwrap();
    let all = baselines(&three(3));
    let [first, second, third] = *all.as_slice() else { panic!("{all:?}") };
    assert_eq!([second - first, third - second], [40.0, 40.0], "120 pixels for 3 lines");
    assert!(first > 0.0 && first < 40.0, "the first stands in its part: {first}");
    let centred = baselines(&three(5));
    assert_eq!(centred, [first - 8.0 + 24.0, first - 8.0 + 48.0, first - 8.0 + 72.0], "of 24");
}

#[test]
fn a_text_with_more_lines_than_its_box_shows_the_first_ones_and_says_so() {
    let engine = CoreText::new(2.0);
    let long = "words that go on and on until the box is full and then some more of them";
    let whole = baselines(&engine.place(&text("a\nb", 160, 80, 2)).unwrap());
    let [first, second] = *whole.as_slice() else { panic!("nothing is missing: {whole:?}") };
    for content in [long, "short\nand\nmore", "a\n\nb"] {
        for align in [Align::Start, Align::Centre] {
            let wanted = Text { align, ..text(content, 160, 80, 2) };
            assert!(laid_out(&engine, content, 160).rows.len() > 2, "{content:?}");
            let placed = engine.place(&wanted).unwrap();
            assert_eq!(baselines(&placed), [first, second, second], "{content:?}: its second line");
            let dots = engine.measure(ELLIPSIS, u32::MAX, 14, Weight::Regular).unwrap();
            let last = super::pixels(placed[2].line.width() * engine.scale());
            assert_eq!(last, dots.width, "{content:?}: ends in an ellipsis");
            for end in ends(&engine, &placed) {
                assert!(end <= 160.0, "{content:?}, {align:?}: ends at {end}");
            }
        }
    }
}

#[test]
fn a_caption_shows_its_last_lines_where_its_first_ones_were() {
    let engine = CoreText::new(2.0);
    let caption = |content| {
        let caption = Text { keep: Keep::Last, ..text(content, 160, 80, 2) };
        engine.place(&caption).unwrap()
    };
    let (two, four) = (caption("a\nb"), caption("w\nx\nbbbb\na"));
    assert_eq!(baselines(&two), baselines(&four));
    let widths = |placed: &[Placed]| placed.iter().map(|it| it.line.width()).collect::<Vec<_>>();
    assert_eq!(widths(&two)[0], widths(&four)[1], "the last line is the last of the text");
    assert!(widths(&four)[0] > widths(&two)[0], "and the one before it is before");
}

/// A long text shows in pages, and a click may agree to it after the last of them.
#[test]
fn the_pages_of_a_text_show_each_of_its_lines_once_and_as_it_is_in_the_whole() {
    let engine = CoreText::new(2.0);
    let content = TEXTS.join(" ");
    let whole = laid_out(&engine, &content, 200);
    let count = u32::try_from(whole.rows.len()).unwrap();
    assert!(count > 20, "{count}");
    for lines in [1, 7, count - 1, count] {
        let mut shown = Vec::new();
        for from in (0..count).step_by(usize::try_from(lines).unwrap()) {
            let page = Text { keep: Keep::From(from), ..text(&content, 200, lines * 28, lines) };
            shown.extend(engine.place(&page).unwrap());
        }
        assert_eq!(shown.len(), whole.rows.len(), "{lines} to a page");
        let mut all = shown.iter().zip(&whole.rows);
        assert!(all.all(|(shown, row)| Rc::ptr_eq(&shown.line, &row.line)), "{lines} to a page");
    }
    let first = engine.place(&text("a\nb", 200, 80, 2)).unwrap();
    let page = Text { keep: Keep::From(2), ..text("w\nx\na\nb\nc", 200, 80, 2) };
    let page = engine.place(&page).unwrap();
    assert_eq!(baselines(&page), baselines(&first), "they stand where a text's first ones do");
}

#[test]
fn a_centred_text_has_as_much_room_on_either_side() {
    let engine = CoreText::new(2.0);
    let centred = Text { align: Align::Centre, ..text("Allow   ", 160, 40, 1) };
    let placed = engine.place(&centred).unwrap();
    let end = ends(&engine, &placed)[0];
    assert!((placed[0].x - (160.0 - end)).abs() < 0.001, "{} and {}", placed[0].x, 160.0 - end);
    assert!(placed[0].x > 0.0);
}

#[test]
fn a_text_stays_laid_out_while_frames_ask_for_it() {
    let engine = CoreText::new(2.0);
    let first = laid_out(&engine, "a text", 200);
    let same = |engine: &CoreText| Rc::ptr_eq(&first, &laid_out(engine, "a text", 200));
    assert!(same(&engine), "in the same frame");
    engine.drawn();
    assert!(same(&engine), "in the next");
    engine.drawn();
    assert!(same(&engine), "and the one after");
    engine.drawn();
    engine.drawn();
    assert!(!same(&engine), "but not after a frame without it");
    for (content, width) in [("a texts", 200), ("a text", 201)] {
        assert!(!Rc::ptr_eq(&first, &laid_out(&engine, content, width)), "{content:?} {width}");
    }
    let regular = engine.measure("a text", 200, 14, Weight::Regular).unwrap();
    assert!(regular.width < engine.measure("a text", 200, 14, Weight::Bold).unwrap().width);
    assert!(regular.width < engine.measure("a text", 200, 15, Weight::Regular).unwrap().width);
}

/// As in a long draft, each line of which is a text.
#[test]
fn a_frame_of_many_texts_finds_them_all_again() {
    let engine = CoreText::new(2.0);
    let lines = || (0..1_000).map(|line| laid_out(&engine, &format!("line {line}"), 200));
    let first: Vec<_> = lines().collect();
    engine.drawn();
    assert!(lines().zip(&first).all(|(again, first)| Rc::ptr_eq(&again, first)));
}

#[test]
fn a_text_is_laid_out_again_for_another_screen() {
    let engine = CoreText::new(1.0);
    let first = laid_out(&engine, "a text", 200);
    engine.rescale(2.0);
    assert!(!Rc::ptr_eq(&first, &laid_out(&engine, "a text", 200)));
}

#[test]
fn texts_that_no_frame_drew_do_not_pile_up() {
    let engine = CoreText::new(2.0);
    for number in 0..3 * KEPT {
        engine.measure(&number.to_string(), 200, 14, Weight::Regular).unwrap();
    }
    let kept = engine.kept.borrow();
    assert!(kept.now.len() <= KEPT && kept.before.len() <= KEPT);
}
