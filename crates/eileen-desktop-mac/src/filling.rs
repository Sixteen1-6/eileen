//! What puts a text into a field, made without the keyboard, and what shows that the field holds it.
//!
//! - **The field has the cursor first.** An app shows a text that is put into any other field, and never
//!   hears of it. A page of `WebKit`'s puts it where the cursor is, over what the user has there, so it
//!   gets the text by a question of its own that takes the cursor along.
//! - **Then whoever had the cursor has it back** (`cursor`). With that the app is done with the field, as
//!   when the user goes on to the next one. No Return is pressed: that can send.
//! - **What its app does not take goes back.** An app can keep the cursor in a field until the text there
//!   suits it, such as a number, or fetch it back there. So the old text goes back in, and the cursor to
//!   the user, unless they went to the field themselves.
//! - **What the user has written stays theirs.** A field of several lines is filled in only while it is
//!   empty, or still holds what was put there the last time. One of a single line is filled in all the
//!   same, and the answer says that something of the user's is gone.
//! - **What it holds is read afterwards,** because an app can say that it took a text and refuse it, or
//!   write it in its own way, and a page a moment later.

use std::collections::VecDeque;
use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use eileen_contracts::core_io::Verification;
use eileen_contracts::ids::Untrusted;
use eileen_platform::PlatformError;

use crate::astray::Others;
use crate::cursor::{Back, Cursor, Loan, Marked, Place};
use crate::elements::Said;
use crate::ffi::Silence;
use crate::patience::Patience;
use crate::within::{Deed, MISSING, once_it_answers};

/// The most fields that are known for what was put into them.
const MOST: usize = 64;

/// What stands in a text for something else, such as a picture, or a name that the app knows.
const OBJECT: char = '\u{fffc}';

/// How much time is left at least when a text goes in, when the cursor goes back after that, and when
/// the field is looked at in the end.
const TO_PUT: Duration = Duration::from_millis(900);
const TO_GIVE_BACK: Duration = Duration::from_millis(600);
const TO_LOOK: Duration = Duration::from_millis(200);

/// How long a field may take to show what was put there. Chromium shows it by and by.
const SHOWN: Duration = Duration::from_millis(500);

/// How long after that the field is looked at again. Many a page checks a text a moment after it was
/// written.
const CHECKED: Duration = Duration::from_millis(200);

/// What is to be filled in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Room {
    /// A field of one line.
    Line,
    /// One of several lines, which can hold a whole letter.
    Lines,
    /// What stands at a number, such as a slider. It needs no cursor.
    Scale,
}

/// What a field holds.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Held {
    Text(String),
    Number(f64),
    /// Something that its app does not tell, or of another kind, or a text that nobody reads to its end.
    Untold,
}

impl Held {
    /// A text of which no more than `most` UTF-16 units were read. Of a longer one nobody knows the rest,
    /// and what takes its place would leave that there.
    pub(crate) fn read(text: String, most: usize) -> Self {
        if Marked::all(&text).length < most { Self::Text(text) } else { Self::Untold }
    }

    fn has_objects(&self) -> bool {
        matches!(self, Self::Text(text) if text.contains(OBJECT))
    }
}

/// What an element is asked to do.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Order<'a> {
    /// To take the cursor.
    Take,
    /// To let go of it. Only a page does that.
    Leave,
    Mark(Marked),
    /// To hold this and nothing else.
    Hold(&'a Held),
    /// To take the cursor and to have this instead of a part of its text, in one go.
    Replace(Marked, &'a str),
}

/// What of a page can have the cursor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Search {
    /// What the user can write in.
    Fields,
    /// All that the Tab key goes to.
    All,
}

/// An app, by what it is asked for a text in one of its fields.
pub(crate) trait App {
    /// An element of its windows.
    type One: Clone + PartialEq;

    /// What a field holds, or nothing when it is gone.
    fn held(&self, one: &Self::One, patience: &Patience<'_>) -> Result<Option<Held>, Silence>;
    /// What an element says of the cursor, or nothing when it is gone.
    fn cursor(&self, one: &Self::One, patience: &Patience<'_>) -> Result<Option<Cursor>, Silence>;
    /// Whether a field of one line, in no page, has a part of its text marked, if only one of no length.
    /// `AppKit` has none in a field without the cursor.
    fn is_edited(&self, one: &Self::One, patience: &Patience<'_>) -> Result<bool, Silence>;
    /// The window and the element that get the typing while it is in front, as far as it names them.
    fn typed_in(&self, patience: &Patience<'_>) -> Result<[Option<Self::One>; 2], Silence>;
    /// What a page has of this kind.
    fn found(
        &self,
        page: &Self::One,
        what: Search,
        patience: &Patience<'_>,
    ) -> Result<Vec<Self::One>, Silence>;
    /// Has an element do this, and gives the error that it ended with, 0 for none.
    fn does(
        &self,
        one: &Self::One,
        order: Order<'_>,
        patience: &Patience<'_>,
    ) -> Result<i32, Silence>;
    /// Whether the user has pressed a key or a mouse button in it a moment ago.
    fn is_used(&self) -> bool;
    /// Waits a moment before another look, or answers `false` when there is no time for one.
    fn rest(&self, patience: &Patience<'_>) -> bool;
}

/// What shows after something was put into a field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shown {
    /// What it holds now, which can be the app's own way of writing it.
    Holds,
    /// What it held before.
    Kept,
    /// That it is not there any more.
    Gone,
    /// Nothing yet, because its app is not done.
    Begun,
    /// Nothing, because its app does not tell what it holds.
    Untold,
}

impl Shown {
    const fn kind(self) -> &'static str {
        match self {
            Self::Holds => "holds",
            Self::Kept => "kept",
            Self::Gone => "gone",
            Self::Begun => "begun",
            Self::Untold => "answered",
        }
    }
}

impl Room {
    /// By what the field says right before.
    pub(crate) fn of<E>(said: &Said<E>, patterns: &[String]) -> Result<Self, PlatformError> {
        if said.is_grey {
            Err(Deed::Fill.refused("it is greyed out"))
        } else if !said.can.set {
            Err(Deed::Fill.refused("its app lets nobody else put anything there"))
        } else if patterns.iter().any(|pattern| pattern == "RangeValue") {
            Ok(Self::Scale)
        } else if said.role == "AXTextArea" {
            Ok(Self::Lines)
        } else {
            Ok(Self::Line)
        }
    }

    fn takes(self, text: &str) -> Result<Held, PlatformError> {
        if self != Self::Scale {
            return Ok(Held::Text(text.to_owned()));
        }
        let number = text.trim().parse().ok().filter(|number: &f64| number.is_finite());
        let detail = || "only a number can be put there".to_owned();
        number
            .map(Held::Number)
            .ok_or_else(|| PlatformError::Invalid { what: "value", detail: detail() })
    }
}

/// Puts a text into a field, and says what it holds then. `written` is what was put into fields before.
pub(crate) fn fill<A: App>(
    app: &A,
    place: &Place<A::One>,
    (room, text): (Room, &str),
    written: &Mutex<Written<A::One>>,
    patience: &Patience<'_>,
) -> Result<Verification, PlatformError> {
    let filling = Filling { app, place, room, wanted: room.takes(text)?, written, patience };
    // A number needs no cursor, so nothing has to be given back after it.
    let is_text = room != Room::Scale;
    let early = if is_text { patience.but(TO_PUT) } else { *patience };
    let first = filling.may_go(&early)?;
    if first == filling.wanted {
        return Ok(seen(Shown::Holds, first, &[]));
    }
    if is_text {
        let loan = Loan::of(app, place, &early)?;
        return filling.with_the_cursor(&loan, &first);
    }
    let put = filling.put([&first, &filling.wanted], patience);
    put.map_err(|silence| Deed::Fill.undone(silence))?;
    let (shown, now) = filling.settled([&first, &first]);
    Ok(seen(shown, now, &[]))
}

/// Something on its way into a field.
struct Filling<'a, A: App> {
    app: &'a A,
    place: &'a Place<A::One>,
    room: Room,
    wanted: Held,
    written: &'a Mutex<Written<A::One>>,
    patience: &'a Patience<'a>,
}

impl<A: App> Filling<'_, A> {
    fn written(&self) -> MutexGuard<'_, Written<A::One>> {
        self.written.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether the user has nothing of theirs in it.
    fn is_ours(&self, held: &Held) -> bool {
        match held {
            Held::Text(has) => has.trim().is_empty() || self.written().has(&self.place.field, has),
            Held::Number(_) | Held::Untold => false,
        }
    }

    /// What the field holds, if something else may go there.
    fn may_go(&self, patience: &Patience<'_>) -> Result<Held, PlatformError> {
        let held = once_it_answers(|| self.app.held(&self.place.field, patience));
        let held = held.map_err(|silence| Deed::Fill.undone(silence))?.ok_or(MISSING)?;
        if self.room == Room::Lines && held != self.wanted && !self.is_ours(&held) {
            return Err(Deed::Fill.refused("the user can have written what is in it"));
        }
        let is_text = matches!(held, Held::Text(_));
        if held.has_objects() || (self.place.replaces && !is_text) {
            return Err(Deed::Fill.refused("its app does not tell what is in it"));
        }
        Ok(held)
    }

    /// Has the field hold the second instead of the first, and answers whether its app has said anything to
    /// that.
    fn put(&self, [now, next]: [&Held; 2], patience: &Patience<'_>) -> Result<bool, Silence> {
        let order = match (now, next) {
            (Held::Text(now), Held::Text(next)) if self.place.replaces => {
                Order::Replace(Marked::all(now), next)
            }
            _ => Order::Hold(next),
        };
        // An app can call a text an error and take it all the same, and one that is late does it as soon
        // as it goes on. So what counts is the look at the field afterwards.
        match self.app.does(&self.place.field, order, patience) {
            Ok(_) => Ok(true),
            Err(Silence::Late) => Ok(false),
            Err(silence) => Err(silence),
        }
    }

    /// The same for a text, for as long as the field has the cursor.
    fn with_the_cursor(
        &self,
        loan: &Loan<'_, A>,
        first: &Held,
    ) -> Result<Verification, PlatformError> {
        let goes_in = self.goes_in(loan);
        let back = loan.give_back(&self.patience.but(TO_LOOK));
        let before = goes_in.map_err(|error| unless_moved(error, back))?;
        let olds = [first, &before];
        if back != Back::Kept {
            let now = self.settled(olds);
            // An app can send the cursor on a moment later, or fetch it back. The user can have gone to the
            // field as well.
            let back = self.in_the_end(loan, back);
            if back != Back::Kept || self.app.is_used() {
                return Ok(self.told(now, (first, back)));
            }
        }
        let late = self.patience.but(TO_GIVE_BACK);
        match once_it_answers(|| self.app.held(&self.place.field, &late)) {
            // It stays when nobody can read it, or when there is no time to give the cursor back once more.
            Err(_) | Ok(Some(Held::Untold)) => {
                Ok(self.told(self.settled(olds), (first, Back::Kept)))
            }
            Ok(now) => self.taken_out(now, olds, loan),
        }
    }

    /// Where the cursor is in the end. An app can send it on a moment later.
    fn in_the_end(&self, loan: &Loan<'_, A>, back: Back) -> Back {
        Some(loan.at(self.patience)).filter(|at| *at != Back::Unknown).unwrap_or(back)
    }

    /// Puts the text into the field while that has the cursor, and gives what it held right before.
    fn goes_in(&self, loan: &Loan<'_, A>) -> Result<Held, PlatformError> {
        let undone = |silence| Deed::Fill.undone(silence);
        let early = self.patience.but(TO_PUT);
        loan.take(&early)?;
        // The user can have written there until now.
        let before = self.may_go(&early)?;
        let is_empty = before == Held::Text(String::new());
        let others = if self.place.replaces && is_empty {
            once_it_answers(|| Others::of(self.app, self.place, &early)).map_err(undone)?
        } else {
            Others::none()
        };
        loan.stays(&early)?;
        let late = self.patience.but(TO_GIVE_BACK);
        self.put([&before, &self.wanted], &late).map_err(undone)?;
        match others.mend(self.app, &self.wanted, &late) {
            None => Ok(before),
            Some(true) => {
                Err(Deed::Fill.refused("its page took the cursor back, so nothing has changed"))
            }
            Some(false) => {
                let detail = "the text went into another field of its page".to_owned();
                Err(PlatformError::Io { what: "filling it in", detail })
            }
        }
    }

    /// Puts back what the field held, whose app keeps the cursor there for what it holds now. One that is
    /// gone by now holds nothing.
    fn taken_out(
        &self,
        now: Option<Held>,
        olds: [&Held; 2],
        loan: &Loan<'_, A>,
    ) -> Result<Verification, PlatformError> {
        let late = self.patience.but(TO_GIVE_BACK);
        let is_late = now.as_ref().is_some_and(|now| self.put([now, olds[1]], &late) == Ok(false));
        let back = loan.give_back(&self.patience.but(TO_LOOK));
        let now = now.unwrap_or(Held::Untold);
        let (shown, now) = self.settled([&now, &now]);
        let back = self.in_the_end(loan, back);
        let is_out = olds.contains(&&now);
        if is_out && back == Back::There {
            let error = "its app does not take that there, so nothing has changed";
            return Err(Deed::Fill.refused(error));
        }
        let now = if is_out {
            (Shown::Kept, now)
        } else if shown != Shown::Kept {
            (shown, now)
        } else if is_late {
            // It can still take it out a moment later.
            (Shown::Begun, Held::Untold)
        } else {
            (Shown::Holds, now)
        };
        Ok(self.told(now, (olds[0], back)))
    }

    /// What the field shows once its app has taken what was put there instead of one of `olds`, or has
    /// had long enough for it. An app can write a text in another way while the cursor is there, or a
    /// moment later.
    fn settled(&self, olds: [&Held; 2]) -> (Shown, Held) {
        let look = || once_it_answers(|| self.app.held(&self.place.field, self.patience));
        let is_old = |now: &Held| olds.contains(&now);
        let rests = self.patience.but(TO_LOOK);
        let mut now = look();
        let shown = rests.up_to(SHOWN);
        while matches!(&now, Ok(Some(now)) if is_old(now)) && self.app.rest(&shown) {
            now = look();
        }
        let checked = rests.up_to(CHECKED);
        while self.app.rest(&checked) {}
        match look() {
            Err(_) => (Shown::Begun, Held::Untold),
            Ok(None) => (Shown::Gone, Held::Untold),
            Ok(Some(now)) if now == Held::Untold || now.has_objects() => {
                (Shown::Untold, Held::Untold)
            }
            Ok(Some(now)) => (if is_old(&now) { Shown::Kept } else { Shown::Holds }, now),
        }
    }

    /// Notes what the field holds from here. What has other words can be the user's by now.
    fn note(&self, shown: Shown, now: &Held) {
        let Held::Text(wanted) = &self.wanted else { return };
        let is_same = |now: &str| now.split_whitespace().eq(wanted.split_whitespace());
        let holds = match (shown, now) {
            (Shown::Holds, Held::Text(now)) if is_same(now) => now,
            (Shown::Begun, _) => wanted,
            _ => return,
        };
        self.written().note(&self.place.field, holds);
    }

    /// What is told of a text, by what the field held before and where the cursor is.
    fn told(&self, now: (Shown, Held), (before, back): (&Held, Back)) -> Verification {
        // An app that does not say where the cursor is has not done yet what it was asked.
        let (shown, now) = if back == Back::Unknown { (Shown::Begun, Held::Untold) } else { now };
        let is_replaced = shown == Shown::Holds && !self.is_ours(before);
        let cursor = match back {
            Back::There | Back::Unknown => None,
            Back::Here | Back::Kept => Some("here"),
            Back::Elsewhere => Some("moved"),
        };
        let also: Vec<_> = is_replaced.then_some("replaced").into_iter().chain(cursor).collect();
        self.note(shown, &now);
        seen(shown, now, &also)
    }
}

/// The error of a text that did not go in, once the cursor was asked back. What did go somewhere is told
/// before anything else.
fn unless_moved(error: PlatformError, back: Back) -> PlatformError {
    match back {
        _ if matches!(error, PlatformError::Io { .. }) => error,
        Back::There => error,
        Back::Unknown => Silence::Late.error(Deed::Fill.call()),
        Back::Here | Back::Kept | Back::Elsewhere => {
            Deed::Fill.refused("its app has moved the user's cursor, and nothing else was done")
        }
    }
}

/// What was looked at, what the field held then, and what else has changed.
fn seen(shown: Shown, now: Held, also: &[&str]) -> Verification {
    let now = match now {
        Held::Text(text) => text.into(),
        Held::Number(number) => number.into(),
        Held::Untold => ().into(),
    };
    let observed = if also.is_empty() {
        now
    } else {
        [("now", now), ("also", also.iter().copied().collect())].into_iter().collect()
    };
    Verification { kind: shown.kind().to_owned(), observed: Untrusted::new(observed) }
}

/// What was put into fields, in short, the last one at the end.
#[derive(Debug)]
pub(crate) struct Written<E>(VecDeque<(E, u64)>);

impl<E: Clone + PartialEq> Written<E> {
    pub(crate) const fn new() -> Self {
        Self(VecDeque::new())
    }

    /// Whether this is what was put into a field the last time.
    pub(crate) fn has(&self, field: &E, text: &str) -> bool {
        self.0.iter().any(|(it, short)| it == field && *short == in_short(text))
    }

    pub(crate) fn note(&mut self, field: &E, text: &str) {
        self.0.retain(|(it, _)| it != field);
        self.0.push_back((field.clone(), in_short(text)));
        if self.0.len() > MOST {
            self.0.pop_front();
        }
    }
}

fn in_short(text: &str) -> u64 {
    let mut short = DefaultHasher::new();
    text.hash(&mut short);
    short.finish()
}

#[cfg(test)]
mod slider;
#[cfg(test)]
mod tests;
