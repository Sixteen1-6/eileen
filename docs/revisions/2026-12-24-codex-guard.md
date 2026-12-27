# Codex is stopped by its own hook, which calls Eileen's guard

`amend/codex-guard`, 2026-12-24, for WP12's stage S3. Mesh is to start Codex on another computer
too, and nothing in the plan said yet how Eileen stops one of its calls before it runs. Codex's own
hook now does that: before every call it asks a tool of Eileen's, `guard`, which judges the call by
the rules that judge Claude's.

- Section 3.3.8 has a block on the Codex driver: the guard and how long it waits, what Codex asks by
  itself, the second look at whatever starts, its sandbox, the settings of a session, which Codex
  counts and the trial it has to pass on each computer. It says how a session makes sure that the
  hook and its other settings hold, what a command gets of the environment, why a project's own
  Codex settings count for nothing there, and how a repository's `AGENTS.md` still reaches the
  model. The table's column on Codex follows it. Steering interrupts and starts a new turn,
  approvals go through the guard, and the messages are written by hand and compared with the schema
  a Codex prints, where the plan had them generated.
- Section 3.3.9 has the tool with its arguments, and `tool_use_id` in a call's `_meta` can now come
  from Codex, which is how a model's own call of `guard` is told apart and refused.
- Section 2.5 says which drivers are built. Section 2.10 hands the person view to Codex with each
  turn, because the field it named takes the place of the user's own instructions. Section 2.12
  gives Codex's tools a table of their own, counts Codex among the workers that Eileen can stop
  first, and holds the credential boundary for its program too.
- Section 2.20 says what the bypass mode does with Codex, and what Codex itself still refuses then.
- Sections 1, 6.13 and 7 follow. Section 7 names what Codex itself calls experimental or deprecated
  among the things that the driver needs.

All of it was read in Codex's code and not tried with a real one. Decision D110.

Contract change: `tools`, `tools/worker`.
