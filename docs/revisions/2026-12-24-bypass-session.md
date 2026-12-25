# A worker's session goes into the CLI's own bypass and back

`amend/bypass-session`, 2026-12-24, for decision D109. Section 2.20 has a worker's session that
starts under the bypass mode enter the claude CLI's own bypass, and go back to `dontAsk` when the
mode ends. Section 2.5 now says what such a session starts with: every built-in tool but those that
start agents, go on in the background or move the session to another folder, the flag that allows
the CLI's bypass, and what its settings and its MCP config do differently. Section 3.3.8 says how a
session gets there and back, and what the caller hears of it. What counts is the mode that the CLI's
reply names. A session that was to go back and is not known to have done so is ended, so a caller
never takes one for a session in `dontAsk` that may still be in the bypass. Section 2.20 also names
three things it left out: no session has `--restricted` yet, none gets the CLI's worktree tools, and
the CLI denies some calls in its bypass too.

In every session the CLI's watch for changed mods is now off (`CLAUDE_CODE_PLUGIN_DIR_WATCH=0`,
section 2.5). In its bypass the CLI otherwise loads, with nobody asked, a mod that the agent writes
for its own session, and such code can answer after the guard, also when the mode has ended. That
apart, a session outside the mode starts with what it always did.

Contract change: `SessionSpec.bypass`, `WorkerCmd::SetBypass`, `WorkerEvent::Bypass` and
`WorkerRefusal::PermissionMode`, with the code that carries them out in the same pull request.
