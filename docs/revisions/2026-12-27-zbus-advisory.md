# The advisory against zbus is ignored until its fix is 14 days old

`claude/project-thread-wpn092`, 2026-12-27. RUSTSEC-2026-0724, issued that day, affects every `zbus`
before 6.9.0, and the lock holds 6.5.0, so `cargo deny --locked check` failed on every pull request.

- **Section 4b.3** names the ignore and the `bans` entry that keeps it to the five Linux crates which
  use `zbus` today. Both come out with the pull request that moves the pin.
- **Section 4.1** says at the `zbus` pin when it can move: from 2027-01-09, when `zbus` 6.9.0 and the
  `zbus_macros` 6.9.0 it requires (both 2026-12-26) are past the cooling-off period.
- The security-patch rule stays as it is. It admits neither release now: 6.9.0 is not on the locked
  minor line, and no advisory lists `zbus_macros`.

Decision D114 records the choice and what the flaw does to Eileen until then. No contract changes.
