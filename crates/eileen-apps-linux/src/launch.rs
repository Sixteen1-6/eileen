//! Starting an app that is not D-Bus activatable, for `Apps::launch`, and opening a file with an
//! app that takes no file over D-Bus, for `Apps::open_path`: the desktop entry's `Exec` line, run
//! as a transient service of the user's systemd manager (`org.freedesktop.systemd1` on the
//! session bus), as KDE's KIO starts apps (docs/LINUX.md section 4). The manager starts the app,
//! so it runs outside every Eileen process, with the session's environment and none of Eileen's
//! variables, as BUILD.md's ab65bc-2 asks of `user_launch` on Windows; Eileen starts no process.
//!
//! # The command
//!
//! [`Launch::new`] splits the `Exec` line with `eileen-dbus-linux`'s `keyfile::exec_args` and
//! expands its field codes, as the Desktop Entry Specification 1.5 has them, for a launch with no
//! files or one that opens a file: `%f` gives the file's path and `%F` the path as one argument,
//! `%u` its `file:` URI (RFC 8089, every byte but RFC 3986's unreserved ones and `/`
//! percent-encoded) and `%U` the URI as one argument, each nothing with no file; `%i` gives
//! `--icon` and the entry's `Icon` when it has one, `%c` its name, `%k` its file, `%%` a `%`, and
//! the deprecated `%d`, `%D`, `%n`, `%N`, `%v` and `%m` nothing. What a code gives is not read for
//! codes again. An unquoted argument left empty is dropped; a quoted one stays. Refused: any other
//! code, a lone `%`, `%F`, `%U` or `%i` inside a longer argument, and a code in the program. The
//! program, when a bare name, is the first executable file of that name in the session's `PATH`
//! folders, as `GLib` finds it; a relative path with a `/` is refused, as `eileen-shell-linux`'s
//! `paths::entry` refuses it, whose reading of the program `exec_args` agrees with. systemd
//! expands `$` in a command's arguments, so each `$` goes as `$$`.
//!
//! The file, which the adapter checks first as `Opener::open_path` checks a path, goes where the
//! entry's one file code stands. The specification allows a command line one, so a file is
//! refused for a line with more. It passes files through those codes alone and says nothing of a
//! line with none, which therefore starts without the file, where `GLib` and KIO add it as a last
//! `%f`. Flatpak's markers around the files `flatpak run --file-forwarding` hands to the document
//! portal, `@@u` and `@@` (its `flatpak-run.c` knows no other), go as the file does: kept when it
//! is passed, else dropped.
//!
//! # The unit
//!
//! [`Launch::start`] calls `StartTransientUnit` in mode `fail`, so a name already taken is an
//! error, with the name systemd's convention gives an app's service ([Desktop Environment
//! Integration][de]): `app-<ID>@<random>.service`, the ID the desktop file ID without `.desktop`,
//! each byte but ASCII letters, digits, `:`, `_` and a `.` after the first as `\xNN`, the random
//! part 16 hex digits. A name over systemd's 255 bytes is refused first. The unit gets:
//!
//! - `Type=exec`: the start job ends once the program runs, and fails when it cannot run.
//! - `ExitType=cgroup` (systemd 250 and later; Ubuntu 24.04 has 255): the unit lasts while any of
//!   its processes does, so a launcher that forks the app and exits does not take the app down.
//! - `AddRef`: the caller's connection holds the unit, so one whose process has already exited is
//!   still there to read; `UnrefUnit` lets it go once the start is over.
//! - `CollectMode=inactive-or-failed`: a unit that failed goes once let go, as an ended one does.
//! - `Slice=app.slice`, where the convention puts a desktop's apps; `Description`, the app's name;
//!   `SourcePath`, its desktop entry; `ExecStart`; and `WorkingDirectory` for the entry's `Path`,
//!   when it has one: an absolute one, as a relative one is refused.
//! - No `Environment`: the app gets the manager's environment, which is the session's.
//!
//! # The answer
//!
//! The manager's `JobRemoved` for the job says how the start ended. The launch subscribes to it
//! before the call, and takes it only from the connection that answered the call, since the bus
//! delivers any sender's signal addressed to a connection. systemd sends a job's signals to the
//! client that queued it without `Subscribe`. A result other than `done` is
//! [`DbusError::Refused`]. Then the unit's `ExecMainPID`, which outlives its first process, is
//! the answer: for a launcher that hands the start to an instance already running and exits, the
//! launcher's. Opening a file needs no process ID, so [`Launch::open`] answers once the job is
//! `done` and reads no unit. Everything ends within the caller's deadline, past which the answer is
//! [`DbusError::DeadlineExceeded`] naming the start job, or the unit's read once the job is
//! done. An error naming the unit's read comes after a `done` job: the app has started and only
//! its process ID is unknown, so a caller does not start it again. `UnrefUnit` goes whatever the
//! outcome, with no reply awaited; a unit the manager makes only after it stays held until the
//! connection closes. The subscription ends with the job's wait, before the unit is read. No
//! manager on the bus is [`DbusError::Unavailable`] naming it; so is an app that runs in a
//! terminal, as no terminal is chosen yet, and an entry whose file has gone since the index read
//! it, which the adapter then looks for in a new index.
//!
//! # Traps
//!
//! - The app gets no activation token, so Mutter may leave its first window unfocused (Wayland's
//!   focus-stealing prevention).
//! - A Snap's `snap run`, Firefox's launcher on Ubuntu 24.04 and 26.04, moves the app into a
//!   `snap.*.scope` of its own, so the unit holds only the launcher; what that and Flatpak's
//!   `flatpak run` leave, and which pid they answer, are to be measured on a GNOME desktop.
//! - A session without a systemd user manager has no `org.freedesktop.systemd1` on its bus.
//!
//! [de]: https://systemd.io/DESKTOP_ENVIRONMENTS/

use std::fmt::Write as _;
use std::hash::{BuildHasher, RandomState};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use eileen_dbus_linux::keyfile::{ExecArg, exec_args};
use eileen_dbus_linux::{DbusError, Signals, subscribe};
use tokio::time::error::Elapsed;
use tokio::time::{Instant, timeout_at};
use zbus::message::{Flags, Type};
use zbus::names::UniqueName;
use zbus::{MatchRule, Message, OwnedObjectPath, OwnedVariant, Variant};

use crate::DesktopEntry;
use crate::entry::is_executable;
use crate::open::file_uri;

/// The manager's bus name, object and interface.
const MANAGER: &str = "org.freedesktop.systemd1";
const MANAGER_PATH: &str = "/org/freedesktop/systemd1";
const MANAGER_INTERFACE: &str = "org.freedesktop.systemd1.Manager";
/// A service unit's interface, and the properties interface it is read through.
const SERVICE: &str = "org.freedesktop.systemd1.Service";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";

/// The manager, the start job and the unit's read, as errors name them.
const USER_MANAGER: &str = "the user's systemd manager";
const START_JOB: &str = "app start job";
const UNIT_READ: &str = "app unit read";
/// What a refusal of the entry names, and why `%k` cannot name an entry's file.
const ENTRY: &str = "desktop entry";
/// What a launch names when the entry's file has gone since the index read it.
const ENTRY_FILE: &str = "desktop entry file";
const NOT_UTF8: &str = "a desktop entry path that is not UTF-8";

/// The longest unit name systemd takes: `UNIT_NAME_MAX`, 256, less its NUL.
const UNIT_NAME_MAX: usize = 255;
/// The deprecated field codes, which give nothing.
const DEPRECATED: [char; 6] = ['d', 'D', 'n', 'N', 'v', 'm'];

/// A property of a unit, as `StartTransientUnit` takes it: `(sv)`.
type Property<'a> = (&'a str, Variant<'a>);
/// `StartTransientUnit`'s arguments, `ssa(sv)a(sa(sv))`: the name, the mode, the properties and
/// the auxiliary units.
type Arguments<'a> = (&'a str, &'a str, Vec<Property<'a>>, Vec<(&'a str, Vec<Property<'a>>)>);

/// The start of an app that is not D-Bus activatable, as the manager is asked for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Launch {
    /// The unit's name.
    pub(crate) unit: String,
    /// The program's absolute path.
    pub(crate) program: String,
    /// Its arguments, the program first, each `$` doubled.
    pub(crate) argv: Vec<String>,
    /// The app's name.
    description: String,
    /// Its desktop entry file.
    source: String,
    /// The entry's `Path`.
    working_dir: Option<String>,
}

impl Launch {
    /// The start of `entry`, opening `file` when given (an absolute path, checked already), its
    /// program looked up in the `path` folders: a read of the file system, which a hung mount can
    /// hold, so off the bridge's thread. An entry whose file is no longer a regular file, as once
    /// its app is uninstalled, is [`DbusError::Unavailable`] naming [`ENTRY_FILE`], which has the
    /// adapter index again: its program can outlive it, as `flatpak` or a Snap's `env` does.
    pub(crate) fn new(
        entry: &DesktopEntry,
        path: &[PathBuf],
        file: Option<&str>,
    ) -> Result<Self, DbusError> {
        if !std::fs::metadata(entry.path.get()).is_ok_and(|meta| meta.is_file()) {
            return Err(DbusError::Unavailable { what: ENTRY_FILE });
        }
        Self::from_entry(entry, path, file)
    }

    /// [`Self::new`] without its check of the entry's file, for the fuzz target, whose entry is at
    /// a path no machine has.
    pub(crate) fn from_entry(
        entry: &DesktopEntry,
        path: &[PathBuf],
        file: Option<&str>,
    ) -> Result<Self, DbusError> {
        if entry.terminal {
            return Err(DbusError::Unavailable { what: "apps that run in a terminal" });
        }
        let exec = entry.exec.as_ref().map_or("", |exec| exec.get().as_str());
        let arguments = exec_args(exec).map_err(refused)?;
        let (program, rest) = arguments.split_first().ok_or(refused("an empty Exec line"))?;
        let passed = passed(file, rest)?;
        let mut expanded = Vec::new();
        for arg in rest {
            expanded.extend(expand(arg, entry, passed.as_ref())?);
        }
        let working_dir = entry.working_dir.as_ref().map(|dir| dir.get().clone());
        if working_dir.as_ref().is_some_and(|dir| !Path::new(dir).is_absolute()) {
            return Err(refused("a relative Path"));
        }
        let unit = unit_name(&entry.id)?;
        let program = find(program, path)?;
        let argv = std::iter::once(&program).chain(&expanded).map(|arg| arg.replace('$', "$$"));
        Ok(Self {
            unit,
            argv: argv.collect(),
            program,
            description: entry.name.clone(),
            source: entry.path.get().to_string_lossy().into_owned(),
            working_dir,
        })
    }

    /// Starts the unit on `conn`, the user's session bus, and answers its main process's ID, all
    /// within `deadline`; past it, [`DbusError::DeadlineExceeded`] naming the start job, or the
    /// unit's read once the job is done. `UnrefUnit` follows whatever the outcome, sent with no
    /// reply awaited.
    pub(crate) async fn start(
        &self,
        conn: &zbus::Connection,
        deadline: Duration,
    ) -> Result<u32, DbusError> {
        let end = Instant::now() + deadline;
        let pid = match self.job_by(conn, end).await {
            Ok(()) => timeout_at(end, self.main_pid(conn)).await.map_err(late(UNIT_READ)).flatten(),
            Err(error) => Err(error),
        };
        // Best effort: a unit left held goes when the connection closes.
        let _ignored = self.unref(conn).await;
        pid
    }

    /// Starts the unit on `conn` for the file it opens, which needs no process ID: `Ok` once its
    /// start job is `done`, within `deadline`, past which [`DbusError::DeadlineExceeded`] naming
    /// the start job. The unit is not read, so no error can come once the app has the file.
    /// `UnrefUnit` follows as it does for [`Self::start`].
    pub(crate) async fn open(
        &self,
        conn: &zbus::Connection,
        deadline: Duration,
    ) -> Result<(), DbusError> {
        let done = self.job_by(conn, Instant::now() + deadline).await;
        // Best effort, as for a start.
        let _ignored = self.unref(conn).await;
        done
    }

    /// [`Self::run_job`] by `end`, past which [`DbusError::DeadlineExceeded`] naming the start
    /// job.
    async fn job_by(&self, conn: &zbus::Connection, end: Instant) -> Result<(), DbusError> {
        timeout_at(end, self.run_job(conn)).await.map_err(late(START_JOB)).flatten()
    }

    /// Asks for the unit and waits for its start job's end, with no deadline of its own: `Ok`
    /// when the job is `done`. The `JobRemoved` stream drops with it, so none is left unread
    /// while the unit is read.
    async fn run_job(&self, conn: &zbus::Connection) -> Result<(), DbusError> {
        let rule = MatchRule::builder()
            .msg_type(Type::Signal)
            .sender(MANAGER)
            .path(MANAGER_PATH)
            .interface(MANAGER_INTERFACE)
            .member("JobRemoved")
            .build();
        let mut removed = subscribe(conn, rule, START_JOB).await?;
        let fail = |error: zbus::Error| DbusError::from_zbus(USER_MANAGER, &error);
        let reply = conn
            .call_method(
                Some(MANAGER),
                MANAGER_PATH,
                Some(MANAGER_INTERFACE),
                "StartTransientUnit",
                &self.arguments(),
            )
            .await
            .map_err(fail)?;
        let job: OwnedObjectPath = reply.body().deserialize().map_err(fail)?;
        let header = reply.header();
        let manager = header.sender().ok_or_else(|| DbusError::Invalid {
            what: USER_MANAGER,
            detail: "the reply has no sender".to_owned(),
        })?;
        job_done(&mut removed, manager, &job).await
    }

    /// Sends `UnrefUnit` for the unit, flagged to want no reply, so the start waits for none.
    async fn unref(&self, conn: &zbus::Connection) -> zbus::Result<()> {
        let call = Message::method_call(MANAGER_PATH, "UnrefUnit")
            .destination(MANAGER)
            .interface(MANAGER_INTERFACE)
            .with_flags(Flags::NO_REPLY_EXPECTED)
            .build(&(self.unit.as_str(),))?;
        conn.send(&call).await
    }

    /// `StartTransientUnit`'s arguments: the name, the mode, the properties, and no auxiliary
    /// units.
    fn arguments(&self) -> Arguments<'_> {
        let command = vec![(self.program.as_str(), self.argv.clone(), false)];
        let mut properties = vec![
            ("Type", Variant::from("exec")),
            ("ExitType", Variant::from("cgroup")),
            ("AddRef", Variant::from(true)),
            ("CollectMode", Variant::from("inactive-or-failed")),
            ("Slice", Variant::from("app.slice")),
            ("Description", Variant::from(self.description.as_str())),
            ("SourcePath", Variant::from(self.source.as_str())),
            ("ExecStart", Variant::from(command)),
        ];
        if let Some(dir) = &self.working_dir {
            properties.push(("WorkingDirectory", Variant::from(dir.as_str())));
        }
        (self.unit.as_str(), "fail", properties, Vec::new())
    }

    /// The unit's `ExecMainPID`.
    async fn main_pid(&self, conn: &zbus::Connection) -> Result<u32, DbusError> {
        let fail = |error: zbus::Error| DbusError::from_zbus(UNIT_READ, &error);
        let unit = (self.unit.as_str(),);
        let reply = conn
            .call_method(Some(MANAGER), MANAGER_PATH, Some(MANAGER_INTERFACE), "GetUnit", &unit)
            .await
            .map_err(fail)?;
        let path: OwnedObjectPath = reply.body().deserialize().map_err(fail)?;
        let property = (SERVICE, "ExecMainPID");
        let reply = conn
            .call_method(Some(MANAGER), &path, Some(PROPERTIES), "Get", &property)
            .await
            .map_err(fail)?;
        let pid: OwnedVariant = reply.body().deserialize().map_err(fail)?;
        u32::try_from(pid).map_err(fail)
    }
}

/// Waits for the `JobRemoved` that `manager`, the connection that queued the job, sends for
/// `job`, passing over every other: `Ok` when its result is `done`.
async fn job_done(
    removed: &mut Signals,
    manager: &UniqueName<'_>,
    job: &OwnedObjectPath,
) -> Result<(), DbusError> {
    let closed = || DbusError::Io { what: START_JOB, detail: "the connection closed".to_owned() };
    loop {
        let signal = removed.next().await.ok_or_else(closed)?;
        if signal.header().sender() != Some(manager) {
            continue;
        }
        let (_id, removed_job, _unit, result): (u32, OwnedObjectPath, String, String) =
            signal.body().deserialize().map_err(|error| DbusError::from_zbus(START_JOB, &error))?;
        if removed_job != *job {
            continue;
        }
        if result != "done" {
            return Err(DbusError::Refused { what: START_JOB, reason: "the app did not start" });
        }
        return Ok(());
    }
}

/// What a wait past its deadline names: `call`.
fn late(call: &'static str) -> impl Fn(Elapsed) -> DbusError {
    move |_elapsed| DbusError::DeadlineExceeded { call }
}

/// The file a start passes, as the file field codes give it.
#[derive(Debug)]
struct Passed {
    /// Its path, for `%f` and `%F`.
    path: String,
    /// Its `file:` URI, for `%u` and `%U`.
    uri: String,
}

impl Passed {
    /// What the file field code `code` gives of it.
    fn given(&self, code: char) -> &str {
        if code.eq_ignore_ascii_case(&'f') { &self.path } else { &self.uri }
    }
}

/// What a start with `file` passes, given `args`, the arguments after the program: the file when
/// they hold one file field code, nothing when they hold none, and a refusal when they hold more.
fn passed(file: Option<&str>, args: &[ExecArg]) -> Result<Option<Passed>, DbusError> {
    let Some(file) = file else {
        return Ok(None);
    };
    match args.iter().map(file_codes).sum::<usize>() {
        0 => Ok(None),
        1 => Ok(Some(Passed { path: file.to_owned(), uri: file_uri(Path::new(file)) })),
        _ => Err(refused("more than one file field code")),
    }
}

/// How many file field codes `arg` holds: `%f`, `%F`, `%u` and `%U` outside quotes, each `%%`
/// read as the `%` it gives.
fn file_codes(arg: &ExecArg) -> usize {
    if arg.quoted {
        return 0;
    }
    let mut codes = 0;
    let mut chars = arg.text.chars();
    while let Some(c) = chars.next() {
        if c == '%' && matches!(chars.next(), Some('f' | 'F' | 'u' | 'U')) {
            codes += 1;
        }
    }
    codes
}

/// What `arg`, an argument after the program, gives: nothing, one argument, or two for `%i`;
/// `file` the file a start passes, if any, which its file field code gives and Flatpak's markers
/// keep.
fn expand(
    arg: &ExecArg,
    entry: &DesktopEntry,
    file: Option<&Passed>,
) -> Result<Vec<String>, DbusError> {
    if arg.quoted {
        return Ok(vec![arg.text.clone()]);
    }
    match arg.text.as_str() {
        "@@u" | "@@" => return Ok(file.map(|_file| arg.text.clone()).into_iter().collect()),
        "%i" => {
            return Ok(entry
                .icon
                .iter()
                .flat_map(|icon| ["--icon".into(), icon.clone()])
                .collect());
        }
        _ => {}
    }
    let alone = arg.text.len() == 2;
    let mut text = String::new();
    let mut chars = arg.text.chars();
    while let Some(c) = chars.next() {
        if c != '%' {
            text.push(c);
            continue;
        }
        match chars.next() {
            Some('%') => text.push('%'),
            Some('c') => text.push_str(&entry.name),
            Some('k') => text.push_str(entry.path.get().to_str().ok_or(refused(NOT_UTF8))?),
            Some(code @ ('f' | 'u')) => text.push_str(file.map_or("", |file| file.given(code))),
            Some(code @ ('F' | 'U')) if alone => {
                text.push_str(file.map_or("", |file| file.given(code)));
            }
            Some(code) if DEPRECATED.contains(&code) => {}
            _ => return Err(refused("a field code Exec does not allow here")),
        }
    }
    Ok(if text.is_empty() { Vec::new() } else { vec![text] })
}

/// The absolute path of `program`, the first argument: as written when absolute, else the first
/// executable file of that name in the `path` folders that are absolute. Its two refusals are
/// copied in `launch_refuses` in `eileen-shell-linux`'s `paths::entry` tests, whose property
/// checks that the program classifier agrees with them: a change to either changes both.
fn find(program: &ExecArg, path: &[PathBuf]) -> Result<String, DbusError> {
    let name = program.text.as_str();
    if !program.quoted && name.contains('%') {
        return Err(refused("a field code in the program"));
    }
    if name.starts_with('/') {
        return Ok(name.to_owned());
    }
    if name.contains('/') {
        return Err(refused("a relative program"));
    }
    path.iter()
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(name))
        .filter(|found| is_executable(found))
        .find_map(|found| found.into_os_string().into_string().ok())
        .ok_or(DbusError::NotFound { what: "app program" })
}

/// The unit's name for the desktop file ID `id`, as the module's doc gives it; refused when
/// longer than [`UNIT_NAME_MAX`].
fn unit_name(id: &str) -> Result<String, DbusError> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let app = id.strip_suffix(".desktop").unwrap_or(id);
    let mut name = "app-".to_owned();
    for (at, byte) in app.bytes().enumerate() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b':' | b'_') || (byte == b'.' && at > 0) {
            name.push(char::from(byte));
        } else {
            let _ignored = write!(name, "\\x{byte:02x}");
        }
    }
    let count = NEXT.fetch_add(1, Ordering::Relaxed);
    let _ignored = write!(name, "@{:016x}.service", RandomState::new().hash_one(count));
    if name.len() > UNIT_NAME_MAX {
        let detail = "too long for a unit name once escaped".to_owned();
        return Err(DbusError::Invalid { what: "desktop file ID", detail });
    }
    Ok(name)
}

/// A refusal of the entry, for `reason`.
const fn refused(reason: &'static str) -> DbusError {
    DbusError::Refused { what: ENTRY, reason }
}
