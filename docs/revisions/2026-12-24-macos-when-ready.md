# A draft waits for the macOS lane

`amend/macos-when-ready`, 2026-12-24, for sections 4.6 and 4b.3. GitHub runs at most five macOS jobs
at once for the account. With a draft open for each piece of work, pull requests and the merge queue
waited up to 17 minutes for one.

`ci.yml` now leaves `logic-macos` out on a draft that changes code, unless it has the label `macos`,
and that run ends with the check `draft-green`. `all-green` is then missing, so nothing merges on a
lane that was left out. Marking the pull request ready runs what has not passed on its commit yet.
The merge queue's drafts and `main` never wait, as before. CONTRIBUTING.md says how to use the
label.

Two sentences still said that there is no merge queue: one in section 4.6's table, which is gone,
and rule 14 of section 6.1. It now says what holds since Mergify's queue came: nobody brings a
branch up to date after each merge, only when it conflicts with `main` or needs what has merged
since.

Contract change: none.
