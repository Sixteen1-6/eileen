# Settings that start programs, outside the job's folders

`amend/settings-outside`, 2026-12-25, for acceptance 10 of WP2, on top of
[2026-12-25-settings-paths.md](2026-12-25-settings-paths.md). Since that amendment a worker writes
`.vscode/tasks.json` or `.envrc` in the job's folder only with a yes by hand. A write to `~/.zshrc`,
which the next shell of the user's runs, was `Elsewhere` like any other file there: any yes would do,
a spoken one too. So the same kind of file was guarded less where it is the user's own.

- A path `Elsewhere` with a name from which a program may start by itself keeps its class and has a
  flag, `PathFact.program_settings`, as one with a `.git` component has. A write there is tier 2 and by
  hand. A call that only reads it is what it was; a command that Eileen does not know may write it.
- "Settings that start programs" says which names count there: those of the list, and a second one
  with what lies outside a project alone. That one is short because it takes whole folders: whatever
  begins with a dot, the folders where programs keep the user's settings on a Mac and on Windows, and
  the system's own. They cover more than such settings do, which costs no question, as every write
  outside the job's folders has one already.
- A path on another machine's share, which nothing opens, is classed by its name now. Until now it was
  `Elsewhere` whatever it was called, also where a credential folder of the session's lies on that
  share. One with a short name in it (`SSH~1`) is `Unknown`, unless it is refused already.

The hook that lets a file tool's call pass (`worker_policy`) reads the flag as well, so that a write
whose facts do not say passes no longer.

Contract change: `PathFact` has one more field, `program_settings`, and one that lacks it reads as
true.
