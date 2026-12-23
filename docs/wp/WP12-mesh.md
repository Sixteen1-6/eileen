# WP12: Mesh, agents on every computer

The living plan for work package 12 of [BUILD.md](../BUILD.md#613-wp12-mesh-agents-on-every-computer)
section 6.13: OpenHarness inside Eileen as Mesh, without its company's services
([D91](../DECISIONS.md#d91-mesh-openharness-inside-eileen-without-its-companys-services-built-first)),
linked by Eileen's own relay ([D92](../DECISIONS.md#d92-eileens-own-relay-links-the-owners-machines)).
The agent doing the work keeps it current.

## Goal

From a Claude Code session on the owner's Mac, and later from Eileen's brain and workers, list
the owner's computers, start Claude Code or Codex on one of them, give it a task, answer its
questions, read its recap and stop it. OpenHarness's daemon does the work on each computer. Mesh
keeps its end-to-end encryption as upstream wrote it and removes the company's accounts, usage
reports, self-update, voice service, Store, Hub, billing and hosts. Four steps and one routine:

- M0, import: the fork's `eileen` branch in `mesh/` by `git subtree`, `NOTICE`, the Node lane
  with its license check, and the host check.
- M1, strip: D91's removals as a short series of commits on the fork, recorded in
  `mesh/EILEEN.md`, and the company's names and logos replaced.
- M2, link: D92's relay in `mesh/eileen/relay/` under `eileen_supervisor`, pairing by code with
  pinned keys, discovery on the home network, the direct path and the relayed path.
- M3, drive: `eileen-mesh`, the daemon as a supervised child on the Node 24 runtime Eileen ships,
  its socket protocol and line parser behind a fuzz target, the MCP tools of D91 through
  `eileen-mcp` under section 2.5's tiers, and `eileen mesh` with `eileen mesh mcp`.
- Upstream, from M1 on: `node mesh/eileen/update.ts <upstream commit>` replays the series on the
  fork, and a subtree pull brings the result into a pull request the owner approves.

## Branch, dependencies and files

- Branch: `wp12/<topic>` per pull request. Depends on WP0 phase A only. Wave: first from
  2026-12-12 (D91). Desktop: none; Mesh drives terminal sessions, never the screen. Its Node work
  takes no build slot.
- Owns: `mesh/` (the fork's `eileen` branch), `mesh/EILEEN.md`, Eileen's own files under
  `mesh/eileen/`, `crates/eileen-mesh`, the `eileen mesh` subcommands, fuzz target
  `mesh_daemon_line` with its corpus and regressions, `scenarios/mesh/` and this file.
- The fork is `Sixteen1-6/openharness`: `main` tracks upstream unchanged and `eileen` carries
  Eileen's series. Changes to `mesh/` are made on the fork first and arrive by subtree pull.
- By amendment to their owners' files: the Node lane in `.github/`, the host check in `xtask`,
  the new `eileen-contracts` types, the `eileen mesh` entry in `eileen-cli`, and the root
  manifest.

## Done when

The acceptance list of BUILD.md section 6.13, items 1 to 7, each recorded under Progress with its
evidence when it holds. The lines below are reminders; the full text in BUILD.md is the bar.

1. `mesh/` equals the fork's `eileen` branch at the upstream commit `mesh/EILEEN.md` names, and
   every path upstream has that `mesh/` lacks is in its list of removed paths; CI checks both.
2. The host check fails on a seeded company host. With outbound traffic blocked except the local
   network, the daemon starts, pairs and runs an agent session, and tries no other host.
3. The Node lane runs upstream's tests for what is kept and passes, and its license check fails on
   a seeded AGPL dependency.
4. On the owner's Mac and one other computer at home: pair, then from a Claude Code session using
   `eileen mesh mcp`, run Claude Code and Codex on the other computer through a task, a question
   and a recap each, and stop both. Record the times to pair, to start each agent and to its first
   output here.
5. Item 4 again through the relay, with the direct path blocked.
6. `mesh_daemon_line` clean for 10 minutes; snapshot tests pin the contracts types Mesh maps to;
   `eileen-mesh`'s tests pair two daemons through the relay on one machine in CI.
7. One upstream update rehearsed onto a commit at least a week newer than the import, with the
   commits that needed hand work and the time it took recorded.

Every pull request also meets the rules section 6.1 sets for every package.

## Status

M0 is in review as `wp12/mesh-import`. M1's strip is done on the fork apart from the names and
logos and the items under "Next" below. M2 and M3 have not started.

## Progress

| Order | Pull request | Branch | State |
|---|---|---|---|
| 1 | #218 | `amend/mesh-first` | Merged on 2026-12-12 as 88a96d3: D90 to D92, section 6.13 and milestone M0b |
| 2 | #222 | `wp12/host-check` | Merged on 2026-12-12 as d524e4e: the `mesh-hosts` check in `lint-repo`, by amendment to WP0's xtask |
| 3 | #223 | `wp12/node-lane` | Merged on 2026-12-12 as 3846419: the Node 24 lane for `mesh/`, by amendment to WP0's workflow and xtask |
| 4 | this pull request | `wp12/mesh-import` | In review: the import |

### The import

`git subtree add --prefix=mesh --squash` brought in the fork's `eileen` branch at 505d47bbd0:
upstream `main` at e03f8ba3 (2026-12-12) and 16 commits. `mesh/` matches the branch exactly: the
subtree's tree is c6d4e4f111 on both sides, and the import changes no file outside `mesh/`.
`NOTICE` gains OpenHarness's copyright and license.

The series, in order: leave out what D91 does not ship (`backend/`, `website/` and the Store
packages and covers under GPL, AGPL, LGPL, CC BY and EPL-2.0 terms); offline defaults with the
relay unconfigured; then the removals of routing, sign-in, product reports, self-update, voice
upload, the online Store, Hub and shared links, billing gates and company endpoints, with a
destination guard that limits the daemon's Node sockets to the local network and the configured
relay; then the test results; then the two commits this pull request needed, described below.
`mesh/EILEEN.md` lists 1,549 removed or edited upstream paths with their reasons.

Two fork commits came out of comparing the lane and the host check with the branch:

- ed36684b7f adds `mesh/eileen/license-check.mjs`, the script the lane runs. The fork's own audit
  compares lockfile entries with the pinned upstream commit, which a squashed subtree does not
  carry. The new check needs no history: it reads `deny.toml`'s allow list from the parent
  repository and the 96 upstream entries outside it from `mesh/eileen/license-review.txt`, fails
  on a GPL family or EPL-2.0 license, on an entry not recorded at the same version and integrity
  and on a stale line, and has its own tests, the seeded AGPL dependency among them.
- 505d47bbd0 leaves out upstream's README media, `.github/assets/readme/` (21 files, 39.2 MiB),
  which only `README.md` and upstream's CI tooling tests use.

Size: the tracked tree went from 503.7 MB (480.3 MiB, 24,183 files) to 462.6 MB (441.1 MiB,
24,165 files). The largest file is 9.0 MiB, a 3D model of the desk device under `devices/`, which
D91 keeps with the firmware outside every build.

### Node lane, run locally

The mesh job's package step, as `.github/workflows/ci.yml` runs it, on macOS 27.2 on Apple
Silicon with Node 24.24.0, on 2026-12-12: one package at a time, in a throwaway home and
temporary folder, with `CI=true` and a minimal environment. `npm ci` ran under `sandbox-exec`
with outbound traffic limited to loopback and a local proxy that allowed only
`registry.npmjs.org:443`; it refused nothing. The tests ran under the same sandbox without the
proxy, with `ps` and `top` allowed outside it, and Vitest capped at 4 workers
(`npm test -- --maxWorkers=4`) because the Mac is shared.

| Package | Result | Time |
|---|---|---|
| `cli` (with `plugins/harness-device-vscode`) | 43,882 passed, 4 failed, 566 skipped, in 1,701 files | 798 s, `npm ci` included |
| `companions`: build, `test:bundle`, tests | 1 and 1,838 passed | 24 s |
| `provider/reference-provider`, `example-provider`, `e2e` | 56, 93 and 74 passed | 11 s |
| `daemons/review/tools`, `desktop/tool/browser_viewer` | all pass, 16 passed | 9 s |
| 19 Store agents, 2 agent toolchains, 2 Store tools, 5 Store viewers | all pass: 943 Node tests and 205 Python tests, 25 skipped | 170 s |
| `node mesh/eileen/license-check.mjs` | passes: 1,674 entries in 29 lockfiles against `deny.toml`, 96 recorded for review | 1 s |

The four `cli` failures are the local WebRTC tests in `src/lib/terminalP2p.spec.ts` (3) and
`src/lib/terminalP2pTurnTls.spec.ts` (1): the peers' host candidates are on the Mac's network
addresses, which the loopback-only sandbox blocks. Both files fail the same way at upstream
e03f8ba3 under that sandbox, and pass on both trees (29 of 29) when the sandbox also allows UDP.
`src/lib/tmuxPaneInfo.spec.ts`, which failed on the machine that made the series, passed. The
counts match the series' own record: 43,886 run and 566 skipped. With a seeded AGPL-3.0 entry in
`mesh/cli/package-lock.json` the license check exits 1 and names it. No test left a process
running.

### Host check and repository checks

`cargo xtask lint-repo --check mesh-hosts` cannot run on the import: it stops with exit 2 at
`mesh/daemons/frames.json:1`, whose line exceeds the check's 1 MiB limit. Eight generated files
that D91 keeps have such lines: `daemons/frames.json`, `daemons/plates.json`,
`daemons/lookbook.html`, `daemons/review/eggs.html`, `daemons/review/lookbook.html`,
`daemons/review/traits.html` and the two `plates.g.dart` files of `desktop/` and `mobile/`. With
those lines split at their commas in the working tree for one run, the check passed over 24,160
files and found no company host.

The full `cargo xtask lint-repo` stops at the same file. With the lines split it reported 8,068
problems: `main`'s 23, unchanged, and 8,045 under `mesh/`, where Eileen's house rules meet
upstream's code: check 6 (house style) 6,810, check 10 (unsafe outside `ffi`) 781, check 2
(nested guidance files) 197, check 14 (spawns and the credential boundary) 136 and check 16 (test
rules) 121. CI does not run the full suite before WP0 phase B, and `pre-push` reports it without
blocking.

## Next

M0, after this pull request:

- Amendments to WP0's files, each a separate pull request:
  - The host check scans a line over 1 MiB in bounded pieces instead of stopping, so the eight
    generated files above pass. The Mesh lane fails on this pull request until it lands.
  - The numbered checks of `lint-repo` skip `mesh/`, as its file count already does; upstream's
    code follows upstream's rules, and Eileen's apply to `mesh/eileen/`, `crates/` and the rest.
  - The mesh job runs `mesh/cli`'s 44,452 tests in one 15-minute job with half the runner's cores
    as workers; locally they took 13 minutes with 4 workers. Upstream runs them in four shards of
    10 minutes (`vitest.ci.config.ts --shard=n/4`). Shard the suite or raise the limit.
  - The mesh job does not run Mesh's own tests, `node --test mesh/eileen/*.test.mjs`, which hold
    the license check's seeded AGPL case, the offline settings, the destination guard and the
    kept paths. They need `mesh/cli` built first (`npm run build`) and `python3`.
  - The root `Cargo.toml` excludes `mesh`. Cargo refuses `mesh/tui` and the other Rust tools
    inside Eileen's workspace ("current package believes it's in a workspace when it's not"),
    which matters once they are built from `mesh/`.
- Keep the subtree trailers when this pull request is squashed: the squash commit's message must
  end with `git-subtree-dir: mesh` and `git-subtree-split: 505d47bbd0e2d154cd945f911ae459d71c5adedd`.
  Without them `git subtree pull --squash` stops with "'mesh' was never added". Every later
  subtree pull keeps its own pair the same way.
- Acceptance 1's CI check: `mesh/` against the fork's branch, and upstream's paths against the
  removed list. The fork's `eileen/check.mjs` checks the list today; the parent needs a check of
  its own that does not fetch.

M1, remaining:

- Replace the Autonomous, OpenHarness and Harness names, application identifiers, icons,
  wordmarks and logos, and point package metadata and plugin manifests away from the upstream
  repository.
- Rewrite `mesh/README.md` and `mesh/docs/` for Mesh; both still describe the company's accounts,
  Store, Hub, subscriptions and voice service, and the README links the removed media.
- Remove the desktop's Hub and shared link screens once Flutter tests can run, and bundle or drop
  the Store screenshots the desktop loads from GitHub.
- Run the Flutter analysis and tests for `desktop/` and `mobile/`; the edited Dart files have not
  been compiled.
- Review the 96 npm entries in `mesh/eileen/license-review.txt` and the three Store agents whose
  setup fetches outside code (`juce-agent-toolkit`, `trailofbits-skills`, `remotion`).
- Decide whether to remove upstream's `.github/workflows/` and CI planner, whose tests fail on the
  removed folders.

M2: the relay of D92 in `mesh/eileen/relay/`, built from the signaling and forwarding parts of
upstream's removed `backend/` (`adapterWs.ts`, `harnessSession.ts`), with no accounts, database,
billing, voice or counters; run on the Mac under `eileen_supervisor`; pairing by the six-character
code with pinned keys; discovery on the home network; the direct path and the relayed path.

M3: `crates/eileen-mesh` and its contracts types by amendment, the daemon under
`eileen_supervisor` on Eileen's Node 24 runtime, the socket protocol and the
`mesh_daemon_line` fuzz target, the MCP tools through `eileen-mcp`, `eileen mesh` and
`eileen mesh mcp`, and the measurements of acceptance 4 and 5.

## Surprises

- Eileen merges by squashing, and a squash merge drops the subtree's trailers, after which
  `git subtree pull --squash` refuses with "'mesh' was never added". Keeping
  `git-subtree-dir` and `git-subtree-split` in the squash message is enough: a rehearsal in a
  scratch repository pulled cleanly with them, from a fresh clone too.
- Upstream keeps generated data on single lines of about 2 MiB, past the host check's limit.
- Eileen's numbered repository checks walk `mesh/` and report upstream's code by Eileen's rules.
- The fork's audit compared lockfiles with the pinned commit through git history, which a
  squashed subtree and a shallow CI checkout do not have.

## Decisions

- [D91](../DECISIONS.md#d91-mesh-openharness-inside-eileen-without-its-companys-services-built-first):
  Mesh is OpenHarness at a pinned upstream commit, held as a fork's branch in `mesh/` by
  `git subtree`, without the company's services, and WP12 goes first.
- [D92](../DECISIONS.md#d92-eileens-own-relay-links-the-owners-machines): Eileen's own relay
  replaces the company's server, and the end-to-end encryption stays as upstream wrote it.
- Upstream's README media is left out with `backend/` and `website/`: it shows the company's
  product, nothing kept reads it, and it was the largest folder D91 did not name.
- The license check reads the allow list from the parent's `deny.toml`, so Mesh and the Rust
  workspace cannot drift apart, and keeps the upstream entries awaiting review in a reviewed file
  rather than in git history.

## Outcome

Open.
