# A draft waits for the macOS lane

`amend/macos-when-ready`, 2026-12-24, for sections 4.6 and 4b.3. GitHub runs at most five macOS jobs
at once for the account. With a draft open for each piece of work, every pull request and the merge
queue waited about a quarter of an hour for one.

`ci.yml` now leaves `logic-macos` out on a draft that changes code, unless it has the label `macos`,
and that run ends with the check `draft-green`. `all-green` is then missing, so nothing merges on a
lane that was left out. Marking the pull request ready runs what has not passed on its commit yet.
The merge queue's drafts and `main` run every lane, as before. CONTRIBUTING.md says how to use the
label.

Contract change: none.
