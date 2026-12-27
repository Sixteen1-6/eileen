# Where an agent works, and what becomes of its work

`amend/mesh-folders`, 2026-12-25, for WP12's stage S2 and for the coding jobs of `eileen run`, before the
code. New decision D111. The plan let a coding job work in place behind a snapshot, or in a worktree, and
said nothing of an agent that works where nobody sits. [WP12-mesh.md](../wp/WP12-mesh.md#prior-art) has
the projects that were read and what trying git showed.

- **Section 2.5, "Work folders"**, is new: which folder may be named, that an agent started from another
  computer gets a copy of a repository, and the checkout itself or a folder without git only after the user's
  yes, what a copy lacks and what it shares, how states are kept and undone, who says what came of the work,
  and how a copy is cleared and comes back.
- **The snapshot changes.** It was `git stash create`, kept as a ref in the user's repository, and "undo
  that" was to restore exactly what was there. That would have taken back what the user had changed since.
  Now the state of the files lies in a git store of Eileen's own, and an undo in the user's checkout takes back
  only what the job's file tools wrote, call by call, as long as a file is still as that call left it.
- **Clearing a worktree is tier 1**, where it was tier 2 and asked. All that is new in it is kept for 90 days
  first, and a request brings it back. The example "keep agent two's fix" and `jobs_control` in section
  3.3.9 follow.
- **A repository's `AGENTS.md` and `CLAUDE.md`** no longer reach Claude through `--add-dir`. Eileen reads
  them herself for every vendor's CLI, as D110 has it for Codex. WP3's probe of that flag goes (section 6.5).
- **Section 2.12, "Git runs code too"**, says how Eileen's own git calls start no program that a repository
  names, now that git 2.54 reads hooks from the settings too; that the merge into the user's checkout runs no
  hook; which settings a worker's environment gets beside those it has; and that a question about a
  repository's hooks offers a second yes, which the user has to choose, for all of them until the job ends or
  one of them changes.
- **Section 2.15** has the new folder `folders\`, which only the user can read. What a cleared copy left there
  goes after 90 days, or before when the user deletes it. And `jobs.folder` may not be Eileen's program files,
  one of the system's own folders, `.codex` or `.grok` any more, nor lie on another computer's share, unless
  the home folder does too. The same check judges a folder that a job or a start names.
- **Section 3.3.18** says what the messages will carry, and section 6.13 what S2's agents get.

The types stay as they are until their code comes (`worktree` and `snapshot_ref` in `Job` and `SessionSpec`).
Contract change: none.
