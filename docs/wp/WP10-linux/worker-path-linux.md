# wp10/worker-path-linux

## Progress

- `wp10/worker-path-linux`, #851 (amendment to BUILD.md section 2.12, WP3's `eileen-harness` and
  WP2's `wiring/harness.rs` in `eileen-cli`): off Windows a coding worker's `PATH` ends with the
  toolchain folders it lacks, in this order: `$CARGO_HOME/bin`, or else `~/.cargo/bin`;
  `~/.local/bin`; and the folder npm linked `claude` into, when the locator found it there, which
  under nvm holds `node` and `npm`. Each must be absolute with no `..` in it, exist when Eileen
  starts and be the user's or root's alone to write. `eileen doctor claude` adds the same folders,
  says there that a worker's `PATH` is the one Eileen was started with and not a registry's, looks
  for `cc`, and passes over a `cargo`, `node` or `cc` with no execute bit. It closes point 30 of
  Findings for other packages in [WP10-linux.md](../WP10-linux.md). It advances BUILD.md 6.12
  acceptance 3, the Claude job, by the toolchains a job of a run started at sign-in can use;
  nothing is checked on Ubuntu 26.04. The choices are WP10's: these three folders, their order, the
  end of `PATH` they go to, and the check of who can write them. Merged under the owner's word of
  2026-12-20 that an amendment may merge once its checks pass; not an owner decision, and open to
  the owner's word.

## Decisions to record

- The toolchain folders go last off Windows, where section 2.12 puts Windows' in front (WP10's
  choice). `~/.cargo/bin`, `~/.local/bin` and an npm prefix in the home folder are the user's own,
  so any command a worker runs can leave a program there. A worker runs `git status`, `ls` and
  other read-only commands with no approval (BUILD.md section 2.12), and by name, so a `git`
  planted in a folder in front of the system's would run in every later job. Last, a planted name
  runs only where the system has no program of that name. The toolchains work there: `cargo` and
  `node` are found last on `PATH` as well as first. The cost is a machine with both, such as apt's
  `cargo` beside rustup's: the system's runs, and it does not read `rust-toolchain.toml`. The
  limit: a `PATH` that already holds one of these folders keeps the user's order, since a worker
  gets the user's own environment, so a `git` planted in one that stands in front runs in every
  later job, as it does in the user's terminal. On Ubuntu that is likely the usual case for
  `~/.local/bin`, in a run started at sign-in too: the stock `~/.profile` puts it in front when
  the folder exists (a desktop session's `PATH` was not read here, [inferred]). rustup's
  `~/.cargo/env` puts `~/.cargo/bin` in front the same way, where a start-up file reads it.

## Findings for other packages

- **Windows puts the toolchain folders in front** (WP2, WP3). `%USERPROFILE%\.cargo\bin` is the
  user's to write too, and in front of the registry's `PATH` (`with_toolchains`,
  `crates/eileen-harness/src/session/env.rs`) a planted `git.exe` there would run in place of the
  installed one. Nothing fills `HostEnv`'s `toolchain_dirs` on Windows yet. Asked of WP2 and WP3,
  before the runtime does: whether they go last there too.
- **The toolchain folders still not found off Windows** (WP3). nvm's `node` when `claude` is the
  native installer's, the install Eileen recommends there: the folder comes only with an npm
  `claude`, though the locator already works out nvm's default version (`locate/unix.rs`). Also a
  toolchain installed while Eileen runs, until it starts again, and other managers' folders (fnm,
  Volta, asdf, mise, Homebrew). A `PATH` that holds them when Eileen starts reaches every worker.
