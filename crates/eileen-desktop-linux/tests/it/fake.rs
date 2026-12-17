//! Fake AT-SPI2 services: on a session bus, the launcher's `org.a11y.Bus` and `org.a11y.Status`
//! ([`Session`]); on an accessibility bus, a registry ([`registry`]) and apps ([`App`]), each of
//! whose objects is a [`Node`] that serves `org.a11y.atspi.Accessible`, `org.a11y.atspi.Text`
//! when it has text (and `org.a11y.atspi.EditableText` when it is editable),
//! `org.a11y.atspi.Component` when it has a box, `org.a11y.atspi.Action` when it has actions and
//! `org.a11y.atspi.Value` when it has a number. The numbers here are
//! AT-SPI2's own, written out, so the tests do not read the crate's tables to check them.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eileen_dbus_linux::testing::{PrivateBus, serve};
use eileen_desktop_linux::ObjectRef;
use zbus::OwnedObjectPath;
use zbus::fdo;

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
/// `ATSPI_STATE_DEFUNCT`.
pub(crate) const DEFUNCT: u32 = 6;
/// `ATSPI_STATE_EDITABLE`.
pub(crate) const EDITABLE: u32 = 7;
/// `ATSPI_STATE_FOCUSED`.
pub(crate) const FOCUSED: u32 = 12;
/// `ATSPI_STATE_ICONIFIED`.
pub(crate) const ICONIFIED: u32 = 15;
/// `ATSPI_STATE_SHOWING`.
pub(crate) const SHOWING: u32 = 25;
/// `ATSPI_STATE_MANAGES_DESCENDANTS`.
pub(crate) const MANAGES_DESCENDANTS: u32 = 31;
/// `ATSPI_STATE_READ_ONLY`, in the second word.
pub(crate) const READ_ONLY: u32 = 43;

/// The bus's error for a call its callee let pass its timeout.
pub(crate) const NO_REPLY: &str = "org.freedesktop.DBus.Error.NoReply";
/// The error for a call its callee refuses to answer.
pub(crate) const ACCESS_DENIED: &str = "org.freedesktop.DBus.Error.AccessDenied";
/// The error for a method the object does not have.
const UNKNOWN_METHOD: &str = "org.freedesktop.DBus.Error.UnknownMethod";
/// The error for an object the app does not serve, or no longer does.
pub(crate) const UNKNOWN_OBJECT: &str = "org.freedesktop.DBus.Error.UnknownObject";
/// The error for arguments the object cannot use.
const INVALID_ARGS: &str = "org.freedesktop.DBus.Error.InvalidArgs";
/// `ATSPI_COORD_TYPE_WINDOW`, the one kind of coordinate a fake box is given in.
const WINDOW_COORDS: u32 = 1;

/// A reference as AT-SPI2 sends one: a bus name and a path.
pub(crate) type Reference = (String, OwnedObjectPath);

/// A failed method call, answered by the error's name alone: one of D-Bus's own, or any name the
/// app chose, which the bus carries as it is.
#[derive(Debug)]
struct Failure(&'static str);

impl zbus::DBusError for Failure {
    fn create_reply(&self, msg: &zbus::message::Header<'_>) -> zbus::Result<zbus::Message> {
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
    /// How many calls its `Text` received, of any of its methods: `GetText`, `GetNSelections`
    /// and `GetSelection`.
    pub(crate) text_uses: Arc<AtomicU32>,
    /// The index of each action `DoAction` was asked to run.
    pub(crate) actions_done: Arc<Mutex<Vec<i32>>>,
    /// How many `SetTextContents` calls its `EditableText` received.
    pub(crate) text_writes: Arc<AtomicU32>,
    /// How many writes of `CurrentValue` its `Value` received.
    pub(crate) value_writes: Arc<AtomicU32>,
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
    /// `GetChildren` and `GetChildAtIndex` each wait this long on tokio's clock first: in a test
    /// that paused it with [`pause_clock`], to spend a walk's budget; in real time, an hour, so
    /// the call timeout ends the call.
    pub(crate) slow_listing: Option<Duration>,
    /// `GetRole` never answers.
    pub(crate) silent: bool,
    /// The text `Text.GetText` answers, whatever range is asked for; `None` serves no `Text`.
    pub(crate) text: Option<String>,
    /// The selected ranges `Text.GetNSelections` and `GetSelection` answer.
    pub(crate) selections: Vec<(i32, i32)>,
    /// The box `Component.GetExtents` answers in window coordinates, `(x, y, width, height)`;
    /// `None` serves no `Component`.
    pub(crate) extents: Option<(i32, i32, i32, i32)>,
    /// `AccessibleId`; `None` answers `UnknownProperty`, as an app that predates it does through
    /// libdbus, as atk-bridge does.
    pub(crate) accessible_id: Option<String>,
    /// `AccessibleId` answers `InvalidArgs`, as a `GDBus` server does for a property it lacks.
    pub(crate) id_invalid_args: bool,
    /// The names of its actions. It serves `Action` when it has one, or when `interfaces` names
    /// `Action` already.
    pub(crate) actions: Vec<String>,
    /// `DoAction` answers false, as an app that did not run the action does.
    pub(crate) refuses_actions: bool,
    /// The states `GetState` answers once an action has run.
    pub(crate) states_after_action: Option<Vec<u32>>,
    /// It serves `EditableText` beside its `Text`, whose text `SetTextContents` replaces.
    pub(crate) editable: bool,
    /// `SetTextContents` answers false and keeps the text.
    pub(crate) refuses_text: bool,
    /// Its `Value`: the number, and the range it keeps a written one in; `None` serves none.
    pub(crate) number: Option<(f64, f64, f64)>,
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
struct Object(Node);

#[zbus::interface(name = "org.a11y.atspi.Accessible")]
impl Object {
    #[zbus(property)]
    fn name(&self) -> fdo::Result<String> {
        self.0.property().map(|()| self.0.name.clone())
    }

    #[zbus(property)]
    fn child_count(&self) -> fdo::Result<i32> {
        self.0.property().map(|()| self.0.child_count)
    }

    #[zbus(property)]
    fn accessible_id(&self) -> fdo::Result<String> {
        self.0.property()?;
        if self.0.id_invalid_args {
            return Err(fdo::Error::InvalidArgs("No such property AccessibleId".to_owned()));
        }
        let unknown = || fdo::Error::UnknownProperty("AccessibleId".to_owned());
        self.0.accessible_id.clone().ok_or_else(unknown)
    }

    async fn get_role(&self) -> Result<u32, Failure> {
        if self.0.silent {
            std::future::pending::<()>().await;
        }
        self.0.read().map(|()| self.0.role)
    }

    fn get_state(&self) -> Result<Vec<u32>, Failure> {
        self.0.read()?;
        let acted = !self.0.calls.actions_done.lock().unwrap().is_empty();
        match &self.0.states_after_action {
            Some(states) if acted => Ok(states.clone()),
            _ => Ok(self.0.states.clone()),
        }
    }

    fn get_interfaces(&self) -> Result<Vec<String>, Failure> {
        self.0.read().map(|()| self.0.interfaces.clone())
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

/// A fake object's `org.a11y.atspi.Text`, which counts every call it receives. It answers its
/// whole text whatever range is asked for, so the bound a test sees is the client's own.
struct Text {
    content: Arc<Mutex<String>>,
    selections: Vec<(i32, i32)>,
    reads: Arc<Mutex<Vec<(i32, i32)>>>,
    calls: Arc<AtomicU32>,
}

#[zbus::interface(name = "org.a11y.atspi.Text")]
impl Text {
    fn get_text(&self, start_offset: i32, end_offset: i32) -> String {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.reads.lock().unwrap().push((start_offset, end_offset));
        self.content.lock().unwrap().clone()
    }

    fn get_n_selections(&self) -> i32 {
        self.calls.fetch_add(1, Ordering::SeqCst);
        i32::try_from(self.selections.len()).unwrap()
    }

    fn get_selection(&self, selection_num: i32) -> Result<(i32, i32), Failure> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let range = usize::try_from(selection_num).ok().and_then(|n| self.selections.get(n));
        range.copied().ok_or(Failure(INVALID_ARGS))
    }
}

/// A fake object's `org.a11y.atspi.Component`, which gives its box in window coordinates alone,
/// as an app on Wayland gives the only box that means anything there. The box is one `(iiii)`
/// argument, as at-spi2-core's `GetExtents` answers it.
struct Component((i32, i32, i32, i32));

#[zbus::interface(name = "org.a11y.atspi.Component")]
impl Component {
    fn get_extents(&self, coord_type: u32) -> Result<((i32, i32, i32, i32),), Failure> {
        if coord_type == WINDOW_COORDS { Ok((self.0,)) } else { Err(Failure(INVALID_ARGS)) }
    }
}

/// A fake object's `org.a11y.atspi.EditableText`, which replaces the text its `Text` serves.
struct EditableText {
    content: Arc<Mutex<String>>,
    refuses: bool,
    writes: Arc<AtomicU32>,
}

#[zbus::interface(name = "org.a11y.atspi.EditableText")]
impl EditableText {
    fn set_text_contents(&self, new_contents: String) -> bool {
        self.writes.fetch_add(1, Ordering::SeqCst);
        if !self.refuses {
            *self.content.lock().unwrap() = new_contents;
        }
        !self.refuses
    }
}

/// A fake object's `org.a11y.atspi.Action`, which records each action it is asked to run.
struct Action {
    names: Vec<String>,
    refuses: bool,
    done: Arc<Mutex<Vec<i32>>>,
}

#[zbus::interface(name = "org.a11y.atspi.Action")]
impl Action {
    #[zbus(property)]
    fn n_actions(&self) -> i32 {
        i32::try_from(self.names.len()).unwrap()
    }

    fn get_name(&self, index: i32) -> Result<String, Failure> {
        let name = usize::try_from(index).ok().and_then(|index| self.names.get(index));
        name.cloned().ok_or(Failure(INVALID_ARGS))
    }

    fn do_action(&self, index: i32) -> bool {
        self.done.lock().unwrap().push(index);
        !self.refuses
    }
}

/// A fake object's `org.a11y.atspi.Value`: a number it keeps within its range, as a slider does.
struct Value {
    number: Arc<Mutex<f64>>,
    range: (f64, f64),
    writes: Arc<AtomicU32>,
}

#[zbus::interface(name = "org.a11y.atspi.Value")]
impl Value {
    #[zbus(property)]
    fn current_value(&self) -> f64 {
        *self.number.lock().unwrap()
    }

    #[zbus(property)]
    fn set_current_value(&mut self, number: f64) {
        self.writes.fetch_add(1, Ordering::SeqCst);
        *self.number.lock().unwrap() = number.clamp(self.range.0, self.range.1);
    }
}

/// A fake app on an accessibility bus: a connection that serves the objects a test adds.
pub(crate) struct App {
    conn: zbus::Connection,
}

impl App {
    /// An app with no objects yet.
    pub(crate) async fn start(bus: &PrivateBus) -> Self {
        Self { conn: bus.connect().await }
    }

    /// An app with no objects yet on the bus at `address`, as a child process reaches the
    /// test's bus.
    pub(crate) async fn at(address: &str) -> Self {
        // zbus 6's builder reports an address it cannot use from `build`.
        let builder = zbus::connection::Builder::address(address);
        Self { conn: builder.build().await.unwrap() }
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

    /// Serves `node` at `path`, with its `Text` when it has text (and its `EditableText` when it
    /// is editable), its `Component` when it has a box, its `Action` when it has actions and its
    /// `Value` when it has a number, each then named among its interfaces; the calls it will
    /// receive.
    pub(crate) async fn add(&self, path: &str, mut node: Node) -> Calls {
        let calls = node.calls.clone();
        let server = self.conn.object_server();
        if let Some(text) = node.text.clone() {
            let (reads, text_uses) = (Arc::clone(&calls.text_reads), Arc::clone(&calls.text_uses));
            let selections = node.selections.clone();
            let content = Arc::new(Mutex::new(text));
            let text = Text { content: Arc::clone(&content), selections, reads, calls: text_uses };
            assert!(server.at(path, text).await.unwrap().is_none(), "Text is served at {path}");
            node.interfaces.push("org.a11y.atspi.Text".to_owned());
            if node.editable {
                let writes = Arc::clone(&calls.text_writes);
                let editable = EditableText { content, refuses: node.refuses_text, writes };
                assert!(
                    server.at(path, editable).await.unwrap().is_none(),
                    "EditableText at {path}"
                );
                node.interfaces.push("org.a11y.atspi.EditableText".to_owned());
            }
        }
        let named = node.interfaces.iter().any(|name| name == "org.a11y.atspi.Action");
        if named || !node.actions.is_empty() {
            let done = Arc::clone(&calls.actions_done);
            let action =
                Action { names: node.actions.clone(), refuses: node.refuses_actions, done };
            assert!(server.at(path, action).await.unwrap().is_none(), "Action is served at {path}");
            if !named {
                node.interfaces.push("org.a11y.atspi.Action".to_owned());
            }
        }
        if let Some((number, low, high)) = node.number {
            let writes = Arc::clone(&calls.value_writes);
            let value = Value { number: Arc::new(Mutex::new(number)), range: (low, high), writes };
            assert!(server.at(path, value).await.unwrap().is_none(), "Value is served at {path}");
            node.interfaces.push("org.a11y.atspi.Value".to_owned());
        }
        if let Some(extents) = node.extents {
            assert!(
                server.at(path, Component(extents)).await.unwrap().is_none(),
                "Component at {path}"
            );
            node.interfaces.push("org.a11y.atspi.Component".to_owned());
        }
        assert!(server.at(path, Object(node)).await.unwrap().is_none(), "{path} is served");
        calls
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
    serve(bus, REGISTRY, ROOT, Object(root)).await
}
