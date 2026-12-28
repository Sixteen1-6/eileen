//! Fake AT-SPI2 services: on a session bus, the launcher's `org.a11y.Bus` and `org.a11y.Status`
//! ([`Session`]); on an accessibility bus, a registry ([`registry`]) and apps ([`App`]), each of
//! whose objects is a [`Node`] that serves `org.a11y.atspi.Accessible`, and `Text`, `Action`, `Value`
//! and `Application` when it has text, actions, a value and a toolkit. The numbers here are AT-SPI2's
//! own, written out, so the tests do not read the crate's tables to check them.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eileen_dbus_linux::testing::{PrivateBus, serve};
use eileen_desktop_linux::ObjectRef;
use zbus::OwnedObjectPath;
use zbus::fdo;
use zbus::message::Header;

/// The launcher's object on the session bus.
const LAUNCHER: &str = "/org/a11y/bus";
/// The registry's bus name on the accessibility bus.
const REGISTRY: &str = "org.a11y.atspi.Registry";
/// The registry's root object, and every app's.
pub(crate) const ROOT: &str = "/org/a11y/atspi/accessible/root";
/// The path of the null reference.
pub(crate) const NULL: &str = "/org/a11y/atspi/null";

/// `ATSPI_STATE_ACTIVE`.
pub(crate) const ACTIVE: u32 = 1;
/// `ATSPI_STATE_CHECKED`.
pub(crate) const CHECKED: u32 = 4;
/// `ATSPI_STATE_DEFUNCT`.
pub(crate) const DEFUNCT: u32 = 6;
/// `ATSPI_STATE_EDITABLE`.
pub(crate) const EDITABLE: u32 = 7;
/// `ATSPI_STATE_ENABLED`.
pub(crate) const ENABLED: u32 = 8;
/// `ATSPI_STATE_EXPANDABLE`.
pub(crate) const EXPANDABLE: u32 = 9;
/// `ATSPI_STATE_EXPANDED`.
pub(crate) const EXPANDED: u32 = 10;
/// `ATSPI_STATE_FOCUSABLE`.
pub(crate) const FOCUSABLE: u32 = 11;
/// `ATSPI_STATE_FOCUSED`.
pub(crate) const FOCUSED: u32 = 12;
/// `ATSPI_STATE_ICONIFIED`.
pub(crate) const ICONIFIED: u32 = 15;
/// `ATSPI_STATE_PRESSED`.
pub(crate) const PRESSED: u32 = 20;
/// `ATSPI_STATE_SELECTABLE`.
pub(crate) const SELECTABLE: u32 = 22;
/// `ATSPI_STATE_SELECTED`.
pub(crate) const SELECTED: u32 = 23;
/// `ATSPI_STATE_SENSITIVE`.
pub(crate) const SENSITIVE: u32 = 24;
/// `ATSPI_STATE_SHOWING`.
pub(crate) const SHOWING: u32 = 25;
/// `ATSPI_STATE_VISIBLE`.
pub(crate) const VISIBLE: u32 = 30;
/// `ATSPI_STATE_MANAGES_DESCENDANTS`.
pub(crate) const MANAGES_DESCENDANTS: u32 = 31;
/// `ATSPI_STATE_INDETERMINATE`, in the second word.
pub(crate) const INDETERMINATE: u32 = 32;
/// `ATSPI_STATE_READ_ONLY`.
pub(crate) const READ_ONLY: u32 = 43;

/// The bus's error for a call its callee let pass its timeout.
pub(crate) const NO_REPLY: &str = "org.freedesktop.DBus.Error.NoReply";
/// The error for a call its callee refuses to answer.
pub(crate) const ACCESS_DENIED: &str = "org.freedesktop.DBus.Error.AccessDenied";
/// The error for a method the object does not have.
pub(crate) const UNKNOWN_METHOD: &str = "org.freedesktop.DBus.Error.UnknownMethod";
/// The error for an object the app does not serve, or no longer does.
pub(crate) const UNKNOWN_OBJECT: &str = "org.freedesktop.DBus.Error.UnknownObject";
/// The error for an interface the object does not have.
pub(crate) const UNKNOWN_INTERFACE: &str = "org.freedesktop.DBus.Error.UnknownInterface";
/// The error for a property the object does not have.
pub(crate) const UNKNOWN_PROPERTY: &str = "org.freedesktop.DBus.Error.UnknownProperty";
/// The error for a method the object has and does not support.
pub(crate) const NOT_SUPPORTED: &str = "org.freedesktop.DBus.Error.NotSupported";
/// The error for arguments the object cannot use.
const INVALID_ARGS: &str = "org.freedesktop.DBus.Error.InvalidArgs";
/// `ATSPI_TEXT_GRANULARITY_CHAR`.
const CHAR: u32 = 0;
/// `ATSPI_TEXT_GRANULARITY_LINE`.
const LINE: u32 = 3;

/// A reference as AT-SPI2 sends one: a bus name and a path.
pub(crate) type Reference = (String, OwnedObjectPath);

/// A failed method call, answered by the error's name alone: one of D-Bus's own, or any name the
/// app chose, which the bus carries as it is.
#[derive(Debug)]
struct Failure(&'static str);

impl zbus::DBusError for Failure {
    fn create_reply(&self, msg: &Header<'_>) -> zbus::Result<zbus::Message> {
        zbus::Message::error(msg, self.0).build(&())
    }

    fn name(&self) -> zbus::names::ErrorName<'_> {
        zbus::names::ErrorName::from_static_str_unchecked(self.0)
    }

    fn description(&self) -> Option<&str> {
        None
    }
}

/// `GetState`'s two words for `states`.
pub(crate) fn words(states: &[u32]) -> Vec<u32> {
    let mut words = vec![0_u32; 2];
    for &state in states {
        words[usize::try_from(state / 32).unwrap()] |= 1 << (state % 32);
    }
    words
}

/// Pauses tokio's clock, the one a slow listing waits on: a test with one calls this once its
/// setup is done, so the fake's wait is the one timer, which tokio fires as soon as the runtime
/// is idle, and no test waits in real time for it.
pub(crate) fn pause_clock() {
    tokio::time::pause();
}

/// How many calls `counter` counted.
pub(crate) fn count(counter: &AtomicU32) -> u32 {
    counter.load(Ordering::SeqCst)
}

/// The fake launcher's `org.a11y.Bus`.
struct Launcher {
    address: Arc<Mutex<String>>,
}

#[zbus::interface(name = "org.a11y.Bus")]
impl Launcher {
    fn get_address(&self) -> String {
        self.address.lock().unwrap().clone()
    }
}

/// The fake launcher's `org.a11y.Status`, which counts the writes of `IsEnabled`.
struct Status {
    enabled: Arc<AtomicBool>,
    writes: Arc<AtomicU32>,
}

#[zbus::interface(name = "org.a11y.Status")]
impl Status {
    #[zbus(property)]
    fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::SeqCst)
    }

    #[zbus(property)]
    fn set_is_enabled(&mut self, enabled: bool) {
        self.writes.fetch_add(1, Ordering::SeqCst);
        self.enabled.store(enabled, Ordering::SeqCst);
    }
}

/// A session bus with the fake launcher on it.
pub(crate) struct Session {
    /// A connection to the session bus, as the client is given one.
    pub(crate) conn: zbus::Connection,
    /// What the launcher's `GetAddress` answers.
    pub(crate) address: Arc<Mutex<String>>,
    /// What `IsEnabled` reads: off at the start.
    pub(crate) enabled: Arc<AtomicBool>,
    /// How many times `IsEnabled` was written.
    pub(crate) writes: Arc<AtomicU32>,
    /// The launcher's connection, which receives every call to it.
    pub(crate) launcher: zbus::Connection,
    /// The session bus itself.
    pub(crate) bus: PrivateBus,
}

impl Session {
    /// A session bus whose launcher answers `address`.
    pub(crate) async fn start(address: &str) -> Self {
        let bus = PrivateBus::start();
        let address = Arc::new(Mutex::new(address.to_owned()));
        let launcher = Launcher { address: Arc::clone(&address) };
        let launcher = serve(&bus, "org.a11y.Bus", LAUNCHER, launcher).await;
        let (enabled, writes) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicU32::new(0)));
        let status = Status { enabled: Arc::clone(&enabled), writes: Arc::clone(&writes) };
        let added = launcher.object_server().at(LAUNCHER, status).await.unwrap();
        // zbus hands an interface back when the path already has one of its name.
        assert!(added.is_none(), "Status is served");
        let conn = bus.connect().await;
        Self { conn, address, enabled, writes, launcher, bus }
    }
}

/// The calls one fake object received.
#[derive(Debug, Clone, Default)]
pub(crate) struct Calls {
    /// How many `GetChildren` calls listed its children.
    pub(crate) listings: Arc<AtomicU32>,
    /// How many `GetChildAtIndex` calls read a child.
    pub(crate) index_reads: Arc<AtomicU32>,
    /// The range each `Text.GetText` call asked for.
    pub(crate) text_reads: Arc<Mutex<Vec<(i32, i32)>>>,
    /// How many `GetRole` calls came.
    pub(crate) role_reads: Arc<AtomicU32>,
    /// How many times `Text.CharacterCount` was read.
    pub(crate) count_reads: Arc<AtomicU32>,
    /// How many calls its `Text` received, of any of its members.
    pub(crate) text_uses: Arc<AtomicU32>,
    /// How many `Action.GetName` calls came.
    pub(crate) action_names: Arc<AtomicU32>,
    /// How many of `text_uses` asked what is marked.
    pub(crate) marked_reads: Arc<AtomicU32>,
}

/// What a fake object answers. The default has no name, role 0, no states and no children.
#[derive(Debug, Clone, Default)]
#[expect(clippy::struct_excessive_bools, reason = "each is a fault a test turns on by itself")]
pub(crate) struct Node {
    /// `Name`.
    pub(crate) name: String,
    /// `GetRole`'s number.
    pub(crate) role: u32,
    /// `GetState`'s words.
    pub(crate) states: Vec<u32>,
    /// `GetInterfaces`' names.
    pub(crate) interfaces: Vec<String>,
    /// `ChildCount`, which a test can make wrong.
    pub(crate) child_count: i32,
    /// What `GetChildren` answers, and `GetChildAtIndex` by index.
    pub(crate) children: Vec<Reference>,
    /// `GetChildren` is an unknown method, as in an app that has none.
    pub(crate) no_get_children: bool,
    /// Every read answers `org.freedesktop.DBus.Error.NoReply`, as the bus does for an app
    /// that let a call pass its timeout.
    pub(crate) no_reply: bool,
    /// Every method, but no property, answers this error name, one the app chose.
    pub(crate) error_name: Option<&'static str>,
    /// `GetChildren` and `GetChildAtIndex` answer this error name, and every other read answers.
    pub(crate) listing_error: Option<&'static str>,
    /// `GetChildren` and `GetChildAtIndex` each wait this long on tokio's clock first, which a
    /// test on one runtime can pause with [`pause_clock`].
    pub(crate) slow_listing: Option<Duration>,
    /// `GetRole` never answers.
    pub(crate) silent: bool,
    /// `GetRole` closes the app's connection in place of an answer, as an app that quits then does.
    pub(crate) quits: bool,
    /// `GetRole` answers this many times, then never again.
    pub(crate) answers: Option<u32>,
    /// The text it holds, which `Text.GetText` and `GetCharacterAtOffset` answer from; `None`
    /// serves no `Text`.
    pub(crate) text: Option<String>,
    /// The marked ranges of it.
    pub(crate) marked: Vec<(i32, i32)>,
    /// `Description`; `None` answers with an error.
    pub(crate) description: Option<&'static str>,
    /// What it is named after, as `GetRelationSet` gives it.
    pub(crate) labelled_by: Vec<Reference>,
    /// `GetRelationSet` says that it is named after something, whether or not that is still there, as
    /// GTK 4 does of a label that is gone.
    pub(crate) label_gone: bool,
    /// Set once `GetRelationSet` has answered.
    pub(crate) asked_after: Arc<AtomicBool>,
    /// `GetRelationSet` answers this error name.
    pub(crate) relation_error: Option<&'static str>,
    /// `Name` answers with an error once `GetRelationSet` has answered.
    pub(crate) loses_name: bool,
    /// `Parent` answers with an error, as an app does that has none to tell.
    pub(crate) orphan: bool,
    /// `AccessibleId`; `None` answers as an app from before it does.
    pub(crate) id: Option<String>,
    /// `AccessibleId` answers as an app past its timeout does.
    pub(crate) id_silent: bool,
    /// Set once `GetText` has answered.
    pub(crate) read: Arc<AtomicBool>,
    /// What `GetText` answers from in place of `text`: what it held at that moment.
    pub(crate) held: Option<&'static str>,
    /// The role it has, and what it displays, once `GetText` has answered.
    pub(crate) turns: Option<(u32, &'static str)>,
    /// The name and the states it has once another node's `read` is set.
    pub(crate) later: Option<(Arc<AtomicBool>, String, Vec<u32>)>,
    /// `GetText` answers its whole text whatever range is asked for, so the bound a test sees is
    /// the client's own.
    pub(crate) any_range: bool,
    /// What it displays for its text, which `GetStringAtOffset` answers from, as GTK's does;
    /// `None` displays the text itself.
    pub(crate) shown: Option<String>,
    /// Where `GetStringAtOffset` says that any line starts.
    pub(crate) line_start: Option<i32>,
    /// `GetStringAtOffset` answers this error name.
    pub(crate) string_error: Option<&'static str>,
    /// What `CharacterCount` answers, one a read, before the text's own length: `None` fails
    /// that read.
    pub(crate) counts: Vec<Option<i32>>,
    /// What its actions are called, as `GetName` gives it: an empty one answers with an error, as
    /// GTK 4 does for a widget that cannot be used. With none it serves no `Action`.
    pub(crate) actions: Vec<&'static str>,
    /// `Action` never answers.
    pub(crate) silent_actions: bool,
    /// `Value.CurrentValue`; `None` serves no `Value`.
    pub(crate) value: Option<f64>,
    /// `Application.ToolkitName`; `None` serves no `Application`.
    pub(crate) toolkit: Option<&'static str>,
    /// The calls it receives.
    pub(crate) calls: Calls,
}

impl Node {
    /// A showing object with `children`, which says how many it has.
    pub(crate) fn showing(name: &str, children: Vec<Reference>) -> Self {
        let child_count = i32::try_from(children.len()).unwrap();
        Self {
            name: name.to_owned(),
            states: words(&[SHOWING]),
            child_count,
            children,
            ..Self::default()
        }
    }

    /// The name and the states it has now.
    fn now(&self) -> (&String, &Vec<u32>) {
        match &self.later {
            Some((read, name, states)) if read.load(Ordering::SeqCst) => (name, states),
            _ => (&self.name, &self.states),
        }
    }

    /// The role it has and what it displays by now, where that is another than at first.
    fn turned(&self) -> Option<(u32, &'static str)> {
        self.turns.filter(|_| self.read.load(Ordering::SeqCst))
    }

    /// Fails a property read as an app past its timeout does, when the node says so.
    fn property(&self) -> fdo::Result<()> {
        if self.no_reply {
            return Err(fdo::Error::NoReply("the app did not answer".to_owned()));
        }
        Ok(())
    }

    /// Fails a method as the node says: as an app past its timeout, or with its own error name.
    fn read(&self) -> Result<(), Failure> {
        if self.no_reply {
            return Err(Failure(NO_REPLY));
        }
        self.error_name.map_or(Ok(()), |name| Err(Failure(name)))
    }

    /// What a listing, by index or not, does first: waits when the node is slow, and fails when
    /// the node says so.
    async fn listing(&self) -> Result<(), Failure> {
        if let Some(wait) = self.slow_listing {
            tokio::time::sleep(wait).await;
        }
        self.listing_error.map_or(Ok(()), |name| Err(Failure(name)))
    }
}

/// A fake object's `org.a11y.atspi.Accessible`.
struct Object(Node, Parents);

/// What each object of an app is in, by its path, as the objects that hold others were served.
type Parents = Arc<Mutex<HashMap<String, Reference>>>;

#[zbus::interface(name = "org.a11y.atspi.Accessible")]
impl Object {
    #[zbus(property)]
    fn name(&self) -> fdo::Result<String> {
        if self.0.loses_name && self.0.asked_after.load(Ordering::SeqCst) {
            return Err(fdo::Error::Failed("the app has no name for it".to_owned()));
        }
        self.0.property().map(|()| self.0.now().0.clone())
    }

    #[zbus(property)]
    fn description(&self) -> fdo::Result<&'static str> {
        self.0.property()?;
        self.0.description.ok_or_else(|| fdo::Error::UnknownProperty("Description".to_owned()))
    }

    #[zbus(property)]
    fn parent(&self, #[zbus(header)] header: Option<Header<'_>>) -> fdo::Result<Reference> {
        if self.0.orphan {
            return Err(fdo::Error::Failed("the app has no parent".to_owned()));
        }
        let path = header.and_then(|header| header.path().map(ToString::to_string));
        let parent = path.and_then(|path| self.1.lock().unwrap().get(&path).cloned());
        Ok(parent.unwrap_or_else(|| (String::new(), NULL.try_into().unwrap())))
    }

    #[zbus(property)]
    fn child_count(&self) -> fdo::Result<i32> {
        self.0.property().map(|()| self.0.child_count)
    }

    #[zbus(property)]
    fn accessible_id(&self) -> fdo::Result<String> {
        if self.0.id_silent {
            return Err(fdo::Error::NoReply("the app did not answer".to_owned()));
        }
        self.0.id.clone().ok_or_else(|| fdo::Error::UnknownProperty("AccessibleId".to_owned()))
    }

    async fn get_role(&self, #[zbus(connection)] conn: &zbus::Connection) -> Result<u32, Failure> {
        let asked = self.0.calls.role_reads.fetch_add(1, Ordering::SeqCst);
        if self.0.quits {
            conn.clone().close().await.unwrap();
        }
        if self.0.silent || self.0.answers.is_some_and(|answers| asked >= answers) {
            std::future::pending::<()>().await;
        }
        self.0.read().map(|()| self.0.turned().map_or(self.0.role, |(role, _)| role))
    }

    fn get_state(&self) -> Result<Vec<u32>, Failure> {
        self.0.read().map(|()| self.0.now().1.clone())
    }

    fn get_interfaces(&self) -> Result<Vec<String>, Failure> {
        self.0.read().map(|()| self.0.interfaces.clone())
    }

    /// GTK 4 gives what an object is described by (18) beside what it is named after (2).
    fn get_relation_set(&self) -> Result<Vec<(u32, Vec<Reference>)>, Failure> {
        if let Some(name) = self.0.relation_error {
            return Err(Failure(name));
        }
        let mut relations = vec![(18, vec![(String::new(), NULL.try_into().unwrap())])];
        if self.0.label_gone || !self.0.labelled_by.is_empty() {
            relations.push((2, self.0.labelled_by.clone()));
        }
        self.0.asked_after.store(true, Ordering::SeqCst);
        self.0.read().map(|()| relations)
    }

    async fn get_children(&self) -> Result<Vec<Reference>, Failure> {
        self.0.calls.listings.fetch_add(1, Ordering::SeqCst);
        self.0.listing().await?;
        if self.0.no_get_children {
            return Err(Failure(UNKNOWN_METHOD));
        }
        self.0.read().map(|()| self.0.children.clone())
    }

    async fn get_child_at_index(&self, index: i32) -> Result<Reference, Failure> {
        self.0.calls.index_reads.fetch_add(1, Ordering::SeqCst);
        self.0.listing().await?;
        self.0.read()?;
        let child = usize::try_from(index).ok().and_then(|index| self.0.children.get(index));
        child.cloned().ok_or(Failure(INVALID_ARGS))
    }
}

/// A fake object's `org.a11y.atspi.Text`, which counts every call it receives. It gives nothing
/// for a range that ends past its text, as Firefox does.
struct Text(Node);

impl Text {
    /// The text it holds, one call counted.
    fn text(&self) -> &str {
        self.0.calls.text_uses.fetch_add(1, Ordering::SeqCst);
        self.0.text.as_deref().unwrap_or_default()
    }
}

#[zbus::interface(name = "org.a11y.atspi.Text")]
impl Text {
    #[zbus(property)]
    fn character_count(&self) -> fdo::Result<i32> {
        let length = i32::try_from(self.text().chars().count()).unwrap();
        let read = self.0.calls.count_reads.fetch_add(1, Ordering::SeqCst);
        let count = self.0.counts.get(usize::try_from(read).unwrap());
        let failed = || fdo::Error::Failed("the app has no count".to_owned());
        count.copied().unwrap_or(Some(length)).ok_or_else(failed)
    }

    fn get_text(&self, start_offset: i32, end_offset: i32) -> String {
        self.0.calls.text_reads.lock().unwrap().push((start_offset, end_offset));
        let text = self.text();
        let text = self.0.held.unwrap_or(text);
        self.0.read.store(true, Ordering::SeqCst);
        if self.0.any_range {
            return text.to_owned();
        }
        let start = usize::try_from(start_offset).unwrap();
        let end = usize::try_from(end_offset).unwrap();
        if end > text.chars().count() {
            return String::new();
        }
        text.chars().take(end).skip(start).collect()
    }

    fn get_character_at_offset(&self, offset: i32) -> i32 {
        let found = self.text().chars().nth(usize::try_from(offset).unwrap());
        found.map_or(0, |found| i32::try_from(u32::from(found)).unwrap())
    }

    /// Asked for the character at an offset within its text, or for the line that this is in, which for
    /// the first of a line is the one before, as GTK 4 answers where a line goes on. The end of a
    /// paragraph displays nothing, as in GTK's text view.
    fn get_string_at_offset(
        &self,
        offset: i32,
        granularity: u32,
    ) -> Result<(String, i32, i32), Failure> {
        let text = self.text();
        let shown = self.0.shown.as_deref().unwrap_or(text);
        let shown = self.0.turned().map_or(shown, |(_, shown)| shown);
        if let Some(name) = self.0.string_error {
            return Err(Failure(name));
        }
        let found: String = match (offset, granularity) {
            (0.., CHAR) if usize::try_from(offset).unwrap() < text.chars().count() => {
                let found = shown.chars().nth(usize::try_from(offset).unwrap());
                found
                    .filter(|found| !['\n', '\r', '\u{2029}'].contains(found))
                    .into_iter()
                    .collect()
            }
            (0.., LINE) => {
                let mut start = 0;
                let line = shown.split('\n').find(|line| {
                    let end = start + i32::try_from(line.chars().count()).unwrap() + 1;
                    let is_in = offset <= end;
                    start = if is_in { start } else { end };
                    is_in
                });
                let line = line.ok_or(Failure(INVALID_ARGS))?;
                let end = start + i32::try_from(line.chars().count()).unwrap();
                return Ok((line.to_owned(), self.0.line_start.unwrap_or(start), end));
            }
            _ => return Err(Failure(INVALID_ARGS)),
        };
        let end = i32::try_from(found.chars().count()).unwrap();
        Ok((found, offset, offset + end))
    }

    fn get_n_selections(&self) -> i32 {
        self.0.calls.marked_reads.fetch_add(1, Ordering::SeqCst);
        i32::try_from(self.0.marked.len()).unwrap()
    }

    fn get_selection(&self, selection_num: i32) -> Result<(i32, i32), Failure> {
        self.0.calls.marked_reads.fetch_add(1, Ordering::SeqCst);
        let range = usize::try_from(selection_num).ok().and_then(|n| self.0.marked.get(n));
        range.copied().ok_or(Failure(INVALID_ARGS))
    }
}

/// A fake object's `org.a11y.atspi.Action`. It has `GetName` and not the `GetActions` of the real
/// one, whose names are translated and leave out what is off.
struct Action(Node);

#[zbus::interface(name = "org.a11y.atspi.Action")]
impl Action {
    #[zbus(property, name = "NActions")]
    async fn n_actions(&self) -> i32 {
        if self.0.silent_actions {
            std::future::pending::<()>().await;
        }
        i32::try_from(self.0.actions.len()).unwrap()
    }

    fn get_name(&self, index: i32) -> Result<String, Failure> {
        self.0.calls.action_names.fetch_add(1, Ordering::SeqCst);
        let name = usize::try_from(index).ok().and_then(|index| self.0.actions.get(index));
        name.filter(|name| !name.is_empty()).map(|&name| name.into()).ok_or(Failure(INVALID_ARGS))
    }
}

/// A fake object's `org.a11y.atspi.Value`.
struct Value(f64);

#[zbus::interface(name = "org.a11y.atspi.Value")]
impl Value {
    #[zbus(property)]
    const fn current_value(&self) -> f64 {
        self.0
    }
}

/// A fake app's `org.a11y.atspi.Application`.
struct Application(&'static str);

#[zbus::interface(name = "org.a11y.atspi.Application")]
impl Application {
    #[zbus(property)]
    const fn toolkit_name(&self) -> &str {
        self.0
    }
}

/// What a fake app serves from its start, for its connection to take calls from then on. zbus drops
/// a call that comes before its object server has begun to listen, which takes a round trip to
/// the bus; a connection built with an object waits for it, and `Connection::object_server` does
/// not.
struct Started;

#[zbus::interface(name = "org.eileen.test.Started")]
impl Started {}

/// A fake app on an accessibility bus: a connection that serves the objects a test adds.
pub(crate) struct App {
    conn: zbus::Connection,
    parents: Parents,
}

impl App {
    /// An app with no objects yet.
    pub(crate) async fn start(bus: &PrivateBus) -> Self {
        Self::at(bus.address()).await
    }

    /// An app with no objects yet on the bus at `address`, as another process reaches it. It says that
    /// it is made with GTK 3 until it is given a root, which says that itself.
    pub(crate) async fn at(address: &str) -> Self {
        let builder = zbus::connection::Builder::address(address);
        let builder = builder.serve_at("/started", Started).serve_at(ROOT, Application("gtk"));
        let conn = builder.build().await.unwrap();
        Self { conn, parents: Parents::default() }
    }

    /// The unique name of the app's connection.
    pub(crate) fn name(&self) -> String {
        self.conn.unique_name().unwrap().to_string()
    }

    /// The app's connection, which receives every call to its objects.
    pub(crate) fn connection(&self) -> &zbus::Connection {
        &self.conn
    }

    /// Closes the app's connection, as an app that quits does.
    pub(crate) async fn close(self) {
        self.conn.close().await.unwrap();
    }

    /// A reference to the app's object at `path`, as AT-SPI2 sends one.
    pub(crate) fn reference(&self, path: &str) -> Reference {
        (self.name(), OwnedObjectPath::try_from(path).unwrap())
    }

    /// References to the app's objects at `paths`.
    pub(crate) fn references(&self, paths: &[&str]) -> Vec<Reference> {
        paths.iter().map(|path| self.reference(path)).collect()
    }

    /// The app's object at `path`, as the client names it.
    pub(crate) fn object(&self, path: &str) -> ObjectRef {
        let bus = self.conn.unique_name().unwrap().to_owned();
        ObjectRef { bus, path: OwnedObjectPath::try_from(path).unwrap() }
    }

    /// Serves `node` at `path`, and its `Text`, `Action`, `Value` and `Application`, which it then names
    /// among its interfaces, when it has them; the calls it will receive.
    pub(crate) async fn add(&self, path: &str, mut node: Node) -> Calls {
        let calls = node.calls.clone();
        let server = self.conn.object_server();
        if path == ROOT {
            // It is there from the start, and gone where this root was served before.
            let _ignored = server.remove::<Application, _>(path).await;
        }
        if node.text.is_some() {
            let text = Text(node.clone());
            assert!(server.at(path, text).await.unwrap().is_none(), "Text is served at {path}");
            node.interfaces.push("org.a11y.atspi.Text".to_owned());
        }
        if !node.actions.is_empty() {
            assert!(
                server.at(path, Action(node.clone())).await.unwrap().is_none(),
                "Action is served"
            );
            node.interfaces.push("org.a11y.atspi.Action".to_owned());
        }
        if let Some(value) = node.value {
            assert!(server.at(path, Value(value)).await.unwrap().is_none(), "Value is served");
            node.interfaces.push("org.a11y.atspi.Value".to_owned());
        }
        if let Some(toolkit) = node.toolkit {
            assert!(
                server.at(path, Application(toolkit)).await.unwrap().is_none(),
                "Application is served"
            );
            node.interfaces.push("org.a11y.atspi.Application".to_owned());
        }
        for (_, child) in &node.children {
            self.parents.lock().unwrap().insert(child.to_string(), self.reference(path));
        }
        let object = Object(node, Arc::clone(&self.parents));
        assert!(server.at(path, object).await.unwrap().is_none(), "{path} is served");
        calls
    }

    /// Serves the object at `path` no longer: a call to it is `UnknownObject` from then on, from an
    /// app that is still there.
    pub(crate) async fn remove(&self, path: &str) {
        let server = self.conn.object_server();
        // An object without one of these answers with an error, and the last one takes the path away.
        let _ignored = server.remove::<Application, _>(path).await;
        let _ignored = server.remove::<Action, _>(path).await;
        assert!(server.remove::<Object, _>(path).await.unwrap(), "{path}");
    }

    /// Serves a showing object at each path, with the children each lists by path.
    pub(crate) async fn tree(&self, nodes: &[(&str, &[&str])]) {
        for (path, children) in nodes {
            let name = path.rsplit('/').next().unwrap();
            self.add(path, Node::showing(name, self.references(children))).await;
        }
    }
}

/// Serves the registry on `bus`, whose root lists `apps`.
pub(crate) async fn registry(bus: &PrivateBus, apps: Vec<Reference>) -> zbus::Connection {
    registry_root(bus, Node::showing("main", apps)).await
}

/// Serves the registry on `bus`, whose root is `root`.
pub(crate) async fn registry_root(bus: &PrivateBus, root: Node) -> zbus::Connection {
    serve(bus, REGISTRY, ROOT, Object(root, Parents::default())).await
}
