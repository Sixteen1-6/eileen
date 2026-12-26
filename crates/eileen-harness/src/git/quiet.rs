//! How every call to git starts: with everything off that a repository's settings could start.
//!
//! Git takes programs from its settings, and a repository brings settings of its own. One that came
//! in an archive, or whose settings an agent wrote, would run its programs through Eileen. So
//! [`Quiet`] alone starts git, and it asks git first which names the settings hold:
//!
//! - **Hooks.** `core.hooksPath` turns off the hook files, not the hooks that git takes from the
//!   settings since 2.54 (`hook.<name>.command`). Each of those is turned off by its name.
//! - **Filters** (`filter.<name>.clean`, `smudge` and `process`), Git LFS's too. Files that one of
//!   them changes come as git stores them.
//! - **Fetching.** A clone can lack contents (`git clone --filter`), which git then fetches by
//!   itself through what the settings name: a program for `ssh`, a proxy, a helper for passwords.
//!   No call of this module fetches. Git before 2.45 cannot be told so. There every protocol is
//!   forbidden but one called `none`, which git has no program for, and an alias of that name that
//!   the settings may hold is taken away.
//! - **Settings that count somewhere else.** `includeIf` can hold some for one working tree or one
//!   branch, so a new worktree is asked again before its files are written. And `git diff` and `git
//!   stash create` start `git status` in each submodule that is checked out, with the settings of
//!   that one, so each is asked too. One whose settings put its files elsewhere is refused, since
//!   there git would look for the submodules inside it.
//!
//! What else settings name (the driver of a diff or a merge, an editor, a pager, `gpg`) none of the
//! calls here starts: planted in a repository, none of it ran with git 2.54. Only a `git log` would
//! start the program that checks signatures (`log.showSignature`), so that is off for one to come.
//!
//! **Settings that hide files.** `git worktree remove` deletes what it takes for unchanged. So it
//! sees new files whatever `status.showUntrackedFiles` says, and looks at each time that the disk
//! has of a file whatever `core.ignoreStat`, `core.trustctime` and `core.checkStat` say. It leaves
//! out a list of ignored files that only the repository's settings name; the user's own list
//! counts, and so does `info/exclude`. And it tells `README` from `readme` where the disk does,
//! whatever `core.ignoreCase` says. A folder that stands for a submodule nobody checked out is
//! refused when there is something in it, of which git says nothing.
//!
//! Off is a filter for a removal too. A file that one of them changes is there as its program wrote
//! it, so once it has been written again git takes it for changed, and refuses the removal.
//!
//! The names come from `git config`, which starts nothing, and all settings go in through the
//! environment (`GIT_CONFIG_COUNT`): there a name may hold anything, while `-c` ends one at its
//! first `=`, and the submodules get them as well. A program that writes new settings between the
//! two runs as the user already.
//!
//! Prior art: git itself (git/git, tag v2.54.0: `hook.c`, `convert.c`, `submodule.c` and
//! `builtin/worktree.c`) says what it starts and where. Codex (openai/codex at f8cc658d4616,
//! `codex-rs/worktree/src`) makes a worktree without files, asks for the filters there and only
//! then writes them, which is the order here; hooks of the settings still run there, and so does a
//! filter whose name is empty. xum (coder/xum at 4e4957398f23, `src/node/utils/gitNoHooksEnv.ts`)
//! turns off both, but refuses each repository with an `includeIf` and misses a `[hook]` section
//! without a name. Neither asks a submodule the way git enters it, which shows the settings of one
//! that somebody else owns.

use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::Duration;

use eileen_supervisor::{Child, ChildClass, ChildSpec, SupervisorError, spawn};

use super::snapshot::place;
use super::{
    Answer, GIT_DEADLINE, Git, GitError, MAX_OUTPUT_BYTES, Read, SNAPSHOT_AUTHOR, TREE_DEADLINE,
    finish, succeeded,
};

/// The most submodules asked for the names in their settings, those inside another one included.
pub(super) const MAX_SUBMODULES: usize = 256;

/// A setting that means nothing to git. It comes back with the names when git takes settings from
/// its environment, and not from a git that would run what it was told to leave.
const PROBE: (&str, &str) = ("eileen.settings", "read");

/// The list of ignored files, as `git config` prints its key.
const IGNORED: &str = "core.excludesfile";

/// The setting by which git takes two spellings of a name for one.
const IGNORE_CASE: &str = "core.ignoreCase";

/// The settings asked for: [`PROBE`], every hook and filter, and [`IGNORED`].
const ASKED: &str = r"^(eileen|hook|filter)\.|^core\.excludesfile$";

/// What each call sets besides the folder of hooks and what turns off names. Microsoft's git starts
/// the program that `core.virtualFilesystem` names whenever it reads the index.
const ALWAYS: [(&str, &str); 12] = [
    PROBE,
    // What a git before 2.45 would run for `remote.<name>.url = none::x`. See `start`.
    ("alias.remote-none", ""),
    ("apply.ignoreWhitespace", "no"),
    ("apply.whitespace", "nowarn"),
    ("core.checkStat", "default"),
    // A git before 2.36 would take `false` for the name of a program.
    ("core.fsmonitor", ""),
    ("core.ignoreStat", "false"),
    ("core.trustctime", "true"),
    ("core.virtualFilesystem", ""),
    ("log.showSignature", "false"),
    ("status.showUntrackedFiles", "all"),
    ("submodule.recurse", "false"),
];

/// What turns off a hook, and what a filter: git runs no empty command, and a filter that is
/// required would fail without one.
const HOOK_OFF: &[(&str, &str)] = &[("enabled", "false")];
const FILTER_OFF: &[(&str, &str)] =
    &[("clean", ""), ("smudge", ""), ("process", ""), ("required", "false")];

/// The first argument of a call in a folder that git enters by itself. Git names the git directory
/// there too, and then reads its settings whoever owns them.
const AS_GIT_ENTERS: &str = "--git-dir=.git";

/// The same for a worktree that git is to remove. Git names the working tree as well there,
/// whatever `core.worktree` says.
pub(super) const AS_GIT_REMOVES: &[&str] = &[AS_GIT_ENTERS, "--work-tree=."];

/// Git with everything off that the settings name in the folders it was asked for.
#[derive(Debug)]
pub(super) struct Quiet<'a> {
    git: &'a Git,
    named: Named,
    /// The calls are about a folder in which the disk tells capitals from small letters.
    tells_case: bool,
}

/// What settings name.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Named {
    /// How the keys of each hook and filter begin: `hook.<name>.` or `filter.<name>.`.
    pub(super) sections: BTreeSet<String>,
    /// Where the repository names a list of ignored files, the one that the user's settings name;
    /// empty when they name none.
    pub(super) ignored: Option<String>,
}

impl Git {
    /// Git for calls in `folder`, with everything off that the settings name there.
    pub(super) async fn quiet(&self, folder: &Path) -> Result<Quiet<'_>, GitError> {
        self.hooks_ready().await?;
        let mut quiet = Quiet { git: self, named: Named::default(), tells_case: false };
        quiet.check_owner(folder).await?;
        quiet.named = quiet.ask(folder, &[]).await?;
        Ok(quiet)
    }
}

impl Git {
    /// The user's list of ignored files when no setting names one (`xdg_config_home` in git's
    /// `path.c`), or nothing. On Windows git takes the profile for the home when none is given.
    pub(super) fn default_list(&self) -> String {
        let value = |name: &str| {
            let of = self.env.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str());
            of.filter(|value| !value.is_empty())
        };
        let home = value("HOME").or_else(|| value("USERPROFILE").filter(|_| cfg!(windows)));
        let config = value("XDG_CONFIG_HOME").map(str::to_owned);
        let config = config.or_else(|| home.map(|home| format!("{home}/.config")));
        config.map(|config| format!("{config}/git/ignore")).unwrap_or_default()
    }
}

impl Quiet<'_> {
    /// Refuses a repository in which git does nothing, since another user owns it.
    async fn check_owner(&self, folder: &Path) -> Result<(), GitError> {
        let step = "rev-parse";
        let ask = ["-c", "safe.directory=*", "rev-parse", "--git-dir"];
        let answer =
            self.run(folder, step, &["rev-parse", "--git-dir"], None, GIT_DEADLINE).await?;
        if answer.code == Some(128) {
            // Without a repository both fail.
            let trusting = self.run(folder, step, &ask, None, GIT_DEADLINE).await?;
            if trusting.code == Some(0) {
                return Err(GitError::ForeignOwner);
            }
        }
        succeeded(step, &answer)
    }

    /// Turns off what the settings name in the worktree at `path` too, in which git looks for
    /// changes before it removes one.
    pub(super) async fn enter_worktree(&mut self, path: &Path) -> Result<(), GitError> {
        let named = self.ask(path, AS_GIT_REMOVES).await?;
        self.named.sections.extend(named.sections);
        // Only there does a list of ignored files matter.
        self.named.ignored = named.ignored;
        // The way in which `git init` finds out: each worktree has a `.git`.
        let other = tokio::fs::symlink_metadata(path.join(".GiT")).await;
        self.tells_case = other.is_err_and(|error| error.kind() == ErrorKind::NotFound);
        Ok(())
    }

    /// Git is to forget a worktree whose folder is gone. A setting can make it take one for it whose
    /// name differs in capitals alone, and delete that. Windows has one name for both, and git may
    /// know the folder by another spelling there.
    pub(super) const fn takes_names_as_they_are(&mut self) {
        self.tells_case = cfg!(unix);
    }

    /// Turns off what the settings of the submodules in `repo` name too, `links` being where the
    /// index has them, and of those inside them; at most `most` in all.
    pub(super) async fn enter_submodules(
        &mut self,
        repo: &Path,
        links: &[Vec<u8>],
        most: usize,
    ) -> Result<(), GitError> {
        let step = "ls-files";
        let mut asked = 0_usize;
        let mut folders = checked_out(repo, links).await?;
        while let Some(folder) = folders.pop() {
            asked = asked.saturating_add(1);
            if asked > most {
                return Err(GitError::TooManySubmodules);
            }
            let named = self.ask(&folder, &[AS_GIT_ENTERS]).await?;
            self.named.sections.extend(named.sections);
            self.check_place(&folder, &[AS_GIT_ENTERS]).await?;
            let list = [AS_GIT_ENTERS, "ls-files", "-v", "-s", "-z"];
            let answer = self.entries(&folder, step, &list, TREE_DEADLINE).await?;
            succeeded(step, &answer)?;
            if answer.stdout.cut {
                return Err(GitError::TooManySubmodules);
            }
            folders.extend(checked_out(&folder, &answer.stdout.links).await?);
        }
        Ok(())
    }

    /// Whether a filter that the settings name is one for a tracked file of `repo`.
    pub(super) async fn filtered(&self, repo: &Path) -> Result<bool, GitError> {
        if !self.named.sections.iter().any(|section| section.starts_with("filter.")) {
            return Ok(false);
        }
        // The files whose `filter` attribute has a value. A name with a dot in it cannot be asked
        // for this way.
        let some = [":(exclude,attr:!filter)", ":(exclude,attr:-filter)", ":(exclude,attr:filter)"];
        if self.any_filtered(repo, &some, &[]).await? {
            return Ok(true);
        }
        // Git takes the attributes from the working tree when it reads a file there, and from the
        // index when it writes one. They are the same unless one of the files that say so changed.
        let step = "diff-files";
        let list = ["diff-files", "--name-only", "-z"];
        // A submodule can have that name too, and git would start `git status` in it.
        let only = ["--ignore-submodules=all", "--", ":(glob)**/.gitattributes"];
        let args = [&list[..], &only].concat();
        let changed = self.run(repo, step, &args, None, TREE_DEADLINE).await?;
        succeeded(step, &changed)?;
        let is_same = !changed.stdout.cut && changed.stdout.bytes.is_empty();
        Ok(!is_same && self.any_filtered(repo, &[], &["--cached"]).await?)
    }

    /// Whether a filter that the settings name is one for a file that `git ls-files` lists for
    /// `paths`, by the attributes that `git check-attr` finds with `from`.
    async fn any_filtered(
        &self,
        repo: &Path,
        paths: &[&str],
        from: &[&str],
    ) -> Result<bool, GitError> {
        let step = "ls-files";
        let args = [&["ls-files", "-z", "--"], paths].concat();
        let files = self.run(repo, step, &args, None, TREE_DEADLINE).await?;
        succeeded(step, &files)?;
        if files.stdout.cut || files.stdout.bytes.is_empty() {
            return Ok(files.stdout.cut);
        }
        let step = "check-attr";
        let args = [&["check-attr"], from, &["-z", "--stdin", "filter"]].concat();
        let input = Some(files.stdout.bytes.as_slice());
        let values = self.run(repo, step, &args, input, TREE_DEADLINE).await?;
        succeeded(step, &values)?;
        // For each file its path, the word `filter` and the value, each ended by a NUL.
        let mut fields = values.stdout.bytes.split(|byte| *byte == 0).skip(2).step_by(3);
        let is_named = |value: &[u8]| {
            let section = format!("filter.{}.", String::from_utf8_lossy(value));
            self.named.sections.contains(&section)
        };
        Ok(values.stdout.cut || fields.any(is_named))
    }

    /// What the settings name in `folder`, asked with `first` before git's command.
    async fn ask(&self, folder: &Path, first: &[&str]) -> Result<Named, GitError> {
        let step = "config";
        let args = [first, &["config", "-z", "--show-scope", "--get-regexp", ASKED]].concat();
        let answer = self.run(folder, step, &args, None, GIT_DEADLINE).await?;
        match answer.code {
            Some(0) if !answer.stdout.cut => read_named(&answer.stdout.bytes),
            Some(0) => Err(GitError::Unexpected { step }),
            // It found nothing, so not the probe either, or it knows no scopes.
            Some(1 | 129) => Err(GitError::TooOld),
            code => Err(GitError::Failed { step, code }),
        }
    }

    /// Runs one git call in `folder` to its exit or its deadline, keeping up to
    /// [`MAX_OUTPUT_BYTES`] of its output.
    pub(super) async fn run<S: AsRef<OsStr>>(
        &self,
        folder: &Path,
        step: &'static str,
        args: &[S],
        input: Option<&[u8]>,
        deadline: Duration,
    ) -> Result<Answer, GitError> {
        let child = self.start(folder, args)?;
        finish(child, step, input, deadline, Read::Keep(MAX_OUTPUT_BYTES)).await
    }

    /// Runs one git call in `folder` that reads nothing and prints `ls-files -v -s -z` entries, to
    /// its exit or its deadline.
    pub(super) async fn entries<S: AsRef<OsStr>>(
        &self,
        folder: &Path,
        step: &'static str,
        args: &[S],
        deadline: Duration,
    ) -> Result<Answer, GitError> {
        let child = self.start(folder, args)?;
        finish(child, step, None, deadline, Read::Entries).await
    }

    /// Starts one git call in `folder`, with everything off that the module doc names and
    /// Eileen's name on any commit.
    fn start<S: AsRef<OsStr>>(&self, folder: &Path, args: &[S]) -> Result<Child, GitError> {
        let mut command: Vec<OsString> = vec!["-C".into(), folder.into()];
        command.extend(args.iter().map(|arg| arg.as_ref().to_owned()));
        let (name, email) = SNAPSHOT_AUTHOR;
        let spec = ChildSpec {
            env_clear: true,
            raw_stderr: true,
            ..ChildSpec::new("git", &self.git.exe)
                .args(command)
                .envs(self.git.env.iter().cloned())
                .envs(self.settings())
                .envs([
                    ("GIT_TERMINAL_PROMPT", "0"),
                    // Its answers are read, in no other language.
                    ("LC_ALL", "C"),
                    // Git knows the first since 2.45. Without it git starts to fetch, and the
                    // second leaves it only a protocol that nobody has a program for.
                    ("GIT_NO_LAZY_FETCH", "1"),
                    ("GIT_ALLOW_PROTOCOL", "none"),
                    ("GIT_AUTHOR_NAME", name),
                    ("GIT_AUTHOR_EMAIL", email),
                    ("GIT_COMMITTER_NAME", name),
                    ("GIT_COMMITTER_EMAIL", email),
                ])
                .class(ChildClass::Tool)
        };
        spawn(&spec).map_err(|SupervisorError::Spawn { source, .. }| GitError::Spawn {
            kind: source.kind(),
        })
    }

    /// The settings of a call, as the variables from which git takes them.
    fn settings(&self) -> Vec<(String, OsString)> {
        let mut settings: Vec<(String, OsString)> =
            vec![("core.hooksPath".to_owned(), self.git.hooks_off.clone().into())];
        settings.extend(ALWAYS.iter().map(|(key, value)| ((*key).to_owned(), value.into())));
        if let Some(list) = &self.named.ignored {
            let list = if list.is_empty() { self.git.default_list() } else { list.clone() };
            settings.push((IGNORED.to_owned(), list.into()));
        }
        if self.tells_case {
            settings.push((IGNORE_CASE.to_owned(), "false".into()));
        }
        for section in &self.named.sections {
            let off = if section.starts_with("hook.") { HOOK_OFF } else { FILTER_OFF };
            settings
                .extend(off.iter().map(|(key, value)| (format!("{section}{key}"), value.into())));
        }
        let mut variables =
            vec![("GIT_CONFIG_COUNT".to_owned(), settings.len().to_string().into())];
        for (at, (key, value)) in settings.into_iter().enumerate() {
            variables.push((format!("GIT_CONFIG_KEY_{at}"), key.into()));
            variables.push((format!("GIT_CONFIG_VALUE_{at}"), value));
        }
        variables
    }
}

/// Reads the answer to [`ASKED`]: for each setting the file it is from, as one word, a NUL, its
/// key, a line end and its value, if it has one, and a NUL.
pub(super) fn read_named(answer: &[u8]) -> Result<Named, GitError> {
    let unread = GitError::Unexpected { step: "config" };
    let fields: Vec<&[u8]> =
        answer.strip_suffix(b"\0").ok_or(unread)?.split(|byte| *byte == 0).collect();
    let mut named = Named::default();
    let (mut taken, mut repositorys, mut users) = (false, false, String::new());
    for pair in fields.chunks(2) {
        let [scope, setting] = pair else {
            return Err(unread);
        };
        let mut parts = setting.splitn(2, |byte| *byte == b'\n');
        let key = parts.next().and_then(|key| std::str::from_utf8(key).ok()).ok_or(unread)?;
        let value = parts.next().unwrap_or_default();
        let ours = *scope == b"command";
        if key == PROBE.0 {
            taken |= ours && value == PROBE.1.as_bytes();
        } else if key == IGNORED {
            if matches!(*scope, b"local" | b"worktree") {
                repositorys = true;
            } else if !ours {
                users = String::from_utf8_lossy(value).into_owned();
            }
        } else {
            let end = key.rfind('.').and_then(|dot| key.get(..=dot)).ok_or(unread)?;
            named.sections.insert(end.to_owned());
        }
    }
    named.ignored = repositorys.then_some(users);
    if taken { Ok(named) } else { Err(GitError::TooOld) }
}

/// The folders of those `links` in which a submodule is checked out.
async fn checked_out(repo: &Path, links: &[Vec<u8>]) -> Result<Vec<PathBuf>, GitError> {
    let mut folders = Vec::new();
    for link in links {
        let folder = place(repo, link).ok_or(GitError::Unexpected { step: "ls-files" })?;
        if tokio::fs::try_exists(folder.join(".git")).await.unwrap_or(true) {
            folders.push(folder);
        }
    }
    Ok(folders)
}
