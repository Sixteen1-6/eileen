# What a worker's tool call is, and the commands that are known

`amend/tool-tiers`, 2026-12-24, for acceptance 6 of WP1. The rule of section 2.12 now exists as
`eileen_core::tiers::claude_tool_tier`. Building it changed four things there:

- "Shell commands" names every command that passes without a question. The list had nine that only
  look. A coding agent uses `head`, `sed -n`, `find`, `wc`, `sort` and `git show` just as often, so
  it would have been asked all day. It also says what keeps a long list safe: a command stands on it
  with the options it may have, and with any other it counts as unknown.
- "Git runs code too" names the git commands that run hooks: every one that changes something, and
  `git status` and `git diff`, which run `post-index-change` when they refresh the index (seen with
  git 2.54). The list had eight; `add`, `branch`, `stash` and these two were missing. The two need
  no question once every worker's environment has `GIT_OPTIONAL_LOCKS=0` and
  `diff.autoRefreshIndex=false`, which is for WP3 to add.
- The same paragraph now asks about a repository around the job's folder that is not the job's own,
  also before the job has read anything from outside: its history holds files that are not the
  job's.
- And it counts `switch`, `checkout`, `merge` and `stash` as the web for a job that has read both
  from outside and something private. With git-lfs in the user's own settings they download from a
  server that a file in the repository names, and ask it for names the job can choose (seen with
  git-lfs 3.8). With `GIT_LFS_SKIP_SMUDGE=1` in every worker's environment they ask nobody, and the
  question can go; that is for WP3 too.
- `GitFact` has two new fields. `names_programs` says that the repository's own settings name, or
  may name, a program that git runs while it reads or writes files; after taint every git command
  there is asked, `git status` too. The usual filter of nbstripout is `python3 -m nbstripout`, and
  a worker can write an `nbstripout.py` into its folder (tried with git 2.54). `folder` says which
  of the folders a command may run in the fact is about, so that two facts about one folder no
  longer stand in for one about the other.

Acceptance 6 in section 6.3 now says that after taint `git diff` in the job's own repository stays
tier 0 when that has no hook.
