# What a worker's tool call is, and the commands that are known

`amend/tool-tiers`, 2026-12-24, for acceptance 6 of WP1. The rule of section 2.12 now exists as
`eileen_core::tiers::claude_tool_tier`. Building it changed these things there:

- "Shell commands" names every command that passes without a question. The list had nine that only
  look. A coding agent uses `head`, `sed -n`, `find`, `wc`, `sort` and `git show` just as often, so
  it would have been asked all day. It also says what keeps a long list safe: a command stands on it
  with the options it may have, and with any other it counts as unknown.
- "Git runs code too" names the git commands that run hooks: every one that changes something. The
  list had eight; `add`, `branch` and `stash` were missing (seen with git 2.54).
- The same paragraph now asks about a repository around the job's folder that is not the job's own,
  also before the job has read anything from outside: its history holds files that are not the
  job's.
- And it counts `switch`, `merge` and `stash` as the web for a job that has read both from outside
  and something private. With git-lfs in the user's own settings they download from a server that a
  file in the repository names, and ask it for names the job can choose (seen with git-lfs 3.8).
  With `GIT_LFS_SKIP_SMUDGE=1` in every worker's environment they ask nobody, and the question can
  go; that is for WP3 to add.
- `GitFact` has two new fields. `names_programs` says that the repository's own settings name, or
  may name, a program that git or git-lfs runs; after taint every git command there is asked, `git
  status` too. The usual filter of nbstripout is `python3 -m nbstripout`, and a worker can write an
  `nbstripout.py` into its folder (tried with git 2.54). `folder` says which of the folders a
  command may run in the fact is about, so that two facts about one folder no longer stand in for
  one about the other.

A fresh review of the rule then found what passed and should not have. It was tried in throwaway
repositories, and the section now says:

- `git diff HEAD:README keys/id` and `git blame keys/id` read a file through a link, and `git
  commit` with a path takes such a file into the repository. The first two have their paths looked
  up, the third is asked.
- `git stash pop` is asked: when there was nothing to stash before it, it takes one of the user's
  own stashes.
- `git checkout` is no known command any more. `git checkout a` goes to the branch `a` or throws
  away what was written into the file `a`, and its words do not say which. The agent is told to
  write `git switch`, which passes, or `git restore`, which is asked. The same for `cd x`, which can
  lead to another folder than `cd ./x` when the user has set `CDPATH`.
- A call with `run_in_background` is asked by hand. While it runs, later calls can change where its
  paths lead and what a build in it runs.
- Reading what git keeps for itself, such as `.git/config`, sets `private_read`: an address in it
  may hold a token.
- What nobody asks about stands there as known limits: programs that the user's own git settings
  name, a filter of a nested repository, and what a partial clone asks its own server.

A second look, tried the same way, found four more:

- `git grep x` opens the files of the folder, and a link can stand where git knows a folder: on a
  Mac's disk `git switch` leaves it there when the branch has both `Docs/a` and a link `docs`. Only
  what git has stored is searched without a question, with `--cached` or in a commit with a `--`
  behind it. For the rest the agent is told to write `rg`.
- `git diff /tmp/a keys` compares two files, one of them `keys/a`. As soon as one word leads out of
  the folder, every word is looked up.
- `git blame ':!keys/a'` takes that for a path, where `git diff` leaves the path out.
- `git merge --abort` is asked: it forgets how a conflict was settled, and no copy is left.

A last look found two more places where git opens a file by its name, behind a link too:

- `git add --renormalize` takes in every file git knows, so that option is no known one any more.
- `git diff` prints a file in conflict from the folder. Behind a `git merge` in one line it is asked
  now, as every path there is, and so are the paths behind `git pull`, `git clone`, `gh pr checkout`
  and `rsync`, for which a yes was enough before that says nothing of them. In a later call `git
  diff` still passes: the runtime has to give such a repository no fact, and that is to come.

`git switch`, `git merge` and `git stash apply` write over a file that git ignores here and the other
commit has. That is one of the known limits now.

Acceptance 6 in section 6.3 has these cases, and writes `cd ./sub` for `cd sub`.
