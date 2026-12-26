# The guard's answers, and what a driver asks about them

`amend/guard-tool`, 2026-12-25, for stage S3 of WP12, once the dispatcher serves `guard` (section
3.3.8, D110).

- `SessionEndpoints` has a third method, `let_through`. The plan had the harness end a session that
  starts a call which the guard was never asked about, and no way for the harness to hear of it.
- The guard's reply can bring words for the model, as the hook of a claude CLI can since
  [2026-12-25-hook-words.md](2026-12-25-hook-words.md). With an `ask`, which Codex never gets, they
  go out with whatever the person answers.
