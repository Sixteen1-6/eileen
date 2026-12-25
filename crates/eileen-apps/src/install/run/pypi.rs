//! The steps of an install from `PyPI`, all of them uv's.
//!
//! uv says which Pythons there are. With the newest it works out which packages the server needs,
//! and where one of them has no file for that Python, with the next older one. Eileen reads the
//! list ([`super::super::uv`]) before any of the packages is installed. uv makes an environment in
//! the install's folder, as `uvx` and `pipx` do, installs the list there, and says which files the
//! server's own package has, so which program starts it.
//!
//! uv ends with an error when it left anything out, on a full disk too, so nothing is read again.
//! For the last answer it starts the environment's Python if its notes on that one are gone or out
//! of date, which a package can bring about. So code of the packages can run there, as it does at
//! each start of the server, which comes next.

use super::super::failure::{InstallFailure, Source};
use super::super::lock::LockRefusal;
use super::super::tools::Way;
use super::super::uv::{MAX_ANSWER_BYTES, PypiInstall, cause, check_list, program, pythons};
use super::super::{InstallPlan, PYPI_INDEX};
use super::{Approved, Ask, Ended, PACKAGES_NS, Run, Step, TREE_NS, Tree, Write, keep, setting};

/// The program.
const UV: &str = "uv";
/// What each of its commands is told: to go by no settings of the user's, which can name another
/// registry than `PyPI` and hold a token for it, and to download no Python.
const SWITCHES: [&str; 5] =
    ["--no-config", "--no-python-downloads", "--no-progress", "--color", "never"];
/// What the two are told that get packages: from `PyPI` alone, and none that is still to be built,
/// since that runs code of the package's.
const FROM: [&str; 4] = ["--index-url", PYPI_INDEX, "--only-binary", ":all:"];
/// The list of packages, in the install's folder.
pub(super) const LIST: &str = "requirements.txt";
/// The environment's folder in there.
const ENVIRONMENT: &str = "env";

/// What uv is asked to do.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Task {
    /// To say which Pythons there are.
    Pythons,
    /// To work out the packages for this one.
    List {
        python: String,
        /// Those that are left to try.
        older: Vec<String>,
        /// Why the newest one did not do.
        why: Option<InstallFailure>,
    },
    /// To make an environment with this Python, for these packages.
    Environment(String, PypiInstall),
    /// To install them.
    Packages(PypiInstall),
    /// To say which files the server's own package has.
    Files(PypiInstall),
}

/// What uv wrote so far, up to one byte more of each than is read.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Heard {
    pub(super) stdout: Vec<u8>,
    pub(super) stderr: Vec<u8>,
}

impl Heard {
    pub(super) fn stdout(&mut self, bytes: &[u8]) {
        keep(&mut self.stdout, bytes, MAX_ANSWER_BYTES);
    }

    pub(super) fn stderr(&mut self, bytes: &[u8]) {
        keep(&mut self.stderr, bytes, MAX_ANSWER_BYTES);
    }
}

impl Task {
    /// The command for it. Its paths are from the install's folder, where it runs.
    pub(super) fn run(self, approved: Box<Approved>) -> Step {
        let InstallPlan { identifier, version, .. } = &approved.plan;
        let (mut stdin, mut time_ns) = (String::new(), TREE_NS);
        let args = match &self {
            Self::Pythons => vec!["python", "list", "--only-installed", "--output-format", "json"],
            Self::List { python, .. } => {
                stdin = format!("{identifier}=={version}\n");
                let how = ["--generate-hashes", "--no-header", "--no-annotate", "-"];
                [&["pip", "compile", "--python", python][..], &FROM, &how].concat()
            }
            Self::Environment(python, _) => {
                vec!["venv", "--no-project", "--python", python, ENVIRONMENT]
            }
            Self::Packages(_) => {
                time_ns = PACKAGES_NS;
                // Copies, since a file that is shared with uv's cache changes when that one does.
                let how = ["--require-hashes", "--link-mode", "copy", "-r", LIST];
                [&["pip", "install", "--python", ENVIRONMENT][..], &FROM, &how].concat()
            }
            Self::Files(_) => vec!["pip", "show", "--files", "--python", ENVIRONMENT, identifier],
        };
        let args = SWITCHES.iter().chain(&args).map(|arg| (*arg).to_owned()).collect();
        let task = super::Task::Uv(self, Heard::default());
        Step::Run(Run { program: UV, args, stdin, time_ns, approved, task })
    }

    /// What comes after it.
    pub(super) fn next(
        self,
        approved: Box<Approved>,
        heard: &Heard,
        how: Ended,
    ) -> Result<Step, InstallFailure> {
        let said = match how {
            Ended::NotStarted => Err(InstallFailure::NoUv),
            Ended::TimedOut => Err(InstallFailure::TooSlow(Source::Pypi)),
            Ended::Exited(Some(0)) => Ok(&*heard.stdout),
            Ended::Exited(_) => Err(cause(&heard.stderr)),
        };
        let InstallPlan { identifier, version, .. } = &approved.plan;
        Ok(match self {
            Self::Pythons => {
                let mut older = match said {
                    // It writes to its cache first.
                    Err(why @ (InstallFailure::DiskFull | InstallFailure::NotAllowed)) => {
                        return Err(why);
                    }
                    said => said.ok().and_then(pythons).ok_or(InstallFailure::NoUv)?,
                };
                let python = older.pop().ok_or(InstallFailure::NoPython)?;
                Self::List { python, older, why: None }.run(approved)
            }
            Self::List { python, mut older, why } => match said {
                Ok(list) => {
                    let list = check_list(list, identifier, version)?;
                    Step::Write(Write { approved, tree: Tree::Pypi(python, list) })
                }
                Err(failure @ (InstallFailure::NoFit | InstallFailure::NeedsBuilding)) => {
                    let why = why.unwrap_or(failure);
                    let Some(python) = older.pop() else { return Err(why) };
                    Self::List { python, older, why: Some(why) }.run(approved)
                }
                Err(failure) => return Err(failure),
            },
            Self::Environment(_, list) => said.map(|_| Self::Packages(list).run(approved))?,
            Self::Packages(list) => said.map(|_| Self::Files(list).run(approved))?,
            Self::Files(list) => {
                let program = program(said?, identifier).ok_or(LockRefusal::NoEntryPoint)?;
                let mut command = approved.path(ENVIRONMENT);
                command.extend(program.split('/'));
                let command = command.to_string_lossy().into_owned();
                let setting = setting(*approved, list.digest, command, Vec::new());
                Ask::begin(Way::Older, setting, Vec::new(), None)
            }
        })
    }
}
