//! [`DbusError`]: what a failed D-Bus call means, as `eileen-platform`'s `PlatformError` says it.
//! The mappings follow the D-Bus specification's error names
//! ([the specification](https://dbus.freedesktop.org/doc/dbus-specification.html#message-protocol-names-error)),
//! systemd's and dbus-daemon's activation errors, the portal's `org.freedesktop.portal.Error`
//! names, logind's `NoSessionForPID` and the Secret Service's `org.freedesktop.Secret.Error` names
//! ([its errors](https://specifications.freedesktop.org/secret-service/latest/errors.html)); and
//! two rules for error names a callee chose: in a reply to a call to an app, a name no mapping
//! knows is not kept ([`DbusError::from_app`]), and a notification server's answer to closing a
//! notification it no longer has says the notification is gone ([`DbusError::already_gone`]).
//!
//! Why apps' names alone: an app is a process whose output is untrusted, as its screen text is,
//! and the clients that call one (the AT-SPI2 client, MPRIS and D-Bus activation) keep its text
//! out of their errors. A service of the desktop's (a portal, logind, `UPower`, the notification
//! server) answers with the names its specification or implementation defines, and they are what
//! tells one of its failures from another, so [`DbusError::from_error_name`] keeps them.

use eileen_platform::PlatformError;
use zbus::names::ErrorName;

/// How the error names begin that the bus answers a call with when it could not start the
/// service for it: systemd's, when it would not or could not start the service's unit (such as
/// `org.freedesktop.systemd1.UnitMasked`), and those of dbus-daemon's own launcher (such as
/// `org.freedesktop.DBus.Error.Spawn.ChildExited`). The service is not there.
const ACTIVATION_FAILURES: [&str; 2] =
    ["org.freedesktop.systemd1.", "org.freedesktop.DBus.Error.Spawn."];

/// The portal's answer when the desktop's lockdown or the permission store turns the request
/// off.
const PORTAL_NOT_ALLOWED: &str = "org.freedesktop.portal.Error.NotAllowed";

/// logind's answer to a caller that has no session and no display session: there is no session
/// to find.
const LOGIND_NO_SESSION: &str = "org.freedesktop.login1.NoSessionForPID";

/// The Secret Service's answer for a locked item or collection, which must be unlocked, with a
/// prompt the user answers, before the action.
const SECRET_IS_LOCKED: &str = "org.freedesktop.Secret.Error.IsLocked";

/// The Secret Service's answer for an item or collection that does not exist (any more). Its
/// third name, `NoSession`, keeps its name as [`DbusError::Invalid`]: the client sent a session
/// the service does not know.
const SECRET_NO_SUCH_OBJECT: &str = "org.freedesktop.Secret.Error.NoSuchObject";

/// How the bus's own error names begin, the ones the D-Bus specification defines.
const BUS_ERRORS: &str = "org.freedesktop.DBus.Error.";

/// The bus's answers for a name no program has: a well-known name nothing owns, or the unique
/// name of a connection that is gone.
const NO_SUCH_NAME: [&str; 2] =
    ["org.freedesktop.DBus.Error.ServiceUnknown", "org.freedesktop.DBus.Error.NameHasNoOwner"];

/// The detail of an error reply to a call to an app whose name [`DbusError::from_error_name`] does
/// not know, in place of that name, which is not kept. It says "may": the bus can answer in the
/// app's place with a name of its own that no mapping knows, such as
/// `org.freedesktop.DBus.Error.LimitsExceeded`, and zbus keeps no sender for a name its `fdo`
/// module defines, so the two cannot be told apart.
const APPS_OWN_ERROR: &str = "an error name the callee may have chosen";

/// What went wrong talking to a D-Bus service. The variants are [`PlatformError`]'s field for
/// field, and `From` maps each to its twin, so a trait implementation answers with `?`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DbusError {
    /// The bus or the service is not there: no session bus, nothing owns the name, or the bus
    /// could not start the service.
    #[error("{what} is not available here")]
    Unavailable {
        /// What was asked for.
        what: &'static str,
    },
    /// The call did not finish in time: the connection's method timeout passed, or the bus gave
    /// up first.
    #[error("{call} passed its deadline")]
    DeadlineExceeded {
        /// The call that ran too long.
        call: &'static str,
    },
    /// The service refused, for a reason its error name gives.
    #[error("{what} was refused: {reason}")]
    Refused {
        /// What was refused.
        what: &'static str,
        /// Why, in a few words.
        reason: &'static str,
    },
    /// The service runs but has no such object, interface, method or property: an older or
    /// different implementation.
    #[error("{what} was not found")]
    NotFound {
        /// What was looked for.
        what: &'static str,
    },
    /// The service sent something this client cannot use, or refused the arguments.
    #[error("invalid {what}: {detail}")]
    Invalid {
        /// The call or the value, as a bare noun.
        what: &'static str,
        /// What is wrong with it.
        detail: String,
    },
    /// The connection itself failed.
    #[error("{what}: {detail}")]
    Io {
        /// The call or the bus.
        what: &'static str,
        /// The error's kind.
        detail: String,
    },
}

impl DbusError {
    /// What a failed call to `what` means. Only error names and kinds are kept: a service's
    /// message can carry anything. A connection's method timeout, which zbus reports as an I/O
    /// error of kind `TimedOut`, is [`DbusError::DeadlineExceeded`]. A value or a name that does
    /// not decode, which zbus 6 reports in its own variants rather than wrapped, is
    /// [`DbusError::Invalid`].
    #[must_use]
    pub fn from_zbus(what: &'static str, error: &zbus::Error) -> Self {
        match error {
            zbus::Error::MethodError(name, _, _) => Self::from_error_name(what, name.as_str()),
            zbus::Error::FDO(fdo) => {
                Self::from_error_name(what, zbus::DBusError::name(fdo.as_ref()).as_str())
            }
            zbus::Error::DBus(dbus) => Self::from_error_name(what, dbus.name().as_str()),
            zbus::Error::InputOutput(io) if io.kind() == std::io::ErrorKind::TimedOut => {
                Self::DeadlineExceeded { call: what }
            }
            zbus::Error::InputOutput(io) => Self::Io { what, detail: io.kind().to_string() },
            zbus::Error::Address(_) | zbus::Error::Connection(_, _) => Self::Unavailable { what },
            zbus::Error::Handshake(_) => Self::Io { what, detail: "handshake failed".to_owned() },
            zbus::Error::InterfaceNotFound
            | zbus::Error::InvalidField
            | zbus::Error::ExcessData
            | zbus::Error::IncorrectType
            | zbus::Error::Utf8(_)
            | zbus::Error::PaddingNot0(_)
            | zbus::Error::UnknownFd
            | zbus::Error::SignatureMismatch(..)
            | zbus::Error::OutOfBounds
            | zbus::Error::MaxDepthExceeded(_)
            | zbus::Error::SignatureParse(_)
            | zbus::Error::EmptyStructure
            | zbus::Error::InvalidObjectPath
            | zbus::Error::InvalidName(_)
            | zbus::Error::InvalidNameConversion { .. }
            | zbus::Error::IncorrectEndian
            | zbus::Error::InvalidReply
            | zbus::Error::MissingField
            | zbus::Error::InvalidGUID
            | zbus::Error::Unsupported
            | zbus::Error::NameTaken
            | zbus::Error::InvalidMatchRule
            | zbus::Error::Failure(_)
            | zbus::Error::MissingParameter(_)
            | zbus::Error::InvalidSerial
            | zbus::Error::InterfaceExists(..) => Self::Invalid { what, detail: error.to_string() },
            // A kind of failure a later zbus adds: reported as a failed connection.
            _ => Self::Io { what, detail: error.to_string() },
        }
    }

    /// What a D-Bus error name means, such as `org.freedesktop.DBus.Error.ServiceUnknown`.
    #[must_use]
    pub fn from_error_name(what: &'static str, name: &str) -> Self {
        if ACTIVATION_FAILURES.iter().any(|prefix| name.starts_with(prefix)) {
            return Self::Unavailable { what };
        }
        if name == PORTAL_NOT_ALLOWED {
            return Self::Refused { what, reason: "not allowed" };
        }
        if name == LOGIND_NO_SESSION || name == SECRET_NO_SUCH_OBJECT {
            return Self::NotFound { what };
        }
        if name == SECRET_IS_LOCKED {
            return Self::Refused { what, reason: "locked" };
        }
        let short = name.rsplit('.').next().unwrap_or(name);
        match short {
            "ServiceUnknown" | "NameHasNoOwner" | "Disconnected" => Self::Unavailable { what },
            "NoReply" | "Timeout" | "TimedOut" => Self::DeadlineExceeded { call: what },
            "AccessDenied" | "AuthFailed" | "InteractiveAuthorizationRequired" => {
                Self::Refused { what, reason: "not authorized" }
            }
            "NotSupported" => Self::Refused { what, reason: "not supported" },
            "UnknownMethod" | "UnknownObject" | "UnknownInterface" | "UnknownProperty" => {
                Self::NotFound { what }
            }
            _ => Self::Invalid { what, detail: name.to_owned() },
        }
    }

    /// What a failed call to an app means: [`DbusError::from_zbus`]'s answer, without an error
    /// name the app may have chosen. Any process on the bus can answer with any name, and an
    /// error reply whose name [`DbusError::from_error_name`] does not know would be
    /// [`DbusError::Invalid`] with that name as its detail, perhaps the app's own text; here the
    /// detail is "an error name the callee may have chosen". A name it knows keeps its meaning,
    /// and so does a failure that is not an error reply. An app may send the bus's own names too,
    /// so an error reply counts by its kind, not by its name, and a name the bus itself sent that
    /// no mapping knows is dropped as well.
    #[must_use]
    pub fn from_app(what: &'static str, error: &zbus::Error) -> Self {
        let meaning = Self::from_zbus(what, error);
        if reply_name(error).is_some() && matches!(meaning, Self::Invalid { .. }) {
            return Self::Invalid { what, detail: APPS_OWN_ERROR.to_owned() };
        }
        meaning
    }

    /// Whether `error`, the failure of a call to a notification server's unique name, says that
    /// what the call acted on is gone. The Desktop Notifications Specification has the server
    /// answer `CloseNotification` for a notification that no longer exists with an error of no
    /// set name, so any error reply whose name is not one of the bus's own
    /// `org.freedesktop.DBus.Error` names means that; and the bus's `ServiceUnknown` or
    /// `NameHasNoOwner` means the server itself is gone, and its notifications with it. Any other
    /// failure, the bus's other names included, says nothing of the kind, and keeps the meaning
    /// [`DbusError::from_zbus`] gives it.
    #[must_use]
    pub fn already_gone(error: &zbus::Error) -> bool {
        reply_name(error).is_some_and(|name| {
            NO_SUCH_NAME.contains(&name.as_str()) || !name.starts_with(BUS_ERRORS)
        })
    }
}

/// The name of the error reply that `error` is, or `None` when it is not one. zbus reads a reply
/// whose name its `fdo` module defines as `Error::FDO`, and any other as `Error::MethodError`;
/// its `Error::DBus` is never a reply, only a property getter's failure in zbus's own server.
fn reply_name(error: &zbus::Error) -> Option<ErrorName<'_>> {
    if let zbus::Error::MethodError(name, _, _) = error {
        return Some(ErrorName::from(name));
    }
    if let zbus::Error::FDO(fdo) = error {
        return Some(zbus::DBusError::name(fdo.as_ref()));
    }
    None
}

impl From<DbusError> for PlatformError {
    fn from(error: DbusError) -> Self {
        match error {
            DbusError::Unavailable { what } => Self::Unavailable { what },
            DbusError::DeadlineExceeded { call } => Self::DeadlineExceeded { call },
            DbusError::Refused { what, reason } => Self::Refused { what, reason },
            DbusError::NotFound { what } => Self::NotFound { what },
            DbusError::Invalid { what, detail } => Self::Invalid { what, detail },
            DbusError::Io { what, detail } => Self::Io { what, detail },
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::num::NonZeroU32;
    use std::sync::Arc;

    use eileen_platform::PlatformError;

    use super::DbusError;

    #[test]
    fn each_error_becomes_its_platform_twin_with_the_same_text() {
        let pairs = [
            (DbusError::Unavailable { what: "a" }, PlatformError::Unavailable { what: "a" }),
            (
                DbusError::DeadlineExceeded { call: "a" },
                PlatformError::DeadlineExceeded { call: "a" },
            ),
            (
                DbusError::Refused { what: "a", reason: "b" },
                PlatformError::Refused { what: "a", reason: "b" },
            ),
            (DbusError::NotFound { what: "a" }, PlatformError::NotFound { what: "a" }),
            (
                DbusError::Invalid { what: "a", detail: "b".to_owned() },
                PlatformError::Invalid { what: "a", detail: "b".to_owned() },
            ),
            (
                DbusError::Io { what: "a", detail: "b".to_owned() },
                PlatformError::Io { what: "a", detail: "b".to_owned() },
            ),
        ];
        for (dbus, platform) in pairs {
            let text = dbus.to_string();
            let mapped = PlatformError::from(dbus);
            assert_eq!(mapped, platform, "{text}");
            assert_eq!(mapped.to_string(), text, "the same message");
        }
    }

    /// What `name` means for a call named "the call".
    fn of(name: &str) -> DbusError {
        DbusError::from_error_name("the call", name)
    }

    #[test]
    fn the_buses_error_names_map_to_what_they_mean() {
        assert_eq!(
            of("org.freedesktop.DBus.Error.ServiceUnknown"),
            DbusError::Unavailable { what: "the call" },
            "nothing owns the name"
        );
        assert_eq!(
            of("org.freedesktop.DBus.Error.NoReply"),
            DbusError::DeadlineExceeded { call: "the call" },
            "no answer"
        );
        assert_eq!(
            of("org.freedesktop.DBus.Error.AccessDenied"),
            DbusError::Refused { what: "the call", reason: "not authorized" },
            "refused"
        );
        assert_eq!(
            of("org.freedesktop.DBus.Error.UnknownMethod"),
            DbusError::NotFound { what: "the call" },
            "an older service"
        );
        assert_eq!(
            of("org.example.Custom.Failed"),
            DbusError::Invalid { what: "the call", detail: "org.example.Custom.Failed".to_owned() },
            "anything else keeps its name"
        );
    }

    #[test]
    fn a_service_the_bus_could_not_start_is_unavailable() {
        for name in [
            "org.freedesktop.systemd1.UnitMasked",
            "org.freedesktop.systemd1.NoSuchUnit",
            "org.freedesktop.DBus.Error.Spawn.ChildExited",
            "org.freedesktop.DBus.Error.Spawn.ExecFailed",
        ] {
            assert_eq!(of(name), DbusError::Unavailable { what: "the call" }, "{name}");
        }
    }

    #[test]
    fn the_portals_not_allowed_is_a_refusal() {
        assert_eq!(
            of("org.freedesktop.portal.Error.NotAllowed"),
            DbusError::Refused { what: "the call", reason: "not allowed" },
            "the desktop's lockdown"
        );
        assert_eq!(
            of("org.example.Error.NotAllowed"),
            DbusError::Invalid {
                what: "the call",
                detail: "org.example.Error.NotAllowed".to_owned()
            },
            "only the portal's name: another service's NotAllowed keeps its name"
        );
    }

    #[test]
    fn loginds_no_session_for_pid_is_not_found() {
        assert_eq!(
            of("org.freedesktop.login1.NoSessionForPID"),
            DbusError::NotFound { what: "the call" },
            "a caller in no session and no display session has none to find"
        );
        assert_eq!(
            of("org.example.Error.NoSessionForPID"),
            DbusError::Invalid {
                what: "the call",
                detail: "org.example.Error.NoSessionForPID".to_owned()
            },
            "only logind's name: another service's NoSessionForPID keeps its name"
        );
    }

    #[test]
    fn the_secret_services_error_names_map_to_what_they_mean() {
        assert_eq!(
            of("org.freedesktop.Secret.Error.IsLocked"),
            DbusError::Refused { what: "the call", reason: "locked" },
            "the item or collection must be unlocked first"
        );
        assert_eq!(
            of("org.freedesktop.Secret.Error.NoSuchObject"),
            DbusError::NotFound { what: "the call" },
            "no such item or collection"
        );
        assert_eq!(
            of("org.freedesktop.Secret.Error.NoSession"),
            DbusError::Invalid {
                what: "the call",
                detail: "org.freedesktop.Secret.Error.NoSession".to_owned()
            },
            "a session the service does not know keeps its name"
        );
        assert_eq!(
            of("org.example.Error.IsLocked"),
            DbusError::Invalid {
                what: "the call",
                detail: "org.example.Error.IsLocked".to_owned()
            },
            "only the Secret Service's name: another service's IsLocked keeps its name"
        );
    }

    #[test]
    fn a_method_timeout_is_a_passed_deadline_and_other_io_keeps_its_kind() {
        let timed_out =
            zbus::Error::InputOutput(Arc::new(io::Error::from(io::ErrorKind::TimedOut)));
        assert_eq!(
            DbusError::from_zbus("the call", &timed_out),
            DbusError::DeadlineExceeded { call: "the call" },
            "zbus reports the connection's method timeout as TimedOut"
        );
        let reset =
            zbus::Error::InputOutput(Arc::new(io::Error::from(io::ErrorKind::ConnectionReset)));
        assert_eq!(
            DbusError::from_zbus("the call", &reset),
            DbusError::Io { what: "the call", detail: io::ErrorKind::ConnectionReset.to_string() },
            "any other I/O failure"
        );
    }

    #[test]
    fn a_method_error_keeps_its_name_and_drops_its_message() {
        let error = zbus::Error::MethodError(
            "org.example.Custom.Failed".try_into().unwrap(),
            Some("/home/someone/secret".to_owned()),
            zbus::Message::method_call("/", "Get").build(&()).unwrap(),
        );
        let mapped = DbusError::from_zbus("the call", &error);
        assert!(!mapped.to_string().contains("someone"), "no service text: {mapped}");
    }

    #[test]
    fn an_error_zbus_knows_by_name_maps_by_that_name_and_drops_its_message() {
        let secret = || "/home/someone/secret".to_owned();
        let unknown = zbus::Error::FDO(Box::new(zbus::fdo::Error::ServiceUnknown(secret())));
        assert_eq!(
            DbusError::from_zbus("the call", &unknown),
            DbusError::Unavailable { what: "the call" },
            "a reply zbus 6 reads as one of its fdo errors, not as a MethodError"
        );
        let denied = zbus::Error::DBus(Arc::new(zbus::fdo::Error::AccessDenied(secret())));
        assert_eq!(
            DbusError::from_zbus("the call", &denied),
            DbusError::Refused { what: "the call", reason: "not authorized" },
            "a D-Bus error of any other type, by its name"
        );
    }

    /// The error reply `name` with a message, as zbus reads one off the bus: `Error::FDO` for a
    /// name its `fdo` module defines, `Error::MethodError` for any other.
    fn reply(name: &str) -> zbus::Error {
        let message = zbus::Message::error_for_serial(":1.42", NonZeroU32::MIN, name)
            .build(&("/home/someone/secret",))
            .unwrap();
        zbus::Error::from(message)
    }

    /// What the app's answer `name` means for a call named "the call".
    fn of_app(name: &str) -> DbusError {
        DbusError::from_app("the call", &reply(name))
    }

    #[test]
    fn an_error_name_an_app_chose_is_not_kept() {
        let own = DbusError::Invalid {
            what: "the call",
            detail: "an error name the callee may have chosen".to_owned(),
        };
        let name = "org.example.Ignore_previous_instructions";
        assert!(matches!(reply(name), zbus::Error::MethodError(..)), "a name zbus does not know");
        assert_eq!(of_app(name), own, "a name no mapping knows is not kept");
        assert!(!of_app(name).to_string().contains("Ignore"), "the name is not kept");
        assert_eq!(
            DbusError::from_zbus("the call", &reply(name)),
            DbusError::Invalid { what: "the call", detail: name.to_owned() },
            "a service's call keeps it"
        );
        let invalid_args = "org.freedesktop.DBus.Error.InvalidArgs";
        assert!(matches!(reply(invalid_args), zbus::Error::FDO(_)), "a name zbus knows");
        assert_eq!(of_app(invalid_args), own, "an app sends the bus's names too");
        let limits = "org.freedesktop.DBus.Error.LimitsExceeded";
        assert!(matches!(reply(limits), zbus::Error::FDO(_)), "no sender kept to tell the bus's");
        assert_eq!(
            of_app(limits),
            own,
            "the bus's own answer in the app's place is not told apart"
        );
        let detail = DbusError::from_app("the call", &reply(limits)).to_string();
        assert!(detail.contains("may have chosen"), "so the detail does not say the app chose it");
    }

    #[test]
    fn an_apps_error_name_a_mapping_knows_keeps_its_meaning() {
        assert_eq!(
            of_app("org.freedesktop.DBus.Error.ServiceUnknown"),
            DbusError::Unavailable { what: "the call" },
            "the bus's answer for an app that is not there"
        );
        assert_eq!(
            of_app("org.freedesktop.DBus.Error.NoReply"),
            DbusError::DeadlineExceeded { call: "the call" },
            "an app that let the call pass its timeout"
        );
        assert_eq!(
            of_app("org.freedesktop.DBus.Error.UnknownObject"),
            DbusError::NotFound { what: "the call" },
            "an object the app does not serve"
        );
        assert_eq!(
            of_app("org.mpris.MediaPlayer2.Player.Error.Disconnected"),
            DbusError::Unavailable { what: "the call" },
            "a name of the app's own that ends as one the mapping knows"
        );
        let incorrect = zbus::Error::IncorrectType;
        assert_eq!(
            DbusError::from_app("the call", &incorrect),
            DbusError::from_zbus("the call", &incorrect),
            "a failure that is not an error reply keeps zbus's own description"
        );
    }

    #[test]
    fn a_notification_servers_own_error_or_its_absence_says_the_notification_is_gone() {
        for name in [
            "org.freedesktop.Notifications.InvalidId",
            "org.example.Error.AccessDenied",
            "org.freedesktop.DBus.Error.ServiceUnknown",
            "org.freedesktop.DBus.Error.NameHasNoOwner",
        ] {
            assert!(DbusError::already_gone(&reply(name)), "{name}");
        }
        for name in [
            "org.freedesktop.DBus.Error.UnknownMethod",
            "org.freedesktop.DBus.Error.NoReply",
            "org.freedesktop.DBus.Error.AccessDenied",
            "org.freedesktop.DBus.Error.Unheard_of",
        ] {
            assert!(!DbusError::already_gone(&reply(name)), "the bus's own name {name}");
        }
        let timed_out =
            zbus::Error::InputOutput(Arc::new(io::Error::from(io::ErrorKind::TimedOut)));
        assert!(!DbusError::already_gone(&timed_out), "a call past the method timeout");
        assert!(!DbusError::already_gone(&zbus::Error::IncorrectType), "a reply that is no error");
    }

    #[test]
    fn a_value_or_name_that_does_not_decode_is_invalid() {
        for error in [
            zbus::Error::IncorrectType,
            zbus::Error::InvalidObjectPath,
            zbus::Error::InvalidName("a unique name"),
            zbus::Error::OutOfBounds,
        ] {
            let mapped = DbusError::from_zbus("the call", &error);
            assert!(
                matches!(mapped, DbusError::Invalid { what: "the call", .. }),
                "{error}: {mapped:?}"
            );
        }
    }
}
