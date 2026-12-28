//! What becomes of the user's cursor while a field has it.

use std::time::Duration;

use eileen_platform::PlatformError;

use super::made_up::{Did, Happens, Kind, Odd, One, Way, World};
use super::{Back, Cursor, Had, Loan, Marked, is_line};
use crate::ffi::Silence;
use crate::filling::Search;
use crate::patience::Patience;
use crate::within::Deed;

use One::{Address, Field, Link, Mine, Next};

const WAITS: Duration = Duration::from_secs(2);

/// Has the field take the cursor and give it back, and says what came of both, and all that was asked
/// for between them.
fn lend(world: &World) -> (Result<(), PlatformError>, Back, Vec<(One, Did)>) {
    lend_for(world, WAITS)
}

fn lend_for(world: &World, all: Duration) -> (Result<(), PlatformError>, Back, Vec<(One, Did)>) {
    let patience = Patience::until(&world.clock, all).briefly();
    let place = world.place();
    let loan = Loan::of(world, &place, &patience).unwrap();
    assert_eq!(world.did(), [], "to find out who has it changes nothing");
    let taken = loan.take(&patience).and_then(|()| loan.stays(&patience));
    let back = loan.give_back(&patience);
    // Chromium marks a text by and by.
    world.pass(Duration::from_millis(100));
    (taken, back, world.did())
}

const TAKE: (One, Did) = (Field, Did::Take);
const LEAVE: (One, Did) = (Field, Did::Leave);
/// The user's field gets the cursor back, and then its mark.
const MINE: [(One, Did); 2] = [(Mine, Did::Take), (Mine, Did::Mark(5, 4))];

#[test]
fn the_user_has_the_cursor_back_with_what_they_had_marked() {
    let address = [(Address, Did::Take), (Address, Did::Mark(2, 3))];
    let of = |parts: &[&[(One, Did)]]| parts.concat();
    for (kind, cursor, typing, steps) in [
        (Kind::Own, Some(Mine), None, of(&[&[TAKE], &MINE])),
        (Kind::WebKit, Some(Mine), None, of(&[&[TAKE], &MINE])),
        (Kind::Chromium, Some(Mine), None, of(&[&[TAKE], &MINE])),
        // The page keeps its own while the user types an address.
        (Kind::WebKit, Some(Mine), Some(Address), of(&[&[TAKE], &MINE, &address])),
        // Where nobody has it, the page hears that the field has lost it.
        (Kind::WebKit, None, None, vec![TAKE, LEAVE]),
        (Kind::WebKit, None, Some(Address), of(&[&[TAKE, LEAVE], &address])),
        (Kind::WebKit, Some(Link), None, vec![TAKE, (Link, Did::Take)]),
        // A letter below its subject.
        (Kind::Letter, Some(Mine), None, of(&[&[TAKE], &MINE])),
    ] {
        let world = World::new(kind, cursor);
        let world = world.with(|inside| inside.window = typing.or(inside.window));
        let before = world.cursor_of_all();
        assert_eq!(lend(&world), (Ok(()), Back::There, steps), "{kind:?} {cursor:?} {typing:?}");
        assert_eq!(world.cursor_of_all(), before, "{kind:?} {cursor:?} {typing:?}");
    }
}

/// The app names nobody of its page then, and in its other window nobody says that they have the cursor.
#[test]
fn a_window_that_the_user_does_not_type_in_has_its_own_cursor_back() {
    for (kind, typing) in [
        (Kind::Own, None),
        (Kind::Letter, None),
        (Kind::WebKit, None),
        (Kind::Chromium, None),
        (Kind::WebKit, Some(Address)),
    ] {
        for (is_typed_in, is_in_front) in [(true, false), (false, true), (false, false)] {
            let world = World::new(kind, Some(Mine)).with(|inside| {
                (inside.is_typed_in, inside.is_in_front) = (is_typed_in, is_in_front);
                inside.window = typing.or(inside.window);
            });
            let before = world.cursor_of_all();
            let (taken, back, _) = lend(&world);
            assert_eq!((taken, back), (Ok(()), Back::There), "{kind:?} {typing:?}");
            assert_eq!(world.cursor_of_all(), before, "{kind:?} {typing:?}");
        }
    }
}

#[test]
fn a_cursor_that_nobody_had_stays_in_the_field_of_an_app_s_own_window() {
    let world = World::new(Kind::Own, None);
    assert_eq!(lend(&world), (Ok(()), Back::Here, vec![TAKE]));
    // One that does not say it is not known for it.
    let world = World::new(Kind::Own, Some(Mine)).with(|inside| inside.odd = vec![Odd::Unsaid]);
    assert_eq!(lend(&world), (Ok(()), Back::Here, vec![TAKE]));
    // Who has it in another window is not known when several say so.
    let world = World::new(Kind::Own, Some(Mine)).with(|inside| {
        (inside.is_typed_in, inside.odd) = (false, vec![Odd::AllEdited]);
    });
    assert_eq!(lend(&world).1, Back::Here);
}

/// It has the cursor already, so nothing is borrowed.
#[test]
fn a_field_that_the_user_is_in_is_known() {
    for (kind, typing) in [(Kind::Own, None), (Kind::WebKit, None), (Kind::WebKit, Some(Address))] {
        let world = World::new(kind, Some(Field));
        let world = world.with(|inside| inside.window = typing.or(inside.window));
        let (patience, place) = (Patience::until(&world.clock, WAITS), world.place());
        assert!(Loan::of(&world, &place, &patience).unwrap().is_theirs(), "{kind:?}");
    }
    let world = World::new(Kind::Own, Some(Mine));
    let (patience, place) = (Patience::until(&world.clock, WAITS), world.place());
    assert!(!Loan::of(&world, &place, &patience).unwrap().is_theirs());
}

#[test]
fn nobody_moves_the_cursor_while_the_user_enters_a_password() {
    let secret = "the user is entering a password in that app";
    for (kind, one, is_typed_in) in [
        (Kind::Own, Mine, true),
        (Kind::Own, Mine, false),
        (Kind::Own, One::Theirs, false),
        (Kind::WebKit, Mine, true),
        (Kind::WebKit, Mine, false),
        (Kind::WebKit, One::Theirs, false),
    ] {
        let world = World::new(kind, Some(Mine)).with(|inside| {
            inside.is_typed_in = is_typed_in;
            inside.secret = Some(one);
        });
        let (patience, place) = (Patience::until(&world.clock, WAITS), world.place());
        let refused = Loan::of(&world, &place, &patience).map(|_| ());
        assert_eq!(refused, Err(Deed::Fill.refused(secret)), "{kind:?} {one:?}");
        assert_eq!(world.did(), []);
    }
}

/// A text would go there instead.
#[test]
fn a_page_that_fetches_its_cursor_back_does_not_let_the_field_have_it() {
    let refused = Err(Deed::Fill.refused("the cursor does not go there"));
    for kind in [Kind::WebKit, Kind::Chromium] {
        for happens in [Happens::Insists, Happens::Ticks] {
            let world = World::new(kind, Some(Mine)).at(0, happens);
            let before = world.cursor_of_all();
            let (taken, back, _) = lend(&world);
            assert_eq!((taken, back), (refused.clone(), Back::There), "{kind:?} {happens:?}");
            assert_eq!(world.cursor_of_all(), before, "{kind:?} {happens:?}");
        }
    }
}

#[test]
fn a_cursor_that_cannot_go_back_is_told() {
    // From the order to take it on.
    let world = World::new(Kind::Own, Some(Mine)).at(6, Happens::Loses(Mine));
    assert_eq!(lend(&world).1, Back::Here);
    // A page is told to let go of it then.
    let world = World::new(Kind::WebKit, Some(Mine)).at(9, Happens::Loses(Mine));
    let (_, back, did) = lend(&world);
    assert_eq!((back, did), (Back::Elsewhere, vec![TAKE, (Mine, Did::Take), LEAVE]));
    for kind in [Kind::Own, Kind::WebKit, Kind::Chromium] {
        let world = World::new(kind, Some(Mine)).field("new");
        let world = world.with(|inside| inside.way = Way::Keeps);
        let (taken, back, did) = lend(&world);
        assert_eq!((taken, back), (Ok(()), Back::Kept), "{kind:?}");
        let tries = did.iter().filter(|(one, did)| (*one, did) == (Mine, &Did::Take));
        assert_eq!(tries.count(), 1, "{kind:?}");
    }
}

/// It does all that it was asked once it goes on.
#[test]
fn an_app_that_says_nothing_is_asked_for_the_cursor_all_the_same() {
    for (kind, typing) in [(Kind::Own, None), (Kind::WebKit, None), (Kind::WebKit, Some(Address))] {
        let world = World::new(kind, Some(Mine));
        let world = world.with(|inside| inside.window = typing.or(inside.window));
        let before = world.cursor_of_all();
        let patience = Patience::until(&world.clock, WAITS);
        let place = world.place();
        let loan = Loan::of(&world, &place, &patience).unwrap();
        loan.take(&patience).unwrap();
        world.inside.borrow_mut().is_silent_for(10_000);
        assert_eq!(loan.give_back(&patience), Back::Unknown);
        assert_ne!(world.cursor_of_all(), before);
        world.pass(Duration::from_secs(10));
        assert_eq!(world.cursor_of_all(), before, "{kind:?} {typing:?}");
    }
    // One that never heard of the text is told apart from one that has begun with something.
    let world = World::new(Kind::Own, Some(Mine));
    let (patience, place) = (Patience::until(&world.clock, WAITS), world.place());
    let loan = Loan::of(&world, &place, &patience).unwrap();
    world.pass(WAITS);
    assert_eq!(loan.take(&patience), Err(Deed::Fill.undone(Silence::Unasked)));
    assert_eq!(world.did(), []);
}

/// An app that keeps the cursor for itself can use up the time in which that is asked back.
#[test]
fn there_is_time_left_to_see_where_the_cursor_is() {
    let keeps = |all| {
        let world = World::new(Kind::Own, Some(Mine)).with(|inside| inside.way = Way::Clings);
        lend_for(&world, Duration::from_millis(all)).1
    };
    assert_eq!([2_000, 300, 200].map(keeps), [Back::Kept; 3]);
}

/// The page keeps its cursor until no time is left for a look at anything.
#[test]
fn the_typing_goes_back_when_there_is_no_time_to_look_for_it() {
    let world = World::new(Kind::WebKit, Some(Mine)).with(|inside| {
        (inside.way, inside.window) = (Way::Clings, Some(Address));
    });
    let (taken, back, did) = lend_for(&world, Duration::from_millis(300));
    assert_eq!((taken, back), (Ok(()), Back::Kept));
    assert!(did.ends_with(&[(Address, Did::Take), (Address, Did::Mark(2, 3))]), "{did:?}");
    assert_eq!(world.cursor_of_all(), (Some(Field), Some(Address), Some((2, 3))));
}

/// With a part of their text marked, the next letter that the user types takes the place of that.
#[test]
fn after_a_letter_of_the_user_s_nothing_is_marked() {
    let part = |start, length| Some(Marked { start, length });
    let says = |is_here, marked, count| {
        let (is_here, count) = (Some(is_here), Some(count));
        Cursor { is_here, marked, count, ..Cursor::default() }
    };
    let had = |marked| Had { one: Mine, cursor: says(true, marked, 17), is_in_a_page: false };
    let left = |count| says(false, None, count);
    // The app marks all of it as the cursor comes back.
    let all = |count: usize| says(true, part(0, count), i64::try_from(count).unwrap());
    assert_eq!(had(part(5, 4)).marked([&left(17), &all(17)]), part(5, 4));
    // The letter took the place of what was marked, or of all of it.
    assert_eq!(had(part(5, 4)).marked([&left(14), &all(14)]), part(6, 0));
    assert_eq!(had(part(5, 0)).marked([&left(18), &all(18)]), part(6, 0));
    assert_eq!(had(part(17, 0)).marked([&left(18), &all(18)]), part(18, 0));
    assert_eq!(had(part(5, 0)).marked([&left(16), &all(16)]), part(4, 0));
    for marked in [part(5, 4), part(17, 0), part(0, 17), None] {
        assert_eq!(had(marked).marked([&left(1), &all(1)]), part(1, 0), "{marked:?}");
    }
    // The user has gone back there and on, also since that was read.
    let theirs = says(true, part(6, 0), 14);
    assert_eq!(had(part(5, 4)).marked([&theirs, &all(14)]), part(6, 0));
    assert_eq!(had(part(5, 4)).marked([&theirs, &all(15)]), part(7, 0));
    // Or somewhere else in it.
    let theirs = says(true, part(2, 0), 14);
    assert_eq!(had(part(5, 4)).marked([&theirs, &all(14)]), part(2, 0));
    // An app that does not say how long its text is has the last word.
    let unsaid = Cursor { count: None, ..all(14) };
    assert_eq!(had(part(5, 4)).marked([&left(17), &unsaid]), None);
}

#[test]
fn a_text_is_counted_as_apps_count_it() {
    assert_eq!(Marked::all("Zoë 👩‍🚀"), Marked { start: 0, length: 9 });
}

/// The one after the field is where a page sends the cursor from there.
#[test]
fn a_page_that_sends_the_cursor_on_gives_it_back() {
    for kind in [Kind::Own, Kind::WebKit, Kind::Chromium] {
        let world = World::new(kind, Some(Mine));
        let before = world.cursor_of_all();
        let (patience, place) = (Patience::until(&world.clock, WAITS), world.place());
        let loan = Loan::of(&world, &place, &patience).unwrap();
        loan.take(&patience).unwrap();
        world.inside.borrow_mut().go_to(Next, true);
        assert_eq!(loan.give_back(&patience), Back::There, "{kind:?}");
        world.pass(Duration::from_millis(100));
        assert_eq!(world.cursor_of_all(), before, "{kind:?}");
    }
}

/// As from digit to digit of a code.
#[test]
fn a_page_that_sends_the_cursor_on_later_gives_it_back_too() {
    let back_at = |nth| {
        let world = World::new(Kind::WebKit, Some(Mine)).at(nth, Happens::Click(Next));
        let (_, back, did) = lend(&world);
        (back, did.len(), world.cursor_of_all())
    };
    let whole = World::new(Kind::WebKit, Some(Mine));
    let before = whole.cursor_of_all();
    assert_eq!(lend(&whole).2, [&[TAKE][..], &MINE].concat());
    // The page can send it on right after that, and with the last two questions it is looked at.
    let looks = whole.asked.get() - 2;
    let again: Vec<_> = (0..looks).map(back_at).filter(|(_, did, _)| *did > 3).collect();
    assert_eq!(again, [(Back::There, 5, before)]);
    for nth in looks..looks + 2 {
        assert_eq!(back_at(nth).0, Back::Elsewhere, "{nth}");
    }
}

/// All that the Tab key goes to can be many hundred links.
#[test]
fn a_page_is_asked_for_its_fields_first() {
    for (cursor, searches) in [
        (Some(Mine), &[Search::Fields][..]),
        (Some(Link), &[Search::Fields, Search::All]),
        (None, &[Search::Fields, Search::All]),
    ] {
        let world = World::new(Kind::WebKit, cursor);
        assert_eq!(lend(&world).0, Ok(()));
        assert_eq!(world.searches.take(), searches, "{cursor:?}");
    }
}

#[test]
fn only_what_the_user_can_write_in_has_the_cursor() {
    let is_window = |role: &str| Cursor { role: role.to_owned(), ..Cursor::default() }.is_window();
    for role in ["AXApplication", "AXWindow", "AXSheet"] {
        assert!(is_window(role), "{role}");
    }
    assert!(!is_window("AXTextField") && !is_window("AXWebArea"));
    assert!(is_line("AXTextField") && is_line("AXComboBox") && !is_line("AXTextArea"));
}
