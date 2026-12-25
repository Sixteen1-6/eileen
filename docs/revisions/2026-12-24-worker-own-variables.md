# The user's settings change no line of a worker

`amend/worker-own-variables`, 2026-12-24. Section 2.12 lets some shell commands of a worker run
without asking, each with the options that it names. The user's own environment could give such a
line another meaning: with `CDPATH` a `cd Documents` goes to the one in the home folder, with
`RIPGREP_CONFIG_PATH` or `GREP_OPTIONS` a search follows links or reads whole folders, and with
`GIT_DIR` git uses another repository than the one that the runtime finds. The denylist of a
worker's environment now removes these, `GIT_EXTERNAL_DIFF`, the variables that name the place of a
repository's branches and contents, and what git counts as one repository's own. Every worker also
gets `CLAUDE_CODE_DISABLE_IN_PROCESS_SHELL_READS=1`, so that on Windows the CLI answers no reading
command itself, but in the shell that Eileen read it for. A CLI older than 2.1.333 does not know
that switch, so on Windows every shell command is asked there.
Contract change: none.
