//! Waits until a process is on a bus, for the runs of `eileen run` whose Linux shell the tests
//! check there: `eileen_run.rs`'s copy of the wiring and `conversation.rs`'s real `eileen`. Each
//! test binary declares this file once, by `#[path]`, and those two take it from the module that
//! includes them.

use eileen_dbus_linux::{OwnerChange, subscribe};
use tokio::time::{Instant, timeout_at};
use zbus::MatchRule;
use zbus::fdo::DBusProxy;
use zbus::names::BusName;

/// The bus's own name, interface and object.
const BUS: &str = "org.freedesktop.DBus";
const BUS_PATH: &str = "/org/freedesktop/DBus";

/// Waits until a connection of the process `pid`'s own is on `bus`, and fails the test when none
/// is by `by`. It subscribes to the bus's owner changes before it lists the connections there, so
/// none that comes between the two goes unseen.
pub(super) async fn on_bus(bus: &zbus::Connection, pid: u32, by: Instant) {
    let within = by.saturating_duration_since(Instant::now());
    let rule = MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .sender(BUS)
        .path(BUS_PATH)
        .interface(BUS)
        .member("NameOwnerChanged")
        .build();
    let found = async {
        let mut joins = subscribe(bus, rule, "owner changes").await.unwrap();
        let proxy = DBusProxy::new(bus).await.unwrap();
        for name in proxy.list_names().await.unwrap() {
            if is_of(&proxy, name.inner(), pid).await {
                return;
            }
        }
        while let Some(message) = joins.next().await {
            let Some(OwnerChange { name, new: Some(_), .. }) = OwnerChange::of(&message) else {
                continue;
            };
            if is_of(&proxy, name.inner(), pid).await {
                return;
            }
        }
        panic!("the test's connection to the bus ended");
    };
    let found = timeout_at(by, found).await;
    found.unwrap_or_else(|_| {
        panic!("no connection of the process {pid} on the bus in {within:.0?}")
    });
}

/// Whether the connection `name` is a process's own, `pid`'s. A connection that has left, or a
/// well-known name, is not.
async fn is_of(proxy: &DBusProxy<'_>, name: &BusName<'_>, pid: u32) -> bool {
    matches!(name, BusName::Unique(_))
        && proxy.get_connection_unix_process_id(name.clone()).await.is_ok_and(|of| of == pid)
}
