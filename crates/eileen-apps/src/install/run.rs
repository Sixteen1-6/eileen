//! The steps of installing an approved MCP server from npm (BUILD.md section 2.5, "Accepting an
//! MCP server"), from its plan to its setting.
//!
//! Nothing here touches the disk or starts a program. [`begin`] gives the first [`Step`], the
//! runner does what it says and tells it how that went, which gives the next one. Node.js says
//! which platform it runs on. npm works out the tree, Eileen reads that lockfile and writes its own
//! ([`super::lock`]), and `npm ci` installs from it. Then npm's record of the folder has to have
//! every package, and the server's own `package.json` says which script starts it. Last, the server
//! is started as a session starts it, and asked for its tools ([`super::tools`]), once in each of
//! two ways: one that does not start, or has none, would be of no use to a session. A step is used
//! up when it is told, so none can be told twice, late or out of turn, and to drop one is to break
//! the install off.
//!
//! npm's exit code is not enough. On a full disk `npm ci` leaves files cut off and still ends as
//! if all was well, in every version from 7 to 12. It shows that in two other ways: a warning for
//! each file, and no record of the folder, which npm writes last.
//!
//! The runner gives each install a new, empty folder, never one that a setting names, and removes
//! it unless the install ends as done. The setting comes last. So a folder that no setting names
//! is what is left of an install that was broken off, and is removed when Eileen starts, unless
//! the settings could not be read then.

use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};

use eileen_contracts::config::McpServerConfig;
use eileen_contracts::core_io::Rung;
use eileen_contracts::jobs::{JobKind, ObservedSource};
use eileen_contracts::learn::PackageType;
use eileen_contracts::tools::apps::McpToolName;

use super::InstallPlan;
use super::failure::InstallFailure;
use super::lock::{
    LockRefusal, MAX_LOCK_BYTES, NpmInstall, RECORD, SkippedScripts, check_lock, ci_args,
};
use super::platform::{ASK, NODE, Platform};
use super::said::Said;
use super::tools::{Talk, Way};

/// How long Node.js may take to say which platform it runs on.
pub const PLATFORM_NS: u64 = 30_000_000_000;
/// How long npm may take to work out the tree, for which it only asks what each package needs.
pub const TREE_NS: u64 = 120_000_000_000;
/// How long it may take to download and unpack every package.
pub const PACKAGES_NS: u64 = 600_000_000_000;
/// How long the server may take to name its tools when it is started for the first time. A session
/// gives up on it sooner, after 30 s, but the first start on a computer is the slowest.
pub const FIRST_TALK_NS: u64 = 60_000_000_000;
/// How long it may take when it is started again and asked in the newest protocol. A session waits
/// about 3 s for an answer in that one.
pub const SECOND_TALK_NS: u64 = 10_000_000_000;
/// How much of a file is read: one byte more than it may have.
pub const MAX_READ_BYTES: usize = MAX_LOCK_BYTES + 1;
/// The longest answer read of Node.js. Three words and a line break fit in it.
const MAX_ANSWER_BYTES: usize = 128;
/// The two files that npm installs from. A package has one by the first name too.
const MANIFEST: &str = "package.json";
const LOCKFILE: &str = "package-lock.json";

/// What the user approved besides the package and its version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Approval {
    /// The job kinds whose sessions get the server.
    pub job_kinds: Vec<JobKind>,
    /// Its rung.
    pub rung: ServerRung,
    /// What its results count as: the web, unless the user chose otherwise (section 2.12).
    pub observes: ObservedSource,
}

/// The rungs that an approved server can have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerRung {
    /// It is for the app.
    AppMcp,
    /// It shows the structure of web pages, as Playwright MCP does.
    Dom,
}

impl From<ServerRung> for Rung {
    fn from(rung: ServerRung) -> Self {
        match rung {
            ServerRung::AppMcp => Self::AppMcp,
            ServerRung::Dom => Self::Dom,
        }
    }
}

/// A server that is installed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    /// What to write as `mcp.servers.<app>`.
    pub setting: McpServerConfig,
    /// The names of its tools, which [`super::tools::record`] puts into the file for them before
    /// the setting is written. Names that MCP does not allow are left out, so there can be none.
    pub tools: BTreeSet<McpToolName>,
    /// The packages whose install scripts did not run. Should a tool of its fail, that may be why.
    pub skipped: Vec<SkippedScripts>,
}

/// What the runner does next.
#[derive(Debug, PartialEq, Eq)]
#[must_use = "an install goes no further than its last step"]
pub enum Step {
    /// Run a command.
    Run(Run),
    /// Read a file.
    Read(Read),
    /// Write two files.
    Write(Write),
    /// Start the server and pass on what it is asked and what it says.
    Ask(Box<Ask>),
    /// The server is installed.
    Done(Box<Installed>),
    /// It is not: remove the folder and say the sentence.
    Failed(InstallFailure),
}

/// What is being installed.
#[derive(Debug, PartialEq, Eq)]
struct Approved {
    plan: InstallPlan,
    approval: Approval,
}

impl Approved {
    fn path(&self, file: &str) -> PathBuf {
        Path::new(&self.plan.folder).join(file)
    }
}

/// A command to run through the supervisor, in the install's folder, with the variables of
/// [`super::ENV`] and no others.
///
/// The program is looked for on `PATH`, as it is now and not as it was when Eileen started: the
/// user may have installed Node.js since. On Windows npm is a script, `npm.cmd`.
#[derive(Debug, PartialEq, Eq)]
pub struct Run {
    /// The program: `node` or `npm`.
    pub program: &'static str,
    /// Its arguments.
    pub args: Vec<String>,
    /// When to stop it and all that it started, counted from its start.
    pub time_ns: u64,
    approved: Box<Approved>,
    task: Task,
}

/// What a command does, with what it said of that so far.
#[derive(Debug, PartialEq, Eq)]
enum Task {
    /// Node.js says which platform it runs on.
    Platform(Vec<u8>),
    /// npm works out the tree for that one.
    Tree(Platform, Said),
    /// npm installs the packages of the tree.
    Packages(NpmInstall, Said),
}

/// How a command ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    /// It could not be started.
    NotStarted,
    /// It was stopped at its time limit.
    TimedOut,
    /// It ended before that, with this exit code, or without one when a signal ended it.
    Exited(Option<i32>),
}

/// A file to read, up to [`MAX_READ_BYTES`].
#[derive(Debug, PartialEq, Eq)]
pub struct Read {
    /// The file.
    pub path: PathBuf,
    approved: Box<Approved>,
    file: File,
}

/// What a file says.
#[derive(Debug, PartialEq, Eq)]
enum File {
    /// What npm would install on this platform.
    Lockfile(Platform),
    /// What npm did install of it.
    Record(NpmInstall),
    /// Which script starts the server.
    Manifest(NpmInstall),
}

/// Two files to write, in place of npm's own.
#[derive(Debug, PartialEq, Eq)]
pub struct Write {
    approved: Box<Approved>,
    /// What they say to install.
    tree: NpmInstall,
}

/// The installed server, to start and to stop again, through the supervisor and as a worker's
/// session starts it: with the variables that such a session has (BUILD.md section 2.12,
/// "Environments"), not those of [`super::ENV`]. Behind a proxy it needs that variable to ask for
/// its tools, and a server for Resolve may need the user's own `RESOLVE_SCRIPT_API`. A session
/// starts it in the folder of its job. Here there is none, so it gets the install's.
#[derive(Debug, PartialEq, Eq)]
pub struct Ask {
    /// What a session starts it with, the command and its arguments, and all else that the setting
    /// is to say.
    pub setting: McpServerConfig,
    /// What to write to its stdin first.
    pub first: String,
    /// When to stop it and all that it started, counted from its start.
    pub time_ns: u64,
    skipped: Vec<SkippedScripts>,
    talk: Talk,
    /// The tools that it named before, in the other way.
    named: Option<BTreeSet<McpToolName>>,
}

/// Begins to ask the server of a setting for its tools once more, for when the file with their names
/// was lost. The last step has the same setting. If it is [`Step::Failed`], the server stays as it
/// is, whatever the sentence says: its app may not be open.
pub fn ask(setting: McpServerConfig) -> Step {
    Ask::begin(Way::Older, setting, Vec::new(), None)
}

/// Begins to install what `plan` says, whose folder is there, new and empty.
pub fn begin(plan: InstallPlan, approval: Approval) -> Step {
    if plan.package_type != PackageType::Npm {
        return Step::Failed(InstallFailure::Pypi);
    }
    Step::Run(Run {
        program: NODE,
        args: ASK.map(str::to_owned).to_vec(),
        time_ns: PLATFORM_NS,
        approved: Box::new(Approved { plan, approval }),
        task: Task::Platform(Vec::new()),
    })
}

impl Run {
    /// The command wrote this to stdout next. npm says nothing there that counts.
    pub fn stdout(&mut self, bytes: &[u8]) {
        if let Task::Platform(answer) = &mut self.task {
            let room = (MAX_ANSWER_BYTES + 1).saturating_sub(answer.len());
            answer.extend(bytes.iter().take(room));
        }
    }

    /// The command wrote this to stderr next. It goes to the log too, which is to end somewhere,
    /// however much there is.
    pub fn stderr(&mut self, bytes: &[u8]) {
        match &mut self.task {
            Task::Platform(_) => {}
            Task::Tree(_, said) | Task::Packages(_, said) => said.hear(bytes),
        }
    }

    /// The command has ended, and so has all that it started, and all that it wrote was passed on.
    pub fn ended(self, how: Ended) -> Step {
        self.next(how).unwrap_or_else(Step::Failed)
    }

    fn next(self, how: Ended) -> Result<Step, InstallFailure> {
        let Self { approved, task, .. } = self;
        let npm = |said: Said| match how {
            Ended::NotStarted => Err(InstallFailure::NoNpm),
            Ended::TimedOut => Err(InstallFailure::TooSlow),
            Ended::Exited(code) => said.ended(code),
        };
        let (path, file) = match task {
            Task::Platform(answer) => {
                let platform = Some(&answer)
                    .filter(|answer| {
                        how == Ended::Exited(Some(0)) && answer.len() <= MAX_ANSWER_BYTES
                    })
                    .and_then(|answer| Platform::read(str::from_utf8(answer).ok()?))
                    .ok_or(InstallFailure::NoNode)?;
                return Ok(Step::Run(Self {
                    program: approved.plan.program,
                    args: approved.plan.args.clone(),
                    time_ns: TREE_NS,
                    approved,
                    task: Task::Tree(platform, Said::default()),
                }));
            }
            Task::Tree(platform, said) => {
                // Nothing that npm unpacks here stays: only the lockfile counts, and it is read.
                let _left_out = npm(said)?;
                (approved.path(LOCKFILE), File::Lockfile(platform))
            }
            Task::Packages(tree, said) => {
                if npm(said)? {
                    return Err(InstallFailure::Incomplete);
                }
                (approved.path(RECORD), File::Record(tree))
            }
        };
        Ok(Step::Read(Read { path, approved, file }))
    }
}

impl Read {
    /// The file was read. `None` when it is not there, or cannot be read.
    pub fn done(self, data: Option<&[u8]>) -> Step {
        self.next(data).unwrap_or_else(Step::Failed)
    }

    fn next(self, data: Option<&[u8]>) -> Result<Step, InstallFailure> {
        let approved = self.approved;
        match self.file {
            File::Lockfile(platform) => {
                let lock = data.ok_or(LockRefusal::Unreadable)?;
                let InstallPlan { identifier, version, folder, .. } = &approved.plan;
                let tree = check_lock(lock, identifier, version, folder, &platform)?;
                Ok(Step::Write(Write { approved, tree }))
            }
            File::Record(tree) => {
                data.filter(|record| tree.is_there(record)).ok_or(InstallFailure::Incomplete)?;
                let path = tree.own.join(MANIFEST);
                Ok(Step::Read(Self { path, approved, file: File::Manifest(tree) }))
            }
            File::Manifest(tree) => {
                let manifest = data.ok_or(InstallFailure::Incomplete)?;
                let script = tree.script(manifest).ok_or(LockRefusal::NoEntryPoint)?;
                let setting = setting(*approved, tree.digest, &script);
                Ok(Ask::begin(Way::Older, setting, tree.skipped, None))
            }
        }
    }
}

impl Write {
    /// The files, each with what goes into it.
    #[must_use]
    pub fn files(&self) -> [(PathBuf, &str); 2] {
        [
            (self.approved.path(MANIFEST), &self.tree.manifest),
            (self.approved.path(LOCKFILE), &self.tree.lockfile),
        ]
    }

    /// Both files are written, or one could not be.
    pub fn done(self, written: Result<(), io::ErrorKind>) -> Step {
        if let Err(error) = written {
            return Step::Failed(InstallFailure::of_write(error));
        }
        let plan = &self.approved.plan;
        Step::Run(Run {
            program: plan.program,
            args: ci_args(&plan.folder),
            time_ns: PACKAGES_NS,
            approved: self.approved,
            task: Task::Packages(self.tree, Said::default()),
        })
    }
}

impl Ask {
    fn begin(
        way: Way,
        setting: McpServerConfig,
        skipped: Vec<SkippedScripts>,
        named: Option<BTreeSet<McpToolName>>,
    ) -> Step {
        let time_ns = match way {
            Way::Older => FIRST_TALK_NS,
            Way::Newest => SECOND_TALK_NS,
        };
        let (talk, first) = Talk::begin(way);
        Step::Ask(Box::new(Self { setting, first, time_ns, skipped, talk, named }))
    }

    /// The server wrote this to stdout next. Gives what to write back, which can be nothing. `None`
    /// is the end: the runner closes the server's stdin, and stops it if it goes on for 2 s more.
    ///
    /// It goes to the log too, as what the server writes to stderr does, and that is to end
    /// somewhere: a server that does not work says why in one of the two.
    pub fn stdout(&mut self, bytes: &[u8]) -> Option<String> {
        self.talk.hear(bytes)
    }

    /// The server has ended, and so has all that it started, and all that it wrote to stdout was
    /// passed on.
    pub fn ended(self, how: Ended) -> Step {
        let Self { setting, skipped, talk, mut named, .. } = self;
        let way = talk.way();
        if let Some(tools) = talk.end() {
            named.get_or_insert_default().extend(tools);
        }
        match (way, named) {
            (Way::Older, named) => Self::begin(Way::Newest, setting, skipped, named),
            (Way::Newest, Some(tools)) => {
                Step::Done(Box::new(Installed { setting, tools, skipped }))
            }
            (Way::Newest, None) => Step::Failed(if how == Ended::NotStarted {
                InstallFailure::NoNode
            } else if skipped.is_empty() {
                InstallFailure::NoTools
            } else {
                InstallFailure::NeedsScripts
            }),
        }
    }
}

/// What the setting is to say of a server that starts with `script`.
fn setting(approved: Approved, digest: String, script: &Path) -> McpServerConfig {
    let Approved { plan, approval } = approved;
    let mut job_kinds = approval.job_kinds;
    job_kinds.sort_unstable();
    job_kinds.dedup();
    McpServerConfig {
        registry_id: plan.registry_id,
        package_type: plan.package_type,
        version: plan.version,
        command: NODE.to_owned(),
        args: vec![script.to_string_lossy().into_owned()],
        digest,
        job_kinds,
        rung: approval.rung.into(),
        observes: approval.observes,
    }
}

#[cfg(test)]
mod tests;
