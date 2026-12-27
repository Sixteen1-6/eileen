# fuzz

The cargo-fuzz workspace: one target for every parser of untrusted input (BUILD.md section 4.7).
It is a workspace of its own, which the root workspace excludes. Read `fuzz/README.md` first; this
file adds the rules only this folder has.

## Why this folder has its own rules

Fuzzing needs a nightly toolchain and cargo-fuzz, which does not run on Windows, so this folder
builds with another toolchain, on Linux and, for the targets of neutral code, on macOS, outside the
root workspace and its gates.

## Rules

- The nightly is pinned by date in `fuzz/rust-toolchain.toml`. `cargo xtask fuzz` first copies the
  root lockfile here, so that the targets build the versions the root workspace tests;
  `.gitignore` keeps the copy out of commits.
- Each target calls `fuzz_entry::<target>` in a crate that builds on Linux: a neutral crate
  owned by the package BUILD.md section 4.7's table names, or for WP10's targets its `-linux`
  crate or, under decision D86, `eileen-supervisor` for the Linux caller checks. That holds
  even when the parser lives in another crate (`speech_frame`'s entry is in `eileen-speech`, its
  parser in `eileen-contracts`). The entry fails only when that function reports a broken
  invariant, and never panics itself, because every Eileen binary links the crate.
- `corpus/<target>/` holds a small, size-capped seed corpus. The owning crate's
  `tests/it/fuzz_corpus.rs` replays it on every OS (on Linux only for WP10's Linux targets).
- A crash counts as fixed only once its minimised input is in `regressions/<target>/` and a
  focused regression test sits beside the fix.
- A target belongs to the package BUILD.md section 4.7's table names. WP10 adds its Linux
  targets with the code they fuzz; WP0 does not declare them.
- Fuzz through `cargo xtask fuzz` (`fuzz/README.md`), never a direct `cargo fuzz`. `cargo xtask
  fuzz-replay` arrives in WP0 phase B; until then the corpus tests above replay what is committed.
