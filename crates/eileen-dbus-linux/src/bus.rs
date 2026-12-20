//! Connections to the user's session bus, the system bus and a bus at a Unix socket's address,
//! each with a method timeout that bounds its connect too.
//!
//! Every method call on these connections is bounded by the connection's method timeout, which
//! zbus enforces with a tokio timer and reports as an I/O error of kind `TimedOut`;
//! [`DbusError::from_zbus`] makes that [`DbusError::DeadlineExceeded`]. That is the one deadline
//! model for method calls: no client adds a timer of its own around a call. Only a wait that a
//! signal answers, such as a portal's `Response`, takes an explicit `Duration`.
//!
//! The connect itself is bounded by the same timeout, here, since zbus bounds no part of it
//! (6.5, as 5.19 before it): not the socket's connect, which waits for room in a full backlog
//! for good, not the SASL handshake, and not the `Hello` call, whose answer zbus reads inside
//! its connect, where no method timeout applies. A connect not done by then is
//! [`DbusError::DeadlineExceeded`] naming the bus, a bus that is there and has not answered, as
//! the record "A job may bound a bus connect" says, never `Unavailable`. Given up on, the
//! connect's future drops at once, its socket with it, so nothing it began runs on, with one
//! exception: a session bus at a `tcp:` or `nonce-tcp:` address looks up its host or reads its
//! nonce file on one of the runtime's blocking threads, which no drop stops, until the lookup or
//! the read ends.
//!
//! The default, [`METHOD_TIMEOUT`], is 5 s, the deadline BUILD.md section 2.1 (rule 2: "Every
//! call to another process has a deadline") gives a UI Automation call. A desktop service is the
//! same kind of callee: another process that can hang. zbus itself sets no method timeout, and
//! the bus need not end a call that is never answered, so a connection made without one lets a
//! hung service hold a call for good.

use std::time::Duration;

use zbus::address::transport::{Transport, Unix, UnixSocket};

use crate::DbusError;

/// The method timeout [`session_bus`] and [`system_bus`] give their connections, and the bound
/// of their connects: 5 s, as BUILD.md section 2.1 gives a UI Automation call by default.
pub const METHOD_TIMEOUT: Duration = Duration::from_secs(5);

/// What errors name the session bus.
const SESSION: &str = "the session bus";
/// What errors name the system bus.
const SYSTEM: &str = "the system bus";

/// The user's session bus, with the default method timeout, [`METHOD_TIMEOUT`].
pub async fn session_bus() -> Result<zbus::Connection, DbusError> {
    session_bus_within(METHOD_TIMEOUT).await
}

/// The system bus, with the default method timeout, [`METHOD_TIMEOUT`].
pub async fn system_bus() -> Result<zbus::Connection, DbusError> {
    system_bus_within(METHOD_TIMEOUT).await
}

/// The user's session bus, connected within `timeout`, each method call bounded by it after.
pub async fn session_bus_within(timeout: Duration) -> Result<zbus::Connection, DbusError> {
    build_within(zbus::connection::Builder::session(), SESSION, timeout).await
}

/// The system bus, connected within `timeout`, each method call bounded by it after.
pub async fn system_bus_within(timeout: Duration) -> Result<zbus::Connection, DbusError> {
    build_within(zbus::connection::Builder::system(), SYSTEM, timeout).await
}

/// The bus at `address`, a D-Bus server address such as `unix:path=/run/user/1000/at-spi/bus`,
/// connected within `timeout`, each method call bounded by it after; errors name `what`. It is
/// for a bus that is neither the session's nor the system's, such as the accessibility bus,
/// whose address another service hands out.
///
/// - Only a Unix socket's address, `unix:path=` or `unix:abstract=`, is followed. Any other is
///   [`DbusError::Invalid`] before any connect: zbus would start a program for some
///   (`unixexec:`, or `ibus:`, which runs `ibus address`, once any crate in the build turns on
///   zbus's feature of that name) and reach the network for others (`tcp:`, `nonce-tcp:`), and
///   this crate never starts a process.
/// - A socket where no bus listens is [`DbusError::Unavailable`].
/// - A bus that has not finished the connect by `timeout`, its handshake and `Hello` included,
///   is [`DbusError::DeadlineExceeded`] naming `what`, as the module's doc says.
pub async fn bus_at_within(
    address: &str,
    what: &'static str,
    timeout: Duration,
) -> Result<zbus::Connection, DbusError> {
    let Some(address) = unix_address(address) else {
        return Err(DbusError::Invalid { what, detail: "not a unix socket's address".to_owned() });
    };
    build_within(zbus::connection::Builder::address(address), what, timeout).await
}

/// `address`, parsed, when it is a Unix socket's, at a path or an abstract name: the one kind of
/// address zbus connects to without starting a program or leaving the machine.
fn unix_address(address: &str) -> Option<zbus::Address> {
    let address = zbus::Address::try_from(address).ok()?;
    let socket = |unix: &Unix| matches!(unix.path(), UnixSocket::File(_) | UnixSocket::Abstract(_));
    matches!(address.transport(), Transport::Unix(unix) if socket(unix)).then_some(address)
}

/// The connection `builder` makes within `timeout`, each method call bounded by `timeout` after;
/// errors name `what`. The bridge on a private test bus builds its connections here too, so the
/// tests run this path. zbus 6's builder keeps what its constructor could not use (a bus address
/// that does not parse, from `DBUS_SESSION_BUS_ADDRESS` or the caller) and answers it here, from
/// `build`.
pub(crate) async fn build_within(
    builder: zbus::connection::Builder<'_>,
    what: &'static str,
    timeout: Duration,
) -> Result<zbus::Connection, DbusError> {
    connect_within(builder.method_timeout(timeout), what, timeout).await
}

/// The connection `builder` makes, given up on once `bound` has passed: then
/// [`DbusError::DeadlineExceeded`] naming `what`, and the build's future, its socket with it,
/// dropped before this returns. Outside a tokio runtime no timer can start, and none is needed:
/// zbus refuses the build there at once (`Unsupported`), which is [`DbusError::Invalid`].
pub(crate) async fn connect_within(
    builder: zbus::connection::Builder<'_>,
    what: &'static str,
    bound: Duration,
) -> Result<zbus::Connection, DbusError> {
    let built = if tokio::runtime::Handle::try_current().is_ok() {
        match tokio::time::timeout(bound, builder.build()).await {
            Ok(built) => built,
            Err(_late) => return Err(DbusError::DeadlineExceeded { call: what }),
        }
    } else {
        builder.build().await
    };
    built.map_err(|error| DbusError::from_zbus(what, &error))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{build_within, unix_address};
    use crate::DbusError;

    #[tokio::test]
    async fn a_builders_error_comes_from_build_and_is_named_as_before() {
        let builder = zbus::connection::Builder::address("not an address");
        let error = build_within(builder, "the bus", Duration::from_secs(1)).await.unwrap_err();
        assert_eq!(error, DbusError::Unavailable { what: "the bus" }, "zbus 6 defers it to build");
    }

    #[test]
    fn only_a_unix_socket_is_an_address_to_follow() {
        let guid = "0123456789abcdef0123456789abcdef";
        for address in [
            format!("unix:path=/run/user/1000/at-spi/bus_0,guid={guid}"),
            "unix:path=/run/user/1000/at-spi/bus".to_owned(),
            format!("unix:abstract=/tmp/dbus-AbCdEf0123,guid={guid}"),
        ] {
            assert!(unix_address(&address).is_some(), "{address} is a unix socket's");
        }
        for address in [
            "tcp:host=127.0.0.1,port=4444",
            "nonce-tcp:host=127.0.0.1,port=4444,noncefile=/tmp/nonce",
            "unixexec:path=/bin/true",
            "ibus:",
            "unix:dir=/tmp",
            "unix:tmpdir=/tmp",
            "unix:path=/tmp/a,abstract=/tmp/b",
            "unix:",
            "",
            "not an address",
        ] {
            assert!(unix_address(address).is_none(), "{address:?} is not");
        }
    }
}
