# A worker's command runs where it was judged

`amend/worker-shell-env`, 2026-12-24. Section 2.12 has the runtime look up each path of a worker's
call from the session's own folder. The claude CLI keeps the folder that a `cd` left for the calls
after it, so a later `cat x` could open another file than the one Eileen had judged. Every worker
now gets `CLAUDE_BASH_MAINTAIN_PROJECT_WORKING_DIR=1`, with which the CLI goes back after each
command. The section's git settings gain `diff.autoRefreshIndex=false` and `GIT_OPTIONAL_LOCKS=0`:
`git status` and `git diff`, which run without asking, no longer write the index as they end, and
so no longer run the repository's `post-index-change` hook. The section names the price: some forms
of `git diff` count a file as changed that was written again with the same contents.
Contract change: none.
