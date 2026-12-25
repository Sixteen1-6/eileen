# Where a session of the user's finds Eileen

`amend/session-shim`, 2026-12-24, for the tools a running Eileen gives the user's own Claude
sessions, a Mesh node's first (WP12). Section 3.3.9 says what `run\session.json` holds
(`SessionFile`, format 1: the owner pipe's name, the process ID of the Eileen that serves it, and
the token), who writes and removes it (on Windows only a run that serves the owner pipe under its
one name), and how `eileen-shim --role session --file <path>` reads it: again at each try,
trusting nothing in it, and taking no file to mean that Eileen is not running. Sections 2.5, 2.9
and 6.10 name the argument, which the plugin's `--notify` hooks get too, section 2.15 the file's
format, section 3.1 `ipc::read_at_most`, by which nothing put in the file's place holds a reader,
and section 4.7 the fuzz target `session_file`. The hello, the token's rules and the check of the
server do not change.
