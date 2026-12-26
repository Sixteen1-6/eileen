//! What git starts by itself in a repository (BUILD.md section 2.12, "Git runs code too"): its
//! hooks, and the programs that its settings name.
//!
//! **Hooks.** A repository has them when its `hooks` folder is a link or holds anything but a
//! `*.sample`, or when its settings may name some ([`HOOKS`]).
//!
//! **Programs.** Git reads and writes files through programs that settings name ([`PROGRAMS`]), and
//! whatever may be such a setting counts as one (`super::settings`). The program may be no more
//! than `python3 -m nbstripout`, which runs a `nbstripout.py` of the folder that git works in, so
//! whoever may write there chooses what it does. Let through is only what many people have there
//! and what looks for no code in that folder: the filter that git-lfs installs, in git-lfs's own
//! words ([`GIT_LFS`]), a credential helper by its bare name, `ssh` with a key, and `true` as the
//! driver of a merge, which keeps our side.
//!
//! **Microsoft's git** (microsoft/git), which its users of very large repositories have, starts
//! more while it only reads: a program at each read of the index (`core.virtualFilesystem`), one
//! that fetches what the repository lacks (`core.useGvfsHelper`), and three hooks
//! ([`WHILE_READING`]), so these count as programs. Read in its code at 4bb60960027d, not tried.
//!
//! **Submodules.** `git status` and `git diff` start `git status` in each submodule that is checked
//! out, with that submodule's settings (`is_submodule_modified` in `submodule.c`). So every git
//! directory below the repository's `modules` is looked at too.
//!
//! What cannot be read counts as naming both, and so do settings that are a link or too long. With
//! such settings a repository that has an index gets no fact at all: only they say how to read it
//! (`super::conflicts`).
//!
//! **Left out.** `core.fsmonitor`, which every worker's environment turns off, in submodules too
//! (from git 2.33 on). A pager, which git starts only in a terminal. `gpg` by its own name, which
//! git starts to sign (`commit.gpgSign`) and to check (`log.showSignature`). What git starts only
//! to fetch or to push and git-lfs never does (`core.gitProxy`, `remote.<name>.vcs`), but for a
//! partial clone, which fetches while git reads.
//!
//! And the repository's `.lfsconfig`, though a worker may write that file. git-lfs takes nothing
//! from it that names a program: the eight `safeKeys` of its `config/git_fetcher.go`,
//! `remote.<name>.lfsurl`, `lfs.<address>.access` and an extension's `priority`, while it drops the
//! `clean` and the `smudge` of one (git-lfs/git-lfs at 70ab27b7190e). What the file can change is
//! where git-lfs fetches from. That matters when git puts files in place, and the commands that do
//! (`git switch`, `merge` and `stash`) count as the web to the core.
//!
//! **Limits.** What the user set for all their repositories (`~/.gitconfig`, `GIT_SSH_COMMAND`) is
//! not looked at, though that too may name a program, or a folder of hooks, that is looked for in
//! the folder that git works in. Nor is git's index, and it alone says which repositories were
//! added with a `.git` folder of their own; their settings lie below that `.git`, where a worker
//! writes nothing without a yes by hand. The git directory of a submodule inside that of another
//! (`modules/a/b` in `modules/a`), which only an old git makes, is not found. And of a folder of
//! hooks that a setting names nobody looks up whether Microsoft's three are in it.
//!
//! Prior art: git itself (git/git at dec13ab65fd1) says what it starts, and each of [`PROGRAMS`]
//! was seen to start something with git 2.54 and git-lfs 3.8. gitoxide (GitoxideLabs/gitoxide at
//! 4ef6b6f18fa2, `gix/src/config/tree`) has a type for settings that name a program, whose list was
//! compared. git-lfs's words are those of its `lfs/attribute.go`. Codex (openai/codex at
//! f8cc658d4616, `codex-rs/tui/src/get_git_diff.rs`) guards the diff that it shows itself: it asks
//! git for the names of the filters, turns each off by the environment and leaves submodules out.
//! It can, since that command is its own. A worker's line runs as the worker wrote it, so here the
//! settings are looked at before, and not by git, which would act on them.

use std::iter;

use super::super::place::Unclear;
use super::super::strip_prefix_ignore_case;
use super::settings::holds_only;
use super::{Look, Repository};

/// The most names of a hooks folder read. Git's own samples are fourteen; a folder with this many
/// names counts as holding hooks.
pub(super) const MAX_HOOKS: usize = 64;

/// The most folders looked into for a repository and its submodules.
pub(super) const MAX_FOLDERS: usize = 256;

/// The settings that may name hooks, without the sections they stand in.
const HOOKS: [&str; 3] = [
    // `core`: a folder of hooks.
    "hooksPath",
    // `hook.<name>`: when a command runs, which git 2.54 takes for a hook.
    "event",
    // `include` and `includeIf.<condition>`: a file with more settings, which is not looked at.
    "path",
];

/// The settings with which git starts a program while it reads or writes files, without the
/// sections they stand in.
const PROGRAMS: [&str; 22] = [
    // `filter.<name>`, and `lfs.extension.<name>`, which git-lfs starts from its own.
    "clean",
    "smudge",
    "process",
    // `diff` and `diff.<name>`.
    "external",
    "command",
    "textconv",
    // `merge.<name>`.
    "driver",
    // As for hooks, and `lfs.customtransfer.<name>`, with which git-lfs fetches; `lfs` and
    // `lfs.<address>` say which of those.
    "path",
    "standaloneTransferAgent",
    // `gpg` and `gpg.<format>`, to sign a commit and to check its signature.
    "program",
    "defaultKeyCommand",
    // `core` and `sequence`: a commit with no message starts it, without a terminal too.
    "editor",
    // `gc`, which a commit or a merge starts now and then.
    "recentObjectsHook",
    // `core`, `core` and `credential`: what git-lfs fetches with, when git writes files.
    "sshCommand",
    "askPass",
    "helper",
    // `alias`: what git takes for the helper `x` is the alias `credential-x`, when there is one and
    // no such program.
    "credential",
    // `remote.<name>` and `extensions`: a partial clone, which fetches what it lacks while git
    // reads, with whatever its settings choose.
    "promisor",
    "partialCloneFilter",
    "partialClone",
    // `core`, both of Microsoft's git alone: what says which files are there, and what fetches.
    "virtualFilesystem",
    "useGvfsHelper",
];

/// The hooks that Microsoft's git runs with commands that only look, too.
const WHILE_READING: [&str; 3] = ["pre-command", "post-command", "read-object"];

/// The settings of git-lfs's own filter, as it writes them and as its earlier versions did.
const GIT_LFS: [(&str, &str); 10] = [
    ("clean", "git-lfs clean -- %f"),
    ("clean", "git-lfs clean %f"),
    ("smudge", "git-lfs smudge -- %f"),
    ("smudge", "git-lfs smudge %f"),
    ("smudge", "git-lfs smudge --skip -- %f"),
    ("smudge", "git-lfs smudge --skip %f"),
    ("process", "git-lfs filter-process"),
    ("process", "git-lfs filter-process --skip"),
    ("process", "git-lfs filter"),
    ("process", "git-lfs filter --skip"),
];

/// What git may start by itself when somebody uses a repository.
pub(super) struct Starts {
    /// Its hooks.
    pub(super) hooks: bool,
    /// Programs that its settings name, while git reads or writes files.
    pub(super) programs: bool,
}

impl Look<'_> {
    /// What git may start by itself in `found` and in its submodules.
    pub(super) fn starts(self, found: &Repository) -> Starts {
        self.looked_through(found).unwrap_or(Starts { hooks: true, programs: true })
    }

    fn looked_through(self, found: &Repository) -> Result<Starts, Unclear> {
        let mut starts = Starts { hooks: false, programs: false };
        let mut folders = vec![found.common_dir.clone(), found.git_dir.clone()];
        folders.dedup();
        let mut looked = 0;
        while let Some(folder) = folders.get(looked).cloned() {
            looked += 1;
            if self.repository(&folder, &found.work_tree)?.is_some() {
                self.look_at(&folder, &mut starts)?;
                // By its name here and not by where that leads, so that a link shows.
                if self.entry(&folder, "modules")?.is_some() {
                    folders.push(self.child(&folder, "modules"));
                }
            } else {
                // `modules`, or the beginning of a submodule's name, which may hold slashes.
                let names = self.files.names(&folder, MAX_FOLDERS).map_err(|_| Unclear)?;
                folders.extend(names.iter().map(|name| self.child(&folder, name)));
            }
            if folders.len() > MAX_FOLDERS {
                return Err(Unclear);
            }
        }
        Ok(starts)
    }

    /// Adds to `starts` what the git directory `dir` names itself.
    fn look_at(self, dir: &str, starts: &mut Starts) -> Result<(), Unclear> {
        if let Some(hooks) = self.entry(dir, "hooks")? {
            let names = self.files.names(&hooks.path, MAX_HOOKS).map_err(|_| Unclear)?;
            let samples = names.iter().all(|name| name.ends_with(".sample"));
            let more = names.len() >= MAX_HOOKS;
            starts.hooks |= hooks.linked || !samples || more;
            starts.programs |= more || names.iter().any(|name| runs_while_reading(name));
        }
        // Git reads the second only with `extensions.worktreeConfig`, which is not looked up.
        for name in ["config", "config.worktree"] {
            let settings = self.settings(dir, name)?;
            starts.hooks |= settings.named(&HOOKS).next().is_some();
            starts.programs |=
                settings.named(&PROGRAMS).any(|(name, value)| !is_let_through(name, value));
        }
        Ok(())
    }
}

/// Whether the hook `name` is one of [`WHILE_READING`], on Windows with an ending like `.exe`.
fn runs_while_reading(name: &str) -> bool {
    let mut endings = WHILE_READING.iter().filter_map(|hook| strip_prefix_ignore_case(name, hook));
    endings.any(|ending| ending != ".sample")
}

/// Whether the setting `name` with this `value` is a common one, whose program looks for no code in
/// the folder that git works in.
fn is_let_through(name: &[u8], value: &[u8]) -> bool {
    let is = |setting: &str| name.eq_ignore_ascii_case(setting.as_bytes());
    GIT_LFS.iter().any(|(setting, own)| is(setting) && value == own.as_bytes())
        // `store` or `cache --timeout=300`: git puts `git credential-` before it.
        || is("helper") && holds_only(value, b"- =")
        || is("sshCommand") && is_ssh_with_a_key(value)
        // What the book Pro Git gives for `merge=ours`.
        || is("driver") && value == b"true"
}

/// Whether `value` is `ssh`, told nothing but which key it takes.
fn is_ssh_with_a_key(value: &[u8]) -> bool {
    let blank = |byte: &u8| matches!(byte, b' ' | b'\t');
    let mut words = value.split(blank).filter(|word| !word.is_empty());
    let is_ssh = words.next() == Some(b"ssh".as_slice());
    let mut options = iter::from_fn(|| Some((words.next()?, words.next().unwrap_or_default())));
    is_ssh
        && options.all(|(option, value)| match option {
            b"-i" => !value.is_empty() && holds_only(value, b"~/._-:"),
            b"-F" => value == b"/dev/null",
            b"-o" => value == b"IdentitiesOnly=yes",
            _ => false,
        })
}
