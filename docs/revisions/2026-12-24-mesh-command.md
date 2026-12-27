# What the command eileen mesh needs of the shim and the supervisor

`amend/mesh-command`, 2026-12-24, for the command `eileen mesh` (WP12). `eileen mesh mcp` is only
another name for `eileen-shim --role session`, so `eileen-supervisor` gains `run_in_place`: the
shim takes the command's place, with its input, output and process ID (section 6.13), and rule 1
of section 2.1 says how Windows does without. In section 3.3.9 the shim tells a session of the
user's when to use Mesh's tools and what it means when there are none, since Claude Code and Codex
load a server's tools only when their model looks for them. Section 2.15 lists the folder `mesh\`
and section 3.5 the argument `--listen` of `serve` and `pair`. Nothing changes for the sessions
Eileen starts.
