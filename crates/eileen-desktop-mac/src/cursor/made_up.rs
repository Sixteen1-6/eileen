//! An app made up for tests, with a window, a page and a user at it.
//!
//! It does with the cursor what macOS 15, 26 and 27 showed of `AppKit`, `WebKit` and Chromium, and in
//! doubt what is worst for the user: it marks all of a field that gets the cursor.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::time::Duration;

use eileen_contracts::ids::WallTime;
use eileen_stdx::clock::ManualClock;

use One::{Address, Field, Frame, Link, Mine, Next, Other, Page, Theirs, Window};

use super::{Cursor, Marked, Place};
use crate::ffi::Silence;
use crate::filling::{App, Held, Order, Search};
use crate::patience::Patience;
use crate::within::NO_ELEMENT;

/// What is in the window that a text goes into, and the app's other one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum One {
    Window,
    Page,
    /// The part of that which is a page of its own, with all fields in it.
    Frame,
    /// The app's own field above the page.
    Address,
    /// The one that the user has begun.
    Mine,
    /// The one that is filled in.
    Field,
    /// The one after that.
    Next,
    /// A part of the page that is no field.
    Link,
    Other,
    /// A field of the other window.
    Theirs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// All fields are the app's own, as `AppKit` has them.
    Own,
    /// The same, and the one that is filled in has several lines.
    Long,
    /// The field is the app's own, and the user writes in a page below it, as in a letter.
    Letter,
    /// The fields are in a page of `WebKit`'s, as on macOS 27.
    WebKit,
    /// They are in one of Chromium's.
    Chromium,
}

/// What the app makes of a text in the field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Way {
    Takes,
    /// The old one stays.
    Refuses,
    /// It goes in, and the cursor goes on to the next one.
    SendsOn,
    /// The app writes it in its own way a moment later.
    Writes,
    /// The app takes it out again a moment later.
    Clears,
    /// The app has the cursor stay for as long as it is there.
    Keeps,
    /// It lets the cursor go, and fetches it a moment later for as long as it is there.
    Recalls,
    /// It has the cursor stay, whatever is there.
    Clings,
    /// The same, and the text cannot be taken out again.
    Sticks,
    /// It shows the text 400 ms later.
    Shows,
}

/// What happens beside all that is asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Happens {
    /// The page, or the app, puts the cursor back into the user's field once.
    Fetches,
    /// It does so each time that it has left.
    Insists,
    /// It does so every 4 ms.
    Ticks,
    /// The app says nothing for so many milliseconds.
    Silent(u64),
    /// It takes so many for each answer from then on.
    Slows(u64),
    /// Nobody may ask it for anything any more.
    Forbids,
    /// Something is taken out of the window.
    Loses(One),
    /// The user writes a letter.
    Letter,
    /// The user clicks into a field.
    Click(One),
}

/// What an element was asked to do, for a list of them.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Did {
    Take,
    Leave,
    Mark(usize, usize),
    Hold(Held),
    Replace(usize, usize, String),
}

impl From<Order<'_>> for Did {
    fn from(order: Order<'_>) -> Self {
        match order {
            Order::Take => Self::Take,
            Order::Leave => Self::Leave,
            Order::Mark(Marked { start, length }) => Self::Mark(start, length),
            Order::Hold(held) => Self::Hold(held.clone()),
            Order::Replace(Marked { start, length }, text) => {
                Self::Replace(start, length, text.to_owned())
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Part {
    pub(crate) text: String,
    pub(crate) marked: (usize, usize),
}

/// What the app does later by itself.
#[derive(Debug, Clone, PartialEq)]
enum Due {
    /// What it was asked while it said nothing.
    Asked(One, Did),
    Shows(String),
    Does(One, Did),
    Fetch,
    Recall,
    Tick,
    Check,
}

/// What few apps do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Odd {
    /// Each field of the app's own counts as one that is edited.
    AllEdited,
    /// Nobody hears what the field holds.
    Untold,
    /// The app has a sign for what it holds, as for a name that it knows.
    Named,
    /// Nobody hears whether the user's field has the cursor.
    Unsaid,
    /// The page fetches the cursor each time that it leaves the user's field.
    Insists,
    /// The app does not let it leave that, as long as something is wrong with what the user has begun.
    Stays,
}

/// How the app stands.
#[derive(Debug)]
pub(crate) struct Inside {
    pub(crate) kind: Kind,
    pub(crate) way: Way,
    pub(crate) parts: BTreeMap<One, Part>,
    /// Which one has the cursor of the page.
    pub(crate) page: Option<One>,
    /// Which one has that of the window. For all that is in the page it is that.
    pub(crate) window: Option<One>,
    /// Whether the typing goes to this window while the app is in front.
    pub(crate) is_typed_in: bool,
    pub(crate) is_in_front: bool,
    /// Which one is for a password.
    pub(crate) secret: Option<One>,
    /// What the user's field has to hold in the end.
    pub(crate) mine: String,
    pub(crate) odd: Vec<Odd>,
    /// How many milliseconds a page takes that does by and by what it is asked.
    pub(crate) lag: u64,
    /// When the user last did something in it.
    used: Option<u64>,
    is_forbidden: bool,
    /// How many milliseconds an answer takes.
    pace: u64,
    /// When it goes on after it has said nothing.
    pub(crate) silent_until: u64,
    now: u64,
    due: Vec<(u64, Due)>,
    /// All that was asked for, in order.
    did: Vec<(One, Did)>,
}

impl Inside {
    fn is_in_the_page(&self, one: One) -> bool {
        match one {
            Mine | Next | Link => !matches!(self.kind, Kind::Own | Kind::Long),
            Field => matches!(self.kind, Kind::WebKit | Kind::Chromium),
            Window | Page | Frame | Address | Other | Theirs => false,
        }
    }

    fn has_it(&self, one: One) -> bool {
        if self.is_in_the_page(one) { self.page == Some(one) } else { self.window == Some(one) }
    }

    /// Whether the app has the cursor stay in the field for what is there.
    fn is_kept(&self) -> bool {
        let is_new = self.parts.get(&Field).is_some_and(|field| field.text == "new");
        let is_kept = match self.way {
            Way::Keeps => is_new,
            Way::Clings | Way::Sticks => true,
            Way::Takes
            | Way::Refuses
            | Way::SendsOn
            | Way::Writes
            | Way::Clears
            | Way::Recalls
            | Way::Shows => false,
        };
        is_kept && self.has_it(Field)
    }

    /// Puts the cursor into something. `is_typed` has the typing go there too, which a page does not do
    /// by itself.
    pub(crate) fn go_to(&mut self, one: One, is_typed: bool) {
        let is_in_the_page = self.is_in_the_page(one);
        let is_beside = one != Page && is_in_the_page == self.is_in_the_page(Field);
        if is_beside && one != Field && self.is_kept() {
            return;
        }
        if self.odd.contains(&Odd::Stays) && self.has_it(Mine) && one != Mine {
            return;
        }
        if is_beside && one != Field {
            self.leave_the_field();
        }
        let from = if is_in_the_page { self.page.replace(one) } else { None };
        let from = from.or(self.window);
        if one == Page {
            // Nobody in it has the cursor then.
            self.page = None;
        }
        if !is_in_the_page {
            self.window = Some(one);
        } else if is_typed {
            self.window = Some(Page);
        }
        if self.odd.contains(&Odd::Insists) && from == Some(Mine) && one != Mine {
            self.due.push((self.now + 10, Due::Fetch));
        }
        if let Some(part) = self.parts.get_mut(&one) {
            part.marked = (0, part.text.len());
        }
    }

    /// Has the field hear that the cursor goes somewhere else.
    fn leave_the_field(&mut self) {
        let is_new = self.parts.get(&Field).is_some_and(|field| field.text == "new");
        if self.way == Way::Recalls && is_new && self.has_it(Field) {
            self.due.push((self.now + 100, Due::Recall));
        }
    }

    /// Puts a text into one instead of a part of what is there, if the app takes that.
    fn put(&mut self, one: One, marked: (usize, usize), text: &str) {
        let is_new = self.parts.get(&one).is_some_and(|part| part.text == "new");
        let is_stuck = self.way == Way::Refuses || (self.way == Way::Sticks && is_new);
        if one == Field && self.way == Way::Shows {
            self.due.push((self.now + 400, Due::Shows(text.to_owned())));
        } else if one != Field || !is_stuck {
            self.write(one, marked, text);
        }
    }

    /// The same for a text that nobody refuses, such as what the user types.
    fn write(&mut self, one: One, (start, length): (usize, usize), text: &str) {
        let Some(part) = self.parts.get_mut(&one) else { return };
        let most = part.text.len();
        part.text.replace_range(start.min(most)..(start + length).min(most), text);
        part.marked = (start.min(most) + text.len(), 0);
        if one != Field {
            return;
        }
        match self.way {
            Way::SendsOn if self.has_it(Field) => self.go_to(Next, false),
            Way::Writes | Way::Clears => self.due.push((self.now + 100, Due::Check)),
            Way::Takes
            | Way::Refuses
            | Way::SendsOn
            | Way::Keeps
            | Way::Recalls
            | Way::Clings
            | Way::Sticks
            | Way::Shows => {}
        }
    }

    fn whole(&self, one: One) -> (usize, usize) {
        (0, self.parts.get(&one).map_or(0, |part| part.text.len()))
    }

    /// Has something done what it was asked, and gives the error of that.
    fn do_it(&mut self, one: One, what: Did) -> i32 {
        let is_in_the_page = self.is_in_the_page(one);
        if one != Page && !self.parts.contains_key(&one) {
            return NO_ELEMENT;
        }
        match what {
            Did::Take => self.go_to(one, self.kind != Kind::Chromium),
            Did::Leave if is_in_the_page => {
                let is_kept = self.is_kept();
                self.leave_the_field();
                self.page = self.page.filter(|_| is_kept);
            }
            Did::Leave => return -25_201,
            Did::Mark(start, length) => {
                if is_in_the_page && !self.has_it(one) {
                    self.go_to(one, self.kind != Kind::Chromium);
                }
                let has_it = self.has_it(one);
                if let Some(part) = self.parts.get_mut(&one).filter(|_| has_it) {
                    let start = start.min(part.text.len());
                    part.marked = (start, length.min(part.text.len() - start));
                }
            }
            Did::Hold(held) => {
                let Held::Text(text) = held else { return -25_201 };
                // WebKit puts it over what is where the cursor is.
                let is_webkit = is_in_the_page && self.kind == Kind::WebKit;
                let one = if is_webkit { self.page } else { Some(one) };
                if let Some(one) = one {
                    self.put(one, self.whole(one), &text);
                }
            }
            Did::Replace(start, length, text) => {
                let is_empty = self.whole(one) == (0, 0);
                if !is_in_the_page || self.kind != Kind::WebKit {
                    return 0;
                }
                if !is_empty {
                    self.go_to(one, false);
                    self.put(one, (start, length), &text);
                } else if let Some(one) = self.page {
                    let marked = self.parts.get(&one).map_or((0, 0), |part| part.marked);
                    self.put(one, marked, &text);
                }
            }
        }
        0
    }

    /// Asks something of the app. A page is in another process, and does by and by what it is asked while
    /// the typing goes somewhere else. Chromium does so each time, and has the typing go there at once.
    fn order(&mut self, one: One, what: Did) -> i32 {
        let is_later = match self.kind {
            Kind::Own | Kind::Long | Kind::WebKit => false,
            Kind::Letter => one == Page || self.is_in_the_page(one),
            Kind::Chromium => self.is_in_the_page(one),
        };
        if !is_later {
            return self.do_it(one, what);
        }
        if self.kind == Kind::Chromium && what == Did::Take {
            self.window = Some(Page);
        }
        self.due.push((self.now + self.lag, Due::Does(one, what)));
        0
    }

    /// The app says nothing for so many milliseconds.
    pub(crate) const fn is_silent_for(&mut self, wait: u64) {
        self.silent_until = self.now + wait;
    }

    fn happen(&mut self, happens: Happens) {
        match happens {
            Happens::Fetches => self.run(Due::Fetch),
            Happens::Insists => {
                self.odd.push(Odd::Insists);
                self.run(Due::Fetch);
            }
            Happens::Ticks => self.run(Due::Tick),
            Happens::Silent(wait) => self.is_silent_for(wait),
            Happens::Slows(pace) => self.pace = pace,
            Happens::Forbids => self.is_forbidden = true,
            Happens::Loses(one) => {
                self.parts.remove(&one);
                self.page = self.page.filter(|it| *it != one);
                self.window = self.window.filter(|it| *it != one);
            }
            Happens::Letter => self.take_a_letter(),
            Happens::Click(one) => {
                self.used = Some(self.now);
                self.go_to(one, true);
            }
        }
    }

    /// The user writes where the typing goes, if that is in this window. Between the moment in which their
    /// field has the cursor back and the one in which it is marked again, the letter takes the place of all
    /// that is there. Nobody can take that millisecond away.
    fn take_a_letter(&mut self) {
        let one = if self.window == Some(Page) { self.page } else { self.window };
        let one = one.filter(|one| *one != Link && self.is_typed_in && self.is_in_front);
        let marked = one.and_then(|one| self.parts.get(&one)).map(|part| part.marked);
        if let Some((one, marked)) = one.zip(marked) {
            self.used = Some(self.now);
            self.write(one, marked, "x");
        }
        if one == Some(Mine) {
            self.mine = self.parts.get(&Mine).map(|part| part.text.clone()).unwrap_or_default();
        }
    }

    fn run(&mut self, due: Due) {
        match due {
            Due::Asked(one, what) => {
                self.order(one, what);
            }
            Due::Does(one, what) => {
                self.do_it(one, what);
            }
            Due::Shows(text) => {
                if let Some(field) = self.parts.get_mut(&Field) {
                    field.text = text;
                }
            }
            Due::Fetch => {
                if self.parts.contains_key(&Mine) && !self.has_it(Mine) {
                    self.go_to(Mine, false);
                }
            }
            Due::Recall => {
                if self.parts.contains_key(&Field) {
                    self.go_to(Field, false);
                }
            }
            Due::Tick => {
                self.run(Due::Fetch);
                self.due.push((self.now + 4, Due::Tick));
            }
            Due::Check => {
                let text = if self.way == Way::Clears { "" } else { "New" };
                if let Some(field) = self.parts.get_mut(&Field) {
                    field.text = text.to_owned();
                }
            }
        }
    }

    /// Lets so many milliseconds go by. An app that says nothing does nothing either until it goes on.
    fn pass(&mut self, wait: u64) {
        let end = self.now + wait;
        loop {
            let first = self.due.iter().enumerate().min_by_key(|(nth, (at, _))| (*at, *nth));
            let first = first.map(|(nth, (at, _))| (nth, (*at).max(self.silent_until)));
            let Some((nth, at)) = first.filter(|(_, at)| *at <= end) else { break };
            self.now = self.now.max(at);
            let (_, due) = self.due.remove(nth);
            self.run(due);
        }
        self.now = end;
    }
}

/// The app, and the time.
pub(crate) struct World {
    pub(crate) clock: ManualClock,
    /// What happens, and at which question.
    pub(crate) happens: Option<(usize, Happens)>,
    pub(crate) asked: Cell<usize>,
    /// What was looked for in the page.
    pub(crate) searches: RefCell<Vec<Search>>,
    pub(crate) inside: RefCell<Inside>,
}

impl World {
    /// An app with the cursor there. The user has written in their field, and marked a word of it.
    pub(crate) fn new(kind: Kind, cursor: Option<One>) -> Self {
        let part = |text: &str, marked| Part { text: text.to_owned(), marked };
        let mut parts = BTreeMap::from([
            (Mine, part("what I have begun", (5, 4))),
            (Field, part("old", (0, 0))),
            (Next, part("", (0, 0))),
        ]);
        let has_a_page = !matches!(kind, Kind::Own | Kind::Long);
        if has_a_page {
            parts.insert(Address, part("example.com", (2, 3)));
            parts.insert(Link, part("", (0, 0)));
        }
        let mut inside = Inside {
            kind,
            way: Way::Takes,
            parts,
            page: None,
            window: has_a_page.then_some(Page),
            is_typed_in: true,
            is_in_front: true,
            secret: None,
            mine: "what I have begun".to_owned(),
            odd: Vec::new(),
            lag: 30,
            used: None,
            is_forbidden: false,
            pace: 1,
            silent_until: 0,
            now: 0,
            due: Vec::new(),
            did: Vec::new(),
        };
        if let Some(cursor) = cursor {
            if inside.is_in_the_page(cursor) {
                inside.page = Some(cursor);
            } else {
                inside.window = Some(cursor);
            }
        }
        let clock = ManualClock::new(WallTime(0));
        let searches = RefCell::new(Vec::new());
        Self { clock, happens: None, asked: Cell::new(0), searches, inside: RefCell::new(inside) }
    }

    /// The same with something else about it.
    pub(crate) fn with(self, change: impl FnOnce(&mut Inside)) -> Self {
        change(&mut self.inside.borrow_mut());
        self
    }

    /// The same with this text in the field.
    pub(crate) fn field(self, text: &str) -> Self {
        self.with(|inside| inside.parts.get_mut(&Field).unwrap().text = text.to_owned())
    }

    pub(crate) fn at(self, nth: usize, happens: Happens) -> Self {
        Self { happens: Some((nth, happens)), ..self }
    }

    pub(crate) fn place(&self) -> Place<One> {
        let inside = self.inside.borrow();
        let pages = if inside.is_in_the_page(Field) { vec![Frame, Page] } else { Vec::new() };
        let replaces = inside.kind == Kind::WebKit;
        let fields = vec![Field, Next, Mine, Address];
        Place { field: Field, windows: vec![Window], pages, fields, replaces }
    }

    pub(crate) fn pass(&self, wait: Duration) {
        self.inside.borrow_mut().pass(u64::try_from(wait.as_millis()).unwrap());
        self.clock.advance(wait);
    }

    /// All that was asked for since the last time.
    pub(crate) fn did(&self) -> Vec<(One, Did)> {
        std::mem::take(&mut self.inside.borrow_mut().did)
    }

    pub(crate) fn text(&self, one: One) -> Option<String> {
        self.inside.borrow().parts.get(&one).map(|part| part.text.clone())
    }

    /// Who has the cursor of the page and that of the window, and what is marked where the typing goes.
    pub(crate) fn cursor_of_all(&self) -> (Option<One>, Option<One>, Option<(usize, usize)>) {
        let inside = self.inside.borrow();
        let (page, window) = (inside.page, inside.window);
        let typed = if window == Some(Page) { page } else { window };
        (page, window, typed.and_then(|one| inside.parts.get(&one)).map(|part| part.marked))
    }

    /// Puts a question to the app. One that says nothing does later what it was asked.
    fn ask<T>(
        &self,
        patience: &Patience<'_>,
        order: Option<(One, Did)>,
        answer: impl FnOnce(&mut Inside) -> T,
    ) -> Result<T, Silence> {
        let asked = patience.ask(|wait| {
            let nth = self.asked.replace(self.asked.get() + 1);
            let mut inside = self.inside.borrow_mut();
            if let Some((_, happens)) = self.happens.filter(|(at, _)| *at == nth) {
                inside.happen(happens);
            }
            if inside.is_forbidden {
                return Err(Silence::Forbidden);
            }
            inside.did.extend(order.clone());
            let silent = inside.silent_until.saturating_sub(inside.now);
            let takes = Duration::from_millis(silent + inside.pace);
            if takes > wait {
                let now = inside.now;
                inside.due.extend(order.map(|(one, what)| (now, Due::Asked(one, what))));
                drop(inside);
                self.pass(wait);
                return Err(Silence::Late);
            }
            drop(inside);
            self.pass(takes);
            Ok(answer(&mut self.inside.borrow_mut()))
        });
        asked.map_or(Err(Silence::Unasked), |(answer, _)| answer)
    }
}

impl App for World {
    type One = One;

    fn held(&self, one: &One, patience: &Patience<'_>) -> Result<Option<Held>, Silence> {
        self.ask(patience, None, |inside| {
            let part = inside.parts.get(one)?;
            let is_named = inside.odd.contains(&Odd::Named) && !part.text.is_empty();
            let text = if is_named { "\u{fffc}" } else { &part.text };
            let is_untold = inside.odd.contains(&Odd::Untold);
            Some(if is_untold { Held::Untold } else { Held::Text(text.to_owned()) })
        })
    }

    fn cursor(&self, one: &One, patience: &Patience<'_>) -> Result<Option<Cursor>, Silence> {
        self.ask(patience, None, |inside| {
            let part = inside.parts.get(one);
            let is_typed_in = inside.is_typed_in;
            let (role, is_here) = match one {
                Window | Other => ("AXWindow", true),
                Page => {
                    let is_here = inside.window == Some(Page) && is_typed_in && inside.is_in_front;
                    // One of `WebKit`'s says so while something in it has the cursor, and one of
                    // Chromium's while nothing has.
                    let is_only = inside.page.is_none() == (inside.kind == Kind::Chromium);
                    ("AXWebArea", is_here && is_only)
                }
                Frame => ("AXWebArea", false),
                Theirs => ("AXTextField", !is_typed_in),
                Link => ("AXLink", inside.has_it(Link)),
                Address | Mine | Field | Next => {
                    part?;
                    let is_told = is_typed_in || inside.is_in_the_page(*one);
                    let is_long = inside.kind == Kind::Long && *one == Field;
                    let role = if is_long { "AXTextArea" } else { "AXTextField" };
                    (role, inside.has_it(*one) && is_told)
                }
            };
            let is_secret = inside.secret == Some(*one);
            let is_said = *one != Mine || !inside.odd.contains(&Odd::Unsaid);
            let part = part.filter(|_| *one != Link);
            Some(Cursor {
                role: role.to_owned(),
                subrole: if is_secret { "AXSecureTextField" } else { "" }.to_owned(),
                is_here: is_said.then_some(is_here),
                marked: part.map(|part| part.marked).map(marked),
                count: part.map(|part| i64::try_from(part.text.len()).unwrap()),
            })
        })
    }

    fn is_edited(&self, one: &One, patience: &Patience<'_>) -> Result<bool, Silence> {
        self.ask(patience, None, |inside| {
            let is_edited = inside.has_it(*one) || inside.odd.contains(&Odd::AllEdited);
            let is_long = inside.kind == Kind::Long && *one == Field;
            !inside.is_in_the_page(*one) && !is_long && is_edited
        })
    }

    fn typed_in(&self, patience: &Patience<'_>) -> Result<[Option<One>; 2], Silence> {
        self.ask(patience, None, |inside| {
            if !inside.is_typed_in {
                return [Some(Other), Some(Theirs)];
            }
            let is_named = inside.is_in_front || inside.kind == Kind::Chromium;
            let named = match inside.window {
                None => Some(Window),
                Some(Page) => is_named.then_some(inside.page.unwrap_or(Page)),
                Some(own) => Some(own),
            };
            [Some(Window), named]
        })
    }

    fn found(
        &self,
        page: &One,
        what: Search,
        patience: &Patience<'_>,
    ) -> Result<Vec<One>, Silence> {
        assert_eq!(*page, Page, "each frame has only its own");
        self.searches.borrow_mut().push(what);
        self.ask(patience, None, |inside| {
            let parts = inside.parts.keys().copied().filter(|one| inside.is_in_the_page(*one));
            parts.filter(|one| what == Search::All || *one != Link).collect()
        })
    }

    fn does(&self, one: &One, order: Order<'_>, patience: &Patience<'_>) -> Result<i32, Silence> {
        let what = Did::from(order);
        self.ask(patience, Some((*one, what.clone())), |inside| inside.order(*one, what))
    }

    fn is_used(&self) -> bool {
        let inside = self.inside.borrow();
        inside.used.is_some_and(|used| inside.now - used < 500)
    }

    fn rest(&self, patience: &Patience<'_>) -> bool {
        let is_time = !patience.is_over();
        if is_time {
            self.pass(Duration::from_millis(20));
        }
        is_time
    }
}

const fn marked((start, length): (usize, usize)) -> Marked {
    Marked { start, length }
}
