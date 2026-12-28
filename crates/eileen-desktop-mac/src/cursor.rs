//! The cursor of an app, borrowed for a field that the user has not put it in.
//!
//! - **Whoever had it has it back,** with what was marked there. Each window has a cursor of its own, and
//!   so has each page, which keeps it while the typing goes somewhere else in the window.
//! - **Only what an element says of itself counts.** A browser behind other apps names nobody who has the
//!   cursor, and one in front goes on naming an element for a while after that has lost it.
//! - **An app that is late still does all that it was asked.** So the cursor is asked back also when
//!   nobody answers. What came of that is not known then, and nobody hears that nothing was done.
//! - **A password is entered alone.** The cursor stays where it is while the user does that.

use std::time::Duration;

use eileen_platform::PlatformError;

use crate::ffi::Silence;
use crate::filling::{App, Order, Search};
use crate::patience::Patience;
use crate::roles::SHEET;
use crate::within::{Deed, NO_ELEMENT, once_it_answers};

/// How long the cursor may take to get somewhere. Chromium moves it by and by, and `WebKit` has two
/// processes agree on it.
const MOVED: Duration = Duration::from_millis(250);

/// How often it is put back to one that had it.
const TRIES: usize = 2;

/// How long the last look at where it is may take. No other look takes any of that, so that all that has
/// to be done is asked for in time.
const LAST: Duration = Duration::from_millis(150);

/// How many questions have to fit into the time that is left for putting it back to one.
const QUESTIONS: u32 = 8;

/// The subrole of a field for a password.
pub(crate) const PASSWORD: &str = "AXSecureTextField";

/// The field does not take it, or its page has fetched it back.
const ELSEWHERE: &str = "the cursor does not go there";

/// A part of a text, in UTF-16 units. The cursor is in front of the first one when it has no length.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Marked {
    pub(crate) start: usize,
    pub(crate) length: usize,
}

/// What an element says of the cursor.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Cursor {
    pub(crate) role: String,
    pub(crate) subrole: String,
    /// Whether it has it, or nothing where nobody can tell.
    pub(crate) is_here: Option<bool>,
    /// What is marked there, also while it is somewhere else.
    pub(crate) marked: Option<Marked>,
    /// How long its text is.
    pub(crate) count: Option<i64>,
}

/// Where a field is.
#[derive(Debug)]
pub(crate) struct Place<One> {
    pub(crate) field: One,
    /// Its window, with each sheet that it is in.
    pub(crate) windows: Vec<One>,
    /// The page that it is in, if it is in one, and the pages which that is a part of.
    pub(crate) pages: Vec<One>,
    /// The fields of its window that were read last.
    pub(crate) fields: Vec<One>,
    /// Whether it takes [`Order::Replace`], as those in a page of `WebKit`'s do. What such a one is to
    /// hold would go to whoever has the cursor.
    pub(crate) replaces: bool,
}

/// Where the cursor is, once it was asked back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Back {
    /// Where it was, or nobody is known who had it.
    There,
    /// In the field, and nobody is known who had it.
    Here,
    /// In the field, where its app keeps it from the one that had it.
    Kept,
    /// Somewhere else: who had it is gone, or the app has sent it on.
    Elsewhere,
    /// Nobody knows.
    Unknown,
}

/// One that had the cursor before the field.
#[derive(Debug)]
struct Had<One> {
    one: One,
    cursor: Cursor,
    /// Whether it is in a page. Such a one says of itself that it has the cursor, whichever window gets
    /// the typing.
    is_in_a_page: bool,
}

/// The cursor, for as long as a field has it that others had it before.
pub(crate) struct Loan<'a, A: App> {
    app: &'a A,
    place: &'a Place<A::One>,
    /// Whether the window of the field gets the typing while its app is in front.
    is_typed_in: bool,
    /// The one of the page that the field is in.
    page: Option<Had<A::One>>,
    /// The one of the window.
    window: Option<Had<A::One>>,
}

impl Marked {
    /// The whole of a text.
    pub(crate) fn all(text: &str) -> Self {
        Self { start: 0, length: text.encode_utf16().count() }
    }
}

impl Cursor {
    /// What one says that is gone.
    fn gone() -> Self {
        Self { is_here: Some(false), ..Self::default() }
    }

    fn is_here(&self) -> bool {
        self.is_here == Some(true)
    }

    /// Whether it has it, as far as anybody can tell.
    fn can_be_here(&self) -> bool {
        self.is_here != Some(false)
    }

    fn is_window(&self) -> bool {
        ["AXApplication", "AXWindow", SHEET].contains(&self.role.as_str())
    }

    fn is_password(&self) -> bool {
        self.subrole == PASSWORD
    }

    /// Where the user goes on writing when they have written in it since, so that its text is as long as
    /// `now` says: behind what took the place of what was marked. When all of it was, that is the end.
    fn after(&self, now: &Self) -> Option<Marked> {
        let count = now.count?;
        let of = |Marked { start, length }| {
            let (start, length) = (i64::try_from(start).ok()?, i64::try_from(length).ok()?);
            Some(start + count - (self.count? - length))
        };
        let start = self.marked.and_then(of).filter(|start| (0..=count).contains(start));
        let start = usize::try_from(start.unwrap_or(count)).ok()?;
        Some(Marked { start, length: 0 })
    }
}

impl<One> Place<One> {
    pub(crate) const fn is_in_a_page(&self) -> bool {
        !self.pages.is_empty()
    }
}

impl<'a, A: App> Loan<'a, A> {
    /// Finds out who has the cursor.
    pub(crate) fn of(
        app: &'a A,
        place: &'a Place<A::One>,
        patience: &Patience<'_>,
    ) -> Result<Self, PlatformError> {
        let ask = || {
            let mut loan = Self { app, place, is_typed_in: false, page: None, window: None };
            loan.find(patience).map(|is_secret| (loan, is_secret))
        };
        match once_it_answers(ask) {
            Ok((loan, false)) => Ok(loan),
            Ok((_, true)) => Err(Deed::Fill.refused("the user is entering a password in that app")),
            Err(silence) => Err(Deed::Fill.undone(silence)),
        }
    }

    fn had(&self) -> impl Iterator<Item = &Had<A::One>> {
        self.page.iter().chain(&self.window)
    }

    /// Finds those that have the cursor of the page and of the window, and answers whether the user is
    /// entering a password.
    fn find(&mut self, patience: &Patience<'_>) -> Result<bool, Silence> {
        let [window, named] = self.app.typed_in(patience)?;
        self.is_typed_in = window.is_some_and(|window| self.place.windows.contains(&window));
        for what in [Search::Fields, Search::All] {
            let page = self.place.pages.last().filter(|_| self.page.is_none());
            let found = page.map(|page| self.app.found(page, what, patience)).transpose()?;
            for one in found.into_iter().flatten() {
                if self.page.is_none() {
                    self.page = self.has_it(one, true, patience)?;
                }
            }
        }
        let mut is_secret = false;
        if let Some(named) = named {
            let says = self.app.cursor(&named, patience)?;
            is_secret = says.is_some_and(|says| says.is_password());
            if self.is_typed_in {
                self.window = self.has_it(named, false, patience)?;
            }
        }
        if self.window.is_none() {
            self.window = self.unnamed(patience)?;
        }
        Ok(is_secret || self.had().any(|had| had.cursor.is_password()))
    }

    /// The one of the window that says that it has the cursor, where the app names nobody: behind other
    /// apps it does not tell of its pages, nor of its other windows at all.
    fn unnamed(&self, patience: &Patience<'_>) -> Result<Option<Had<A::One>>, Silence> {
        let is_own = (!self.is_typed_in).then_some(false);
        let is_in_a_page = (!self.place.is_in_a_page()).then_some(true);
        for is_in_a_page in is_own.into_iter().chain(is_in_a_page) {
            let mut found = Vec::new();
            for field in &self.place.fields {
                found.extend(self.has_it(field.clone(), is_in_a_page, patience)?);
            }
            // An app of another kind can say so of each field.
            if let Some(one) = found.pop() {
                return Ok(found.is_empty().then_some(one));
            }
        }
        Ok(None)
    }

    /// The one that this is, if it says that it has the cursor and is not known for it yet.
    fn has_it(
        &self,
        one: A::One,
        is_in_a_page: bool,
        patience: &Patience<'_>,
    ) -> Result<Option<Had<A::One>>, Silence> {
        let Some(cursor) = self.now(&one, is_in_a_page, patience)? else { return Ok(None) };
        // These stand for all that is in them, so nobody has it there. Another page can have the typing
        // itself.
        let is_nobody = cursor.is_window() || self.place.pages.contains(&one);
        let has_it = cursor.is_here() && !is_nobody && self.had().all(|had| had.one != one);
        Ok(has_it.then_some(Had { one, cursor, is_in_a_page }))
    }

    /// What an element says of the cursor, or nothing when it is gone.
    fn now(
        &self,
        one: &A::One,
        is_in_a_page: bool,
        patience: &Patience<'_>,
    ) -> Result<Option<Cursor>, Silence> {
        // `AppKit` has nobody say so but in the window that gets the typing. In any other one, a field of
        // one line shows it by what is marked there. What is marked has to be read after that.
        let is_shown = !is_in_a_page && !self.is_typed_in;
        let is_edited = is_shown.then(|| self.app.is_edited(one, patience)).transpose()?;
        let now = self.app.cursor(one, patience)?;
        Ok(now.map(|now| match is_edited {
            None => now,
            Some(is_edited) => Cursor { is_here: is_line(&now.role).then_some(is_edited), ..now },
        }))
    }

    /// What the field says of the cursor.
    fn field(&self, patience: &Patience<'_>) -> Result<Cursor, Silence> {
        let Place { field, .. } = self.place;
        let now = self.now(field, self.place.is_in_a_page(), patience)?;
        Ok(now.unwrap_or_else(Cursor::gone))
    }

    /// What one that had the cursor says of it now, or nothing when it is gone. One in a page says that it
    /// has it also while the typing goes to a field of the app's own, which is right about itself.
    fn again(&self, had: &Had<A::One>, patience: &Patience<'_>) -> Result<Option<Cursor>, Silence> {
        let mut now = self.now(&had.one, had.is_in_a_page, patience)?;
        let is_told = |now: &&mut Cursor| now.is_here() && !self.place.is_in_a_page();
        if let Some(now) = now.as_mut().filter(is_told) {
            now.is_here = Some(!self.field(patience)?.is_here());
        }
        Ok(now)
    }

    /// Whether the user has the cursor in the field already.
    pub(crate) fn is_theirs(&self) -> bool {
        self.had().any(|had| had.one == self.place.field)
    }

    /// Puts the cursor into the field, and waits until that has it.
    pub(crate) fn take(&self, patience: &Patience<'_>) -> Result<(), PlatformError> {
        if self.is_theirs() {
            return Ok(());
        }
        // An app can call it an error and do it all the same, and one that is late does it as soon as it
        // goes on. So what counts is what the field says then.
        let _late = self.app.does(&self.place.field, Order::Take, patience);
        let ask = || once_it_answers(|| self.field(patience));
        let comes = self.once(patience, Cursor::can_be_here, ask);
        let comes = comes.map_err(|silence| Deed::Fill.undone(silence))?;
        if comes.is_none() {
            return Err(Deed::Fill.refused(ELSEWHERE));
        }
        // A page can fetch it back at once.
        if self.place.is_in_a_page() {
            self.app.rest(patience);
        }
        Ok(())
    }

    /// Whether the field of a page still has the cursor. For any other one, `take` has the last word.
    pub(crate) fn stays(&self, patience: &Patience<'_>) -> Result<(), PlatformError> {
        let now = self.place.is_in_a_page().then(|| once_it_answers(|| self.field(patience)));
        let now = now.transpose().map_err(|silence| Deed::Fill.undone(silence))?;
        if now.is_none_or(|now| now.is_here()) {
            Ok(())
        } else {
            Err(Deed::Fill.refused(ELSEWHERE))
        }
    }

    /// Puts the cursor back where it was, and answers where it is then.
    pub(crate) fn give_back(&self, patience: &Patience<'_>) -> Back {
        if !self.is_theirs() {
            let is_back = self.page.as_ref().is_some_and(|had| self.go_back_to(had, patience));
            // The page hears that a text is done once the cursor has left it, and it keeps the cursor when
            // the typing goes back to the address field.
            let leaves = self.place.is_in_a_page() && !is_back;
            if leaves {
                let in_parts = patience.in_parts(QUESTIONS);
                let _late = self.app.does(&self.place.field, Order::Leave, &in_parts);
            }
            if let Some(had) = &self.window {
                self.go_back_to(had, patience);
            }
            if leaves {
                let _late = self.once(patience, |now| !now.is_here(), || self.field(patience));
            }
        }
        self.at(patience)
    }

    /// Where the cursor is now. An app that was late can answer before it is where it was asked to go.
    pub(crate) fn at(&self, patience: &Patience<'_>) -> Back {
        let look = || once_it_answers(|| self.where_it_is(patience));
        let mut back = look().unwrap_or(Back::Unknown);
        let moves = patience.up_to(LAST);
        while [Back::Kept, Back::Elsewhere].contains(&back) && self.app.rest(&moves) {
            back = look().unwrap_or(back);
        }
        back
    }

    fn where_it_is(&self, patience: &Patience<'_>) -> Result<Back, Silence> {
        let field = self.field(patience)?;
        if self.is_theirs() {
            return Ok(if field.is_here() { Back::There } else { Back::Elsewhere });
        }
        let (mut is_there, mut is_anybody) = (true, false);
        for had in self.had() {
            let now = self.again(had, patience)?;
            is_there &= now.as_ref().is_some_and(Cursor::is_here);
            is_anybody |= now.is_some();
        }
        // It went to the field, also when that cannot tell.
        let is_in_the_field = field.is_here.unwrap_or(!is_anybody);
        Ok(match (is_in_the_field, is_anybody) {
            (true, true) => Back::Kept,
            (true, false) => Back::Here,
            (false, _) if is_there => Back::There,
            (false, _) => Back::Elsewhere,
        })
    }

    /// Puts it back to one that had it, and answers whether that has it then, as far as anybody can tell.
    /// It is asked back also when no time is left to look for that.
    fn go_back_to(&self, had: &Had<A::One>, patience: &Patience<'_>) -> bool {
        let early = patience.but(LAST).in_parts(QUESTIONS);
        let again = || self.again(had, &early).map(|now| now.unwrap_or_else(Cursor::gone));
        let has = |order| self.app.does(&had.one, order, &patience.in_parts(QUESTIONS));
        // A page can send it on from there, as from digit to digit of a code.
        for _ in 0..TRIES {
            // One in a page says that it has it also while the typing goes nowhere. So it takes it each
            // time.
            let before = again().unwrap_or_else(|_| Cursor::gone());
            let taken = has(Order::Take);
            if taken == Ok(NO_ELEMENT) {
                return false;
            }
            let now = taken.and_then(|_| self.once(&early, Cursor::is_here, again));
            let marked = match &now {
                Ok(None) => return false,
                Ok(Some(now)) => had.marked([&before, now]),
                // It does both as soon as it goes on.
                Err(_) => had.cursor.marked,
            };
            if let Some(marked) = marked {
                let _late = has(Order::Mark(marked));
            }
            self.app.rest(&early);
            if again().map_or(true, |now| now.is_here()) {
                return true;
            }
        }
        false
    }

    /// Waits until what one says of the cursor is so, and gives that. Nothing, when the cursor does not
    /// move there.
    fn once(
        &self,
        patience: &Patience<'_>,
        is_so: impl Fn(&Cursor) -> bool,
        ask: impl Fn() -> Result<Cursor, Silence>,
    ) -> Result<Option<Cursor>, Silence> {
        let moves = patience.up_to(MOVED);
        loop {
            let now = ask()?;
            if is_so(&now) {
                return Ok(Some(now));
            }
            if !self.app.rest(&moves) {
                return Ok(None);
            }
        }
    }
}

impl<One> Had<One> {
    /// What is to be marked in it once it has the cursor back. An app marks something of its own as it
    /// puts the cursor there, often all of the text, and the next letter that the user types would take
    /// the place of that. The first is what it said before that.
    fn marked(&self, [before, now]: [&Cursor; 2]) -> Option<Marked> {
        let is_written_in = now.count != self.cursor.count;
        let last = if is_written_in && before.is_here() { before } else { &self.cursor };
        if now.count == last.count { last.marked } else { last.after(now) }
    }
}

/// Whether something with this role is a field of one line.
pub(crate) fn is_line(role: &str) -> bool {
    ["AXTextField", "AXComboBox"].contains(&role)
}

#[cfg(test)]
pub(crate) mod made_up;
#[cfg(test)]
mod tests;
