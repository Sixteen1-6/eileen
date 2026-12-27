//! What each item of a layer leaves in the picture, read pixel by pixel.

use std::{iter, slice};

use eileen_contracts::record::BlobRef;
use eileen_platform::PlatformError;
use eileen_platform::hud::{Align, Icon, Item, Keep, Rect, Rgba, Text, Weight};

use super::{LARGEST, paint};
use crate::text::CoreText;

const RED: Rgba = Rgba([255, 0, 0, 255]);
const BLUE: Rgba = Rgba([0, 0, 255, 255]);
const CLEAR: [u8; 4] = [0; 4];

/// The icon after this one. A new one does not compile until it is here too, and then the test that
/// goes through them asks whether its symbol exists.
const fn after(icon: Icon) -> Option<Icon> {
    Some(match icon {
        Icon::Mic => Icon::MicOff,
        Icon::MicOff => Icon::Hourglass,
        Icon::Hourglass => Icon::Keyboard,
        Icon::Keyboard => Icon::Learning,
        Icon::Learning => Icon::Recording,
        Icon::Recording => Icon::OffTheRecord,
        Icon::OffTheRecord => Icon::Gauge,
        Icon::Gauge => Icon::Warming,
        Icon::Warming => Icon::Voice,
        Icon::Voice => Icon::Paused,
        Icon::Paused => Icon::Machine,
        Icon::Machine => Icon::Tick,
        Icon::Tick => return None,
    })
}

/// The rows of a picture of a window of 100 by 60 pixels at (1000, -500) with these items.
fn picture(items: &[Item]) -> Vec<Vec<[u8; 4]>> {
    paint(&at(0, 0, 100, 60), items, &CoreText::new(2.0)).unwrap().unwrap().rows()
}

/// A rectangle this far from the window's upper left corner.
const fn at(x: i32, y: i32, w: u32, h: u32) -> Rect {
    Rect { x: 1000 + x, y: -500 + y, w, h }
}

fn words(content: &str, rect: Rect, colour: Rgba) -> Item {
    Item::Text(Text {
        rect,
        content: content.to_owned(),
        size: 28,
        weight: Weight::Regular,
        colour,
        max_lines: 1,
        keep: Keep::First,
        align: Align::Start,
    })
}

/// Whether each column of the picture has something in it.
fn columns(rows: &[Vec<[u8; 4]>]) -> Vec<bool> {
    (0..rows[0].len()).map(|x| rows.iter().any(|row| row[x] != CLEAR)).collect()
}

/// The number of pixels outside of this rectangle, given as `at` takes it, with something in them.
fn outside(rows: &[Vec<[u8; 4]>], (left, top, w, h): (usize, usize, usize, usize)) -> usize {
    let inside = |x, y| (left..left + w).contains(&x) && (top..top + h).contains(&y);
    let pixels = rows
        .iter()
        .enumerate()
        .flat_map(|(y, row)| row.iter().enumerate().map(move |(x, pixel)| (x, y, *pixel)));
    pixels.filter(|(x, y, pixel)| !inside(*x, *y) && *pixel != CLEAR).count()
}

#[test]
fn a_window_starts_out_clear_and_a_fill_is_its_colour_to_the_pixel() {
    let rows = picture(&[Item::Fill { rect: at(10, 20, 30, 15), radius: 0, colour: RED }]);
    assert_eq!((rows.len(), rows[0].len()), (60, 100));
    assert_eq!(outside(&rows, (10, 20, 30, 15)), 0);
    for row in &rows[20..35] {
        assert!(row[10..40].iter().all(|pixel| *pixel == RED.0), "{row:?}");
    }
}

#[test]
fn what_comes_later_is_on_top_and_shows_through_by_its_alpha() {
    let under = Item::Fill { rect: at(0, 0, 100, 60), radius: 0, colour: RED };
    let over = Item::Fill { rect: at(0, 0, 50, 60), radius: 0, colour: Rgba([0, 0, 255, 102]) };
    let rows = picture(&[under, over.clone()]);
    let [red, green, blue, alpha] = rows[30][25];
    assert!(red.abs_diff(153) <= 1 && green == 0 && blue.abs_diff(102) <= 1, "{:?}", rows[30][25]);
    assert_eq!((alpha, rows[30][75]), (255, RED.0));
    let alone = picture(&[over])[30][25];
    assert_eq!(alone, [0, 0, 102, 102], "as strong as its alpha says");
}

#[test]
fn corners_are_round_and_never_more_than_the_rectangle_has_room_for() {
    let round = |radius| picture(&[Item::Fill { rect: at(10, 10, 40, 40), radius, colour: RED }]);
    let rows = round(10);
    for (x, y) in [(10, 10), (49, 10), (10, 49), (49, 49)] {
        assert_eq!(rows[y][x], CLEAR, "the corner at {x}, {y}");
    }
    for (x, y) in [(30, 10), (10, 30), (49, 30), (30, 49), (30, 30)] {
        assert_eq!(rows[y][x], RED.0, "the edge or middle at {x}, {y}");
    }
    let circle = round(20);
    assert_eq!(circle, round(u32::MAX), "a radius that does not fit is the largest that does");
    assert_ne!(circle, rows);
}

#[test]
fn a_stroke_stays_inside_its_rectangle_and_leaves_the_middle() {
    let stroke = |width, radius| {
        picture(&[Item::Stroke { rect: at(10, 10, 60, 40), radius, width, colour: BLUE }])
    };
    let rows = stroke(3, 0);
    assert_eq!(outside(&rows, (10, 10, 60, 40)), 0);
    for (x, blue) in [(10, true), (12, true), (13, false), (40, false), (66, false), (67, true)] {
        assert_eq!(rows[30][x], if blue { BLUE.0 } else { CLEAR }, "column {x}");
    }
    for (y, blue) in [(10, true), (12, true), (13, false), (46, false), (47, true), (49, true)] {
        assert_eq!(rows[y][40], if blue { BLUE.0 } else { CLEAR }, "row {y}");
    }
    assert!(stroke(0, 0).iter().flatten().all(|pixel| *pixel == CLEAR), "a line with no width");
    let full = picture(&[Item::Fill { rect: at(10, 10, 60, 40), radius: 8, colour: BLUE }]);
    assert_eq!(stroke(20, 8), full, "one that leaves no middle");
    assert_eq!(stroke(u32::MAX, 8), full, "and one far wider");
}

#[test]
fn a_text_is_drawn_in_its_colour_and_never_outside_its_box() {
    let long = "A long text, gjpqy \u{c5}\u{17d}";
    for (x, y, w, h) in [(10_i32, 10_i32, 60_u32, 30_u32), (20, 20, 70, 9), (5, 5, 3, 50)] {
        let rows = picture(&[words(long, at(x, y, w, h), RED)]);
        let inside = (x.unsigned_abs() as usize, y.unsigned_abs() as usize, w as usize, h as usize);
        assert_eq!(outside(&rows, inside), 0, "{inside:?}");
        assert!(columns(&rows).contains(&true), "{inside:?}: something shows");
        for [red, green, blue, alpha] in rows.into_iter().flatten() {
            assert!(red == alpha && green == 0 && blue == 0, "red as strong as {alpha}: {red}");
        }
    }
    let solid = picture(&[words("\u{2588}\u{2588}", at(0, 0, 100, 60), RED)]);
    assert!(solid.iter().flatten().any(|pixel| *pixel == RED.0), "a full block is solid");
}

/// The text's direction would else come from its first letter, and a name from the right would
/// send the mark at its end to the other side.
#[test]
fn a_text_reads_from_the_left_whatever_it_starts_with() {
    let runs = |content| {
        let columns = columns(&picture(&[words(content, at(0, 0, 100, 60), RED)]));
        let parts = columns.split(|ink| !ink).map(<[bool]>::len);
        parts.filter(|len| *len > 0).collect::<Vec<_>>()
    };
    let [mark] = *runs("!").as_slice() else { panic!("one mark") };
    let parts = runs("\u{5d0}\u{5d1}\u{5d2}!");
    let (first, last) = (parts[0], parts[parts.len() - 1]);
    assert!(last.abs_diff(mark) <= 1, "the mark is last: {parts:?}, and it is {mark} wide");
    assert!(first > mark + 1, "a letter is first: {parts:?}");
}

#[test]
fn every_icon_has_a_symbol_that_fills_its_box_in_its_colour() {
    for icon in iter::successors(Some(Icon::Mic), |icon| after(*icon)) {
        let rows = picture(&[Item::Icon { rect: at(30, 10, 40, 40), icon, colour: BLUE }]);
        assert_eq!(outside(&rows, (30, 10, 40, 40)), 0, "{icon:?} stays in its box");
        let wide = columns(&rows).into_iter().filter(|ink| *ink).count();
        let high = rows.iter().filter(|row| row.iter().any(|pixel| *pixel != CLEAR)).count();
        assert!(wide.max(high) >= 24, "{icon:?} is only {wide} by {high}");
        let mut strongest = 0;
        for [red, green, blue, alpha] in rows.into_iter().flatten() {
            assert!(red == 0 && green == 0 && blue == alpha, "{icon:?}: {red} {green} {blue}");
            strongest = strongest.max(alpha);
        }
        assert_eq!(strongest, 255, "{icon:?}");
    }
}

/// The symbol alone takes the icon's colour, and it stands the right way up: what a tick starts and
/// ends with are at its two sides, the longer arm at the upper right.
#[test]
fn an_icon_leaves_what_is_under_it_and_stands_upright() {
    let under = Item::Fill { rect: at(0, 0, 100, 60), radius: 0, colour: RED };
    for icon in [Icon::Mic, Icon::Tick] {
        let icon = Item::Icon { rect: at(30, 10, 40, 40), icon, colour: BLUE };
        let (alone, over) = (picture(slice::from_ref(&icon)), picture(&[under.clone(), icon]));
        for (alone, over) in alone.iter().flatten().zip(over.iter().flatten()) {
            let [_, _, _, ink] = *alone;
            let [red, green, blue, alpha] = *over;
            let blend = red.abs_diff(255 - ink) <= 1 && blue.abs_diff(ink) <= 1;
            assert!(blend && (green, alpha) == (0, 255), "{over:?} where the symbol has {ink}");
        }
    }
    let tick = picture(&[Item::Icon { rect: at(30, 10, 40, 40), icon: Icon::Tick, colour: BLUE }]);
    let middle_of = |row: &Vec<[u8; 4]>| {
        let ink = row.iter().enumerate().filter(|(_, pixel)| **pixel != CLEAR).map(|(x, _)| x);
        let ink = ink.collect::<Vec<_>>();
        ink.first().zip(ink.last()).map(|(first, last)| usize::midpoint(*first, *last))
    };
    let ink = tick.iter().filter_map(middle_of).collect::<Vec<_>>();
    let (top, bottom) = (ink[0], ink[ink.len() - 1]);
    assert!(top > 55 && bottom < 50, "it is highest at column {top} and lowest at {bottom}");
}

#[test]
fn a_layer_with_something_that_cannot_be_drawn_is_refused_whole() {
    let blob = BlobRef::from_digest([0; 32]);
    let engine = CoreText::new(1.0);
    let rect = at(0, 0, 10, 10);
    let red = Item::Fill { rect, radius: 0, colour: RED };
    let refused = |w, h, items: &[Item]| {
        let refused = paint(&at(0, 0, w, h), items, &engine).err();
        assert!(
            matches!(refused, Some(PlatformError::Unavailable { .. })),
            "{w} by {h}: {items:?}"
        );
    };
    refused(100, 60, &[red.clone(), Item::Image { rect, blob }]);
    for (w, h) in [(0, 60), (100, 0), (LARGEST + 1, 1), (1, u32::MAX)] {
        refused(w, h, slice::from_ref(&red));
    }
}

/// A click agrees to nothing by a thumbnail, which only lets the user look on.
#[test]
fn a_thumbnail_that_cannot_be_shown_leaves_its_box_empty() {
    let red = Item::Fill { rect: at(0, 0, 100, 60), radius: 0, colour: RED };
    let thumbnail = Item::Thumbnail { rect: at(10, 10, 40, 30), hwnd: 1 };
    assert_eq!(picture(&[red.clone(), thumbnail]), picture(&[red]));
}

#[test]
fn a_layer_with_nothing_in_it_has_no_picture_whatever_its_size() {
    for bounds in [at(0, 0, 0, 0), at(0, 0, 100, 60)] {
        assert!(paint(&bounds, &[], &CoreText::new(1.0)).unwrap().is_none(), "{bounds:?}");
    }
}
