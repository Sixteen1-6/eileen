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
- The repository of a submodule is the job's own too. Its git directory is
  `.git/modules/<name>` of the job's repository, where a worker changes no setting and no hook
  without a yes by hand, so `git -C sub status` is asked about no more often than `git status`.
  Hooks and programs are those that the submodule names itself, and one whose files, objects or
  branches are somewhere else gets no fact.
- The settings of a submodule count like those of the repository around it, because `git status` runs
  the filters that they name. That a repository has a submodule does not count. An alias
  `credential-<name>` counts as a program, `true` as a merge driver does not, and a hook may be named
  by `hook.<name>.event` or by an include too.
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
