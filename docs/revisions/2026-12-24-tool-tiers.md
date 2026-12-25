# What a worker's tool call is, and the commands that are known

`amend/tool-tiers`, 2026-12-24, for acceptance 6 of WP1. The rule of section 2.12 now exists as
`eileen_core::tiers::claude_tool_tier`. Building it changed three things there:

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

Acceptance 6 in section 6.3 now says that after taint `git diff` in the job's own repository stays
tier 0 when that has no hook.
