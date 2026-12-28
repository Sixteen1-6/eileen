//! What a field holds after a text was put there, and what has become of all else by then.

use std::collections::BTreeSet;
use std::sync::Mutex;
use std::time::Duration;

use eileen_platform::PlatformError;
use eileen_stdx::clock::Clock as _;

use super::{Back, Filling, Held, MOST, Room, Search, Shown, Written, fill, seen, unless_moved};
use crate::cursor::made_up::{Did, Happens, Kind, Odd, One, Way, World};
use crate::elements::Said;
use crate::patience::Patience;
use crate::roles::{Can, Holder};
use crate::within::{Deed, MISSING};

use One::{Address, Field, Link, Mine, Next};

/// How long the caller waits.
const WAITS: Duration = Duration::from_secs(2);

const TAKE: (One, Did) = (Field, Did::Take);
const MINE: [(One, Did); 2] = [(Mine, Did::Take), (Mine, Did::Mark(5, 4))];

/// What was looked at after a text was put there, what the field held then, and what else has changed.
type Told = (String, Option<String>, Vec<String>);
type Came = Result<Told, PlatformError>;

/// Puts a text into the field of an app where nobody has put any before.
fn put(world: &World, room: Room, text: &str) -> Came {
    put_again(world, room, text, &Mutex::new(Written::new()))
}

fn put_again(world: &World, room: Room, text: &str, written: &Mutex<Written<One>>) -> Came {
    let patience = Patience::until(&world.clock, WAITS).briefly();
    let told = fill(world, &world.place(), (room, text), written, &patience)?;
    let observed = told.observed.get();
    let now = observed.get("now").unwrap_or(observed);
    let also = observed.get("also").and_then(|also| also.as_array()).into_iter().flatten();
    let also = also.filter_map(|it| it.as_str()).map(ToOwned::to_owned).collect();
    Ok((told.kind, now.as_str().map(ToOwned::to_owned), also))
}

fn told(kind: &str, now: Option<&str>, also: &[&str]) -> Told {
    let also = also.iter().copied().map(ToOwned::to_owned).collect();
    (kind.to_owned(), now.map(ToOwned::to_owned), also)
}

fn refused(reason: &'static str) -> Came {
    Err(Deed::Fill.refused(reason))
}

fn hold(text: &str) -> (One, Did) {
    (Field, Did::Hold(Held::Text(text.to_owned())))
}

fn replace(length: usize, text: &str) -> (One, Did) {
    (Field, Did::Replace(0, length, text.to_owned()))
}

#[test]
fn a_text_goes_in_while_the_field_has_the_cursor() {
    let of = |parts: &[&[(One, Did)]]| parts.concat();
    for (kind, cursor, also, steps) in [
        (Kind::Own, Some(Mine), &[][..], of(&[&[TAKE, hold("new")], &MINE])),
        (Kind::Own, None, &["here"], vec![TAKE, hold("new")]),
        // A page that the user only reads does not say that it gets the typing.
        (Kind::Letter, None, &["here"], vec![TAKE, hold("new")]),
        // What it is to hold would go to whoever has the cursor.
        (Kind::WebKit, Some(Mine), &[], of(&[&[TAKE, replace(0, "new")], &MINE])),
        (Kind::WebKit, None, &[], vec![TAKE, replace(0, "new"), (Field, Did::Leave)]),
        (Kind::Chromium, None, &[], vec![TAKE, hold("new"), (Field, Did::Leave)]),
        // The user is there already.
        (Kind::Own, Some(Field), &[], vec![hold("new")]),
        (Kind::WebKit, Some(Field), &[], vec![replace(0, "new")]),
    ] {
        let world = World::new(kind, cursor).field("");
        let before = put(&world, Room::Line, "new");
        assert_eq!(before, Ok(told("holds", Some("new"), also)), "{kind:?} {cursor:?}");
        assert_eq!(world.did(), steps, "{kind:?} {cursor:?}");
        assert_eq!(world.text(Field).as_deref(), Some("new"));
    }
}

#[test]
fn a_text_of_the_user_s_that_is_gone_is_told() {
    let written = Mutex::new(Written::new());
    let world = World::new(Kind::WebKit, Some(Mine));
    let next = |text: &str| put_again(&world, Room::Line, text, &written);
    assert_eq!(next("new"), Ok(told("holds", Some("new"), &["replaced"])));
    // This one was put there from here.
    assert_eq!(next("newer"), Ok(told("holds", Some("newer"), &[])));
    assert_eq!(world.did().iter().filter(|did| **did == replace(3, "newer")).count(), 1);
    world.inside.borrow_mut().parts.get_mut(&Field).unwrap().text = "newer, by me".to_owned();
    let world_did = || world.did().len();
    world_did();
    assert_eq!(put_again(&world, Room::Line, "newer, by me", &written).unwrap().0, "holds");
    assert_eq!(world_did(), 0, "it is there already, so its app is not asked for anything");
    let now = put_again(&world, Room::Line, "", &written);
    assert_eq!(now, Ok(told("holds", Some(""), &["replaced"])));
    let blank = World::new(Kind::Own, Some(Mine)).field(" ");
    assert_eq!(put(&blank, Room::Line, "new"), Ok(told("holds", Some("new"), &[])));
}

/// The whole of a letter would go at once.
#[test]
fn what_the_user_has_written_in_several_lines_stays() {
    let theirs = refused("the user can have written what is in it");
    let written = Mutex::new(Written::new());
    let put = |world: &World, text: &str| put_again(world, Room::Lines, text, &written);
    let world = World::new(Kind::WebKit, Some(Mine));
    assert_eq!(put(&world, "new"), theirs);
    assert_eq!(world.did(), []);
    let world = world.field(" \n");
    assert_eq!(put(&world, "Dear Kim"), Ok(told("holds", Some("Dear Kim"), &[])));
    assert_eq!(put(&world, "Dear Ana"), Ok(told("holds", Some("Dear Ana"), &[])));
    // The user goes on writing there.
    let world = world.field("Dear Ana, how are you?");
    assert_eq!(put(&world, "Dear Kim"), theirs);
    world.did();
    let now = put(&world, "Dear Ana, how are you?");
    assert_eq!(now, Ok(told("holds", Some("Dear Ana, how are you?"), &[])));
    assert_eq!(world.did(), [], "it holds that already");
    // One that is written while the cursor is on its way there stays too.
    let calm = World::new(Kind::Own, Some(Mine)).field("");
    assert_eq!(put(&calm, "Dear Kim").unwrap().0, "holds");
    let asked = calm.asked.get();
    let is_theirs = |nth| {
        let world = World::new(Kind::Own, Some(Mine)).field("").at(nth, Happens::Letter);
        let came = put(&world, "Dear Kim");
        (came == theirs && world.text(Field).as_deref() == Some("x")).then_some(world)
    };
    let stays: Vec<World> = (0..asked).filter_map(is_theirs).collect();
    assert!(!stays.is_empty());
    for world in stays {
        let mine = World::new(Kind::Own, Some(Mine)).cursor_of_all();
        assert_eq!(world.cursor_of_all(), mine, "the user has their cursor back");
    }
}

/// An app writes a text in its own way, and the user can go on in it.
#[test]
fn only_a_text_from_here_is_known_afterwards() {
    let after = |world: World, now: &str| {
        let written = Mutex::new(Written::new());
        let came = put_again(&world.field(""), Room::Lines, "new", &written);
        (came.unwrap().0, written.into_inner().unwrap().has(&Field, now))
    };
    let known = |way: Way, now: &str| {
        let world = World::new(Kind::WebKit, Some(Mine)).with(|inside| inside.way = way);
        after(world, now).1
    };
    assert!(known(Way::Takes, "new"));
    // An app that says nothing takes it when it goes on.
    let silent = World::new(Kind::Own, Some(Field)).at(6, Happens::Silent(10_000));
    assert_eq!(after(silent, "new"), ("begun".to_owned(), true));
    assert!(!known(Way::Writes, "New") && !known(Way::Writes, "new"));
    assert!(!known(Way::Refuses, "") && !known(Way::Clears, ""));
}

#[test]
fn the_answer_is_what_the_field_holds_in_the_end() {
    let after = |kind, way| {
        let world = World::new(kind, Some(Mine)).with(|inside| inside.way = way);
        put(&world, Room::Line, "new")
    };
    for kind in [Kind::WebKit, Kind::Chromium] {
        assert_eq!(after(kind, Way::Refuses), Ok(told("kept", Some("old"), &[])), "{kind:?}");
        assert_eq!(after(kind, Way::Writes), Ok(told("holds", Some("New"), &["replaced"])));
        assert_eq!(after(kind, Way::Clears), Ok(told("holds", Some(""), &["replaced"])));
        assert_eq!(after(kind, Way::SendsOn), Ok(told("holds", Some("new"), &["replaced"])));
    }
    assert_eq!(after(Kind::Own, Way::Refuses), Ok(told("kept", Some("old"), &[])));
    let untold = World::new(Kind::Own, Some(Mine)).with(|inside| inside.odd.push(Odd::Untold));
    assert_eq!(put(&untold, Room::Line, "new"), Ok(told("answered", None, &[])));
    assert_eq!(after(Kind::Own, Way::Shows), Ok(told("holds", Some("new"), &["replaced"])));
    // One can be slow, or say nothing until little time is left.
    for cursor in [Mine, Field] {
        let slow = World::new(Kind::Chromium, Some(cursor)).with(|inside| inside.lag = 200);
        let holds = told("holds", Some("new"), &["replaced"]);
        assert_eq!(put(&slow, Room::Line, "new"), Ok(holds), "{cursor:?}");
    }
    let late = World::new(Kind::Own, Some(Field)).with(|inside| inside.way = Way::Refuses);
    let late = late.at(6, Happens::Silent(1_600));
    assert_eq!(put(&late, Room::Line, "new"), Ok(told("kept", Some("old"), &[])));
    // Of one in a page of WebKit's nobody knows how much is to go.
    let untold = World::new(Kind::WebKit, Some(Mine)).with(|inside| inside.odd.push(Odd::Untold));
    let error = refused("its app does not tell what is in it");
    assert_eq!(put(&untold, Room::Line, "new"), error);
    // Names that the user has put into a mail could not be told, nor put back.
    let named = World::new(Kind::Own, Some(Mine)).with(|inside| inside.odd.push(Odd::Named));
    assert_eq!((put(&named, Room::Line, "Ana"), named.did()), (error, vec![]));
    assert_eq!(put(&named.field(""), Room::Line, "Ana"), Ok(told("answered", None, &[])));
}

/// The user would go on writing in the wrong field.
#[test]
fn what_an_app_keeps_the_cursor_for_goes_back() {
    let undone = refused(UNDONE);
    for kind in [Kind::Own, Kind::WebKit, Kind::Chromium] {
        for (way, text) in
            [Way::Keeps, Way::Recalls].into_iter().flat_map(|way| [(way, ""), (way, "old")])
        {
            let world = World::new(kind, Some(Mine)).field(text).with(|inside| inside.way = way);
            let before = world.cursor_of_all();
            assert_eq!(put(&world, Room::Line, "new"), undone, "{kind:?} {way:?} {text:?}");
            // Until then the user's letters go to the wrong field.
            let took = Duration::from_nanos(world.clock.mono().0);
            assert!(took < Duration::from_millis(1_100), "{kind:?} {way:?} {took:?}");
            world.pass(Duration::from_millis(100));
            assert_eq!(world.text(Field).as_deref(), Some(text));
            assert_eq!(world.cursor_of_all(), before, "{kind:?} {way:?} {text:?}");
        }
    }
    // Where nobody had it, nothing is wrong with that. Some keep it whatever is there, and some do not
    // let go of the text either.
    for (cursor, way, came) in [
        (None, Way::Keeps, told("holds", Some("new"), &["replaced", "here"])),
        (Some(Mine), Way::Clings, told("kept", Some("old"), &["here"])),
        (Some(Mine), Way::Sticks, told("holds", Some("new"), &["replaced", "here"])),
    ] {
        let world = World::new(Kind::Own, cursor).with(|inside| inside.way = way);
        assert_eq!(put(&world, Room::Line, "new"), Ok(came), "{way:?}");
    }
    // What nobody can read stays.
    let untold = World::new(Kind::Own, Some(Mine));
    let untold = untold.with(|inside| (inside.way, inside.odd) = (Way::Keeps, vec![Odd::Untold]));
    assert_eq!(put(&untold, Room::Line, "new"), Ok(told("answered", None, &["here"])));
    assert_eq!(untold.text(Field).as_deref(), Some("new"));
}

#[test]
fn a_field_that_cannot_tell_where_the_cursor_is_is_filled_in_too() {
    // One of several lines, in a window that does not get the typing.
    let world = World::new(Kind::Long, Some(Mine)).field("");
    let world = world.with(|inside| inside.is_typed_in = false);
    let before = world.cursor_of_all();
    assert_eq!(put(&world, Room::Lines, "Dear Kim"), Ok(told("holds", Some("Dear Kim"), &[])));
    assert_eq!(world.cursor_of_all(), before);
}

/// Where the user has begun a number, an app can keep the cursor until that is whole.
#[test]
fn nothing_goes_in_when_the_user_s_own_field_keeps_the_cursor() {
    for kind in [Kind::Own, Kind::WebKit, Kind::Chromium] {
        let world = World::new(kind, Some(Mine)).with(|inside| inside.odd.push(Odd::Stays));
        let before = world.cursor_of_all();
        let refused = refused("the cursor does not go there");
        assert_eq!(put(&world, Room::Line, "new"), refused, "{kind:?}");
        assert_eq!(world.text(Field).as_deref(), Some("old"));
        assert_eq!(world.cursor_of_all(), before, "{kind:?}");
    }
}

/// An app says nothing for up to half a second while one of its windows minimizes.
#[test]
fn an_app_that_is_busy_for_a_while_is_waited_for() {
    for (kind, text) in [(Kind::Own, "old"), (Kind::WebKit, "old"), (Kind::WebKit, "")] {
        let world = || World::new(kind, Some(Mine)).field(text);
        let calm = world();
        let came = put(&calm, Room::Line, "new");
        assert_eq!(came.as_ref().unwrap().0, "holds");
        for nth in 0..calm.asked.get() {
            let busy = world().at(nth, Happens::Silent(800));
            assert_eq!(put(&busy, Room::Line, "new"), came, "{kind:?} {text:?} {nth}");
        }
    }
}

/// The user can take that away at any time. A text that went in by then is there.
#[test]
fn nobody_says_that_a_text_is_in_when_nobody_may_put_it_there() {
    for kind in [Kind::Own, Kind::WebKit] {
        let calm = World::new(kind, Some(Mine));
        assert_eq!(put(&calm, Room::Line, "new").unwrap().0, "holds");
        for nth in 0..calm.asked.get() {
            let world = World::new(kind, Some(Mine)).at(nth, Happens::Forbids);
            let came = put(&world, Room::Line, "new");
            let is_in = world.text(Field).as_deref() == Some("new");
            assert_eq!(came.is_ok(), is_in, "{kind:?} {nth}: {came:?}");
        }
    }
}

/// The user can write there until the text comes.
#[test]
fn what_the_field_held_right_before_is_kept_too() {
    let world = || World::new(Kind::Own, Some(Field)).with(|inside| inside.way = Way::Refuses);
    let calm = world();
    assert_eq!(put(&calm, Room::Line, "new"), Ok(told("kept", Some("old"), &[])));
    let after_a_letter = |nth| put(&world().at(nth, Happens::Letter), Room::Line, "new").unwrap();
    // That is seen up to the second look at the field, which is the fourth question.
    for nth in 1..4 {
        assert_eq!(after_a_letter(nth), told("kept", Some("xold"), &[]), "{nth}");
    }
}

/// The user can go to the field themselves, and an app can be so slow that nobody would have the cursor
/// back in time.
#[test]
fn a_text_stays_once_the_user_clicks_on_it_or_when_little_time_is_left() {
    let stays = |also: &[&str]| Ok(told("holds", Some("new"), &[&["replaced"], also].concat()));
    let calm = World::new(Kind::Own, Some(Mine));
    assert_eq!(put(&calm, Room::Line, "new"), stays(&[]));
    // The last three questions are the second look at the field, at its cursor, and at the user's own.
    for left in 1..=3 {
        let nth = calm.asked.get() - left;
        let clicked = World::new(Kind::Own, Some(Mine)).at(nth, Happens::Click(Field));
        assert_eq!(put(&clicked, Room::Line, "new"), stays(&["here"]), "{left}");
    }
    // What was known before counts when the app says nothing in the end.
    for left in 1..=2 {
        let nth = calm.asked.get() - left;
        let silent = World::new(Kind::Own, Some(Mine)).at(nth, Happens::Silent(10_000));
        assert_eq!(put(&silent, Room::Line, "new"), stays(&[]), "{left}");
    }
    for (kind, way, silent, came) in [
        (Kind::Own, Way::Recalls, 900, refused(UNDONE)),
        (Kind::Own, Way::Recalls, 1_100, stays(&["here"])),
        // To look for the cursor does not take the time in which the text is taken out.
        (Kind::WebKit, Way::Keeps, 640, refused(UNDONE)),
    ] {
        let world = World::new(kind, Some(Mine)).with(|inside| inside.way = way);
        let world = world.at(20, Happens::Silent(silent));
        assert_eq!(put(&world, Room::Line, "new"), came, "{way:?} {silent}");
    }
}

/// The user can have written in the field in the meantime.
#[test]
fn what_goes_back_is_what_was_there_right_before() {
    let world = || World::new(Kind::Own, Some(Mine)).with(|inside| inside.way = Way::Keeps);
    let calm = world();
    let undone = put(&calm, Room::Line, "new");
    let after_a_letter = |nth| {
        let world = world().at(nth, Happens::Letter);
        (put(&world, Room::Line, "new") == undone).then(|| world.text(Field)).flatten()
    };
    let texts: BTreeSet<String> = (0..calm.asked.get()).filter_map(after_a_letter).collect();
    assert_eq!(texts, ["old", "x"].map(ToOwned::to_owned).into());
}

/// In that moment nobody can tell where it goes, so it is looked for and taken out again.
#[test]
fn a_text_goes_astray_only_in_the_moment_in_which_it_is_put_there() {
    let calm = World::new(Kind::WebKit, Some(Mine)).field("");
    assert_eq!(put(&calm, Room::Line, "new"), Ok(told("holds", Some("new"), &[])));
    let fetched = |nth| {
        let world = World::new(Kind::WebKit, Some(Mine)).field("").at(nth, Happens::Fetches);
        put(&world, Room::Line, "new")
    };
    let astray = refused("its page took the cursor back, so nothing has changed");
    let count = (0..calm.asked.get()).filter(|nth| fetched(*nth) == astray).count();
    assert_eq!(count, 1);
}

/// To look through a page takes time.
#[test]
fn a_page_is_looked_through_only_for_a_text_that_can_go_astray() {
    for (kind, text, searches) in
        [(Kind::WebKit, "", 2), (Kind::WebKit, "old", 1), (Kind::Chromium, "", 1)]
    {
        let world = World::new(kind, Some(Mine)).field(text);
        assert_eq!(put(&world, Room::Line, "new").unwrap().0, "holds");
        assert_eq!(world.searches.take(), vec![Search::Fields; searches], "{kind:?} {text:?}");
    }
}

#[test]
fn what_nobody_can_find_or_ask_is_left_alone() {
    let gone = World::new(Kind::Own, Some(Mine)).at(0, Happens::Loses(Field));
    assert_eq!((put(&gone, Room::Line, "new"), gone.did()), (Err(MISSING), vec![]));
    let hangs = World::new(Kind::Own, Some(Mine)).at(0, Happens::Silent(10_000));
    let busy = refused("its app did not answer in time, so nothing was done");
    assert_eq!((put(&hangs, Room::Line, "new"), hangs.did()), (busy, vec![]));
}

#[test]
fn what_else_has_changed_is_told_beside_what_the_field_holds() {
    let seen = |now: Held, also: &[&str]| {
        let told = seen(Shown::Holds, now, also);
        assert_eq!(told.kind, "holds");
        told.observed.into_inner().to_string()
    };
    let new = || Held::Text("new".to_owned());
    assert_eq!(seen(new(), &[]), r#""new""#);
    assert_eq!(seen(new(), &["replaced", "here"]), r#"{"also":["replaced","here"],"now":"new"}"#);
    assert_eq!(seen(Held::Number(4.5), &[]), "4.5");
    assert_eq!(seen(Held::Untold, &["moved"]), r#"{"also":["moved"],"now":null}"#);
}

const UNDONE: &str = "its app does not take that there, so nothing has changed";
const MOVED: &str = "its app has moved the user's cursor, and nothing else was done";

/// What the user has begun in their own field, and what is in the one above the page.
const MINE_BEFORE: &str = "what I have begun";
const ADDRESS: &str = "example.com";

/// Who has the cursor of the page and that of the window, and what is marked there.
type Cursors = (Option<One>, Option<One>, Option<(usize, usize)>);

/// How an app stands when a text comes.
#[derive(Debug, Clone, Copy)]
struct Start {
    kind: Kind,
    cursor: Option<One>,
    /// Where the typing goes, if not into the page.
    typing: Option<One>,
    is_typed_in: bool,
    is_in_front: bool,
    text: &'static str,
}

impl Start {
    fn all(kind: Kind) -> Vec<Self> {
        let (cursors, typings) = match kind {
            Kind::Own | Kind::Long => (&[Some(Mine), Some(Field), None][..], &[None][..]),
            Kind::Letter => (&[Some(Mine), None][..], &[None][..]),
            Kind::WebKit | Kind::Chromium => {
                (&[Some(Mine), Some(Field), Some(Link), None][..], &[None, Some(Address)][..])
            }
        };
        let mut all = Vec::new();
        for (is_typed_in, is_in_front) in [(true, true), (true, false), (false, true)] {
            for text in ["", "old"] {
                for (cursor, typing) in cursors
                    .iter()
                    .flat_map(|cursor| typings.iter().map(move |typing| (cursor, typing)))
                {
                    let (cursor, typing) = (*cursor, *typing);
                    all.push(Self { kind, cursor, typing, is_typed_in, is_in_front, text });
                }
            }
        }
        all
    }

    fn world(self, way: Way) -> World {
        World::new(self.kind, self.cursor).field(self.text).with(|inside| {
            inside.way = way;
            inside.window = self.typing.or(inside.window);
            (inside.is_typed_in, inside.is_in_front) = (self.is_typed_in, self.is_in_front);
        })
    }

    /// Puts a text there while something happens, and says what is wrong after that.
    fn wrong(self, way: Way, at: Option<(usize, Happens)>) -> Option<String> {
        let world = self.world(way);
        let world = if let Some((nth, happens)) = at { world.at(nth, happens) } else { world };
        let before = world.cursor_of_all();
        let clock = Patience::until(&world.clock, WAITS + Duration::from_millis(20));
        let came = put(&world, Room::Line, "new");
        let is_late = clock.is_over();
        // An app that said nothing goes on, and does all that it was asked.
        world.pass(Duration::from_secs(12));
        let after = After { start: self, happens: at.map(|(_, happens)| happens), came, world };
        let wrong = is_late.then_some("it took too long");
        let wrong = wrong.or_else(|| after.wrong_text()).or_else(|| after.wrong_cursor(before))?;
        let After { came, world, .. } = after;
        let now = [Mine, Field, Next, Address].map(|one| world.text(one));
        let (did, cursor) = (world.did(), world.cursor_of_all());
        Some(format!("{wrong}: {self:?} {way:?} {at:?}: {came:?}, {now:?}, {cursor:?}, {did:?}"))
    }
}

/// How an app stands once it is done with a text and with all that happened meanwhile.
struct After {
    start: Start,
    happens: Option<Happens>,
    came: Came,
    world: World,
}

impl After {
    /// Whether the app said nothing until so little time was left that nobody can know what came of the
    /// text. One that keeps the text and the cursor is asked again and again.
    fn is_silent(&self) -> bool {
        let inside = self.world.inside.borrow();
        let least = match inside.way {
            Way::Clings | Way::Sticks => 1_000,
            Way::Keeps => 800,
            Way::Takes
            | Way::Refuses
            | Way::SendsOn
            | Way::Writes
            | Way::Clears
            | Way::Recalls
            | Way::Shows => 600,
        };
        match self.happens {
            Some(Happens::Silent(_)) => u128::from(inside.silent_until) + least > WAITS.as_millis(),
            happens => matches!(happens, Some(Happens::Slows(_) | Happens::Forbids)),
        }
    }

    /// Whether the text was taken out again though its app takes it. It cannot be told from one that keeps
    /// the cursor for it when the page, or the user, has gone to the field in just that moment.
    fn is_undone(&self) -> bool {
        let is_kept = match self.world.inside.borrow().way {
            Way::Keeps | Way::Recalls | Way::Clings | Way::Sticks => true,
            Way::Takes | Way::Refuses | Way::SendsOn | Way::Writes | Way::Clears | Way::Shows => {
                self.happens == Some(Happens::Click(Field)) || self.is_fetched()
            }
        };
        !is_kept && self.came == refused(UNDONE)
    }

    fn loses(&self, one: One) -> bool {
        self.happens == Some(Happens::Loses(one))
    }

    /// Whether one that is still there holds something else than this.
    fn is_other(&self, one: One, held: &str) -> bool {
        self.world.text(one).is_some_and(|now| now != held)
    }

    /// What is wrong with the texts, if anything is.
    fn wrong_text(&self) -> Option<&'static str> {
        let Self { start, happens, came, world } = self;
        let mine = (!self.loses(Mine)).then(|| world.inside.borrow().mine.clone());
        if world.text(Mine) != mine {
            return Some("the user's text has changed");
        }
        let is_letter = *happens == Some(Happens::Letter);
        if !is_letter && (self.is_other(Next, "") || self.is_other(Address, ADDRESS)) {
            return Some("a text went into another field");
        }
        // What is told was so when the field was looked at last. After that the user can write on in it,
        // and its app can take it away.
        let but_the_letter = |text: String| if is_letter { text.replace('x', "") } else { text };
        let field = world.text(Field).map(but_the_letter);
        let is_written_over = is_letter && field.as_deref() == Some("");
        let is_later = is_written_over || (self.loses(Field) && field.is_none());
        let is_old = field.as_deref() == Some(start.text) || is_later;
        let is_true = match came {
            Ok((kind, now, _)) => match kind.as_str() {
                "holds" => field == now.clone().map(but_the_letter) || is_later,
                "kept" => is_old,
                "gone" => field.is_none(),
                "begun" => self.is_silent(),
                _ => false,
            },
            Err(PlatformError::Refused { .. }) => is_old && !self.is_undone(),
            Err(PlatformError::DeadlineExceeded { .. }) => self.is_silent(),
            Err(error) => *error == MISSING && field.is_none(),
        };
        (!is_true).then_some("the answer is not true")
    }

    /// Where the cursor is by what is told, or nothing when nobody knows it.
    fn told(&self) -> Option<&str> {
        let is_cursor = |also: &&str| ["here", "moved"].contains(also);
        match &self.came {
            Ok((kind, _, also)) => {
                let told = also.iter().map(String::as_str).find(is_cursor);
                told.or_else(|| (kind != "begun").then_some("there"))
            }
            Err(PlatformError::DeadlineExceeded { .. }) => None,
            Err(error) if *error == Deed::Fill.refused(MOVED) => Some("moved"),
            Err(_) => Some("there"),
        }
    }

    /// Whether the page, or the app, has fetched its cursor from where the user had it.
    fn is_fetched(&self) -> bool {
        let fetches = [Happens::Fetches, Happens::Insists, Happens::Ticks];
        self.happens.is_some_and(|happens| fetches.contains(&happens))
            && self.start.cursor != Some(Mine)
    }

    /// Whether the field can tell that it has the cursor. One of several lines cannot in a window that
    /// does not get the typing.
    fn can_tell(&self) -> bool {
        self.start.kind != Kind::Long || self.start.is_typed_in
    }

    /// Whether anybody can know who had the cursor.
    fn is_known(&self) -> bool {
        let Start { kind, cursor, .. } = self.start;
        let is_lost = self.loses(Field) && cursor == Some(Field);
        let is_named = match kind {
            Kind::Own | Kind::Letter => cursor.is_some(),
            Kind::Long => cursor.is_some_and(|cursor| self.can_tell() || cursor != Field),
            Kind::WebKit | Kind::Chromium => true,
        };
        is_named && !is_lost && !self.is_fetched()
    }

    /// What is wrong with the cursor, if anything is: it has to be where it was, or the answer has to say
    /// that it is not. That it says so has to be true as well.
    fn wrong_cursor(&self, before: Cursors) -> Option<&'static str> {
        let Start { kind, cursor, .. } = self.start;
        let (page, window, marked) = self.world.cursor_of_all();
        let is_there = (page, window) == (before.0, before.1);
        let is_in_it = [page, window].contains(&Some(Field));
        let typed = if window == Some(One::Page) { page } else { window };
        // Nobody hears what an app does with it once it goes on.
        let is_later = match self.world.inside.borrow().way {
            Way::Keeps | Way::Recalls | Way::Clings | Way::Sticks => self.is_silent(),
            Way::SendsOn => self.is_silent() && cursor == Some(Field),
            Way::Takes | Way::Refuses | Way::Writes | Way::Clears | Way::Shows => false,
        };
        let is_marked = marked == before.2 || cursor == Some(Field);
        match (self.happens, self.told()) {
            // The user has it where they want it, or it cannot go back.
            (Some(Happens::Click(_) | Happens::Loses(Mine)), _)
            | (Some(Happens::Forbids), None) => None,
            // What is told was so when it was looked at last.
            (_, Some("here")) if is_later || self.is_fetched() || !self.can_tell() => None,
            (_, Some("here")) => (!is_in_it).then_some("the cursor is not in it"),
            (_, Some("moved")) => {
                (is_there && self.is_known()).then_some("the cursor is where it was")
            }
            _ if matches!(kind, Kind::WebKit | Kind::Chromium) && window != before.1 => {
                Some("the typing is gone")
            }
            (Some(Happens::Letter), _) if is_there => {
                // The user goes on behind it, if they have written it where they write now.
                let is_new = |(one, before)| typed == Some(one) && self.is_other(one, before);
                let is_written_in = [(Mine, MINE_BEFORE), (Address, ADDRESS)].map(is_new);
                let text = typed.and_then(|one| self.world.text(one)).unwrap_or_default();
                let is_behind = marked == text.rfind('x').map(|nth| (nth + 1, 0));
                let is_marked = if is_written_in.contains(&true) { is_behind } else { is_marked };
                (!is_marked).then_some("the user's next letter goes somewhere else")
            }
            _ if is_there => (!is_marked).then_some("the mark is gone"),
            (_, told) if is_later || !self.is_known() => {
                (is_in_it && told.is_some() && !is_later).then_some("the cursor is in it")
            }
            _ => Some("the cursor is gone"),
        }
    }
}

const WAYS: [Way; 9] = [
    Way::Takes,
    Way::Refuses,
    Way::SendsOn,
    Way::Writes,
    Way::Clears,
    Way::Keeps,
    Way::Recalls,
    Way::Clings,
    Way::Sticks,
];

/// Whatever happens at whichever question, nothing of the user's is lost, and the answer is true.
/// `typing` is where the typing goes, if not into the page.
fn whatever_happens(kind: Kind, typing: Option<One>) {
    let (mut count, mut wrong) = (0, Vec::new());
    for start in Start::all(kind).into_iter().filter(|start| start.typing == typing) {
        for way in WAYS {
            wrong.extend(start.wrong(way, None));
            let calm = start.world(way);
            let _came = put(&calm, Room::Line, "new");
            for nth in 0..calm.asked.get() {
                let always = [
                    Happens::Slows(40),
                    Happens::Slows(150),
                    Happens::Silent(300),
                    Happens::Silent(1_000),
                    Happens::Silent(1_300),
                    Happens::Silent(10_000),
                    Happens::Forbids,
                ];
                let others = [
                    Happens::Loses(Mine),
                    Happens::Loses(Field),
                    Happens::Letter,
                    Happens::Click(Next),
                    Happens::Click(Field),
                ];
                // Nobody fetches the cursor for two fields.
                let fetches = [Happens::Fetches, Happens::Insists, Happens::Ticks];
                let (others, fetches) = match way {
                    Way::Takes => (&others[..], &fetches[..]),
                    Way::Keeps => (&others[..], &fetches[..1]),
                    Way::Recalls => (&others[..], &[][..]),
                    Way::Refuses
                    | Way::SendsOn
                    | Way::Writes
                    | Way::Clears
                    | Way::Clings
                    | Way::Sticks
                    | Way::Shows => (&[][..], &fetches[..1]),
                };
                for happens in always.iter().chain(others).chain(fetches) {
                    wrong.extend(start.wrong(way, Some((nth, *happens))));
                    count += 1;
                }
            }
        }
    }
    let first = wrong.iter().take(5).cloned().collect::<Vec<_>>().join("\n");
    assert!(wrong.is_empty(), "{} of {count} went wrong:\n{first}", wrong.len());
    assert!(count > 1_000, "{count}");
}

#[test]
fn whatever_happens_in_an_app_s_own_window_nothing_of_the_user_s_is_lost() {
    whatever_happens(Kind::Own, None);
}

#[test]
fn whatever_happens_in_a_field_of_several_lines_nothing_of_the_user_s_is_lost() {
    whatever_happens(Kind::Long, None);
}

#[test]
fn whatever_happens_above_a_letter_nothing_of_the_user_s_is_lost() {
    whatever_happens(Kind::Letter, None);
}

#[test]
fn whatever_happens_in_a_page_of_webkit_s_nothing_of_the_user_s_is_lost() {
    whatever_happens(Kind::WebKit, None);
}

#[test]
fn whatever_happens_below_an_address_in_webkit_nothing_of_the_user_s_is_lost() {
    whatever_happens(Kind::WebKit, Some(Address));
}

#[test]
fn whatever_happens_in_a_page_of_chromium_s_nothing_of_the_user_s_is_lost() {
    whatever_happens(Kind::Chromium, None);
}

#[test]
fn whatever_happens_below_an_address_in_chromium_nothing_of_the_user_s_is_lost() {
    whatever_happens(Kind::Chromium, Some(Address));
}

#[test]
fn a_field_is_what_it_says_that_it_is() {
    let room = |role: &str, can_set: bool, is_grey: bool| {
        let (role, can) = (role.to_owned(), Can { set: can_set, ..Can::default() });
        let said = Said::<()> { role, is_grey, can, ..Said::default() };
        let window = eileen_contracts::desktop::WindowRef { hwnd: 1, pid: 2 };
        Room::of(&said, &said.info(Holder::Other, window).patterns)
    };
    assert_eq!(room("AXTextField", true, false), Ok(Room::Line));
    assert_eq!(room("AXComboBox", true, false), Ok(Room::Line));
    assert_eq!(room("AXTextArea", true, false), Ok(Room::Lines));
    assert_eq!(room("AXSlider", true, false), Ok(Room::Scale));
    for (can_set, is_grey) in [(true, true), (false, false)] {
        let refused = room("AXTextField", can_set, is_grey);
        assert!(matches!(refused, Err(PlatformError::Refused { .. })), "{refused:?}");
    }
}

#[test]
fn an_answer_says_no_more_than_what_is_known() {
    let world = World::new(Kind::Own, Some(Mine));
    let (patience, place) = (Patience::until(&world.clock, WAITS), world.place());
    let (written, wanted) = (Mutex::new(Written::new()), Held::Text("new".to_owned()));
    let (app, room) = (&world, Room::Line);
    let filling =
        Filling { app, place: &place, room, wanted, written: &written, patience: &patience };
    let told = |back| {
        let now = (Shown::Holds, Held::Text("new".to_owned()));
        filling.told(now, (&Held::Text(String::new()), back))
    };
    let holds = seen(Shown::Holds, Held::Text("new".to_owned()), &[]);
    assert_eq!(told(Back::There), holds);
    // Nobody knows where the cursor is.
    assert_eq!(told(Back::Unknown), seen(Shown::Begun, Held::Untold, &[]));
}

/// What did go somewhere is told before anything else.
#[test]
fn the_error_of_a_text_that_did_not_go_in_says_where_the_cursor_is() {
    let late = || Deed::Fill.refused("its app did not answer in time, so nothing was done");
    let astray = || PlatformError::Io { what: "filling it in", detail: "it went away".to_owned() };
    let moved = Deed::Fill.refused(MOVED);
    let unknown = PlatformError::DeadlineExceeded { call: "set_value" };
    for (back, error) in [
        (Back::There, late()),
        (Back::Unknown, unknown),
        (Back::Here, moved.clone()),
        (Back::Kept, moved.clone()),
        (Back::Elsewhere, moved),
    ] {
        assert_eq!(unless_moved(late(), back), error, "{back:?}");
        assert_eq!(unless_moved(astray(), back), astray(), "{back:?}");
    }
}

/// The rest of it would stay behind the text that takes its place.
#[test]
fn a_text_that_is_read_in_part_is_none() {
    assert_eq!(Held::read("Ana".into(), 4), Held::Text("Ana".into()));
    // An emoji is two units.
    for cut in ["Anna", "Ana and Kim", "An\u{1f600}"] {
        assert_eq!(Held::read(cut.into(), 4), Held::Untold, "{cut}");
    }
}

#[test]
fn a_text_is_known_until_another_takes_its_place() {
    let mut written = Written::new();
    written.note(&0, "Paper");
    assert!(written.has(&0, "Paper"));
    assert!(!written.has(&0, "Paper, and what the user wrote") && !written.has(&1, "Paper"));
    written.note(&0, "Pens");
    assert!(written.has(&0, "Pens") && !written.has(&0, "Paper"));
    for field in 1..MOST {
        written.note(&field, "Ink");
    }
    assert!(written.has(&0, "Pens") && written.has(&1, "Ink"));
    written.note(&MOST, "Ink");
    assert!(!written.has(&0, "Pens") && written.has(&1, "Ink"));
}
