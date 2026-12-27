# Settings that start programs

`amend/settings-paths`, 2026-12-25, for acceptance 10 of WP2. Section 2.12 let a worker write every
file in the job's folder without a question but for git's own. Some of them are read by another
program the next time the user opens the folder, and it starts what they name: a project's
`.codex/config.toml` starts its MCP servers in every repository that the user trusts, a task in
`.vscode/tasks.json` may run when the folder opens, `.claude/settings.json` has hooks. That happens
in a session of the user's own, so no hook of Eileen's sees it.

- There is a new path class, `ProgramSettings`, between `SkillSnapshot` and `JobFolder` in the
  order: a path in the job's folders with a name from which a program starts by itself later. To
  read it is tier 0, as before. To write it is tier 2 and by hand, like what git keeps for itself.
- "Settings that start programs" says what is on the list, what is not and why, and that it is a
  list and no proof.
- The names stand in `eileen_runtime::paths` alone, each with its reason, and with a test for each.
  The list began with the "protected paths" of the claude CLI. For each name it was looked up, in
  the code or the documentation of the program that reads it, whether anything starts without a
  question about what has changed. Some names of the CLI's went that way, and those of other agents,
  editors and hook managers came in.
- Two sentences of "Git runs code too" go with it. The usual names for a folder of hooks among the
  files, `.githooks` and `.husky`, ask wherever they stand in the job's folders, also where nobody
  has put the folder that `core.hooksPath` names into `git_dirs`. And of the settings that git reads
  as the user's own once `HOME` leads to the job's folder, a `.gitconfig` is asked about when it is
  written, and a `git/config` is not.

Contract change: `PathClass` has one more value, `program_settings`.
