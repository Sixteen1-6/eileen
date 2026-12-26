# WP0: Foundation

The living plan for work package 0 of [BUILD.md](../BUILD.md) section 6.2: the workspace, the
contracts, the build guard, the quality gates and the guidance. The agent doing the work keeps it
current.

## Goal

Phase A (wave W0) leaves a workspace with every pin and native dependency declared, the contracts,
the build guard, the basic gates and `pr-meta` green on Windows and Linux, `main`'s required checks
switched to `all-green` and `pr-meta`, and every crate as a documented stub. Phase B (wave W1) adds
the remaining repository checks and the nightly, weekly, long and release workflows.

## Done when

The acceptance list of BUILD.md section 6.2, items 1 to 13, each recorded below with its evidence.
Items 4 and 10 need measurements on the owner's PC and on the first CI runs, which this file
records when they exist.

## Progress

| Order | Branch | State |
|---|---|---|
| 1 | `wp0/ci-bootstrap` | Pull request #13, 2026-10-21: green, required checks switched, Python scaffold deleted |
| 2 | `wp0/contracts` | Pull request #15, 2026-10-21: green on Windows and Linux with no Python job; its amendment of section 3.3, pull request #16, merged first |
| 3 | `wp0/base-crates` | Pull request #73, merged on 2026-10-25 as a67d096: the six base crates, with the first review's fixes and the three fixes from WP10's Ubuntu 24.04 run; its amendment of section 6.1, pull request #22, merged on 2026-10-21. The second review's fixes follow in pull request #75, `wp0/base-crates-review` |
| 4 | `wp0/stubs` | Pull request #96, merged on 2026-10-25 as 990ea42; its amendment, pull request #95 (decision D78), merged first |
| 5 | `wp0/xtask` | Pull request #98, merged on 2026-10-25 as d18359b, after the three reviews' fixes |
| 6 | `wp0/guidance` | Pull request #99, merged on 2026-10-25 as c6bc172, after the three reviews' fixes |
| 7 | `wp0/ci-pending-snapshots` | Pull request #133, merged on 2026-11-07 as f56604e, after a rebase that day onto `main` with #139 that moved its tests into `xtask::workflows::tests`; alone on that `main`, they failed in run 42386485533 and passed with the workflow change in run 42386891065. Throwaway probes, both reverted: runs 41268772719 and 41269051828 showed both test jobs keeping a new `.snap.new` and an inline `.pending-snap`; run 41270636534 showed both writing them under `target/insta-pending` and uploading them, the unreferenced-snapshot check passing, and `hygiene` failing on two pending files committed to the tree. It merged before `wp0/machine-contracts`, which takes its pinned snapshots from CI by this route. Its review's fixes follow in pull request #176, from the same branch, and its amendment of sections 4.6, 4.7, 4b.3 and 6.1 in pull request #177 |
| 8 | `wp0/ci-cache-fresh` | Pull request #139, merged on 2026-11-01 as 833ab4c, from the CI measurements of that day: cached dependency artifacts kept fresh across key misses, and superseded caches pruned. Throwaway probes, reverted, ran the steps that only run on `main` in runs 41310530260 and 41314107974. Its amendment, pull request #143, merged on 2026-11-07 as 499c945, and its follow-up amendment, pull request #170, merged on 2026-11-07 as c05fa14 |
| 9 | `wp0/machine-contracts` | Pull request #191 supplies the machine profile contracts and fixtures for WP1, WP2, WP4, WP7, WP8, WP10 and WP13 (section 2.16, decision D76). Acceptance 13 passed on 3573cea. The 2026-12-12 merge of `main` at 105f6a3 needs a fresh CI run. |
| 10 | `wp0/public-docs-fixture` | Check 11's fixture for acceptance 8, from 2026-12-12: the config assertion `workflows::tests::public_docs` (the lint on, every member inheriting it, the doc step denying warnings and blocking `all-green`, each rule failing alone on a fixture) and the end-to-end `it::public_docs`, `cargo doc` with ci.yml's flags over a scratch crate with the workspace's lints, failing on one undocumented public function and passing it documented. It takes about a second, so it runs on every pull request instead of waiting for `nightly.yml` |
| 11 | `claude/project-thread-o80c2e` | Check 12 for acceptance 8, from 2026-12-13: `lint-repo` parses `docs/DECISIONS.md` against the grammar of its records, with a failing fixture for each rule in `lint_repo::decisions::tests`. Amendment #284 first moved D77's open parts inside its Status note, the one record of 92 outside the grammar |
| 12 | `claude/project-thread-o80c2e` | `cargo xtask tidy denylist-add`, from 2026-12-13: names on standard input become salted hashes in `xtask/tidy/denylist.toml`, which check 6 then denies, with fixtures in `xtask::tidy::tests`. The list stays empty until the owner seeds it |
| 13 | `claude/project-thread-o80c2e` | Check 29's `lint-repo` half for acceptance 8, from 2026-12-13: every numbered section of `docs/PLAYBOOK.md` without numbered subsections cites a research report, a decision record or a dated primary source, and every relative link resolves, with fixtures in `lint_repo::playbook::tests`. Amendment #325 first cited sources in the four sections that had none |
| 14 | `claude/project-thread-o80c2e` | Check 17 for acceptance 8, from 2026-12-13: every fuzz target has its `[[bin]]`, calls its own entry in the crate that defines it, and, unless the entry is still a stub, has a capped seed corpus and a replay test; each simulator regression has the shape of a `SimRegression`. Fixtures in `lint_repo::fuzz::tests`. On `main` it finds `sim` with no corpus and no replay test |
| 15 | `claude/project-thread-o80c2e` | Check 20's `lint-repo` half for acceptance 8, from 2026-12-13: every `uses:` in a workflow or composite action is a local path, an image by digest or a full commit SHA with its version in a comment, and every workflow's top-level token is read-only, with jobs naming the scopes they write and `write-all` refused. Fixtures in `lint_repo::actions::tests`. The delegated half, zizmor in CI, is row 16 |
| 16 | `claude/project-thread-o80c2e` | Check 20's delegated half, from 2026-12-13: `hygiene` runs zizmor 1.31.1 through zizmor-action 0.7.1 over `.github` on every pull request, online audits included, with findings as annotations. Its config assertion, `workflows::tests::zizmor`, fails alone on each rule. Offline, zizmor finds nothing in today's workflows; the nightly end-to-end fixture waits for `nightly.yml` |
| 17 | `claude/project-thread-o80c2e` | Check 21's `lint-repo` half for acceptance 8, from 2026-12-13: outside tests, every span macro and every event macro that gives `name:` passes a `names::` constant that `eileen_trace::names` declares with the macro's kind, and `#[instrument]` is refused. Fixtures in `lint_repo::spans::tests`. `main` passes it |
| 18 | `claude/project-thread-o80c2e` | Check 13's cooling-off half for acceptance 8, from 2026-12-13: on a pull request that changes `Cargo.lock`, `hygiene` runs `cargo xtask deps-age`, which holds back a crates.io version the lock gains while it is under 14 days old or yanked, unless an advisory against the version it replaces lists it as the fix or decision D93 admits it. Fixtures in `xtask::deps_age::tests`; the config assertion is `workflows::tests::deps_age`. Over #219's lock change it passes `pin-project-lite` 0.2.19 under D93 |
| 19 | `wp0/guard-roomy` | More builds at once on a computer with room, from 2026-12-21: two to four build slots by memory and processors, no wait for the memory peak when free memory covers every running build whole, a waiting line, and older two-slot guards safe beside it. A 16 GB PC with at least 12 logical processors keeps every rule it had. Tests in `eileen-buildguard::it::roomy` and `capacity::tests`; the decision entry and the measurements below give the reasons. Its amendment of BUILD.md section 6.1 and D54 is separate |
| 20 | `claude/project-thread-wpn092` | Fuzzing through xtask, from 2026-12-24: `cargo xtask fuzz` runs cargo-fuzz 0.13.2 under the fuzz workspace's nightly through the build guard, as many targets side by side as it has compile jobs, and ends with a report of how much each target ran and, for a failure, the commands that replay it. Tests in `xtask::fuzz::tests`, `fuzz::report::tests`, `guard::side_by_side::tests`, `cargo_run::tests` and `eileen-buildguard::it::admission`. The decision entry below has what was read and measured. Still to come: the nightly and weekly lanes and `fuzz-replay` |
| 21 | `claude/project-thread-wpn092` | Fuzzing on GitHub on demand, from 2026-12-24: `fuzz.yml`, a workflow others call, gives each runner an hour's worth of targets. `long.yml` calls it for the targets a maintainer names in the Actions tab and, for the `fuzz-10m` label, for those a pull request touches (`cargo xtask fuzz --touched`), 10 minutes each on its head, so a package can link the run for a "clean for 10 minutes" line. Tests in `xtask::fuzz::touched::tests` and `workflows::tests::fuzz`, which runs the steps that plan and fuzz with a stand-in cargo. Still to come: `long.yml`'s soak input |
| 22 | `claude/project-thread-wpn092` | The fuzz targets build before a pull request merges, from 2026-12-24: `ci.yml`'s `fuzz-build` job, which `all-green` needs, runs `cargo xtask fuzz --build` on every pull request that changes code, so one that breaks a target, a stub too, cannot merge. It installs its tools through `.github/actions/cargo-fuzz`, which `fuzz.yml` uses too. Tests in `workflows::tests::fuzz` and `xtask::fuzz::tests` |
| 23 | `claude/project-thread-wpn092` | Random simulator seeds, from 2026-12-24: `cargo xtask sim --minutes <n>` runs them, as many at once as the guard gives compile jobs, until each profile, and the handoffs to screen drivers, has had its minutes, and ends with a report of how many passed and, for a failure, the command that replays it. `simulator.yml` runs it on Linux and Windows for other workflows. `long.yml` calls it for the profiles a maintainer names and, for the `sim-30m` label, for every profile at 30 minutes each on the pull request's head, the run WP1's acceptance asks for. Tests in `xtask::sim::tests`, `guard::side_by_side::tests`, `workflows::tests::simulator` and `workflows::tests::long` |
| 24 | `claude/project-thread-wpn092` | Reading a failed job, from 2026-12-24: `cargo xtask failures <log>` says in a few lines which tests failed and what each said, or what else went wrong, from the log of a job on GitHub or of a test run. The nightly lane's issues quote it, so all that comes from the log stands in code, which the fuzz target `job_log` checks. Tests in `xtask::failures::tests` and `report::tests` |
| 25 | `claude/project-thread-wpn092` | The nightly lane, from 2026-12-24: `nightly.yml` runs on `main` each night every test once and then the same tests again and again, on Linux, Windows and macOS, the audio ring's loom models, random simulator seeds, every fuzz target and cargo-deny with every feature. Its last job, `cargo xtask nightly-report`, opens an issue for each part that failed, or adds to it, and one for what failed in CI on `main`, with what each test said. Tests in `xtask::nightly::tests` and `workflows::tests::nightly`. Still to come: what the top of `nightly.yml` lists |
| 26 | `amend/macos-when-ready` | The macOS lane waits until a pull request is ready, from 2026-12-24: GitHub runs five macOS jobs at once for the account, and drafts took them. On a draft without the label `macos`, `ci.yml` leaves `logic-macos` out and ends with `draft-green` in place of `all-green`; marking it ready runs what has not passed on its commit yet. Tests in `workflows::tests::lanes`, which run the step that decides with a stand-in for `gh`, and in `workflows::tests::mergify` |
| 27 | `claude/project-thread-wpn092` | A fuzz corpus that grows, from 2026-12-25: every run of `fuzz.yml` starts from what the nights on `main` have found so far, and each night hands on what it has then, in the artifact `fuzz-corpus`, without the inputs that add nothing (`cargo xtask fuzz --prune`). Tests in `xtask::fuzz::prune::tests` and `workflows::tests::corpus`, which runs the steps that find, take up and replace it with a stand-in for `gh` |
| 28 | `claude/project-thread-wpn092` | The merge queue's drafts without `pr-meta`, from 2026-12-25, in two steps, since Mergify reads `.mergify.yml` from `main` only: first the queue takes a skipped `pr-meta` on its draft, then the job leaves these drafts out. A pull request still enters the queue only with a `pr-meta` that passed. Test: `workflows::tests::mergify::a_skipped_pr_meta_counts_only_on_the_queues_draft` |
| 29 | `claude/project-thread-wpn092` | The weekly lane, from 2026-12-25: `weekly.yml` runs `cargo xtask weekly-report` on Sundays, which opens an issue, or adds to it, when half of the week's runs of CI for pull requests took longer than 15 minutes, with the jobs that ended last. What it asks of GitHub it shares with `nightly-report` (`xtask/src/github.rs`). Tests in `xtask::weekly::tests` and `workflows::tests::nightly`, which holds both lanes to the same rules. Still to come: the soak |
| 30 | `claude/project-thread-wpn092` | The weekly mutation run, from 2026-12-25: `weekly.yml` makes small changes to the code that `main` got since the run before, one at a time, and runs the tests after each (cargo-mutants 27.1.0), first those of its crate and then, if these notice nothing, those of every crate that can notice. Its report opens an issue, or adds to it, on what no test noticed, by crate and function. Tests in `xtask::weekly::mutants::tests` and `workflows::tests::mutants`, which runs the workflow's scripts with stand-ins for cargo and the clock |
| 31 | `claude/project-thread-wpn092` | What the first weekly mutation run on `main` found in xtask itself, from 2026-12-25: a test now notices 11 of the 12 changes. `it::reports` runs the built xtask's report on a night with a stand-in for `gh`, which gets the text of an issue on its standard input. Tests also in `github::tests` and `lint_repo::tests` |
| 32 | `claude/project-thread-wpn092` | The weekly mutation run without code for other systems, from 2026-12-26: `cargo xtask weekly-plan` takes a change out of the list if all that it replaces stands under a `cfg` that is false on Linux, since no test there can notice it. Tests in `xtask::weekly::plan::tests`; `it::weekly_plan`, where the compiler itself says what it compiles; and `workflows::tests::mutants` |

`wp0/ci-bootstrap` holds the workspace root with the pins of section 4.1, the configuration of
section 4b, `ci.yml` (`plan`, `hygiene`, `logic-linux`, `windows-clippy`, `windows-test`,
`all-green`), the first cut of `cargo xtask` with `pr-meta` and its fixture tests, `pr-meta.yml`,
the pull request template, Dependabot and `CODEOWNERS`. The tag `python-scaffold-final` marks
`main`'s last commit with the Python scaffold, `7694c44`, and is on GitHub.

`wp0/playbook-check` implements the `pr-meta` part of phase B's check 30
([D75](../DECISIONS.md#d75-the-playbook-check-accepts-a-stated-reason)). A pull request that
changes `docs/DECISIONS.md` must edit the text of `docs/PLAYBOOK.md` or explain under
`## Playbook` why the guidance still holds. Reviewers judge the reason. The fixtures in
`xtask::pr_meta::tests` cover both ways to pass. The check ignores template comments,
generated footers and lines that only reference issues. It rejects bare answers such as
"Unaffected" even with inline emphasis. Neither deleting the playbook nor changing its file
mode alone counts as a text edit. A diff in a partial clone can stall fetching a blob, so
`pr-meta` gives each Git command 30 seconds. The fixtures in `xtask::repo::tests` cover a
stalled child and a patch larger than a pipe. Check 9 will cover the generated copies in
`templates/` with `cargo xtask codegen --check`.

`wp0/contracts` adds `crates/eileen-contracts` (and `crates/*` to the members): every type of
section 3.3 with serde and schemars, one module per producing area, the schema catalogue, one
insta snapshot per module and per toolset (24 in `crates/eileen-contracts/tests/it/snapshots/`,
keys sorted), `modules.toml` (the eight modules on slice S1's path pinned, the other sixteen
provisional with the package that pins each), `text-allowlist.toml` with the text walk,
`desktop::sanitize`, the scenario expiry rule, the speech frame header, the recording formats and
the seed corpora of the `uia_text` and `desktop_state` fuzz targets, whose `fuzz_entry` functions
the corpus replay test calls. The cargo-fuzz target files join with `wp0/stubs`, which creates
`fuzz/Cargo.toml` with every target.

`wp0/base-crates` adds the six base crates and their `[workspace.dependencies]` lines:
`eileen-stdx` (the clock and ID ports with `SystemClock` and `OsIds`, `ManualClock` and `SeqIds`
for tests, `thread::spawn_named` and `thread::sleep`, the seeded `CoreRng`, `always!`, `never!`,
`buggify!` and `num`), `eileen-trace` (init per process kind, the JSON-lines file, console,
flight recorder ring and slow-span layers, `names` with the span-parent table and its checker,
the `pii.` policy, the `Redactor`, `privacy`, the Chrome converter, `traceparent`,
`test_support`), `eileen-rt` (`task::spawn`, `task::spawn_blocking`, `task::dump`, named bounded
channels, `runtime::build`), `eileen-platform` (every trait of section 3.4 with a fake beside
it, and the `machine` module), `eileen-supervisor` (supervised children in kill-on-close Job
Objects, the guard's detached spawn, deadlines, heartbeats, restart backoff, `qos`) and
`eileen-buildguard` (slots, admission, the samples module, the baseline, `spawn_cargo`,
`desktop.lock`). Acceptance 4 (all but the owner's-PC measurements), 5, 6 and 12 are recorded
below; the owner's-PC half of acceptance 4 waits for `wp0/xtask`'s `slots --baseline`.

A second review of the six crates had started when the owner merged #73 so that WP10's drafts
could retarget to `main`; its findings ship as pull request #75. That pull request
moves the machine root off Windows to the XDG state folder and drops the `HOME` fallback on
Windows, runs every guard wait on the caller's clock, keeps secrets and the per-install key out
of `Debug`, keeps dependencies' absolute source paths out of the logs, logs panic messages and
child stderr as `pii.` fields, bounds the Redactor's literals, makes `ThreadTicket` thread-bound,
removes the overflow panics from the supervisor's backoff and heartbeat, and tightens the
span-parent table, with a test for each.

`wp0/trim-memory-samples` keeps every sample from the last 24 hours, even when several
guards record more than 5 MiB in a day. Above that size, the writer checks for expired or
malformed records under `memory-samples.lock` and skips replacement if every line is current
and complete. This preserves the baseline when a long build fills the file with readings
that the percentiles exclude. The regressions in `eileen-buildguard` are
`samples::tests::trimming_preserves_the_baseline_across_a_long_build` and
`samples::tests::trimming_skips_rewriting_an_oversized_file_of_recent_lines`.

`wp0/stubs` adds the other 30 crates of section 3.1, every one but the `-linux` crates, which
WP10 creates itself, and their `[workspace.dependencies]` lines. Each has the crate doc with the
eight headings of section 4b.4 naming its owner package, `[package.metadata.eileen]`, the
signatures section 3 gives it, and bodies that return a typed `Unavailable` error or do nothing.
`component(cfg)` returns `eileen_contracts::ports::IdleComponent`, which drops the effects routed
to it until its source closes or the runtime shuts down; `eileen-cli` wires the components whose crates exist and
every subcommand of section 3.5, and each subcommand reaches its crate's `cli` module, which says
it is not built yet. The real native dependencies sit under their Windows target tables, with
`cargo-machete` told why each stub does not use them yet. The `-win` crates are
`#![cfg(windows)]`. `eileen-shim` answers `initialize` and an empty `tools/list` through
`eileen_mcp::handshake`. `fuzz/` declares every target of section 4.7 but WP10's three, each
calling a stub `fuzz_entry`. `crates/eileen-core/clippy.toml` is the root file plus the `HashMap`
ban, and `.config/nextest.toml` takes back the `package()` terms it left out until the crates
existed. The stubs were cut off on the owner's PC before their first build; this cloud session
merged `main` into them, compiled them on Linux and for Windows, and fixed what the build, clippy
and rustdoc found.

`wp0/xtask` completes `cargo xtask` (section 4b.5) on top of the build guard: one build slot per
command through `eileen-buildguard` (admission, the re-check before each cargo invocation, the
reason and holders every 30 s while refused, exit code 75 after `--wait-max`), and the guard's log,
one JSON line per admission and refusal in `buildguard-log.jsonl` under the machine root, which
acceptance 4's owner's-PC half reads. The commands: `check`, `test` (with `--owner`; on Windows the
`desktop` group runs apart under `desktop.lock`, with the filter `.config/nextest.toml` gives it),
`clippy`, `build` (cargo's own `--timings`; `--release` takes both slots), `insta`, `ci` (the pull
request lane's steps, then `lint-repo`, then what it skipped and why), `pre-push` (fmt, clippy, the
changed crates' tests and `lint-repo`; `.githooks/pre-push` runs it once `setup` sets
`core.hooksPath`), `sim`, `lint-repo`, `setup` (the pinned toolchain, the prebuilt tools through
cargo-binstall, never from source, the hooks and, on Windows, `fetch-native`), `slots` (the holders,
`--kill-stale`, `--baseline [--hours <n>]`, which keeps `buildguard.toml` and the percentiles in the
section below current every 5 minutes, and `--pressure <GB>`), `desktop-lock --hold`,
`fetch-native` (the native table's one entry, checked by size and SHA-256 with xtask's own std-only
SHA-256, unpacked with tar, older pins removed; `--print-env` gives the variables the Windows CI
jobs now take) and `lock`. Every other command of section 4b.5 parses and says which later pull
request builds it. `lint-repo` runs checks 1, 2, 4, 6, 10, 14 and 16 with a failing fixture test
each, over the data in `xtask/tidy/` (the hashed denylist with its salt and no entries yet, the
exempt research reports, the long modules, the nested guidance folders, the sanctioned
`disallowed_methods` sites and the credential boundary). `eileen-sim` gets its skeleton: a `World`
around the stub core, TOML profiles with a checked-in JSON Schema, seeded runs from an
`arbitrary::Unstructured` buffer, the fixed-column step log, `--doublecheck` over a stable FNV-1a
trace hash, `crates/eileen-sim/regressions/`, invariants 6, 10 and 13, a 64 MiB simulator stack,
one test per pull request seed, and the `eileen-sim` binary `cargo xtask sim` runs.

`wp0/guidance` adds the guidance of section 4b.4. The root `AGENTS.md` stays within check 2's
150 lines, and `CLAUDE.md` imports it and adds a Claude-only section. Nested pairs sit in
`crates/eileen-desktop-win/`, `crates/eileen-apps-win/`, `crates/eileen-speech/`, `fuzz/` and
`scenarios/`; `integrations/claude-plugin/` gets its pair when WP8 creates the folder.
`.claude/settings.json` denies direct cargo builds, test runs, lints and benchmarks,
`cargo install`, `cargo clean` and release builds, allows `cargo xtask`, and denies reads of
vendor credential files; `.claude/rules/ffi.md` loads for `ffi` modules. `CONTRIBUTING.md`,
`docs/DEV-SETUP.md` and `SECURITY.md` are rewritten for the Rust workspace, `NOTICE` lists the
third-party work and models with the licences still to confirm, WP1 to WP9 get their living files,
and `ARCHITECTURE.md` moves to the root with its links updated and a code-map row for every crate
in the workspace.

`wp0/ci-pending-snapshots` lets a lane take a changed snapshot from CI instead of building on the
owner's PC. insta writes no pending snapshot when it detects CI, so `logic-linux` and `windows-test`
set `INSTA_UPDATE=new`, and `INSTA_PENDING_DIR` to `target/insta-pending` under the workspace (an
absolute path, because nextest runs each test binary from its crate's folder), in their job-level
`env:`, which every step inherits: #133 set them on the nextest and doc-test steps, and #176 moved
them up, so a test step added later has them however it runs its tests. insta then writes each
pending file in that folder at the path it would take in the repository, so none lands in the tree,
and each job's on-failure artifact (`logic-linux-junit`, `windows-test-junit`) keeps the folder
beside the JUnit report, hidden files included, because insta names an inline snapshot's pending
file `.<file>.pending-snap`. The `hygiene` job, which runs on every pull request, fails on a
`*.snap.new` or `*.pending-snap` committed to the tree. nextest's `ci` profile keeps
`fail-fast = false`, so one failed run writes every changed snapshot. `pending_snapshot_problems`
names each rule a workflow breaks, `ci_keeps_pending_snapshots` holds `ci.yml` to all of them,
`each_broken_rule_is_named` shows each rule failing alone on a fixture workflow, and
`one_failed_run_writes_every_changed_snapshot` holds the `ci` profile, all in
`xtask::workflows::tests::pending`, a child of `wp0/ci-cache-fresh`'s test module on the same `job`
and `steps` parsers, so every assertion about the workflows lives in one module. To take a snapshot
from a failed run, `gh run download <run-id> -n logic-linux-junit -D <scratch folder>` gives
`nextest/ci/junit.xml` and `insta-pending/<repository path>`; move the `.snap.new` over the `.snap`
it names and remove its `assertion_line:` header line, which insta writes only in pending files and
`cargo insta accept` drops. An inline snapshot's `.pending-snap` holds the new value as JSON, for
the literal in the test. Read the diff before committing it. AGENTS.md's Testing section gives the
same route, which counts as regenerating the snapshot. Pending files kept beside the snapshots would
also fail the contracts' `no_snapshot_file_is_unreferenced` whenever it ran after a failing snapshot
test (a probe run showed it failing on Linux and passing on Windows, by test order alone); under
`target/` they leave that check strict.

`wp0/ci-cache-fresh` keeps the dependency artifacts in the rust-cache entries usable when the key
misses. On a restore that is not a full match, rust-cache v2.9.3 deletes every entry of
`target/debug/build`, `.fingerprint` and `deps` dated more than a week ago, and artifacts carried
from key to key keep their first build's date, so any `Cargo.toml` or `Cargo.lock` change a week
after a dependency was first built rebuilt it. `logic-linux`, `windows-clippy` and `windows-test`
now end with a step that runs only where they save (`main`) and gives every file and folder below
those three folders one and the same date before rust-cache's save. One date, not each entry's own
moment, because cargo rebuilds a unit whose dependency's output is newer than its own and counts
equal dates as fresh: dating only the top-level entries would leave each build script's compiled
program older than the libraries it was built from, so every restore would rerun those scripts and
rebuild what depends on them. A temporary probe in run 41314107974, after `logic-linux`'s own
builds, dated only the top-level entries and ran clippy and `cargo nextest run --no-run` again:
cargo rebuilt 222 units. After the one-date step it rebuilt none, and none in `windows-clippy`
either. The three jobs also keep only the toolchain `rust-toolchain.toml` pins before rust-cache
runs, on every event, because rust-cache hashes `rustc -vV` of every installed toolchain into the
key and the runner images carry their own stable. A `prune-caches` job, on pushes to `main` only and
after those three jobs, keeps the newest entry of each shared key (`linux`, `win-clippy`,
`win-test`) and deletes the older ones with `gh cache delete`, holding `actions: write` and nothing
else; it is upkeep, so `all-green` does not need it. The tests in `xtask::workflows::tests` hold
`ci.yml` to all of it, and hold every job in any workflow that restores one of those keys to the
same toolchain step.

The Linux desktop lane (`linux-desktop.yml`, WP10's) restores the `linux` key without saving, and
until #139 matched `main`'s entry in full, because both kept the image's stable 1.99.1 beside the
pinned 1.99.0 (`a820fa96`). With #139 merged, `main` saves under the pinned-only hash
(`df0daf48`) and `prune-caches` deleted the `a820fa96` entries (on 2026-11-07 the only `linux`
entry left was `df0daf48`), so the lane lost its only matching Rust cache and builds from a partial
restore each night until it keeps only the pinned toolchain too. That change is pull request #144,
an amendment to WP10's file, still held for the owner; until it merges, the workflow tests list the
lane's `session` job as the one known exception and fail once it gains the step. BUILD.md's
sections 4.6 and 4b.3 gained `prune-caches` and this cache policy in amendments #143 and #170.

Section 4.1's `serde_json` line and the root manifest agree since #157 (merged on 2026-11-07 as
e64fed4, from `amend/serde-json-float-roundtrip`), which turns serde_json's `float_roundtrip`
feature on in the root `[workspace.dependencies]` as `{ version = "1.0.154", features =
["float_roundtrip"] }`, the line #181 (merged on 2026-11-07 as e8ec56e) wrote into section 4.1 ahead
of it. Before it the feature reached the workspace only through `eileen-record`'s own manifest
(#155). #182 (merged on 2026-11-07 as 03d429b, also from `amend/serde-json-pin`) added `serde_json`
to the dependencies members never add features to (sections 3.1 and 4.1, check 15). The owner's
review of #157 is pending: AGENTS.md rule 8 gives a change to the root manifest's feature lists to
the owner, and #157 merged with no review by the owner, as did #181 and #182, which amend sections
3.1, 4.1 and 4b.3. On 2026-11-07 the owner was asked for a yes or no on the three after the fact. If
the owner declines #157, e64fed4 is reverted and an amendment puts section 4.1's line back to
`serde_json = "1.0.154"` and amends sections 3.1 and 4.1 and check 15 to match. Since #182 no member
may turn the feature on in its own manifest, so `eileen-record` may no longer keep it there, and
that amendment also says how `eileen-record` keeps its exact inverse.

Two follow-ups come after #157, in this order, and neither is WP0's. First, issue #185, closed by
#194, an amendment from WP3's lane because the file is WP1's: `crates/eileen-record/Cargo.toml`
reads `serde_json.workspace = true`, which is now required, and its comment that the line changes
once #157 merges is gone, so phase B's check 15 no longer waits on that crate. Then issue #186: WP3
makes the `stub_script` fuzz target's round trip exact. `round_trips` in
`crates/eileen-stub-harness/src/fuzz_entry.rs` compares with `before == after`, and `same`, which
lets two floats differ by up to `8 * f64::EPSILON` relative because serde_json ran without the
feature, goes with its doc comment. #157's test,
`eileen-contracts::it::wire::a_written_float_reads_back_exactly`, passed in CI with or without
#157's root entry while `eileen-record` kept its own feature, because CI builds the whole workspace
and that feature was unified into every crate. Built alone, it shows the change: throwaway probe
run 42395695216 ran `cargo test -p eileen-contracts --test it` on `main` with #157's test added,
which failed on its second case (`-6.481044486608049e-108` read back one unit in the last place
off), passed with `-p eileen-record` added to the same command, and passed alone with #157's root
entry. Since #194, the test's pass in CI depends on the root entry alone.

`wp0/desktop-result-contracts` gives WP5 a result type for each of the 28 operations on the
18 desktop tools. In `eileen-contracts`, `tools::desktop::output_schemas()` indexes the schemas
by tool name and operation tag for recipe references and schema hashes. The desktop snapshot
pins the result definitions and each operation's self-contained schema. The text walk starts
at each result because `ToolResult.output` wraps an opaque JSON value. Integration tests check
the operation tags against the inputs, keep private browser hosts out of results, distinguish
window states and new or reused app windows for undo, and enforce the volume range in both
directions on the wire.

Check 12 (`xtask/src/lint_repo/decisions.rs`) reads the decision log line by line. After the
title and introduction, every `## ` heading is a record's, `## D<n>. <title>`, and every line of a
record is in one of its fields: a top-level bullet `- <Field>: ...`, then indented lines and
nested bullets. The fields come in the order Date, Status, Supersedes and Amends (both optional),
Decision, Why, Consequences, Source, each once and none empty. The Date is `YYYY-MM-DD`. The
Status is `accepted`, `proposed` or `superseded by D<n>`, then optionally `; amended by D<n>`,
with lists joined by `, ` and `and` and notes in parentheses, which may nest. Every `D<n>` that
stands as a word outside fenced code, in a heading's title or a field, names a record of the log.
Numbers are sequential, each record one above the last, except across numbers that
`xtask/tidy/decisions.toml` lists as held, each with the pull request that holds it. An open
amendment holds its numbers until it merges: D87 and D88 belong to #169, and D89 to D94 merged
after it opened, so the file lists 87 and 88. A typed jump such as D940 for D95 still fails. The
check is not in CI yet, like the rest of `lint-repo`.

`cargo xtask tidy denylist-add` (`xtask/src/tidy.rs`) reads names from standard input, one per
line, and adds the salted SHA-256 of each to `xtask/tidy/denylist.toml` with the hash check 6
uses, so a listed name fails `lint-repo` in the text check 6 scans and the list never holds it. It
takes no arguments, so a name never lands in shell history, and no error repeats an argument. It
refuses by line number alone a line that check 6 could never match (no words, or more than its
longest phrase) and a line that is not UTF-8 or holds `?`, U+FFFD or a control character, the
marks a shell's re-encoding leaves, which would otherwise store the hash of a fragment. It keeps
the file's leading comment, refuses a list with a comment elsewhere that a rewrite would drop,
writes through a staging file only when something was added, and reports counts (added, already
listed, repeated in the input), never names. Seeding the real entries still waits for the owner,
who says each name in chat for an agent to pipe in on the owner's machine; this file will then
record how many entries were added.

Check 29 (`xtask/src/lint_repo/playbook.rs`) reads the playbook's numbered sections. One with no
numbered subsection holds the claims, so it needs a citation of the kinds section 4b.6 names: a
link to a Markdown report under `docs/research/`, a link to a decision record
(`DECISIONS.md#d<n>-...`), or a web link whose text gives the date it was read, or that sits in
a list item or table row with the date. A chapter's opening paragraph and the unnumbered parts
(how to use it, contents, references) need none, and a link to BUILD.md or OWNER-DIRECTION.md
is context, not a citation. Every relative link, citation or not, resolves to a file or folder
and, for a Markdown file, to a heading's anchor as GitHub forms it. A fence that never closes is
reported, since nothing after it is read. External links wait for check 5's nightly link
checker.

Check 17 (`xtask/src/lint_repo/fuzz.rs`) matches `fuzz/fuzz_targets/` against the `[[bin]]`
entries of `fuzz/Cargo.toml`, one to one, and follows each target's call of
`<crate>::fuzz_entry::<target>`, in code and not comments, through the manifest's path
dependencies to the function in that crate's `fuzz_entry` module. An entry whose input
parameter starts with `_` reads nothing yet, the stubs WP0 declared for other packages to fill
in; clippy's `used_underscore_binding` stops a real entry keeping that name. Any other entry
needs seeds in `fuzz/corpus/<target>/` and a call of `fuzz_entry::<target>` in its crate's
`tests/it/fuzz_corpus.rs`, declared in `tests/it/main.rs`. Every corpus stays under 16 KiB a
seed and 128 KiB in all (the largest, `stream_json_line`'s, is about 28 KB). A corpus or
regressions folder with no target is reported. The simulator's regressions are read in the
form `eileen-sim` writes, stricter than what it decodes, since xtask does not link the
contracts; `eileen-sim`'s own test decodes and replays them.

Check 20's scan (`xtask/src/lint_repo/actions.rs`) reads the workflows in `.github/workflows/`
(`.yml` and `.yaml`) and any composite action under `.github/` line by line, in the block style
they are written in, and skips the lines of `run:` scripts and other block scalars. A step or a
job written in flow style is reported rather than read. Every `uses:` is a local path, a
`docker://` image by `@sha256:` digest, or `owner/repo@<40 hex digits>` with the version in the
comment after it, the form Dependabot updates. Every workflow sets `permissions` at the top,
read-only (`{}`, `read-all` or scopes of `read` and `none`), since every job without its own
`permissions` gets that token; a job that writes names each scope, and `write-all` is refused at
either level. zizmor, the delegated half, audits everything else in a workflow, such as
template injection and checkout credentials. It runs as the first step of `hygiene`, which has
no condition, so every pull request gets it; it reports through annotations, because an upload
to code scanning would need `security-events: write`.

Check 21's scan (`xtask/src/lint_repo/spans.rs`) reads each crate's `src/` outside tests. A span
macro's name argument (after `target:` and `parent:`, and after the level for `span!`) and an
event macro's `name:` must be a path ending in `names::<CONST>`, where `<CONST>` is declared in
`crates/eileen-trace/src/names.rs` as a span or an event to match the macro. A literal, even one
equal to a declared name, is refused, because the names module keeps names as constants so that
a search finds every place that emits one. An event without `name:` is a log line and is not
checked. Test code is left out, as are a module declared under `#[cfg(test)]` and its folder.
The table half is `eileen-trace`'s: the `names!` macro writes each constant and its row of
`names::ALL` from one declaration, `names::tests` holds that every row has a parent rule and
every named parent is a declared span, and the schema check that simulation runs rejects an
undeclared span (`schema::tests::misplaced_undeclared_and_outliving_spans_fail`).

`cargo xtask deps-age --base <rev>` (`xtask/src/deps_age.rs`) takes each crates.io version that
`Cargo.lock` holds in the working tree and not at the base, and asks crates.io's API for the
crate's releases through `curl`, a second apart. A version published at least 14 days ago and
not yanked passes. A younger one passes under section 4.1's security-patch rule when it is on
the minor line of the version it replaces and a RustSec advisory's OSV record against that
version has it as a `fixed` event; GitHub's own records and withdrawn ones do not count. It
passes under D93 when the version it replaces is yanked, it is the oldest unyanked release
after that one, and no unyanked release past the period meets every requirement that the
dependents of the new version state, which `cargo metadata --locked` lists. A lock can hold
several versions of a crate, so the requirements on its other versions are left out. That last
part is how the check reads D93's "no release past the cooling-off period is unyanked":
`pin-project-lite` 0.1.12, 0.2.5 and 0.2.6 (2021) are still unyanked, and no dependent accepts
them. A crate new to the lock has no version it replaces, so neither exception applies to it.
CI runs the check in `hygiene`, after cargo-deny, only on pull requests whose `Cargo.lock`
differs from the base, so only those depend on crates.io and OSV answering.

`cargo xtask fuzz <target>... [--minutes <n>]` (`xtask/src/fuzz.rs`) copies the root
`Cargo.lock` into `fuzz/` (`fuzz/AGENTS.md`), then runs `cargo fuzz run` in `fuzz/` for each
target, with `RUSTUP_TOOLCHAIN` set to the nightly `fuzz/rust-toolchain.toml` pins (rustup hands
the root toolchain down to xtask's children through that variable, which outranks the file) and
`--target` set to this machine's triple (cargo-fuzz's prebuilt Linux release is a musl binary
and otherwise builds for musl, whose standard library the nightly lacks). libFuzzer writes what it
finds into `fuzz/target/fuzz-corpus/<target>/` and reads the committed seeds and regressions
alongside, so a run never edits the committed corpus; a failing input lands in
`fuzz/artifacts/<target>/`. A run is exclusive work, as a soak is, and `guard::run_side_by_side`
uses the machine it holds: as many targets at once as the guard gave compile jobs, each with a log
of its own in `fuzz/target/fuzz-logs/`. Memory is checked before each one starts. While others run,
too little of it only puts the next start off, so nothing that runs is stopped for it (BUILD.md
section 6.1). Each target has its minutes and 45 more, for the build it may wait for. One that
still runs then hangs: it is stopped and counts as failed, and the others go on.

The run ends with a report (`xtask/src/fuzz/report.rs`, also in `fuzz/target/fuzz-report.md`): the
inputs each target ran and the edges they reached, so that "clean" has a size, and for a failure
the panic or libFuzzer's error and the commands that replay it. The commands hold the failing input
itself unless it is over 4,096 bytes, and libFuzzer makes none longer unless a seed is, so they
work in another checkout and once the run's files are gone. A panic is replayed by the entry
crate's replay test, which needs no cargo-fuzz (a Linux target's is compiled only on Linux); a
hang, a leak, a blow-up of memory or a sanitizer's finding by a one-minute run, since those show
only there. A target that memory left no room for is listed as not started, never as clean.

`--build` builds every target, stubs too, to show that they build, so it does not optimize them
(cargo-fuzz's `--dev`) and takes one slot, not all. It runs on Linux only, since some targets call
WP10's Linux code. `ci.yml`'s `fuzz-build` job runs it on every pull request that changes code.
`--list` prints the targets to fuzz: those whose entry reads its input. A stub's does not (check
17), so a clean run of one would claim a parser that nobody has written, and a run refuses it by
name.

`--touched` prints those of the list that a branch's commits touch: its target file, seeds or
regressions, its entry crate (check 17's mapping) or a repository crate the entry crate depends on
directly, which is where a parser often lives (`speech_frame`'s, in `eileen-contracts`). A manifest,
lockfile or cargo setting that all targets build with touches every one of them, but a target added
to `fuzz/Cargo.toml` touches only itself, and a lockfile that moves no third-party version touches
none, so a pull request that adds a parser fuzzes that crate's targets and not all of them. Most
entry crates depend on `eileen-contracts`, so a change there touches most targets.

`fuzz.yml` is called by other workflows. Its `plan` job takes target names, `every` or `touched`,
refuses a wrong name or time before a runner starts, and gives each runner an hour's worth of
targets for its four processors: 24 of them at 10 minutes each, so all of them fit in two jobs,
which build the crates under the targets once each. The page of the run shows xtask's report, and
a failed job keeps the failing inputs, the logs and the report as an artifact. Posting the report on
the pull request would need a token that can write, which a fork's run does not get. An input can
print anything, so GitHub follows no command in a run's output. `long.yml` can fuzz any commit, a
fork's too, from a run that belongs to `main`, and what runs for `main` may write the caches that
`main` and every pull request restore; `cache-mode: none` takes that away. cargo-fuzz comes from its
GitHub release, checked against the SHA-256 recorded at the first download (the release publishes no
checksum). `long.yml` calls `fuzz.yml` through GitHub's `$/` syntax, which names this repository's
file at the commit the run is for; zizmor asks for it, and check 20 now accepts it beside `./`. The
`fuzz-10m` label has to exist in the repository for maintainers to add it, and so does `sim-30m`.

The inputs that fuzzing finds outlive the night, in an artifact of `main`'s nights, `fuzz-corpus`,
with a folder for each target. Every run of `fuzz.yml` starts from the newest one, so a change to a
parser meets all that the nights have found. Only a night of `main` on itself adds to it: each
runner prunes the inputs of its targets and hands them on, and the `corpus` job puts them in the
place of what these targets had. The others keep what they have. `.github/actions/fuzz-corpus` finds
the newest once in `plan`, so that all runners of a run start from the same, and once more in
`corpus`. If another run has kept one in the meantime, or somebody starts a night again, `corpus`
takes nothing away, and the prune of the next night drops what is then too much.

A night gives every target 20 minutes, where the plan has 10 and, once a week, an hour for the hot
ones. Nights that go on from each other do as much as one long run, so this is more time than both
for every target. It tells of a find the next morning, and nobody has to say which targets are hot.

`cargo xtask fuzz --prune` is libFuzzer's merge (`xtask/src/fuzz/prune.rs`): from the smallest input
to the largest, it keeps each one that reaches something new. libFuzzer leaves out an input that
fails and still says the merge went well. While a parser is broken, that would lose what it fails
on, which can be every input there is. So if one fails, all of them stay and the prune fails, and
the nights stay red until the parser is repaired. All of them stay as well if libFuzzer says that it
has kept more than it has written, which it does when the disk is full. The merge reads only what
was found: with the committed inputs in it, which runs find again, libFuzzer counted some twice and
wrote them once. That looked like a full disk for 33 of 39 targets when their inputs were pruned a
second time, and for none without.

`cargo xtask sim --minutes <n> [--profile <name>]` runs random seeds of the simulator
(`xtask/src/sim.rs`); without `--minutes`, `sim` hands its arguments to `eileen-sim`. It builds the
simulator optimized, with its assertions still in, and runs as many seeds at once as the guard gives
compile jobs, each a process of its own. The next seed is always of the profile that has had a
processor for the shortest time, until each has had its minutes. The handoffs to screen drivers and
the outside agents each count as a profile here too, so the eight of them take 60 minutes at 30
minutes each with four seeds at once. One seed of a profile in ten runs twice and has to give the
same trace. A seed that still runs after 5 minutes hangs and has failed, and ten failures end a
profile. The guard looks at memory every 10 s, and no seed starts while there is too little. The run
ends with a report, also in `target/sim-report.md`: how many seeds of each profile passed and, where
one failed, the seed that did so in the fewest steps, what it printed last and the command that
replays it. What every failed seed printed stays in `target/sim-logs/` until the next run.

`simulator.yml` is called by other workflows, as `fuzz.yml` is, and like it has a token that can
only read, uses no cache and shows xtask's report on the page of the run. It runs on Linux and on
Windows, each with seeds of its own. `long.yml` and `nightly.yml` call it. Its first run with every
profile at 30 minutes, on 2026-12-24 at `0d854d27`, ran 71,563 seeds on Linux in 55 minutes and
30,881 on Windows in 59, and none failed.

`cargo xtask failures <log>` (`xtask/src/failures.rs`) prints what went wrong according to a job's
log from GitHub or the saved output of a test run. For each step that failed it is the first of
these that the step printed: the report that a long run of xtask ended with, which now follows a
line that says where it is kept; the tests that failed, each with its panic and, where tests were
repeated, how many of the rounds it failed in; or its last lines, which also follow the others when
the step went on after them. The text is Markdown for an issue, of 20 kB at most, and anything can
be printed to a log. So all that comes from the log is in code, where GitHub looks for no person,
link or issue, and it is printable ASCII without what would end that code. The fuzz target `job_log`
holds the reader to that (`xtask/src/fuzz_entry.rs`).

`nightly.yml` is the nightly lane. On Linux, Windows and macOS it runs every test once, with the
exhaustive turn-taking search at depth 12 where a pull request's stops at 6, and then the same
tests again and again for 25 minutes, twice as many at once as the runner has processors. The
simulator's tests and the echo canceller's are not repeated, since they give the same result each
time. A test that fails is tried twice more, and one that then passes fails the run all the same.
The other parts are the audio ring's loom models, `simulator.yml`, `fuzz.yml` over every target and
cargo-deny with every feature on. No job restores a cache, so each night also builds everything
from nothing, which no other lane does.

The lane's last job tells of what failed, with `cargo xtask nightly-report`
(`xtask/src/nightly.rs`). Each part of the night that failed has an issue labelled `nightly`, and
one that fails again adds a comment to it. One issue labelled `flake` tells of what failed in CI on
`main`, test by test. Most of what `main` gets passed these checks in the merge queue just before,
so a test that fails there mostly fails only now and then, and has nothing to do with the pull
request it hits next. One that fails every time is broken: for a change of docs alone the queue
skips the tests. A run of CI is new until the report links to it in a `flake` issue, open or closed,
so a night that is missed loses none and one that runs twice repeats none; what anyone else writes
there does not count. A run that passes when somebody starts it again is not seen. No issue is
closed for a night that passes. Both labels have to exist in the repository.

`weekly.yml` is the weekly lane, on Sundays. Its last job is `cargo xtask weekly-report`
(`xtask/src/weekly.rs`). When half of the last seven days' runs of CI for pull requests took longer
than 15 minutes, an issue labelled `weekly` says so, and what the ten runs around the middle one
waited for: the jobs that ended last, how long these ran and how long they had waited for a runner
before. GitHub lists no more than a thousand runs for one question, fewer than a busy week has, so
the report asks again from the oldest one it was given. This label has to exist too. `nightly-report`
and `weekly-report` ask GitHub through the same few functions (`xtask/src/github.rs`).

The other jobs of `weekly.yml` look for mistakes that no test would notice. cargo-mutants makes one
small change to the code at a time, such as `>=` for `>` or another return value, and runs the
tests. When they all pass, nothing checks what was changed. The job `plan` takes the code that
`main` got since the last scheduled run that went well, without the crates that only tests use, what
the fuzz targets check (`fuzz_entry`) and what Linux does not compile, and picks one change for each
line, at random. The compiler says which files it has read. In these, `cargo xtask weekly-plan`
(`xtask/src/weekly/plan.rs`) finds what stands under a `#[cfg(...)]` that is false on Linux. A
change is left out if that is all it replaces, and kept if anything it replaces is compiled. The
jobs `mutants` share the rest, up to 600 each and 12 of them. A job goes from crate to crate in
random order, for 3 hours at most, and tries each change with the tests of its crate. What went
unnoticed then is tried again until 5 hours are up, with the tests of every crate that can notice:
those that use the changed one and, where it may be part of a program, `eileen-cli`,
`eileen-shell-linux` and `eileen-speech`, whose tests start programs of other crates. A crate that
nothing uses has no second look, since its own tests are all that there are. What no test notices
goes into an issue labelled `weekly` (`xtask/src/weekly/mutants.rs`): how many changes each crate
had, and the functions with the most that went unnoticed, 7 for each crate. The artifacts of the
jobs list them all, with their diffs. The issue also counts what did not compile, what only the
tests of its own crate were tried on, and what was not tried at all. None of that is tried again the
week after, and neither is code that has not changed. For either, start the workflow by hand with an
earlier commit as `since`. Doc tests are not run, and what `cfg!` keeps for Windows or macOS is
compiled and changed without anybody noticing. Only these jobs run cargo-mutants, on runners that
are thrown away, and what it starts is fenced in there: a changed program can fill the memory, start
others without end or kill every process that it finds. So each build and each run of the tests gets
three quarters of the memory and 10,000 processes (a cgroup) and sees only its own (a PID
namespace), all of which end with it. A change that would have taken the runner along fails its
tests in there, as it should. What it has left is gone before the next one: temporary files, and
those in the source tree, where a property test keeps a case that fails.

`wp12/remove-node-lane` takes out of WP0's workflow and xtask what an import of OpenHarness's
code needed, since decision D96 leaves that import unmerged: the Node lane, `lint-repo`'s host
check and that check's fuzz target. `plan` keeps running the Rust lanes when a pull request
reaches the files API's limit of 3,000, and the workflow fixtures still exercise both events and
the aggregate (`xtask::workflows::tests::lanes`).

WP13's A0 amendment adds `logic-macos` to WP0's workflow on the `macos-15` arm64 image
([MACOS.md](../MACOS.md) section 6), with the `macos` cache key and its pending snapshots.
Every saving job now dates its cached artifacts with `touch -t`, which macOS's BSD `touch`
accepts. `xtask::workflows::tests::macos` checks the job against `logic-linux`.

`wp0/machine-contracts` (pull request #191) lays the machine profile's foundations of section 2.16
as one pull request, so the lanes that read and write the profile build against fixed shapes:

- `eileen-contracts::machine`, with every type of section 3.3.17, is pinned from the start
  (`modules.toml`: `provisional = false`, `pinned_by = "WP0"`, which keeps
  `wp0_pinned_exactly_the_slice_modules` true of phase A). The pinned `core_io` gains
  `Input::Machine(MachineEvent)` and `Effect::Machine(MachineCmd)` with `EffectFamily::Machine`,
  the pinned `bus` gains `BusEvent::MachinePlanChanged`, the provisional `hud` gains
  `HudPanel::Machine(MachineView)` and `Indicators.machine`, which replaces `low_memory`, and the
  provisional `config` gains `MachineConfig`, `CheckKind::MachineFit` and the `auto` forms of the
  fitted keys. `AutoOr` in `config/auto_or.rs` recognises only the string `"auto"` as a reset,
  then tries the setting's type so a named precision such as `int8` still works. Resetting
  `speech.asr` or `speech.embed` gives the same `None` as omitting it. The snapshots came from
  the two CI runs listed under acceptance 13.
- `eileen-platform` holds `MachineProbe` and `FakeMachineProbe`, whose three fixture machines
  (`FixtureMachine::owners_shape`, `one_class_laptop`, `desktop`) each carry a fact set, a week of
  hourly summaries in `memory-hours.jsonl` form (161 hours of 720 samples and, after each night's
  start, seven of 120 that `usual` leaves out) and the `UsualMemory` that week gives: 800 MB plus
  1,000 MB of the plan's items (usually 1.8 GB free), 500 plus 400 (0.9 GB) and 12,800 plus 1,200
  (14 GB). The fake keeps simulated time on `ManualClock` and takes `eileen-stdx` exactly as #77
  does, so whichever of the two merges second keeps one copy of those manifest lines.
  `AudioEndpoints::endpoints` and `watch_endpoints` have default bodies that answer `Unavailable`,
  so WP4's `eileen-audio-win` and WP10's `eileen-audio-linux` need no edit.
- `eileen_buildguard::samples` owns `memory-hours.jsonl` in `samples/hours.rs`, and the module's
  unit tests moved to `samples/tests.rs` to keep `samples.rs` under check 16's 800 lines. `Usual`
  keeps `available_mb` (the 25th percentile of hourly medians of available memory) separate
  from `plan_items_mb` (the median of the hourly values for the plan's own items). `free_mb()`
  adds them once. An hour's timestamp marks its end, so an hour ending exactly seven days ago
  falls outside the week and cannot supply the 24th qualifying hour. For `headroom_p10_mb` the
  guard takes the 25th percentile of the hourly 10th percentiles of commit headroom.
  The guard's `Env` carries `logical_cores`, which xtask reads from
  `std::thread::available_parallelism`. This limits both the job count chosen by memory and the
  count inherited by a nested command that reuses the holder's slot.
- WP1's `Core::step`, `trim::setup_kind` and the simulator's world handle the new variants
  without making planning decisions. WP1 decides whether a trimmed recording keeps
  `MachineEvent::Facts` and `Usual` when the core starts using them.
- WP2's driver (#184) merged while this pull request was open, with an exhaustive match over
  `Input` that names each input's kind on the `core.step` span. Section 6.4 has the driver step
  every input unchanged and route each effect by family, and gives it no handling of its own for
  the machine profile (that is `eileen_runtime::machine`, a component), so the narrowest reading
  is one arm, `Input::Machine(_) => "machine"`, the variant's serde name as every other kind
  uses. The driver's tests cover it
  (`driver::tests::a_machine_input_reaches_the_core_unchanged_under_its_own_kind`), and
  `EffectFamily::Machine` joins their list of every family, so
  `each_family_reaches_the_component_that_accepts_it` routes a `MachineCmd` too.

The WP1 and WP2 matches must stay exhaustive when the variants land. The changes to those
packages need a separate owner-reviewed amendment before #191 can merge (section 6.1).
- `wp0/open-route` (feature, decision D102): `eileen_contracts::jobs::Route` is an open name of
  at most 31 bytes held inline, so it stays `Copy`, instead of a list of five. `Route::CLAUDE`,
  `CODEX`, `GROK`, `DEEPSEEK` and `LOCAL` are constants and the text on the wire is unchanged. A
  name that breaks `^[a-z][a-z0-9-]{0,30}$` is refused where it is read; one this build does not
  know is kept and shown by its own name, `worker_for` and `brain_for` answer `RouteUnavailable`
  for it, and the user can say it to pick a job ("GitHub Copilot's job" for `github-copilot`).
  The brain's tool schema gives the known names as examples, no longer as the only values. Read
  first: `Method` in the `http` crate (constants over an open name), the ACP registry's id rule
  (46 agents on 2026-12-23, the longest id 18 characters), Zed's `AgentId` and the "unknown"
  members of the AWS SDK's enums. Better here: a name has one form only, so a known route can
  never also be an unknown one with the same text. Tests:
  `jobs::route::tests::{route_names_are_defined_once_and_only_claude_is_built,
  a_route_this_build_does_not_know_is_read_and_written_back_whole,
  a_name_outside_the_rule_is_refused, the_schema_and_the_error_state_the_length_that_is_read,
  names_that_keep_the_rule_round_trip_and_sort_as_text}`,
  `eileen-harness`'s `tests::only_the_claude_route_has_a_worker_driver` and `eileen-core`'s
  `lifecycle::tests::plain_words_drop_articles_filler_and_possessives`. Still open: drivers for
  any route but Claude; the sound of a name that is not said as it is written; a warning with the
  setting's line when a configured route has no driver (WP7's settings loader), since a mistyped
  name now parses; and a name that looks like an API key (`sk-` and 20 more characters), which the
  store's redactor would blank, so its job could not be read back.

## Acceptance records

Acceptance 4 (its fake-memory half), 5, 6 and 12 passed in pull request #73's CI run on its
head ecd80d2, run 40162319168: `logic-linux` ran 640 of 640 tests on `ubuntu-latest` and
`windows-test` 311 of 311 on `windows-latest`. The tests, by acceptance clause (crate-relative
paths; `it::` is a crate's integration test target):

- Acceptance 4, in `eileen-buildguard`: slot 0 at 1.3 GB with low paging and 2 jobs, with its
  holder recorded (`it::admission::slot0_is_admitted_at_1_3_gb_with_low_paging_and_two_jobs_and_records_its_holder`);
  refused while paging is high, then exit 75 after `--wait-max`
  (`it::admission::slot0_is_refused_while_paging_is_high_and_exits_75_after_wait_max`); slot 1
  refused below its requirement, also when the free slot is slot 0
  (`it::admission::slot1_is_refused_below_its_requirement`,
  `it::admission::a_second_build_on_slot0_meets_slot1s_requirement_while_slot1_runs`); 2 jobs at
  2.0, 2.4 and 2.5 GB and never fewer as memory rises
  (`admission::tests::jobs_are_two_up_to_two_and_a_half_gigabytes`, the property test
  `admission::tests::jobs_never_fall_as_memory_rises`); a decision from 30 s of fresh shared
  samples (`it::admission::a_command_with_fresh_shared_samples_decides_without_sampling`); a
  sample from another process read back, and two processes writing one paging window leaving one
  line (`it::processes::a_sample_appended_by_another_process_is_read_back_by_recent`,
  `it::processes::two_processes_appending_one_window_leave_one_line`); `baseline()` reading back
  the keys (`it::admission::baseline_reads_back_the_keys_slots_baseline_wrote`); the baseline
  leaving out slot-held samples, with a re-check limit of at least twice slot 0's and a 1 GB
  floor (`baseline::tests::slot_held_samples_are_left_out`,
  `baseline::tests::the_recheck_limit_is_at_least_twice_slot0_and_the_floor_at_least_a_gigabyte`);
  the headroom refusal
  (`it::admission::slot0_is_refused_when_headroom_minus_the_estimate_is_under_the_floor`); the
  bounded re-check (`it::admission::a_recheck_past_its_wait_max_releases_the_slot_and_exits_75`);
  `--kill-stale` (`it::processes::kill_stale_frees_a_dead_holders_slot`); and, on Windows, no
  `rustc` left after xtask is killed (`it::processes::killing_xtask_mid_build_leaves_no_rustc_running`).
- Acceptance 5, in `eileen-supervisor`, on Windows: `tests::killing_the_job_kills_the_grandchild`
  and `tests::the_guard_spawn_outlives_its_parent`. The second test does not yet check that its
  parent sits outside every kill-on-close job, which depends on the Job Object the test runner
  holds each test in; the second review's nit on it stays open for phase B's `user_launch`,
  whose own Windows test needs the same job reading.
- Acceptance 6, in `eileen-trace`: `it::canary::fake_secrets_never_reach_disk_or_a_dump` and
  `it::canary::fake_secrets_never_reach_the_console`, joined in pull request #75 by
  `it::canary::no_home_folder_reaches_disk_or_a_dump`.
- Acceptance 3, from `wp0/stubs` (pull request #96; CI run 40217929368 on ce4dd65 green on
  `ubuntu-latest` and `windows-latest`): every stub builds on both OSes with its native
  dependencies under target tables, and the `hygiene` job's `cargo deny --locked check` passes
  with the `webpki-roots` exception and D78's three ignores; `eileen --version` runs
  (`eileen-cli::it::process::eileen_version_runs`); every subcommand of section 3.5 exists and
  says it is not built yet (`eileen-cli::it::commands::every_command_of_section_3_5_says_not_built_yet`,
  `eileen-cli::it::process::a_command_says_it_is_not_built_yet_and_fails`); the stub shim
  answers `initialize` within 100 ms once it is up
  (`eileen-shim::it::process::the_binary_answers_initialize_within_100_ms`).
- Acceptance 12, in `eileen-platform`, on both runners: `it::machine::the_golden_vector_is_stable`,
  `it::machine::windows_guid_form_and_linux_form_give_one_hash`,
  `it::machine::a_cloned_image_with_two_install_ids_gives_two_hashes`,
  `it::machine::an_unusable_os_id_gives_the_install_id_only_hash` and
  `it::machine::file_identity_reads_etc_then_falls_back_to_dbus`.

Acceptance 13 passed in pull request #191's run 42403291607 on its head 3573cea: `logic-linux`
ran 1,814 of 1,814 tests on `ubuntu-latest` and `windows-test` 1,280 of 1,280 on
`windows-latest`, with clippy clean on both. The snapshots came from runs 42402150037 and
42402719544, whose only failures were the snapshot tests this pull request changes. By clause:

- In `eileen-contracts`, the `machine` snapshot pinned and the `core_io`, `bus`, `hud` and
  `config` snapshots updated (`it::schemas::machine_matches_its_snapshot` and the four others),
  the text walk covering the module (`it::text::free_text_is_wrapped_or_allowlisted`,
  `it::text::the_machine_profile_s_names_are_wrapped_and_its_plain_strings_listed`), and
  `machine::tests::performance_cores_is_six_for_the_owners_shape` and
  `machine::tests::performance_cores_is_four_for_the_one_class_laptop`.
- In `eileen-platform`, `it::machine_probe::the_three_fixture_machines_round_trip_through_facts_toml`,
  `it::machine_probe::each_fixture_week_holds_the_usual_memory_it_names` and
  `it::machine_probe::facts_past_its_deadline_answers_deadline_exceeded`.
- In `eileen-buildguard`, `it::processes::two_processes_appending_one_hour_leave_one_line`,
  `samples::tests::hour_lines_past_30_days_are_dropped`,
  `samples::tests::usual_is_the_25th_percentile_of_hourly_medians_with_plan_items_added_back`,
  `samples::tests::usual_leaves_out_hours_under_360_samples`,
  `samples::tests::usual_is_none_with_fewer_than_24_qualifying_hours` and the property test
  `admission::tests::jobs_never_exceed_logical_cores_and_never_fall_as_memory_rises`, which
  checks 2, 4, 8 and 22 cores in every case.

On 2026-12-12, [run 48982488332](https://github.com/Sixteen1-6/eileen/actions/runs/48982488332)
for #191 at 38effb6 passed 1,834 tests on Linux and 1,300 on Windows, including the driver's
machine input and effect routing tests. Clippy passed on both.
[Hygiene on #191](https://github.com/Sixteen1-6/eileen/actions/runs/48982488332/job/150658349497)
failed on three `serde_json` advisories and four yanked releases. The update to 88a96d3 takes
the pins from #219. It moves `serde_json` to 1.0.157, `pin-project-lite` to 0.2.19 and
`serde`, `serde_core` and `serde_derive` to 1.0.228. Only `eileen-platform`'s three dependency
entries differ from `main` in the lockfile. The unused `RUSTSEC-2026-0410` ignore produced
the same warning in [main's passing hygiene job](https://github.com/Sixteen1-6/eileen/actions/runs/49020588379/job/150781014597).

On macOS, `cargo xtask lint-repo` reports the same 23 findings as 88a96d3. On both trees the
build guard tries to open `/proc/vmstat` before a build slot can be granted. macOS memory
admission belongs to WP13 phase A1 (section 6.14).

Acceptance 7 passed in pull request #98's run 40223792187: `logic-linux` ran the simulator's 12
pull request seeds twice each with `--doublecheck` (one trace hash per seed) in 61 s including
the simulator's build, under the 90 s budget; locally the runs themselves take under a second.
On CI the step runs the binary directly, since runners are not build-guarded; `cargo xtask sim`
runs the same command under the guard on the owner's PC.

## Switching main's required checks

On 2026-10-21 `main` required `test (3.12)` and `test (3.13)`, both from GitHub Actions (app id
15368), with `strict` on (read with `gh api repos/Sixteen1-6/eileen/branches/main/protection`). The
order of the switch, from BUILD.md sections 3.2 and 6.2:

1. Push `wp0/ci-bootstrap` with the Python workflow still present, as
   `.github/workflows/python-scaffold.yml`, so the old checks keep reporting.
2. Wait until `all-green` and `pr-meta` have reported on the pull request.
3. Switch the required checks (owner answer 2 authorises the assistant to run this):

   ```sh
   gh api --method PATCH repos/Sixteen1-6/eileen/branches/main/protection/required_status_checks \
     --input - <<'EOF'
   {"strict": true, "checks": [{"context": "all-green", "app_id": 15368}, {"context": "pr-meta", "app_id": 15368}]}
   EOF
   ```

   Then confirm it:

   ```sh
   gh api repos/Sixteen1-6/eileen/branches/main/protection/required_status_checks \
     --jq '[.strict, (.checks[].context)]'
   ```

   which prints `[true,"all-green","pr-meta"]`.

4. Set the squash default to the pull request title and description. It already read `PR_TITLE`
   and `PR_BODY` on 2026-10-21; the command is idempotent:

   ```sh
   gh api --method PATCH repos/Sixteen1-6/eileen \
     -f squash_merge_commit_title=PR_TITLE -f squash_merge_commit_message=PR_BODY
   ```

5. Push the commit that deletes the Python scaffold (`src/`, `tests/*.py`, `pyproject.toml`,
   `python-scaffold.yml` and the Python lines of `.gitignore`), and merge on green.

Done on 2026-10-21 in that order. On pull request #13's first run (`all-green` and `pr-meta`
green, `test (3.12)` and `test (3.13)` green beside them) the PATCH above ran and the read-back
printed `[true,"all-green","pr-meta"]`, both with app id 15368. The full protection, read before
and after, differs only in those checks: `strict`, enforce admins, linear history, conversation
resolution, no force pushes and no deletions are unchanged. The squash default command returned
`PR_TITLE` and `PR_BODY`. Acceptance 1's last clause, the next pull request going green with no
Python job, held on `wp0/contracts`: pull request #15's first run (run 39580553639) passed
`all-green` and `pr-meta`, the two required checks, and ran no Python job.

## Steps for the later phase A pull requests

- `wp0/contracts`, `wp0/base-crates` and `wp0/stubs` each add the `[workspace.dependencies]` line
  of every crate they create, `name = { path = "crates/<name>" }`, beside the `members` entry.
- After `wp0/stubs` merges, check that Dependabot's next `cargo` run finishes (the repository's
  Insights, Dependency graph, Dependabot tab) and record it here.
- `wp0/stubs` lists the publish date of every package it adds to `Cargo.lock` in its
  description, and any package younger than 14 days that no section 4.1 pin names is held back
  with `cargo update -p <name> --precise <version>` to its newest older release, or named in the
  description with the reason it stays. (Done in pull request #96. No stub uses `shuttle` or
  `shuttle-tokio`, so WP2's first use locks them, under the same rule.)
- After `wp0/stubs` merges, pull request #77 (`wp0/platform-file-deadlines`) adds `Deadline` to
  `Apps`, `RecentSources` and `ShellHost` methods that the `eileen-apps-win` and
  `eileen-shell-win` stubs implement, so it updates those two stubs' signatures before it
  merges; only its Windows lanes would show it.
- The next amendment of section 4b.3 adds the `zip` ban `deny.toml` carries since `wp0/stubs`
  (`zip` only as a direct dependency of `sherpa-onnx-sys`, so D78's ignores cover nothing
  else) to the text and to D78's consequences. (Done in pull request #101.)
- `cargo xtask build -r` and `--profile release`, and the same flags on `check`, `test`,
  `clippy` and `insta`, take both slots like `--release` since `wp0/release-slots`.
- The fuzz workspace builds from a copy of the root `Cargo.lock` (`cp Cargo.lock fuzz/`), so its
  versions are the root ones that cargo-deny and the cooling-off rule check; its one extra
  package is `libfuzzer-sys` 0.4.13 (2026-06-04, `(MIT OR Apache-2.0) AND NCSA`), a development
  tool never shipped. Phase B's fuzz job copies the lock before `cargo fuzz build`.
- `fuzz/Cargo.toml`'s header comment said each target calls a `fuzz_entry` function "of the
  crate that owns the parser". Since `amend/wp4-audio-settled` (#180), `fuzz/AGENTS.md` and
  `fuzz/README.md` put the entry in a crate that builds on Linux owned by the package BUILD.md
  section 4.7's table names (`speech_frame`'s in `eileen-speech`, its parser in
  `eileen-contracts`). The next pull request that changes `fuzz/Cargo.toml`, phase B's fuzz job
  or a new target, brings the comment into line; #180 left it, since a change to any
  `Cargo.toml` selects every CI class for a comment. (Done in pull request #189. #156 changed
  the comment first and kept the clause.)

- `wp0/xtask` wires the build guard `wp0/base-crates` built: `acquire` with
  `SystemMemory::new(&RealClock)`, `Store::machine()`, `disk::free_disk_gb` of the worktree and
  `EILEEN_BUILD_SLOT_HELD` from the environment; the ticket's `env()` on every cargo it starts
  through `spawn_cargo`; `Ticket::recheck` before each invocation and `Ticket::sample` as the
  10 s tick of `CargoChild::wait_ticking`; the reason and holders printed by the `report`
  callback; exit code 75 from `Refusal::exit_code`. `slots` prints `slots::list`, `--kill-stale`
  runs `slots::kill_stale`, `--baseline` samples every 5 s into the store and writes
  `compute_baseline`'s result with `Store::write_baseline` (warning below four hours from
  `baseline::hours_covered`), `--pressure` calls `pressure::pressure`, and `desktop-lock --hold`
  takes `acquire_desktop`.
- `wp0/xtask` also keeps the guard's log that acceptance 4's owner's-PC half reads ("the guard's
  log shows at least one refusal"): `eileen-buildguard` writes none, so xtask appends one line
  per admission and per refusal (the time, the slot or slots, the reason, the job count, and the
  window's paging average, lowest headroom and available memory) to a machine-wide JSON-lines
  file under `samples::machine_root()`, and the acceptance record is taken from it.
- `cargo xtask lint-repo` stays out of CI in phase A. On `main` after `wp0/xtask` it finds the
  root `AGENTS.md` and `CLAUDE.md` missing, which `wp0/guidance` adds; `# Owns` sections of more
  than three bullets in `eileen-apps-linux`, `eileen-dbus-linux` and `eileen-shell-linux`; and
  check 14 at `crates/eileen-dbus-linux/src/testing.rs` lines 70 and 74 (`Command::new` outside
  the sanctioned sites). Those three crates are WP10's, so WP10 fixes them, and the CI step
  joins once the tree is clean. Until then `cargo xtask pre-push` reports `lint-repo`'s findings
  without blocking the push, and `cargo xtask ci` (acceptance 1) passes only once they are
  fixed; phase B makes the hook block when it adds `lint-repo` to CI.
- Check 16 in `wp0/xtask` covers `#[ignore]` and `#[should_panic]` (also under `cfg_attr`) and
  real sleeps in test code. Its other half, that owner's-PC and real-Claude tests live only in
  `owner_pc::` and `real_claude::` modules (section 4.7), needs a way to tell such a test from
  its code and arrives with phase B's full check set.
- `eileen-sim`'s input generator draws `timer` inputs with made-up timer IDs, which only works
  while the stub core sets no timers. WP1, whose core sets them, draws timer firings from the
  world's pending timers instead (or leaves them to `World::advance`).
- Check 14's list of `#[expect(clippy::disallowed_methods)]` functions after `wp0/base-crates`,
  which differs from section 4b.2's shorter names: `eileen_stdx::clock::SystemClock::now` and
  `::system_now`, `eileen_stdx::ids::OsIds::ulid` (its `Ids` impl),
  `eileen_stdx::thread::spawn_named_with_stack` (which `spawn_named` calls) and
  `eileen_stdx::thread::sleep`, `eileen_rt::task::spawn_raw` and `eileen_rt::task::spawn_blocking`,
  `eileen_supervisor::child::base_command`, and `eileen_buildguard::clock::instant_now`,
  `eileen_buildguard::clock::system_now`, `eileen_buildguard::clock::RealClock::sleep` (its
  `Clock` impl) and `eileen_buildguard::spawn::spawn_cargo`.

## Surprises

- schemars gives every instantiation of a generic type the same schema name and resolves the
  clash with a numeric suffix (`Envelope2`, `Envelope3`), which would make snapshots depend on
  registration order. `Envelope` carries `#[schemars(rename = "Envelope_{E}")]`, and the test
  `every_definition_has_one_owner` fails on any definition no module registered.
- Doc comments become schema descriptions, so editing a doc comment in a pinned module changes its
  snapshot, which makes it an amendment like any other contract change.
- clippy reads integration-test helpers as ordinary code (no test allowances, and
  `tests_outside_test_module` fires) unless each module of `tests/it/main.rs` is `cfg(test)`.
- The first lock of the contracts' dependencies took `pest` 2.9.4 (through `insta`'s
  `redactions` feature), 2026-10-16, which also brought `stacker`, `psm`, `cc` 1.9.0 and
  `find-msvc-tools` 0.1.15, all inside the 14-day window, and `libc` 0.2.191 (2026-10-16). They
  are held back with `cargo update --precise` to `pest` 2.9.2 (2026-09-21) and `libc` 0.2.190
  (2026-10-02); `pest` 2.9.2 needs none of the four build crates.

- Cargo refuses a workspace member path or glob that matches nothing, so the root manifest lists
  only `xtask` for now. `crates/*` joins with the first crate (`wp0/contracts`) and
  `tools/repo-tools` with phase B.
- Cargo accepts `[workspace.dependencies]` path entries for crates that do not exist yet, but
  Dependabot does not. Its cargo file fetcher (`cargo/lib/dependabot/cargo/file_fetcher.rb` in
  dependabot-core, read on 2026-10-21) fetches `<path>/Cargo.toml` for every workspace dependency
  and stops the whole run with "path dependencies not reachable" when one is missing. So the
  internal lines join with their crates, as `members` does, instead of all at once.
- nextest refuses a `package()` or `binary_id()` filter term that matches no workspace member, so
  the two overrides in `.config/nextest.toml` keep only their test-name terms until `wp0/stubs`
  creates the crates they name.
- `toml` 1.1.8 does not depend on `toml_edit`, so section 4.1's rule for it (the version `toml`
  depends on) names nothing. The pin follows the 14-day rule instead: `toml_edit` 0.25.15
  (2026-09-11). Its requirements accept the `toml_datetime` 1.1.2, `toml_parser` 1.1.5,
  `toml_writer` 1.1.3, `serde_spanned` 1.1.2 and `winnow` 1.0.4 that `toml` 1.1.8 locks, so the
  tree holds one copy of each. 0.25.16 and 0.25.17 (2026-10-08 and 2026-10-09) are inside the
  window.
- Section 4.1 names `shuttle` 0.9.7, but crates.io dates it 2026-10-14, inside the 14-day window.
  The rule wins: `shuttle` 0.9.5 (2026-10-01), `shuttle-tokio` 1.0.0 (2026-09-04), `syn` 2.0.119
  (2026-07-15) and `rtrb` 0.4.0 (2026-08-17, the newest release; 0.3.5 is a later backport).
- A version requirement in `Cargo.toml` is a caret range, and the first lock takes the newest
  release in it, so a cooled-off choice holds only when it is written exact. `shuttle = "=0.9.5"`
  and `toml_edit = "=0.25.15"` are exact (the first lock would otherwise take `shuttle` 0.9.8,
  2026-10-20, and `toml_edit` 0.25.17); `syn` 2.0.119, `rtrb` 0.4.0 and `shuttle-tokio` 1.0.0 are
  the newest releases in their ranges, and Dependabot proposes bumps of exact requirements too.
  The pins hold direct requirements only: transitive packages lock at their newest compatible
  release (this branch's lockfile has `syn` 3.0.9 of 2026-10-12, through `serde_derive`), which
  the `wp0/stubs` step above and phase B's `deps-age` check cover.
- `cargo deny check` passes on the current tree with one warning per allowed license the tree does
  not use yet, IJG and the `webpki-roots` exception included. Whether `ring`'s `Apache-2.0 AND
  ISC` passes is confirmed when `wp0/stubs` brings it into the tree.

- Base crates: Windows file locks are mandatory, so no other process can read a record written
  inside a locked file. Each build slot's holder record (PID, worktree, command, start) lives
  beside its lock, `build-slot-0.holder` next to `build-slot-0.lock`, and is removed on release;
  `slots --kill-stale` removes the record of a slot whose lock the OS released when its holder
  died. Section 6.1 rule 1 said the lock file records the holder, so the one-line amendment
  `wp0/holder-records-amendment` (pull request #22, merged 2026-10-21) moved the record beside
  its lock and named `samples::slot_held_now` in the samples interface (below).
- Base crates: the `windows` union of section 4.1 lacked two features process-wrap turns on:
  `Win32_System_IO` from its `job-object` feature, and `std` from its `windows` dependency,
  which keeps `windows`' default features. Without them a build with the supervisor and a build
  without it would have compiled `windows` twice; both joined the union. `windows-sys` 0.61.2
  had the same shape: tokio (`net`, `process`, `signal`), mio and socket2 turn on
  `Wdk_Foundation`, `Wdk_Storage_FileSystem`, `Wdk_System_IO`, `Win32_Networking_WinSock`,
  `Win32_System_IO`, `Win32_System_Pipes`, `Win32_System_SystemServices`,
  `Win32_System_WindowsProgramming` and `Win32_System_Console`, and the test tools (insta's
  console, tempfile, rustix, errno, winapi-util) `Win32_System_Diagnostics_Debug` and
  `Win32_UI_Input_KeyboardAndMouse`. All of them joined the `windows-sys` union, so
  `cargo xtask` (the build guard alone), a `-p` build and the workspace build compile one set.
- Base crates: `tracing` reuses a span's id once it closes, so the flight recorder and the test
  capture give every span a record id of their own, and a remote parent is matched by span id
  among the spans open at the child's start.
- Base crates: in `tracing`'s event macros a dotted field name (`pii.title = ...`) straight after
  `target:` is ambiguous, and a quoted one in that place is read as the message. Put another
  field first.
- Base crates: tokio's `test-util` (paused time) is not in the tokio union, so the supervisor's
  heartbeat and backoff logic takes explicit instants and the deadline test waits 20 ms of real
  time. WP2's concurrency tests will want `test-util`; adding it is a one-line amendment. Since
  pull request #35, `eileen-dbus-linux` turns `test-util` on in its Linux dev-dependencies, so on
  Linux a workspace test build compiles tokio with it and a `-p` build of another crate without
  it; that amendment would make the union say so.
- Base crates: the first lock of the base crates' dependencies took `cc` 1.9.0 and
  `find-msvc-tools` 0.1.15 (2026-10-19, through `blake3`'s build script), `deranged` 0.5.9
  (2026-10-13, through `tracing-appender`'s `time`) and `smallvec` 1.16.3 (2026-10-10), all
  inside the 14-day window. They are held back with `cargo update --precise` to `cc` 1.6.0
  (2026-10-03), `find-msvc-tools` 0.1.14 (2026-09-25), `deranged` 0.5.8 (2026-02-21) and
  `smallvec` 1.16.2 (2026-09-25). `tokio` 1.54.0 (2026-10-19) was young too but was then section
  4.1's pin; it was yanked afterwards; pull request #27 moved the pin to 1.53.2, and pull request
  #59 to 1.53.3 for RUSTSEC-2026-0386, which `main` locks. The other 82 new entries were
  published on or before 2026-10-07.
- Base crates: the Linux lane's first look at this branch came from WP10, not CI: an Ubuntu 24.04
  run over `backup/wp0-base-crates` at `ca336be` (docs/LINUX.md section 10) passed 305 of 305
  tests and found three things the Windows jobs cannot show. A test's `drop` of an `AudioBoost`,
  which holds nothing off Windows, fails `clippy::drop_non_drop` there; the yanked `tokio` 1.54.0
  fails `cargo deny`; and the guard read Linux commit headroom as `CommitLimit` minus
  `Committed_AS`, which the kernel enforces only under strict overcommit, so on a default desktop
  it can read 0 with gigabytes free and refuse every build. All three are fixed on the rebased
  branch.
- Base crates: clippy 1.99 wants `Duration::from_mins` and `from_hours` and the renamed
  `AtomicU64::try_update`, and rustfmt can leave a trailing comma in a macro call it joins onto
  one line, which clippy then refuses.
- Base crates: the review fixes were committed by an agent cut off by a usage limit before it
  had built them; the resume found one parse error, two lints, a rustdoc error and nine
  unformatted files. A fix batch is committed only after the build, clippy and the tests pass.
- Base crates: the squash merge of #73 dropped the shared history WP10's drafts were built on
  (they sat on WP10's merge 3fde1ab of the shared branch), so each draft then conflicted with
  `main` in this file, which none of them touches. WP10 rebases its stack with
  `git rebase --onto origin/main 3fde1ab`, which replays only its own commits; WP0 changes
  nothing on those branches.

- Stubs: `sherpa-onnx-sys` 1.13.8 takes `zip` 2.6.1 as a build dependency, and three advisories
  against it (RUSTSEC-2026-0367 to RUSTSEC-2026-0369) list only `zip` 9.0.0 as patched, which no
  1.x release accepts. Its build script calls `zip` only for iOS archives. The amendment, pull
  request #95, records decision D78, and `deny.toml` ignores the three with their reasons until
  the pin moves.
- Stubs: three crates the first lock of the native dependencies brings in are security patches
  inside the cooling-off period, taken under section 4.1's rule as the oldest patched releases:
  `rustls` 0.23.46, `rustls-webpki` 0.103.16 and `webpki-roots` 1.0.10. Cargo also chose 15
  other releases younger than 14 days (the `icu_*` 2.4 family with `tinystr`, `yoke`, `zerovec`
  and `zerovec-derive`, `combine`, `crc32fast`, `memmap2` and `zstd-sys`); `cargo update
  --precise` took each back to its newest older release. `keyring-core` 1.0.1 and `global-hotkey`
  0.9.0 are section 4.1's own pins. `ring`'s `Apache-2.0 AND ISC` passes `cargo deny`.
- Stubs: the unit-struct configurations (`HarnessConfig` and the others) are zero-sized, so
  pedantic clippy asks to pass them by value; section 3.3.15's `component(cfg: &...)` signature
  stays, with an `#[expect(clippy::trivially_copy_pass_by_ref)]` that fails the build once the
  owning package's fields make the type too large for the lint, so the expectation cannot
  outlive its reason.
- Stubs: a `-win` crate is empty off Windows, so an intra-doc link in its crate doc breaks
  `cargo doc` on Linux under `-D warnings`. Their crate docs name their types in plain code
  spans instead.
- Stubs: `shuttle` and `shuttle-tokio` are still not in the lock: no stub uses them, and the lock
  holds only what a member uses. WP2 locks them with its `shuttle` feature.
- Stubs: until `wp0/xtask`'s `fetch-native` exists, both Windows CI jobs fetch the pinned
  sherpa-onnx archive themselves, check its SHA256 and point `SHERPA_ONNX_ARCHIVE_DIR` at it;
  otherwise `sherpa-onnx-sys`'s build script downloads it unchecked and without retries.
  `deny.toml` also bans `zip` everywhere but under `sherpa-onnx-sys`, so D78's three advisory
  ignores cannot cover a `zip` that arrives some other way.
- serde's derived `Deserialize` reads a struct from a JSON array as well as from an object, and
  the array leaves out the field names, so a body read within its kind's limit can outgrow it
  when written back (#227). The speech codec reads a `Hello` only as the object section 3.3.7
  gives (`eileen-contracts::speech::codec::tests::a_hello_is_read_only_from_a_token_object`).
- The same gap was open for command and event bodies and for a PCM frame's JSON header, and an
  object check of the first byte cannot close it there: serde reads a struct from an array at
  any depth, and an `f32` read from `0` or `1e12` is written back as `0.0` or `1000000000000.0`,
  so an `Embedding` vector of zeros nearly doubles when written back (#260). The codec now
  counts the bytes the writer would write for each decoded command, event and PCM header,
  without allocating, and refuses the frame with `BadLength` when that form is over its kind's
  limit. The tests are
  `eileen-contracts::speech::codec::tests::an_event_whose_embedding_would_outgrow_its_limit_is_refused`
  and the two beside it.
- On Windows the build guard's clock (`Instant`) goes on while the computer sleeps, as it does not
  on Linux and macOS, so a step beside others that sleeps past its limit counts as hung and is
  stopped: a simulator seed after 5 minutes. Keep a Windows PC awake for a long run.

## Decisions

- Stubs: the component that does nothing is `eileen_contracts::ports::IdleComponent`, beside the
  `Component` trait, rather than a copy in each stub crate; it has no serialized form, so no
  snapshot changes. The contracts doc now names it as its one piece of behaviour.
- Stubs: `eileen-cli` names `Component` through `eileen_runtime::Component`, a re-export, because
  section 3.1's row for `eileen-cli` does not list `eileen-contracts`, and the runtime is the
  crate that composes components.
- Stubs: a crate's dev-dependencies for its process tests sit outside section 3.1's "may depend
  on" column, which governs what its code links. `eileen-shim`'s process tests start the binary
  through `eileen-supervisor`, the one sanctioned way to start a child.
- Stubs: every stub command returns a typed error (`CliError::NotBuilt` in each crate's `cli`
  module, `RunError` in the guard and the stub harness, `eileen_cli::CommandError` around them),
  so section 4b.2's reason for allowing `missing_errors_doc` holds; no stub uses `anyhow`. Each
  binary parses with `try_parse` and returns its exit code, so clap never calls
  `std::process::exit`.
- Stubs: `eileen-skills` has the pure functions the `SkillEngine` port calls. Section 3.3.13
  names the rest in prose without argument types (the evidence, the store index, templates,
  ranked routes, provenance, faults and notes are WP7's to shape), so WP7 adds them rather than
  WP0 fixing shapes it has not designed.

- Workflows install the toolchain with `rustup toolchain install`, which reads
  `rust-toolchain.toml`, before `rustup show`, so a job does not depend on whether `rustup show`
  installs a missing toolchain (that behaviour changed in rustup 1.28).
- The `plan` job computes the path classes with `dorny/paths-filter`, and `pr-meta` computes the
  same classes in Rust. The xtask test `ci_filters_match_the_classifier` reads the two filter
  steps out of `ci.yml`, evaluates their globs and fails when any sample path's classes differ.
- `pr-meta` treats a fix as carrying a regression when it adds or changes a file inside a
  scenario folder (`scenarios/<area>/<id>/`, areas starting with `_` excluded), under
  `fuzz/regressions/`, `crates/eileen-sim/regressions/` or any `tests/` folder, or an added or
  changed line inside a listed test or the test module around it. The test module counts, not
  only the test, because a new case or fixture beside the listed test is how such fixes are often
  shown, and it is the inline counterpart of a file under `tests/`. A change elsewhere in the file
  does not count.
- A `tests:` id must name a test: a function with an attribute whose path ends in `test`
  (`#[test]`, `#[tokio::test]`, `#[test]` inside `proptest!`). Other functions do not resolve.
- `deps`, and every Dependabot pull request, may change manifests and lockfiles, and otherwise
  only `uses:` lines of an existing workflow under `.github/workflows/` or action file
  (`action.yml` at the root or under `.github/actions/`). A change with no text line (a binary or
  mode-only change) fails.
- `cargo xtask pr-meta` takes `--title` from CI. Without it, the local form section 4b.3 documents
  checks the head commit's subject, which GitHub proposes as the title of a one-commit pull
  request, and the report names the title it checked.
- `pr-meta` requires `## Seen failing before the fix` to say something for a fix, and allows that
  heading to be absent or empty for other types.
- The title check reads "imperative" as: the first word is not a gerund, a past tense or a
  third-person form, judged by its ending with short lists of base verbs that share those endings.

- Contracts, `wp0/contracts`: a type that appears only in another crate's own signatures (driver
  and platform errors, `HarnessConfig`, the brain benchmark's suite and result, the platform
  handles of section 3.4) is that crate's. Types the plan writes under another crate's heading but
  that a contract type or a port names (`SessionSpec`, `JobBinding`, `BrainSlot` under
  `eileen-harness`; `ResolveCtx` and `Resolution` under `eileen-intent`; `SettingChange`,
  `Proposal` and `SettingsVersion` under `eileen-config`) are contracts, because
  `eileen-contracts` may depend on nothing.
- Contracts: `contracts/modules.toml` and `contracts/text-allowlist.toml` in section 3.3 are read
  as the crate's own folder, `crates/eileen-contracts/` (section 3.1 has no root `contracts/`).
- Contracts: one snapshot per module holds that module's own definitions, with other modules'
  types as `$ref`s, so a field added in one module changes one file; a toolset's snapshot also
  holds each tool's self-contained input schema, which does change when a type it uses changes,
  because that is what the model sees.
- Contracts: `Option` fields serialize as `null` and read a missing field as `None`; a list or
  flag a model or a person may leave out (tool arguments, scenario files, the configuration)
  defaults when missing; wire types between Eileen's own processes require everything else.
  Scenario files refuse unknown fields in every table they write (steps, HUD inputs and
  selectors included), and a step with no fields is an empty struct variant (`Approve {}`), so
  `approve = {}` reads the same in serde and in the generated schema. A unit test holds the
  plan's example, extended with every such shape, against that schema with a small checker of
  the keywords the contracts use (no validator crate is pinned); phase B's check 18 uses a real
  validator.
- Contracts: the plan's names are kept. The `capabilities` tool's argument struct keeps the
  name `Capabilities` beside the resolver's `intent::Capabilities` and publishes its schema as
  `CapabilitiesArgs`; `config::Component` (a component a setting restarts) and the
  `ports::Component` trait share a name in separate modules. Large enum payloads are boxed
  (`Effect::Hud`, `Record::JobUpsert`, `WorkerCmd::Start`, `SidecarEvent::Ready`,
  `LearnEvent::RouteProposed`, `RecordLine::Input` and a few more), which leaves the wire unchanged.
- Contracts: two plain strings of the plan carry vendor text and are wrapped as `Untrusted`
  (`WorkerEvent::AuthFailed.message`, `HookRequest::StopFailure.error`); every other plain string
  reachable from `Input`, `ToolResult` and `DesktopState` is in the allowlist with its reason.
  The text walk also counts a schema that accepts any value (a `serde_json::Value`) and the keys
  of a map. Of what that found, slot values are `Untrusted` (the user's words or a model's
  dispatch), the HUD's setting value is `Personal` (the user's own input), and the rest (tool
  and op schemas Eileen generates, recipe arguments the linter traces, slot names, engine
  names) is allowlisted. `ElementInfo.automation_id` and a selector's name and automation id
  are `Untrusted`, because in Chromium, Firefox and Electron apps the automation id is the DOM
  `id` a page sets.
- Contracts: `TraceCtx::traceparent` takes the span id as an argument, and returns `None` when the
  context has neither turn nor job or an id would be all zeros (the W3C rule); `BrainCmd::Promote`
  names the slot it promotes, so every brain command names a slot.
- Contracts: every shape above that differs from BUILD.md's text, in pinned and provisional
  modules alike, is written into BUILD.md by the one-file amendment `wp0/contracts-amendment`
  (pull request #16), which merged before `wp0/contracts`, so the spec of record and the pinned
  contract agree.
- Contracts: pinned modules hold only the vocabulary the plan states. `UserErrorKind` is
  `JobKindUnavailable` and `Unexpected` (WP1 adds the kinds with their sentences and fixes);
  `IncidentTrigger` lists the triggers of sections 2.13 and 4.7 as unit variants (WP1 adds
  more). The speech pipe's PCM framing (how the JSON header ends) and the cap on command and
  event bodies are code, not schema, and WP4 settles both with its `speech_frame` parser.
- Contracts: the shim's pipe lines of section 3.3.9 are contract types in the provisional
  `tools` module (`ShimLine`, `DispatcherLine` and their bodies), which WP2 pins with the
  dispatcher.
- Contracts: a written recording line may hold `{"$blob": "b3:..."}` in place of any string over
  the writer's limit, and escapes an object that would read as one as `{"$lit": ...}`;
  `record::stub_blobs` and `record::resolve_blobs` are exact inverses (a property test), so
  `RecordLine` itself never holds a stub. An operand literal shaped like a reference is written
  `{"$lit": ...}` the same way.
- Contracts: a `SimRegression` TOML file writes each input as a string of JSON and the seed as a
  decimal string, because TOML has no `null` (a tool call's arguments, `Calibration(None)`,
  `Foreground(None)`) and no integer above `i64::MAX`; the struct's fields are as the plan writes
  them.
- Contracts: `SessionToken` keeps its text private (`new`, `expose`), compares every byte
  whatever the first difference, and has no `Hash`; the dispatcher and the hook endpoint (WP2)
  own verification.
- Contracts: the fuzz entry points return `Result` instead of asserting, because every Eileen
  binary links the crate; the corpus test and the cargo-fuzz targets fail on an `Err`.

- Base crates, platform: the handle and value types only the traits use are `eileen-platform`'s, by
  the contracts rule above: `PlatformError`, `Deadline` (a budget, since the crate may depend on
  `eileen-contracts` only), `Subscription`, `ThreadTicket`, `PowerRequest`, `RgbaImage`, the
  element, input, insertion, tray and draw-list values, and `AppOp` (the contracts' Office, Explorer
  and Photoshop ops). `ForegroundOutcome::Taken` carries the `RestoreToken` that `Input::restore`
  takes. An owning package moves a type into the contracts by amendment when it starts crossing a
  process. `ThreadTicket` is not `Send` on any OS, as the supervisor's `AudioBoost` is not, and its
  revert need not be `Send`; the fakes call their subscribers after letting go of their lock, so a
  subscriber may unsubscribe from inside its own callback.
- Base crates, platform: `machine_hash` normalises its OS id itself, so an empty, malformed,
  all-zero or `uninitialized` id gives the install-id-only hash. The normalised id enters the
  hash as its 32 ASCII characters and the install id as its 16 bytes, each after an 8-byte
  little-endian length. The golden vectors were computed with a from-scratch BLAKE3 before the
  code ran. `FileMachineIdentity` treats a missing, non-UTF-8 or unusable file as absent and
  reports any other read error, so a transient failure never changes the hash silently.
- Base crates, stdx: soft assertions panic in debug builds and report in release builds, and
  `eileen_trace::init` switches every product process to reporting (its hook logs
  `soft_assert.failed` and asks for a ring dump); `soft_assert::with_mode` sets a per-thread
  mode, which the simulator and `test_support::capture` use. `buggify!` activates a site for a
  run with probability 1/4 from a hash of the seed and the site, so the choice does not depend on
  which site runs first, and an active site fires with probability 1/4 from the run's
  `CoreRng`. `CoreRng` is xoshiro256** seeded through SplitMix64, with Lemire's unbiased range.
- Base crates, stdx: a fault site is a name written at it, `buggify!("store.write")`, not its
  file, line and column. `file!()` is spelt with backslashes on Windows and slashes on Linux and
  moves with unrelated edits, so one seed would have switched on different sites on the owner's
  PC and on the Linux lane, and a `SimRegression` written on one would not replay on the other.
  The name feeds the activation hash, is what `buggify::fired` reports and is a
  `FaultRecord.site`; a test pins the activation for one seed and name, computed with an
  independent implementation, so both lanes check the same answer.
- Base crates, buildguard: paging is judged as the 30 s average, because the baseline's limits are
  percentiles of 30 s averages; the headroom rule uses the lowest headroom in the window; slot 1
  applies the headroom rule as well as its memory requirement; exclusive work takes both slots under
  slot 0's rules, slot 1's requirement and the 8-job ceiling. Slot 1's rule is the second-build
  rule: it applies whenever another build holds a slot, whichever index is free (slot 0's build
  often ends while slot 1's runs), with the peak measured from the running holder's start; slot 0's
  rule applies only when no slot is held. Admission decides from the slots as they stand and takes a
  lock only when the rules admit, so a waiting command never holds a slot or writes a record between
  its 5 s attempts; a take that loses a race, or a held lock whose record is not written yet,
  refuses for that tick and the next decides again. `slots --kill-stale` reads and removes a stale
  record only while it holds that slot's lock. Every lock the guard takes for a moment (a probe,
  `--kill-stale`, the samples lock) or for a build is unlocked explicitly before its handle closes,
  because Windows releases a lock left on a closed handle only when the system gets to it. Samples
  cover the last 30 s when the oldest in the window is at least 25 s old (one 5 s interval of slack)
  and the newest is under 10 s old. `SystemMemory` primes its paging counter when it opens, and a
  reading taken less than a second after the prime or the previous reading first waits for the rest,
  so a guarded command that samples straight after opening it never adds a rate over a few
  microseconds to the shared file; off Windows it primes from `/proc/vmstat` the same way. It is not
  `Send` on any OS, so code that moves one to another thread fails on Linux as on Windows.
  `samples::slot_held_now` (and `Store::slot_held`) probes both slot locks, so the runtime fills
  `slot_held` from the samples module alone, as section 3.1 requires. The second-build rule's code
  says so (`decide_second_build`, `Reason::SecondBuildMemory` and `Reason::SecondBuildBeforePeak`),
  and a held lock whose record is not written yet refuses as `Reason::HolderUnknown` rather than as
  "before the peak". Every wait runs on the caller's `Clock`, a real reading's one-second minimum
  interval and the samples lock included, so a test on a `ManualClock` waits for nothing real;
  `MemorySource::sample` and `SystemMemory::new` take the clock, and `Store::append` and
  `append_paging` take it for the lock wait, while the module functions the runtime calls pass the
  real one. One constant per quantity: `samples::DEFAULT_PAGING_LIMIT_KB_S` is admission's slot-0
  default, the `auto` limit's 24-hour rule is `samples::AUTO_LIMIT_COVERAGE`, and the baseline
  groups by `admission::WINDOW_MS`. Percentiles are nearest-rank; "plus 25 percent" rounds to the
  nearest KB/s. `EILEEN_BUILD_SLOT_HELD` is `<slots>:<jobs>:<holder pid>` and counts only while that
  holder's record names the PID and its lock is held, so a stale variable inherited by a shell
  cannot bypass the guard. Low disk refuses at once with exit 75. `procs::process_alive` waits on
  the process with a zero timeout rather than reading its exit code, because a process may exit with
  259, which is `STILL_ACTIVE`. The machine root comes from `LOCALAPPDATA` alone on Windows: a
  process whose environment lacks it gets an error rather than a second, always-free set of slot
  locks under `HOME`. Off Windows, when it is unset, the root is `$XDG_STATE_HOME/eileen`, else
  `$HOME/.local/state/eileen`, beside WP10's `machine/` files (docs/LINUX.md section 5), and the
  sampler reads `/proc`: `MemAvailable`, major faults times 4 KB, and commit headroom by
  `vm.overcommit_memory` as `eileen-shell-linux` reads it (`CommitLimit` minus `Committed_AS` under
  strict overcommit, else `MemAvailable` plus `SwapFree`), so the guard's samples and the runtime's
  agree.
- Buildguard, more builds at once (`wp0/guard-roomy`, 2026-12-21). The slots stay and their number
  follows the computer (`capacity::Capacity`): one per 16 GB of memory, with 2 GB allowed for what
  firmware keeps, and per 6 logical processors, at least 2 and at most 4. The compile jobs of all
  builds never exceed the logical processors: a running build is counted at 6, the most one gets,
  because the holder record names no job count and its format stays. So on fewer than 12 processors
  a second build gets the ones left over, and on 6 or fewer it waits; the owner's 16 GB PC has 22.
  From 32 GB (the figure section 2.16 uses for two build-heavy jobs) two more rules apply, where the
  number of processors is known. The room rule: no wait for the peak when available memory and the
  window's lowest commit headroom both cover 4 GB for every running build, this build's estimate and
  the floor, which is 10 GB for a second build and 14 GB for a third with 6 jobs. It counts what the
  running builds already use twice, so it errs towards waiting. The waiting line: until now every
  waiting command looked each 5 s and a new one at once, so nothing kept later ones from overtaking
  without end, only chance.
  Now one command, refused for want of a slot or of processors, holds `build-next.lock`; the others
  wait behind it, all of them looking every second, for at most 2 minutes at a time. It then lets
  the place go and asks for it again a second later, after the others had their look, so turns go
  round while many wait. The rest of the order stays chance, and exclusive work behind builds that
  outlast every turn can still wait long. The command next in line also samples memory every 5 s,
  because builds shorter than their own 10 s tick add no samples and a lapse costs the next one
  25 s. The ones behind it read no samples: the file holds a day, and reading it took 17 ms a look
  with 11,400 lines and 57 ms near the size at which it is trimmed.
  Guards from before this, in other worktrees and in an installed Eileen, know slots 0 and 1 only.
  Their exclusive work is recognised by one record in both slots, looked for before and after a
  third slot is taken; their second build applies the old rule to whichever lower slot is held; and
  a build in slot 2 or 3 moves down at its next 10 s tick once a lower slot is free, so an old guard
  finds both free only when nothing builds. The gap left: when both lower builds end within one tick
  of the third, an old guard can start exclusive work beside it for the rest of its run. The job sum
  holds with old guards there, since they take the lower slots and the count is by slot.
  Judged and not chosen: one jobserver for the whole computer, as GNU make and cargo have. It would
  share processors more finely, but it counts processes and not memory; jobserver-rs returns no
  token for a killed process, and this guard ends every build by killing it; old guards would not
  see it; and cargo ignores `-j` under one. Read in code for this: bazelbuild/bazel 1d29529
  (`actions/ResourceManager.java`), facebook/buck2 7559fff (`host_sharing/src/host_sharing.rs`,
  `priority_gate.rs`), ninja-build/ninja c81aa3f (`src/real_command_runner.cc`, `src/state.h`,
  `src/jobserver.h`), mirror/make c63a5bc (`src/job.c`, `src/posixos.c`), rust-lang/cargo 6467ce4
  (`src/compiler/build_runner/mod.rs`), rust-lang/jobserver-rs 3a2a60a (`src/lib.rs`) and
  mozilla/sccache 9933152 (`src/jobserver.rs`). From Bazel comes admission by the sum of whole
  estimates, from Buck2 the single request that later ones may not overtake. Better here: every
  running build is counted whole, with no window in which a new one is trusted, and the place in
  line ends by itself, so a stopped command cannot hold the rest up.
- Fuzzing, 2026-12-24: one machine fuzzes several targets at once, a process and a processor each.
  The fuzz workspace depends on 25 of the repository's crates, so a run of one target builds nearly
  as much as a run of all of them: a cold build of all 48 took about 11 minutes on 4 processors,
  longer than the 10 minutes a target then runs. Beside three others, in a container with 4
  processors, a target ran about as fast as alone (`hud_line` 102,680 inputs in 12 s beside them and
  131,543 alone, `stream_json_line` 49,137 and 30,869), with about 470 MB each. Judged and not
  chosen: libFuzzer's fork mode (cargo-fuzz's `--jobs`), which spreads one target over several
  processors. LLVM's documentation calls it experimental, and it ignores hangs and blow-ups of
  memory unless told not to, which are what the limits are for. Read for this: cargo-fuzz 0.13.2
  (`src/project.rs`, `src/options/run.rs`), LLVM's libFuzzer documentation, TigerBeetle's continuous
  fuzzing (`src/scripts/cfo.zig`) and ruff's daily fuzzing. From TigerBeetle comes one process that
  keeps every processor busy with a different fuzzer, and a failure that names the command that
  replays it. Better here: a panic replays without cargo-fuzz and without the run's files, a clean
  target says how much it ran, and a stub cannot pass as clean.
- Fuzzing on GitHub, 2026-12-24: a runner takes as many targets as fit in an hour, not one. Because
  each job has to build the crates under the targets, a job for each target would spend more time
  building than fuzzing, and all of them would take the account's 20 runners twice over. Nor is
  there a cache for the fuzz build (BUILD.md section 4.6 allows one key): it would save about 10
  minutes of a job that fuzzes for an hour, and take its share of the 10 GB that every pull
  request's lanes restore from. Read for this: ClusterFuzzLite's documentation (its code-change,
  batch and prune modes), from which comes fuzzing for ten minutes only what a pull request touches,
  and GitHub's on `cache-mode`, which came in September 2026.
- Random simulator seeds, 2026-12-24: each seed is a process of its own, optimized and with its
  assertions in. With `opt-level = 3` a seed takes 0.4 to 0.8 s, run twice, where the dev profile
  takes 2.4 to 4.1 s, with the same trace, and the build takes about 2 minutes. A minute of
  everything took 4 processors 1 minute and 48 seconds after that, for 2,485 seeds, half of them
  handoffs. Judged and not chosen: the release profile, which leaves out the debug assertions and
  overflow checks a random run is there to trip, and a loop over seeds inside `eileen-sim`, where
  the first crash or hang ends the run and a panic does not say at which seed. A look at memory
  before every seed, as before every fuzz target, was not chosen either: it takes a second, as long
  as a seed, so a look counts for 10 s. Read for this: TigerBeetle's continuous fuzzing
  (`src/scripts/cfo.zig`), from which come a process for each seed, a time limit on it and, of
  several failures, the one that is quickest to replay, and Turso's runner for its simulator
  (`simulator-docker-runner`), a loop of random seeds that opens an issue with the seed and the
  commit. Better here: the profiles share the time evenly however long a seed of each takes, one
  seed in ten also checks that a run repeats itself, and a clean profile says how many seeds that
  means.
- Building the fuzz targets on pull requests, 2026-12-24: no other lane compiles them, since they
  are a workspace of their own under a nightly, so a pull request could break one and merge. Without
  optimizing, and with no debug information, all of them built from nothing in under 3 minutes on 4
  processors, where a run's build took 11, so the job needs no cache. It builds on every pull
  request that changes code, not only on those for which `--touched` names a target: of the last 80
  merged by that day, 60 changed code and 50 of those touched one, and `--touched` does not see an
  entry function renamed, a target's file deleted, a wrong path in the manifest or a change to the
  action that installs cargo-fuzz, each of which can break the build. cargo-fuzz builds the
  manifest's bins, so a test keeps every target's file among them. Read for this:
  rust-lang/rustc-demangle, whose CI runs `cargo fuzz build --dev` on every pull request, and
  rust-analyzer, which builds its fuzzers once a week. Better here: the nightly, cargo-fuzz and
  libfuzzer-sys are the exact versions that fuzzing itself uses, so a release of one of them cannot
  turn the check red.
- Reading a failed job, 2026-12-24: from its log and not from nextest's JUnit report. nextest
  writes that at the end of a run, so a job that was stopped or did not build has none, nor has one
  that runs no tests, while every job has a log. nextest's lines are written for people, so the
  reader goes by their shape: a word in twelve columns, the time, the round, the count and the test.
  It takes every word for a failure that nextest does not use for a test that passed or still runs.
  What a test prints is told apart by the four columns that nextest puts before it. A version that
  prints its lines differently leaves what the step printed last, as for a job without tests. What a
  test said is taken from where it failed, since nextest does not repeat it at the end for one that
  then passed. Tried on the logs of the 77 jobs that failed in CI's last 40 failed runs: 13 had
  failed tests, and it names each with its panic; for the other 64 it gives the error and the step,
  by the first line of its script. Judged and not chosen: to pass a report on as Markdown, with its
  tables drawn, after a check that it holds only words, tables and code. What GitHub makes live is
  not told from the text alone, since runs of backticks pair by their length and a table's cells end
  inside of code; a code block whose text cannot end it needs no such check. Its fence has four
  backticks, and four or more in a row become quotes in its text. A fence longer than any in the
  text would keep those, but GitHub counts no more than 255 backticks of a fence, so a line of 255
  ends every longer one. Read for this: nextest-runner 0.126.0, the library of cargo-nextest 0.9.148
  (`src/reporter/displayer/imp.rs`, `formatters.rs` and `src/helpers.rs`), and Go's watchflakes,
  whose issues give the test, the lines that say why and a link to the log. Better here: a test's
  own panics up to their backtraces rather than the end of its output, how a test ended when that
  was not by a panic, and how many of the repeated rounds it failed in. 60,000 made-up logs full of
  mentions, links, tables, HTML and backticks, drawn with GitHub's own library for Markdown
  (cmark-gfm), left nothing outside of code but this command's own words.
- The nightly lane, 2026-12-24: each system runs every test once and then the same tests again and
  again for 25 minutes, since a test that fails only now and then passes the merge queue and stops
  somebody else's pull request later. Most such tests wait for something or depend on what runs
  beside them (in Rust projects 34% are asynchronous waits and 25% concurrency, arXiv 2502.02760;
  283 of 608 in other languages fail by the processors and memory they get, arXiv 2310.12132). So
  twice as many run at once as there are processors, which is faster too: on 4 processors a round of
  4,950 tests took 82 s with 4 at once, 59 s with 8 and 52 s with 16. In a trial of the workflow
  Linux came to 28 rounds, Windows to 31 and macOS to 29, and no test failed in some of them only.
  Not repeated are the simulator's tests, which depend on their seeds alone, and the echo
  canceller's, which compute the same each time and take a fifth of the time of the rest. The
  exhaustive search goes to depth 12, which takes 23 s, where the plan asks for 8. The loom models
  get `--cfg loom` from a wrapper of rustc that cargo uses for this repository's crates alone: in
  `RUSTFLAGS` it reaches tokio, which then has no `net`, and zbus does not build. GitHub starts a
  scheduled run when it has room for one: the first 58 in this repository began 1 to 23 hours after
  their time, half of them 7 to 10 hours after it, and the time in the file allows for that. What
  failed is told of in issues, one for each part of the night, so that whoever fixes a part closes
  its issue. What failed on `main` is told of test by test in one issue, and the links that the
  report puts into its issues are the only record of what has been told: nobody has to keep a list,
  and a link in somebody's comment hides nothing. Judged and not chosen: an issue for each test, as
  Go's watchflakes keeps, which pays with hundreds of them and needs rules to group what fails for
  one reason; and to close an issue after a night that passes, since a fault that shows in one night
  of five would be closed four times. Read for this: Go's watchflakes
  (https://go.dev/wiki/Watchflakes), matklad's "Catch Flakes On Main"
  (https://matklad.github.io/2026/05/14/catch-flakes-on-main.html), CockroachDB's nightly stress
  runs, nextest's stress tests (https://nexte.st/docs/features/stress-tests/), and sections 2.6,
  3.10 and 6.2 to 6.5 of `docs/research/2026-10-engineering-practice.md`. Better here: an issue
  quotes why each test failed and says in how many of the rounds it did, the failures that `main`
  had in CI and those of the night are told of the same way, and nothing runs outside of GitHub for
  it.
- The fuzz corpus, 2026-12-25: each night starts from what the nights before have found, since a
  target then gets further than in as many separate runs. Of five runs of one minute, each from the
  pruned corpus of the one before, the last reached 3,287 edges of `dispatch_line`, 4,965 of
  `hud_line` and 4,255 of `stream_json_line`. The best of five from the committed inputs alone
  reached 2,932, 4,541 and 3,991. `uia_text` came to the same 193 every time. Without pruning the
  corpus would grow with every run: of 12,788 inputs that a few short runs had found for five
  targets, a prune kept 5,399, in 1 to 7 s each. It is an artifact, because that takes no more than
  a token that can read, keeps for 90 days and costs a public repository nothing. A cache would
  share the 10 GB of the pull requests' lanes and go after a week without use, and a branch or a
  repository of its own needs a token that can write and grows by a commit each night. What a target
  has now takes the place of what it had: a union of both would bring back what was pruned.
  - What the nights have found must not get lost, since nothing would show it. So nothing is taken
    away for an input that fails, for a merge that did not write all it kept, for a run that another
    one has overtaken or for a night that is started again, and only what a night on `main` kept
    counts: anybody's pull request can keep an artifact by this name, and so can a commit that a
    maintainer lets `long.yml` fuzz. What remains is a parser that by mistake refuses most inputs
    early: they reach nothing new then, and the prune drops them. Each night's corpus is kept for 90
    days, so once the artifacts since are deleted, the nights go on from an earlier one.
  - Judged and not chosen: `cargo fuzz cmin`, which ends well when the merge fails;
    `-set_cover_merge=1`, with which Bitcoin Core got a corpus of 1.9 GB down to 1.6 (its pull
    request [28650](https://github.com/bitcoin/bitcoin/pull/28650)), too little to gain at this
    size; and to leave out the inputs that fail and go on with the others, since the nights would
    then turn green while a parser on `main` still fails on them.
  - Read for this: [ClusterFuzzLite](https://google.github.io/clusterfuzzlite/), which keeps corpora
    in artifacts or in a repository of their own and prunes them once a day,
    [ubpf's workflow](https://github.com/iovisor/ubpf/blob/45aefaa4b9176c16831b5b8bff052dee2a56dae0/.github/workflows/fuzzing.yml),
    which merges what is new into a branch each night and never prunes what is there,
    [cargo-fuzz 0.13.2](https://docs.rs/crate/cargo-fuzz/0.13.2/source/src/project.rs) and
    [libFuzzer's merge](https://docs.rs/crate/libfuzzer-sys/0.4.13/source/libfuzzer/FuzzerMerge.cpp).
    Better here: a pull request's run starts from the same corpus, and neither a target that fails
    nor a parser that fails for a week costs a single input.
- Slow checks, 2026-12-25: the weekly lane tells of them in an issue, as section 4.6 has it. Each
  check that is added takes a little more of everybody's time, and nobody sees it grow. A run counts
  from its start to its end by GitHub's times, with what its jobs waited for a runner, since that is
  what people wait for. The job that ended last says where time can be won: one that runs long needs
  less work, and one that waited long needs a runner that is less in demand. A run that a newer push
  cancelled does not count, and one that was started again counts from then. Of the 1,099 runs in the
  week before, half took at most 9 minutes and one in ten more than 14, so there was nothing to tell
  of.
  - Read for this: Rust's bot tells after each merge which jobs took longer than for the commit
    before. It takes that from GitHub's times by now, since
    [the sum of the build's steps did not match them](https://rust.googlesource.com/rust/+/8ef88fb73dba23fa83305359fc77ffdbab22c37e).
    Julia compares
    [each job of a pull request](https://docs.julialang.org/en/v1.14-dev/devdocs/agents/skills/ci-timing/)
    with the shortest and the longest of the last 7 days, and takes all in between for the machines'
    variance. Better here: the whole run counts and not each job, the middle one of a week does, so
    no single slow machine, and nobody has to ask for it.
- Mutation testing, 2026-12-25: every week over the code that `main` got since the run before, one
  change for each line, with an issue on what no test notices. The plan had the whole code in four
  shards. That is 31,783 changes by now, of which Linux compiles 29,990, and where nothing has
  changed they give the same answers every week. What is new in the busiest week so far, 226,381
  lines of diff, has 13,736 of them, and 7,010 with one for each line: whether anything checks a
  line mostly shows with the first one. In a trial on GitHub three runners took 46 to 79 minutes for
  300 changes each. Of the 755 that compiled, 23 went unnoticed by every test.
  - A change is tried twice at most. With the tests of its own crate that takes 1 to 29 seconds on
    GitHub's runners, by crate. Much of what a crate does is tested where it is used, for
    `eileen-core` in the simulator, but the tests of every crate that uses it take 2 to 5 minutes.
    So only what the first look misses gets the second.
  - On pull requests it was planned as advice (`mutants-diff`). It is not built: half of them merge
    within an hour of being opened, and nobody would read advice that comes after that. The week's
    issue can be worked through at any time.
  - Judged and not chosen: cargo-mutants' own `--shard`, which spreads the changes of every crate
    over all runners, so that each builds them all, or, by slices, picks from all changes and not
    from one for each line; and what goes unnoticed as a reason to stop a merge, since not all of it
    asks for a test: at Google 15 of 100 did, until whole kinds of changes were left out.
  - cargo-mutants 27.1.0 has traps here. It makes some changes that no `--re` pattern asks for ([its
    issue 666](https://github.com/sourcefrog/cargo-mutants/issues/666)), so a job hands it the
    changes it is not to make instead, as if an earlier run had caught them (`--iterate`), and
    checks the list that is left. It counts tests that ran out of time apart, and the report does
    not take that for noticed. Its first run without a change takes only the tests of the changed
    crates, so a job runs all of them once before the second look: a test that fails anyway would
    pass for one that notices every change. One that fails now and then would too, so a test that
    fails has a second try.
  - A change can take the runner along. In a trial GitHub lost one of four ("The hosted runner lost
    communication with the server"), and with it the answers for all of its changes and the log that
    would have told which one it was. Other projects lose runners too and cap the memory of all of
    cargo-mutants ([bookclerk](https://github.com/Bookclerk/bookclerk/pull/842)) or of each test
    program ([ccworld](https://github.com/AidenKre/ccworld/pull/164)). Here each build and each run
    of the tests has a fence of its own, and the processes are kept in as well: `eileen-supervisor`
    ends whole trees of processes, and one change to how it finds them is enough to end all others.
    On a runner, a program that takes all the memory was killed in it after 5 seconds, one that
    starts others without end came to 10,000 of them, and one that kills all it finds found none;
    the runner went on, and nothing was left running. All 6,673 tests pass in it. The loader takes
    `TMPDIR` from a program with a capability, which this copy of `unshare` is, so it is set behind
    that. Judged and not chosen: `systemd-run` with `sudo` for all of it, since cargo-mutants could
    not stop tests that are root's; a container for the job, which would need its own copy of
    everything that the runner image has; and user namespaces, in which the files of root belong to
    nobody, which some tests look at.
  - `timeout` comes from another project on Ubuntu 26.04 (Rust coreutils) and there takes the signal
    that it sends for one from outside: it kills at once, and cargo-mutants, which puts the changed
    line back when it is interrupted, has no time to. With `--foreground` it waits. A job puts back
    what is left all the same.
  - The first run on `main`, of the changes of six hours, took two runners an hour and a half. Of the
    778 that compiled, 31 went unnoticed ([its issue](https://github.com/Sixteen1-6/eileen/issues/1328)),
    12 of them in `xtask` itself and most of those where the reports ask GitHub: their tests had only
    ever met one in memory. Now the built xtask also reports on a night with a stand-in for `gh`
    that knows each question word for word (`it::reports`), and an issue's text goes to `gh` by its
    standard input: the file in `target/` that held it was the same for two reports at once. The
    change to `pre_push` stays: a test of it would have to run all that the hook runs. Read for this:
    [git-stk](https://docs.rs/crate/git-stk/0.9.6/source/tests/common/mod.rs), which copies a helper
    program into a folder on `PATH` as `gh` and has it answer by rules, on Windows as well, and
    [git-prism](https://docs.rs/crate/git-prism/0.9.4/source/tests/test_gh_classify.rs), which puts a
    script there. A script is enough here, since the jobs that report run on Linux, and this one
    refuses what it was not told of, so a question that is wrong in one word fails the test.
  - One of these 31 was to code for macOS alone, in a file that Linux compiles too. cargo-mutants
    [does not understand such conditions](https://mutants.rs/limitations.html) ([its issue
    50](https://github.com/sourcefrog/cargo-mutants/issues/50)). Of the 16,761 changes that it can
    make to the code of the week before 2026-12-26, 47 are of this kind. They take minutes each, no
    test notices any of them, and the issue names the functions with the most of those first. So
    `weekly-plan` takes them out before the runners share the rest. It reads the list as JSON, which
    also says where a change ends: another value for a function takes the place of the whole body,
    and a body can begin with a statement for Windows and go on for every system. In doubt a change
    stays. Read for this:
    [cargo-mutants 27.1.0](https://github.com/sourcefrog/cargo-mutants/blob/8ab1dc786a1f61a4e370416cc6c68b81a704e917/src/visit.rs),
    which passes over what is under `#[cfg(test)]` and knows no other condition;
    [Cargo](https://github.com/rust-lang/cargo/blob/6b5fa4792519f6f5da5af5cc67d7f00ae8170532/crates/cargo-platform/src/cfg.rs),
    for which a condition is false if the compiler does not set what it asks for;
    [rust-analyzer](https://github.com/rust-lang/rust-analyzer/blob/93f48034d8e96a3428438ad77da548025550bf84/crates/cfg/src/cfg_expr.rs),
    where one that cannot be read has no answer;
    [cfg-expr](https://github.com/EmbarkStudios/cfg-expr/blob/7e43423c5e32b24f9da0ff65cf3cad5d07bfada9/src/expr.rs),
    where a part can have none and another part still decide; and
    [Mull](https://mull.readthedocs.io/en/0.19.0/HowMullWorks.html), which changes what the compiler
    has made of the code and so meets no other. Taken over is how cfg-expr combines the answers, for
    a condition that asks for a test or a feature too, which some build may have. The crate itself
    would be a new dependency for 40 lines. What an attribute stands for is found by the layout that
    `rustfmt` gives all of the code. `syn` would find it too, but xtask is to compile in seconds, and
    BUILD.md section 4b.5 keeps what needs `syn` for `tools/repo-tools`, which does not exist yet.
    Compared with a whole parser (tree-sitter), the lines are the same for each of the 209
    conditions in this repository that are false on Linux. Of 195,898 in the code of other crates,
    most of them put there at random places, none took a line with it that is compiled. Code that
    `rustfmt` leaves as somebody wrote it, under `#[rustfmt::skip]` for one, can still lose a line,
    and a change to that is then not tried. Judged and not chosen: leaving these changes out of the
    issue alone, which would still try them; and `#[mutants::skip]` on each such function, which
    nobody would keep up.
  - Read for this: Google's [Practical Mutation Testing at Scale](https://arxiv.org/pdf/2102.11378),
    which changes only the lines of a diff, at most one change for each, and shows at most seven
    times as many as the diff has files, since people stop using what takes too long to read;
    Bitcoin Core's [weekly
    run](https://delvingbitcoin.org/t/incremental-mutation-testing-in-the-bitcoin-core/2197), which
    takes over 30 hours for the files somebody chose;
    [rbitcoin's](https://github.com/reardencode/rbitcoin/pull/609), which runs cargo-mutants over
    the whole code on Sundays, in 8 shards of up to 6 hours; and the [cargo-mutants
    book](https://mutants.rs/print.html) with the source of 27.1.0. Better here: a week's code in
    place of all of it or of a list to keep, the second look, an issue that names functions rather
    than thousands of lines in an artifact, and one that says what it does not know.
- Base crates, buildguard: `spawn_cargo` creates cargo suspended, puts it in a fresh
  kill-on-close Job Object, then resumes its threads (process-wrap's technique), so nothing it
  starts escapes the job; the guard's process holds the only handle. Its process tests run the
  test binary again as stand-ins for xtask, cargo and rustc, which block on a lock the test holds
  instead of sleeping. The stand-in cargo starts its stand-in rustc with
  `CargoInvocation::in_caller_job`, a plain child with no job of its own, as real cargo starts
  rustc, so killing xtask proves that xtask's job takes cargo's ordinary children. A helper says
  `ready ...` on a piped stdout that the test reads. On Windows, `procs::Watched` waits for exits
  through process handles. The hourly writers share a monotonic deadline. The test checks both
  with `try_wait` and stops and reaps any that outlast the deadline.
- Base crates, trace: the JSON file layer is Eileen's own rather than `fmt`'s JSON, because
  `fmt` formats an event's fields itself and the `pii.` policy could not apply to them; the line
  keeps `fmt`'s field names (`timestamp`, `level`, `target`, `filename`, `line_number`,
  `threadName`, `fields`, `span`, `spans`) and adds `process`. A span's `traceparent` field
  records a parent in another process. The Redactor's card rule takes 15, 16 or 19 digits
  starting with 2 to 6 that pass the Luhn check (so timestamps and other IDs are left alone),
  and replaces a card standing as a bare JSON number with `0`, because a run of zeros is not
  valid JSON. A literal secret is registered with its JSON-escaped, `Debug`-escaped and `Debug`
  then JSON-escaped forms, the file layer redacts each field value before it serializes the line
  (the line pass stays as a backstop), and the console layer writes through the Redactor;
  the canary covers a password with a quote, a backslash and a tab, the console, and checks that
  every file and dump line is JSON. `ring::parse_lines` counts the lines it skips. The `pii.`
  key is `Option`al and `TraceConfig::new` leaves it out: with none, `pii.` fields keep their
  length alone, never a hash under a constant key, and the runtime passes the per-install key it
  derives. The PII scan accepts the reserved example domains and generic user folders
  (`Public`, `Default`, the CI runner's); a scenario's text files are capped at 256 KiB,
  consented audio at 5 MiB and the folder at 8 MiB.
- Base crates, trace, second review: a literal secret stays registered while the `LiteralGuard` that
  `Redactor::add_literal` returns lives (the guard holds the redactor weakly), at most 64 at once
  (`MAX_LITERALS`, refusals counted), with each form counted so two registrations of one secret need
  two drops; a secret under 6 bytes is refused as an error rather than ignored. The `Debug` of a
  `Redactor` shows how many literals it holds, and the per-install key is a `PiiKey` whose `Debug`
  is `PiiKey(..)`. A log line's `filename`, and a ring record's default event name
  (`event <file>:<line>`), keep a workspace or standard-library path as it is and cut an absolute
  one to the part from its crate's `<name>-<version>` folder in Cargo's registry (else to its file
  name), so a dependency built on the owner's PC never writes the account name into a log or an
  incident. The span-parent table follows the observability report's section 2.5: `speech.segment`,
  `turn.detect`, `tts.synth`, `desktop.capture`, `desktop.action` and `apps.call` take only their
  remote parent, so a lost `traceparent` fails the check; `speak` alone keeps `Root`, for an
  announcement with neither turn nor job. `test_support` sits behind the `testing` feature,
  which only dev-dependencies turn on (`test-support` would trip `clippy::redundant_feature_names`).
  The PII scan reports each kind once per line, in plain words.
- Base crates, trace: the scenario privacy rules parse `scenario.toml` into the contracts'
  `Scenario` (so `eileen-trace` depends on `toml`). Audio passes only when the origin is
  `contributed-consented-audio`, `intent.audio.file` names it and the record at
  `intent.audio.consent` is in the folder. "Only placeholders in personal fields" is checked
  here, for every origin as section 4.8 states: a walk of `scenario.toml` and of every replay
  input line alongside the contracts' generated schema finds each `Personal` position (the
  `x-eileen-text` extension), and its text must be built only from the placeholders. A
  `scenario.toml` or replay line that does not parse fails as unreadable; problems name the
  file, the line and a JSON pointer, never the text.
- Base crates, rt: a spawned task also carries the caller's subscriber (and a blocking task its
  dispatcher), so a scoped subscriber in a test or a tool sees what the task logs. A panic
  message is logged whole as `pii.message`, which the files reduce to its length and keyed hash
  while the ring and the console keep it; the first cut replaced backtick-quoted text instead,
  which left an unwrapped error's `Debug`, an `expect` message and an assertion's values in the
  files. A blocking task is listed in `task::dump` from when a pool thread takes it, so a queued
  task never reads as blocking and a call outside a runtime leaves no entry.
- Base crates, supervisor: it uses `windows` rather than `windows-sys`, because process-wrap's
  `CreationFlags` takes `windows`' flag type; the root manifest's comment on `windows-sys` now names
  only the build guard and the dependencies whose features it lists. Children are of class
  `Sidecar`, `ClaudeSession` (below normal priority) or `Tool`; stderr lines are forwarded at INFO
  as `pii.line` (a Claude session's stderr quotes paths and prompt text), cut at 4 KB; restarts
  default to 250 ms doubling to 30 s, at most 5 in 10 minutes, reset after 2 stable minutes; the
  first delay never exceeds the maximum, doubling saturates, and a heartbeat whose deadline lies
  past the clock's range has none, so no policy value panics. A `ChildSpec`'s `Debug` lists its
  environment's names, never the values. The detached spawn falls back to a plain spawn only on
  access denied, and a supervised child's own detached spawn cannot leave its job (the test checks
  `broke_away` is false there). Stderr is read as bytes with at most 4 KB of a line kept and decoded
  lossily, so a tool writing in the ANSI code page or a megabyte with no newline neither stops the
  forwarding nor grows memory. `AudioBoost` is not `Send` on any OS. The off-Windows bodies of
  `opt_out_of_ecoqos` and `boost_audio_thread` are constants, so they carry a `cfg_attr` `expect` of
  `missing_const_for_fn` and `unnecessary_wraps` there; `free_disk_gb` keeps one body and splits the
  platform into a helper.

- The macOS lane waits until a pull request is ready (`amend/macos-when-ready`, 2026-12-24). That
  evening more than ten branches were pushed to within 20 minutes, and `logic-macos` waited for one of
  the account's five macOS machines, for the merge queue's draft too: 7 minutes in the median and 17
  at most, over the 46 jobs that started between 02:30 and 03:40 UTC. Read in code that day:

  | Project | What it does | What is taken, and what is better here |
  |---|---|---|
  | uv ([`plan.yml`](https://github.com/astral-sh/uv/blob/26bb5c78b06c26b55bf29f766eeb5ab703ad0f1d/.github/workflows/plan.yml), [`test.yml`](https://github.com/astral-sh/uv/blob/26bb5c78b06c26b55bf29f766eeb5ab703ad0f1d/.github/workflows/test.yml)) | macOS tests run on `main`, for a release, and on a pull request only with the label `test:macos` or `test:extended` | One job decides, by labels. There a pull request merges without them, and `main` finds the failure. Here none merges untested |
  | Servo ([`try-label.yml`](https://github.com/servo/servo/blob/a44025b7dcb55fc536470f6af7d6f1857d69889f/.github/workflows/try-label.yml)) | A label such as `T-macos` starts a run on that system and is taken off again; the merge queue runs them all | The label as a wish for one system. Here it stays on, so that the next push counts too, and no workflow needs a token that may write |

  Declined: a run for each label. GitHub cannot start a workflow for one label only, and the skipped
  jobs of the other labels' runs [count as passed](https://docs.github.com/en/actions/how-tos/write-workflows/choose-when-workflows-run/control-jobs-with-conditions),
  `all-green` among them. Declined for the same reason: an `all-green` that is skipped or passes on
  such a draft, since it would let the pull request merge from the moment it is ready until the next
  run starts. Hence the other name.
- The merge queue's drafts without `pr-meta`, 2026-12-25. Mergify writes the state of each check
  into the description of its draft. That edit starts `pr-meta` again, which takes the state of the
  check back to "waiting", so Mergify edits the description again, and once more when the check has
  passed. When a runner comes at once, that is over before Mergify looks. While runners were scarce
  it went on for up to 11 minutes: 356 runs for 80 drafts in 9 hours, up to 11 for one. 254 of them
  took a runner to do nothing, and one that still waits for its runner when the other checks have
  passed would hold up the merge.
  - A job that its condition leaves out takes no runner and has no state in between. Its conclusion
    is `skipped`, which `check-success` does not match, so the queue has to take that on its draft.
    Mergify's page on [how conditions read checks](https://docs.mergify.com/configuration/conditions/checks)
    has this `or`. For a pull request that wants to enter the queue a skipped check still does not
    count, although GitHub's branch protection would let it pass, and so would the conditions that
    Mergify adds for that.
  - Judged and not chosen: another name for the job when Mergify edits, as `ci.yml` ends with
    `draft-green`, so that the first run's pass stays the newest. It needs the condition in three
    places, one of them so that the edit does not cancel the first run. Nor a queue without drafts,
    which is a setting in Mergify's dashboard and needs every lane to run on pushes to the queue's
    [branches](https://docs.mergify.com/merge-queue/batches/ci).

- `lint-repo` joins the pull request lane with a baseline (`wp0/lint-repo-in-ci`, 2026-12-25).
  Section 4.6 lists it for every push, but no workflow ran it, and `main` held 21 problems, so new
  ones came in unseen. Waiting for a clean tree had not worked since phase A. `hygiene` now runs it
  (and `all-green` waits for `hygiene`), and `xtask/tidy/baseline.toml` lists the 21: each entry is
  the check's number, the file and the problem's text with its digits masked, so a line move or a
  module that grows stays the same entry. A new problem fails; so does an entry whose problem is
  gone, until it is removed, so the list only shrinks. `cargo xtask pre-push` now blocks on it too,
  as the phase A note above planned. Read in code that day:

  | Project | What it does | What is taken, and what is better here |
  |---|---|---|
  | rust-lang/rust tidy ([`ui_tests.rs`](https://github.com/rust-lang/rust/blob/97295bf56883f5f56efdd9bedc613510ef349a2b/src/tools/tidy/src/ui_tests.rs), [`deps.rs`](https://github.com/rust-lang/rust/blob/97295bf56883f5f56efdd9bedc613510ef349a2b/src/tools/tidy/src/deps.rs)) | `issues.txt` lists test files allowed an old name; an entry whose file is gone is an error until removed, and `deps.rs` does the same for an unused license exception | Taken: one checked-in list and the error on a stale entry. Better: tidy keys by file alone, so a second problem in a listed file passes; here the key holds the check and the problem, counted |
  | ruff ([`checkers/noqa.rs`](https://github.com/astral-sh/ruff/blob/c43b2afd786a3169a2dae50238f41932bfa81474/crates/ruff_linter/src/checkers/noqa.rs)) | `# noqa` comments excuse a finding on their line, and RUF100 reports one that excuses nothing | Taken: an excuse that matches nothing is itself reported. Declined: comments in the code, since several checks find problems in Markdown and TOML, and a list in one place shows the whole debt |

  Declined: a `--bless` option that writes the file. Adding a problem to the list should be a
  deliberate edit a reviewer sees, and removing one is a one-line deletion the report names.
- Of `main`'s runs that wait, only the newest stays (`amend/main-runs`, 2026-12-25). Each merge
  started a whole run on `main`, in most cases of a commit that the merge queue had tested minutes
  before (of 197 merges since December 23, 33 went in before the queue's own test of them had
  passed, since a later one that held them had). In five hours of that night 35 of these runs took
  301 minutes of the 1,500 that the account's five macOS machines had, and the macOS job of each
  waited 16 minutes on average and 41 at most. GitHub keeps
  [one waiting run for a group][ci-concurrency] and drops the older, so merges that come one after
  another share a run. The price: fewer runs find fewer tests that fail only now and then. Of that
  night's four failed runs on `main` two would not have run. The nightly lane, which repeats every
  test for 25 minutes, looks for such tests. Declined: leaving the macOS lane out on `main`, since
  only `main` saves the cache that every pull request starts from.

[ci-concurrency]: https://docs.github.com/en/actions/concepts/workflows-and-actions/concurrency

## Measurements

To record from the first CI runs and the owner's PC (acceptance 4 and 10): the Windows job times
cold and warm, the per-worktree target size of the stub workspace, the sccache hit rate after a
second worktree's build, and the build guard's baseline.

The first CI run, pull request #13 on 2026-10-21 (run 39562667916, workspace of `xtask` only, no
cache, since rust-cache saves only from `main`): `plan` 6 s, `hygiene` 15 s, `logic-linux` 28 s,
`windows-clippy` 51 s, `windows-test` 54 s, `all-green` 2 s; 70 s from the first job's start to
`all-green`'s end. `pr-meta` took 14 s in its own workflow. These are cold times for a one-crate
workspace. Warm times need the cache that this pull request's push to `main` saves, so the next
pull request records them, and `wp0/stubs` records both again with the full stub workspace,
beside its target size.

The next run, pull request #15 (`wp0/contracts`) on 2026-10-21 (run 39580553639, the workspace of
`xtask` and `eileen-contracts`): `logic-linux` and `windows-test` restored #13's `main` caches as
partial matches (the lockfile had changed), so only the contracts' new dependencies and the crate
itself compiled; `windows-clippy` found no cache and built cold. `plan` 4 s, `hygiene` 14 s,
`logic-linux` 91 s, `windows-clippy` 153 s, `windows-test` 184 s, `all-green` 3 s; 195 s from the
first job's start to `all-green`'s end, and `pr-meta` 19 s. Locally, on the owner's PC with 3.9 GB
free and 4 jobs, the warm `cargo nextest run --workspace` ran 165 tests in 11 s.

Locally for `wp0/base-crates` on 2026-10-21 (the owner's PC with 2.8 to 4.5 GB free, 2 to 4
jobs, below-normal priority): the warm `cargo nextest run --workspace --profile ci` ran 288 tests
in 4.7 to 7.0 s, the process tests included; clippy with `-D warnings`, the doc tests, `cargo doc`
with `-D warnings`, cargo-deny and cargo-machete passed on Windows. The Linux lane is CI's.
After the review fixes, on the same PC with 2.5 to 3.1 GB free and 2 jobs: 310 tests in 5.5 s
warm, and the same checks pass. This host has no Linux target, so the off-Windows code of the
build guard and of the supervisor's `qos` module was linted by compiling it here with
`cfg(windows)` and `cfg(not(windows))` swapped, under the workspace's lint table and
`clippy.toml`; the supervisor's `cfg(unix)` process code uses Unix-only APIs and waits for
`logic-linux`.

`wp0/stubs` on 2026-10-25, the full stub workspace (40 crates), pull request #96's run
40214464644 on 9e02dc5: the Linux and Windows jobs restored `main`'s caches as partial matches,
since the lockfile changed, so the stubs and their new dependencies (the native ones included)
built cold. `plan` 6 s, `hygiene` 21 s, `logic-linux` 97 s, `windows-clippy` 385 s,
`windows-test` 540 s, `all-green` 2 s; `pr-meta` 21 s. Warm times need the caches this pull
request's push to `main` saves, so `wp0/xtask` records them. The per-worktree target folder in
this cloud session (Ubuntu 24.04, debug, after `check`, `clippy`, `nextest` and the doc tests of
the whole workspace) holds 5.9 GB in `target/debug`, and 9.5 GB with the Windows cross-check and
`cargo doc` beside it. The owner's PC's Windows figure waits for a build there.

`wp0/xtask` on 2026-10-25, pull request #98's run 40223792187 on 2c12a07, the first with
`main`'s caches from `wp0/stubs` (warm, partial matches): `plan` 4 s, `hygiene` 21 s,
`logic-linux` 190 s (tests 55 s, the simulator's seed set 61 s with its build), `windows-clippy`
120 s (clippy 50 s, `fetch-native` 15 s), `windows-test` 165 s (tests 93 s), `all-green` 3 s;
`pr-meta` 21 s. Against `wp0/stubs`' cold run each Windows job took about 69 percent less time.

The cache, measured on 2026-11-01 over the week's runs (131 pull request runs with the Rust lanes,
27 `windows-test` logs read in full): a run whose cache key matched in full took a median of 3.0
minutes, and `windows-test` compiled only the 47 workspace crates; the 6 runs whose partial restore
purged week-old artifacts compiled 152 to 245 crates and took 5.7 to 10 minutes. One of them, after
`d19fbe6` added no crates.io package at all, still rebuilt 107. The cache held 11.1 GB in 28
entries, over GitHub's 10 GB limit. `wp0/ci-cache-fresh` answers both. Its own run 41310530260 found
no Windows cache, as expected once: the Windows images carry stable 1.99.1 beside the pinned 1.99.0,
so dropping it moved the Windows key from `d502fb97` to `d199978c`, and `main`'s first run after the
merge saves the new entries. On Linux, `main`'s current key (`a820fa96`) also hashes the image's
1.99.1; the pull request restored an older `df0daf48` entry, saved before the image moved, as a
partial match. To confirm the fix, read the `windows-test` log of a pull request that edits a
`Cargo.toml` or the lockfile and restores an entry `main` saved less than a week before, while that
entry holds dependencies first built more than a week earlier: rust-cache logs `full match: false`,
yet the tests step compiles only the workspace crates and the changed dependencies, not the 107 to
245 crates of before. The step that dates the artifacts prints how many files and folders it dated
in each folder in `main`'s logs, and `prune-caches` names each entry it deletes.

The build guard's baseline (acceptance 4, section 6.1 rule 1): `cargo xtask slots --baseline` on
the owner's PC writes its percentiles between these markers and its thresholds to
`buildguard.toml`.

<!-- baseline:start -->
Not measured yet.
<!-- baseline:end -->

The build guard with room for more builds (`wp0/guard-roomy`, 2026-12-21, on a Mac with 64 GB and
18 logical processors, about 80 percent of memory free). Six commands started together on a lock
folder of their own, with a stand-in for cargo that only waits, after 30 s of samples:

| Each build | Before | After |
|---|---|---|
| 10 s | 85.2 s from the first start to the last end | 22.2 and 23.2 s |
| 5 s | 61.2 s | 13.2 and 12.2 s |

One run before and two after, beside other agents' builds. Before, every build ran alone. In the
guard's log of the day before, slot 1 had served 40 of about 2,300 commands, and 17.2 of the 19.1
hours spent waiting had ended on the peak rule. On the same folder, with builds of the old guard
beside the new one: an old exclusive command kept new builds out, a new one kept an old build out,
and a build that had started in slot 2 kept old exclusive work waiting to its end.

The waiting line under load, with the same stand-in: one build of 150 s, an exclusive command 3 s
after it, then a build of 20 s asked for every 7 s, 34 in all. The exclusive command kept the others
out for its two minutes, let them go, and started 326 s after it was asked for: 27 of the later
builds went first and 7 still waited behind it. So nothing is held up for long, and exclusive work
in a steady stream of builds waits for a turn that comes by chance.

## Outcome

Open.
