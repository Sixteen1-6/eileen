//! The tray through `LinuxShell::set_tray` on a bridge to a private bus: the item and its menu as
//! a host reads them, with a connection of the test's playing the host, and their registration
//! with fake watchers that report each one, and take the item, refuse it or answer that it got
//! no reply, and with a watcher whose registrations the test answers itself, late or never. The
//! rig's items are `pub(super)` for the shell's tests. The test's thread calls the shell as the
//! core does, blocking; the fakes and the host run on a runtime of their own. The bridge's
//! caller waits on a condition variable, not a tokio timer, and the holder's timers run on the
//! bridge's runtime, so a wait that passes passes in real time: the tests that retry shorten
//! [`TraySettings::retry_after`]'s waits to milliseconds.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use eileen_dbus_linux::testing::{
    PrivateBus, next_message, nothing_ready, ready_now, round_trip, serve,
};
use eileen_dbus_linux::{
    Bridge, DEFAULT_DEADLINE, Names, Signals, name_owner, owner_changes, subscribe,
};
use eileen_platform::{Deadline, PlatformError, ShellHost};
use eileen_platform::{TrayItem, TrayState};
use eileen_shell_linux::{LinuxShell, LinuxShellEvent, LinuxShellSettings, TraySettings};
use tokio::runtime::Runtime;
use tokio::sync::mpsc;
use zbus::fdo;
use zbus::message::{Header, Type as MessageType};
use zbus::{MatchRule, Message, MessageStream};
use zbus::{OwnedObjectPath, OwnedVariant};

use crate::shell_host::{DESKTOP_ENTRY, settings};

/// The watcher's name, which is also its interface's, and its object.
const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";
/// The item's object and interface, and the menu's.
pub(super) const ITEM_PATH: &str = "/StatusNotifierItem";
pub(super) const ITEM: &str = "org.kde.StatusNotifierItem";
const MENU_PATH: &str = "/MenuBar";
const MENU: &str = "com.canonical.dbusmenu";
/// The name of the error an unknown menu id is answered with.
pub(super) const INVALID_ARGS: &str = "org.freedesktop.DBus.Error.InvalidArgs";

/// The interface every object's properties are read through.
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
/// The method a watcher registers an item with.
const REGISTER: &str = "RegisterStatusNotifierItem";
/// A deadline far past the holder connection's method timeout (5 s): a call that waited for a
/// registration under way for half of it would outlast the registration.
const LONG_DEADLINE: Deadline = Deadline::after(Duration::from_secs(60));
/// A wait between retries short enough for a test, and one longer than any test runs.
const SOON: Duration = Duration::from_millis(20);
const AN_HOUR: Duration = Duration::from_secs(3600);
/// A wait between retries well short of the half second after which the holder counts a
/// registration as stalled, and longer than a test takes to act on a refusal.
const BEFORE_A_STALL: Duration = Duration::from_millis(200);

/// An icon as pixels, `a(iiay)`.
type Pixmaps = Vec<(i32, i32, Vec<u8>)>;
/// A node as `GetLayout` sends it, `(ia{sv}av)`.
type Layout = (i32, HashMap<String, OwnedVariant>, Vec<OwnedVariant>);

/// One registration, as the fake watcher saw it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Registration {
    /// The service the item gave.
    pub(super) service: String,
    /// The unique name it came from.
    pub(super) sender: String,
    /// The item's icon, read while the item waited for the answer, as a host's first read
    /// would be; `None` when it could not be read.
    pub(super) icon: Option<String>,
}

/// How a fake watcher answers `RegisterStatusNotifierItem`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Takes {
    /// It takes the item.
    Always,
    /// It answers `org.freedesktop.DBus.Error.Failed` this many times, then takes the item.
    After(u32),
    /// It answers `Failed` this many times, then once `org.freedesktop.DBus.Error.NoReply`, as
    /// the bus answers a call that got no reply in time, then takes the item.
    NoReplyAfter(u32),
}

/// A watcher that reports each `RegisterStatusNotifierItem`, then answers as `takes` says.
#[derive(Debug, Clone)]
struct FakeWatcher {
    reports: mpsc::Sender<Registration>,
    takes: Takes,
    /// How many registrations it has been asked for.
    asked: Arc<AtomicU32>,
}

#[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
impl FakeWatcher {
    async fn register_status_notifier_item(
        &self,
        service: &str,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] conn: &zbus::Connection,
    ) -> fdo::Result<()> {
        let sender = header.sender().unwrap().to_string();
        let icon = icon_of(conn, service).await;
        let registration = Registration { service: service.to_owned(), sender, icon };
        let _ignored = self.reports.send(registration).await;
        let asked = self.asked.fetch_add(1, Ordering::SeqCst);
        match self.takes {
            Takes::After(refusals) | Takes::NoReplyAfter(refusals) if asked < refusals => {
                Err(fdo::Error::Failed("not now".to_owned()))
            }
            Takes::NoReplyAfter(refusals) if asked == refusals => {
                Err(fdo::Error::NoReply("no reply in time".to_owned()))
            }
            Takes::Always | Takes::After(_) | Takes::NoReplyAfter(_) => Ok(()),
        }
    }
}

/// A watcher whose registrations the test answers itself, when it chooses or never: a
/// connection that owns the watcher's name and serves nothing, so that no answer goes out but
/// the test's. Dropped, it leaves the bus, inside the rig's runtime's context.
pub(super) struct HeldWatcher {
    conn: zbus::Connection,
    messages: MessageStream,
}

impl HeldWatcher {
    /// The next registration it is asked for, passing over the other messages it gets.
    fn call(&mut self, rig: &Rig) -> Message {
        rig.runtime.block_on(async {
            loop {
                let message = next_message(&mut self.messages).await;
                if is_registration(&message) {
                    return message;
                }
            }
        })
    }

    /// Answers `call` with success, then clicks the menu item `id` of the item `item` over the
    /// same connection. The bus carries one connection's messages in order, so the holder has
    /// the answer by the time the click's choice reaches the shell's events.
    fn answer_then_click(&self, rig: &Rig, call: &Message, item: &str, id: i32) {
        rig.runtime.block_on(async {
            self.conn.reply(&call.header(), &()).await.unwrap();
            let click = (id, "clicked", OwnedVariant::from(0_i32), 0_u32);
            let event = self.conn.call_method(Some(item), MENU_PATH, Some(MENU), "Event", &click);
            event.await.unwrap();
        });
    }

    /// How many registrations it has been asked for since the last it took, after a round trip
    /// to the item `item`: every call the item's connection made before it has arrived.
    fn more_calls(&mut self, rig: &Rig, item: &str) -> usize {
        rig.runtime.block_on(round_trip(&self.conn, Some(item)));
        std::iter::from_fn(|| ready_now(&mut self.messages))
            .filter(|message| message.as_ref().is_ok_and(is_registration))
            .count()
    }
}

/// Whether `message` is a call of `RegisterStatusNotifierItem`.
fn is_registration(message: &Message) -> bool {
    let header = message.header();
    message.message_type() == MessageType::MethodCall
        && header.member().is_some_and(|member| member.as_str() == REGISTER)
}

/// The icon the item `service` shows now; `None` when it cannot be read.
async fn icon_of(conn: &zbus::Connection, service: &str) -> Option<String> {
    let asked = (ITEM, "IconName");
    let get = conn.call_method(Some(service), ITEM_PATH, Some(PROPERTIES), "Get", &asked);
    let icon: OwnedVariant = get.await.ok()?.body().deserialize().ok()?;
    String::try_from(icon).ok()
}

/// A node of the menu's layout as the host reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Node {
    pub(super) id: i32,
    /// Its `label`, if it has one.
    pub(super) label: Option<String>,
    /// Its `toggle-state`, which only a `checkmark` toggle has.
    pub(super) check: Option<i32>,
    pub(super) children: Vec<Self>,
}

impl Node {
    /// The node `value` holds, `(ia{sv}av)`.
    fn of(value: OwnedVariant) -> Self {
        let (id, properties, children) = Layout::try_from(value).unwrap();
        let text = |name: &str| properties.get(name).map(|v| String::try_from(v.clone()).unwrap());
        let check = properties.get("toggle-state").map(|v| i32::try_from(v.clone()).unwrap());
        let toggle = text("toggle-type");
        assert_eq!(
            toggle.is_some(),
            check.is_some(),
            "a state comes with its toggle: {properties:?}"
        );
        assert!(toggle.is_none_or(|toggle| toggle == "checkmark"), "a checkmark toggle");
        let children = children.into_iter().map(Self::of).collect();
        Self { id, label: text("label"), check, children }
    }

    /// The labels of the node's children.
    pub(super) fn labels(&self) -> Vec<&str> {
        self.children.iter().map(|child| child.label.as_deref().unwrap_or_default()).collect()
    }
}

/// A tray test's world: a private bus, a runtime for the fakes and the host, the host's
/// connection, and the watchers being served.
pub(super) struct Rig {
    pub(super) runtime: Runtime,
    host: Option<zbus::Connection>,
    watchers: Vec<zbus::Connection>,
    pub(super) bus: PrivateBus,
}

impl Drop for Rig {
    fn drop(&mut self) {
        // The connections end inside their runtime's context, a panicking test's included.
        let _context = self.runtime.enter();
        self.watchers.clear();
        self.host = None;
    }
}

impl Rig {
    /// A private bus with nothing on it yet but the host's connection, whose calls have no limit:
    /// the items it reads are in the test's own process.
    pub(super) fn new() -> Self {
        Self::with_host(None)
    }

    /// The same, for an item in another process: each of the host's calls fails after `limit`.
    pub(super) fn calling_within(limit: Duration) -> Self {
        Self::with_host(Some(limit))
    }

    /// A rig whose host's calls fail after `limit`, or have none.
    fn with_host(limit: Option<Duration>) -> Self {
        let mut runtime = tokio::runtime::Builder::new_multi_thread();
        let runtime = runtime.worker_threads(2).enable_all().build().unwrap();
        let bus = PrivateBus::start();
        let host = runtime.block_on(async {
            match limit {
                Some(limit) => bus.connect_within(limit).await,
                None => bus.connect().await,
            }
        });
        Self { runtime, host: Some(host), watchers: Vec::new(), bus }
    }

    /// The host's connection.
    pub(super) fn host(&self) -> &zbus::Connection {
        self.host.as_ref().unwrap()
    }

    /// Starts a watcher that takes the item, and answers what it reports.
    pub(super) fn watcher(&mut self) -> mpsc::Receiver<Registration> {
        self.watcher_that(Takes::Always)
    }

    /// Starts a watcher that answers as `takes` says, and answers what it reports.
    pub(super) fn watcher_that(&mut self, takes: Takes) -> mpsc::Receiver<Registration> {
        let (reports, reported) = mpsc::channel(8);
        let asked = Arc::new(AtomicU32::new(0));
        let watcher = FakeWatcher { reports, takes, asked };
        self.watchers.push(self.runtime.block_on(serve(&self.bus, WATCHER, WATCHER_PATH, watcher)));
        reported
    }

    /// Starts a watcher whose registrations the test answers itself.
    fn held_watcher(&self) -> HeldWatcher {
        self.runtime.block_on(async {
            let conn = self.bus.connect().await;
            // Before the name, so that the stream has every call made to it.
            let messages = MessageStream::from(&conn);
            conn.request_name(WATCHER).await.unwrap();
            HeldWatcher { conn, messages }
        })
    }

    /// Takes every watcher the rig serves off the bus.
    pub(super) fn stop_watchers(&mut self) {
        let _context = self.runtime.enter();
        self.watchers.clear();
    }

    /// A shell on a bridge to the bus with `settings`, whose events reach the answered channel.
    pub(super) fn shell_with(
        &self,
        settings: LinuxShellSettings,
    ) -> (LinuxShell, mpsc::Receiver<LinuxShellEvent>) {
        shell_on(Bridge::on_private_bus(&self.bus).unwrap(), settings)
    }

    /// A shell on a bridge to the bus with the tests' settings and the default icons.
    pub(super) fn shell(&self) -> (LinuxShell, mpsc::Receiver<LinuxShellEvent>) {
        self.shell_with(settings(DEFAULT_DEADLINE, None))
    }

    /// The next registration `registrations` reports.
    pub(super) fn registered(
        &self,
        registrations: &mut mpsc::Receiver<Registration>,
    ) -> Registration {
        self.runtime.block_on(registrations.recv()).unwrap()
    }

    /// The next event `events` brings.
    pub(super) fn event(&self, events: &mut mpsc::Receiver<LinuxShellEvent>) -> LinuxShellEvent {
        self.runtime.block_on(events.recv()).unwrap()
    }

    /// The property `name` of `interface` at `path` of the service `item`.
    pub(super) fn property(
        &self,
        item: &str,
        path: &str,
        interface: &str,
        name: &str,
    ) -> OwnedVariant {
        let properties = Some(PROPERTIES);
        let asked = (interface, name);
        let get = self.host().call_method(Some(item), path, properties, "Get", &asked);
        let reply = self.runtime.block_on(get);
        let reply = reply.unwrap_or_else(|error| panic!("no {name} from {item}: {error}"));
        reply.body().deserialize().unwrap()
    }

    /// A method's reply from the menu of `item`.
    pub(super) fn menu_call<B>(&self, item: &str, method: &str, body: &B) -> zbus::Result<Message>
    where
        B: zbus::export::serde::Serialize + zbus::DynamicType,
    {
        self.runtime.block_on(self.host().call_method(
            Some(item),
            MENU_PATH,
            Some(MENU),
            method,
            body,
        ))
    }

    /// The menu's revision and the node `parent` of its layout, `depth` levels of children down.
    pub(super) fn layout(&self, item: &str, parent: i32, depth: i32) -> (u32, Node) {
        let reply = self.menu_call(item, "GetLayout", &(parent, depth, Vec::<String>::new()));
        let reply = reply.unwrap_or_else(|error| panic!("no menu layout from {item}: {error}"));
        let (revision, node): (u32, Layout) = reply.body().deserialize().unwrap();
        let value = zbus::Variant::from(node);
        (revision, Node::of(value.try_into_owned().unwrap()))
    }

    /// Sends the menu of `item` the event `event` on the node `id`.
    pub(super) fn menu_event(&self, item: &str, id: i32, event: &str) -> zbus::Result<()> {
        let data = OwnedVariant::from(0_i32);
        self.menu_call(item, "Event", &(id, event, data, 0_u32)).map(drop)
    }

    /// The signals `member` from `interface` at `path` of the service `item`, from now on.
    pub(super) fn signals(&self, item: &str, path: &str, interface: &str, member: &str) -> Signals {
        let rule = MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .sender(item)
            .path(path)
            .interface(interface)
            .member(member)
            .build();
        self.runtime.block_on(subscribe(self.host(), rule, "test signals")).unwrap()
    }

    /// Whether `signals` has nothing more from `item` after a round trip to it.
    pub(super) fn nothing_more(&self, signals: &mut Signals, item: &str) -> bool {
        self.runtime.block_on(round_trip(self.host(), Some(item)));
        nothing_ready(signals)
    }
}

/// A shell on `bridge` with `settings`, whose events reach the answered channel.
fn shell_on(
    bridge: Bridge,
    settings: LinuxShellSettings,
) -> (LinuxShell, mpsc::Receiver<LinuxShellEvent>) {
    let (events, received) = mpsc::channel(64);
    let sink = move |event| {
        let _ignored = events.try_send(event);
    };
    (LinuxShell::new(bridge, settings).with_events(Arc::new(sink)), received)
}

/// The name of the error `result` holds; `None` for an answer.
pub(super) fn error_name<T>(result: zbus::Result<T>) -> Option<String> {
    match result {
        Ok(_answer) => None,
        Err(zbus::Error::MethodError(name, _, _)) => Some(name.to_string()),
        // An error reply whose name zbus's `fdo` module defines, `InvalidArgs` among them.
        Err(zbus::Error::FDO(error)) => Some(zbus::DBusError::name(error.as_ref()).to_string()),
        Err(error) => panic!("an error reply: {error}"),
    }
}

/// An item with this id and label, and `checked`.
pub(super) fn tray_item(id: &str, label: &str, checked: Option<bool>) -> TrayItem {
    TrayItem { id: id.to_owned(), label: label.to_owned(), checked }
}

/// The tests' tray: unmuted, a tooltip, and a mute toggle and a quit item.
pub(super) fn state() -> TrayState {
    TrayState {
        muted: false,
        tooltip: "Listening".to_owned(),
        menu: vec![tray_item("mute", "Mute", Some(false)), tray_item("quit", "Quit", None)],
    }
}

/// The tests' settings with `deadline`, the holder waiting `waits` between registrations.
fn retrying(deadline: Deadline, waits: &[Duration]) -> LinuxShellSettings {
    let tray = TraySettings { retry_after: waits.to_vec(), ..TraySettings::default() };
    LinuxShellSettings { tray, ..settings(deadline, None) }
}

/// The default icon while the microphone is on, and while it is muted.
fn icons() -> (String, String) {
    let TraySettings { icon, muted_icon, .. } = TraySettings::default();
    (icon, muted_icon)
}

#[test]
fn the_item_shows_the_state_and_registers_with_the_watcher() {
    let mut rig = Rig::new();
    let mut registrations = rig.watcher();
    let (shell, _events) = rig.shell();
    shell.set_tray(state()).unwrap();
    let Registration { service: item, sender, .. } = rig.registered(&mut registrations);
    let prefix = format!("org.kde.StatusNotifierItem-{}-", std::process::id());
    let n = item.strip_prefix(&prefix).unwrap_or_else(|| panic!("the item's name: {item}"));
    assert!(n.parse::<u32>().is_ok(), "a number after the process's ID: {item}");
    let owner = rig.runtime.block_on(name_owner(rig.host(), &item)).unwrap().unwrap();
    assert_eq!(owner.as_str(), sender, "the name is the registering connection's");
    let text = |name: &str| String::try_from(rig.property(&item, ITEM_PATH, ITEM, name)).unwrap();
    assert_eq!(text("Category"), "ApplicationStatus", "an application's status");
    assert_eq!(text("Id"), DESKTOP_ENTRY, "the settings' desktop entry");
    assert_eq!(text("Title"), "Eileen", "Eileen");
    assert_eq!(text("Status"), "Active", "shown");
    let (icon, _muted) = icons();
    assert_eq!(text("IconName"), icon, "the microphone on");
    for empty in ["IconThemePath", "OverlayIconName", "AttentionIconName", "AttentionMovieName"] {
        assert_eq!(text(empty), "", "{empty}");
    }
    let pixmaps = Pixmaps::try_from(rig.property(&item, ITEM_PATH, ITEM, "IconPixmap")).unwrap();
    assert!(pixmaps.is_empty(), "no pixmap");
    let tooltip = rig.property(&item, ITEM_PATH, ITEM, "ToolTip");
    let tooltip = <(String, Pixmaps, String, String)>::try_from(tooltip).unwrap();
    assert_eq!(tooltip, (icon, Vec::new(), "Eileen".to_owned(), "Listening".to_owned()), "tooltip");
    let menu = OwnedObjectPath::try_from(rig.property(&item, ITEM_PATH, ITEM, "Menu")).unwrap();
    assert_eq!(menu.as_str(), MENU_PATH, "the menu's object");
    let is_menu = bool::try_from(rig.property(&item, ITEM_PATH, ITEM, "ItemIsMenu")).unwrap();
    assert!(is_menu, "a click opens the menu");
    let version = u32::try_from(rig.property(&item, MENU_PATH, MENU, "Version")).unwrap();
    assert_eq!(version, 3, "dbusmenu's version");
    let (_revision, root) = rig.layout(&item, 0, -1);
    assert_eq!(root.labels(), ["Mute", "Quit"], "the menu, top to bottom");
    assert_eq!(root.children[0].check, Some(0), "the toggle, off");
    assert_eq!(root.children[1].check, None, "a plain item");
    for (method, args) in
        [("Activate", (0, 0)), ("SecondaryActivate", (0, 0)), ("ContextMenu", (0, 0))]
    {
        let call =
            rig.host().call_method(Some(item.as_str()), ITEM_PATH, Some(ITEM), method, &args);
        rig.runtime.block_on(call).unwrap_or_else(|error| panic!("{method}: {error}"));
    }
}

#[test]
fn a_clicked_item_reaches_the_sink_by_its_id_and_a_stale_one_is_an_id_error() {
    let mut rig = Rig::new();
    let mut registrations = rig.watcher();
    let (shell, mut events) = rig.shell();
    shell.set_tray(state()).unwrap();
    let Registration { service: item, .. } = rig.registered(&mut registrations);
    let (_revision, root) = rig.layout(&item, 0, -1);
    let [mute, quit] = [root.children[0].id, root.children[1].id];
    rig.menu_event(&item, quit, "clicked").unwrap();
    let choice = |id: &str| LinuxShellEvent::TrayChoice(id.to_owned());
    assert_eq!(rig.event(&mut events), choice("quit"), "chosen, by its TrayItem id");
    let menu = vec![tray_item("mute", "Mute", Some(true)), tray_item("about", "About", None)];
    shell.set_tray(TrayState { menu, ..state() }).unwrap();
    let stale = rig.menu_event(&item, quit, "clicked");
    assert_eq!(error_name(stale).as_deref(), Some(INVALID_ARGS), "an item shown no more");
    let click = |id: i32| (id, "clicked", OwnedVariant::from(0_i32), 0_u32);
    let group = rig.menu_call(&item, "EventGroup", &(vec![click(mute), click(quit)],));
    let errors: Vec<i32> = group.unwrap().body().deserialize().unwrap();
    assert_eq!(errors, [quit], "the stale id, as an id error");
    assert_eq!(rig.event(&mut events), choice("mute"), "the known one, chosen");
    let none_known = rig.menu_call(&item, "EventGroup", &(vec![click(quit)],)).map(drop);
    assert_eq!(error_name(none_known).as_deref(), Some(INVALID_ARGS), "no known id in the group");
    rig.menu_event(&item, 0, "opened").unwrap();
    rig.menu_event(&item, mute, "hovered").unwrap();
    let (_revision, root) = rig.layout(&item, 0, -1);
    rig.menu_event(&item, root.children[1].id, "clicked").unwrap();
    assert_eq!(rig.event(&mut events), choice("about"), "only a click is a choice");
}

#[test]
fn the_menu_answers_for_its_items_and_never_asks_to_update() {
    let mut rig = Rig::new();
    let mut registrations = rig.watcher();
    let (shell, _events) = rig.shell();
    shell.set_tray(state()).unwrap();
    let Registration { service: item, .. } = rig.registered(&mut registrations);
    let (_revision, root) = rig.layout(&item, 0, -1);
    let [mute, quit] = [root.children[0].id, root.children[1].id];
    let label = vec!["label".to_owned()];
    let labels = |ids: Vec<i32>| -> Vec<(i32, Option<String>)> {
        let reply = rig.menu_call(&item, "GetGroupProperties", &(ids, &label)).unwrap();
        let groups: Vec<(i32, HashMap<String, OwnedVariant>)> = reply.body().deserialize().unwrap();
        let text = |value: &OwnedVariant| String::try_from(value.clone()).unwrap();
        groups.into_iter().map(|(id, found)| (id, found.get("label").map(text))).collect()
    };
    assert_eq!(labels(vec![quit, 99]), [(quit, Some("Quit".to_owned()))], "known ids alone");
    let all = [(0, None), (mute, Some("Mute".to_owned())), (quit, Some("Quit".to_owned()))];
    assert_eq!(labels(Vec::new()), all, "no ids: the root and every item");
    let property = |id: i32, name: &str| {
        let reply = rig.menu_call(&item, "GetProperty", &(id, name))?;
        String::try_from(reply.body().deserialize::<OwnedVariant>()?)
    };
    assert_eq!(property(quit, "label").unwrap(), "Quit", "one property");
    assert_eq!(error_name(property(99, "label")).as_deref(), Some(INVALID_ARGS), "unknown item");
    let missing = property(quit, "no-such-property");
    assert_eq!(error_name(missing).as_deref(), Some(INVALID_ARGS), "unknown property");
    let reply = rig.menu_call(&item, "AboutToShow", &(0_i32,)).unwrap();
    assert!(!reply.body().deserialize::<bool>().unwrap(), "no update needed");
    let reply = rig.menu_call(&item, "AboutToShowGroup", &(vec![0_i32, quit, 99],)).unwrap();
    let (updates, errors): (Vec<i32>, Vec<i32>) = reply.body().deserialize().unwrap();
    assert_eq!((updates, errors), (Vec::new(), vec![99]), "no update, and the unknown id");
    let unknown = rig.menu_call(&item, "AboutToShow", &(99_i32,));
    assert_eq!(error_name(unknown).as_deref(), Some(INVALID_ARGS), "an unknown id");
    let none = rig.menu_call(&item, "AboutToShowGroup", &(vec![98_i32, 99],));
    assert_eq!(error_name(none).as_deref(), Some(INVALID_ARGS), "no known id");
}

#[test]
fn a_menu_change_signals_a_new_revision() {
    let mut rig = Rig::new();
    // The test's streams drop inside the runtime's context, a panicking test's included.
    let runtime = rig.runtime.handle().clone();
    let _context = runtime.enter();
    let mut registrations = rig.watcher();
    let (shell, _events) = rig.shell();
    shell.set_tray(state()).unwrap();
    let Registration { service: item, .. } = rig.registered(&mut registrations);
    let (before, _root) = rig.layout(&item, 0, -1);
    let mut updates = rig.signals(&item, MENU_PATH, MENU, "LayoutUpdated");
    let menu = vec![tray_item("mute", "Unmute", Some(true)), tray_item("about", "About", None)];
    shell.set_tray(TrayState { menu, ..state() }).unwrap();
    let update = rig.runtime.block_on(updates.next()).unwrap();
    let (revision, parent): (u32, i32) = update.body().deserialize().unwrap();
    assert_eq!((revision, parent), (before + 1, 0), "a new revision, from the root");
    let (now, root) = rig.layout(&item, 0, -1);
    assert_eq!(now, revision, "the layout's revision");
    assert_eq!(root.labels(), ["Unmute", "About"], "the new labels");
    assert_eq!(root.children.iter().map(|node| node.check).collect::<Vec<_>>(), [Some(1), None]);
    let (_now, alone) = rig.layout(&item, 0, 0);
    assert!(alone.children.is_empty(), "depth 0: the root alone");
    let menu = vec![tray_item("mute", "Unmute", Some(true)), tray_item("about", "About", None)];
    shell.set_tray(TrayState { menu, tooltip: "Muted".to_owned(), ..state() }).unwrap();
    assert!(rig.nothing_more(&mut updates, &item), "the same menu, no update");
}

#[test]
fn a_new_icon_or_tooltip_is_signalled() {
    let mut rig = Rig::new();
    // The test's streams drop inside the runtime's context, a panicking test's included.
    let runtime = rig.runtime.handle().clone();
    let _context = runtime.enter();
    let mut registrations = rig.watcher();
    let (shell, _events) = rig.shell();
    shell.set_tray(state()).unwrap();
    let Registration { service: item, .. } = rig.registered(&mut registrations);
    let mut icons_now = rig.signals(&item, ITEM_PATH, ITEM, "NewIcon");
    let mut tooltips = rig.signals(&item, ITEM_PATH, ITEM, "NewToolTip");
    shell.set_tray(TrayState { muted: true, ..state() }).unwrap();
    let text = |name: &str| String::try_from(rig.property(&item, ITEM_PATH, ITEM, name)).unwrap();
    rig.runtime.block_on(icons_now.next()).unwrap();
    rig.runtime.block_on(tooltips.next()).unwrap();
    let (_icon, muted) = icons();
    assert_eq!(text("IconName"), muted, "muted");
    shell.set_tray(TrayState { muted: true, tooltip: "Muted".to_owned(), ..state() }).unwrap();
    rig.runtime.block_on(tooltips.next()).unwrap();
    assert!(rig.nothing_more(&mut icons_now, &item), "the same icon, no NewIcon");
    shell.set_tray(TrayState { muted: true, tooltip: "Muted".to_owned(), ..state() }).unwrap();
    assert!(rig.nothing_more(&mut tooltips, &item), "the same tooltip, no NewToolTip");
}

#[test]
fn a_watcher_that_restarts_registers_the_item_again() {
    let mut rig = Rig::new();
    let mut first = rig.watcher();
    let (shell, _events) = rig.shell();
    shell.set_tray(state()).unwrap();
    let Registration { service: item, sender, .. } = rig.registered(&mut first);
    rig.stop_watchers();
    let mut second = rig.watcher();
    let again = rig.registered(&mut second);
    assert_eq!((again.service, again.sender), (item, sender), "the same item, registered again");
    assert_eq!(shell.set_tray(state()), Ok(()), "a watcher has it");
}

#[test]
fn a_watcher_that_stalls_leaves_set_tray_quick_and_its_late_answer_stands() {
    let rig = Rig::new();
    // The test's streams and its watcher drop inside the runtime's context, a panicking test's
    // included.
    let runtime = rig.runtime.handle().clone();
    let _context = runtime.enter();
    let mut held = rig.held_watcher();
    // Retries at once, so that one made while the registration is under way would be seen.
    let (shell, mut events) = rig.shell_with(retrying(LONG_DEADLINE, &[Duration::ZERO]));
    let unavailable = Err(PlatformError::Unavailable { what: "tray" });
    assert_eq!(
        shell.set_tray(state()),
        unavailable,
        "no answer yet, once the registration stalled"
    );
    let call = held.call(&rig);
    let item: String = call.body().deserialize().unwrap();
    for muted in [true, false, true] {
        let tray = TrayState { muted, ..state() };
        assert_eq!(shell.set_tray(tray), unavailable, "at once, the registration still under way");
    }
    let (_icon, muted_icon) = icons();
    let icon = String::try_from(rig.property(&item, ITEM_PATH, ITEM, "IconName")).unwrap();
    assert_eq!(icon, muted_icon, "the last call's state, shown");
    // Had the four calls each waited half their deadline, or the first alone, the registration
    // would have run out of its connection's method timeout (5 s) by now, and this answer would
    // come too late to count.
    let (_revision, root) = rig.layout(&item, 0, -1);
    held.answer_then_click(&rig, &call, &item, root.children[1].id);
    let chosen = LinuxShellEvent::TrayChoice("quit".to_owned());
    assert_eq!(rig.event(&mut events), chosen, "the holder has taken the answer before it");
    assert_eq!(shell.set_tray(state()), Ok(()), "the late answer stands");
    assert_eq!(held.more_calls(&rig, &item), 0, "one registration, and no retry");
}

#[test]
fn a_new_owner_takes_the_place_of_a_stalled_registration() {
    let mut rig = Rig::new();
    // The test's streams and its watcher drop inside the runtime's context, a panicking test's
    // included.
    let runtime = rig.runtime.handle().clone();
    let _context = runtime.enter();
    let mut held = rig.held_watcher();
    let (shell, _events) = rig.shell();
    let unavailable = Err(PlatformError::Unavailable { what: "tray" });
    assert_eq!(shell.set_tray(state()), unavailable, "stalled");
    let item: String = held.call(&rig).body().deserialize().unwrap();
    // The new watcher takes the name over from the stalled one, which allows it (zbus's default
    // flags), so the name's owner changes from one to the other with the registration under way.
    let mut next = rig.watcher();
    assert_eq!(rig.registered(&mut next).service, item, "registered with the new owner at once");
    assert_eq!(shell.set_tray(state()), Ok(()), "a watcher has it");
    assert_eq!(held.more_calls(&rig, &item), 0, "nothing more for the stalled watcher");
}

#[test]
fn a_watcher_that_refuses_is_asked_again_after_each_wait_until_it_takes_the_item() {
    let mut rig = Rig::new();
    let mut refusing = rig.watcher_that(Takes::After(3));
    let (shell, _events) = rig.shell_with(retrying(DEFAULT_DEADLINE, &[SOON, SOON * 2]));
    let unavailable = Err(PlatformError::Unavailable { what: "tray" });
    let start = tokio::time::Instant::now();
    assert_eq!(shell.set_tray(state()), unavailable, "refused");
    let Registration { service: item, .. } = rig.registered(&mut refusing);
    // After the first wait, the second, and the second again past the last.
    for retry in 1..=3 {
        assert_eq!(rig.registered(&mut refusing).service, item, "the same item, retry {retry}");
    }
    // A timer never fires early, so this holds however slow the machine.
    assert!(start.elapsed() >= SOON * 5, "the waits, in turn: {:?}", start.elapsed());
    assert_eq!(shell.set_tray(state()), Ok(()), "a watcher has it, from the third retry");
    assert!(refusing.try_recv().is_err(), "no registration more");
}

#[test]
fn a_new_owner_during_the_waits_is_asked_at_once_and_starts_them_over() {
    let mut rig = Rig::new();
    let mut refusing = rig.watcher_that(Takes::After(u32::MAX));
    let (shell, _events) = rig.shell_with(retrying(DEFAULT_DEADLINE, &[SOON, AN_HOUR]));
    let unavailable = Err(PlatformError::Unavailable { what: "tray" });
    assert_eq!(shell.set_tray(state()), unavailable, "refused");
    let Registration { service: item, .. } = rig.registered(&mut refusing);
    assert_eq!(rig.registered(&mut refusing).service, item, "asked again after the first wait");
    // The retry is refused too, and the next wait is the hour. A call registers nothing: the
    // watcher reports a call before it answers it, and a call waits for a registration under way.
    assert_eq!(shell.set_tray(state()), unavailable, "refused again");
    assert!(refusing.try_recv().is_err(), "no registration from the call");
    rig.stop_watchers();
    // The name's new owner refuses once too: it is asked at once, and again after the first
    // wait, not after the hour the last owner had come to.
    let mut next = rig.watcher_that(Takes::After(1));
    assert_eq!(rig.registered(&mut next).service, item, "asked at once");
    assert_eq!(rig.registered(&mut next).service, item, "and again after the first wait");
    assert_eq!(shell.set_tray(state()), Ok(()), "a watcher has it");
}

#[test]
fn a_new_owner_takes_the_place_of_a_retry_that_is_due() {
    let mut rig = Rig::new();
    // The test's streams and its watcher drop inside the runtime's context, a panicking test's
    // included.
    let runtime = rig.runtime.handle().clone();
    let _context = runtime.enter();
    let mut refusing = rig.watcher_that(Takes::After(u32::MAX));
    let (shell, _events) = rig.shell_with(retrying(DEFAULT_DEADLINE, &[BEFORE_A_STALL]));
    let unavailable = Err(PlatformError::Unavailable { what: "tray" });
    assert_eq!(shell.set_tray(state()), unavailable, "refused, so a retry is due");
    let Registration { service: item, .. } = rig.registered(&mut refusing);
    // The held watcher takes the name over from the refusing one (zbus's default flags allow
    // it), so the owner changes from one to the other while the retry is due.
    let mut held = rig.held_watcher();
    let call = held.call(&rig);
    assert_eq!(call.body().deserialize::<String>().unwrap(), item, "the new owner, at once");
    // The call answers once the new owner's registration has stalled, half a second after it
    // started, and so past the old owner's retry, which a timer never brings early.
    assert_eq!(shell.set_tray(state()), unavailable, "stalled");
    assert_eq!(held.more_calls(&rig, &item), 0, "the retry that was due went with its owner");
}

#[test]
fn a_registration_that_gets_no_reply_is_asked_again_after_a_wait() {
    let mut rig = Rig::new();
    // `NoReply` is what the holder also gets, as `DeadlineExceeded`, when its own method timeout
    // passes.
    let mut stalling = rig.watcher_that(Takes::NoReplyAfter(0));
    let (shell, _events) = rig.shell_with(retrying(DEFAULT_DEADLINE, &[SOON]));
    let unavailable = Err(PlatformError::Unavailable { what: "tray" });
    assert_eq!(shell.set_tray(state()), unavailable, "no reply");
    let Registration { service: item, .. } = rig.registered(&mut stalling);
    assert_eq!(rig.registered(&mut stalling).service, item, "asked again");
    assert_eq!(shell.set_tray(state()), Ok(()), "a watcher has it");
}

#[test]
fn with_no_waits_a_refused_item_waits_for_a_new_owner() {
    let mut rig = Rig::new();
    let mut refusing = rig.watcher_that(Takes::After(1));
    let (shell, _events) = rig.shell_with(retrying(DEFAULT_DEADLINE, &[]));
    let unavailable = Err(PlatformError::Unavailable { what: "tray" });
    assert_eq!(shell.set_tray(state()), unavailable, "refused");
    let Registration { service: item, .. } = rig.registered(&mut refusing);
    // The call registers nothing itself: the watcher reports a call before it answers it, and a
    // call waits for a registration under way. `wait_after`'s unit test covers the timer's side.
    assert_eq!(shell.set_tray(state()), unavailable, "though the watcher would take it now");
    assert!(refusing.try_recv().is_err(), "no registration");
    rig.stop_watchers();
    let mut next = rig.watcher();
    assert_eq!(rig.registered(&mut next).service, item, "registered with the new owner");
    assert_eq!(shell.set_tray(state()), Ok(()), "a watcher has it");
}

#[test]
fn the_default_waits_double_from_30_s_to_10_minutes() {
    let waits = TraySettings::default().retry_after;
    assert_eq!(waits, [30, 60, 120, 240, 480, 600].map(Duration::from_secs), "the waits");
}

#[test]
fn a_watcher_that_leaves_without_a_new_one_makes_set_tray_unavailable() {
    let mut rig = Rig::new();
    // The test's streams drop inside the runtime's context, a panicking test's included.
    let runtime = rig.runtime.handle().clone();
    let _context = runtime.enter();
    let mut registrations = rig.watcher();
    let (shell, mut events) = rig.shell();
    shell.set_tray(state()).unwrap();
    let Registration { service: item, .. } = rig.registered(&mut registrations);
    let (_revision, root) = rig.layout(&item, 0, -1);
    let watchers = owner_changes(rig.host(), Names::Name(WATCHER));
    let mut watchers = rig.runtime.block_on(watchers).unwrap();
    rig.stop_watchers();
    let change = rig.runtime.block_on(watchers.next()).unwrap();
    assert_eq!(change.new, None, "the watcher's name has no owner");
    // A barrier: the bus sent the holder's connection the owner change before this click, which
    // the holder passes on from the same loop, and it takes every change and choice that is
    // ready before the bridge's thread runs the next call's job.
    rig.menu_event(&item, root.children[1].id, "clicked").unwrap();
    let chosen = LinuxShellEvent::TrayChoice("quit".to_owned());
    assert_eq!(rig.event(&mut events), chosen, "the holder has taken what came before");
    let unavailable = Err(PlatformError::Unavailable { what: "tray" });
    assert_eq!(shell.set_tray(state()), unavailable, "no watcher has it any more");
}

#[test]
fn the_item_leaves_the_bus_when_the_shell_drops() {
    let mut rig = Rig::new();
    // The test's streams drop inside the runtime's context, a panicking test's included.
    let runtime = rig.runtime.handle().clone();
    let _context = runtime.enter();
    let mut registrations = rig.watcher();
    // A clone of the bridge outlives the shell, as another adapter's does in the core, so the
    // holder ends on its own, not with the bridge's thread.
    let bridge = Bridge::on_private_bus(&rig.bus).unwrap();
    let (shell, _events) = shell_on(bridge.clone(), settings(DEFAULT_DEADLINE, None));
    shell.set_tray(state()).unwrap();
    let Registration { service: item, sender, .. } = rig.registered(&mut registrations);
    let mut changes = rig.runtime.block_on(owner_changes(rig.host(), Names::Name(&item))).unwrap();
    let owner = rig.runtime.block_on(name_owner(rig.host(), &item)).unwrap();
    assert_eq!(owner.map(|owner| owner.to_string()), Some(sender), "on the bus");
    drop(shell);
    let change = rig.runtime.block_on(changes.next()).unwrap();
    assert_eq!((change.name.as_str(), change.new), (item.as_str(), None), "the name has gone");
    drop(bridge);
}
