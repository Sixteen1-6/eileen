//! The AT-SPI2 client: what the desktop's apps put on the accessibility bus, as UI Automation
//! gives it on Windows (docs/LINUX.md sections 3 and 4). The interfaces are at-spi2-core 2.52's,
//! as the introspection data of its launcher and registry and of the ATK bridge give them.
//!
//! - The bus: [`accessibility_bus`] asks the session bus's `org.a11y.Bus` for its address and
//!   connects with a call timeout, [`CALL_TIMEOUT`] in the product.
//! - The applications: the children of the registry's root, `org.a11y.atspi.Registry` at
//!   `/org/a11y/atspi/accessible/root`, each an app's root object ([`Atspi::applications`]).
//! - Each object, reached at its app's unique name and its path ([`ObjectRef`]): its name, role,
//!   states and interfaces ([`Atspi::accessible`]), its children ([`Atspi::children`]), its text
//!   and what is marked of it ([`Atspi::text`], [`Atspi::selection`]), whether it hides that
//!   ([`Atspi::is_password`]), and a bounded walk of its tree, each with its id and how it can be
//!   pressed ([`Atspi::walk`], [`Element`]).
//! - The object of a window that has the keyboard focus ([`Atspi::focused`]).
//! - Each app's process, as the bus's daemon knows it ([`Atspi::pid`]).
//!
//! An app's text is untrusted: it is sanitized and bounded before it leaves this module, and
//! errors never carry it, not even an error name the app chose ([`DbusError::from_app`], which
//! the registry's answers go through too, since any process on the bus can take its name). Every
//! call waits at most the connection's call timeout; past it, the call is
//! [`DbusError::DeadlineExceeded`].

mod bus;
mod element;
mod focus;
mod kinds;
mod proxies;
mod search;
mod walk;

use std::time::Duration;

use eileen_contracts::desktop::sanitize;
use eileen_contracts::ids::Untrusted;
use eileen_dbus_linux::DbusError;
use zbus::Connection;
use zbus::fdo::DBusProxy;
use zbus::names::OwnedUniqueName;
use zbus::proxy::CacheProperties;
use zbus::{ObjectPath, OwnedObjectPath};

pub use self::bus::{accessibility_bus, toolkit_accessibility};
pub use self::element::Element;
pub(crate) use self::focus::FOCUS;
pub use self::kinds::{Interfaces, Role, State, StateSet};
use self::proxies::{AccessibleProxy, Reference, TextProxy};
pub(crate) use self::walk::is_shown;
pub use self::walk::{Walk, WalkNode};

/// The call timeout of the accessibility bus's connection: 800 ms, libatspi 2.52's
/// `method_call_timeout`, read from the library's data. It is shorter than the session bus's
/// 5 s, so one app that hangs cannot stall a listing.
///
/// libatspi uses it as a floor, not a flat bound: a call to an app it first saw less than its
/// `app_startup_time` (15 s) ago may take what is left of those 15 s. This client keeps 800 ms
/// from the start, so a read right after an app starts can pass its deadline where libatspi,
/// and so a screen reader, would wait.
pub const CALL_TIMEOUT: Duration = Duration::from_millis(800);

/// The registry's bus name.
const REGISTRY: &str = "org.a11y.atspi.Registry";
/// The registry's root object, whose children are the apps' roots.
const ROOT: &str = "/org/a11y/atspi/accessible/root";
/// The null reference's path, which names no object.
const NULL: &str = "/org/a11y/atspi/null";
/// The most characters of a name kept.
pub(crate) const NAME_CHARS: usize = 1_000;

/// The characters GTK 4 displays for each one a hidden field holds: the first of the first four
/// that its font has, else `*`.
const MASKS: [char; 5] = ['\u{25CF}', '\u{2022}', '\u{2731}', '\u{273A}', '*'];
/// The characters that end a paragraph, which GTK 4's text view leaves out of what it displays.
const PARAGRAPH_ENDS: [char; 3] = ['\n', '\r', '\u{2029}'];
/// `ATSPI_TEXT_GRANULARITY_CHAR`: `GetStringAtOffset` gives one character.
const CHARACTER: u32 = 0;
/// `ATSPI_TEXT_GRANULARITY_LINE`: it gives the line, as it is displayed.
const LINE: u32 = 3;

/// What errors of the registry's listing name.
const REGISTRY_CALL: &str = "accessibility registry";
/// What errors of an object's reads name.
const OBJECT: &str = "accessible object";
/// What errors of a text read name.
const TEXT: &str = "accessible text";
/// What errors of a read of the marked text name.
const MARKED: &str = "marked text";
/// The most marked ranges of a text that are read. Most toolkits have one at most.
const RANGES: i32 = 64;

/// What errors of a process id's read name.
const PROCESS: &str = "app process";

/// An accessible object: the unique name of its app's connection on the accessibility bus and
/// its path there.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ObjectRef {
    /// The app's connection, such as `:1.42`.
    pub bus: OwnedUniqueName,
    /// The object's path in the app.
    pub path: OwnedObjectPath,
}

impl ObjectRef {
    /// The object `bus` and `path` name, as a reference an app sent gives them; `None` when
    /// `bus` is not a unique name (an app is reached at its connection, never at a well-known
    /// name another process could take) or `path` is the null reference's.
    #[must_use]
    pub fn new(bus: &str, path: &ObjectPath<'_>) -> Option<Self> {
        if !bus.starts_with(':') || path.as_str() == NULL {
            return None;
        }
        let bus = OwnedUniqueName::try_from(bus).ok()?;
        Some(Self { bus, path: path.clone().into() })
    }
}

/// What one object is, as [`Atspi::accessible`] read it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Accessible {
    /// The object.
    pub object: ObjectRef,
    /// Its name, sanitized and kept to 1,000 characters.
    pub name: Untrusted<String>,
    /// Its role.
    pub role: Role,
    /// Its states.
    pub states: StateSet,
    /// The interfaces it implements, among those [`Interfaces`] knows.
    pub interfaces: Interfaces,
    /// How many children it says it has (`ChildCount`, 0 when negative), which can be wrong.
    pub child_count: u32,
}

/// The client of one accessibility bus. It takes the bus's connection from its caller:
/// [`accessibility_bus`]'s in the product, a private bus in tests. Every call waits at most that
/// connection's method timeout; on a connection made without one, an app that never answers
/// holds a call for good.
#[derive(Debug, Clone)]
pub struct Atspi {
    conn: Connection,
}

impl Atspi {
    /// The client of the accessibility bus `conn` is connected to.
    #[must_use]
    pub fn new(conn: &Connection) -> Self {
        Self { conn: conn.clone() }
    }

    /// The apps the registry lists: its root's children, each an app's root object. A
    /// reference [`ObjectRef::new`] refuses is left out. No registry on the bus is
    /// [`DbusError::Unavailable`]: nothing serves the desktop's tree.
    pub async fn applications(&self) -> Result<Vec<ObjectRef>, DbusError> {
        let failed = |error: zbus::Error| DbusError::from_app(REGISTRY_CALL, &error);
        let registry = AccessibleProxy::builder(&self.conn)
            .destination(REGISTRY)
            .path(ROOT)
            .cache_properties(CacheProperties::No)
            .build()
            .await
            .map_err(failed)?;
        Ok(references(&registry.get_children().await.map_err(failed)?))
    }

    /// What `object` is: its `Name`, `GetRole`, `GetState`, `GetInterfaces` and `ChildCount`,
    /// asked at once. The name is sanitized and kept to 1,000 characters, and interface names
    /// outside [`Interfaces`]' table are dropped. Any of the five that fails fails the read. An
    /// object whose app has gone, or that its app does not serve, is [`DbusError::NotFound`].
    pub async fn accessible(&self, object: &ObjectRef) -> Result<Accessible, DbusError> {
        let failed = |error: zbus::Error| object_failure(OBJECT, &error);
        let proxy: AccessibleProxy<'_> = proxies::of(&self.conn, object).await.map_err(failed)?;
        let (name, role, states, interfaces, count) = tokio::join!(
            proxy.name(),
            proxy.get_role(),
            proxy.get_state(),
            proxy.get_interfaces(),
            proxy.child_count(),
        );
        Ok(Accessible {
            object: object.clone(),
            name: sanitize(&name.map_err(failed)?, NAME_CHARS),
            role: Role(role.map_err(failed)?),
            states: StateSet::from_words(&states.map_err(failed)?),
            interfaces: Interfaces::from_names(&interfaces.map_err(failed)?),
            child_count: u32::try_from(count.map_err(failed)?).unwrap_or(0),
        })
    }

    /// At most `at_most` of `parent`'s children, in order. `GetChildren` reads them at once
    /// when the parent says it has no more than that and does not manage its descendants;
    /// otherwise, or when the app has no `GetChildren`, `GetChildAtIndex` reads them one by one
    /// from index 0, so a big table never builds every child. A reference [`ObjectRef::new`]
    /// refuses is left out. `ChildCount` can say too many, and a child can go between the
    /// reads, so an index read that fails after the first ends the listing with the children
    /// read before it; a failed first read fails the listing. A parent whose app has gone is
    /// [`DbusError::NotFound`].
    pub async fn children(
        &self,
        parent: &Accessible,
        at_most: u32,
    ) -> Result<Vec<ObjectRef>, DbusError> {
        self.list(parent, at_most).await.map(|(refs, _)| refs)
    }

    /// [`Self::children`], for a caller to whom a child that is not listed is one that has gone: an
    /// index read that fails fails the listing.
    pub(crate) async fn all_children(
        &self,
        parent: &Accessible,
        at_most: u32,
    ) -> Result<Vec<ObjectRef>, DbusError> {
        let (refs, failed) = self.list(parent, at_most).await?;
        failed.map_or(Ok(refs), Err)
    }

    /// The process of the app at `bus`: `GetConnectionUnixProcessID` of the accessibility bus's
    /// daemon, which reads it from the connection's socket, never what the app says of itself.
    /// An app whose connection has gone is [`DbusError::NotFound`].
    pub async fn pid(&self, bus: &OwnedUniqueName) -> Result<u32, DbusError> {
        let failed = |error: zbus::Error| object_failure(PROCESS, &error);
        let daemon = DBusProxy::builder(&self.conn)
            .cache_properties(CacheProperties::No)
            .build()
            .await
            .map_err(failed)?;
        let pid = daemon.get_connection_unix_process_id(bus.as_ref().into()).await;
        pid.map_err(|error| failed(error.into()))
    }

    /// The text of `object`, at most `max_chars` characters of it, sanitized. An object without
    /// `Text`, or whose app has gone, is [`DbusError::NotFound`].
    ///
    /// It refuses a password field, as Windows refuses an element whose `IsPassword` is set
    /// (BUILD.md section 2.6): one of role `password text` before any `Text` call, and one that
    /// displays a mask, or nothing, for its text before `GetText`. So it does a field whose app does
    /// not say what it displays, as Qt's before 6.5. A field can turn into one before `GetText`
    /// answers, so what that gave is told only if the field displays it then, and never if it is a row
    /// of masks: GTK gives the dots themselves since 4.18, and their number is a length.
    ///
    /// It asks for no more characters than `CharacterCount` says there are, since Firefox and Qt
    /// answer a range that ends past their text with nothing. An app whose count is negative or
    /// fails is asked for `max_chars`.
    pub async fn text(
        &self,
        object: &ObjectRef,
        max_chars: usize,
    ) -> Result<Untrusted<String>, DbusError> {
        let text = self.shown_text(object, max_chars).await?;
        if is_masked(text.get()) {
            return Err(DbusError::Refused { what: TEXT, reason: "a password field" });
        }
        Ok(text)
    }

    /// [`Self::text`], a row of masks too: for what is only compared.
    async fn shown_text(
        &self,
        object: &ObjectRef,
        max_chars: usize,
    ) -> Result<Untrusted<String>, DbusError> {
        let failed = |error: zbus::Error| object_failure(TEXT, &error);
        let refused = DbusError::Refused { what: TEXT, reason: "a password field" };
        let text: TextProxy<'_> = proxies::of(&self.conn, object).await.map_err(failed)?;
        let mut read = String::new();
        // A text that shrinks after its count is read can answer with nothing, and one can change
        // before it is looked at: it is read once more, checks included.
        for _ in 0..2 {
            if self.has_password_role(object).await? {
                return Err(refused);
            }
            let count = text.character_count().await.ok();
            let count = count.and_then(|count| usize::try_from(count).ok());
            if count == Some(0) {
                return Ok(Untrusted::new(String::new()));
            }
            if self.hides_text(object, count).await? {
                return Err(refused);
            }
            let end = count.map_or(max_chars, |count| count.min(max_chars));
            let end = i32::try_from(end).unwrap_or(i32::MAX);
            read = text.get_text(0, end).await.map_err(failed)?;
            if !read.is_empty()
                && self.displays(object, 0, &read).await?
                && !self.has_password_role(object).await?
            {
                return Ok(sanitize(&read, max_chars));
            }
        }
        if read.is_empty() { Ok(Untrusted::new(read)) } else { Err(refused) }
    }

    async fn has_password_role(&self, object: &ObjectRef) -> Result<bool, DbusError> {
        let role = async {
            let accessible: AccessibleProxy<'_> = proxies::of(&self.conn, object).await?;
            accessible.get_role().await
        };
        let role = role.await.map_err(|error| object_failure(TEXT, &error))?;
        Ok(Role(role) == Role::PASSWORD_TEXT)
    }

    /// Whether `object` displays the end of `read` now, which `GetText` gave for its text from `from`
    /// on: what is of it in the line that its last character is in. That is all of it in any field that
    /// can hide its text, which has one line in every toolkit.
    async fn displays(&self, object: &ObjectRef, from: i32, read: &str) -> Result<bool, DbusError> {
        let failed = |error: zbus::Error| object_failure(TEXT, &error);
        let text: TextProxy<'_> = proxies::of(&self.conn, object).await.map_err(failed)?;
        let length = i32::try_from(read.chars().count()).unwrap_or(i32::MAX);
        let last = from.saturating_add(length).saturating_sub(1);
        let between = |from: i32, to: i32| usize::try_from(to.saturating_sub(from)).unwrap_or(0);
        // GTK 4 gives the line before for the first character of one that goes on from it.
        for at in [last, last.saturating_add(1)] {
            let (line, start, _) = match text.get_string_at_offset(at, LINE).await.map_err(failed) {
                Ok(line) => line,
                Err(error @ DbusError::DeadlineExceeded { .. }) => return Err(error),
                Err(_) => continue,
            };
            let read: String = read.chars().skip(between(from, start)).collect();
            let line: String = line.chars().skip(between(start, from)).collect();
            if start <= last && line.starts_with(read.trim_end_matches(PARAGRAPH_ENDS)) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Whether `element` is a password field: by its role, or, when it serves `Text`, by hiding what
    /// it holds, as [`Self::text`] finds that, whatever its role. One whose app does not answer, or
    /// answers with an error, counts as one too, since what reads this keeps away from such a field.
    /// An empty text shows nothing of that, so an empty field is known by its role alone: libadwaita's
    /// password row, whose role is `text` on GTK 4.14, is no password field until it holds something.
    pub async fn is_password(&self, element: &Accessible) -> bool {
        if element.role == Role::PASSWORD_TEXT {
            return true;
        }
        element.interfaces.contains(Interfaces::TEXT)
            && !matches!(self.hides_its_text(&element.object).await, Ok(false))
    }

    async fn hides_its_text(&self, object: &ObjectRef) -> Result<bool, DbusError> {
        let failed = |error: zbus::Error| object_failure(TEXT, &error);
        let text: TextProxy<'_> = proxies::of(&self.conn, object).await.map_err(failed)?;
        let count = text.character_count().await.map_err(failed)?;
        Ok(count != 0 && self.hides_text(object, usize::try_from(count).ok()).await?)
    }

    /// The marked text of `element`, sanitized: the first `max_chars` characters of its marked
    /// ranges, each on a line of its own, and `None` when it has none. Nothing is cut while there is
    /// room, so a text of `max_chars` characters is one that may go on.
    ///
    /// An element without `Text` is [`DbusError::Unavailable`]: it cannot say what is marked. One that
    /// [`Self::is_password`] is [`DbusError::Refused`] before anything is asked of its marked text, and
    /// so is one that does not display what it gave, or is a password field by then.
    pub async fn selection(
        &self,
        element: &Accessible,
        max_chars: usize,
    ) -> Result<Option<Untrusted<String>>, DbusError> {
        let failed = |error: zbus::Error| object_failure(MARKED, &error);
        let reason = "the field hides its text, or does not say whether it does";
        let refused = DbusError::Refused { what: MARKED, reason };
        if self.is_password(element).await {
            return Err(refused);
        }
        if !element.interfaces.contains(Interfaces::TEXT) {
            return Err(DbusError::Unavailable { what: MARKED });
        }
        let text: TextProxy<'_> = proxies::of(&self.conn, &element.object).await.map_err(failed)?;
        let ranges = text.get_n_selections().await.map_err(failed)?;
        let piece = i32::try_from(max_chars).unwrap_or(i32::MAX);
        let mut marked = String::new();
        'ranges: for range in 0..ranges.min(RANGES) {
            let (mut from, end) = text.get_selection(range).await.map_err(failed)?;
            if from < 0 || end <= from {
                continue;
            }
            if !marked.is_empty() {
                marked.push('\n');
            }
            // What `sanitize` takes out makes room for more.
            while from < end {
                let to = end.min(from.saturating_add(piece));
                let read = text.get_text(from, to).await.map_err(failed)?;
                if is_masked(&read)
                    || !read.is_empty() && !self.displays(&element.object, from, &read).await?
                {
                    return Err(refused);
                }
                marked.extend(read.chars().take(max_chars));
                marked = sanitize(&marked, max_chars).into_inner();
                if marked.chars().count() >= max_chars {
                    break 'ranges;
                }
                from = if read.is_empty() { end } else { to };
            }
        }
        if self.has_password_role(&element.object).await? {
            return Err(refused);
        }
        Ok((!marked.is_empty()).then(|| Untrusted::new(marked)))
    }

    /// Whether `object`, whose text holds `count` characters (`None` when its app does not say),
    /// hides them.
    ///
    /// The role does not tell of every hidden field: GTK 4.14 gives `password text` to
    /// `GtkPasswordEntry` alone, and `text` to libadwaita's password row and to an entry made
    /// invisible. Its `GetText` and `GetCharacterAtOffset` answer from what such a field holds, and
    /// its `GetStringAtOffset` from what it displays, so this compares the two at the first two
    /// characters. The text is hidden when the field displays:
    ///
    /// - one of [`MASKS`] where it holds another character. The second character tells when the
    ///   first does not: GTK can display it, or an input method's own before it;
    /// - one of them first where it holds the same, and nothing else on that line, as a password
    ///   can start with its mask. A visible text made only of one mask character counts too;
    /// - nothing for the first character, unless that ends a paragraph: GTK's text view displays
    ///   nothing for a blank first line.
    ///
    /// An app that has a text and does not serve `GetStringAtOffset`, as Qt before 6.5, does not tell,
    /// so its text counts as hidden. One that gives no count either has no `Text` at all, which is
    /// [`DbusError::NotFound`]. Any other failure is the answer's.
    ///
    /// A field whose user shows its text, as a password row's button does, displays what it holds,
    /// so with the role `text` it reads as any other text field. Nor does this see a hidden field:
    ///
    /// - that displays a character of its app's own choice, or spaces, as GTK does for an
    ///   `invisible-char` of 0;
    /// - that displays a character just typed (GTK does only when `gtk-entry-password-hint-timeout`
    ///   is set, 0 by default) or what an input method composes, when its first two characters do
    ///   not tell: it holds one character, its mask is one of the two, or several are composed.
    ///
    /// Such a field is told as one that hides nothing. Its text is not told, as it does not display that
    /// ([`Self::displays`]). GTK gives what it displays for its text since 4.18: that is not told either
    /// where [`is_masked`] knows it, which leaves a row of a letter or a digit, and one of the app's own
    /// mask beside a character just typed.
    pub(crate) async fn hides_text(
        &self,
        object: &ObjectRef,
        count: Option<usize>,
    ) -> Result<bool, DbusError> {
        let failed = |error: zbus::Error| object_failure(TEXT, &error);
        let text: TextProxy<'_> = proxies::of(&self.conn, object).await.map_err(failed)?;
        let displayed = match text.get_string_at_offset(0, CHARACTER).await {
            Ok((displayed, _, _)) => displayed,
            Err(error) if not_served(&error) && count.is_some() => return Ok(true),
            Err(error) if not_served(&error) => return Err(DbusError::NotFound { what: TEXT }),
            Err(error) => return Err(failed(error)),
        };
        match displayed.chars().next() {
            Some(first) if MASKS.contains(&first) => {
                let held = text.get_character_at_offset(0).await.map_err(failed)?;
                if character(held) != Some(first) {
                    return Ok(true);
                }
                let (line, _, _) = text.get_string_at_offset(0, LINE).await.map_err(failed)?;
                // A line of mask characters shorter than the text is the first of a visible one.
                let shorter = count.is_some_and(|count| line.chars().count() < count);
                if line.chars().all(|displayed| displayed == first) && !shorter {
                    return Ok(true);
                }
            }
            Some(_) => {}
            None => {
                let held = text.get_character_at_offset(0).await.map_err(failed)?;
                if !character(held).is_some_and(|held| PARAGRAPH_ENDS.contains(&held)) {
                    return Ok(true);
                }
            }
        }
        if count == Some(1) {
            return Ok(false);
        }
        let (displayed, _, _) = text.get_string_at_offset(1, CHARACTER).await.map_err(failed)?;
        let Some(second) = displayed.chars().next().filter(|second| MASKS.contains(second)) else {
            return Ok(false);
        };
        let held = text.get_character_at_offset(1).await.map_err(failed)?;
        Ok(character(held) != Some(second))
    }

    /// At most `at_most` of `parent`'s children, and why no more were read when an index read failed
    /// after the first.
    async fn list(
        &self,
        parent: &Accessible,
        at_most: u32,
    ) -> Result<(Vec<ObjectRef>, Option<DbusError>), DbusError> {
        let failed = |error: zbus::Error| object_failure(OBJECT, &error);
        let proxy: AccessibleProxy<'_> =
            proxies::of(&self.conn, &parent.object).await.map_err(failed)?;
        if !is_crowded(parent, at_most)
            && let Some(mut refs) = listed_at_once(&proxy).await.map_err(failed)?
        {
            refs.truncate(usize::try_from(at_most).unwrap_or(usize::MAX));
            return Ok((refs, None));
        }
        let mut refs = Vec::new();
        for index in 0..parent.child_count.min(at_most) {
            let Ok(index) = i32::try_from(index) else { break };
            match proxy.get_child_at_index(index).await {
                Ok((bus, path)) => refs.extend(ObjectRef::new(&bus, &path)),
                // A count that says too many, or a child gone since: what was read is kept.
                Err(error) if index > 0 => return Ok((refs, Some(failed(error)))),
                Err(error) => return Err(failed(error)),
            }
        }
        Ok((refs, None))
    }
}

/// Whether `text` is what a field displays for a text that it hides: a row of [`MASKS`], with the
/// character just typed among them, or of a mask that its app chose, which is taken for any row of one
/// symbol. `GetText` gives that since GTK 4.18, and its number is the length of what is hidden.
fn is_masked(text: &str) -> bool {
    let others = |mask| text.chars().filter(|&shown| shown != mask).count();
    let is_symbol = |shown: &char| !shown.is_alphanumeric() && !shown.is_control();
    let symbol = text.chars().next().filter(is_symbol);
    MASKS.iter().any(|&mask| text.contains(mask) && others(mask) <= 1)
        || symbol.is_some_and(|mask| text.chars().count() > 1 && others(mask) == 0)
}

/// Whether `parent`'s children are read by index and never all at once: it says it has more than
/// `at_most`, or manages its descendants.
const fn is_crowded(parent: &Accessible, at_most: u32) -> bool {
    parent.child_count > at_most || parent.states.contains(State::MANAGES_DESCENDANTS)
}

/// All children of the object at `proxy`, or `None` when its app has no `GetChildren`. Any other
/// failure, an object or an app gone since it was read included, is the listing's.
async fn listed_at_once(proxy: &AccessibleProxy<'_>) -> zbus::Result<Option<Vec<ObjectRef>>> {
    match proxy.get_children().await {
        Ok(children) => Ok(Some(references(&children))),
        Err(error) if unknown_method(&error) => Ok(None),
        Err(error) => Err(error),
    }
}

/// The references in `children` that name an object.
fn references(children: &[Reference]) -> Vec<ObjectRef> {
    children.iter().filter_map(|(bus, path)| ObjectRef::new(bus, path)).collect()
}

/// Whether `error` is an object's answer for a method it does not have,
/// `org.freedesktop.DBus.Error.UnknownMethod`. zbus reads a reply whose name its `fdo` module
/// defines, as this one, as `Error::FDO`.
fn unknown_method(error: &zbus::Error) -> bool {
    matches!(error, zbus::Error::FDO(fdo) if matches!(**fdo, zbus::fdo::Error::UnknownMethod(_)))
}

/// The character of a code point as `GetCharacterAtOffset` gives it, or `None` when it is none.
fn character(held: i32) -> Option<char> {
    u32::try_from(held).ok().and_then(char::from_u32)
}

/// Whether `error` says that the app does not serve the method: its object lacks it, or the app
/// cannot tell the method from the object or the interface. A Qt app answers `UnknownObject`, since
/// its adaptor serves its objects as virtual ones.
fn not_served(error: &zbus::Error) -> bool {
    use zbus::fdo::Error::{NotSupported, UnknownInterface, UnknownMethod, UnknownObject};
    matches!(error, zbus::Error::FDO(fdo) if matches!(
        **fdo,
        UnknownMethod(_) | UnknownObject(_) | UnknownInterface(_) | NotSupported(_)
    ))
}

/// What a failed call at an app's object means, as [`DbusError::from_app`] says, which keeps no
/// error name the app chose. The bus answers a call to a unique name that nothing holds with
/// `ServiceUnknown`, which [`DbusError::from_zbus`] makes [`DbusError::Unavailable`]; here that
/// is the app gone, so the object is [`DbusError::NotFound`], as one the app does not serve is.
/// `Unavailable` is kept for what is not there at all: no launcher, no accessibility bus, no
/// registry.
fn object_failure(what: &'static str, error: &zbus::Error) -> DbusError {
    let failure = DbusError::from_app(what, error);
    if let DbusError::Unavailable { what } = failure {
        return DbusError::NotFound { what };
    }
    failure
}
