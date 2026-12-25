# Fuzzing

Every parser of untrusted input in Eileen has a fuzz target here (BUILD.md section 4.7). This
folder is a workspace of its own, as cargo-fuzz lays it out, so the root workspace never builds
it.

## How a target is put together

- `fuzz_targets/<target>.rs` calls `fuzz_entry::<target>` in a crate that builds on Linux (a
  neutral crate, or for WP10's targets its `-linux` crate, or `eileen-supervisor` for the Linux
  caller checks that decision D86 gives WP10) owned by the package BUILD.md section 4.7's table
  names, even when the parser lives in another crate (`speech_frame`'s entry is in
  `eileen-speech`, its parser in `eileen-contracts`), and fails when that function returns `Err`
  naming a broken invariant. The entry never panics itself, because every Eileen binary links
  the crate.
- `corpus/<target>/` holds a small, size-capped seed corpus, committed. The owning crate's
  `tests/it/fuzz_corpus.rs` replays it through the same `fuzz_entry` function as an ordinary
  test on every OS (on Linux only for WP10's Linux targets).
- `regressions/<target>/` holds minimised crashes. A crash counts as fixed only once its input
  is here and a focused regression test sits beside the fix.

Most targets start as stubs that accept every input: WP0 declared them so each owning package
fills in its parser, its invariants and its corpus. `uia_text` and `desktop_state`
(`eileen-contracts`) are real from the start, and so are the eleven WP10 added with its `-linux`
crates, `linux_mountinfo`, `linux_proc_status`, `linux_tzif`, `linux_uevent`,
`linux_mime_database`, `linux_mimeapps` and `linux_desktop_target` (`eileen-shell-linux`),
`desktop_entry`, `thumbnail_text` and `recent_xbel` (`eileen-apps-linux`) and
`audioserver_packet` (`eileen-audioserver-linux`), and the two of the
Linux caller checks, `linux_proc_stat` and `linux_sock_diag` (`eileen-supervisor`, Linux only).
WP4's `download_head` (`eileen-speech`), WP2's `session_file` (`eileen-contracts`) and WP0's
`job_log` (`xtask`) are real from the start too, and so are WP12's five `mesh_*` targets
(`eileen-mesh`).

## Running

cargo-fuzz runs only on Linux and macOS (on a Windows PC, in WSL), under the nightly toolchain
pinned in `rust-toolchain.toml` here, which rustup installs the first time. BUILD.md section 4.1
pins its version, which `cargo binstall cargo-fuzz@<version>` installs prebuilt. The targets of
Linux code build only on Linux. Fuzz through `cargo xtask`, from the repository root:

```sh
cargo xtask fuzz uia_text hud_line --minutes 5
cargo xtask fuzz --prune uia_text hud_line
cargo xtask fuzz --list
cargo xtask fuzz --touched
cargo xtask fuzz --build
```

The first fuzzes the targets it names, `--prune` drops those of the inputs such runs have found
that add nothing to the others, `--list` prints the targets there are to fuzz, `--touched` those of
them that the branch's commits touch, and `--build` builds every target, stubs too, to show that
they build. A stub is not in the list and a run refuses it: its entry reads nothing, so a clean run
would prove nothing.

A run is exclusive work, so it takes every build slot, and it fuzzes as many targets at once as
it has compile jobs, each on a processor of its own. It copies the root `Cargo.lock` here and
starts from the committed seeds and regressions and from what earlier runs have found. What it
writes stays out of git: the inputs it finds in `target/fuzz-corpus/<target>/`, each target's output
in `target/fuzz-logs/<target>.log` and a failing input in `artifacts/<target>/`. It ends with a
report, also in `target/fuzz-report.md`: how many inputs each target ran and how much of the code
they reached and, for a failure, what it said and the commands that replay it, which hold the
failing input.

On GitHub, every pull request that changes code builds all the targets before it can merge
(`fuzz-build`). The `nightly` workflow fuzzes every target for 10 minutes each, and an issue tells
of what failed. The `long` workflow fuzzes the targets you name for as long as you say (Actions tab,
"Run workflow"), and the `fuzz-10m` label on a pull request fuzzes the targets it touches for 10
minutes each. The run's page shows the same report.

All of them start from what the nights on `main` have found, and each night adds to it: the
artifact `fuzz-corpus` of the newest `nightly` run that has kept one, with a folder for each target.
A target that gets another name starts anew. Should a mistake on `main` spoil the corpus, delete
the artifacts since then: the nights go on from the newest one left. For your own runs to start from
it too:

```sh
gh run list --workflow nightly.yml --branch main
nights="$(mktemp -d)"
gh run download <run> --name fuzz-corpus --dir "$nights"
mkdir -p fuzz/target/fuzz-corpus && cp -R "$nights/." fuzz/target/fuzz-corpus/
```

`cargo xtask fuzz-replay` is still to come.
