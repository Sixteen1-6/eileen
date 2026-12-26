# What is looked up for a worker's shell line

`amend/shell-facts`, 2026-12-25, for acceptance 10 of WP2. The runtime now looks up where the paths
of a worker's shell line lead and which repository each of its git commands uses
(`eileen_runtime::paths::shell`). Building it added this to the plan:

- "Git runs code too" in section 2.12 says which repository gets no fact, so that the user is asked:
  one of which nobody can say for certain which one git uses, and one in the job's folders that has
  its files, its objects or its branches somewhere else. The second would show what is not the job's
  under a name that is: with `extensions.refStorage` git 2.54 lists the branches of another
  repository.
- It also says which one git finds and does not use, and why that counts: without a repository `git
  diff a keys` compares two files as `diff` does, and reads `a` in the folder that a link `keys`
  leads to. Git 2.54 does so where the repository belongs to another user (`safe.directory`), where
  it is a bare one and the environment says `safe.bareRepository=explicit`, as every worker's does,
  and below a folder of `GIT_CEILING_DIRECTORIES` or another disk's.
- A line can bring this about itself: after `mkdir objects refs && echo 'ref: x' > HEAD` git takes
  the folder for a bare repository. So a line that writes one of these names on the way to its
  repository has no fact, and "Shell commands" has every word of a `git diff` looked up when it has
  two or more, not only when one of them leads out of the folder. The second holds whatever git
  makes of a repository, in a version that nobody has seen yet too.
- Two things keep that from costing needless questions. For git a quoted pattern is no glob in a
  path position, since it opens nothing by `git diff main -- '*.rs'`, where no path of Windows has a
  `*` in it. And on Linux a name that nothing has is no short name of Windows': the `HEAD~1` of `git
  diff HEAD~1 a` could have been the job's `.git` on a disk that has such names.
- Nor has a repository a fact when a file in conflict is in a folder that a link leads to. `git diff`
  opens such a file by its name. On a disk that takes capitals and small letters for one name a merge
  can leave the link `keys` where git knows `KEYS/id`, and a plain `git diff` in a later call then
  printed the file outside, which nobody was asked about. The runtime reads the index for it, up to 64
  MB, and looks up the folders of at most 64 names; more than that is asked about.
- Section 3.4 called the `PathProbe` the only way in which the classification of a path reaches the OS.
  What stands in a repository's own files comes by a second one, for paths that the probe has settled.
- The repository of a submodule is the job's own too. Its git directory is
  `.git/modules/<name>` of the job's repository, where a worker changes no setting and no hook
  without a yes by hand, so `git -C sub status` is asked about no more often than `git status`.
  Hooks and programs are those that the submodule names itself, and one whose files, objects or
  branches are somewhere else gets no fact.
- The settings of a submodule count like those of the repository around it, because `git status` runs
  the filters that they name. That a repository has a submodule does not count. An alias
  `credential-<name>` counts as a program, `true` as a merge driver does not, and a hook may be named
  by `hook.<name>.event` or by an include too.
- `core.virtualFilesystem` and `core.useGvfsHelper` count as naming a program, and so do three hooks
  of the same git, Microsoft's (microsoft/git at 4bb60960027d, read and not tried). It starts the
  first at each read of the index, the second where an object is missing, and `pre-command` and
  `post-command` around every command, those that only look too.
- "Git runs code too" said that writes to a folder of hooks always ask. That was so of `.git/hooks`
  and not of the one that `core.hooksPath` names, which can lie among the job's files. So that
  folder is one of the `git_dirs` with which a job starts (section 3.3.8), and a write there is
  asked about like one to `.git/hooks`. Nobody fills `git_dirs` yet; until then it is a folder like
  others.
- A `.lfsconfig` no longer counts as naming a program. A worker may write that file, but git-lfs takes
  nothing from it that names one (`config/git_fetcher.go`, git-lfs/git-lfs at 70ab27b7190e): eight
  `lfs.` settings, `remote.<name>.lfsurl`, `lfs.<address>.access` and the priority of an extension.
  It says where git-lfs fetches from, and the commands with which it fetches, `git switch`, `merge`
  and `stash`, count as the web already. With it in the list every `git status` in a repository that
  has one was asked about after the job had read something from outside.
- One of the known limits there says why it is small: a filter of a nested repository that only git's
  index knows is named under that repository's `.git`, where every write needs the user's yes.
- "Shell commands" says three things of a path that the text alone does not show. A `..` after a name
  that nothing has yet is not followed: `mkdir -p ../.claude/skills/x/../../../job/y` makes a folder
  in the user's `.claude` on its way into the job's. The programs of Git Bash open `data.exe` or a
  link `data.lnk` for a `data` that nothing has, and a repository can bring along a link of that name
  to a file outside, or to another name that nothing has, where the same begins again. And to them
  the folder above the user's temporary one is Git's own.
- Section 4.7 and acceptance 9 of WP2 name the fuzz target `shell_facts`. A `.git` file, a `HEAD`, a
  `commondir` and git's settings are read before the user has said yes to anything, and a job can
  write some of them.
