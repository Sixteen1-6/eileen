//! Supervised children: every child of the running product starts here (section 2.1 rule 1).
//!
//! On Windows a child starts with no console window in a kill-on-close Job Object of its own,
//! which [`spawn`] makes itself (decision D86) so the caller checks can ask whether a process
//! is in it: the child is created suspended, put in the job and only then resumed, so nothing
//! it starts runs outside the job. Killing the job kills everything the child started, a crash
//! of Eileen takes every child with it, and dropping the [`Child`] kills the tree. The job's
//! completion port, read by a named thread of the child's own, tells [`Child::wait`] when the
//! last process of the job has exited and [`Child::memory_limit_hit`] when the job reached its
//! memory limit. A spec may let the job's processes break away ([`ChildSpec::breakaway_ok`])
//! and cap the memory they commit together ([`ChildSpec::job_memory_limit_mb`]), and enters
//! the job in a [`Jobs`] registry under its key. Claude sessions also run at
//! `BELOW_NORMAL_PRIORITY_CLASS`, so a worker's build never starves the voice loop.
//!
//! On Linux (docs/LINUX.md section 5) a child leads a session of its own: it leads its own
//! process group and has no controlling terminal, so a prompt on `/dev/tty` fails at once
//! instead of stopping it. Its whole group is killed when the [`Child`] drops, on
//! [`Child::start_kill`], and when [`Child::wait`] or [`Child::try_wait`] sees it exit, each
//! time before it is reaped, so no reused pid is ever signalled. It is forked on the
//! supervisor's own thread, which lives as long as the process, with `SIGKILL` as its
//! parent-death signal, so a crash of Eileen kills every child. Its descendants can leave the
//! group: the next paragraph says which of them a kill reaches all the same. A Claude
//! session runs ten nice steps below the thread that forks it, and in the idle I/O class, both
//! of which its builds inherit. A nice value orders tasks only within one CPU cgroup, or, where
//! the kernel's autogroup applies (it is on by default on Ubuntu, and only for tasks in the root
//! CPU cgroup), within one session's autogroup; the child's `setsid` starts a new one, so there
//! its builds still get an equal share against the core's. That share is the cgroup scope's to
//! set too. The idle I/O class counts only on a disk whose block-layer scheduler is BFQ or
//! mq-deadline; `none`, the kernel's default for a drive with several hardware queues, as most
//! NVM Express drives have, unless the scheduler is changed, and kyber ignore it. mq-deadline
//! has kept a queue per class since Linux 5.14, but the class reaches it only for direct I/O
//! and `io_uring` before Linux 6.0, and for all I/O a task submits from 6.0, so on 5.14 to 5.19
//! a session's buffered reads go to it as best effort. Where it counts, the session's own reads
//! and direct writes, and the writeback an fsync or sync does from the session, wait while
//! another class has requests queued (mq-deadline serves one that has waited 10 s, its
//! `prio_aging_expire`, from Linux 5.16; BFQ keeps the idle class a very thin share); buffered
//! writes left to the kernel's writeback threads go out at their priority. On macOS the child
//! leads a session of its own too, made by a `setsid` between fork and exec: it has no
//! controlling terminal, so it cannot inject keys into the terminal of the run that started it
//! (`TIOCSTI`, which a console key of that run would read), and a prompt on `/dev/tty` fails at
//! once. A session's leader also leads its own process group. That group, like the one a child
//! leads on other Unix systems, is killed when the [`Child`] drops and on [`Child::start_kill`]
//! while the child is unreaped. Every fork of a child now runs that `setsid`, so the spawn takes
//! fork and exec where std could use `posix_spawn` before. Once [`Child::wait`] or
//! [`Child::try_wait`] has seen it exit, nothing signals its id or group again, since the id is
//! free for reuse once the group is empty, and what is left of the group runs on. On macOS the
//! child also enters its [`Jobs`] registry by the unique number the kernel gave it, which finds
//! its descendants in a caller check even when they have left the group; nothing kills those yet
//! (docs/MACOS.md section 5).
//!
//! On Linux a descendant leaves the group with `setsid` or `setpgid`, as each Bash command of
//! the claude CLI does. So the drop and [`Child::start_kill`] of a child that still runs first
//! stop and then kill everything below it, in whatever group (the `linux::tree` module). That
//! holds the calling thread, often a runtime's: about a millisecond for a few processes, 50 ms
//! when one of them does not stop, and about 100 ms at the very most. What is no longer below the
//! child is not reached: what it leaves outside its group when it exits by itself or in a crash
//! of Eileen, and a process whose own parent has exited (a double fork). Nor is what is outside
//! its group past the first 256 processes, the child among them, or past what the free
//! descriptors can hold, which `deadline.passed` tells. Those are for the cgroup scope of LINUX.md
//! section 5, which this crate does not have yet.
//!
//! Stdout carries the protocol; stderr carries logs, which [`spawn`] forwards into
//! `child.stderr` events from the start, on every OS, so no caller can leave the pipe
//! undrained: a child that writes megabytes there still exits whether its caller waits, polls
//! [`Child::try_wait`] or reads stdout to its end first. An async task reads the pipe on Unix
//! and a named thread of its own on Windows, where tokio would hold a blocking-pool thread on
//! it for the child's whole life (the `stderr` module). A spec with [`ChildSpec::raw_stderr`]
//! gets the raw pipe from [`Child::take_stderr`] instead, and nothing forwards it, so its
//! caller has to read it.

use std::ffi::OsString;
use std::fmt;
use std::io;
use std::path::PathBuf;
use std::process::{ExitStatus, Stdio};

use eileen_trace::names;
use process_wrap::tokio::{ChildWrapper, CommandWrap};
use tokio::process::{ChildStderr, ChildStdin, ChildStdout};
use tokio::task::JoinHandle;

use crate::SupervisorError;
use crate::ipc::{JobKey, Jobs};

#[cfg(windows)]
mod job;
mod stderr;

/// The longest stderr line forwarded; longer lines are cut.
pub const MAX_STDERR_LINE: usize = 4 * 1024;

/// What kind of child, which sets its priority and, on Windows, whether it may be slowed down as a
/// process in the background ([`crate::qos`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ChildClass {
    /// A sidecar (`eileen-speech`, `eileen-desktop`, `eileen-apps`, `eileen-hud`): normal priority,
    /// never slowed down.
    Sidecar,
    /// A Claude session (brain, spare, pooled or job worker, librarian): below normal on
    /// Windows; on Linux ten nice steps below the core, which orders it only within its CPU
    /// cgroup or autogroup, and in the idle I/O class, which only the BFQ and mq-deadline disk
    /// schedulers honour (see the module doc); other Unix systems keep the core's.
    ClaudeSession,
    /// A short tool run (`fuscript`, a probe): normal priority.
    Tool,
}

impl ChildClass {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Sidecar => "sidecar",
            Self::ClaudeSession => "claude_session",
            Self::Tool => "tool",
        }
    }
}

/// How to start one child. Its `Debug` lists the environment's names, never their values,
/// which may carry a session token or a key the harness hands a worker.
#[derive(Clone, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each bool is one independent switch section 3.1 names, and the struct is filled by name"
)]
pub struct ChildSpec {
    /// A short constant name for logs (`eileen-speech`, `claude.worker`).
    pub name: &'static str,
    /// The program.
    pub program: PathBuf,
    /// Its arguments.
    pub args: Vec<OsString>,
    /// Start from an empty environment (workers get exactly the one the harness builds).
    pub env_clear: bool,
    /// Variables to set.
    pub env: Vec<(OsString, OsString)>,
    /// The working folder, when not the current one.
    pub cwd: Option<PathBuf>,
    /// Its class.
    pub class: ChildClass,
    /// Pipe stdin and stdout (the protocol); otherwise they are null.
    pub piped: bool,
    /// Hand stderr to the caller as a raw pipe ([`Child::take_stderr`]) instead of forwarding
    /// it into tracing. The caller must then read it, or a child that fills it blocks.
    pub raw_stderr: bool,
    /// The registry the child's job enters, for as long as the [`Child`] lives.
    pub jobs: Option<Jobs>,
    /// The key the job enters under; [`spawn`] refuses a key with no registry.
    pub job_key: Option<JobKey>,
    /// Let the job's processes break away from it (`JOB_OBJECT_LIMIT_BREAKAWAY_OK`). Only the
    /// desktop and apps sidecars set it, to start the user's apps outside Eileen's jobs.
    pub breakaway_ok: bool,
    /// The most memory the job's processes may commit together, in MB
    /// (`JOB_OBJECT_LIMIT_JOB_MEMORY`); [`Child::memory_limit_hit`] says when it is reached. On
    /// other OSes it is not applied yet.
    pub job_memory_limit_mb: Option<u32>,
}

impl ChildSpec {
    /// A sidecar-class child with piped stdio, stderr forwarded into tracing and the inherited
    /// environment.
    pub fn new(name: &'static str, program: impl Into<PathBuf>) -> Self {
        Self {
            name,
            program: program.into(),
            args: Vec::new(),
            env_clear: false,
            env: Vec::new(),
            cwd: None,
            class: ChildClass::Sidecar,
            piped: true,
            raw_stderr: false,
            jobs: None,
            job_key: None,
            breakaway_ok: false,
            job_memory_limit_mb: None,
        }
    }

    /// Adds arguments.
    #[must_use]
    pub fn args<I, S>(mut self, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<OsString>,
    {
        self.args.extend(args.into_iter().map(Into::into));
        self
    }

    /// Adds environment variables.
    #[must_use]
    pub fn envs<I, K, V>(mut self, vars: I) -> Self
    where
        I: IntoIterator<Item = (K, V)>,
        K: Into<OsString>,
        V: Into<OsString>,
    {
        self.env.extend(vars.into_iter().map(|(k, v)| (k.into(), v.into())));
        self
    }

    /// Sets the class.
    #[must_use]
    pub const fn class(mut self, class: ChildClass) -> Self {
        self.class = class;
        self
    }
}

impl fmt::Debug for ChildSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let env_names: Vec<&OsString> = self.env.iter().map(|(name, _)| name).collect();
        f.debug_struct("ChildSpec")
            .field("name", &self.name)
            .field("program", &self.program)
            .field("args", &self.args)
            .field("env_clear", &self.env_clear)
            .field("env_names", &env_names)
            .field("cwd", &self.cwd)
            .field("class", &self.class)
            .field("piped", &self.piped)
            .field("raw_stderr", &self.raw_stderr)
            .field("jobs", &self.jobs.is_some())
            .field("job_key", &self.job_key)
            .field("breakaway_ok", &self.breakaway_ok)
            .field("job_memory_limit_mb", &self.job_memory_limit_mb)
            .finish_non_exhaustive()
    }
}

/// The one place Eileen creates a child command. Every other `Command::new` is banned by
/// clippy (check 14 lists the three exemptions outside this crate).
#[expect(
    clippy::disallowed_methods,
    reason = "the one Command::new for every child of the running product (BUILD.md section 4b.2)"
)]
pub(crate) fn base_command(spec: &ChildSpec) -> std::process::Command {
    let mut command = std::process::Command::new(&spec.program);
    command.args(&spec.args);
    if spec.env_clear {
        command.env_clear();
    }
    command.envs(spec.env.iter().map(|(k, v)| (k.as_os_str(), v.as_os_str())));
    if let Some(cwd) = &spec.cwd {
        command.current_dir(cwd);
    }
    command
}

/// A running supervised child.
///
/// Unless its spec asked for [`ChildSpec::raw_stderr`], its stderr is forwarded into tracing
/// until the pipe closes: once the child and the rest of its job or process group have exited,
/// or when the [`Child`] is dropped and kills them. On Linux a descendant the kill does not reach
/// keeps the pipe, and so the forwarding, open until it exits. On Unix an async task reads the
/// pipe; on Windows, where tokio would hold a blocking-pool thread on it, a named thread of its
/// own does, so a quiet child holds no runtime thread on any OS.
#[derive(Debug)]
pub struct Child {
    name: &'static str,
    inner: Box<dyn ChildWrapper>,
    /// The task that forwards stderr, until [`Child::forward_stderr`] hands it over.
    stderr_forwarding: Option<JoinHandle<()>>,
    /// Whether [`Child::wait`] or [`Child::try_wait`] has seen the child exit. On Unix other
    /// than Linux, process-wrap's process group reaps the leader with `waitpid(-pgid)`, which
    /// tokio does not see, so tokio would go on reporting the freed id.
    exited: bool,
    /// The child's Job Object, dropped after `inner`: its registry entry goes first, then the
    /// job's last handle, which kills what is left in it.
    #[cfg(windows)]
    job: job::ChildJob,
    /// The child's place in the registry where the OS has no Job Objects: on Linux as the
    /// leader of its job, on macOS by its unique number.
    #[cfg(not(windows))]
    _entry: Option<crate::ipc::JobEntry>,
}

/// Starts `spec` supervised: in a kill-on-close Job Object, without a console window, killed
/// when the returned [`Child`] is dropped. On Linux, in a session of its own, forked on the
/// supervisor's own thread inside the caller's tokio runtime.
///
/// Stderr is always a pipe, and on every OS this starts forwarding it into tracing at once
/// ([`Child::forward_stderr`] hands over a task that ends with the forwarding), so a child
/// that writes megabytes there still exits whether its caller waits, polls
/// [`Child::try_wait`] or reads stdout to its end first. The forwarding holds no runtime
/// thread: an async task on Unix, a named thread of its own on Windows. With
/// [`ChildSpec::raw_stderr`] nothing forwards it: the caller takes it with
/// [`Child::take_stderr`] and must read it, or a child that fills it blocks.
///
/// Needs a tokio runtime with I/O: tokio's process driver, the forwarding task, and on Linux
/// the child's pidfd. With no runtime entered it returns [`SupervisorError::Spawn`] before the
/// child starts. In a runtime without I/O, tokio's Unix spawn panics registering the child's
/// pipes after the child has started, and the child is not killed: on Linux the fork thread
/// catches the panic and this returns that error, elsewhere the panic reaches the caller. When
/// the forwarding cannot start (on Windows, no thread for it) it returns that error too, and
/// the child it started is killed.
///
/// On macOS children start one at a time, so none inherits what another start has half made. One
/// that waits 2 s in all for its turn, since an earlier start hangs, is that error too
/// ([`io::ErrorKind::TimedOut`]) and starts nothing, and so is one that finds four calls waiting
/// or starting already ([`io::ErrorKind::ResourceBusy`]), at once. So whoever may start several at
/// the same moment calls [`spawn_in_turn`]. On a worker of a multi-thread tokio runtime the
/// worker's other tasks move to a thread of the blocking pool while it waits and starts.
pub fn spawn(spec: &ChildSpec) -> Result<Child, SupervisorError> {
    let error = |source| failed(spec, source);
    if spec.job_key.is_some() && spec.jobs.is_none() {
        let why = "a job key needs a registry to enter";
        return Err(error(io::Error::new(io::ErrorKind::InvalidInput, why)));
    }
    runtime_here().map_err(error)?;
    // The job is made before the child, so a job that cannot be made starts nothing.
    #[cfg(windows)]
    let made = job::Made::new(spec).map_err(error)?;
    let mut command = tokio::process::Command::from(base_command(spec));
    if spec.piped {
        command.stdin(Stdio::piped()).stdout(Stdio::piped());
    } else {
        command.stdin(Stdio::null()).stdout(Stdio::null());
    }
    command.stderr(Stdio::piped());
    let mut wrap = CommandWrap::from(command);
    wrap_platform(&mut wrap, spec.class);
    // On other Unix systems tokio's kill on drop would send `SIGKILL` to the leader's id even
    // after process-wrap reaped it, when the id may be another process's; `Child`'s own drop
    // kills the group there instead, and only while the child is unreaped.
    #[cfg(any(windows, target_os = "linux"))]
    wrap.wrap(process_wrap::tokio::KillOnDrop);
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    let spawned = wrap.spawn();
    // Alone, so it inherits no socket that another thread has made and not marked yet.
    #[cfg(target_os = "macos")]
    let spawned = crate::ipc::macos::alone(|| wrap.spawn());
    #[cfg(target_os = "linux")]
    let spawned = crate::linux::spawn(wrap);
    let inner = spawned.map_err(error)?;
    // The child is still suspended: it is put in the job before any of its code runs.
    #[cfg(windows)]
    let (inner, job) = made.adopt(inner, spec).map_err(error)?;
    // On Linux the child's job is what descends from it, entered with a pidfd of the child.
    #[cfg(target_os = "linux")]
    let mut inner = inner;
    #[cfg(target_os = "linux")]
    let entry = crate::linux::enter(spec, inner.as_mut()).map_err(error)?;
    #[cfg(target_os = "macos")]
    let mut inner = inner;
    #[cfg(target_os = "macos")]
    let entry = enter(spec, inner.as_mut()).map_err(error)?;
    #[cfg(all(unix, not(any(target_os = "linux", target_os = "macos"))))]
    let entry = spec.jobs.as_ref().map(|jobs| jobs.enter(spec.job_key));
    let mut child = Child {
        name: spec.name,
        inner,
        stderr_forwarding: None,
        exited: false,
        #[cfg(windows)]
        job,
        #[cfg(not(windows))]
        _entry: entry,
    };
    tracing::info!(name: names::CHILD_SPAWNED, child = spec.name, pid = child.id(), class = spec.class.as_str());
    // A child that fills the stderr pipe blocks in write(2) and never exits, so the pipe is
    // drained from the start, whatever the caller does next.
    if !spec.raw_stderr {
        child.stderr_forwarding = child.start_forwarding().map_err(error)?;
    }
    Ok(child)
}

/// [`spawn`], for a caller that can wait. On macOS, where children start one at a time, any number
/// may be asked for at the same moment: they start one after another, in the order in which they
/// were asked for, and hold no thread while they wait. One whose turn has not come after a minute,
/// since an earlier start hangs, is [`io::ErrorKind::TimedOut`] and starts nothing. Elsewhere this
/// is [`spawn`] alone.
///
/// Dropping the future before its turn starts nothing. On macOS it needs the runtime's time, too.
#[cfg_attr(
    not(target_os = "macos"),
    expect(
        clippy::unused_async,
        reason = "nothing waits where children start side by side, or on a thread made for it"
    )
)]
pub async fn spawn_in_turn(spec: &ChildSpec) -> Result<Child, SupervisorError> {
    // Kept until the child has started.
    #[cfg(target_os = "macos")]
    let _next = {
        use crate::ipc::macos::{LINE_WITHIN, in_line};
        in_line(LINE_WITHIN).await.map_err(|source| failed(spec, source))?
    };
    spawn(spec)
}

/// The error of a start of `spec` that failed.
fn failed(spec: &ChildSpec, source: io::Error) -> SupervisorError {
    SupervisorError::Spawn { program: spec.program.display().to_string(), source }
}

/// Enters `inner`, just spawned and not yet reaped, in `spec`'s registry when it names one, as
/// the leader of its job. The child already runs, so what it starts before it is entered is
/// unknown to a caller check, not outside. When the kernel does not say which process it is,
/// its group is killed.
#[cfg(target_os = "macos")]
fn enter(
    spec: &ChildSpec,
    inner: &mut dyn ChildWrapper,
) -> io::Result<Option<crate::ipc::JobEntry>> {
    let Some(jobs) = &spec.jobs else { return Ok(None) };
    let id = inner.id().ok_or_else(|| io::Error::other("the child was reaped at once"));
    match id.and_then(crate::ipc::macos::Leader::of) {
        Ok(leader) => Ok(Some(jobs.enter(spec.job_key, leader))),
        Err(error) => {
            let _ignored = inner.start_kill();
            Err(error)
        }
    }
}

/// An error unless a tokio runtime is entered here: without one, tokio's spawn of the
/// forwarding task would panic, on Windows after the child had started.
fn runtime_here() -> io::Result<()> {
    tokio::runtime::Handle::try_current().map(drop).map_err(io::Error::other)
}

#[cfg(windows)]
fn wrap_platform(wrap: &mut CommandWrap, class: ChildClass) {
    use process_wrap::tokio::CreationFlags;
    use windows::Win32::System::Threading::{
        BELOW_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW, CREATE_SUSPENDED,
    };

    // Suspended until `spawn` has put it in its job (the `job` module resumes it).
    let flags = match class {
        ChildClass::ClaudeSession => {
            CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS | CREATE_SUSPENDED
        }
        ChildClass::Sidecar | ChildClass::Tool => CREATE_NO_WINDOW | CREATE_SUSPENDED,
    };
    wrap.wrap(CreationFlags(flags));
}

/// On Linux a Claude session runs this many nice steps below the core (at most at 19), the
/// counterpart of Windows' `BELOW_NORMAL_PRIORITY_CLASS`. Its builds yield to the voice loop
/// only where both share a CPU cgroup and no autogroup splits them (see the module doc).
#[cfg(target_os = "linux")]
pub(crate) const CLAUDE_SESSION_NICER_BY: i32 = 10;

#[cfg(target_os = "linux")]
fn wrap_platform(wrap: &mut CommandWrap, class: ChildClass) {
    let lowered = match class {
        ChildClass::ClaudeSession => {
            crate::ffi::Lowered { nicer_by: CLAUDE_SESSION_NICER_BY, idle_io: true }
        }
        ChildClass::Sidecar | ChildClass::Tool => crate::ffi::Lowered::NONE,
    };
    crate::ffi::own_session_killed_with_parent(wrap.command_mut().as_std_mut(), lowered);
}

/// On macOS the child leads a session of its own, and so its own process group, with no
/// controlling terminal; [`OwnSession`] kills that group as `ProcessGroup` would.
#[cfg(target_os = "macos")]
fn wrap_platform(wrap: &mut CommandWrap, _class: ChildClass) {
    wrap.wrap(OwnSession);
}

#[cfg(all(unix, not(any(target_os = "linux", target_os = "macos"))))]
fn wrap_platform(wrap: &mut CommandWrap, _class: ChildClass) {
    wrap.wrap(process_wrap::tokio::ProcessGroup::leader());
}

/// Starts the child in a session of its own with a `setsid` between fork and exec, in place of
/// `ProcessGroup::leader`'s `setpgid`: std makes that call before the `setsid`, which then fails,
/// since a group's leader cannot start a session. The child wrapper is `ProcessGroup`'s, which
/// signals and reaps by the group whose id is the child's, as a session leader's group is.
#[cfg(target_os = "macos")]
#[derive(Debug, Clone, Copy)]
struct OwnSession;

#[cfg(target_os = "macos")]
impl process_wrap::tokio::CommandWrapper for OwnSession {
    fn pre_spawn(
        &mut self,
        command: &mut tokio::process::Command,
        _core: &CommandWrap,
    ) -> io::Result<()> {
        crate::ffi::own_session(command.as_std_mut());
        Ok(())
    }

    fn wrap_child(
        &mut self,
        child: Box<dyn ChildWrapper>,
        core: &CommandWrap,
    ) -> io::Result<Box<dyn ChildWrapper>> {
        process_wrap::tokio::CommandWrapper::wrap_child(
            &mut process_wrap::tokio::ProcessGroup::leader(),
            child,
            core,
        )
    }
}

/// Kills what runs below the child and the whole group while the child is unreaped (tokio then
/// kills and reaps the leader), holding the thread as [`Child::start_kill`] does; after a reap
/// there is nothing left to signal.
#[cfg(target_os = "linux")]
impl Drop for Child {
    fn drop(&mut self) {
        let _ignored = self.inner.start_kill();
    }
}

/// Kills the whole group while the child is unreaped; tokio's orphan queue reaps the leader.
/// After a reap nothing is signalled: the group's id may have been reused.
#[cfg(all(unix, not(target_os = "linux")))]
impl Drop for Child {
    fn drop(&mut self) {
        let _ignored = self.start_kill();
    }
}

impl Child {
    /// The child's process id, while it runs.
    #[must_use]
    pub fn id(&self) -> Option<u32> {
        if self.exited { None } else { self.inner.id() }
    }

    /// Its stdin, the first time it is asked for.
    pub fn take_stdin(&mut self) -> Option<ChildStdin> {
        self.inner.stdin().take()
    }

    /// Its stdout, the first time it is asked for.
    pub fn take_stdout(&mut self) -> Option<ChildStdout> {
        self.inner.stdout().take()
    }

    /// Its stderr as a raw pipe, the first time it is asked for, when the spec asked for
    /// [`ChildSpec::raw_stderr`] and [`Self::forward_stderr`] has not forwarded it since.
    /// Otherwise `None`: [`spawn`] forwards it. The caller must read the pipe to its end, or a
    /// child that fills it blocks.
    pub fn take_stderr(&mut self) -> Option<ChildStderr> {
        self.inner.stderr().take()
    }

    /// The task that forwards stderr into tracing, one `child.stderr` event per line, until the
    /// pipe closes, the first time it is asked for: await it to know every line was logged.
    /// [`spawn`] starts it; for a [`ChildSpec::raw_stderr`] child whose pipe nobody took, this
    /// starts it. `None` once the task or the pipe has been handed over, outside a tokio
    /// runtime (the pipe stays), or on Windows when no thread could start to read the pipe
    /// (which is then closed); dropping the handle leaves the forwarding running.
    ///
    /// The line goes in the `pii.line` field: a Claude session's stderr can quote paths, file
    /// names and prompt text, and a sidecar's panic message can quote anything, so the log
    /// files keep only its length and keyed hash while the flight recorder and the console
    /// keep the text.
    ///
    /// Lines are read as bytes and decoded lossily, so a tool writing in the ANSI code page
    /// does not stop the forwarding (which would leave the child writing into a closed pipe);
    /// at most [`MAX_STDERR_LINE`] bytes of a line are kept, so a child that writes megabytes
    /// without a newline costs no more memory than one line. Only the end of the stream or a
    /// read error ends it.
    pub fn forward_stderr(&mut self) -> Option<JoinHandle<()>> {
        self.stderr_forwarding.take().or_else(|| self.start_forwarding().ok().flatten())
    }

    /// Takes the stderr pipe, if it is still here, and starts forwarding it (`stderr`).
    fn start_forwarding(&mut self) -> io::Result<Option<JoinHandle<()>>> {
        runtime_here()?;
        let Some(pipe) = self.inner.stderr().take() else {
            return Ok(None);
        };
        stderr::forward(self.name, pipe).map(Some)
    }

    /// Starts killing the child and everything it started (its Job Object, or its process
    /// group); [`Self::wait`] reaps it. On Linux, once the child is reaped it does nothing:
    /// its group was killed before the reap. On other Unix systems, once a wait has seen the
    /// exit it does nothing either, and what is left of the group runs on.
    ///
    /// On Linux, while the child runs, everything below it in any group, up to 256 processes with
    /// the child, is stopped and killed first, on the calling thread: about a millisecond for a
    /// few processes, about 100 ms at the very most (see the module doc). Once the child has exited, only its group is left to kill.
    pub fn start_kill(&mut self) -> io::Result<()> {
        #[cfg(all(unix, not(target_os = "linux")))]
        if self.exited {
            return Ok(());
        }
        #[cfg(windows)]
        return self.job.kill();
        #[cfg(not(windows))]
        self.inner.start_kill()
    }

    /// Resolves once the child's job reaches its [`ChildSpec::job_memory_limit_mb`], and
    /// never for a child with no limit, or where the OS does not apply one yet. Windows does
    /// not guarantee the job message behind it, so it is a report, not a promise. It holds
    /// nothing of the [`Child`], so a caller can await it beside [`Self::wait`].
    #[cfg_attr(
        not(windows),
        expect(clippy::unused_self, reason = "only Windows applies a job memory limit yet")
    )]
    pub fn memory_limit_hit(&self) -> std::pin::Pin<Box<dyn Future<Output = ()> + Send>> {
        #[cfg(windows)]
        return self.job.memory_limit_hit();
        #[cfg(not(windows))]
        Box::pin(std::future::pending())
    }

    /// Waits for the child (and, on Windows, every process in its job) to exit. On Linux it
    /// kills what is left of the child's process group once the child has exited, then reaps
    /// it. What the child started outside the group and left behind runs on. The stderr task can
    /// still be logging the last lines: await the task [`Self::forward_stderr`] hands over to
    /// know they are in.
    pub async fn wait(&mut self) -> io::Result<ExitStatus> {
        let status = self.inner.wait().await?;
        #[cfg(windows)]
        self.job.emptied().await;
        self.exited = true;
        tracing::info!(name: names::CHILD_EXITED, child = self.name, code = status.code());
        Ok(status)
    }

    /// The exit status, if it has exited. On Linux the call that first sees the exit kills
    /// what is left of the group and has tokio reap the child. On every OS [`Self::id`] is
    /// `None` from then on.
    pub fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        let status = self.inner.try_wait()?;
        self.exited |= status.is_some();
        Ok(status)
    }
}
