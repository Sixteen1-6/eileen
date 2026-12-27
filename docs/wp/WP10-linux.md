# WP10: Linux, Ubuntu first

The living plan for work package 10, Linux support with Ubuntu first, which
[LINUX.md](../LINUX.md) section 8 proposed and pull request #31 added to
[BUILD.md](../BUILD.md) as section 6.12. The agent doing the work keeps this file current. Each
pull request records itself in a file of its own in [WP10-linux/](WP10-linux/), as Progress says,
and this file and those together are WP10's record.

## Goal

Eileen runs on Linux, Ubuntu first, through the platform traits of BUILD.md section 3.4, in
`-linux` crates that mirror the `-win` crates, and the Windows design stays as it is.
[LINUX.md section 8](../LINUX.md#8-proposed-work-package-wp10-linux-ubuntu-first) proposes the
package and [section 7](../LINUX.md#7-phases-and-acceptance) its four phases:

- L0, now, beside W0 to W2: memory, machine facts, identity and the Linux lane;
- L1, during W2 to W4: the D-Bus services;
- L2, toward v0.2: audio, accessibility, input and the HUD, ending in slice S1 on Linux;
- L3: packaging and the Linux fleet.

WP10 runs on a Linux machine of its own and holds none of the owner PC's build slots. Whether L2
ships with v0.1 or v0.2 is the owner's call. The owner asked for Linux in the plan on 2026-10-21,
and the entry that records it is proposed below.

## Done when

The acceptance of each phase in [LINUX.md section 7](../LINUX.md#7-phases-and-acceptance), each
recorded here with its evidence when it holds:

- **L0.** Both PR lanes of [LINUX.md section 6](../LINUX.md#6-testing-on-linux) green on
  `ubuntu-24.04` and `ubuntu-26.04`; a `SystemMemory` sample that matches recorded `/proc`
  fixtures exactly and a live reading within the kernel's own figures; machine facts read in
  under 200 ms, BUILD.md section 2.16's budget, on a real Ubuntu desktop.
- **L1.** Each D-Bus backend passes its trait's conformance suite against a fake service in CI and
  against the real service on Ubuntu 26.04. Partly met since 2026-12-17, when the suites merged
  (LINUX.md section 6): every L1 backend but `SecretStore` passes its suite in CI's `logic-linux`
  as far as it serves the trait, `MediaSessions` (#299), all of `ShellHost` (#299, #490),
  `SystemMemory` and `MachineProbe` with the power facts (#458), `Apps` and `RecentSources` (#452,
  #487), beside `PathProbe` (#479), whose `handler` cases run over XDG folders of the stage's own
  since #460. Against the desktop lane's real services the cases of `MediaSessions`,
  `ShellHost`'s toasts, keep-awake, lock and sign-in entry, `Apps`, `SystemMemory`,
  `MachineProbe` and `PathProbe` give the verdicts their tests expect, many unchecked where the
  lane lacks a step (Acceptance records, below, with their runs); the lane runs CI's
  `RecentSources` stage again, which does not count as the real service: that waits for an app
  there that records openings through GTK's recent manager. `SecretStore`'s suite runs on its
  fake alone (`wp10/secret-store-suite`), since nothing serves the trait on Linux until #111.
- **L2.** S1-L on Ubuntu 26.04: the real microphone and speakers, mute and tray, one fast-path
  command, one barge-in, one brain answer and one Claude job, with latencies recorded.
- **L3.** LINUX.md section 7 names its builds (`.deb`, then Flatpak; the Linux fleet; the Linux
  part of `TESTING.md`) and no acceptance yet.

Every pull request also meets the rules BUILD.md section 6.1 sets for every package, among them:
small (logic changes under about 500 lines), the Evidence section first, merged only with
`all-green` and `pr-meta`, this file and the crate docs current, and a fuzz target for every new
parser of untrusted input. WP10's acceptance is BUILD.md section 6.12 (from #31), and this file follows that text.

## Progress

Each pull request records itself (AGENTS.md, "Making a change", rule 9) in a file of its own,
`docs/wp/WP10-linux/<topic>.md`, named after its branch, `wp10/<topic>`, so no two of them conflict
there; [record-per-pr.md](WP10-linux/record-per-pr.md) is the first. Its headings are named as in
this file, and it has only those it needs:

- Progress, always: the branch, the type, what it brings and the acceptance item it advances,
  written as what `main` holds once it merges, so no later edit is needed;
- Findings for other packages, Surprises, Decisions to record, and Measured, and not yet
  verified: what it adds to each. A new finding has a short title and no number, and is cited by
  its file and that title. A later pull request that settles any of these, or makes it false, says
  so where it stands, in that file, and keeps its title.

No list names these files, since every pull request would edit it. The squash commit that adds a
file gives the number and the date, in UTC:

```sh
TZ=UTC git log --first-parent --date=iso-local --diff-filter=A --name-only origin/main -- docs/wp/WP10-linux/
```

This file's own lists under those headings are closed: nothing is added, moved or renumbered,
since code cites the findings by number. Only a pull request opened before `wp10/record-per-pr`
merged may still bring what its branch added to them, or move that to a file of its own. What
states the present is still edited here, each pull request only the lines its change concerns:
Acceptance records, the Still open and Not yet verified lists, and an older finding or decision
that the change settles or makes false. A record pull request, such as `wp10/record-wave-6`,
brings the rest of what states the present, such as the plans, up to date with `main`.

The table holds what merged through 2026-10-27, in merge order, with each squash commit, and the
list under it what came after, until `wp10/record-per-pr` closed it. The merge dates in this file
are GitHub's merge time in UTC, and the commits are git's (`git log --first-parent origin/main`).

| Order | Pull request | Branch | State |
|---|---|---|---|
| 1 | #26 | `Ubuntu-Compatible` | Merged on 2026-10-22 as e4aff64: `docs/LINUX.md`, `eileen-shell-linux` and `eileen-apps-linux` |
| 2 | #27 | `wp10/pins-amendment` | Merged on 2026-10-22 as 8aa499f: BUILD.md section 4.1's `tokio` 1.53.2 and the Linux pins (`rustix`, `zbus`, `quick-xml`) |
| 3 | #28 | `wp10/parser-fixes` | Merged on 2026-10-22 as db428f3: two parser fixes the fuzz invariants found |
| 4 | #30 | `wp10/codeowners-linux` | Merged on 2026-10-22 as 39e389e: Ayham beside the owner on the Linux paths in `.github/CODEOWNERS` |
| 5 | #31 | `wp10/build-amendment` | Merged on 2026-10-22 as 9c6a6f3: WP10 into BUILD.md as section 6.12, with the three `-linux` crates in section 3.1 |
| 6 | #32 | `wp10/parser-fuzzing` | Merged on 2026-10-22 as 8bdf1f4: fuzz entries, seed corpora and property tests for the Linux parsers |
| 7 | #33 | `docs/wp10-linux` | Merged on 2026-10-22 as a5dfa2f: this file, and LINUX.md's pointers to it and to #31 |
| 8 | #35, #36, #37 | `wp10/dbus-errors`, `wp10/dbus-names`, `wp10/dbus-portal` | Merged on 2026-10-22 as 7e971a2, 5f74241 and 437c4d8: `eileen-dbus-linux`, the D-Bus helpers the Linux crates share |
| 9 | #38 to #45 | `wp10/session-autostart`, `-lock`, `-keep-awake`; `wp10/notifications`, `wp10/notification-events`; `wp10/power-upower`, `-profiles`, `-changes` | Merged on 2026-10-22, in order, in `eileen-shell-linux`: session #38 to #40 (bcfa948, cd587dd, 6ec27e5), notifications #41 and #42 (157d9f8, d2f3277), power #43 to #45 (017aa3f, fa4b7ea, c12af36) |
| 9 | #46 to #53 | `wp10/open-portal`, `-launch`; `wp10/recent-values`, `-xbel`, `-files`; `wp10/mpris-values`, `-sessions`, `-watch` | Merged on 2026-10-22, in order, in `eileen-apps-linux`: open #46 and #47 (e499cf6, 2aa324e), recent #48 to #50 (739e69d, c01f5de, f7e7dd2), MPRIS #51 to #53 (64a8167, d247798, 8734897) |
| 10 | #54 | `docs/wp10-progress` | Merged on 2026-10-22 as 2cd4eeb: this file's progress, and LINUX.md's L1 rows and status as built |
| 11 | #55, #56, #57 | `wp10/recent-fifo`, `wp10/autostart-refused`, `wp10/dbus-plumbing` | Merged on 2026-10-22 as bbc5426, d7af417 and 7fc7518: `RecentlyUsed` refuses a FIFO or a device in its file's place, `AutostartError` maps a refusal and a missing folder as `FileError` does, and the D-Bus plumbing the backends repeated moved into `eileen-dbus-linux` |
| 12 | #58 | `docs/wp10-followups` | Merged on 2026-10-23 as 8df0a20: this file's follow-ups, and LINUX.md's line on the shared helpers |
| 13 | #60, #63 | `wp10/base-crates-lock`, `wp10/base-crates-sync` | Merged on 2026-10-24 and 2026-10-25 into WP0's `backup/wp0-base-crates`, which reached `main` as #73 (a67d096): quick-xml and the Linux crates' edges in its lockfile, then `main`'s tokio 1.53.3 (#59) and #61 merged into it |
| 14 | #61 | `wp10/dbus-bridge-amendment` | Merged on 2026-10-24 as d94f348: BUILD.md section 3.1 lets `eileen-dbus-linux` depend on `eileen-platform` and `eileen-stdx` |
| 15 | #67 to #70 | `wp10/index-fifo`, `wp10/mpris-concurrent-reads`, `wp10/index-walk-links`, `wp10/recent-read-limit` | Merged on 2026-10-25 as 29faabc, 08ec419, cdc98ac and b94d9de: the index opens each entry without waiting on a FIFO and skips one over 1 MiB, the MPRIS listing reads every player at once, the index walks each folder once and at most 1024 under each `applications` folder, and `RecentlyUsed` refuses a file over 16 MiB |
| 16 | #62 | `wp10/dbus-bridge` | Merged on 2026-10-25 as edbc939: the `Bridge` from the synchronous traits to the async D-Bus clients, and `From<DbusError> for PlatformError` |
| 17 | #64, #65, #66 | `wp10/shell-traits`, `wp10/media-traits`, `wp10/apps-traits` | Merged on 2026-10-25 as dff9ee4, 859b08e and cc2f908: `ShellHost` and `SystemMemory` (`LinuxShell`, `LinuxSystemMemory`), `MediaSessions` (`LinuxMedia`), and `Apps` and `RecentSources` (`LinuxApps`, `LinuxRecent`) |
| 18 | #85 | `wp10/shell-keep-awake-connects` | Merged on 2026-10-25 as 2d5acb8: the keep-awake holder connects both buses within half the call's deadline, and a bus that hangs is a late holder, not an absent one |
| 19 | #93 | `wp10/shell-global-shortcuts` | Merged on 2026-10-25 as c52d68c: `ShortcutsSession`, a client of the GlobalShortcuts portal, and `Request::answer` with the portal's results |
| 20 | #79, #81, #82, #88, #89 | `wp10/trace-retention`, `wp10/trace-schema-parents`, `wp10/trace-ring-dump`, `wp10/trace-card-rule`, `wp10/trace-privacy-paths` | Merged on 2026-10-25 as 5e6810b, 863ef08, 15dfb9a, ac9433d and b0d9320: amendments to WP0's `eileen-trace` for the review of #73 (Findings for other packages) |
| 21 | #84 | `wp10/amend-spawn-bans` | Merged on 2026-10-25 as 546d308: amendment of BUILD.md section 4b.2 and both `clippy.toml` files, which ban the spawn forms that skip `eileen_rt::task` |
| 22 | #114 | `wp10/deny-zstd-advisories` | Merged on 2026-10-26 as 1013e1c: amendment of section 4b.3, `deny.toml` ignores four build-time `zstd` advisories with three bans, under decision D80 |
| 23 | #78, #80 | `wp10/desktop-crate-row`, `wp10/audio-crate-amendment` | Merged on 2026-10-26 as 7792c0d and d4945f2: amendments of section 3.1 with the rows of `eileen-desktop-linux` and `eileen-audio-linux`, and their CODEOWNERS lines |
| 24 | #106, #115, #117 | `wp10/supervisor-child-tree`, `wp10/supervisor-class-stderr`, `wp10/supervisor-detached-reap` | Merged on 2026-10-26 as 7bded52, af6a39a and a84c198: amendments to WP0's `eileen-supervisor`, a supervised child's whole tree killed and reaped on Linux, a Claude session's nice value and stderr drained in `wait`, and the detached guard reaped on Unix (Findings for other packages) |
| 25 | #86, #92 | `wp10/trace-spantrace-pii`, `wp10/trace-console-nonblocking` | Merged on 2026-10-26 as 5a0741e and 6c8f078: amendments to WP0's `eileen-trace`, no `pii.` span fields in a logged `SpanTrace`, and the console on a thread of its own |
| 26 | #105, #108 | `wp10/rt-thread-names`, `wp10/buildguard-cargo-tree` | Merged on 2026-10-26 as 2502a63 and 1499ed6: amendments to WP0's `eileen-rt` (thread names within Linux's 15 bytes) and `eileen-buildguard` (a stopped build kills cargo's whole tree, at nice 10) |
| 27 | #109 | `wp10/linux-fuzz-targets` | Merged on 2026-10-26 as a9399fa: the three Linux fuzz targets in `fuzz/`, declared with their crates as dependencies; built by CI's fuzz job once it exists |
| 28 | #104 | `wp10/linux-crate-docs-owns` | Merged on 2026-10-26 as 84822d2: the Linux crates' `# Owns` sections kept to three bullets, which leaves `lint-repo` the two check 14 problems in `eileen-dbus-linux`'s `testing.rs` |
| 29 | #107, #110 | `wp10/shell-shortcuts-holder`, `wp10/shell-tray` | Merged on 2026-10-26 as d94057a and e4139be: `register_hotkey` and `watch_input` through the GlobalShortcuts portal, and `set_tray` as a StatusNotifierItem with a dbusmenu menu |
| 30 | #83 | `wp10/linux-desktop-lane` | Merged on 2026-10-26 as d446972: amendment of section 4.6 with the nightly Linux desktop lane, its `session` job and the first four `linux_session` tests |
| 31 | #87 | `wp10/desktop-atspi-client` | Merged on 2026-10-26 as 4729302: `eileen-desktop-linux` with a bounded AT-SPI2 client, the first of `eileen-desktop-linux`'s L2 pull requests, which #94 and #112 build on |
| 32 | #90 | `wp10/audio-rtkit` | Merged on 2026-10-26 as aac5055: `eileen-audio-linux` with `register_audio_thread` through RealtimeKit |
| 33 | #103 | `wp10/docs-linux-status` | Merged on 2026-10-27 as 7de0357: this file and LINUX.md brought up to date with `main` at a84c198 |
| 34 | #91 | `wp10/linux-session-tests` | Merged on 2026-10-27 as b13e05c: five more `linux_session` tests for the shell's clients (the power facts and their stream, notifications and their `Closed` event, the Inhibit portal's GTK backend), and the lane's session unit without `CAP_WAKE_ALARM` in its bounding set, so that bwrap starts |
| 35 | #118 | `wp10/supervisor-stderr-forwarding` | Merged on 2026-10-27 as 71b8dad: amendment to WP0's `eileen-supervisor` and `eileen-cli`, a child's stderr forwarded from `spawn` on every OS, with `ChildSpec::raw_stderr` for a caller that wants the raw pipe (SU5, Findings for other packages) |
| 36 | #121 | `wp10/desktop-lane-apt` | Merged on 2026-10-27 as 56ea109: amendment of section 4.6, the desktop lane's packages from an Actions cache keyed by the runner image and the package list, and its install step within 10 minutes of its own |
| 37 | #123, #122, #124 | `wp10/rtkit-fallback`, `wp10/tray-watcher-bounds`, `wp10/mpris-parallel-reads` | Merged on 2026-10-27 as 2fda2e9, fb82ae3 and 7f493bf: the RealtimeKit fallback never lowers a thread's nice level, and a request whose connection failed is reverted over a new one (#90's follow-ups); the tray answers within its deadline when the watcher stalls, and asks a watcher that refused again (#110's); MPRIS players are read concurrently in the watch, each within one bound (#65's and #68's) |
| none | #29 | `Ubuntu-Compatible-L1` | Closed: the first D-Bus work as one pull request, replaced by orders 8 and 9 |

Since 2026-10-28, one line per pull request, each added by the pull request itself:

- `wp10/shortcuts-portal-restart`, #199 (fix, merged on 2026-12-13 as 6b05933): the
  GlobalShortcuts holder follows the owner of `org.freedesktop.portal.Desktop` and binds its set
  again in a session on the name's new owner, and reports the user's later changes
  (`ShortcutsChanged`, this session's only) as `ShortcutsBound`.
- `wp10/record-wave-6`, #196 (docs, merged on 2026-12-13 as 2677611): this file and LINUX.md
  brought up to date with `main` at 37c42dc: #91, #118 and #121 to #124 recorded, what decision
  D86 asks of WP10 planned, what `main` gained around WP10 through 2026-12-13 recorded as other
  packages' work, the acceptance records of BUILD.md section 6.12, the open pull requests' status,
  and this list in place of new table rows.
- `wp10/rtkit-realtime-threads`, #198 (fix, merged on 2026-12-13 as e79f917):
  `register_audio_thread` reads the thread's policy from procfs and leaves a thread already
  real-time as it is, with no bus call at all.
- `wp10/linux-local-time`, #202 (feature, merged on 2026-12-13 as 9a5fcb6): `zone::local_offsets`
  in `eileen-shell-linux`, the local time zone's offsets from `/etc/localtime` (TZif versions 1 to
  4, RFC 9636, the footer's rule included) for `CoreConfig.local_time` (BUILD.md section 3.3.3,
  decision D86), which `eileen-cli` does not call yet, and the `linux_tzif` fuzz target with its
  corpus.
- `wp10/zbus-6`, #203 (refactor, merged on 2026-12-13 as 88395fe): the five `-linux` crates on
  zbus 6.5.0, superseding Dependabot's #207 (6.3.0) and the closed #167; BUILD.md section 4.1's
  pin and comment follow in the amendment #204. Advances no acceptance item to done: it keeps item
  1's Linux checks and item 2's backends passing against their fakes on zbus 6.5.0 (Measured,
  below).
- `wp10/ipc-linux-plan`, #200 (docs, merged on 2026-12-17 as acfd7b0): LINUX.md section 5's plan
  for the Linux forms of decision D86's `ipc` module and `PathProbe`, with each Windows
  behaviour's Linux mechanism, what it guarantees and does not, and its kernel floor on Ubuntu
  24.04 and 26.04; `run/` under `$XDG_RUNTIME_DIR/eileen/`; and here the pull requests that build
  them, what WP2's interfaces can keep neutral for Linux, and the decision to record.
- `wp10/linux-machine-probe`, #307 (feature, merged on 2026-12-17 as 3b99cdd), which replaces
  #201: `MachineProbe` for `LinuxMachineProbe` on the machine contracts, the facts within the
  caller's deadline, the load, and `watch`'s power changes; WP0's three fixture machines checked
  as shapes the Linux probe expresses; the facts timed in the desktop lane against BUILD.md 2.16's
  200 ms (acceptance 1, below). #201 was written on the owner's #191 before #191 merged as one
  squash commit, f85d33e, so its branch held #191's earlier commits; #307 is the same change built
  on `main`.
- `wp10/path-probe-linux`, #298 (feature, merged on 2026-12-17 as 749877d): `PathProbe` on Linux
  (decision D86) as `LinuxPathProbe` in `eileen-shell-linux`: `full_path`, `final_path` (the
  `openat2` walk, the `/proc` answers, the mount rules from `mountinfo`), `link_names`,
  `short_path` and `share`, with `eileen-apps-linux`'s `bounded` moved into `eileen-dbus-linux`
  for both crates. It advances BUILD.md 6.12 acceptance 3 (slice S1's Claude job needs paths
  classified on Linux, where every path that needs a probe is `Unknown` until a probe is wired)
  and 4 (the `linux_mountinfo` invariants cover the parser's new fields, and a new seed replays in
  `it::fuzz_corpus`), and closes neither.
- `wp10/conformance-suites`, #299 (feature, merged on 2026-12-17 as 05a64d7): the conformance
  suites of `MediaSessions` and of `ShellHost`'s toasts, keep-awake and lock state, on each
  trait's fake and on the Linux backends over the private bus, with cases for the desktop lane's
  real services, which passed in its `Linux desktop` run 49053270839; a control of a media player
  that is not on the bus answers `NotFound`. It advances BUILD.md 6.12 acceptance 2 from open to
  partial (Acceptance records, below).
- `wp10/conformance-machine`, #458 (feature, merged on 2026-12-17 as d05294c): the conformance
  suites of `SystemMemory` and of `MachineProbe` with the power facts, on each trait's fake, on
  `LinuxSystemMemory` and `LinuxMachineProbe` over the laptop fixture machine with fake `UPower`
  and power-profiles-daemon services for `watch`, and on the desktop lane's real machine and power
  daemons, which passed in `main`'s scheduled `Linux desktop` run 50031964503. It finds no WP10
  bug, and records what the two traits' docs leave open (CS7 and CS8); it advances BUILD.md 6.12
  acceptance 2, which stays partial (Acceptance records, below).
- `wp10/ipc-linux-pipes`, #456 (feature, merged on 2026-12-17 as a4ea434), which replaces #290:
  the Linux forms of `eileen-supervisor`'s `PipeServer` and `PipeConn` (decision D86, LINUX.md
  section 5), a stream Unix socket in a checked 0700 `$XDG_RUNTIME_DIR/eileen/`, the name held by
  a `flock` on `<name>.lock` for the server's life, a stale socket replaced, a missing server told
  from a busy one, and both ends' process ids from `SO_PEERCRED`, with 18 tests, 14 of them on
  real sockets. The caller checks answered `Unsupported` on Linux until #463. It advances
  acceptance 3 by one of slice S1's preconditions (Acceptance records, below). #290 was written on
  the owner's #213 before #213 merged as one squash commit, 6c63bf0, so its branch held #213's
  earlier commits; #456 is the same change built on `main`, beside #438's caller checks.
- `wp10/recent-watch`, #453 (feature, merged on 2026-12-17 as d1918a3): `LinuxRecent::watch`
  serves `RecentSources::watch`, reporting each file `recently-used.xbel` gains under the roots,
  or holds at a newer time, once, from inotify watches (through `rustix`) on the list's folder and
  the nearest folder above it, on a named thread that ends when the subscription drops. Only
  absolute paths with no `..` count, as roots and in the list, so the list cannot leave a root
  through `..`; a symbolic link under a root is followed as written. `thumbnail` answered
  `Unavailable` until #459.
- `wp10/conformance-apps-recent`, #452 (feature, merged on 2026-12-17 as 1730b3e): the conformance
  suites of `Apps` and `RecentSources`, on each trait's fake, on `LinuxApps` and `LinuxRecent`
  over folders of their own and the opener's fakes on the private bus, and `Apps` against the
  desktop lane's session bus and its `OpenURI` portal (run 49992806175), where CI's
  `RecentSources` stage runs again; `LinuxApps` answers `NotFound` for an app uninstalled since
  its last index. On `wp10/recent-watch`'s `watch` the three watch cases judge `LinuxRecent`,
  which keeps them.
- `wp10/shell-linux-component`, #455 (feature, merged on 2026-12-17 as 9f92784):
  `eileen_shell_linux::component` and `ShellConfig`, the shell's component for `eileen run`
  (BUILD.md section 3.3.15), as `eileen-shell-win` has one. It claims `EffectFamily::Notify` and
  shows each toast through `Notifier` on the bridge, from a named thread of its own, each within
  the config's deadline; a toast the server refuses, one past its deadline and one with no server
  are dropped, since `Effect::Notify` has no answer. Without a session bus at start it runs on
  idle; at shutdown or the source's close it stops the toast under way, drops its bridge handle
  and ends with `Ok`. It sends no input: the tray, the hotkeys, notification actions and mute wait
  for the owner (Findings for other packages). `eileen-cli` does not start it yet. Advances
  acceptance 3 by a step of the wiring, none to done.
- `wp10/path-probe-desktop-entries`, #449 (feature, merged on 2026-12-17 as d487cbe):
  `LinuxPathProbe::shortcut_target` reads a desktop entry (`.desktop`), Linux's shortcut, as
  stored: a `Link`'s `URL`, a `file:` URL as its path, an `Application`'s program from `Exec`,
  `None` for an entry that names no file, and `Refused` for a file that is not a desktop entry or
  that names its file in a form a launcher reads otherwise; the walk reaches the file under
  `final_path`'s rules, within the caller's deadline. The desktop entry parser moves from
  `eileen-apps-linux` into `eileen-dbus-linux` for both crates, with its tests, and the
  `desktop_entry` fuzz target and its corpus replay keep calling it. `handler` still answers
  `Unavailable`. It advances BUILD.md 6.12 acceptance 3 (slice S1's Claude job needs a shortcut's
  target classified, and on Linux every `.desktop` file's was `Unavailable`:
  `eileen-shell-linux::it::paths::a_desktop_entry_names_its_link_or_program_as_stored_and_is_read_through_links`
  and the `paths::entry` unit and property tests) and keeps acceptance 4's `desktop_entry` replay
  passing over the moved parser
  (`eileen-apps-linux::it::fuzz_corpus::desktop_entry_corpus_replays`); it closes neither.
- `wp10/ipc-linux-callers`, #463 (feature, merged on 2026-12-17 as 396ebbd), on #456's pipes: the
  Linux forms of the `ipc` module's caller checks (D86, LINUX.md section 5), through rustix's safe
  calls with no unsafe code. `Peer` opens `/proc/<pid>` once and reads every fact through it,
  refusing a process that is another user's, not dumpable, without its main thread or started
  after `since`; `PeerFacts` names the image only while its path holds the file the process runs,
  and the jobs by session, each registry entry holding its child's session and a pidfd, so a
  reaped leader's number matches no job; `tcp_client_pid` asks `sock_diag` for the client's
  socket, IPv4 or dual-stack, and walks the user's `/proc/<pid>/fd`, naming no process when two
  whose descriptors it can read hold it; `write_user_only` renames a synced file of mode 1600 over
  the token. 26 tests: 12 on real processes and sockets, 2 on real files, and 12 unit and property
  tests of the clock and of the `stat` and `sock_diag` answer parsers, whose property tests feed
  them any bytes. It advances acceptance 3 by another of slice S1's preconditions (Acceptance
  records, below).
- `wp10/recent-thumbnail`, #459 (feature, merged on 2026-12-17 as 6b0210d):
  `LinuxRecent::thumbnail` serves `RecentSources::thumbnail` from the freedesktop thumbnail cache
  (the Thumbnail Managing Standard 0.9.0) through `ThumbnailCache`, which `with_thumbnails` gives
  it, in the session's new `cache_home`: the smallest of `normal`, `large`, `x-large` and
  `xx-large` that reaches the edge asked for, else the largest, valid while its `Thumb::URI`,
  `Thumb::MTime` and, when there, `Thumb::Size` agree with the file, as `GLib`'s check has it,
  scaled down to the edge. The MD5, the URI as `GLib` writes it and the reader of the PNG's text
  chunks, which checks every length and CRC, are the crate's own; `image` (BUILD.md 4.1's pin, now
  in the lockfile) decodes within 1024 pixels a side; all of it runs on a named thread within
  `DEFAULT_DEADLINE`. Without a cache it answers `Unavailable`. The text reader has the fuzz
  target `thumbnail_text` and its corpus. #452's `RecentSources` stages, CI's and the desktop
  lane's, give `LinuxRecent` an empty cache, so the thumbnail case judges `thumbnail`'s answer and
  is unchecked only from its last step, the thumbnail a stage keeps, which none wrote until #487
  gave CI's stage thumbnails of its own.
- `wp10/shortcuts-backend-restart`, #474 (fix, merged on 2026-12-17 as 189f6ad): the
  GlobalShortcuts holder follows the owners of GNOME's and KDE's portal backend names too, since
  xdg-desktop-portal 1.18 to 1.21 keeps a session whose backend restarted, dead, and sends its
  client no `Closed`; when either name loses its owner, the holder closes the dead session and
  binds the set again in a new one, once per restart, reporting the answer as `ShortcutsBound`, or
  waits for the portal's next owner when the portal went with its backend. Advances no acceptance
  item.
- `wp10/tray-watcher-retry`, #475 (fix, merged on 2026-12-17 as 6f6357d): the tray holder keeps
  `set_tray` quick while the watcher stalls, and asks a watcher that turned the item down again
  (#110's and #122's). A call waits for a registration under way only until it stalls, half a
  second after it started, then answers `Unavailable` as soon as its state is shown, as while no
  watcher has the item (`ShellHost::set_tray`'s doc, "Shows the tray state.", names no other
  answer for that state); the registration goes on, and a late answer stands. A watcher that
  refused or did not answer is asked again after `TraySettings::retry_after`'s waits (30 s,
  doubling up to 10 minutes), and a new owner of its name at once, which starts the waits over;
  one registration is under way at most, and a call no longer registers again itself.
- `wp10/bus-connect-bound`, #467 (fix, merged on 2026-12-17 as 0fe46ef): every bus connect the
  `-linux` crates make, through `eileen-dbus-linux`'s `session_bus`, `system_bus`, their `_within`
  forms, `bus_at_within` and the bridge's `Buses`, ends within its connection's method timeout,
  the socket's connect, the SASL handshake and `Hello` included, which zbus bounds not, as
  `DeadlineExceeded` naming the bus, with its socket closed; the accessibility bus's within its
  call timeout. The holders that bound their connects themselves keep a bus whose own bound passed
  first late, not absent. It keeps acceptance 2's backends to BUILD.md section 2.1's rule 2 and
  closes no item.
- `wp10/mpris-listing-bound`, #466 (fix, merged on 2026-12-17 as 61dac03):
  `MprisSessions::sessions` ends within one method timeout as a whole, the names, then every
  player's owner and read at the same time, so an owner the bus never gives leaves out only that
  player and `LinuxMedia::sessions` answers within its deadline; the watch's listing asks for the
  owners at once within the same bound, and the watch reports each read as it finishes, so a
  player that never answers holds back no other player's change. It advances no acceptance item:
  `LinuxMedia` still passes the `MediaSessions` suite (acceptance 2), and the new cases sit beside
  `MprisSessions`' other tests, since neither rule is the trait's.
- `wp10/dbus-error-names`, #473 (refactor, merged on 2026-12-17 as 0eb81fc): two rules for error
  names a callee chose move into `eileen-dbus-linux`'s `DbusError`, each tested there.
  `DbusError::from_app`, the AT-SPI2 client's rule, makes an error reply to a call to an app whose
  name no mapping knows `Invalid` with the detail "an error name the callee may have chosen" (the
  bus can answer in the app's place, and zbus keeps no sender for a name it defines), for the
  AT-SPI2 client as before and now for MPRIS's `control` and the opener's `Activate` and `Open`,
  which kept the name although `mpris.rs` says errors never carry a player's text. MPRIS's
  property reads use it too, though no error of theirs leaves the crate.
  `DbusError::already_gone`, `notifications.rs`'s rule for a notification already closed, moves
  unchanged. The desktop's services keep their names, which tell their failures apart
  (`error.rs`'s doc). It advances no acceptance item.
- `wp10/machine-displays`, #471 (feature, merged on 2026-12-17 as 7937215):
  `LinuxMachineProbe::watch` reports `Displays` (BUILD.md section 2.16) from the kernel's DRM
  uevents: each watch opens a `NETLINK_KOBJECT_UEVENT` socket on the kernel's group, read by a
  named thread of its own, takes a message only from port id 0 with `SUBSYSTEM=drm`, and counts
  the connected DRM connectors once a burst is quiet, reporting a count that changed; the facts'
  `monitors` counts the same connectors, so a monitor turned off in the display settings now
  counts. A watch whose socket does not open keeps its power changes and logs why once; a count
  past `DEFAULT_DEADLINE` is given up and logged once, and no other starts until it returns. With
  it come the `linux_uevent` fuzz target and its 18 seeds, and the `MachineProbe` suite's display
  case kept on the fixture stage. It advances BUILD.md 6.12 acceptance 2 and 4, and closes neither
  (Acceptance records, below).
- `wp10/rtkit-revert-policy`, #477 (fix, merged on 2026-12-17 as 4aa03b3):
  `register_audio_thread`'s revert reads the thread's policy and nice level again, just before its
  call, and leaves a thread that something else changed after its promotion as it is: one no
  longer `SCHED_RR` at the priority rtkit granted, or no longer `SCHED_OTHER` at the fallback's
  nice level. It logs why at INFO and sends only the read of `RTTimeUSecMax`, so that rtkit 0.14
  forgets a grant the thread no longer holds when it is left at a nice level of 0 or higher; a
  read that fails reverts as before. It advances no acceptance item: it corrects the registration
  that slice S1's audio threads (acceptance 3) will rely on.
- `wp10/open-portal-close`, #478 (fix, merged on 2026-12-17 as df8c9a7): `eileen-dbus-linux`'s
  `Request::call` subscribes, sends a portal call and reads its reply within what is left of the
  caller's deadline, each call keeping its method timeout too, and the opener makes its `OpenURI`
  and `OpenFile` requests with it. A request the deadline ends is closed: at once when the portal
  has named its handle, else by a local task beside the bridge's job that waits a method timeout
  more for the reply and closes the handle it names, which dismisses a chooser the portal shows
  and keeps its choice from opening; off a bridge job, the predicted handle at once. A bridge job
  dropped once the call is sent, or in `Request::answer`'s wait, as when the bridge's thread is
  held past the margin its deadline keeps, has the request closed the same way. A late `Close`
  cannot stop an app the portal launches without a chooser, nor reach a request the portal names
  more than a method timeout after the deadline (Surprises). It advances none of BUILD.md 6.12's
  acceptance items.
- `wp10/conformance-path-probe`, #479 (feature, merged on 2026-12-17 as 2b764a1): the conformance
  suite of `PathProbe`, 22 cases from the trait's docs, its two rules of form and BUILD.md 3.4's
  deadline, on `FakePathProbe` with Windows' paths, on `LinuxPathProbe` over real files and a
  recorded `mountinfo` in `logic-linux`, and on the desktop lane's runner, where they gave the
  verdicts their tests expect in its `Linux desktop` run 50065976111, at its last head, 1b15078.
  `LinuxPathProbe::short_path`, which answered `None` for any absolute path unread, walks it first
  under `final_path`'s rules within the caller's deadline, so it refuses what the other methods
  that open a file refuse, and answers `NotFound` for a path with a missing part, as `link_names`
  does (Findings for other packages). It advances BUILD.md 6.12 acceptance 2, which stays partial
  (Acceptance records, below); #460 turns `handler`'s cases on.
- `wp10/apps-name-clean`, #482 (fix, merged on 2026-12-17 as 4b9bd61): the index's app names,
  which reached the trait's `AppEntry` as a desktop entry wrote them, are cleaned by
  `eileen-apps-linux`'s `app_name` rule: whitespace and the braille blank one space between words,
  no control character (Cc), no format character (Cf, Unicode 16.0's 170, the bidirectional
  controls among them) or other default ignorable one (the Hangul fillers among them), but a zero
  width joiner or non-joiner where Unicode gives it a job (either after a virama, the non-joiner
  between letters of a script whose letters join, the joiner in an emoji sequence, as RFC 5892 and
  UAX #29 have them) and one variation selector after a character outside ASCII, and at most 256
  characters, the most a Windows package's display name holds, cut at a character with no joiner
  or space left at the end. The cleaner resolves the `Name`'s escapes as it reads
  (`eileen-dbus-linux`'s new `keyfile::unescaped`) and stops once the name is full. An entry whose
  `Name` nothing is left of is no application entry, so it does not decide its desktop file ID.
  The `desktop_entry` fuzz target checks that a listed app's name is its `Name` cleaned and is
  clean, with three seeds more. It advances acceptance 4 by those invariants and closes no item.
- `wp10/ipc-linux-fuzz`, #486 (feature, merged on 2026-12-17 as d036dad), for #463's caller
  checks: the fuzz targets `linux_proc_stat` and `linux_sock_diag` of their two parsers of
  untrusted input, through a hidden `fuzz_entry` module of `eileen-supervisor` built on Linux only
  (D86 gives WP10 the Linux `ipc` forms; WP0's crate gains that module, its line in `lib.rs`, a
  `tests/it` binary that replays the corpora, and `pub(crate)` on the Linux `ipc` module, the only
  change to `ipc.rs`). `linux_proc_stat`: what a line gives depends only on what follows its last
  `)`, and no name changes the session or start the rest gives. `linux_sock_diag`: the ends asked
  change only whether a socket is named, one socket answers one pair of ends, a named socket's
  ends, user and inode are in the answer, messages for another request change nothing, and no
  message is read in part. Property tests hold both parsers to the same invariants, and five tests
  run them over a parser broken on purpose, one way each, and see them fail. Seeds: this machine's
  `/proc` lines (WSL2's `init(Ubuntu-24.` and `Relay(2426)` names hold parentheses, and a process
  named itself `x) S 1 2 3 4 (y`) and five kernel answers a test captures with `EILEEN_SV_SEEDS`;
  tests also run every process's `stat` and the kernel's live answers through the entries.
  BUILD.md section 4.7's table lists both since #205, the amendment of 4.7. Advances
  acceptance 4 (Acceptance records).
- `wp10/conformance-recent-thumbnail`, #487 (feature, merged on 2026-12-17 as 8be9778): the
  `RecentSources` suite's `thumbnail` cases, six in place of one: the edge bounds the longer side,
  at each edge from a pixel to past the shell's own thumbnail, and an edge of 0 holds no pixel;
  the shell's shape is kept to the pixel; a file the shell keeps no thumbnail of has none; an item
  that names no file, a path where none ever was or a file deleted since `recent` listed it whose
  thumbnail the cache still keeps, has none or `NotFound`; and section 3.4's deadline, answered
  within and held past. CI's stage writes each thumbnail a case asks for into its scratch cache as
  GNOME's thumbnail factory saves one, and `LinuxRecent` keeps every case there but the held one,
  which no stage can run yet (CS13); the desktop lane runs no program that writes the cache, so
  its cases that need a thumbnail are unchecked there. It finds no WP10 bug, records CS13 and
  CS14, and advances BUILD.md 6.12 acceptance 2, which stays partial (Acceptance records, below).
- `wp10/bounded-one-read`, #485 (refactor, merged on 2026-12-17 as bd5eed6): `OneRead`, which runs
  reads of one kind one at a time so that a hung read keeps one thread however many calls come,
  moves from `eileen-shell-linux` into `eileen-dbus-linux`'s `bounded` beside `within`, with its
  tests, and a clone shares its one read; `LinuxMachineProbe`'s facts, power reads and the
  watches' first display counts use the shared one. `LinuxRecent`'s list read, its watch's start
  and its thumbnail lookups each run through one of their own, which its clones share: while a
  read that a hung mount holds runs, each later call of its kind answers `DeadlineExceeded` at its
  bound and starts none, and the first call after the read returns is served. Advances no
  acceptance item.
- `wp10/machine-saver-facts`, #491 (fix, merged on 2026-12-17 as c1a0c8d): `LinuxMachineProbe`'s
  `facts` and `load`, given a bridge, take battery saver (`MachineFacts::power.battery_saver`, and
  `load`'s `PowerState`) from the profiles daemon that runs, a program's hold on `power-saver`
  included, as `watch` reports it: `LinuxPower::running_saver` asks at the unique name that owns
  the daemon's name, so the bus starts none and a daemon the user stopped stays stopped, within
  half the call's deadline, before the files, which get the rest. With no bridge, no system bus or
  no daemon running the files answer as before; a daemon that runs and gives no answer leaves it
  to the files, with a `degraded` entry in the facts. The `MachineProbe` suite gains the case that
  asks the facts and the load to show a battery saver change `watch` reported, made by the user
  and then by the OS, which the fixture machine's stage now makes as a program's hold that no file
  shows. It advances acceptance 2, which stays partial (Acceptance records, below).
- `wp10/path-probe-thread-cap`, #494 (fix, merged on 2026-12-17 as aa91a02): `LinuxPathProbe` caps
  the threads hung walks keep. Each call that reads the disk takes one of eight places for its
  walk's thread, from the thread's start to its end, and a call that finds none free answers
  `DeadlineExceeded` at its deadline, with no thread started. Each read that reaches a mount's
  file system (a lookup in a folder, a link's target, a file's link count, a desktop entry's text)
  runs in its turn on that mount, and once the read in flight there outlives its own call's
  deadline, a read on the mount answers `DeadlineExceeded` at once until it returns: a hung NFS or
  FUSE mount keeps one thread, and the paths on other mounts keep the other places. A walk past
  its deadline reads nothing more, and a read waiting on a mount answers once the read in flight
  there outlives its deadline. A lookup counts against the mount of its folder, so the walk
  refuses a component the mount table lists as an `autofs` mount point before it opens it, mounted
  over or not: crossing into one can wait for a mount another process started, which would hold
  `/` and stall every walk. The probe is asked for many paths at once, so it takes this over
  `eileen-dbus-linux`'s `bounded::OneRead` (the machine probe's, moved there by
  `wp10/bounded-one-read`) and its one read at a time, where one hung walk would stall every path;
  it replaces `bounded::within`, a thread per call. It advances no acceptance item.
- `wp10/conformance-shell-tray-autostart`, #490 (feature, merged on 2026-12-17 as d7ba736): the
  `ShellHost` suite's ten cases of `set_tray`, `register_hotkey`, `watch_input` and
  `set_run_at_sign_in`, 16 cases in all: on `FakeShellHost`; on `LinuxShell` over the private
  bus's `GlobalShortcuts` portal fake, which grants every request, and tray watcher fake, with an
  autostart folder of the stage's own; and in the desktop lane's session, on its real autostart
  folder, which the stage puts back as it found it. In `logic-linux` `LinuxShell` keeps 14 and
  leaves 2 unchecked, a chord another app owns (CS16) and physical activity, which it has no
  source of; each of the eight new cases it keeps reported `Broken` with `LinuxShell` broken in
  place for it, among them a hotkey's press reaching the input watch's sink, which `watch_input`'s
  "nothing else" forbids. It finds no WP10 bug; CS15 and CS16 are what `FakeShellHost` and the
  trait's docs lack. It advances BUILD.md 6.12 acceptance 2, which stays partial (Acceptance
  records, below).
- `wp10/open-check-cap`, #499 (fix, merged on 2026-12-17 as 973a0b2): the opener's checks of paths
  and files hold at most four threads at once, for an `Opener` and its clones and for every opener
  `LinuxApps` makes, one per `open_path` call, which all take the adapter's one set of places. A
  check that a hung mount holds keeps its place until it returns, so a call that finds all four
  held waits for one within its bound and past it answers `OpenError::DeadlineExceeded` naming the
  file check (`DeadlineExceeded` through the trait, as BUILD.md 3.4 has an abandoned file read
  answer, where a check past its bound answered `Io` "timed out" before) without starting a
  thread; the first call after a hung check returns is served. The cap is a tokio semaphore,
  awaited inside the bridge's job, whose permits go with the checks to their named threads:
  `bounded::OneRead` blocks its caller's thread while it waits, which on the bridge stalls every
  call, and a pool `LinuxApps` owned would be a runtime whose drop waits for a hung check, and one
  more blocking-pool spawn for #84's follow-up to settle. It advances none of BUILD.md 6.12's
  acceptance items.
- `wp10/record-wave-7`, #505 (docs, merged on 2026-12-17 as 6abe75b): this file and LINUX.md
  brought up to date with `main` at 973a0b2, after WP10's merges of 2026-12-13 and 2026-12-17:
  each merged pull request's line with its merge date and squash, what `main` gained from
  2026-12-13 to 2026-12-17 recorded as other packages' work, the open pull requests as GitHub
  lists them that day, the plans, BUILD.md section 6.12's acceptance records and the day's
  measurements; and in LINUX.md one status line for L1's day, section 5's pipes and caller
  checks, section 6's fuzz targets and the Deadlines paragraph's users of `OneRead`.
- `wp10/path-probe-handler`, #460 (feature, merged on 2026-12-17 as 55ed3fa):
  `LinuxPathProbe::handler` answers what the desktop opens a file of an extension with, the
  default application's `Exec` program and `Exec` line as stored: the extension's MIME type from
  shared-mime-info's `globs2`, `aliases` and `subclasses`, the type's default from the
  `mimeapps.list` files in the specification's order with GLib's `defaults.list` and
  `mimeinfo.cache`, and `Refused` wherever GLib and the specifications read the answer
  otherwise (LINUX.md section 5); every file is walked under `final_path`'s rules and read as a
  desktop entry is, within the caller's deadline, on one of the probe's eight places, each read
  in its turn on its mount (#494). The desktop entry parser gains a mode for
  MIME-type keys. The four cases of #479's `PathProbe` suite that reach `handler` are kept on
  CI's stage, over XDG folders of the stage's own in which it registers a file type, its
  `mimeinfo.cache` line among them, and expected kept on the desktop lane's, whose stage puts
  such folders before the session's. It advances BUILD.md 6.12 acceptance 3 (slice S1's Claude
  job may open a file with `apps_open_path`, whose `runs_code` rests on the handler, and on
  Linux every extension's was `Unavailable`:
  `eileen-shell-linux::it::handlers::a_types_default_comes_from_the_mimeapps_lists_in_the_specifications_order`
  and the nine other `it::handlers` tests, over fixture XDG folders, and the `paths::mime`,
  `paths::handler` and `paths::entry` unit and property tests) and acceptance 2 (those four
  cases, `eileen-shell-linux::it::conformance::paths::linux::handler_names_the_program_registered_for_an_extension`
  among them), and keeps acceptance 4's `desktop_entry` replay passing over the parser with its
  new mode (`eileen-apps-linux::it::fuzz_corpus::desktop_entry_corpus_replays`); it closes none.
- `wp10/steady-timing-tests`, #508 (fix, merged on 2026-12-18 as 37c1f94): two tests that failed
  once each on a loaded machine in the gates of 2026-12-17 no longer depend on when a thread runs
  or how fast the bus reads.
  `paths::walks`'s `a_read_waiting_on_a_mount_answers_once_the_read_in_flight_outlives_its_deadline`
  records the read in flight by hand, as `Walking::on` records it, 250 ms ahead, where a held call
  of 20 ms answered `Ok` once its thread ran only after the read was let go, could hang had its
  read started past those 20 ms, and raced the walk's thread to the mount's release; it now checks
  too that the waiter answers no sooner than that deadline. `it::bridge`'s
  `a_job_cut_off_in_the_middle_of_a_send_leaves_the_kept_bus_whole` stops the private bus's daemon
  (SIGSTOP, through rustix's `process` feature, a new Linux dev-dependency of `eileen-dbus-linux`)
  while the job's send is polled until the socket has taken part of the message, where its one
  poll could write none of the message, waiting before it wrote, or, with a daemon that read as
  fast as the kernel copied, all of it; the message is 2 MiB, about ten times a socket's default
  send buffer, and the next call writes its rest within a deadline of 20 s. Each passed 1,000 runs
  with every core of this machine busy. It advances none of BUILD.md 6.12's acceptance items.
- `wp10/largest-process-tie`, #510 (fix, merged on 2026-12-18 as f7c6d94): `LinuxSystemMemory`'s
  largest process is chosen apart from the `/proc` read, by `largest_outside` over the parsed
  statuses: the most `VmRSS` outside Eileen's tree, a status with no `VmRSS` (a kernel thread's)
  skipped, and a tie to the lower pid, as `eileen-shell-mac`'s `largest_outside` (#406) gives it,
  where `max_by_key` over the pids in ascending order gave it to the highest. Linux's answer was
  deterministic before, so no sample was wrong; the two OSes now agree. It needs no guard for a
  process that is its own parent, as the macOS scan has: `/proc` never lists pid 0, and the walk
  adds each pid to the tree once. No fixture holds a tie (`intel-hybrid-laptop.tree`'s `VmRSS` lines
  all differ), so the fixture sample and the `SystemMemory` suite's fixture stage name the same
  processes. Unit tests on plain data, named as the macOS crate's are:
  `eileen-shell-linux::pressure::tests::a_tie_goes_to_the_lower_pid_and_nothing_left_is_none`,
  `eileen_and_everything_it_started_are_left_out` (Eileen itself the biggest, a grandchild and a
  wrapped pid among them) and
  `a_status_with_no_vmrss_is_skipped`. It advances none of BUILD.md 6.12's acceptance items, and
  keeps acceptance 1's fixture sample
  (`eileen-shell-linux::it::memory::a_sample_reads_available_memory_headroom_paging_and_the_largest_other_process`)
  passing unchanged.
- `wp10/identity-suite`, #511 (feature, merged on 2026-12-18 as 96a140f): the conformance suite of
  `MachineIdentity`, the one trait Linux serves with no suite, whose Linux form is WP0's
  `FileMachineIdentity` (#73, D74): two cases from the trait's doc, every read the same id, and a
  store that cannot be read an error, never `None`, which would change the machine hash silently.
  `FakeMachineIdentity` keeps the first and leaves the second unchecked, since it has no error to
  answer (CS17); `FileMachineIdentity`, over machine-id files under a root of each test's own, keeps
  both, a folder at `etc/machine-id` failing the read with `IsADirectory`, root's too, and two Linux
  properties of it that are no rules of the trait are checked beside them: an id comes back in
  `normalise_os_id`'s form, and no usable id (`uninitialized`, empty, all zeros, both files missing)
  answers `Ok(None)`. A live test reads this machine's id, normalised and the same on a second read,
  never showing it, and passes where neither file exists; another builds `FileMachineIdentity`,
  `LinuxSystemMemory` and `LinuxMachineProbe` each into an `Arc<dyn Trait>`, as `eileen-shell-mac`'s
  `each_serves_its_trait` does. It finds no bug, records CS17 and advances BUILD.md 6.12
  acceptance 2, which stays partial (Acceptance records, below).
- `wp10/secret-store-suite`, #513 (feature, merged on 2026-12-18 as 242712c): the conformance suite
  of `SecretStore` (`tests/conformance/secret_store.rs` in `eileen-shell-linux`, on a
  `SecretStage`), ten cases from the trait's docs (a value set is got back, `set` replaces it, each
  name keeps its own, `delete` removes it, a missing name gives none and removing one is no error),
  from BUILD.md section 2.12's rule that a secret is never in a log (no span or event holds it, nor
  the store's `Debug`, nor an error it answers while its service refuses) and from section 2.1 rule
  2 (each call answers `DeadlineExceeded` by its deadline while the service hangs). On
  `FakeSecretStore`, the one stage for now, 8 are kept and the refused call (CS18) and the hung
  service are unchecked, since the fake calls no service; each case reported `Broken` on a scratch
  store that broke its rule. `LinuxSecretStore` is the draft #111's, which gains the suite's Linux
  stage (`tests/it/conformance/secret_store/linux.rs`, over its fake Secret Service) when it next
  merges `main`. `secrecy` joins the crate's dev-dependencies, for `ExposeSecret`. It advances
  BUILD.md 6.12 acceptance 2, which stays partial (Acceptance records, below), and narrows the open
  item of `SecretStore`'s suite to its Linux stage.
- `wp10/shell-physical-activity`, #514 (feature, merged on 2026-12-18 as 3476ba4):
  `LinuxShell::watch_input` sends `PhysicalActivity` from GNOME's idle monitor,
  `org.gnome.Mutter.IdleMonitor`. Each watch the shortcuts holder takes starts a follower on a
  session connection of its own that keeps one user-active watch there, sends one activity for each
  firing of it and adds the next 500 ms later (`ACTIVITY_PAUSE`), since Mutter fires a user-active
  watch at the next input event and one added at once would fire at nearly every event (Surprises).
  It follows the name's owner, so a GNOME Shell that restarts or is replaced gets a new watch at
  once; it removes its watch when the subscription drops; and where nothing owns the name, as on KDE
  Plasma or weston, the dictation key works alone and the follower logs why once. Every call is
  bounded by the connection's method timeout, and an owner that refuses a watch or does not answer
  is asked again after `ACTIVITY_PAUSE`, the wait doubling up to 4 s, with each loss of the watch
  logged once, since the core reads no activity as an idle user. The key's edges and the activity
  share the watch's channel, so the watch still ends with the holder. Mutter counts virtual devices'
  input as activity too (Findings for other packages). The `ShellHost` suite's physical activity
  case is kept on CI's stage, over a fake idle monitor on the private bus, and stays unchecked on
  the desktop lane's, which lacks the portal's `GlobalShortcuts` and whose weston serves no idle
  monitor. It advances BUILD.md 6.12 acceptance 2
  (`eileen-shell-linux::it::conformance::linux::watch_input_takes_physical_activity`, and
  `eileen-shell-linux::it::shell_activity::each_firing_sends_one_activity_and_the_next_watch_comes_a_pause_later`
  with the four other `it::shell_activity` tests and the `host::activity` unit tests); it closes
  none.
- `wp10/neutral-crate-findings`, #515 (docs, merged on 2026-12-18 as 356225a): this file's open pull
  requests as GitHub lists them on 2026-12-18, with #460, #505, #508, #510, #511, #513 and #514
  merged and #111 on zbus 6, and what a read of other packages' neutral crates on `main` at 37c1f94
  finds Linux lacks there, each with what it asks of whom: the runtime's `qualify` and `classify`
  (with #443 above), findings 21 to 27 (the brain's allowlist, the audio boost, `open.rs`'s Windows
  lists, crash capture, the desktop server's categories and chords, the machine profile's opens, the
  desktop contracts' bare element indexes),
  CS19 and CS20, and the build guard's Linux gaps under Still open; LINUX.md's `PathProbe` row
  names #460 and every method as built. It advances none of BUILD.md 6.12's acceptance items.
- `wp10/desktop-input-idle`, #524 (feature, merged on 2026-12-18 as 45d80cf): `eileen-desktop-linux`
  serves its first trait, `Input`, as `LinuxInput` on the bridge. `user_idle_ms` is one
  `GetIdletime` call to GNOME's idle monitor, the core monitor of `org.gnome.Mutter.IdleMonitor` on
  the session bus, made afresh on every call within `DEFAULT_DEADLINE`, since the trait gives it
  none, its `u64` milliseconds saturating at `u32::MAX`; where nothing owns the name, as on KDE
  Plasma, wlroots compositors and weston, it is `Unavailable` naming the monitor, which
  `eileen-desktop`'s `Show` counts as unsafe, and a monitor that refuses the caller is `Refused`,
  "not authorized". `take_foreground`, `send` and `restore` answer `Unavailable` until libei through
  the RemoteDesktop portal (L2). Mutter counts virtual devices' input as the user's, so the idle
  time is not only physical, though the trait's doc says synthetic input leaves it alone
  (`wp10/shell-physical-activity`'s point in Findings for other packages, on activity that may
  come from a virtual device). It is tested against a fake idle monitor on a private session bus
  beside a system bus of its own; the desktop lane's weston serves none. It advances BUILD.md
  6.12 acceptance 3, whose desktop pieces read the idle time (section 2.6's `Show` and lease),
  with `eileen-desktop-linux::it::input::the_idle_time_is_the_monitors` and the five other
  `it::input` tests; it closes none.
- `wp10/audio-endpoints-suite`, #527 (feature, merged on 2026-12-18 as 1b7e926): the conformance
  suite of `AudioEndpoints` (`tests/conformance/audio_endpoints.rs` in `eileen-audio-linux`, on an
  `AudioStage`), ten cases of rules that hold on every OS, from the trait's docs and those of
  `ThreadTicket`, `EndpointInfo`, `AudioFacts`, `Subscription` and `PlatformError`: a registration
  holds the calling thread, its ticket's drop reverts it, and each thread's ticket reverts that
  thread alone; opting out of ducking answers `Ok`, and opting back in `Ok` or `Unavailable`; the
  default capture endpoint of each category and the loopback have a mix format; the endpoint list's
  defaults are among its endpoints, each with a mix format; and a watch's sink hears a change, and
  is not called once its subscription drops. On `FakeAudioEndpoints`, set up with the desktop
  fixture machine's USB headset, which counts the threads registered but cannot say which, all ten
  are kept; on `LinuxAudioEndpoints` against the fake `RealtimeKit`, whose record of each thread by
  kernel id is what the stage reads, the five cases of registration and ducking are kept and the
  five endpoint cases unchecked until phase L2's audio-server client. Each case's test failed on a
  scratch change that broke its rule, in the fake or in the backend. The fake breaks no case, so no
  finding is added. `verdict.rs` gains a third copy, kept equal to `eileen-shell-linux`'s by a test,
  and the crate takes `eileen-platform`'s `fake` feature as a dev-dependency, with no change to
  `Cargo.lock`. It readies the suite for CS4's move into `eileen-platform`, and checks one of
  BUILD.md 6.12 acceptance 3's pieces, `register_audio_thread` through RealtimeKit
  (`eileen-audio-linux::it::conformance::linux::each_ticket_reverts_its_own_thread` among that
  stage's ten tests), without making the slice pass. It is not acceptance 2's, whose suites are the
  L1 D-Bus backends', and it runs against no real rtkit yet (Still open).
- `wp10/apps-launch-systemd`, #528 (feature, merged on 2026-12-18 as dd5d11e): `Apps::launch` starts
  an app whose desktop entry is not D-Bus activatable (Firefox, Chrome, VS Code and LibreOffice are
  not), which answered `Unavailable` while it waited for `eileen_supervisor::user_launch`, which
  BUILD.md section 2.1 describes in Windows terms alone and section 6.2's phase B builds only in
  that form: `LinuxApps` asks the user's systemd manager for a transient service,
  `app-<ID>@<random>.service` in `app.slice`, with `Type=exec`, `ExitType=cgroup`, `AddRef`,
  `CollectMode=inactive-or-failed` and no `Environment`, whose `ExecStart` is the entry's `Exec`
  line as `eileen-dbus-linux`'s new `keyfile::exec_args` splits it, the field codes expanded for no
  files and the program found in the session's `PATH` off the bridge's thread; it takes the job's
  `JobRemoved` only from the connection that answered the call and answers the unit's
  `ExecMainPID` (Decisions to record), an error once the job is done naming the unit's read, so a
  caller does not start the app twice. An app that runs in a terminal stays `Unavailable`, one
  whose entry file has gone since the index is `NotFound` and is not started, and the desktop
  entry gains `Icon` and `Path`. `exec_args` names the program `eileen-shell-linux`'s
  `paths::entry` names, or the launcher refuses what that refuses
  (`eileen-shell-linux::paths::entry::tests::the_launchers_exec_reader_agrees_with_the_program_read_here`),
  and the `desktop_entry` fuzz target reads the `Exec` line and the start too, with a seed of field
  codes. It advances none of BUILD.md 6.12's acceptance items directly: it serves Linux's
  `Apps::launch`, which example E2's "Open any app" (`desktop_launch_app`, W3) needs on Ubuntu
  (`eileen-apps-linux::it::launch::a_desktop_app_that_is_not_dbus_activatable_starts_through_the_user_manager`
  and the eight other `it::launch` tests, against a fake manager on the private bus, and
  `eileen-apps-linux::apps::tests::a_start_gets_only_what_the_trait_call_has_left_of_its_budget`;
  no real desktop has run it, Still open), keeps acceptance 4's `desktop_entry` replay passing over the new checks
  (`eileen-apps-linux::it::fuzz_corpus::desktop_entry_corpus_replays`), and closes the Not started
  bullet on launching apps without D-Bus activation.
- `wp10/audio-server-proposal`, #522 (docs, merged on 2026-12-18 as 15577b3): a proposed decision
  for the owner on the audio-server client the default endpoints, the endpoint list and its watch,
  `SystemVolume` and microphone use elsewhere need (Decisions to record). It weighs Eileen's own
  client of the PulseAudio protocol on tokio, the `pipewire` 0.10.1 binding and the `pulseaudio`
  0.3.2 crate (crates.io read on 2026-12-18) for what each serves, PCM included, its deadlines,
  threads and ducking, and three homes, since neither `eileen-audio-linux` nor
  `eileen-desktop-linux` may take the other, with the amendments each needs; it ends in one
  recommendation: Eileen's own client, in a new crate, `eileen-audioserver-linux`. Beside it, point
  28 of Findings for other packages (no model runtime in the speech process on Linux) and a sentence
  for #515's point 22 (`eileen-audio`'s crate doc against section 3.1); WSLg's PulseAudio 17.0
  answering the protocol's handshake, lists and subscription, measured (Measured), with
  `pipewire-pulse` to measure on 26.04; and in LINUX.md section 4 the proposal at the
  `AudioEndpoints` row and the proposed crate after the crate table. It advances BUILD.md 6.12
  acceptance 3 by turning the owner's choice of crate into a proposal the owner can answer yes or
  no, and closes none.
- `wp10/record-harness-findings`, #526 (docs, merged on 2026-12-18 as 2589818): what slice S1's
  brain answer and Claude job need on Ubuntu from other packages' harness and runtime code, read on
  `main` at 242712c, as points 29 to 33 of Findings for other packages, each with what it asks of
  whom and its desktop claims marked [inferred] (Measured, and not yet verified): the run folder
  (WP2, WP3), a worker's `PATH` and the doctor's Windows lines (WP3), the CLI locator's npm folder
  (WP3), dictation's focus checks against GNOME Shell's own prompts and `ElementInfo` (WP5, WP0),
  and what Linux can serve of `apps_office` and `apps_explorer` before #242 pins them (WP6). WP10's
  proposed run-folder decision narrows to the sockets and the token files, the sessions' folders
  staying at `<data_dir>/run` where the harness writes them, and LINUX.md section 5 follows; #445's
  entry above points to Linux's mount rules; LINUX.md section 4's `AppHost` row says
  `FileManager1` reads no selection; and LINUX.md section 11 gains a step that puts jq 1.8.2's
  release binary, checked against its published SHA256, in `~/.local/bin`, with which xtask's
  two Mesh workflow tests that need jq pass on this machine. It advances none of BUILD.md 6.12's
  acceptance items: it prepares acceptance 3, and keeps section 11's claim, every check of CI's
  `hygiene` and `logic-linux` jobs, true for acceptance 1's local lane.
- `wp10/steady-display-test`, #531 (fix, merged on 2026-12-18 as 31dca73): the display half's
  paused-time unit tests no longer depend on when a count's thread runs. Their `next` helper let the
  test's task wait once a count's answer was in its channel, but tokio's oneshot puts the answer
  there before it wakes the receiver, and in between the paused clock jumped on toward the count's
  5.5 s deadline: on CI on 2026-12-18
  `displays::tests::uevents_that_keep_coming_are_counted_settle_max_after_the_first` took its count
  at 7.488 s where 2 s was due, 23 of 2,000 stressed runs failed on this machine, and
  `a_burst_of_drm_uevents_is_one_count_once_it_is_quiet` had the same window. The helper now polls
  until the half has taken the answer, outside tokio's task budget, so the clock moves only while no
  count is under way or the one under way waits for an answer the test has yet to send. Every test
  keeps its assertions; the seven paused-time tests passed 2,000 stressed runs each, and 1,000 with
  every core of this machine busy. It advances none of BUILD.md 6.12's acceptance items.
- `wp10/apps-suite-unit-stage`, #536 (feature, merged after #531): the `Apps` conformance suite's
  four cases that start an app run on `LinuxApps`' second launch route too. The Linux stage
  installs, on that route, apps whose entries are not D-Bus activatable, each `Exec` line running
  one launcher in a `PATH` folder of the stage's own with the app's ID, and #528's fake systemd
  user manager, moved to `it::launch::fake` for the launch tests and the stage alike, starts them
  as transient units. The stage counts as a start of an app each unit whose `ExecStart` runs that
  command, and uninstalls an app by removing its entry and leaving the launcher, as uninstalling a
  Flatpak app leaves `flatpak`. The uninstalled app's launch is kept, `NotFound` with no unit
  started; the launch case is unchecked at the pid, since the fake runs no program and chooses the
  main process it answers, so a match would check the fake's own number; the `main_window` case is
  unchecked at its call until L2, after a launch that starts the unit; and a file opened with an
  app was unchecked at what the app received, as the fake runs no program to take it, until
  `wp10/open-with-systemd` (below) gave the route files and the stage read them in the unit's
  command. Each test failed on a scratch change that broke its case: the unit's command without
  the app's arguments, a `done` start job taken as failed, the entry file's check or the adapter's
  look for an app gone dropped, a unit started before the `NotFound`, and the stage's `NO_PROGRAM`
  answer, which `wp10/open-with-systemd` replaced, dropped. The route
  breaks no rule, so no finding is added. It advances BUILD.md 6.12 acceptance 2 for `Apps`, whose
  suite now runs on both ways `launch` starts an app against fake services in CI
  (`eileen-apps-linux::it::apps::conformance::user_manager::launch_of_an_uninstalled_app_is_not_found`
  and the three other `user_manager` tests), and narrows the Still open bullet on the launch route.
- `wp10/open-with-systemd`, #538 (feature, merged after #536): `Apps::open_path` with an app that
  is not D-Bus activatable, or is packaged, which answered `Unavailable` since #47,
  starts the app through the user's systemd manager as `Apps::launch` does, the same transient
  unit and properties, with the file where the entry's one file field code stands: `%f` and `%F`
  its path, `%u` and `%U` its `file:` URI (RFC 8089, percent-encoded), between Flatpak's `@@u`
  or `@@` markers when the entry has them, as `flatpak run --file-forwarding` hands them to the
  document portal. The path passes `open_path`'s checks first, together with the start's reads, on
  one of the four check threads the opener shares, within what the call has left of its budget,
  so a refused path never reaches the manager; the open answers once the start job is `done`,
  reading no process ID. An entry with no file code starts without the file, as the
  specification passes files only through those codes (`GLib` and KIO add it as a last `%f`),
  one with two is refused, since the specification allows one, and `@@f` is no longer read as a
  marker, which Flatpak's `flatpak-run.c` does not know. The `desktop_entry` fuzz entry runs the
  start with a file beside the start with none, through a start that skips the entry file check,
  which since `wp10/apps-launch-systemd` had kept its start checks from running on any machine;
  two seeds join its corpus, one with a file code and one with Flatpak's markers and none (23
  seeds). The `Apps` suite's stage on the user manager's route (`wp10/apps-suite-unit-stage`),
  which answered `NO_PROGRAM` for what an app opened with a file received, reads it in the
  command of the unit started for the app, the path in the `file:` URI the entry's `%U` gives,
  so that case is kept there; it failed on a scratch change that started the unit without the
  file. It advances BUILD.md 6.12 acceptance 2 for `Apps` by that case
  (`eileen-apps-linux::it::apps::conformance::user_manager::open_path_with_an_app_opens_the_file_in_that_app`),
  and the others none directly: it serves Linux's `Apps::open_path` with a named app, which
  `apps_open_path` (the brain's `act` toolset, BUILD.md section 2.7) needs on Ubuntu
  (`eileen-apps-linux::it::launch::open_with::each_file_field_code_passes_the_file_as_its_path_or_its_uri`
  and the six other `it::launch::open_with` tests, against the fake manager, and
  `eileen-apps-linux::apps::tests::opening_with_an_exec_app_checks_in_the_shared_places_within_what_the_call_has_left`;
  no real desktop has run it, Still open), keeps acceptance 4's `desktop_entry` replay passing
  over the new checks (`eileen-apps-linux::it::fuzz_corpus::desktop_entry_corpus_replays`), and
  narrows the Still open bullet on launching such apps.
- `wp10/record-waves-20-21` (docs): this file and LINUX.md brought up to date with `main` at
  31dca73, after WP10's merges of 2026-12-18 to #531, and with #536 and #538, which merged after
  #531 and before this one: each merged pull request's line with its merge date and squash, #536's
  and #538's with their order alone, the open pull requests as GitHub lists them after the merges,
  #516 and #521 among them, the acceptance records' Advanced by lines and the runs that show the
  day's suites, and in LINUX.md a status line for each of L1 and L2. It advances none of BUILD.md
  6.12's acceptance items.
- `wp10/shell-linux-fixes` (fix): three small fixes in `eileen-shell-linux`. A hotkey asked while
  the desktop's dialog for a changed set waits is bound once the desktop refuses that set: the
  holder binds the whole set again, with its dialog, as it does for a call after the refusal,
  where it bound only the set the desktop had and never sent the call's shortcut; and an ask taken
  before the first bind of a session opened to bind again binds the whole set, not the set that
  session was opened with. The holder lets the sender of each `watch_input` that has ended go at
  its next ask, where only a dictation key's edge let it go, so watches that ended with no key
  pressed kept their channels for the holder's life. And `LinuxPathProbe` refuses a GlusterFS or
  davfs2 mount that root made with a source that names this machine, whose kernel types,
  `fuse.glusterfs` and plain `fuse`, kept the host check from running (Surprises, with what the
  check still cannot see); it runs for those and for any FUSE source that holds a URL, and a
  plain `fuse` source that is a path, such as `/dev/fuse`, names no host.
  Each test failed before its fix and on a scratch change that broke its part
  (`eileen-shell-linux::it::shell_shortcuts::a_call_while_a_changed_set_waits_is_bound_with_the_whole_set_once_the_desktop_refuses_it`,
  `eileen-shell-linux::host::shortcuts::tests::a_call_before_a_reopened_sessions_bind_is_bound_with_the_whole_set`,
  `eileen-shell-linux::host::shortcuts::tests::the_sender_of_a_watch_that_ended_is_let_go_at_the_next_ask`
  and
  `eileen-shell-linux::paths::mounts::tests::a_fuse_network_mount_the_system_made_is_refused_where_it_names_this_machine`);
  the holder's unit tests moved to a file of their own, `host/shortcuts/tests.rs`. It advances
  none of BUILD.md 6.12's acceptance items: the `ShellHost` and `PathProbe` suites pass as
  before (acceptance 2 checks the first), and the hotkeys that slice S1's mute needs
  (acceptance 3) bind as their docs say.
- `wp10/rtkit-fifo-revert` (fix): a ticket reverts a RealtimeKit grant made under `SCHED_FIFO`
  too. rtkit-daemon grants every request the policy it was started with, `SCHED_RR` unless it runs
  with `--scheduling-policy=FIFO`, and none of its properties reports which (Surprises), but
  `Promotion::changed` took every grant as `SCHED_RR`, so the revert of such a daemon's grant read
  the thread as made real-time since, left it `SCHED_FIFO` at 10 with no ticket, and sent only the
  read of `RTTimeUSecMax`. The promoter now reads the thread's policy right after a grant, on the
  bridge's thread as the revert's read is, and the revert compares against it, taking `SCHED_RR`
  when that read found no policy rtkit grants at that priority, and either policy at it when that
  read failed, so that no failed read leaves a grant real-time. The fake `RealtimeKit` of the
  client's tests gains a FIFO mode, in which
  `eileen-audio-linux::it::endpoints::a_ticket_reverts_a_grant_that_rtkit_made_sched_fifo` failed
  before the fix, with no `MakeThreadHighPriority` after the drop, and
  `eileen-audio-linux::rtkit::tests::a_revert_leaves_only_a_thread_that_runs_otherwise_than_its_promotion_left_it`
  checks the comparison; the `AudioEndpoints` suite keeps passing on both stages. It advances no
  acceptance item: it corrects the registration that slice S1's audio threads (acceptance 3) will
  rely on.
- `wp10/apps-entry-fixes` (fix): the app index reads a desktop entry's `Hidden`, `NoDisplay`,
  `Terminal` and `DBusActivatable` as GLib reads a boolean, `true` or `1` with any ASCII blanks
  after it (Surprises), where it took only `true`: it listed the `NoDisplay=1` and `Hidden=1`
  entries GNOME's menu leaves out, and started a `Terminal=1` app with no terminal.
  `eileen-dbus-linux`'s `keyfile` gains `boolean`, which `eileen-shell-linux`'s reader of a default
  application (`paths::entry`), which took `1` but not the blanks after it, and the `desktop_entry`
  fuzz entry share with the index, so the two readers agree, and a property test holds it to
  GLib's own reading as `gkeyfile.c` writes it. A D-Bus-activatable app is activated at its entry
  file's own name less `.desktop`, as the specification and GLib name it, where the opener took the
  desktop file ID, which names a subfolder too; an entry that says `DBusActivatable=true` from a
  file whose name is no well-known name starts from its `Exec` line through the user's systemd
  manager, as GLib starts it from `Exec`, where it was refused as `Invalid`, and one with no `Exec`
  either is masked: not listed, since nothing starts it, and hiding the copies of its desktop file
  ID below it as GLib's does, so a system copy the user shadowed is never started, where it was
  listed and refused. `Type` is compared exactly, as GLib compares it, where a blank after
  `Application`, a no-break space too, was trimmed. `DesktopEntry`'s `dbus_activatable` becomes
  `bus_name`. The fuzz entry checks a listed app's `Terminal` and bus name and that it is
  neither `Hidden` nor `NoDisplay`, with a seed of numeric booleans (24 seeds). It advances none
  of BUILD.md 6.12's acceptance items directly: it corrects `Apps::index`, `launch` and
  `open_path` with an app, which example E2's "Open any app" needs on Ubuntu
  (`eileen-apps-linux::it::index::an_entrys_booleans_read_as_glib_reads_them`,
  `eileen-apps-linux::it::apps::an_activatable_app_in_a_subfolder_answers_at_its_files_own_name`
  and seven other new tests), and keeps acceptance 4's `desktop_entry` replay passing over the new
  checks (`eileen-apps-linux::it::fuzz_corpus::desktop_entry_corpus_replays`).
- `wp10/memory-recorded-tree` (feature): `LinuxSystemMemory` is checked against a recorded `/proc`
  tree, where before only the synthetic laptop's was. `wsl-ryzen-5600x-memory` holds this WSL2
  machine's `/proc/meminfo`, `pgmajfault` line and overcommit policy and eight processes' `Name`,
  `PPid` and `VmRSS` lines, read in one shell command on 2026-12-18, whose commands the fixtures
  README gives so that a real Ubuntu desktop is recorded the same way. The distribution runs
  without systemd, so the processes kept are WSL's own, the recording shell and one child of it;
  the shell's ancestors but init are left out, so the largest process is one of those kept. A
  sample over the tree, rooted at the shell, equals field for field the figures worked out by hand
  from the recorded text, in overcommit modes 0 and 2, and rooted at another WSL session's leader
  it leaves that session's server out. The live test now also holds the commit headroom within
  512 MB of the overcommit mode's own figure, and at least the available memory outside strict
  overcommit, and the largest process within `MemTotal`. The checks failed on scratch changes: the
  default mode's headroom read as `CommitLimit - Committed_AS` (the recorded test and the live
  headroom), `VmSize` read in place of `VmRSS` (the recorded test and the live largest process),
  and the walk of Eileen's tree stopped at its children (the session-rooted check). It advances
  BUILD.md 6.12 acceptance 1, whose recorded-fixture clause now passes
  (`eileen-shell-linux::it::memory::a_recorded_machine_samples_exactly_what_its_proc_files_say`
  and `eileen-shell-linux::it::memory::this_machine_samples_within_the_kernels_own_figures`); the
  item stays partial.
- `wp10/session-saver-hold` (feature): the desktop lane's `MachineProbe` stage switches battery
  saver as the OS does when the battery runs low, with a program's hold on `power-saver`
  through power-profiles-daemon's `HoldProfile`, which polkit allows a caller in an active
  local session as it does a profile switch, and switches it off again with `ReleaseProfile`,
  after which the daemon goes back to the profile its user chose. So #491's case that asks the
  facts and the load to show a battery saver change `watch` reported, made by the user and then
  by the OS, is kept against the session's real daemon in its `Linux desktop` run 50346480535
  at 53803e7, where it was unchecked from the OS's switch on; a stage that finds battery saver
  on expects the case unchecked from the OS's switch off, since that needs a hold on
  performance and the stage holds only `power-saver`. The stage's drop releases a hold it
  still has before it sets the profile back, the daemon ending it too once the test's
  connection closes, and unless the test panicked it checks that the daemon has the profile the
  stage found and no program's hold, so each of the stage's tests shows that it leaves the
  daemon as it found it. CI's fixture stage, which holds the saver through the fake daemon,
  fails the case when `LinuxMachineProbe` takes battery saver from the files alone (a scratch
  change to `running_saver`). It advances BUILD.md 6.12 acceptance 2 for `MachineProbe` against
  the real services
  (`eileen-shell-linux::session::linux_session::conformance::machine::the_facts_show_a_battery_saver_change_watch_reported`),
  and narrows the Still open bullet on the `SystemMemory` and `MachineProbe` suites.
- `wp10/fuzz-entry-proptests` (feature): the six fuzz entries of `eileen-shell-linux` and
  `eileen-apps-linux` run under property tests on stable, as `eileen-supervisor`'s two have since
  #486, in each crate's `it::fuzz_corpus` beside the corpus replays: two tests an entry, 256 cases
  each, one on any bytes up to 1 KiB and one on a seed of its corpus with one to eight byte flips,
  inserts or deletes (three cases in four) or a cut, capped at a seed's 4096 bytes, so that cases
  get past each format's first line, which random bytes almost never do (`TZif`'s magic, PNG's
  signature, a desktop entry's group header). No case failed, at 256 cases or at 50,000 a test on
  this machine, so no seed or fix is added. Each new test failed, as did its entry's replay, on a
  scratch break of its entry's parser, and passed once it was restored: a mount line read as if the
  separator came just after the options, a status line split at its last colon, a `TZif` header
  read by slicing, which panics on a short file, a uevent field split at its last `=`, a PNG reader
  that ends cleanly on a file without the signature, and the key file reader reading `\s` as
  `s`. A `tEXt` keyword cut to 8 bytes failed the mutated seeds and the replay and passed
  the any-bytes test, which never gets past the signature; a `TZif` reader that took offsets of up
  to a week passed all three of `linux_tzif`'s tests, at 50,000 cases too. These tests are not
  fuzzing: they are not coverage-guided and take well under a second a target, where acceptance 4
  asks for 10 minutes a target in `long.yml`, which stays missing. It advances BUILD.md 6.12
  acceptance 4, which stays partial (Acceptance records, below).
- `wp10/session-thumbnailer` (feature): the desktop lane's `RecentSources` stage asks the session's
  thumbnailer for each thumbnail its cases need, when the session bus has
  `org.freedesktop.thumbnails.Thumbnailer1` or can start it. It then reads the session's own cache
  home, writes a PNG of the size asked at the opened file's path, has the thumbnailer `Queue` its
  `normal` thumbnail, waits for `Ready` naming the file, failing the step on the thumbnailer's
  `Error`, the bus's or zbus's timeout, and removes each thumbnail file the thumbnailer wrote for it
  when it drops; the list stays the stage's own. Its four cases that need a thumbnail expect it kept
  with a thumbnailer and unchecked without one, as on the lane, which had none yet, and each says
  which on standard error (shown with `--success-output`). Its case of an item naming no file now
  finds the deleted file's thumbnail before the file goes, so it no longer passes where none was
  kept. On a private session bus with tumbler 4.18.1, all four broke, since tumbler's `Thumb::MTime`
  holds microseconds, which `LinuxRecent` refuses as `GLib` does (Surprises), and all four were kept
  with a scratch change that compared the seconds alone. It advances BUILD.md 6.12 acceptance 2
  toward `RecentSources`' real-service half, readying the stage for a thumbnailer on the lane
  (`eileen-apps-linux::session::linux_session::recent_sources::thumbnail_fits_edge_px_on_its_longer_side`
  and the three other thumbnail cases that need one), and narrows the Still open bullet on the
  `Apps` and `RecentSources` suites.
- `wp10/session-user-manager` (feature): the `Apps` suite's four cases that start an app run in
  the desktop lane against the runner's own systemd user manager
  (`eileen-apps-linux::session::linux_session::user_manager`), the `user@<uid>.service` that
  `pam_systemd` starts for the lane's login, on its own bus at `/run/user/<uid>/bus`, since the
  session's bus is `dbus-run-session`'s and has no `org.freedesktop.systemd1`. `LinuxApps` runs
  on a bridge whose session bus is that one, over entries of the stage's own that are not D-Bus
  activatable, so the manager runs each app as a process of its own: `sleep 300` for the
  launches, and for the file opened with an app `busctl`, which hands the path its `%f` gives to
  an object of the stage's own connection on that bus. A start is a unit the manager lists by the
  app's `app-<ID>@*.service` name, and the app's process is the one pid in that unit's
  `cgroup.procs` under `user@<uid>.service/app.slice`, whose `comm` is `sleep` and whose cgroup
  is that unit's: never the unit's `MainPID` or `ExecMainPID`, which `launch` answers, so the pid
  step judges the answer against the process the kernel ran. The stage stops every unit of its
  apps when it drops, a panicking test's included, waiting for each stop job, and fails the test
  when one is left running or its folder stays. Where the runner has no bus there, or no manager
  on it, every case is unchecked from its first step, as under WSL2, where the four tests pass so
  and failed on a scratch change whose expected verdicts ignored what the stage found; the pull
  request's own `Linux desktop` run measures the hosted runner, each test writing the branch it
  took and its verdict to that run's step summary (Measured, and not yet verified).
  CI's stages are unchanged. It advances BUILD.md 6.12 acceptance 2 for `Apps` by the launch
  route against a real manager where the runner has one, and narrows the Still open bullet on the
  launch route.
- `wp10/attended-desktop-checks` (docs): LINUX.md writes down the attended checks for a real
  Ubuntu 26.04 GNOME desktop, none of which a machine has run yet. Section 7 gives L0's procedure
  for the machine facts' time on real hardware: the desktop lane's timed test alone, twenty runs
  in debug and twenty in release, the first of each after a login, with the machine's versions and
  shape beside each time and its `/proc` memory files recorded with the recipe from #542; and an
  outline of what each of S1-L's five pieces waits for on Linux, the check that GNOME's microphone
  indicator goes off at mute marked inferred. Section 6 gives the attended steps of each
  `MachineProbe` and `ShellHost` case the desktop lane leaves unchecked for want of a battery, a
  display, a tray host, `GlobalShortcuts`, GNOME's idle monitor or its session manager, until
  `scenarios/linux/` has WP0 phase B's schema. Surprises gains what mpv-mpris 1.2's source says of
  a one-item playlist. It advances none of BUILD.md 6.12's acceptance items: acceptance 1's last
  part, the real-desktop cases of acceptance 2 it lists, and acceptance 3 wait for a machine to
  run them.
- `wp10/fuzz-local-10m` (docs): the first build and run of WP10's eight Linux fuzz targets,
  outside CI under WSL2 on `main` at f8499449 on 2026-12-18, run by WP10's main session from a
  script with Ayham's approval, recorded: each ran 600 s under AddressSanitizer with no crash,
  from a scratch copy of its seeds, so no corpus or regression changes (Measured, and not yet
  verified, with each target's runs, speed, coverage, corpus and memory). The Still open bullet
  on the fuzz targets now says they have never been built or run in CI, and LINUX.md section 11
  gains the fuzz step: the pinned nightly, the pinned prebuilt cargo-fuzz 0.13.2, the copied
  lock and `cargo fuzz run`, with `cargo xtask fuzz` not built yet. It advances BUILD.md 6.12
  acceptance 4 by local evidence for its three targets and the five others, which stays
  partial: a run on this machine is not the item's 10 minutes in `long.yml`.
- `wp10/thumbnail-session-fix` (fix): `LinuxRecent` accepts tumbler's six fractional digits in
  `Thumb::MTime` when they match the file's microseconds. The private bus fake's thumbnail
  scales to 96 by 54 and goes stale one microsecond later
  (`eileen-apps-linux::thumbnail::tests::tumbler_thumbnails_must_match_to_the_microsecond`).
  This advances BUILD.md 6.12 acceptance 2 for `RecentSources`. The four cases that broke in
  #549's run 50410927007 pass with a thumbnailer since #549 ran with this fix (run 51065716622).
- `wp10/ipc-runtime-dir-fallback` (fix): on Linux the `ipc` calls take `/run/user/<euid>` when
  `XDG_RUNTIME_DIR` is unset, empty or relative, where they answered `IpcError::Os` with
  `getenv`, and never a shared folder such as `/tmp`. The folder's owner and mode check is
  unchanged, and a missing runtime folder is `Os` (`open`) at `connect` as at `bind`, where it
  was `NoServer`, so `eileen-shim` warns of it rather than take it for a core not yet started
  (`eileen-supervisor::ipc::linux::tests::the_folder_falls_back_to_run_user_when_xdg_runtime_dir_is_unset_empty_or_relative`,
  `tests::ipc::linux::connect_tells_a_missing_server_from_a_busy_one`, and
  `tests::ipc::linux::bind_and_connect_find_the_folder_through_xdg_runtime_dir`, whose helpers
  name the folder and connect there without binding). A core whose folder is elsewhere, as under
  WSLg, still needs its clients handed the variable (Surprises; #512's MCP config entry). It
  advances BUILD.md 6.12 acceptance 3: an `eileen-shim` whose session lacks the variable finds
  the dispatcher's socket of a core in a logind session.
- `wp10/shell-mute-inputs` (feature): `LinuxShell::with_inputs` hands its sink `SetMute(true)`
  for each press of the mute hotkey and each choice of the tray's mute item (`MUTE_HOTKEY` 1 and
  `MUTE_ITEM` "mute", the ids `eileen-shell-win` uses), through the pure `mute_input`, and never
  an input that unmutes, approves or denies, as the owner's `WinShell::start` does for a press or
  a click nothing vouches for (#586, #590). The shortcuts holder counts a hotkey's `Activated` as
  a press when the hotkey was up or when none came for it in the last 600 ms (`PRESS_GAP`), timed
  by a clock port (`with_clock`): GNOME sends no `Deactivated` for a key let go after one of its
  chord's modifiers, which left the hotkey down and every later press of it unheard for the
  session's life. Each test failed when its part broke
  (`eileen-shell-linux::it::shell_inputs::a_mute_press_whose_release_never_came_leaves_the_next_press_muting`
  and `eileen-shell-linux::host::shortcuts::tests::a_hotkey_whose_release_never_came_is_pressed_again_once_its_signals_pause`
  on `main`'s rule;
  `eileen-shell-linux::it::shell_inputs::the_mute_hotkey_mutes_once_for_each_press_and_no_other_hotkey_asks_anything`,
  `eileen-shell-linux::it::shell_inputs::the_trays_mute_item_mutes_and_no_other_item_asks_anything`
  and the two `host::mute` tests with `mute_input` answering `ToggleMute`). The finding for the
  owner and its Still open bullet narrow to unmute, approve and deny, and CS15 notes the owner's
  constructor sink. It advances BUILD.md 6.12 acceptance 3, mute and the tray, as far as the
  shell: the shell component does not send these inputs yet, and no GNOME 50 desktop has run
  them.
- `wp10/shell-component-mute` (feature, built on `wp10/shell-mute-inputs`, above): the shell
  component for `eileen run` keeps one `LinuxShell` with `with_inputs` on its thread, now
  `eileen-shell`, registers the configured mute chord (`ShellConfig::mute_chord`, `ctrl+alt+m`
  from `HotkeysConfig`'s default) as `MUTE_HOTKEY`, shows the tray with the mute item alone
  ("Mute microphone", no check mark), and hands the core's input queue
  `Input::User(SetMute(true))` for each press and each choice. The sink on the bridge's thread
  leaves one mute pending in a channel of one, and the component's task sends it, offered again
  every 20 ms while the queue answers `Backpressure`. Without the portal's `GlobalShortcuts` the
  tray still mutes, without a watcher the hotkey does, and without a session bus the component
  stays idle. Each new test failed when its part broke
  (`eileen-shell-linux::it::shell_component::the_start_binds_the_mute_hotkey_and_each_press_mutes_once_without_a_tray`,
  `eileen-shell-linux::it::shell_component::the_start_shows_the_tray_whose_mute_item_mutes_once_without_a_portal`,
  `eileen-shell-linux::it::shell_component::a_mute_the_core_refuses_is_offered_again_until_it_is_taken`
  and `eileen-shell-linux::it::shell_component::a_mute_the_core_always_refuses_is_offered_every_20_ms_until_shutdown`,
  with the sink dropping each mute, with `SetMute(false)` or each mute sent twice, with a refused
  mute dropped or offered again with no wait, with no default chord or a check mark on the item,
  and with the tray shown only after a hotkey that bound). The finding for the owner narrows
  again, points 34 and 35 of Findings for other packages say why the shell component cannot
  follow the mute and why a Linux unmute becomes a blocker once WP2's store persists the core's
  snapshot, and LINUX.md section 7 runs the hotkey's check and the tray's with a restart between
  them. It advances BUILD.md 6.12 acceptance 3, mute and the tray, as far as `eileen run`'s
  shell component, which `eileen-cli` starts since #457; no GNOME 50 desktop has run it.
- `wp10/shell-chord-grammar` (refactor): `trigger_of_chord` reads a hotkey chord with
  `eileen_platform::chord`'s grammar (#588), as the Windows shell and the desktop server do, in
  place of a reader of its own that refused `ctrl+alt+enter`, `ctrl+,`, `cmdorctrl+m`,
  `ctrl+KeyM` and `ctrl+alt+del`, and offered `7`, `shift+a`, `f5` and chords of any length. It
  admits what the Windows shell's `hotkey::chord` admits, less its F12 rule: no chord whose key
  is a modifier, generic or sided, and none without Ctrl, Alt or Super but an F-key with Shift.
  Every key the grammar names but the modifiers has a keysym, the keypad, Num Lock, the media
  keys and the US layout's punctuation among the new ones, and a key without one stays
  `Invalid`. `register_hotkey` is unchanged and refuses such a chord before the holder hears of
  it (`eileen-shell-linux::shortcuts::trigger::tests::every_chord_the_grammar_reads_gives_a_trigger_or_a_named_refusal`,
  the table tests beside it, and
  `eileen-shell-linux::it::shell_shortcuts::a_chord_the_portal_cannot_name_is_invalid`).
  `eileen-platform`'s `chord.rs` and WP2's record still say the Linux shell has its own reader;
  the pull request suggests their change. Findings for other packages gains the chord whose
  spelling the grammar does not read back, which the property found (point 36). It advances
  BUILD.md 6.12 acceptance 3's mute piece only in reading the mute hotkey's chord, which the
  shell component registers from `ShellConfig::mute_chord`, as the settings and the desktop
  server read it: the default `ctrl+alt+m` gave the same trigger before.
- `wp10/pathprobe-suite-both-oses` (feature): the `PathProbe` suite's case of another host's
  network mount, now `a_file_on_another_hosts_network_mount_is_walked_or_refused_by_os`, checks
  the rule each stage declares (`MountRule`): walked, the file its own final path, on both Linux
  stages, and refused on the fake, which stands in for Windows, where `WinPathProbe` (#445)
  refuses every drive that is not a local volume. A Linux test shows that the case breaks a
  refusing rule on a probe that walks
  (`eileen-shell-linux::it::conformance::paths::linux::a_file_on_another_hosts_network_mount_breaks_a_rule_that_refuses_it`),
  and another that it keeps one on a probe that refuses `final_path`, `link_names` and
  `short_path` there
  (`eileen-shell-linux::it::conformance::paths::linux::a_file_on_another_hosts_network_mount_keeps_a_rule_that_refuses_it_on_a_probe_that_refuses`).
  Findings for other packages gains CS21 (another host's network storage) and CS22 (the error
  `link_names` and `short_path` give for a missing part, which the missing-file case still asks
  as `NotFound`) for WP2, and point 37 for the owner, on wording WP2's proposed local-volume
  amendment of section 2.12 for Linux too; the #445 entries say it merged, and the list of
  `place.rs`'s Windows grammar gains `joined`, `git_dir_above`, `root_len` and `is_git_dir`.
  LINUX.md section 5 gains each `PathProbe` method's answer on Windows and on Linux, and how
  Windows' local-volume rule maps to Linux's mounts, with the cifs `multiuser` caveat. It
  advances BUILD.md 6.12 acceptance 2 for `PathProbe` only so far as the suite's mount case now
  holds for either OS's rule; no Linux verdict changes, and it closes no Still open bullet.
- `wp10/measure-cli-mcp-session` (docs): the claude CLI 2.1.353, measured on this WSL2 machine
  on 2026-12-20 with a stand-in `/bin/sh` server and no sign-in, network or model call, starts
  each stdio MCP server as its own child in its process group and session, with a subset of a
  brain's flags and of a worker's under three environments, so a shim it starts is in its
  session's job (Measured, and not yet verified). It passes its servers the environment it has:
  a worker's shim gets `XDG_RUNTIME_DIR` and needs no fallback to find the core's folder, and a
  brain's under #512's list gets none (point 21). LINUX.md section 5's `Jobs` bullet gives the
  result in place of its [inferred] sentence, point 31 says that an L2 run on this machine
  first needs a native install, and acceptance 3's record gains the measurement. It advances
  BUILD.md 6.12 acceptance 3 by evidence that the dispatcher can admit a Linux session's shim;
  the hooks' connections, Ubuntu 26.04, the full argv and `eileen-shim` itself are not
  measured.
- `wp10/record-linux-ahead` (docs): this file and LINUX.md brought up to date with the owner's
  merges of 2026-12-20, through #183 (9c12b35). This file gains what each of them changes for
  Linux ("What `main` gained from 2026-12-18 to 2026-12-20", below) and a dated snapshot of
  Linux against Windows after WP10's six lines above (#624, #625, #629, #623, #626 and #622):
  34 of the 67 counted trait methods answer on Linux against Windows' 7, with the counting rule
  and the rows where each OS leads, the tray's and the mute hotkey's mute and the chord grammar
  no longer among Windows' leads. Point 28 of Findings for other packages narrows to real
  recognition and Kokoro's voice, since the speech process runs on #603's stand-in on Linux as
  on Windows, and point 31, where #622 recorded that this machine has no `claude` Eileen can
  use, adds that it has no `~/.local/bin/claude` either. The time zone lines say #584 settled
  the reader's signature in Linux's shape, with a `ZoneOffsets` of the same shape in each
  crate, the dispatcher line says what #624's runtime folder fallback and #622's measurement
  change for a shim and that the fallback does not cover WSLg, and Decisions to record takes
  D98. LINUX.md's section 7 says the first live run's speech needs no models on Linux, and
  gains a status line of 2026-12-20 and an L3 rule: an upgrade restarts a running core, or
  tells the user to. Section 5's server check names `ServerFacts`. It advances none of BUILD.md
  6.12's acceptance items; acceptance 3's record gains the speech pieces now on `main` and
  tested in `logic-linux`.
- `wp10/fix-loaded-runner-flakes` (fix): two Linux tests that timed out on loaded runners keep
  their checks with room to spare (Surprises). The hung-daemon tests of `MachineProbe` give each
  call 3 s, so the daemon still waits out its half and the files get 1.5 s, where 1 s left them
  500 ms; the recent files' overflow test floods the inotify queue by opening its two files for
  writing in turn and closing them, which queues the same `IN_CLOSE_WRITE` events as `fs::write`
  did without a truncation to write back, in 0.08 s here where it took 1.35 s. Each still fails
  when its behaviour breaks
  (`eileen-shell-linux::it::machine_probe::a_profiles_daemon_that_does_not_answer_leaves_battery_saver_to_the_files`
  and `eileen-shell-linux::it::machine_probe::a_system_bus_that_hangs_leaves_battery_saver_to_the_files`
  with the daemon given the whole deadline;
  `eileen-apps-linux::it::recent_watch::an_overflowed_queue_reads_the_list_again` without the
  watch's overflow branch). It advances BUILD.md 6.12 acceptance 1, the pull request lane's
  Linux checks passing, and keeps the desktop lane's nights from failing on a test the lane's
  load slowed.
- `wp10/session-runtime-dir-fallback` (feature): the desktop lane checks #624's fallback in a
  real logind session, whose `/run/user/<uid>` no earlier test bound in. Two `linux_session`
  tests run their binary again through `eileen-supervisor`'s `spawn`, as a server and as clients
  from an empty environment: a client with no `XDG_RUNTIME_DIR` reaches a server in
  `/run/user/<euid>`
  (`eileen-shell-linux::session::linux_session::runtime_dir::a_client_without_xdg_runtime_dir_reaches_a_server_in_run_user`),
  and gets `NoServer` from a server in the lane's own runtime folder, the shape of a core under
  WSLg, until it is given the variable
  (`eileen-shell-linux::session::linux_session::runtime_dir::a_client_without_the_variable_misses_a_server_in_another_runtime_folder`).
  Each failed when its part of the fallback broke, run on this machine in a user namespace with a
  `/run/user/0` of its own, since this WSL has no `/run/user/1000`; here they skip, saying why.
  In a logind session (`XDG_SESSION_ID` set) a missing `/run/user/<euid>` fails them, and in the
  lane (`EILEEN_SESSION_STEP` set) so does a runtime folder that is not elsewhere. A guard
  removes the sockets, their locks and any `eileen` folder the test made. `eileen-supervisor`
  joins the crate's Linux dev-dependencies, beyond its BUILD.md 3.1 row, as `eileen-stub-harness`
  takes crates beyond its own. It advances BUILD.md 6.12 acceptance 3 by evidence for #624.
- `wp10/autostart-run-args` (fix): the XDG autostart entry starts `eileen run`, where it ran
  Eileen's executable bare, a usage error that exited at every sign-in, since `eileen-cli`'s
  subcommand is required. `LinuxShellSettings::arguments` carries the entry's arguments,
  `SIGN_IN_ARGUMENTS` (`run`) for Eileen's own executable, each quoted on its own by the
  Desktop Entry rules (`Exec="/usr/bin/eileen" "run"`). An argument with `%`, a backslash or
  a control character is refused, as such a program path already was, and so is one starting
  with `~`, which systemd's autostart generator expands to the home folder, and a program path
  or argument with `$` or `` ` ``, to which the generator's unit adds a backslash it keeps
  (`eileen-shell-linux::autostart::tests::the_entry_starts_eileen_run`,
  `eileen-shell-linux::it::autostart::the_program_and_its_arguments_are_quoted_by_the_desktop_entry_rules`,
  `eileen-shell-linux::it::autostart::programs_arguments_and_ids_autostart_cannot_carry_are_refused`).
  The `ShellHost` suite's sign-in case checks the `Exec` line's arguments on the private bus's
  stage and in the desktop lane's session. Findings for other packages gains what command line
  the sign-in entry runs on each OS (point 38). It advances BUILD.md 6.12 acceptance 2 for
  `ShellHost`'s sign-in entry, and section 1's first E1 row on Linux, Eileen starting from the
  sign-in entry, as far as the entry: nothing writes it yet, since no composition root gives
  `LinuxShell` an autostart folder and `eileen setup` is not built.
- `wp10/shell-follows-mute` (feature, built on `wp10/shell-component-mute`, above):
  `ShellConfig::follow_hud`, `false` by default, has the shell component claim `Hud` beside
  `Notify` and show each snapshot's mute on the tray: `MicState::Muted` draws the muted icon with
  the tooltip "Microphone off" and the mute item alone, any other state the microphone on, as at
  start, and every other field is dropped. The task keeps the latest mute in a watch channel and
  hands the thread a job only when it changed, so a new `Hearing` level draws nothing and takes
  no toast's room; the thread reads the mute at start and before each job and calls `set_tray`
  within the config's deadline, so a first snapshot that is already muted shows from the tray's
  first draw, and of the changes that come while a toast holds the thread only the latest is
  drawn. Each new test failed when its part broke
  (`eileen-shell-linux::it::shell_component::the_tray_shows_each_snapshots_mute_and_a_new_level_draws_nothing`
  with the task handing the thread no job,
  `eileen-shell-linux::it::shell_component::a_first_snapshot_that_is_muted_shows_the_tray_muted_from_the_start`
  with the start drawing the microphone on whatever the snapshot said,
  `eileen-shell-linux::it::shell_component::a_held_thread_shows_only_the_latest_mute_and_unchanged_snapshots_cost_no_toast`
  with every snapshot handed over as a job and with each change drawn in turn,
  `eileen-shell-linux::it::shell_component::by_default_the_component_claims_toasts_alone` with
  `follow_hud` on by default or `Hud` claimed without it, and
  `eileen-shell-linux::component::tests::a_snapshot_reaches_the_tray_only_with_follow_hud_and_otherwise_fails_a_soft_assertion`
  with a snapshot taken without `follow_hud`). Point 34 of Findings for other
  packages narrows to the general route beside a HUD, and point 39 asks WP1 where a reply's
  screen part goes with no HUD and WP2 to read `--no-hud`. It advances BUILD.md 6.12
  acceptance 3, mute and the tray: once a root sets `follow_hud`, as #457 does, the tray shows the
  core's mute, and a first snapshot that is already muted from the tray's first draw, which a
  core gives only once WP2's store resumes `CoreSnapshotV1::muted` (#634 refuses `--muted`
  until then). No GNOME 50 desktop has run it.
- `wp10/shell-linux-platform` (feature): `eileen-shell-linux`'s `LinuxPlatform`, what Linux's
  composition root takes from the crate on the process's one D-Bus bridge. `start(data_dir)`
  starts the bridge (`Bridge::start`) and reads under `/` with the session's XDG folders;
  `on_bridge` takes a bridge, a root, the folders and the data folder. `shell_config()` is
  `ShellConfig::default()` with the platform's bridge, so the shell component starts none of its
  own, and with `follow_hud` off, as by default, for the root to set (`wp10/shell-follows-mute`,
  above); `machine_probe()` and `path_probe()` answer one `LinuxMachineProbe`, on the bridge, and
  one `LinuxPathProbe`, with the folders, as the `Arc<dyn ..>` the runtime takes, the same one
  at each call so each probe's bound on its held threads holds for the process; and
  `system_memory()` opens a `LinuxSystemMemory` under the root for each caller, since each
  sample moves its paging counter. The crate re-exports `Bridge`, so `eileen-cli`, which may
  take no other `-linux` crate, can name it. Each new test failed when its part broke
  (`eileen-shell-linux::kit::tests::the_root_pieces_share_one_bridge`,
  `eileen-shell-linux::kit::tests::the_shell_config_carries_the_platform_bridge_and_the_defaults`,
  `eileen-shell-linux::kit::tests::start_reads_this_machine_and_this_session_on_one_bridge`,
  `eileen-shell-linux::kit::tests::the_path_probe_finds_handlers_under_the_platform_folders`,
  `eileen-shell-linux::kit::tests::a_memory_reading_reads_under_the_platform_root` and
  `eileen-shell-linux::kit::tests::the_probes_are_made_once_and_each_memory_reading_anew`, with
  the machine probe on a bridge of its own or with none, the shell config on a bridge of its
  own, with none or following the HUD, the path probe without the folders, the memory read from
  the real `/proc`, a probe made at each call or one memory reading shared, and `start` under
  another root). It advances BUILD.md 6.12 acceptance 3 as far as the root's Linux arm: since #457
  that arm calls `shell_config()` for the shell and `path_probe()` for the loopback endpoint and
  dispatcher that #641 composes, and the machine probe and the memory reading wait for
  `wp2/s1-live`'s memory sampler and machine profile, which `main` does not compose yet.
- `wp10/device-rule-linux` (docs): a proposed record for the owner, "The device rule on Linux:
  what may unmute, approve and deny" (Decisions to record), the rule point 35 of Findings for
  other packages (#629) names a blocker for Linux once WP2's store persists the core's snapshot.
  It says what can make each Linux input (the
  `GlobalShortcuts` portal's `Activated`, the tray's dbusmenu `Event`, a later Linux HUD's
  `wl_pointer` click): the user's devices, libei through the `RemoteDesktop` portal with and
  without its restore token, uinput, Xwayland's XTest and any program on the session bus, each
  beside Windows' checks (#586, #590, #591, #587). It weighs three options, each with what it
  means on Ubuntu 24.04, where no `GlobalShortcuts` backend runs, and recommends one: the
  portal's press of the mute hotkey unmutes, approve and deny stay voice-only, the tray stays
  mute-only, and a Linux HUD sends `physical: false`. It reads mutter 50.7's
  `src/core/keybindings.c`, xdg-desktop-portal-gnome 50.0's `src/globalshortcuts.c` and
  xdg-desktop-portal 1.21.2's `src/remote-desktop.c` (2026-12-21). Points 20 and 35 and the
  device-rule finding for the owner point to it, as do LINUX.md sections 3 and 7. It builds nothing, and
  advances BUILD.md 6.12 acceptance 3, mute and the tray, only to a question the owner can answer
  yes or no: unmute on Linux waits for the answer.
- `wp10/fix-shell-activity-barrier` (fix): four checks of `shell_activity` that fired an idle
  watch and pressed the dictation key at once take the firing's `PhysicalActivity` first, and the
  key's next edge, with no activity before it, shows that the firing sent one (Surprises). The
  key's edge had reached the sink first in push run 50694903805 on `main`, failing `logic-linux`.
  With the follower made to wait 50 ms before it sends the activity, the old checks failed as
  that run did
  (`eileen-shell-linux::it::shell_activity::a_restarted_idle_monitor_gets_a_new_watch` and two
  more) and the new ones pass; with a second activity sent for a firing, each new check fails.
  Test code alone. It advances BUILD.md 6.12 acceptance 1, the pull request lane's Linux checks
  passing.
- `wp10/shell-mute-through-core` (feature, built on `wp10/shell-follows-mute`, above): the mute
  hotkey and the tray's mute item tested against the real core. The integration tests run
  `eileen-runtime`'s driver around `eileen-core`'s core, with stand-in ports that panic when
  called (`tests/common/core_ports.rs`, included by `#[path]` so that other test binaries can
  share them), the shell component with `follow_hud` on the private bus, a stand-in for the audio
  component, and a component whose marks give the test a barrier on the driver's steps. A press
  of the hotkey
  (`eileen-shell-linux::it::core_mute::the_mute_hotkey_mutes_the_real_core_and_the_tray_shows_it`)
  or a choice of the tray's mute item
  (`eileen-shell-linux::it::core_mute::the_trays_mute_item_mutes_the_real_core_once`) reaches the
  core as one `SetMute(true)`; the core sends audio its earcon and `SetCapture(false)`, and the
  tray shows the muted icon and "Microphone off" from the core's own snapshot, through the
  driver's hold on snapshots; a second press or choice reaches the core and asks audio for
  nothing more. A shutdown ends the run with `Ok` and takes the shell's connection off the bus
  (`eileen-shell-linux::it::core_mute::a_shutdown_ends_the_run_and_takes_the_shells_connection_off_the_bus`).
  Each failed when its part broke: with `follow_hud` off the tray was never redrawn, with the
  shell's send of the mute dropped the core never stepped one, with a core that mutes again
  when muted audio heard a second `SetCapture(false)`, and with the shell's thread kept past
  shutdown the run ended only after the component's 2 s wait. `eileen-core` and `eileen-runtime`
  join the crate's Linux dev-dependencies, beyond its BUILD.md 3.1 row, as `eileen-supervisor`
  did in `wp10/session-runtime-dir-fallback`. It advances BUILD.md 6.12 acceptance 3, mute and
  the tray, with the real core as evidence for point 34's `follow_hud` route; `eileen run`
  shows the mute on the tray since #457 sets `follow_hud`.
- `wp10/run-hook-admission` (feature, built on `wp10/shell-mute-through-core`, above): the
  hooks' loopback endpoint of `eileen run` tested on Linux with its real caller check. The
  integration tests make `eileen-runtime`'s `Loopback` as the run's servers make it since #641
  (`OsCallers` over the run's `Jobs`, tokens from `OsRandom`, `NoProbe`), run it as a component
  under a context of the test's own, and start this test binary again through
  `eileen_supervisor::spawn`, from an empty environment, as the client that posts a worker's
  `Stop` hook. From inside its session's job the hook is acknowledged and reaches the core as one
  `Input::Hook` naming the session
  (`eileen-shell-linux::it::run_admission::a_hook_from_inside_its_sessions_job_reaches_the_core`);
  from no job
  (`eileen-shell-linux::it::run_admission::the_same_hook_from_outside_every_job_is_refused`) and
  from another session's job with this session's token
  (`eileen-shell-linux::it::run_admission::the_hook_from_another_sessions_job_with_this_sessions_token_is_refused`)
  it is refused with 403, with its head alone and whole, and nothing reaches the core. Each
  failed when its part broke: with `hook_caller` admitting any process both refusals failed, the
  head alone waiting for a body and the whole hook taken; with it admitting any process in any
  job the other session's client was taken; and with the client entered in the registry under no
  key the session's own hook was refused. The hook is a `Stop`, since a `PostToolUse` reaches no
  core. No dependency is added: `eileen-runtime` and `eileen-supervisor` joined the crate's
  Linux dev-dependencies in `wp10/shell-mute-through-core` and
  `wp10/session-runtime-dir-fallback`, and their comments name the new test. It advances BUILD.md
  6.12 acceptance 3, one Claude job: every worker hook on Linux must pass this check, and where
  the claude CLI's own hook connections come from was still to be measured, which
  `wp10/measure-cli-bash-session` (below) does (Measured, and not yet verified).
- `wp10/session-run-start-stop` (feature, built on `wp10/shell-mute-through-core`, above):
  `eileen run` started with the Linux shell and the runtime's servers, and stopped at SIGINT. A
  helper, the test binary run again through `eileen-supervisor`'s `spawn` from an environment of
  the test's own, calls `eileen_runtime::cli::run` with the Linux arm of `eileen-cli`'s wiring
  as the amendment #457 composes it at 8edb4530 (`LinuxPlatform::start` first, the servers on
  its path probe, the shell component on its bridge with `follow_hud`), the core on the stand-in
  ports of `tests/common/core_ports.rs` (`tests/common/eileen_run.rs`, which both test binaries
  include). On the private bus with a runtime folder of the test's own
  (`eileen-shell-linux::it::run_stop::eileen_run_with_the_linux_shell_stops_at_sigint_and_leaves_nothing`),
  and in the desktop lane's logind session with no `XDG_RUNTIME_DIR`, so that the sockets are in
  `/run/user/<euid>`
  (`eileen-shell-linux::session::linux_session::run::eileen_run_serves_from_run_user_with_the_linux_shell_and_stops_at_sigint`):
  the run serves both dispatcher pipes (each closes a connection that sends no hello, once the
  run listens for SIGINT), the shell's thread connects to the session bus, and at
  SIGINT the run exits 0 within the driver's 5 s for its components and the runtime's 2 s for
  its blocking tasks, plus 5 s, with both sockets and their lock files gone and its log in the
  data folder. The test sends SIGINT only once the helper's `SigCgt` holds it, since a
  SIGINT before the run listens ends the process at once: the run listened from the first poll of
  its stop, and since #679 it listens from before its wiring. Each failed when its part broke: with the shell left out of the wiring no connection of
  the helper's came on the bus, the session case too (run in a user namespace with a
  `/run/user/0` of its own, as for `wp10/session-runtime-dir-fallback`); with `ctrl_c` taking
  the signal and then pending the run did not end in 12 s; with `ctrl_c` pending without
  listening the helper never caught SIGINT; with the servers dropped unstarted their files were
  gone, and with them kept bound but never started neither pipe answered in 15 s, the start's
  one deadline. Here the session case skips, saying why, and in the
  lane (`EILEEN_SESSION_STEP`) a skip fails it. The wiring is the test's own copy, since this
  crate cannot depend on `eileen-cli`, so it can drift from #457: real-binary evidence, a
  `linux_session` test that starts `CARGO_BIN_EXE_eileen` in the same session (the lane builds
  every test target, and the profile's filter takes `linux_session::` tests in any crate), is an
  amendment of `eileen-cli`, which neither #457 nor #679 makes; `wp10/s1-conversation-session`
  (below) starts the real `eileen` from this crate. No SIGTERM case here: #679
  (`wp10/run-stops-on-sigterm`) tests SIGTERM in `eileen-cli`'s `process.rs`. It adds no
  dependency: `eileen-runtime`, `eileen-core` and `eileen-supervisor`, already Linux
  dev-dependencies, now serve these tests too, and rustix's `process` feature gives
  `kill_process` and `getppid`. The desktop lane's `pull_request` paths named only
  `crates/*-linux/tests/session/**` then, so a later change to `tests/common/eileen_run.rs` or
  `core_ports.rs` alone would not have run the session case; they name each `-linux` crate
  whole since `wp10/lane-triggers` (#780), a WP0 `.github` amendment by #83's route. It advances
  BUILD.md 6.12 acceptance 3 with the start and stop that S1-L's checks rest on.
- `wp10/machine-probe-primed` (fix): `LinuxMachineProbe::new` reads `/proc/stat`'s `cpu` line
  once, on its caller's thread, and keeps it as the load's baseline, as `MacMachineProbe::new`
  primes its ticks, so the first `load` gives the CPU's busy share since the probe was made, where
  it gave the boot's average, which the `MachineProbe` suite's interim rule for CS19 discards. The
  read is the one `load` makes, its errors named the same (`ReadError`'s `/proc/stat`); a read that
  fails primes nothing, the first share then covering the time since boot, and `new` still cannot
  fail. A call before another clock tick repeats the previous share, 0 before the first. No
  deadline changes: `/proc/stat` is a kernel file no other process serves, read on the caller's
  thread as `load` reads it, and nothing reaches the bridge. Each new or changed test failed with
  the priming removed
  (`eileen-shell-linux::it::machines::the_first_load_is_the_busy_share_since_the_probe_was_made`,
  59 where 55,
  `eileen-shell-linux::it::machines::the_load_is_the_busy_share_since_the_previous_call_with_the_power_state`
  and
  `eileen-shell-linux::it::machine_probe::a_power_file_that_never_answers_holds_the_load_only_to_its_deadline`),
  and the unprimed probe's case
  (`eileen-shell-linux::it::machines::a_probe_made_without_proc_stat_gives_the_share_since_boot_first`)
  with a failed priming taking the first read as the baseline; the held-load test also failed with
  `load_within` storing its `/proc/stat` sample before the power read (19 where 25). CS19's Linux
  side is done, its ask of `MachineProbe::load`'s doc stays WP0's, and the suite keeps its interim
  rule for every stage. It advances none of BUILD.md 6.12's acceptance items directly: it fixes the
  load's first figure within L0's tests over fixture trees.
- `wp10/autostart-exec-roundtrip` (feature): a property test writes the sign-in entry for any
  program path and arguments and reads its `Exec` line back as a desktop does, with
  `eileen-dbus-linux`'s `keyfile::parse`, `unescape` and `exec_args`, the reader
  `eileen-apps-linux`'s launcher starts an app from. What the entry takes comes back as the same
  words, each in double quotes and with only the string escapes the specification defines; every
  path or argument the module's Traps name (a relative or non-UTF-8 path, `%`, a backslash, `$`,
  `` ` ``, a control character, a leading `~`) is refused, naming the program or the argument
  (`eileen-shell-linux::autostart::tests::the_exec_line_reads_back_to_its_words_and_every_trap_is_refused`).
  It fails when the quoting stops escaping `"` or stops doubling the backslash before it, or when
  `$` or a leading `~` is no longer refused. A second property reads `exec_value` back on its own,
  past the Traps, so its `$`, `` ` `` and backslash escapes and its `\n`, `\t` and `\r` string
  escapes are checked too
  (`eileen-shell-linux::autostart::tests::the_exec_value_reads_back_to_its_words_past_the_traps`);
  only its `%%` rule stays with the hand-written cases, since `exec_args` refuses a `%` in
  quotes. It advances BUILD.md 6.12 acceptance 2 for
  `ShellHost`'s sign-in entry only in what CI checks: the launcher's reader agrees with the entry
  for any input the generator makes, where the tests checked a few by hand.
- `wp10/recent-xbel-fuzz` (feature): the `recent_xbel` fuzz target, WP10's ninth, over the
  reader of `recently-used.xbel`, which any app of the user's writes: `fuzz_entry::recent_xbel`
  in `eileen-apps-linux` reads the bytes whole and a byte at a time, and holds that both give the
  same answer, that there are no more items than `<bookmark` start tags, each an absolute path
  without a NUL and an app name that is not empty, within the input's bytes, and that a file that
  does not read is `Invalid` with one of the reader's fixed problems, never its text. Ten of its
  13 seeds come from `tests/fixtures/recent/` (GLib's and KIO's layouts, the odd entries split in
  two under the replay's 4096-byte cap, and the rest), and three are new: an entity XML does not
  define, a DTD whose entities are never expanded, and a second root
  (`eileen-apps-linux::it::fuzz_corpus::recent_xbel_corpus_replays`). It runs under the property
  tests the other entries have
  (`eileen-apps-linux::it::fuzz_corpus::recent_xbel_holds_for_any_bytes`,
  `eileen-apps-linux::it::fuzz_corpus::recent_xbel_holds_for_mutated_seeds`), which at 50,000
  cases found a raw NUL in an `href` reaching the path (Surprises): `local_path` refuses it now,
  as it refused an escaped one, with the input in `fuzz/regressions/recent_xbel/` and a case in
  `eileen-apps-linux::recent::uri::tests::file_uris_decode_to_local_paths`. It advances BUILD.md
  6.12 acceptance 4, which stays partial: no workflow builds or fuzzes the target;
  BUILD.md 4.7's table lists it since #205.
- `wp10/measure-cli-bash-session` (docs): the claude CLI 2.1.353, installed from npm into a scratch
  folder and run on this WSL2 machine on 2026-12-21 against a fake model endpoint on loopback, with
  no sign-in or network, starts each Bash command's shell as its own child in a session and process
  group of its own, with a worker's `argv` (less `--effort` and `--plugin-dir`) and a subset under
  two environments, twenty-six runs. So a Linux worker's commands are outside its job: #106's kill
  of the group and a kill of the whole session each left a running command, and a background `sleep`
  a command started, running, the CLI's own exit left that `sleep` too, and a `SIGTERM` to the CLI
  ended a running command with it but not that `sleep`. The CLI sent every `http` hook of a run from
  its own process, in its session, over one connection only it held, so the hook check can admit the
  real CLI (Measured, and not yet verified). Findings for other packages gains point 44 for WP3 and
  the owner; the cgroup scope's Planned and Still open entries say a routine cancel needs it; point
  31 gains the npm package's layout on Linux; and LINUX.md section 5 gives both results, in place of
  the hooks' [inferred] sentence. It advances BUILD.md 6.12 acceptance 3, the Claude job, by
  evidence that the hooks' caller check holds on Linux and that a cancel does not reach the job's
  commands until the cgroup scope.
- `wp10/propose-unix-classifier` (docs): a proposed record for the owner and WP2, "The runtime's
  path classes on Linux: the classifier and placement in Unix form" (Decisions to record), on
  what stops S1's Claude job on Linux beside the probe: `eileen-runtime`'s placement and
  classifier read Windows' grammar alone (`place.rs`'s `qualify` and allow-list, `paths.rs`'s
  `Parsed` and `Root`), and `eileen-cli` upper-cases the session's environment, so every Linux
  path is `Unknown` and a worker's `Write` is refused. It weighs options with their costs, each
  claim with its file and line on `main` at 9e3775a9, and recommends one for each of eight
  choices: #516's `PathForm` carried to the class with a `Root::Unix`; exact case in the strict
  match and today's folded key for tier 3; the environment's case kept; `/dev`, `/sys` and `/proc`
  but a process's folder refused, a process's folder `Credential` by a fixed rule, and no lossy
  scope entries; the job's folders registered as final paths, with point 10's rule apart; a list
  of data folders for #649's folder, the runtime folder and the machine root; #648's run-wide
  lists in a Unix layout in `wide.rs`, where check 14 lets them name the credential files, after
  nono's Linux groups; and the order of WP2's three pieces and of WP10's tests in the
  `PathProbe` suite and the desktop lane. Still open's `PathProbe` point, acceptance 3's Missing
  and LINUX.md section 7 point to it. It builds nothing, and advances BUILD.md 6.12 acceptance 3,
  one Claude job, only to questions the owner and WP2 can answer.
- `wp10/record-owner-merges-1221` (docs): this file and LINUX.md brought up to date with the
  owner's merges of 2026-12-20 and 2026-12-21, through #671 (afa0bc2), and with the owner's later
  merges through #759 (557256c9) where they change one of its facts (#674's jobs, #691's and
  #699's origins, #701's speech process, #705's and #724's engines and devices on Windows,
  #729's `--stub-harness`, #756's zone reader on macOS). This file gains what each
  changes for Linux ("What `main` gained from 2026-12-20 to 2026-12-21", below): `eileen run`
  runs (#634), makes the hooks endpoint and the dispatcher on Linux's sockets (#641) and starts
  the harness over their registry (#657), with `NoProbe` and no run-wide lists on Linux, and
  the harness starts each session's process in the jobs it is given (#671). The earlier lists'
  probes that nothing composed and zone readers that nothing called say what changed since; the
  comparison with Windows gains three leads, the run's path probe, its run-wide lists and the
  zone reader in the run, says that neither OS's tray or hotkey is in a live run, and its Level
  paragraph no longer says `run` is not built. Still open gains the run's path probe and the
  run-wide lists on Linux, and Findings for other packages points 41 (section 2.12 still says
  Linux's checks answer `Unsupported`, with text for the owner and WP0), 42 (the run-wide lists'
  Linux layout, for WP2) and 43 (no test reaches the dispatcher through the harness, for WP3
  and WP2).
  LINUX.md section 5 says the runtime takes a probe since #641, which `eileen-cli` gives Linux
  as `NoProbe`, and plans the `Credential`, `BrowserProfile` and `Toolchain` lists by #648's
  rules: a moved folder counted in both places, `KUBECONFIG` split at `:`, the Flatpak browsers
  by app ID in place of `~/.var/app/*`, and the toolchains' package folders in place of
  `~/.cargo`, `/usr` and `/opt`. It advances none of BUILD.md 6.12's acceptance items;
  acceptance 3's record gains `eileen run`'s servers and harness, tested in `logic-linux`.
- `wp10/record-cites-w27` (docs): the cites into BUILD.md that later amendments moved by 35 to
  62 lines point at what their sentences say again, in points 29, 30 and 44 of Findings for
  other packages and in the device rule's and the path classes' proposed records, and beside
  each changed number stand its section and, in the sentences, a few of its words, so a reader
  finds the line after the next amendment moves it too. `locate_env` is cited at its own lines in
  `harness.rs`; the comparison with Windows and Still open name point 35 alone for unmute; the
  four places that spell #624's fallback say `/run/user/<euid>`, as the `ipc` module's doc does;
  and `wp10/recent-xbel-fuzz`'s line says it supersedes the owner's `wp10/fuzz-recent-xbel`,
  two of whose seeds are a follow-up for the corpus. Acceptance 3's Passes names #729's three
  `eileen-cli::it::run::e2e` tests, which hold the slice's fast path and one brain answer on
  stand-ins in `logic-linux`. It advances none of BUILD.md 6.12's acceptance items; acceptance 3's
  record gains what passes of the slice on stand-ins.
- `wp10/record-after-s1-ci` (docs): what the owner's #726 and #729 and WP13's start on macOS (#737,
  #756 and the open #733) change for Linux. LINUX.md section 7's outline of S1-L says what of the
  slice runs on Linux: #729's conversation over a recording, a capture file, scripted words and
  `eileen-stub-harness` passes in `logic-linux` (`eileen-cli::it::run::e2e`, three tests, in
  `main`'s run 50933918287 at 9fad1925), with no shell, sound devices or speech models, and no test
  of `eileen run` holds a barge-in or a Claude job on any OS. Findings for other packages gains
  points 45 (`eileen-speech setup` finds no data folder off Windows, with a fix and a unit test for
  WP4, both tried on `main` and taken out), 46 (one `TZif` parser for every Unix
  from a neutral crate, answering WP13's record, by an amendment of section 3.1), 47 (what of
  Linux's path form carries to macOS, for WP13's own form) and 48 (reading the zone again while
  Eileen runs, with Linux's signal, timedated's `Timezone` property, for the section 3.3.3 input
  every OS needs). It builds nothing and advances none of BUILD.md 6.12's acceptance items; it
  records how far acceptance 3's slice runs on Linux.
- `wp10/s1-conversation-session` (feature): slice S1's stub conversation with the real `eileen`,
  `eileen-speech` and `eileen-stub-harness`, on the inputs of the owner's #729 (`eileen-cli`'s
  `run::e2e`: a 16 kHz recording, two heard lines and
  `tests/harness-scripts/brain-two-turns.ndjson` for `claude`), from this crate's tests
  (`tests/common/conversation.rs`, which both test binaries include): in `logic-linux` with a
  runtime folder of the test's own and the private bus
  (`eileen-shell-linux::it::run_stop::e2e::eileen_with_stubs_answers_and_stops_at_sigint_leaving_no_socket_or_speech_process`),
  and in the desktop lane's logind session with the session's bus and no `XDG_RUNTIME_DIR`, so
  that the core, the speech process and the brain's stub meet in `/run/user/<euid>`, where
  `wp10/session-run-start-stop`'s `linux_session::run` serves the test's own copy of the wiring
  (`eileen-shell-linux::session::linux_session::conversation::eileen_answers_the_time_and_the_brain_in_the_session_from_run_user`).
  The programs come from the test binary's target folder, hard-linked into a folder of the
  test's own outside any `.claude` folder: put under one, the same run fails as #729's does in a
  worktree under `.claude/worktrees/`, the brain's answer "Sorry, I could not get an answer to
  that.", since #295's model probe refuses a `claude` there. Each run prints #729's four console
  lines in order, the time answered by the core and the script's first line by the brain, and at
  SIGINT exits 0 with nothing on stderr, leaving none of its pipes' sockets and lock files (the
  entries new in the runtime folder's `eileen` folder since the start that are the
  `sessions_pipe` and `speech::pipe_name` of the session its `eileen-speech` child's `--pipe`
  names, or `OWNER_PIPE`, since a run mints its session id; in the it case nothing at all), its
  `eileen-speech` child reaped (the test's process is a child subreaper, so a child the run
  left unreaped would come to it rather than to init) and the time in its capture. Both failed
  with `eileen-supervisor`'s Linux `ipc` server leaving its socket at drop, each naming the
  speech, sessions' and owner's sockets, the session case in a user namespace with a
  `/run/user/0` of its own; the it case also failed with the speech process's handle forgotten,
  which left it a zombie. #729's own test checks only the exit status and stderr at its stop,
  and the desktop lane runs only `-linux` crates and `linux_session` tests. A missing program
  fails under `CI` and in the lane and skips elsewhere; one older than the test binary is named on
  stdout and fails nothing, since in one build cargo can link the test binary after the programs,
  as it did on this machine, so a local run of this crate alone tests the programs built last. It
  adds `eileen-audio` to the crate's Linux dev-dependencies, for `WavClip`. It advances BUILD.md
  6.12 acceptance 3: the real binaries' stub conversation in a logind session over the
  `/run/user` fallback, with a clean stop. Since #457 the run has the shell on the session
  bus, which `wp10/run-shell-mutes` checks as `linux_session::run`'s `on_bus` does.
- `wp10/run-callers-table` (feature): the run's three servers on Linux, each called with its right
  token by a real process from every place a caller can stand, as MACOS.md section 6's table lists
  them. A helper, this test binary run again, makes the dispatcher's two pipes and the hooks'
  loopback endpoint from `eileen-runtime`'s public parts as `eileen run`'s servers make them (one
  `Jobs` and one `Sessions` behind all three, `OsPipe`, `OsCallers`, `NoOrigins`, `NoProbe`), keeps
  a process in `ws(1)`'s and in `ws(2)`'s job for the whole test, and starts its callers through
  `eileen_supervisor::spawn`. Each says what `ws(1)`'s shim's hello on the sessions' pipe, the
  owner's hello on the owner's pipe and `ws(1)`'s `Stop` hook were answered
  (`eileen-shell-linux::it::run_callers::each_server_takes_a_caller_by_its_place_as_linux_jobs_by_session_do`):
  in `ws(1)`'s job, as its leader, welcome, closed and 2xx; in `ws(2)`'s job with `ws(1)`'s tokens,
  and in a job with no key, closed, closed and 403; and a child of the run in no registry, a process
  started from `ws(1)`'s job through `spawn`, so in a session of its own as the claude CLI starts
  each Bash command (point 44), and one outside the run, closed, welcome and 403. The child in no
  registry and the process started through `spawn` are where Linux differs from macOS: #734 asserts
  that macOS refuses the first as unknown everywhere, as MACOS.md section 6's table has it, and the
  second is in its job there by its parents (MACOS.md section 1), which #734 does not test; Linux
  jobs by proven parents (`wp10/jobs-by-parents-proposal`) would flip both. The caller in `ws(1)`'s
  job leads its session, as the CLI does, which posts the hooks; a shim, one of the CLI's MCP
  servers, is a member of that session, which no caller here can be, since `spawn` gives each child
  a session of its own, so this table cannot tell a check of the session from one of the process or
  its group, and the supervisor's `a_grandchild_is_in_its_job_until_it_leaves_the_session` holds
  members. It failed when its parts broke: with every peer read as in every job
  (`ipc/linux/callers.rs`'s `facts`) every row read welcome, closed and 2xx; with none in any job
  the three rows in a job read closed, welcome and 403; and with a job with no key counted as no
  job, that row's caller reached the owner's pipe. No dependency is added: the hello and the HTTP
  are written by hand. Once #734 merges, its `callers.rs`, widened to Linux by an amendment of
  `eileen-runtime`, replaces this copy. It advances BUILD.md 6.12 acceptance 3, one Claude job: the
  caller checks behind a worker's hooks and its shim's pipe hold over the run's real servers on
  Linux, for the job's leader, and point 44's gap is pinned as two rows of a test.
- `wp10/fuzz-mime-desktop-target` (feature): the fuzz targets `linux_mime_database` and
  `linux_desktop_target`, WP10's tenth and eleventh, in `eileen-shell-linux`, over the path
  probe's readings of files that packages, apps and the user write. The first splits its input
  at NULs into an extension and each data folder's `globs2`, `aliases` and `subclasses` files,
  and holds that the extension's types are at least one, sorted, each once and each a MIME type
  a `globs2` line names; that a glob of a `*` and plain text decides exactly the names that end
  in its text, in the case its `cs` flag says; that a type's canonical type is itself or the one
  an `aliases` line makes it; and that its lineage starts there and names each type once and
  only parents' canonical types. `canonical` reads a chain of aliases one step, as GLib's
  `_xdg_mime_unalias_mime_type` does, so it is idempotent only where no line makes a canonical
  type an alias. The second reads an entry as `shortcut_target` and `handler` do, and holds that
  a target holds no NUL and is no longer than the entry: a `Link`'s `URL` as stored, a `file:`
  URL's path as plain percent-decoding gives it, of no host but `localhost` and with no query,
  fragment or escaped `/` or NUL, or an `Application`'s first `Exec` argument as the launcher's
  reader splits it, never relative with a `/`, and none from a value that starts with a space
  GLib keeps; that an entry with its group, its `Type` or the key its type reads written twice
  names none, and gives `handler` no application with its group, `Type`, `Exec`, `TryExec` or
  `Hidden` written twice; that `handler`'s application names the same program and no relative
  `TryExec`; and that every failure is a refusal. Their 12 and 42 seeds come from this
  machine's shared-mime-info 2.4 and desktop entries and the unit tests' cases
  (`eileen-shell-linux::it::fuzz_corpus::linux_mime_database_corpus_replays`,
  `eileen-shell-linux::it::fuzz_corpus::linux_desktop_target_corpus_replays`), and they run
  under the property tests the other entries have
  (`eileen-shell-linux::it::fuzz_corpus::linux_mime_database_holds_for_any_bytes`,
  `eileen-shell-linux::it::fuzz_corpus::linux_mime_database_holds_for_mutated_seeds`,
  `eileen-shell-linux::it::fuzz_corpus::linux_desktop_target_holds_for_any_bytes`,
  `eileen-shell-linux::it::fuzz_corpus::linux_desktop_target_holds_for_mutated_seeds`). It
  advances BUILD.md 6.12 acceptance 4, which stays partial: no workflow builds or fuzzes them;
  BUILD.md 4.7's table lists them since #205.
- `wp10/jobs-by-parents-proposal` (docs): a proposed record for the owner, "On Linux, a caller's
  job is the one its proven parents reach, with the core as subreaper" (Decisions to record),
  which answers point 44's question, whether S1-L's Claude job waits for the cgroup scope. A
  Linux job is a session (`ipc/linux/callers.rs:112-127`), so each Bash command, which the claude
  CLI starts in a session of its own (#687), passes the "outside every Eileen job" check, and a
  cancel misses it. With costs and file and line cites on `main` at dd08ab9a, on #734
  (`origin/wp13/supervisor-jobs`) and in rustix 1.1.6, it recommends one option for each of five
  choices: a caller's job by its chain of proven parents, as #734 places it on macOS, over the
  scope's membership and the session; the core as subreaper, set once at `eileen run`'s start
  and in the tests that ask, never in `Jobs::new`; a reaper that finds the core's children in
  `/proc` and waits for each by pidfd, never a `P_ALL` peek; a cancel that stops and kills the
  tree below the leader, with what the core adopted ended at the run's stop; and the order of
  WP10's feature and amendment, WP2's one line and the owner's amendment, with tests mirrored
  from #734 and `wp10/run-callers-table`'s rows (c) and (d) flipping. A scratch measurement on
  this machine shows a subreaper adopting a `setsid` grandchild whose parent exits, and reaping
  it by pidfd. The cgroup scope's Planned bullet and LINUX.md section 5's `Jobs` bullet point to
  it. It builds nothing, and advances BUILD.md 6.12 acceptance 3, one Claude job, only to a
  question the owner can answer.
- `wp10/zone-oracle` (feature, tests only): #202's zone reader held against glibc's `zdump` and the
  machine's `date`.
  `eileen-shell-linux::it::zone::every_installed_zone_reads_as_zdump_has_it` reads every zone file
  under `/usr/share/zoneinfo` but `right/`'s over the two years from 2026, 2037 and 2040, and each
  first offset and change must be what `zdump -i` prints: on Ubuntu 24.04 (tzdata 2026c, glibc
  2.39) all 447 agree, in 0.8 s. Until now the installed zones were only parsed, and values
  checked for the eight fixture zones. With the footer's rule ignored it names 125 zones, from
  2037 and from 2040: every zone that keeps daylight saving time but `Asia/Gaza` and
  `Asia/Hebron`, whose tables run to 2086, so no window reaches their footer's rule. With a
  change's negative time dropped it names `America/Nuuk` and `America/Scoresbysund`. It skips,
  saying so, without `zdump` or tzdata, and fails there in CI.
  `eileen-shell-linux::it::zone::this_machine_agrees_with_date_now`, as the Mac's reader is
  tested, holds the offset now against `date +%z`: GNU's, with glibc's reading, on Ubuntu 24.04,
  and the Rust coreutils' on 26.04 (`coreutils-from-uutils`). No code outside tests changes.
  It advances BUILD.md 6.12 acceptance 3's fast-path command, the time, which Linux spoke in UTC
  until #457 read the zone.
- `wp10/s1-brain-and-doors` (feature): the brain's process and an outside caller in slice S1's stub
  conversation with the real `eileen`, in both of its tests
  (`eileen-shell-linux::it::run_stop::e2e` and
  `eileen-shell-linux::session::linux_session::conversation`, through
  `tests/common/conversation.rs`), which followed the speech process alone. Each finds the run's
  `eileen-stub-harness` child (`eileen-stub-har` in `/proc`, where a name has 15 bytes) once the
  run has answered, and expects it to lead a session of its own, which is its job on Linux. The
  test's process, in none of the run's jobs, then opens the sessions' pipe and the owner's and ends
  each connection without a hello, which the dispatcher must close saying nothing, and posts the
  brain's `Stop` hook, its URL from the brain's `claude-settings.json` and its session and token
  from the brain's environment: 403 with the brain's own token and 401 for the same bytes with
  another. After SIGINT the run still exits 0 with nothing on stderr, and the brain must have
  ended. It need not be reaped, as the speech process must: the harness kills it and does not wait
  for its exit, and on one contended CPU 2 of 13 repeats left it a zombie (Findings for other
  packages, point 49). Each check failed when its part broke: the brain started in the run's own
  session; each pipe bound and not served; every caller taken as the session's own (200 for 403);
  any token taken (403 for 401); and a brain with no kill, no parent-death signal and no end at a
  closed stdin, which ran on after its run. With the kill alone skipped the tests still pass, since
  the kernel's parent-death signal ends the brain with the run. The pipes' check shows them served
  and no more, since the dispatcher checks a caller only after its hello: what it answers an
  outsider that says one is `wp10/run-callers-table`'s, on servers a test makes. It advances
  BUILD.md 6.12 acceptance 3: the brain runs as a job, and its hook is refused from outside it, in
  the real run and in the desktop lane's logind session.
- `wp10/audio-thread-by-id` (feature): `LinuxAudioEndpoints::register_thread` registers any thread
  of this process with RealtimeKit by its id, and `register_audio_thread` is that for the calling
  thread, with the same promotion, deadline, ticket and revert. The audio-server client (#779, #782)
  runs a stream's callbacks on a thread of its own and tells its `thread_id`, so the thread that
  opens a stream can now register that thread before it plays, with nothing done on it.
  `ThreadId::of_this_process` answers `NotFound` for an id that `/proc/self/task` does not list
  (another process's, an ended thread's, 0), before any call to rtkit. The ticket stays with the
  thread that registered. Nine tests, on the fake RealtimeKit and on live ids: another thread
  promoted, or raised by the fallback, and reverted by its id
  (`eileen-audio-linux::it::endpoints::register_thread_promotes_the_thread_an_id_names_and_its_ticket_reverts_it`),
  ids refused with no call
  (`eileen-audio-linux::it::endpoints::an_id_no_thread_of_this_process_has_is_refused_with_no_call`),
  a thread left alone when it is real-time already, by its own policy and not the caller's
  (`eileen-audio-linux::it::endpoints::a_thread_named_by_its_id_that_is_already_real_time_is_left_as_it_is`),
  and a ticket whose thread ended first, or whose id a new thread has. Read first: PipeWire 1.4.0's
  `module-rt.c` registers a thread for its opener by the id the thread told at its start, as here,
  but takes one it does not know for the calling thread; Mozilla's `audio_thread_priority` 0.38.0
  promotes a thread by id, another process's too, and demotes it through its `pthread_t`, which
  takes `unsafe` and a thread that still lives. Neither checks the id first, or reads the thread
  again before it puts it back. It advances BUILD.md 6.12 acceptance 3's hearing and speaking by
  that one piece: nothing calls it yet, and which process lowers its `RLIMIT_RTTIME` first is WP4's.
- `wp10/fuzz-mimeapps` (feature): the fuzz target `linux_mimeapps`, WP10's twelfth, in
  `eileen-shell-linux`, over the key file parser's MIME-type mode and the groups and IDs
  `handler` reads from `mimeapps.list`, `defaults.list` and `mimeinfo.cache`, which apps,
  packages and the user write. It splits its input at NULs into a MIME type, an `aliases` file
  and the lists, and holds that a list reads line for line as written or is refused; that its
  keys hold only a MIME type's characters; that it reads as a desktop entry too, with the same
  groups, exactly when its keys are all a desktop entry's; that written again from its groups it
  reads back the same; that a group gives each key once, with its last line's list; that the
  type gets the IDs of each line of it or of an alias of it, in the lines' order; and that a
  default written last for the type, among a comment, blanks and a localized key, is read and is
  what its key then lists, in its order. It found no bug. Its 12 seeds replay
  (`eileen-shell-linux::it::fuzz_corpus::linux_mimeapps_corpus_replays`), and it runs under the
  property tests the other entries have
  (`eileen-shell-linux::it::fuzz_corpus::linux_mimeapps_holds_for_any_bytes`,
  `eileen-shell-linux::it::fuzz_corpus::linux_mimeapps_holds_for_mutated_seeds`). It advances
  BUILD.md 6.12 acceptance 4, which stays partial: no workflow builds or fuzzes it; BUILD.md
  4.7's table lists it since #205.
- `wp10/record-nits-w28` (feature): the follow-up #770 wrote into `wp10/recent-xbel-fuzz`'s line is
  done and moved here, so that line again says only what its own pull request brought. The
  `recent_xbel` corpus gains the two seeds of the owner's unfinished branch
  `wp10/fuzz-recent-xbel` (b4d718a5, 2026-12-12, no pull request), which #715's target
  supersedes, that had no counterpart in it: `invalid-utf8`, whose `href` holds a byte that is
  not UTF-8, and `huge-attribute`, one `href` of nearly all its 4096 bytes, the replay's cap. The
  corpus is 15 seeds, and `eileen-apps-linux::it::fuzz_corpus::recent_xbel_corpus_replays` now
  fails when the reader refuses a file that is not UTF-8, or a tag for its length, with a problem
  that is not on the entry's list. The doc of `eileen-shell-linux`'s `tests/it/main.rs` and the
  comments of its `Cargo.toml` name the tests of `wp10/run-callers-table`,
  `wp10/s1-conversation-session` and `wp10/zone-oracle`. It advances BUILD.md 6.12 acceptance 4 by
  those two seeds, and the item stays partial.
- `wp10/proc-text-not-utf8` (fix): one name that is not UTF-8 no longer hides a file of `/proc` from
  `eileen-shell-linux`. The kernel cuts a process's name at 15 bytes, which can fall inside a
  character, and `LinuxSystemMemory` left such a process out: it was never the largest, and what it
  had started left Eileen's tree. A mount point is any bytes, and one that is not UTF-8 left the
  disk of a data folder on btrfs unknown. Both files are now read with U+FFFD for such bytes
  (`SysRoot::read_lossy`), and the disk's lookup replaces the data folder's path the same way, so a
  folder whose own name is not UTF-8 keeps the answer of the mount it is on. A replaced mount point
  is no path, so the disk is unknown where the mount point found holds U+FFFD, which may be another
  folder's. The path probe's mount table keeps its own split and refusal. Tests:
  `eileen-shell-linux::it::memory::a_process_whose_name_the_kernel_cut_inside_a_character_can_be_the_largest`,
  `eileen-shell-linux::it::memory::what_a_process_with_a_cut_name_started_stays_in_eileens_tree`,
  `eileen-shell-linux::it::machines::a_mount_point_that_is_not_utf8_leaves_the_data_folders_disk_known`,
  `eileen-shell-linux::it::machines::a_data_folder_whose_own_name_is_not_utf8_keeps_its_known_disk`
  and, for the refusals,
  `eileen-shell-linux::it::machines::a_data_folder_on_a_mount_point_that_is_not_utf8_has_no_known_disk`
  and `eileen-shell-linux::it::machines::a_replaced_mount_point_is_not_taken_for_a_folder_named_like_it`.
  It advances none of BUILD.md 6.12's acceptance items.
- `wp10/atspi-hidden-text` (fix): `Atspi::text` (#87) refused a password field by its role alone,
  and GTK 4.14, Ubuntu 24.04's, gives `password text` to `GtkPasswordEntry` alone. A libadwaita
  password row, or an entry made invisible, is a `text` whose `GetText` answers what was typed, so
  the client would have returned it. It now also refuses a field that displays a mask, or nothing,
  for what it holds, before it asks for the text: GTK answers `GetStringAtOffset` from what a field
  displays and `GetCharacterAtOffset` from what it holds. A blank first line, for which GTK's text
  view displays nothing, is not hidden text. An app that does not serve `GetStringAtOffset` (Qt 6.4,
  Ubuntu 24.04's, answers `UnknownObject`), or that displays a mask character GTK would not choose
  itself, is still known by its role alone. A password row whose user shows its text displays what
  it holds, so on GTK 4.14 it reads as any other text field. The same method answered an empty text
  whenever Firefox or a Qt text editor held fewer characters than asked for, since both give nothing
  for a range that ends past their text: it now asks for no more than `CharacterCount`, and once
  more when the text shrank in between. Nothing in the product calls it yet. The draft #112 does
  (`set_value`'s read back); #94's `Atspi::selection` and `is_password` went by the role
  alone then, and take the rule since (its line below). The tests are `eileen-desktop-linux::it::text`, on the
  fake; what the toolkits answer is read in their source (GTK 4.14.5, libadwaita 1.5.0, Qt 6.4.2 and
  Firefox's `accessible/atk`), not from a live desktop. The fake app now waits for its object server
  to listen, since zbus drops a call that comes before, and its caller then waits for good.
- `wp10/recent-watch-baseline` (fix): `LinuxRecent::watch` no longer reports every file of
  `recently-used.xbel` as new when the list could not be read as the watch started. Such a start
  counted as an empty list; now the first list that can be read is what the watch compares with,
  and is not reported. A missing or empty list at the start still holds nothing, so its first file
  is reported. Tests:
  `eileen-apps-linux::it::recent_watch::a_list_that_cannot_be_read_as_the_watch_starts_is_known_once_it_can_be`
  and, for what stays,
  `eileen-apps-linux::it::recent_watch::an_empty_list_after_one_that_cannot_be_read_reports_the_first_file_added_to_it`,
  `eileen-apps-linux::it::recent_watch::a_list_that_cannot_be_read_after_one_that_could_changes_nothing`,
  `eileen-apps-linux::it::recent_watch::a_list_missing_as_the_watch_starts_reports_its_first_file`
  and `eileen-apps-linux::it::recent_watch::a_list_empty_as_the_watch_starts_reports_its_first_file`.
  It adds what this costs to the watch's bullet under Still open, and advances none of BUILD.md
  6.12's acceptance items.
- `wp10/shortcuts-portal-returns` (fix): the mute hotkey was lost until the next run in three ways,
  found by reading and shown by tests that failed first. The shortcuts holder (#107, #199) ended
  when a portal died in the middle of the session it opened after a restart, with or without a
  reply, or came and went as the app registered. A portal that crashed stayed gone, since its unit
  (xdg-desktop-portal 1.18.4 to 1.20.3) is `Type=dbus` with no `Restart=` and only a call to its
  name has the bus start it, which nothing made. And the shell component registered the hotkey once
  and dropped the answer, so a portal late at sign-in cost it for the run. The holder now keeps the
  set through all of them, and through a portal that dies in the bind: with no portal, or none that
  answers, it reports `ShortcutsRefused` and opens again on the name's next owner, on a call, or by
  itself after each of `PORTAL_RETRY_AFTER` (2 s, 10 s, 30 s, 2 min, 10 min). After a crash the
  first wait comes both before and after the first open, so it opens six times: after 2 s, 2 s,
  10 s, 30 s, 2 min and 10 min. The waits start over once a session has lasted as long as the
  longest of them, or a call asks for a shortcut, not at a bind's answer. So a portal that dies at
  every session, or just after every bind, is opened at most once more than there are waits, and
  one whose backend goes after every bind too, so that Eileen does not crash it without end. The
  component's task has the thread try the hotkey again after 2 s, 10 s, 30 s and 2 min
  (`ShellConfig::hotkey_retry_after`). A refusal still ends the holder and the tries.
  `PrivateBus::start_activating` has the private bus start a program for one name. The tests are
  `eileen-shell-linux::it::portal_returns`; no real portal has been killed under it yet. It
  advances BUILD.md 6.12 acceptance 3 for the mute hotkey of S1-L, and the item stays open.
- `wp10/private-bus-spawn-route`, #113 (amendment, text only): BUILD.md section 3.1 lets
  `eileen-dbus-linux` depend on `eileen-supervisor`, only under its `private-bus` feature, so that
  the private test bus can start `dbus-daemon` through `eileen_supervisor::spawn`. The other way
  was a new entry in check 14's list with a decision record. The choice is WP10's, merged under the
  owner's word of 2026-12-20 that an amendment may merge once its checks pass; not an owner
  decision, and open to the owner's word. The code follows in a pull request of its own (Planned,
  below), and until then `lint-repo` still reports the two check 14 problems in
  `crates/eileen-dbus-linux/src/testing.rs`. It advances none of BUILD.md 6.12's acceptance items.
- `wp10/zbus-6-pin`, #204 (amendment): BUILD.md section 4.1's `zbus` line and comment say what #203
  put in the root manifest, `=6.5.0`, and the spawn ban names a method that exists again. The entry
  for `zbus::Executor::spawn`, a type zbus 6 no longer has, is `zbus::Connection::spawn` in the
  three `clippy.toml` files (root, `xtask/`, `crates/eileen-core/`) and in the block section 4b.2
  quotes, so clippy no longer warns that the path does not resolve. Merged under the owner's word
  of 2026-12-20 that an amendment may merge once its checks pass; not an owner decision, and open
  to the owner's word. It closes that part of zbus 6.5.0's bullet under Still open and advances
  none of BUILD.md 6.12's acceptance items.
- `wp10/data-dir-linux`, #649 (amendment of BUILD.md section 2.15 and WP2's `eileen-runtime`): on
  Linux Eileen's data folder, which `eileen run` and `eileen incident show` take from
  `eileen-runtime`'s `cli::incident::data_dir`, is `$XDG_DATA_HOME/eileen` when that variable is
  absolute, else `~/.local/share/eileen` when `HOME` is, after `EILEEN_DATA_DIR`, where it read
  `LOCALAPPDATA` on every OS, fell back to the XDG state folder and took relative values. Section
  2.15 gains that Linux form, and LINUX.md section 5's table keeps logs and incidents in the one
  data folder for v0.1, with the machine-wide files at the build guard's root
  (`eileen-runtime::cli::incident::tests::the_data_folder_follows_section_2_15_on_each_os`; Findings
  for other packages, point 40). The folders a run with a stub must avoid (`data_dirs`, #729) follow
  the same rule, and WP2's test of them sets `XDG_DATA_HOME` off Windows
  (`eileen-cli::it::process::a_stub_is_refused_in_the_data_folder_of_a_normal_run`). It advances
  BUILD.md 6.12 acceptance 3: a Linux `eileen run` keeps `eileen.db`, logs, learning and `run/` in
  the folder that WP10's `default_data_dir` names. The choices are WP10's: the XDG data folder over
  the state folder, `LOCALAPPDATA` ignored off Windows, a relative `HOME` giving no folder, and one
  folder in v0.1. Merged under the owner's word of 2026-12-20 that an amendment may merge once its
  checks pass; not an owner decision, and open to the owner's word.
- `wp10/brain-env-unix`, #512 (amendment to WP3's `eileen-harness` and BUILD.md section 2.12): a
  session with no shell (the brain, the librarian, the model-alias probe) on a host whose variable
  names keep their case, Linux and macOS, starts with `BRAIN_ALLOWLIST_UNIX`: `HOME`, under which
  the claude CLI keeps its sign-in, `USER`, `LOGNAME`, `LANG`, `LC_ALL`, `LC_CTYPE`, `TMPDIR`, the
  four XDG base folders and `PATH`, and never `XDG_RUNTIME_DIR`, `DBUS_SESSION_BUS_ADDRESS`,
  `DISPLAY`, `WAYLAND_DISPLAY` or `SSH_AUTH_SOCK`. The `eileen` shim alone gets the host's
  `XDG_RUNTIME_DIR`, as text, in its own `env` in every session's MCP config, so it finds the
  dispatcher's socket where the core bound it, WSLg's `/mnt/wslg/runtime-dir` included.
  `HostEnv::names_ignore_case` picks the list, so both are tested on every OS, Windows' unchanged
  (`eileen-harness::session::tests::brain_env`), and the owner-run
  `eileen-harness::it::real_claude::the_cli_is_signed_in_under_the_brains_allowlist` asks `claude
  auth status`, by its exit code, in the brain's environment, and has not been run yet. It advances
  acceptance 3 (L2's one brain answer) by the brain's environment and its shim's folder; it closes
  none. The five choices are WP10's (a list per host with `HOME` first, the host's rule for names to
  pick it, the five names left out, the runtime folder in the shim's own `env`, `PATH` kept), merged
  under the owner's word of 2026-12-20 that an amendment may merge once its checks pass; not an
  owner decision, and open to the owner's word.
- `wp10/path-rules-linux`, #516 (amendment to WP0's `eileen-platform` and BUILD.md sections 2.12 and
  3.4): the two rules of form every path probe applies gain Linux's form beside Windows', as
  `PathForm`, with the target OS's as `PathForm::NATIVE`: a fully qualified path is an absolute one
  with no NUL, and the allow-list keeps out `/sys`, `/dev` and every part of `/proc` but a process's
  own folder, `..` read by name, refusing nothing `LinuxPathProbe`'s walk passes.
  `path_fully_qualified` and `path_allow_listed` stay Windows' on every OS, and
  `FakePathProbe::default()` too, so the runtime's classifier is unchanged;
  `FakePathProbe::new(PathForm::Linux)` applies Linux's. Table tests hold Linux rows beside the
  Windows ones on every OS (`eileen-platform::it::paths`, among them
  `linux_kernel_folders_are_off_linuxs_allow_list` and
  `a_linux_fake_applies_linuxs_form_whatever_is_set`). It advances acceptance 3 (slice S1's Claude
  job, whose file tools on Linux meet only `Unknown` paths) by the rules WP2's classifier needs to
  place a Linux path; it closes none. The three choices are WP10's (a form chosen by value, with the
  two functions left as they are; the kernel folders refused by form; macOS on Windows' form until
  WP13 proposes its own), merged under the owner's word of 2026-12-20 that an amendment may merge
  once its checks pass; not an owner decision, and open to the owner's word.
- `wp10/cli-wire-shell-linux`, #457 (amendment to WP2's `eileen-cli` and one line of WP0's root
  manifest): `eileen run` composes the Linux shell, the Linux zone reader and the Linux path
  probe in #634's `wiring::wire`. Its Linux arm starts #665's `LinuxPlatform` before anything
  is made (`wiring::platform`, a `CliError::Wiring` when the bridge does not start), so the
  process has one D-Bus bridge. `platform_components` gives Linux
  `eileen_shell_linux::component` with
  `ShellConfig { follow_hud: true, mute_chord, ..platform.shell_config() }`: the platform's
  bridge, #661's `follow_hud`, since no Linux HUD claims `Hud`, so the tray shows the core's
  mute (point 34), and the default configuration's mute chord until `wp2/s1-live` loads the
  settings. The servers' parts take `platform.path_probe()` in place of `NoProbe`, which
  changes no answer until the runtime's classifier reads Unix paths; the harness's Linux
  `run_wide` takes no probe yet. `core_config` fills `CoreConfig.local_time` from
  `zone::local_offsets_under(root, year)` on the system root, converted as the Windows and
  macOS arm converts their readers, and UTC with a `local_time.unread` warning when
  `/etc/localtime` cannot be read
  (`eileen-cli::wiring::tests::the_zones_offsets_become_the_cores_local_time`,
  `eileen-cli::wiring::tests::an_unread_zone_gives_utc_and_says_why`,
  `eileen-cli::wiring::tests::local_time_reads_the_roots_localtime`, which links a temporary
  root's `etc/localtime` to India's zone so a UTC host such as CI's checks the call too,
  `eileen-cli::it::commands::eileen_run_gives_the_core_the_linux_zones_offsets`,
  `eileen-cli::it::commands::eileen_run_wires_every_component`,
  `eileen-cli::it::commands::eileen_run_claims_each_effect_family_once`, where the Linux shell
  claims `Hud` as well as `Notify` and which failed with `follow_hud` off, and
  `eileen-cli::wiring::tests::the_servers_probe_reads_a_final_path_on_linux`, which failed with
  `NoProbe` back). Since #634's `run` starts what is wired, a Linux run shows the core's toasts,
  binds the mute hotkey where the portal has `GlobalShortcuts`, shows the tray's mute item
  where a tray watcher runs and the tray muted after a mute, and gives the fast path the zone's
  hour. `wp10/s1-conversation-session`'s run of the real `eileen` now has the shell, on the
  test's bus, and still answers, stops at SIGINT and leaves nothing
  (`eileen-shell-linux::it::run_stop::e2e`). It closes the Still open bullet on the local time
  zone, narrows the shell component's and the path probe's, and advances BUILD.md 6.12
  acceptance 3's mute, tray and fast-path pieces as far as the composition root: no GNOME 50
  desktop has run it. The choices are WP10's: the shell on every Linux run, with no flag; the
  default configuration's mute chord until settings load; the Linux form's own conversion of the
  zone's offsets beside Windows' and macOS'; a `Platform` type every OS has; `follow_hud` on until
  a Linux HUD runs; and BUILD.md section 3.3.3's words on UTC and the product line of
  `eileen --help` left as they are. Merged under the owner's word of 2026-12-20 that an amendment
  may merge once its checks pass; not an owner decision, and open to the owner's word.
- `wp10/run-stops-on-sigterm`, #679 (amendment of WP2's `eileen-runtime` and `eileen-cli`, with
  one name in WP0's `eileen-trace`): on Unix `eileen run` stops at SIGTERM and SIGHUP as at Ctrl+C
  (SIGINT), so a log out, `systemctl --user stop` or a closed terminal gives the components,
  the one that ends the speech process since #701 among them, the driver's stop within
  `Limits::stop_within` and the trace guard writes the last lines, where each ended the
  process by the signal's default action before. The run listens from before its wiring, so a
  signal that comes while it starts stops it once it runs, and it logs each signal it hears as
  `signal.received` with the signal's name; Windows keeps Ctrl+C alone and logs it the same way.
  Once the run is stopping only a second Ctrl+C drops it: the SIGTERM and SIGHUP of one stop's
  burst (systemd's SIGHUP after SIGTERM, a closing terminal's two SIGHUPs) are logged and
  otherwise ignored. On Linux a stop signal the process started with ignored, as `nohup` leaves
  SIGHUP, stays ignored (`/proc/self/status`'s `SigIgn`). Tests:
  `eileen-runtime cli::process::tests::sigterm_and_sighup_stop_the_run_as_ctrl_c_does` and
  `a_signal_the_process_started_with_ignored_is_read_from_its_mask`, and, on Linux,
  `eileen-cli::it process::eileen_run_stops_at_sigterm_and_writes_its_last_lines`, which sends a
  running `eileen run` SIGTERM and sees exit 0 and the signal's line in its log, and
  `process::eileen_run_under_nohup_leaves_sighup_ignored`.
  The core's log files keep an event's fields and level but not its name (`eileen-trace`'s
  `file.rs`), so that test matches the line by its field. It advances BUILD.md 6.12
  acceptance 3 only in that an S1-L session a log out ends goes through the driver's stop;
  nothing is checked on Ubuntu 26.04. The choices are WP10's: SIGTERM and SIGHUP beside Ctrl+C,
  with SIGQUIT left at its default and an inherited ignore kept; a second Ctrl+C alone to drop a
  stopping run; listening from before the wiring; the log line on every OS; and `rustix`'s `kill`
  in the tests. Merged under the owner's word of 2026-12-20 that an amendment may merge once its
  checks pass; not an owner decision, and open to the owner's word. Whether Windows needs the same
  is WP2's call.
- `wp10/run-shell-mutes`, #797 (feature, tests alone): the real `eileen run` muted from the
  Linux tray and the mute hotkey. No test had muted a running `eileen` on Linux: `eileen-cli`'s own
  starts muted, with `--muted`, and a mute from the hotkey or the tray had reached the core only in
  the test's own process (`wp10/shell-mute-through-core`). The run's shell was checked on the bus
  only in the test's copy of the wiring. Two cases join `eileen-shell-linux::it::run_stop::e2e`,
  with the tray watcher and the `GlobalShortcuts` portal of this crate's other tests on the private
  bus, and each call the test makes to the run's tray fails after 40 s. In
  `eileen-shell-linux::it::run_stop::e2e::the_mute_hotkey_mutes_eileen_after_its_answers_and_the_tray_shows_it`
  the run binds the default mute chord alone, gives its four answers, and hears one press. In
  `eileen-shell-linux::it::run_stop::e2e::the_trays_mute_item_mutes_eileen_as_soon_as_it_registers`
  the test chooses the mute item as soon as the tray registers it and waits for no answer, so that
  case takes 1 s and not 13. Each waits for the tray item's `NewIcon` and `NewToolTip`, reads the
  muted icon and "Microphone off", which the run draws only from the core's snapshot, and stops the
  run at SIGINT with the stop checks of `wp10/s1-conversation-session` and
  `wp10/s1-brain-and-doors`. The harness and the core start the brain and the speech process with
  the run, so the early stop has both to end: the test waits for each to have its command line
  first. `tests/common/on_bus.rs` is `eileen_run.rs`'s wait for a process's connection to a bus,
  now shared: both of the conversation's tests expect one of the real run's process, the session's
  on the lane's session bus. The session has no tray host and no `GlobalShortcuts`, so no test
  mutes the run there. With `eileen-cli` as it was before #457, with no Linux shell, each of the four
  failed: no connection of the run on the bus, no bind and no tray item. With #457's `follow_hud`
  off both mute cases failed at the tray, and with its `mute_chord` unset the hotkey's failed at
  the bind. It advances BUILD.md 6.12 acceptance 3's mute and tray piece in the real binary,
  against fakes: no GNOME 50 desktop has shown it, and no real microphone is there to stop.
- `wp10/supervisor-tree-kill`, #792 (amendment to WP0's `eileen-supervisor`): on Linux a drop or a
  `start_kill` of a child that still runs ends what runs below it in any session or process group,
  not its own group alone, so a cancel of a Claude session ends the Bash command its worker runs. It
  is choice 4 (a) of `wp10/jobs-by-parents-proposal`'s record, the kill alone, brought forward from
  choice 5's item 3. `eileen-supervisor`'s `linux::tree` stops the child and each process
  below it with `SIGSTOP` through a pidfd, from the top down, reads a process's children only once
  all its threads have stopped, takes a number from that list only when its `stat`, read once its
  pidfd is open, names the process above it, and kills them all, the last found first, once a look
  at stopped processes finds no more. It waits in `poll`, from 0.1 ms to 1 ms at a time and 50 ms in
  all, on the thread that kills; when a process has not stopped by then it looks below that one as
  it stands, logs `deadline.passed` (`child.tree`), and the kill goes ahead. Exited processes count
  as stopped. It takes at most 256 processes, the child among them; past those, or with no
  descriptor left to hold or read one, the rest run on unless they are in the child's group, and it
  logs the same event. The parser of `/proc/<pid>/stat` gains the state and the parent, with
  `linux_proc_stat`'s invariants, and rustix's `event` feature joins the crate's Linux dependencies.
  Its eleven tests start what runs below the child with a plain spawn, as `peer-own-session` is
  started, not the crate's `spawn`, whose parent-death signal would hide a miss
  (`eileen-supervisor::tests::linux::tree`,
  `dropping_the_child_ends_what_runs_below_it_in_other_sessions` and
  `a_kill_ends_what_runs_below_the_child_in_other_sessions` among them, which fail when `start_kill`
  kills the group alone, as before), and
  `tests::linux::a_child_dies_with_the_process_that_spawned_it` kills its stand-in core through a
  pidfd now, since `start_kill` would end the core's child itself. It narrows the Still open bullet
  on the supervisor and the cgroup scope's Planned one, corrects point 44, adds the walk's cost to
  Measured, and changes LINUX.md section 5's Supervision and `Jobs` bullets. It advances BUILD.md
  6.12 acceptance 3, one Claude job, whose cancel now ends the command it runs, against stand-ins
  and not the real CLI yet. A process whose parent has exited is still missed, as is all of it when
  the CLI exits by itself. The choices are WP10's: the kill of (a) without its ends at the run's stop,
  the walk on the thread that kills, a wait of 50 ms at most, and a kill that goes ahead with what was
  found when the wait, the 256 processes or the descriptors run out. Merged under the owner's word of
  2026-12-20 that an amendment may merge once its checks pass; not an owner decision, and open to the
  owner's word. The proposal's other choices stay proposed.
- `wp10/idle-io-priority`, #197 (amendment): WP0's `eileen-supervisor` and BUILD.md section 4.1,
  a Claude session in the idle I/O class on Linux through `ioprio_set`, with `libc` 0.2.190 as a
  workspace dependency. The choice is WP10's, merged under the owner's word of 2026-12-20 that an
  amendment may merge once its checks pass; not an owner decision, and open to the owner's word.
- `wp10/progress-linux` (amendment of WP0's `docs/progress/`): slice S1's steps counted for Linux
  beside Windows' count, the same 39, each merged on Linux only when every branch Linux needs for
  it is (`S1_LINUX` in `build_data.py`, written to `s1_linux.json`): 24 on Linux and 32 on Windows
  at 45fc4614. Six WP10 branches named there had no pull request then: `wp10/run-adopts-orphans`
  (`eileen run` adopts and reaps what its jobs orphan, which point 44's answer in #801 needs first),
  `wp10/path-classes-linux` (Linux's path grammar in the runtime's path classes),
  `wp10/path-places-linux` (Linux's credential, browser and toolchain folders for those classes),
  `wp10/portal-press-unmutes` (the proposed device rule, point 35; not started),
  `wp10/speech-engines-linux` (point 28) and `wp10/speech-setup-data-dir` (point 45).
  `status.json` has WP10's four acceptance items judged again from the records below. The notes on
  the steps and on item 3 also count what #457, #512, #516 and #792 gave Linux since. It advances
  none of the items.
- `wp10/audioserver-crate-row`, #627 (amendment, text only): the amendment that #522's
  audio-server proposal puts first (Decisions to record), with its recommendation taken. BUILD.md
  section 3.1 gains `eileen-audioserver-linux` (lib, Linux, the core, speech and desktop
  processes, unsafe forbidden, WP10, on platform, contracts, stdx and trace), which
  `eileen-audio-linux` and `eileen-desktop-linux` may take, and a sentence in the note on
  Eileen's own client of the PulseAudio protocol on tokio's `UnixStream`; section 4.7 the row of
  its parser's fuzz target, `audioserver_packet`; section 6.12's Owns list both planned crates and
  the target; `.github/CODEOWNERS` the crate's folder and the target's corpus. No code: the crate,
  its codec, fuzz target and fake server come in pull requests of their own. It advances none of
  BUILD.md 6.12's acceptance items; acceptance 3's real microphone and speakers need the crate. The
  choices are WP10's (Eileen's own client rather than a library, a new crate for it, its fuzz row
  now, and acceptance 4 left as it is), merged under the owner's word of 2026-12-20 that an
  amendment may merge once its checks pass; not an owner decision, and open to the owner's word.
- `wp10/tzif-fuzz-row`, #205 (amendment, text only): BUILD.md section 4.7's fuzz table gains the
  rows of WP10's nine newer targets, `linux_tzif` (#202), `thumbnail_text` (#459), `linux_uevent`
  (#471), `linux_proc_stat` and `linux_sock_diag` (#486), `recent_xbel` (#715),
  `linux_mime_database` and `linux_desktop_target` (#774) and `linux_mimeapps` (#794), and the
  paragraph after it counts no WP10 targets, so a later one fits. Section 6.12's Owns list and
  acceptance item 4 name the nine beside the first three. `fuzz/Cargo.toml`'s comment and
  `fuzz/README.md` no longer say the table leaves them out, `fuzz/AGENTS.md` says where WP10's
  entries may be, and `.github/CODEOWNERS` names Ayham beside the owner on the nine corpora. It
  widens BUILD.md 6.12 acceptance 4 from three targets to twelve, and the item stays partial: no
  workflow builds or fuzzes them. The choice is WP10's (all nine rows and acceptance 4's list,
  with the count dropped), merged under the owner's word of 2026-12-20 that an amendment may merge
  once its checks pass; not an owner decision, and open to the owner's word.
- `wp10/audioserver-client`, #669 (feature): the crate `eileen-audioserver-linux`, as the row of
  `wp10/audioserver-crate-row` (#627) has it, with the PulseAudio protocol's
  codec (`tagstruct`, the tags the handshake, the server's information and the lists use, each
  length checked before it is taken, and `packet`, the 20-byte descriptor, refusing a frame over
  4 MiB, an empty one, a shared-memory one and a packet with flags), the `audioserver_packet`
  fuzz target with 21 seeds, and `AudioServer`, which finds the socket from `$PULSE_SERVER` or
  `$XDG_RUNTIME_DIR/pulse/native` and, on a named thread with a current-thread runtime, connects
  and sends `AUTH` (version 35, no shared memory, a cookie of zeros) and `SET_CLIENT_NAME`
  (`application.name` "Eileen" alone), each tagged, within the caller's deadline; a reply to
  another tag, a command the server sends unasked and audio are dropped. Against a fake server on
  a Unix socket, `eileen-audioserver-linux::it::handshake` (eleven tests), and the corpus and
  the entry under property tests, `it::fuzz_corpus` (three). It turns `SO_PASSCRED` on for its
  socket before its first write, so the kernel attaches its uid to `AUTH` whenever the server
  accepts: without it, WSLg's `pulse/native` refused 21 of 900 handshakes (Measured; Surprises).
  Past the deadline the caller does not join the thread, which may be in the connect's path
  lookup. `GET_SERVER_INFO`, the lists, the events and the streams come next. It advances
  BUILD.md 6.12 acceptance 3 by the first code of the client its real microphone and speakers
  need, and acceptance 4 by a thirteenth target, not yet fuzzed.
- `wp10/audioserver-defaults`, #683 (feature): after the handshake of `wp10/audioserver-client`,
  `AudioServer`'s thread serves requests from any thread. Each comes on a queue of 16,
  busy at once when it is full, with a channel of one place for its reply, which the caller
  waits on within its deadline; the thread tags it and hands the caller the reply with that tag,
  a `REPLY`'s body or the error an `ERROR`'s code means, and drops a reply whose caller has
  stopped waiting or whose tag no request has. At most 16 wait for their replies, so a
  seventeenth is busy at once, and when the connection ends every waiting caller hears so at
  once. On it, `server_info` reads
  `GET_SERVER_INFO`'s default sink and source and sample spec, a default being `None` for the
  null string, an empty name or the `@DEFAULT_SINK@` that `pipewire-pulse` names when it has no
  device; `sink_by_name` reads `GET_SINK_INFO`'s index, name, sample spec, channel map and
  monitor source's name, the reference echo cancellation needs; and `source_by_name` reads
  `GET_SOURCE_INFO`'s, with the sink a monitor watches. Each reads only as far as the fields it
  keeps, which every version from 13 has at the same places, and a name with a NUL is refused
  before anything is sent. The codec's reader gains a reader for each type those fields have,
  and `audioserver_packet`'s entry runs the three decoders over each packet, checking each field
  they keep against its place, with four seeds more (25). Against the fake server,
  `eileen-audioserver-linux::it::info` (eleven tests); against WSLg's PulseAudio 17.0, the same
  answers (Measured). It advances BUILD.md 6.12 acceptance 3 by the requests every stream command
  needs and the monitor's name, and acceptance 4 by the decoders under the thirteenth target, not
  yet fuzzed. `LinuxAudioEndpoints`' `default_capture` and `default_render_loopback` come next.
- `wp10/audioserver-record`, #779 (feature): `RecordStream`, a
  record stream on a connection and a named thread of its own, `eileen-record`, as the audio-server
  proposal has each stream (Decisions to record). It starts its thread and shakes hands with the
  code `AudioServer` now calls too, one thread starter and one handshake, then sends
  `CREATE_RECORD_STREAM` as libpulse writes it for the version the server speaks: float32le at 16 or
  48 kHz, mono or stereo, from the default source or a named one (a sink's monitor), a fragment of
  10 ms with early requests, so that PulseAudio runs the source at that latency rather than its own,
  and corked, so `start` uncorks it, as `eileen-audio`'s device thread opens a stream before it
  plays it; a reply with another sample spec is refused. The thread reads the stream's frames into
  buffers allocated at the open, as large as the fragment the server answered, and hands each to the
  callback, and reads any other packet into one of 4 KiB, reading a larger one past, so nothing it
  reads allocates; another stream's frames are dropped, and a frame over the fragment or of a
  partial sample ends the stream. A trouble callback hears `Moved`, `Suspended`, `Killed` and
  `Ended` (a move to a suspended source is a move and a suspension), which `eileen-audio`'s reasons
  can map, and `thread_id` gives the thread's kernel id, as `RealtimeKit` names it. The drop sends
  `DELETE_RECORD_STREAM` and waits at most 50 ms for its reply before the connection closes, so a
  mute ends the capture on the server. The codec gains the six record stream commands, and
  `audioserver_packet`'s entry the creation's and the events' decoders and an audio frame's samples,
  with six seeds more (31). Against the fake server, `eileen-audioserver-linux::it::record` (eleven
  tests); against WSLg's PulseAudio 17.0, on the default sink's monitor, 10 ms buffers and a delete
  answered at once (Measured). It advances BUILD.md 6.12 acceptance 3 by the stream its real
  microphone, barge-in's monitor reference and mute need, and acceptance 4 by the decoders under the
  thirteenth target, not yet fuzzed. The playback stream comes next.
- `wp10/audioserver-playback`, #782 (feature): `PlaybackStream`, a
  playback stream on a connection and a named thread of its own, `eileen-playback`, as the record
  stream has. It sends `CREATE_PLAYBACK_STREAM` as libpulse writes it for the version the server
  speaks: float32le, 48 kHz stereo as `eileen-audio`'s sinks take it (or 16 kHz, or mono), on the
  default sink or a named one, the volume left to the server, a target length of 20 ms with latency
  adjusting, so that both servers split the 20 ms between the sink's buffer and the stream's, and
  corked. The creation reply's first request, and any `REQUEST` before `play`, wait for it: `play`
  fills them, then uncorks, so the sink starts on a full prebuffer; after it, each `REQUEST` of the
  stream's channel is filled at once from the callback in whole sample frames, a part of one carried
  to the next request, through buffers allocated at the open, as large as the target length the
  server answered, so nothing it fills or reads allocates. `Trouble` gains `Started` and
  `Underflow`, and the playback twins of the record stream's events share its decoder. The drop
  sends `DELETE_PLAYBACK_STREAM` and waits at most 50 ms for its reply. The codec gains the nine
  playback commands, and `audioserver_packet`'s entry the creation's, the requests' and the events'
  decoders, with four seeds more (35). Against the fake server,
  `eileen-audioserver-linux::it::playback` (eight tests); against WSLg's PulseAudio 17.0, silence
  on the default sink: a first request of 15 ms, then about 10 ms of audio every 10 ms with
  `Started` and no underflow, and a delete answered at once (Measured). It advances BUILD.md 6.12
  acceptance 3 by the stream the spoken answers and barge-in need on the real speakers, and
  acceptance 4 by the decoders under the thirteenth target, not yet fuzzed. A subscription for
  the default sink's changes (`SUBSCRIBE`) comes next.
- `wp10/audio-endpoints-defaults`, #773 (feature):
  `LinuxAudioEndpoints` serves `default_capture`, the audio server's default source, and
  `default_render_loopback`, the default sink's monitor, through `eileen-audioserver-linux`,
  which it now takes, as its row in BUILD.md section 3.1 allows, with `eileen-contracts`
  for `Personal` and `eileen-stdx`, until now its tests' alone, for a call's clock. Each answers
  the source's name as the id, its description, else its name, as the friendly name, and its
  sample spec's rate and channels; a server with no such default, or a default sink with no
  monitor, answers `NotFound`, no server `Unavailable`, and the category is not read. The
  endpoints keep one connection, made on a call's first use at the socket `with_audio_server`
  names, else the environment's, and again once a request finds it has ended (the client's new
  `AudioServer::is_closed`), when the call asks once more; an `Io` the server answers with a
  code, on a live connection, is the call's answer and keeps it. A call's connect and requests
  share the settings' deadline, measured in real time. The client's sink and source decoders
  keep the description, `None` for the null string or an empty one, whose place the fuzz
  entry checks. Against a fake audio server on a Unix socket, written with the client's codec,
  eleven new tests in `eileen-audio-linux::it::endpoints::defaults`, and the `AudioEndpoints`
  suite's two default-endpoint cases, kept on `LinuxAudioEndpoints` now, whose list cases stay
  unchecked;
  `eileen-audioserver-linux::it::info`, two tests more. It advances BUILD.md 6.12 acceptance
  3 by the microphone and the far-end reference that the slice's capture and barge-in need,
  not yet read from a real PipeWire, and acceptance 4 by one more field under the thirteenth
  target, not yet fuzzed. The endpoint list and its watch come next.
- `wp10/audio-linux-streams`, #790 (feature):
  `eileen-audio-linux` gives an audio host the default devices as streams, with none of the client's
  types in a signature, since BUILD.md section 3.1 lets `eileen-audio` take this crate and not
  `eileen-audioserver-linux`. `CaptureStream` opens the microphone, a record stream with no source
  named, or the loopback, a record stream on the default sink's monitor, by the lookups
  `default_capture` and `default_render_loopback` make, now shared; both in 48 kHz mono, so the
  conversion to 16 kHz stays `eileen-audio`'s, measured against section 6.6's bar. A default source
  that is a sink's monitor, the one a server falls back to with no microphone, is `NotFound` for the
  stream, and now for `default_capture` too. `RenderStream` opens the speakers as
  `PlaybackSpec::SPEAKERS` has them. A default sink that is the server's placeholder, `auto_null`,
  the one it holds with no output device, is `NotFound` for the speakers, the loopback and now
  `default_render_loopback`, since it plays into nothing and a reply there would pass for played.
  Each open is corked and within one deadline for all it asks, `start` uncorks it apart, `thread_id`
  gives its audio thread's kernel id, and errors are `PlatformError`'s. `Lost` has the three reasons
  `eileen-audio`'s host reports: `Changed` for a move, `Gone` for a kill and `Failed` for the
  connection's end; a suspension, a start and an underflow report nothing. A capture stream that has
  moved hands on no more audio, since PulseAudio can move a loopback to the microphone and a
  microphone to a monitor; on PulseAudio an open loopback is mostly not told of a new default sink
  (all three in Surprises). Against the fake audio server of `wp10/audio-endpoints-defaults`,
  extended to streams, `eileen-audio-linux::it::streams` (fifteen tests) and two more in
  `it::endpoints::defaults`; against WSLg's PulseAudio 17.0, the loopback on a null sink of the
  test's own and silence on the default sink; and against a PulseAudio 16.1 and a `pipewire-pulse`
  1.0.5 of the test's own, with no device, the placeholder refused (Measured). It advances BUILD.md
  6.12 acceptance 3 by what `eileen-audio`'s Linux host is to open, which nothing opens yet. That
  host, in `eileen-audio`, comes next, as an amendment, and `SUBSCRIBE` in the client, for the
  loopback.
- `wp10/audio-linux-host`, #802 (amendment to WP4's `eileen-audio` and BUILD.md section 3.1): the
  crate opens the default microphone, loopback and speakers on Linux, through those streams and not
  cpal; section 3.1's row says Windows and Linux devices.
  `device/pulse.rs` implements the crate's private `Host` beside `device/wasapi.rs`, so its device
  thread, its backoff and its conversion to 16 kHz serve both. No server and no default device are
  `AudioError::NoDevice`, any other refusal keeps its cause, and each `Lost` is the device thread's
  reason of the same name. The host fills a playback stream's prebuffer with silence of its own,
  since the server asks for it before the sink runs (Surprises). With no output device there are no
  speakers, since `eileen-audio-linux` refuses the server's placeholder sink, and the device thread
  opens them once a device is back (Surprises). Seven tests in
  `eileen-audio::device::pulse::tests`, two of them on a stand-in server, each host's open and start
  and the speakers' opens on the placeholder and then on a device, and the three devices by hand
  against WSLg's PulseAudio 17.0 on null sinks of the measurement's own (Measured). It advances
  BUILD.md 6.12 acceptance 3 by the devices `eileen run` is to be given, which it gives on no OS
  yet, and the streams' threads are not registered for real time, which needs the bridge there. The
  choice is WP10's (Eileen's own client of the audio server, rather than cpal over ALSA or cpal's
  `pulseaudio` or `pipewire` feature), merged under the owner's word of 2026-12-20 that an amendment
  may merge once its checks pass; not an owner decision, and open to the owner's word.
- `wp10/audioserver-subscribe`, #799 (feature): `DefaultsWatch`,
  which hears when the audio server's default sink or source changes, on a connection and a named
  thread of its own, `eileen-defaults`, as a stream has. It sends `SUBSCRIBE` with the server
  facility's mask alone, then `GET_SERVER_INFO`, in that order, so no change falls between the two;
  at each event of the server's own change the thread asks `GET_SERVER_INFO` again, and once more
  when an event comes before the answer, which can then be the older of the two; it keeps the newest
  pair of names (`Defaults`) in one place it overwrites, so a slow reader holds neither the thread
  nor a backlog, and `changed`, within its caller's deadline, gives a pair only when a name differs
  from the one the reader knows. Another facility's event, one of an unknown type, one cut short and
  audio are skipped. The connection's end, a frame past a cap and an answer that takes over 5 s end
  the watch with the error that says why, which stays the answer. Nothing is polled, and dropping
  the watch closes its connection, which ends the subscription. The codec gains `SUBSCRIBE` and
  `SUBSCRIBE_EVENT`, and `audioserver_packet`'s entry the event's decoder, with three seeds more
  (38). Against the fake server, `eileen-audioserver-linux::it::defaults` (nine tests); against a
  PulseAudio 16.1 and a `pipewire-pulse` 1.0.5 of the measurement's own, each with two null sinks,
  each new default told once by its name (Measured). It advances BUILD.md 6.12 acceptance 3 by what
  an open echo reference needs to follow a new default sink on PulseAudio, and acceptance 4 by the
  decoder under the thirteenth target, not yet fuzzed. Nothing takes the watch yet: opening the
  loopback again on a change is left to `eileen-audio`'s Linux host (`wp10/audio-linux-host`,
  above), in a pull request of its own.
- `wp10/speech-setup-data-dir`, #816 (amendment of WP4's `eileen-speech`, after #649): on
  Linux `eileen-speech setup` finds the data folder `eileen run` takes, `$XDG_DATA_HOME/eileen`,
  else `~/.local/share/eileen`, after `EILEEN_DATA_DIR`, where it read `LOCALAPPDATA`, which Linux
  does not set, and stopped. So the models it fetches are in the `models` folder of the run's own
  data, made with the modes the umask gives and followed through a link, as the run's folders are
  (`eileen-speech::setup::tests::the_data_folder_follows_section_2_15_on_each_os`,
  `eileen-speech::setup::tests::on_linux_the_models_go_where_the_run_keeps_its_data`). The rule is
  written a second time, since section 3.1 gives `eileen-speech` neither crate that holds it, so a
  test starts both programs in nine environments and holds them to one folder
  (`eileen-speech::it::process::setup_and_eileen_run_take_the_same_data_folder`). Windows' and
  macOS' answers are as they were. It fixes point 45 of Findings for other packages, on Linux, and
  advances none of BUILD.md 6.12's acceptance items: no Linux build runs a model yet (point 28).
  The choice is WP10's (the rule written again, rather than moved to `eileen-stdx` for both
  programs), merged under the owner's word of 2026-12-20 that an amendment may merge once its checks
  pass; not an owner decision, and open to the owner's word.
- `wp10/onnxruntime-linux-row`, #771 (amendment): decision D100, which stays proposed, and BUILD.md
  section 4.1's row for Linux x64: Microsoft's `onnxruntime-linux-x64-1.28.2.tgz` from ONNX
  Runtime's v1.28.2 release, 9,128,991 bytes with SHA256
  `d7209b8751b27b862b0c76332c2e20e203396edb5dab700ecf4bb485cf147415`, measured from one download on
  2026-12-22 and matching the release API's digest, of which `libonnxruntime.so.1.28.2` alone
  ships, opened by its full path and checked by commit `33ca962` as on Windows and macOS. `ort`'s
  target table names Linux x64 (`all(target_os = "linux", target_arch = "x86_64")`), section 4.1
  says why the path is full on Linux too, and sections 2.8, 3.1 and 6.6, ARCHITECTURE.md, AGENTS.md
  rule 11, PLAYBOOK.md, LINUX.md section 2 and MACOS.md section 2 name Linux x64 where they named
  Windows and macOS alone; D98's Status names D100. Findings for other packages point 28 says what
  this settles and what is left, none of it an amendment: `eileen-speech`'s target table and engine
  gates for WP4, and `fetch-native`'s Linux arm and check 15 for WP0. It builds nothing, and
  advances BUILD.md 6.12 acceptance 3, slice S1 with real recognition and Kokoro's voice on Ubuntu
  26.04, by settling the one library its speech process needs, which no code loads on Linux yet.
  The choices are WP10's: Microsoft's own archive over Ubuntu's package, sherpa-onnx's archive,
  `ort`'s download and a build of Eileen's own; x86_64 alone; the real file alone, under its own
  name; one table for `eileen-speech` and `eileen-apps`; D100 as a record of its own; and the
  sentences of AGENTS.md and MACOS.md changed here. Merged under the owner's word of 2026-12-20
  that an amendment may merge once its checks pass; not an owner decision, and open to the owner's
  word.
- `wp10/speech-engines-linux`, #820 (amendment, after #771): the speech engines `main` has, Silero's
  voice activity and Smart Turn's end of turn, load on Linux x64 through ONNX Runtime, as D100
  plans. `eileen-speech` takes `ort` there in a target table of its own with `load-dynamic`, so no
  Linux job links or downloads a library, and Windows' features of `ort` do not change. `cargo xtask
  fetch-native` gains its Linux arm: it checks the pinned archive's size and hash before it unpacks,
  reads the one library out of it through tar's standard output, so no name or link in an archive
  decides where a file goes, and names it in `ORT_DYLIB_PATH`, which every cargo run through `cargo
  xtask` then gets. `onnx::library` opens it by a full path alone, once in a process, and refuses a
  path that is not full, a missing file, a file that is no ONNX Runtime and another build, each with
  an error that says so. Fifteen new tests need no model and no library and run in `logic-linux`,
  eight of the fetch and seven of the load. Point 28 is settled for these two engines, point 50 is
  new, and Measured holds what was read once on this machine with the real library and models, which
  is no acceptance result. It advances BUILD.md 6.12 acceptance 3 by two of the engines its speech
  process needs; the process loads neither on any OS yet. It changes WP4's `eileen-speech` and WP0's
  `xtask`, merged under the owner's word of 2026-12-20 that an amendment may merge once its checks
  pass. The choice of runtime is D100's: WP10's, not an owner decision, and open to the owner's
  word.
- `wp10/desktop-grounding`, #94 (feature): `LinuxDesktop` in `eileen-desktop-linux` serves four of
  `Grounding`'s ten methods through the AT-SPI2 client (#87): `windows`, `foreground`,
  `focused_element` and `selection`. The other six answer `Unavailable`, each method's doc saying
  why. `Atspi::selection` and `ElementInfo::is_password` know a password field as `Atspi::text`
  does (`wp10/atspi-hidden-text`, above): by the role `password text`, or by its text being hidden.
  `is_password` asks only an element that serves `Text` under the role `text` or `entry`: three
  calls more for an ordinary text, at most six. They end at half of what the focus search left of the
  call's deadline, and the search ends at the focus, so a field in a window whose tree is slow is
  still asked; a question that fails or comes late makes it true and leaves the element answered. A
  password row whose user shows its text displays what it holds, so on GTK 4.14 it reads as any other
  text field, and so does an empty one; an app that does not say what it displays is known by the
  role alone. Tests, on two private buses: `eileen-desktop-linux::it::grounding`, 28, five of them in
  its `hidden` module and four in `search`, and, for the client's selection, `eileen-desktop-linux::it::text::a_hidden_fields_selection_is_refused_without_asking_for_it`
  and `eileen-desktop-linux::it::text::a_selection_in_a_visible_text_is_read`. The app that one test
  runs in a process of its own starts through `eileen_supervisor::spawn`, a dev-dependency as in
  `eileen-shell-linux`, which section 3.1's table of product dependencies does not limit, so
  `lint-repo` reports nothing in this crate. Nothing in the product calls `Grounding` on Linux yet.
  It advances BUILD.md 6.12 acceptance 3 by a piece of phase L2, and the item stays open.

What `main` gained from 2026-11-11 to 2026-12-13 that concerns WP10, besides WP10's own pull
requests (above). None of it is WP10's work; each item says what it changes for WP10's files or
plans:

- #191 (`wp0/machine-contracts`, merged on 2026-12-12 as f85d33e): the `machine` contracts in
  `eileen-contracts`, and in `eileen-platform` the `MachineProbe` trait (`facts` with the
  caller's `Deadline`, `load`, and `watch` with `MachineChange`), `FakeMachineProbe` and three
  fixture machines (`machine_probe.rs`, `machine_probe/fixtures.rs`). The trait's doc names
  `eileen-shell-linux`, "from `/proc` and sysfs", for Linux. WP10's wait for it is over:
  #307, which replaces #201 (closed), implements the trait on #191's types.
  #191 also gives `AudioEndpoints` `endpoints` and `watch_endpoints` with default bodies that
  answer `Unavailable`, which `LinuxAudioEndpoints` keeps.
- #211 (`wp2/path-probe-trait`, merged on 2026-12-12 as a87f54e): `eileen_platform::PathProbe`
  (`paths.rs`) with `FinalPath`, `ShareKind`, `FileHandler`, `FakePathProbe`, and the two rules
  of form every probe applies, `path_fully_qualified` and `path_allow_listed`. BUILD.md section
  3.4 and D86 give its Linux implementation, in `eileen-shell-linux`, to WP10, and #200's plan
  (LINUX.md section 5) designs it. The trait took paths as Windows writes them, and neither rule
  passes a Linux path; #516 (above) gives both a Linux form (Findings for other packages).
- Decisions D89 to D94 (D87 and D88 are the owner's open #169's, not on `main`).
  - D90 (#218): macOS is a v0.1 platform, built by WP13 (BUILD.md section 6.14) as `-mac`
    crates behind the same traits, from a plan modelled on LINUX.md (`docs/MACOS.md`, #224:
    "This plan follows the Linux plan"); BUILD.md section 6 says "Linux following as before".
    WP13 also gives `eileen-supervisor` a macOS process model by amendment, beside WP10's Linux
    one.
  - D91 (#218): Mesh (WP12, BUILD.md section 6.13) is the first package started from
    2026-12-12, and the owner's review time goes to WP12 first; packages with pull requests in
    review, WP10 among them, continue. D92 (#218), Eileen's own relay between the owner's
    machines, does not concern WP10.
  - D93 (#219): a yanked lock entry moves back to the newest release past the 14-day
    cooling-off period, else forward to the oldest unyanked one after it.
  - D94 (#249): voice engines register by name behind `Synth`. An out-of-process engine starts
    through `eileen_supervisor` (BUILD.md section 2.8), so on Linux under the process model of
    LINUX.md section 5.
  - D89 (#214) adds three build-time advisory ignores; none is against a crate the `-linux`
    crates use.
- #214 (amendment of sections 4.1 and 4b.3, merged on 2026-12-01 as 245da7a): `rustix` 1.1.6,
  for RUSTSEC-2026-0486 in `rustix::fs`'s extended-attribute functions, which neither the
  `-linux` crates nor `eileen-supervisor` call; it changed LINUX.md's two `rustix` versions.
- #219 (amendment of section 4.1, merged on 2026-12-12 as fff61ab): `serde_json` 1.0.157, and
  under D93 `serde` 1.0.228, which `zbus` takes, and `pin-project-lite` 0.2.19. The nightly
  Linux desktop lane passed on that lock (run 49012799674 at fff61ab).
- #174 (amendment of section 4.6, merged on 2026-12-01 as 5965325): `logic-linux` runs clippy a
  second time over libraries and binaries alone, so the `-linux` crates are linted as they
  ship, without the `private-bus` feature their dev-dependencies turn on in
  `eileen-dbus-linux`. #177 (as 22742f8) keeps insta's pending snapshots from a failed run; the
  `-linux` crates have no snapshot tests, and its rule 15 of section 6.1 is about the owner's
  PC, which WP10 does not build on (section 6.12).
- #222 and #223 (WP0's, as d524e4e and 3846419): a host check in `lint-repo` and a Node 24 lane
  for `mesh/`; the Rust lanes skip a pull request that changes only `mesh/`.
- #225 and #226 (as 0845aa2 and a33990f): the build guard keeps a day's samples once its file
  passes 5 MiB, and admits builds by memory on macOS. Linux keeps its own reading of
  `/proc/meminfo` and `/proc/vmstat` and the commit-headroom rule recorded below
  (`cfg(not(any(windows, target_os = "macos")))` in `eileen-buildguard`'s `memory.rs`).
- #232 (as af87232): `pr-meta` asks a pull request that changes `docs/DECISIONS.md` for a text
  edit to `docs/PLAYBOOK.md` or a reason under `## Playbook`, which the pull request that adds
  this file's proposed records must meet (Decisions to record).
- `docs/progress/` (#255 and #256, as b918b73 and ad0201d): a report that scores each package
  against BUILD.md section 6's acceptance items, judged from its `docs/wp/` file: an item is
  done when that file records it as passing with the pull request or CI run that shows it. Its
  baseline (`status.json`, judged at 85b12f6) had WP10's acceptance 1 and 4 partial and 2 and 3
  open; `wp10/progress-linux` judged them again at 45fc4614. The Acceptance records below are what
  it reads.
- #258 (as f7a54c4, on 2026-12-13): pull requests merge into `main` through Mergify's merge
  queue (`.mergify.yml`). One that is not a draft enters it once `all-green` and `pr-meta` pass
  and it has the `automerge` label; the queue tests it on top of `main` and the pull requests
  ahead of it, and squash-merges it with its own title and description. As `.mergify.yml` says,
  branch protection does not ask a pull request to be up to date with `main`, so nobody brings
  one up to date by hand; one that conflicts with `main` still needs `main` merged in.

What `main` gained from 2026-12-13 to 2026-12-17 that concerns WP10, besides WP10's own pull
requests (above): the owner's merges since 37c42dc that touch WP10's files or plans. None of it
is WP10's work; each item says what it changes for WP10's files or plans:

- #213 (`wp2/supervisor-pipes`, merged on 2026-12-14 as 6c63bf0): `eileen-supervisor`'s `ipc`
  module (decision D86, BUILD.md section 6.4's W1 order item 3), `PipeServer`, `PipeConn`,
  `Moment` and `IpcError`, with types on every OS, served on Windows and answering
  `IpcError::Unsupported` elsewhere (`ipc/other.rs`). #456 serves the pipes on Linux on these
  types; #290, which held #213's earlier commits, is closed. `ipc/other.rs` now serves only an OS
  other than Windows and Linux
  (`tests::ipc::every_call_answers_unsupported_off_windows_and_linux`).
- #438 (`wp2/supervisor-callers`, as 4cc148d) and #439 (`wp2/supervisor-jobs`, as 4ca5816), the
  two halves of W1 order item 4: `Peer::open(pid, since)`, `tcp_client_pid`, `write_user_only` and
  a public `Moment::now`, which counts the wall clock in Windows file time on every OS (Findings
  for other packages, point 2); then the `Jobs` registry, `JobKey`,
  `PeerFacts { image, jobs, in_any_job }` from `Peer::facts`, and `ChildSpec`'s `jobs`, `job_key`,
  `breakaway_ok` and `job_memory_limit_mb`. On Windows each child gets a Job Object of its own;
  off Windows a child still enters the registry under its key, with no memory limit. #463 gives
  the checks and the registry their Linux forms, jobs by session with each entry's pidfd;
  `breakaway_ok`, `job_memory_limit_mb` and `Child::memory_limit_hit` do nothing on Linux until
  the cgroup scope (Planned, below), and
  `tests::callers::every_caller_check_answers_unsupported_off_windows_and_linux` runs only off
  both OSes.
- #212 (`wp2/driver-loop`, as 9ede94b): `eileen-runtime`'s bus, which fans the core's events out
  to every subscriber and tells one that fell behind with `BusEvent::Lagged`, and a console view
  that writes from a thread of its own. Slice S1's HUD and console take the core's events from it
  on every OS (acceptance 3); it is neutral, and changes no WP10 file.
- #440 (`wp2/hook-endpoint`, as 267f746): `eileen_runtime::sessions`, the session registry: each
  session's hook and shim tokens, 32 bytes from `getrandom` as LINUX.md section 5 has them on
  Linux too, with the role each gives, and the caller decisions `hook_caller` and `other_caller`
  over the `PeerFacts` the `ipc` module reports, which on Linux are #463's.
- #441 (`wp2/hook-http`, as 49f8c0d) and #442 (`wp2/hook-server`, as 661c1b8): the hooks' loopback
  endpoint, its HTTP parser with the `http_request` and `worker_hook_payload` fuzz entries, and
  its server, which checks each connection's caller through `OsCallers` (`tcp_client_pid`, then
  `Peer::open` at the accept and `facts`) on the blocking pool, within its read deadline since
  #444, as point 16 of Findings for other packages notes, and asks of the speech process and the
  shim on Linux. Since #463 those calls answer on Linux, where every one answered `Unsupported`
  and no hook was taken; `OsCallers`' doc still says every check off Windows is `Unsupported`,
  which now holds only on an OS other than Windows and Linux, a line for WP2 to update.
- #414 (as aa9b288), #443 (`wp2/path-classes`, as 4313425) and #444 (`wp2/path-facts`, as
  67fd816), W1 order item 11: `eileen_runtime::paths`, which classifies a path by section 2.12's
  class order on its final path, places each worker tool's path arguments through `PathProbe`
  (`place`, each probe call within a second), and has the hook endpoint send each `PreToolUse`
  with its `PathFact`s; `Loopback::new` takes the `PathProbe` it places through. `place` read
  Windows' grammar alone until `wp10/path-places-linux`: it gave a rooted path the working
  folder's drive and passed only what `path_allow_listed` passes, drive and volume paths, so a
  Linux path was `Unknown` there whatever `LinuxPathProbe` answered, the gap the trait's two rules
  of form had shown already (Findings for other packages). In `place.rs` (on `main` at 37c1f94),
  `qualify` keeps a path `path_fully_qualified` passes, gives a rooted one the base's first two
  characters only when they end in `:` (so against a Linux working folder `/home/<user>/x` is
  `None`, so `Unknown`) and joins a relative one to the folder with `\`, and `place_one` applies
  `path_allow_listed` to the written path, after `full_path` and before `final_path`, so no Linux
  path reaches the probe's walk; `expand` looks a variable up by its upper-case name, Windows'
  rule. Four more read Windows'
  grammar on `main` at 5a1a72e5, so a Linux path that passed those would still be `Unknown`:
  `joined` (`place.rs:400`) writes a final path back with `\` before each missing part
  (`/home/u/job` with `new` missing reads `/home/u/job\new`), `git_dir_above` (`:414`) fails for
  a root that `root_len` (`:521`) reads as neither a drive's nor a volume's, as `/` is, which
  `place_one` takes as `Unknown`, and `is_git_dir` (`:508`) asks for `{folder}\HEAD`, `objects`
  and `refs`, which on Linux name files in the folder's parent. `classify` (`paths.rs`)
  reads the same grammar: a final path whose root is neither a drive, a share nor a volume
  (`Root::Other`, which `/` is) is `Unknown`, and a `PathScope` of Linux folders, none of them a
  drive or share path, gives every path the class of the first tier 3 list that holds one
  (`tier_three`, so with the credential folders listed every path is `Credential`) and
  otherwise `Unknown` (`PathScope::problem`). So a Linux form of the two rules alone would not do:
  asked of WP2, `qualify`, `classify`'s parse and their table tests take the OS's form with the
  amendment that gives the two rules theirs. `classify` takes it since `wp10/path-classes-linux`
  and `place` since `wp10/path-places-linux`; until then every path argument of a worker's
  built-in tool on Linux was `Unknown`, tier 2 and HUD only. Nothing composed a probe on
  any OS then: `WinPathProbe` is the owner's #445, merged on 2026-12-20 as 1a3cffd2, and since
  #641 and #657 `eileen run` gives it to the servers and the run-wide folders on Windows and
  `NoProbe` to the servers elsewhere, and since #457 `LinuxPathProbe` on Linux (below).
- #416 (as f0495a1): the harness component, which runs worker sessions, with a one-line change to
  WP2's `eileen-cli` (`wiring.rs`, to `eileen_harness::unwired()`), the file whose
  `platform_components` WP10's amendment #457 changed for Linux.
- #293, #327 and #363 (as 64ac0ca, 190c495 and 39d2347): the runtime's memory sampler, which reads
  `SystemMemory` every 5 s on the blocking pool and keeps 30 s paging windows (CS7, Findings for
  other packages, is about what one sample's `paging_kb_s` covers beside them); the machine
  profile, a component that reads `MachineProbe` at start and on each change the probe reports and
  stamps `read_at` and `probe_ms`, which `LinuxMachineProbe` leaves to its caller; and
  `eileen doctor machine`, which prints the facts, the plan and the benchmarks from the files the
  profile writes. On Linux they read `LinuxSystemMemory` and `LinuxMachineProbe` once `eileen-cli`
  composes them, which it does on no OS yet.
- #304 (amendment of sections 4.6, 4.7 and 4b.3, as d88590d): CI's `logic-macos` job on the
  `macos-15` arm64 image, which `all-green` waits for. The `-linux` crates compile empty there,
  and its docs step leaves out every `crates/*-linux` and `crates/*-win` folder, since
  `eileen-dbus-linux`'s crate doc links items that exist only on Linux. Its change to
  `eileen-supervisor`'s `Child` is for process-wrap's `try_wait` on Unix other than Linux.
- #350, #370, #389, #405 and #291 (WP0's, as 1f6726a, a81d7d3, 9f1d27f, a148757 and dc0cbd1):
  `lint-repo`'s check 17, which holds each fuzz target to its manifest entry, its crate's
  `fuzz_entry`, its seeds and a corpus replay, and which WP10's thirteen targets pass; check 20,
  every workflow's actions pinned by hash and its token read-only, with zizmor's audit of every
  workflow in CI's `hygiene` job beside it, both over the desktop lane's `linux-desktop.yml`,
  whose changes are amendments (#83); check 21, under which a span or named event in a `-linux`
  crate's code takes a name declared in `eileen-trace`'s `names.rs`; and check 12 over
  `docs/DECISIONS.md`, whose numbers run in order but for those `xtask/tidy/decisions.toml` holds
  (D87 and D88, for #169), which the pull request that adds this file's proposed records must meet
  (Decisions to record). The owner's new targets `key_chord` (#309), `mesh_daemon_line` (#308) and
  `mesh_websocket` (#419) merged with no row in section 4.7's table, as WP10's five newer ones
  did; #205 adds the rows of WP10's.
- #422 (as 3f8d68e): `cargo xtask deps-age`, which CI's `hygiene` job runs on a pull request whose
  `Cargo.lock` differs from its base, holding back a crates.io version that is yanked or under 14
  days old but for section 4.1's security-patch rule and D93, so a WP10 pull request that adds a
  crate to the lock meets it in CI.
- Decisions D95 (#432, as e94830f) and D96 (#433, as de8b3c3), both of 2026-12-13, so a record of
  this file's takes D97 when it is published, no open pull request but #169 holding a number
  (Decisions to record). D95, an open OSINT framework with BUILD.md section 2.17 and WP14 (section
  6.15), asks nothing of WP10. D96 makes Mesh Eileen's own Rust node and Noise link: each of the
  owner's computers runs `eileen mesh serve`, started through `eileen_supervisor`, so a Linux one
  runs it under LINUX.md section 5's process model, with its keys in Eileen's data folder with
  owner-only access; D96 also plans separate amendments that remove the Node lane for `mesh/`
  (#223, above).
- #281, #286, #338 and #339 (as fa5340a, 4a7e605, 5e81214 and f02e51a) change `eileen-contracts`'
  speech, harness and bus types, none of which a `-linux` crate reads (they read `connectors`,
  `core_io`, `desktop`, `ids`, `jobs`, `machine`, `ports` and `tools`); `eileen-platform` is as
  37c42dc had it.
- #374, #396 and #406 (WP13's, as 1b75651, 790acbb and 72b569f): `eileen-shell-mac`, which serves
  `SystemMemory`, the machine id and `MachineProbe` on macOS, and which nothing calls yet. On
  Linux `eileen-shell-linux` serves the first and the last; Linux's machine id is
  `FileMachineIdentity` in `eileen-platform` (#73, D74), which `eileen-shell-linux` does not
  serve. It runs none of the conformance suites, which live in the `-linux` crates' tests until
  CS4's amendment moves them into `eileen-platform` (Decisions to record).

What `main` gained from 2026-12-18 to 2026-12-20 that concerns WP10, besides WP10's own pull
requests (above): the owner's merges after #563 (865ec46), all on 2026-12-20. None of it is
WP10's work; each item says what it changes for Linux:

- #445 (`wp2/path-probe-win`, merged as 1a3cffd): `WinPathProbe`, `PathProbe` on Windows in
  `eileen-shell-win`. It serves `full_path`, `final_path`, `link_names`, `short_path` and
  `share` by a walk that reads each reparse point instead of following it, enters a drive only
  when the drive names a local volume (an amendment of section 2.12 that WP2's record
  proposes), and answers `Unavailable` for `shortcut_target` and `handler` until the shell's COM
  thread (`paths.rs`), where `LinuxPathProbe` serves all seven. Nothing composed either probe
  then; since #641 and #657 (the next list) `eileen run` composes `WinPathProbe` on Windows,
  for the servers and the run-wide folders, and `NoProbe` elsewhere (since #457 the servers
  `LinuxPathProbe` on Linux, whose answers the runtime's `place` reads since
  `wp10/path-places-linux`).
- #566, #570, #572, #575, #576 and #578 (as 2dc64fb, 84b917b, b111dd8, 3ea6fbb, 0cfaeb0 and
  2a9241f): the dispatcher's two pipes and which shims it admits (`eileen-runtime`'s
  `dispatch`), a Windows fix in `eileen-supervisor`'s `ipc` so that a dropped connection closes
  whatever its client has not read (#572), the `eileen-mcp` bridge between the claude CLI and
  the dispatcher's pipe, the shim's connection, which asks who serves the pipe before it sends
  anything, and the core's process id in every session's MCP config for that check. All of it is
  neutral, over `eileen_supervisor::ipc`, whose Linux forms are WP10's (#456, #463). The
  dispatcher's tests run over in-memory pipes on every OS, and the shim's over a real pipe on
  Linux as on Windows (`crates/eileen-shim/tests/it/main.rs`, its `core` module under
  `cfg(any(windows, target_os = "linux"))`:
  `eileen-shim::it::core::the_shim_connects_its_session_to_the_core` passed in `logic-linux` in
  `main`'s run 50681040075 at 9c12b35). Nothing starts the dispatcher on either OS yet. One gap
  was Linux's: the MCP config gave the shim `EILEEN_SHIM_TOKEN` and `EILEEN_CORE_PID` alone
  (`crates/eileen-harness/src/session.rs`, `mcp_config`), and `ipc`'s Linux form found its
  folder only through `XDG_RUNTIME_DIR` (`ipc/linux.rs`, `runtime_dir`), which a brain's CLI
  does not hold, since its environment comes from an allowlist without it. So a brain's shim on
  Linux could not reach the dispatcher. A worker's can: the claude CLI passes its MCP servers
  the environment it has, `XDG_RUNTIME_DIR` among it (#622, `wp10/measure-cli-mcp-session`;
  Measured, and not yet verified). WP10's fix is in that Linux form, its own code under D86:
  since #624 (`wp10/ipc-runtime-dir-fallback`) the `ipc` calls fall back to the user's
  `/run/user/<euid>`, so a brain's shim finds a core in a logind session. That fallback covers
  only a session whose runtime folder is `/run/user/<euid>`, not WSLg's
  `/mnt/wslg/runtime-dir` (measured on 2026-12-20 on WSL2 Ubuntu 24.04, where
  `/run/user/1000` does not exist); for the rest `mcp_config` passes the core's folder to the
  shim since #512 (above).
- #584 (`wp2/shell-local-time`, as 562f730): Windows' zone reader,
  `eileen_shell_win::zone::local_offsets(year)`, in the shape the Linux reader already had
  (#202): the same signature and a `ZoneOffsets` of the same shape (`initial_min` and
  `changes`), each crate's own like its `ZoneError`. So the signature the Linux reader was to
  follow is settled, with no change to it. Neither reader was called then; since #634
  `eileen run` calls Windows' and converts its answer to `LocalTime`, since #756 macOS's too,
  and since #457 Linux's, `eileen_shell_linux::zone`'s reader, the same way
  (`crates/eileen-cli/src/wiring.rs`; the next list).
- #586 and #590 (`wp2/shell-tray` and `wp2/shell-hotkey`, as a2bcdb4 and f5f77d7): the tray and
  the mute hotkey on Windows, run by `WinShell::start(on_input)`, a sink of the shell's own and
  not a `ShellHost` method. The tray's mute item unmutes only when Raw Input saw a device click,
  the hotkey only when Windows says a keyboard pressed it and Raw Input saw a device hold its
  modifiers, and any other click or press is reported as `SetMute(true)`, which never unmutes
  (`eileen-shell-win`'s Invariants). That is the owner's rule for an input nothing vouches for:
  it may mute and never unmute. Linux's tray item and portal hotkey follow it with no owner
  decision since #625 (`wp10/shell-mute-inputs`), and the Linux shell component sends those
  mutes to the core's input queue since #629 (`wp10/shell-component-mute`). Since
  `wp10/portal-press-unmutes` a portal press of the hotkey unmutes too, and approve and deny stay
  voice only on Linux (Findings for other packages). Nothing calls `WinShell::start` yet:
  `eileen-cli` still gives `eileen run` the Windows shell's idle component (`wiring.rs`), and
  since #457 Linux `eileen-shell-linux`'s.
- #588 (`wp2/platform-chord`, as fc9e20b): one chord grammar, `eileen_platform::chord::Chord`,
  which the desktop server and the Windows shell read. Its doc says the Linux shell still has its
  own reader, `trigger_of_chord`, which "takes fewer spellings, each with the same meaning", so
  `ctrl+alt+enter`, `ctrl+KeyM`, `ctrl+ArrowUp` and `cmdorctrl+m` were refused on Linux. Moving
  that reader onto the grammar was WP10's alone, and #623 (`wp10/shell-chord-grammar`) did it;
  the doc in `chord.rs` and WP2's record still say the Linux shell has its own reader, and #623
  suggests their change.
- #596, #600 and #603 (`wp2/speech-transport`, `wp4/speech-process` and `wp4/speech-stub`, as
  62b2527, 0b1114a and 9ef3573): the speech process runs, on a stand-in for the voice models
  (`eileen-speech --pipe <name> --stub <file>`): the turn rules, partial transcripts, pipe and
  heartbeat are the real ones, sound opens a turn that says the file's next line, and Eileen's
  voice is a tone. The core's transport takes a connection only from the process it started
  last, by its token, its image and the speech process's job (`eileen-runtime`'s
  `speech/door.rs`). The speech process and the shim, which share the check since #600, send
  nothing until `eileen_supervisor::ipc::ServerFacts` says the server is the core's process
  running `eileen` from their own folder, which on Linux reads `SO_PEERCRED` and WP10's `Peer`
  (#463). All of it
  runs on Linux: `eileen-speech`'s source has no OS gate, and its `tests/it` `core` module and the
  runtime's `speech::tests::os` run for `cfg(any(windows, target_os = "linux"))`, which CI's
  `logic-linux` passed in `main`'s run 50681040075 at 9c12b35
  (`eileen-speech::it::core::the_speech_process_hears_and_speaks_for_the_core_that_started_it`,
  `eileen-runtime::speech::tests::os::a_real_speech_process_connects_and_is_followed_to_its_end`,
  and `eileen-supervisor::tests::ipc::linux::a_client_is_told_who_serves_it`, which #600 added to
  WP10's Linux tests). `ort` and `sherpa-onnx` stood under the crate's Windows target table alone,
  unused, until #705's engines there and `wp10/speech-engines-linux` (above), which gives Linux
  x64 `ort`; on every OS the process runs only with `--stub` so far (`cli.rs`), so the first
  live run uses the stand-in on both OSes. Point 28 (Findings for other packages) now concerns
  real recognition and Kokoro's voice, which S1-L's acceptance needs.
- #605, #606, #607 and #609 (as c42d20a, 2820f45, 5a1a72e and cae90cb): the small resolver the
  first live run uses, a reply that finishes when the user says "go on" during it, one that ends
  when its last clause has no sound, and "hey Eileen" heard as the name. They are neutral, in
  `eileen-runtime` and `eileen-core`, and change no WP10 file.
- #614 and #183 (`wp3/component-brain` and `wp4/s1-audio-commands`, as 0799a37 and 9c12b35):
  the brain in the harness component, and the audio component playing the speech process's
  sound into `AudioConfig::playback`, with duck, pause, resume and stop. Both are neutral, and
  their tests run in `logic-linux`. A brain's environment stayed `brain_base`'s, from
  Windows' list on every host, so a brain on Linux started with no `HOME` until #512
  (point 21), and `eileen-cli` still gives `eileen run` `eileen_harness::unwired()` on both OSes.
  The playback tests play into a WAV file; neither OS has a device stream yet, since `cpal`
  stays unused under `eileen-audio`'s Windows target table.
- #582 and #583 (as 6f4433c and 051b5b9): a limit on every tool's result text, and the core's
  tool list from the contracts. In `eileen-contracts` they change no type a `-linux` crate reads.
- #567 (`amend/screen-driver-handoff`, as e40e94f): decision D97, handing tasks to any model
  that can drive the screen, with BUILD.md section 2.18 and WP15. It asks nothing of WP10's
  crates, and it takes D97, so a record of this file's takes D98 when it is published
  (Decisions to record).
- #568 (`amend/research-first`, as 50fbf34): AGENTS.md's first rule is now research before
  design, recorded in the package's `docs/wp/` file, and the pull request template asks a new
  design which projects it read, what it took and where it does better. WP10's design pull
  requests follow it.

What `main` gained from 2026-12-20 to 2026-12-21 that concerns WP10, besides WP10's own pull
requests (above): the owner's merges after #183 (9c12b35), on 2026-12-20 and 2026-12-21 (UTC),
through #671 (afa0bc2); where a later merge of the owner's, through #759 (557256c9), changes an
item, the item says so. None of it is WP10's work; each item says what it changes for Linux. The
tests named run in `logic-linux` too, and passed in `main`'s run 50722164280 at 8e4ff4f4:

- #634 (`wp2/run-root`, merged as 14af8c6): `eileen run` starts the core.
  `eileen_runtime::cli::run` finds the data folder, starts tracing and the runtime, and runs the
  driver with what `eileen-cli`'s `wiring::wire(&RunArgs, &Root)` makes until Ctrl+C or a
  component's failure ends it (`crates/eileen-runtime/src/cli/run.rs`,
  `eileen-runtime::cli::run::tests::the_first_ctrl_c_asks_the_run_to_stop_and_waits_for_it_to_end`).
  On Linux `tokio::signal::ctrl_c` hears `SIGINT` alone, so the `SIGTERM` a service manager
  stops a process with ended the run with no stop of its components, until WP10's amendment
  #679 (above) had it stop at `SIGTERM` and `SIGHUP` too; off Windows the data folder fell back to
  `XDG_STATE_HOME`'s `eileen` (`cli/incident.rs`, `data_dir`) until #649 gave it
  LINUX.md's form. The wiring calls Windows' zone reader, and since #756 macOS's
  (`crates/eileen-cli/src/wiring.rs`), and gave Linux UTC, under a doc line that said
  `eileen-shell-linux` had no zone reader, untrue since #202, and since #756 said WP10 wires it
  there; since #457 it calls Linux's, `eileen_shell_linux::zone`'s reader, the same way. The
  shell in the run is the Windows crate's `IdleComponent`, which accepts toasts and does nothing
  (`wiring.rs`, `eileen-shell-win`'s `component`), and it gave Linux none; since #457 it gives
  Linux `eileen-shell-linux`'s component.
- #641 (`wp2/run-servers`, as e67c558): `eileen run` makes the hooks' loopback endpoint and the
  dispatcher's two pipes over one session registry before any component starts, with the parts
  `eileen-cli` brings (`crates/eileen-cli/src/wiring/servers.rs`): the platform's path probe, no
  origins at first (`NoOrigins`, so every call from a session Eileen started was refused; since
  the owner's #691 and #699 the harness's record of the turn or job each session is on, `Doing`)
  and the owner's pipe. The probe was `WinPathProbe` on Windows and `NoProbe` elsewhere
  (`servers.rs`), which answers `Unavailable` to every call, so on Linux every path a worker's
  tool names was `Unknown` and never allowed, whatever `LinuxPathProbe` would answer; since #457
  it is `LinuxPathProbe` on Linux, whose answers the runtime's `place` reads since
  `wp10/path-places-linux`. Since #456 the pipes answer on Linux, so a Linux run serves the
  dispatcher on its sockets in the runtime folder rather than logging `dispatcher.unserved`, as
  an OS with no pipes does, both servers over one session registry
  (`eileen-runtime::cli::run::servers::tests::os::the_servers_share_one_registry_and_a_second_owner_pipe_is_refused`,
  which makes them on Linux's sockets in a copy of the test binary with a runtime folder of its
  own), and the loopback server checks its callers through `OsCallers` over #463's Linux forms
  (`crates/eileen-runtime/src/cli/run/servers.rs:139`), a check that
  `wp10/run-hook-admission` (above) runs on Linux as the servers make it.
- #657 (`wp2/run-endpoints`, as 96ad742): `eileen run` starts the harness over the servers'
  registry in place of the idle stand-in. `eileen-cli`'s `wiring::endpoints::Endpoints`
  registers each session with the grounds the harness built and the run's own, Eileen's data
  folder and the run-wide lists, and `wiring::harness` builds the harness's configuration from
  the data folder, `eileen-shim` beside `eileen`, the `claude` that `locate_claude` finds (on
  Linux from `PATH` and `HOME`, and since `wp10/claude-locator-linux` from npm's prefix and
  nvm's folder too, `locate_env` in `crates/eileen-cli/src/wiring/harness.rs`) and the
  process's environment, since `wp10/worker-path-linux` with the toolchain folders for a coding
  job's `PATH`
  (`eileen-cli::wiring::endpoints::tests::a_session_registers_with_its_own_grounds_and_the_runs_folders`,
  `eileen-cli::it::commands::the_harness_is_configured_from_the_run_and_the_environment`). On
  Windows it reads #648's lists once at start and resolves them and the data folder through
  `WinPathProbe` (`harness.rs:155-171`); on Linux the data folder was the written full path, the
  lists were empty (`RunWide::default()`), and the registry kept the environment's names in ASCII
  upper case, so of two names that differ only in case it held the later one, until
  `wp10/path-places-linux` read Linux's lists and its final data folder through the servers' probe
  and kept the names' case (point 42).
- #648 (`wp2/run-wide-folders`, as 51ea7d6) and #653 (`amend/credential-deny-lists`, as
  8b1be7e): `eileen_runtime::paths::wide::RunWide`, the run-wide lists of section 2.12's
  `Toolchain`, `Credential` and `BrowserProfile` classes, read from the process's environment
  as Windows lays the folders out, its doc leaving "Linux's names" to WP10
  (`crates/eileen-runtime/src/paths/wide.rs:9-10`), and check 14's exemption for that file and
  its tests, which name the vendor CLIs' credential files
  (`xtask/tidy/credential-boundary.toml:24-30`). Its rules are what LINUX.md section 5's plan of
  those lists lacked, and the plan now follows them: a credential or browser folder that a
  variable moves counts both where it points and at its default; a toolchain is only a folder a
  tool keeps its packages in, where the tool keeps it now, never a root or a folder that holds
  a profile folder or a tier 3 entry (`too_wide`, `wide.rs:384-393`); and a variable that is not
  a full path lists nothing and is named. A Linux layout needed more than Linux's names: `full`
  (`wide.rs:373-376`) took a full path by Windows' grammar, so no Linux path
  passed it, `join` (`:400-403`) wrote `\`, and `KUBECONFIG` was split at `;` (`:140-141`),
  where Linux lists paths with `:`. The tests are pure and run on Linux too, over Windows' paths
  (`eileen-runtime::paths::wide::tests::a_pc_lists_its_credentials_browsers_and_toolchains_where_windows_keeps_them`).
  Point 42 asked WP2 for the layout beside that file, which check 14 already exempts, and
  `wp10/path-places-linux` built it (`paths/wide/linux.rs`).
- #652 (`amend/cli-contracts`, as c183872): section 3.1's row for `eileen-cli` names
  `contracts`, so that it can implement `SessionEndpoints`; its Linux target, `shell-linux`,
  which #457 uses since, is as it was.
- #628 (`amend/session-grounds`, as 8b541a8) and #630 (`wp3/session-grounds`, as 45e6077):
  `SessionEndpoints::open` takes the `SessionGrounds` the harness builds with the session's
  files (its working folder, its environment without the tokens, its job folders and its
  snapshot; section 3.3.8), and the harness passes them. Neutral: the grounds are the strings
  the harness already wrote, a Linux session's as well, and what places paths against them is
  the classifier's `place`, which reads a Linux session's in Linux's form since
  `wp10/path-places-linux`.
- #662 (`amend/model-list`, as 050b27e) and #664 (`wp3/model-list`, as 47e3cdf): a model alias
  is resolved when the first session naming it starts, from the CLI's own model list (the
  stream-json `initialize` reply's `resolvedModel`), with the one-turn probe for an alias the
  list does not resolve
  (`eileen-harness::component::model_ids::tests::a_name_resolves_from_the_file_of_the_installed_cli_without_a_probe`).
  Both probes start the CLI in the brain's environment: `probe_env` is built on `brain_base`
  (`crates/eileen-harness/src/session/env.rs`), so on Linux the model probe started, as the
  brain did, with `PATH` and Eileen's own variables and no `HOME`, under which the claude CLI
  keeps its sign-in, until #512 gave both the Unix list (point 21, which names the probe too).
- #670 (`wp2/jobs-debug`, as 67178bf): the run's registry of jobs prints none of its entries in
  debug output, so no session's id or job handle, on Linux a session id and a pidfd, reaches a
  log (`eileen-supervisor::tests::jobs::the_registry_prints_none_of_its_entries`).
- #671 (`wp3/session-jobs`, as afa0bc2): each Claude session's process starts in the run's
  registry of jobs under `JobKey::Session(<its ws_ id>)` (`HarnessConfig::jobs`), the key the
  hook server and the dispatcher check, and the model probes in it with no key. On Linux that
  job is the session the CLI's process leads (#106's `setsid`, #463's registry), so the shim,
  which the CLI starts in the CLI's own session (Measured, and not yet verified), is in it, and
  a process that leaves the session is not (LINUX.md section 5, under the `Jobs` registry)
  (`eileen-stub-harness::it::worker::a_sessions_process_is_in_the_runs_jobs_under_its_key_while_it_lives`).
  `eileen-cli` passed no registry then (it left `jobs` at `None`); since the owner's #674
  (`wp2/run-brain`, as fd33d65) it passes the run's, with the brain's slots and the model names
  from the core's `routing` (`crates/eileen-cli/src/wiring/harness.rs:95-106`).
- #616 and #618 (`wp1/brain-recovery` and `wp1/hud-part`, as 4eece51 and ec3e72b): the brain
  started again after it exits, with a backoff, and the screen part of a reply on the HUD's
  panel, in `eileen-core`; neither changes a WP10 file, and where nothing claims `Hud`, as on
  Linux today, the panel's part is lost (point 39). #579
  (`amend/shim-bridge-not-rmcp`, as 7558cfd) has the shim answer MCP with `eileen-mcp`'s bridge
  in place of rmcp, neutral too. #591 (`amend/mute-hotkey-direct`, as 0f2c846) registers
  Windows' hotkeys with `RegisterHotKey` on the shell thread, without the global-hotkey crate,
  which leaves the workspace; Linux's go through the portal's `GlobalShortcuts` (#107) and never
  used it. #587 (`amend/touchpad-is-physical`, as a6774cc) counts a precision touchpad's click
  as the user's on Windows, where Raw Input may name no device for it, by the device's own
  reports and the message's source: the Windows side of the device rule whose Linux form #644
  (`wp10/device-rule-linux`) proposes ("The device rule on Linux", Decisions to record).

Linux against Windows on `main` at 9c12b35 with WP10's #624, #625, #629, #623, #626 and #622
(their lines above) merged after it, on 2026-12-20, recounted from the code, with the default
endpoints of `wp10/audio-endpoints-defaults` added since: which of section
3.4's trait methods each OS answers. A method counts for an OS when the implementation
`main` has there answers something other than `PlatformError::Unavailable` where the service it
reads runs, whether or not anything composes it (nothing did then, on either OS; since #641
and #657 `eileen run` composes `WinPathProbe`, the list above). Of the 69
methods of the traits in `crates/eileen-platform/src/`, 67 are counted: `AppHost::app` only
names the app and `HudSurface::next_input` returns an `Option`, so neither can answer
`Unavailable`, and neither counts on either OS. The neutral `FileMachineIdentity`
(`eileen-platform`'s `machine.rs`; #73, D74) counts for Linux, since it is Linux's machine id
and `eileen-shell-linux` serves none of its own. `set_communications_ducking` counts for Linux as
a reasoned no-op: it answers `Ok` to an opt-out, since WirePlumber ducks nothing for Eileen's
streams, and `Unavailable` to opting back in (`eileen-audio-linux`'s `endpoints.rs`).

| Trait (methods counted) | Windows | Linux |
|---|---|---|
| `ShellHost` (8) | 2: `set_tray`, and `register_hotkey` for the mute hotkey alone, once `WinShell::start` runs (#586, #590) | 8, `LinuxShell` (#64, #107, #110, #514), whose mute hotkey and tray's mute item reach a sink as mutes (`with_inputs`, #625), a press as a `MutePress` when it may unmute (`wp10/mute-press-linux`), and whose `register_hotkey` reads #588's grammar (#623); `register_hotkey` and `watch_input` need the portal's `GlobalShortcuts`, which Ubuntu 24.04's GNOME 46 lacks, and `set_tray` a tray watcher |
| `PathProbe` (7) | 5: all but `shortcut_target` and `handler` (#445) | 7, `LinuxPathProbe` (#298, #449, #460) |
| `SystemMemory` (1) | 0 | 1, `LinuxSystemMemory` (#64) |
| `MachineIdentity` (1) | 0 | 1, `FileMachineIdentity` |
| `MachineProbe` (3) | 0: there is no type | 3, `LinuxMachineProbe` (#307) |
| `AudioEndpoints` (6) | 0 | 4: `register_audio_thread` (#90), `set_communications_ducking`, and, since `wp10/audio-endpoints-defaults`, `default_capture` and `default_render_loopback` |
| `Input` (4) | 0 | 1: `user_idle_ms` (#524) |
| `Apps` (6) | 0 | 5: all but `main_window` (#66, #528, #538) |
| `MediaSessions` (3) | 0 | 3, `LinuxMedia` (#65) |
| `RecentSources` (3) | 0 | 3, `LinuxRecent` (#66, #453, #459) |
| `SecretStore` (3), `SystemVolume` (2), `Grounding` (10), `Automation` (4), `Capture` (1), `TextInsertion` (1), `AppHost` (2), `HudSurface` (2) | 0 | 0: `SecretStore`, `Grounding` and `Automation` are the drafts #111, #94 and #112, and there is no Linux `AppHost` or `SystemVolume` type, nor an `eileen-hud-linux` crate |
| All (67) | 7 | 36 |

Linux answers every method Windows answers, and 29 more. Each trait it serves but `Input` runs
its conformance suite in CI's `logic-linux` (Acceptance records), and `Input` is tested against
a fake idle monitor (`eileen-desktop-linux::it::input`); Windows' crates run no conformance
suite, though since #626 the `PathProbe` suite's case of another host's network mount checks
the rule each stage declares (CS21), so `WinPathProbe` could keep it too; the missing-file case
still asks `NotFound`, which Windows answers as `Refused` (CS22). Two leads Windows had on
`main` at 9c12b35 closed with WP10's lines above: Linux's tray and mute hotkey send the core a
mute, as Windows' do (#586, #590), through `LinuxShell::with_inputs` (#625) and the shell
component (#629, `eileen-shell-linux`'s `component.rs`), and Linux's hotkeys read the one chord
grammar, `eileen_platform::chord` (#588), as Windows' hotkey does (#623). Only Linux's tray and
hotkey are in a live run, though: the `eileen run` of #634 gives Windows the shell crate's
`IdleComponent`, which accepts toasts and does nothing, and nothing calls `WinShell::start`
(`crates/eileen-cli/src/wiring.rs`), and since #457 it gives Linux `eileen-shell-linux`'s
component, so on the path from a tray or a hotkey to the core, Linux's component is the only one
in a run. Two leads the owner's merges in the list above gave Windows closed with #457 too: the
run's path probe, `LinuxPathProbe` from #665's `LinuxPlatform`, whose answers `place` reads since
`wp10/path-places-linux` (the path classes' lead below), and the zone reader in the run.
Where Windows leads, and what would close each, the last since the owner's merges in the list
above:

- Unmute from the tray, and from the mute hotkey on GNOME 46 and KDE Plasma.
  `WinShell::start(on_input)` unmutes when Raw Input saw a device click, or a device hold the
  hotkey's modifiers (#586, #590). On Linux the tray's item only mutes, and since
  `wp10/portal-press-unmutes` a portal press of the mute hotkey unmutes, where the desktop serves
  the portal (Findings for other packages, point 35) and gives its signals times.
- Path classes, closed on the runtime's side: `classify` takes Linux's form since
  `wp10/path-classes-linux`, on #516, and `place`, the run-wide lists and the session's own folders
  since `wp10/path-places-linux`. Until then every Linux path was `Unknown`, whatever
  `LinuxPathProbe` answered (#443, above).
- The brain's environment, closed by #512. `brain_base` took Windows' sixteen names on every host,
  so a brain on Linux had no `HOME`, under which the claude CLI keeps its sign-in (point 21); it
  now takes the Unix list where variable names keep their case. No signed-in CLI has run under
  that list yet.
- The run-wide lists, closed by `wp10/path-places-linux`. Since #657 the run reads #648's
  toolchain, credential and browser folders once at start on Windows, and it gave Linux none; it
  now reads either OS's layout through the probe the servers have (point 42).

Level: the supervisor's child trees, pipes and caller checks, built for both (Windows' Job
Objects, user-only DACL and process checks; Linux's sessions, 0700 folder, `/proc` and
sock_diag, #106, #456, #463, the folder falling back to `/run/user/<euid>` since #624); the
dispatcher, the shim, `eileen-mcp`, the speech process on its stand-in and the audio
component's playback, neutral code whose tests run on both, and since #634, #641 and #657
`eileen run` itself, which starts the core, makes the hooks endpoint and the dispatcher on each
OS's pipes and starts the harness over their registry (its tests run in `logic-linux`, the list
above), and since the owner's #701 the speech process; the real microphone and speakers in a
normal run, Windows' since the owner's #889 and Linux's since `wp10/run-speakers-linux` and
`wp10/run-microphone-linux`, which the speech process listens to on its real engines since the
owner's #1005, once `eileen-speech setup` has fetched the models (`cpal` is declared under a
Windows target table alone; since the owner's #724 Windows' microphone, speakers and loopback are
built on `cpal`, and since `wp10/audio-linux-host` Linux's are on Eileen's own client of the audio
server; both OSes open the one ONNX Runtime by its path since #888); and the eight
traits neither serves, in the table's last row. The shell in the run is no longer level:
`eileen-cli` gives Windows the shell crate's idle component, which drops toasts, and Linux
`eileen-shell-linux`'s component (#457), whose mutes #629 added, so only Linux's run has a live
tray and hotkey.

Open on 2026-12-18, as GitHub lists them that day, with what each waits for and whose call it is.
None has a review yet. Since #258 a pull request into `main` merges through Mergify's queue, which
tests it on top of `main`, so it need not be up to date with `main`, only free of conflicts with
it: those below that conflict with `main` need `main` merged in first. D91 gives the owner's
review time to WP12 first. Of the pull requests the list of 2026-12-13 named, #196, #198, #200,
#202 and #203 have merged (their lines above), #201 closed on 2026-12-13 for #307, and
Dependabot's #166 and #207 on 2026-12-16; #290, opened since, closed on 2026-12-17 for #456;
#460 (`wp10/path-probe-handler`), opened since, merged on 2026-12-17 as 55ed3fa (its line
above), as #508 (`wp10/steady-timing-tests`) did on 2026-12-18 as 37c1f94, the day it opened;
and #510 (`wp10/largest-process-tie`), #511 (`wp10/identity-suite`), #513
(`wp10/secret-store-suite`) and #514 (`wp10/shell-physical-activity`), opened on 2026-12-18 from
`main` at 37c1f94, merged that day too, and after them, in this order, #515
(`wp10/neutral-crate-findings`), #524 (`wp10/desktop-input-idle`), #527
(`wp10/audio-endpoints-suite`), #528 (`wp10/apps-launch-systemd`), #522
(`wp10/audio-server-proposal`), #526 (`wp10/record-harness-findings`) and #531
(`wp10/steady-display-test`), each opened that day, the last as 31dca73; and #536
(`wp10/apps-suite-unit-stage`) and #538 (`wp10/open-with-systemd`), opened that day after #531
merged, merged after it in that order (their lines above).

- WP10's own, not in the merge queue:
  - #457 (`wp10/cli-wire-shell-linux`, a draft then, merged since, its line above): the amendment
    that wires the shell component, the zone reader and the path probe into `eileen run` on Linux,
    on one `LinuxPlatform`'s bridge, in WP2's `eileen-cli` (`wiring.rs`'s `platform`,
    `platform_components` and `local_time`, `servers.rs`'s probe, the crate's Linux target
    table) and one line of WP0's root manifest. It took in #634's `run`, the component's mutes
    (#629), the platform (#665), `follow_hud` (#661), and the owner's #674, #701 and #729, which
    changed the same wiring.
  - #94 (`wp10/desktop-grounding`, draft, into `main`) and #112 (`wp10/desktop-automation`, draft,
    into #94's branch): `Grounding` and `Automation` on the AT-SPI2 client. Both came onto `main`
    and zbus 6.5.0 on 2026-12-17: #94 merged `main` at 2b764a1 and moved its own code to zbus 6
    (head 7bef753), and #112 took that head and did the same (head 613eca4), free of conflicts
    with it. #94 then merged `main` at defe70c7, keeping #524's `LinuxInput` alongside
    `Grounding` in the crate's `src/lib.rs` and both suites in `tests/it/main.rs`, and again at
    70644508 (#644), 9fad1925 and 7d71866d, where only this record's Progress list conflicted, and
    on 2026-12-22 at 17307a7c, keeping #805's hidden-text rule and its tests beside its own reads,
    and at c3f4623b, 8b2c9df6, 817c21e9, ad779769, 6466ed8b,
    ba034651 and 86e178f2. Each was a draft then for the two
    `lint-repo` check 14 problems of #94's test, which started a copy of the test binary with `Command::new`
    (`tests/it/grounding/processes.rs`). That test starts it through `eileen_supervisor::spawn`
    now, so #94 waits for nothing, and #112 retargets to `main` once #94 merges.
  - #111 (`wp10/shell-secret-service`, draft, into `main`, which it conflicts with in LINUX.md):
    WP10's proposal, `SecretStore` over the Secret Service with a client of Eileen's own, on zbus
    6 since 2026-12-17: it merged `main` at 6abe75b, moved its client and fake to zbus 6 in
    df204b7, and merged `main` again at 55ed3fa and, on 2026-12-18, at 356225a, after #513, and
    added the `SecretStore` suite's Linux stage
    (`eileen-shell-linux::it::conformance::secret_store::linux`), on `LinuxSecretStore` over the
    store's fake Secret Service (head fc85d7f, whose CI run 50292809262 passed). Three choices in
    it are the owner's: the `plain` session, never prompting, and keyring's attributes for the
    items (the SecretStore record below).
  - #116 (`wp10/platform-deadlines-linux`, ready, into the owner's #77): `LinuxApps`,
    `LinuxRecent` and the Windows stubs moved to #77's signatures, which give the file reads the
    caller's `Deadline`. The owner's #77 (`wp0/platform-file-deadlines`, into `main`, which it
    conflicts with) changes those signatures in `eileen-platform`, as BUILD.md section 3.4 says
    since #76; when the two merge is the owner's call.
- WP10's amendments, each the owner's to review (AGENTS.md rule 8):
  - #264 (`wp10/ci-ubuntu-2404`, ready, into `main`, free of conflicts with it): section 4.6,
    with 4.7 and 4b.3: `ci.yml`'s `logic-linux` names `ubuntu-26.04`, and a new job,
    `logic-linux-2404`, runs the same tests and doc tests on `ubuntu-24.04`, for acceptance 1's
    both images at one head. Its CI runs 49064588381 at 774cf80 (2026-12-13), 50117894911 at
    727bb18 and 50169465311 at 143dfdc (both 2026-12-17), and 50316385825 at its head, fb50168,
    which merges `main` at 31dca73 (2026-12-18), passed, `logic-linux-2404` among their jobs.
  - #205 (`wp10/tzif-fuzz-row`, a draft then, merged since, its line above): section 4.7's
    rows, and section 6.12's Owns list and acceptance 4, for WP10's five newer Linux fuzz
    targets, `linux_tzif`, `thumbnail_text`, `linux_uevent`, `linux_proc_stat` and
    `linux_sock_diag`, all on `main` since #486, with their lines in `fuzz/AGENTS.md`,
    `fuzz/Cargo.toml` and `.github/CODEOWNERS`; it retargeted to `main` once #202 merged.
  - #204 (`wp10/zbus-6-pin`, a draft then, merged since, its line above): section 4.1's zbus
    6.5.0 pin and comment, and the `zbus::Executor::spawn` ban, which named a type zbus 6 no
    longer has, moved to `zbus::Connection::spawn` in the three `clippy.toml` files; it was
    stacked on #203 until #203 merged.
  - #197 (`wp10/idle-io-priority`, ready then, merged since, its line above): section 4.1
    with `libc` 0.2.190 in the root manifest, so that a `ClaudeSession` child on Linux runs in
    the idle I/O class (`ioprio_set` before exec in `eileen-supervisor`), part of the
    supervisor's Still open point below.
  - #113 (`wp10/private-bus-spawn-route`, a draft then, merged since, its line above): section
    3.1 lets `eileen-dbus-linux` depend on `eileen-supervisor` under its `private-bus` feature, so
    the private test bus may start `dbus-daemon` through `eileen_supervisor::spawn`. A WP10 pull
    request, not yet opened, then clears the two check 14 problems at
    `crates/eileen-dbus-linux/src/testing.rs`; #94's two took the same route (its line above).
  - #512 (`wp10/brain-env-unix`, ready then, merged since, its line above): section 2.12
    and WP3's `eileen-harness`, a constructed allowlist per host for a session with no shell, so
    that a brain on Linux gets `HOME`, under which the claude CLI keeps its sign-in (Findings for
    other packages, point 21).
  - #516 (`wp10/path-rules-linux`, ready then, merged since, its line above): sections
    2.12 and 3.4 and WP0's `eileen-platform`, `PathForm`, the two rules of form in
    Windows' form and in Linux's (an absolute path from `/` with no NUL, allow-listed outside
    `/sys`, `/dev` and all of `/proc` but a process's own folder), with `PathForm::NATIVE` the
    target OS's, while `path_fully_qualified`, `path_allow_listed` and `FakePathProbe::default()`
    keep Windows' form on every OS; the first of the two ways the finding from #211 names (Findings
    for other packages), with its choices in its description. It leaves WP2's `place` and
    `classify` as they are.
  - #521 (`wp10/amend-desktop-apps-linux`, ready, into `main`, free of conflicts with it):
    section 3.1's answer to which crate serves the desktop process's `Apps` on
    Linux, text only: of its options A, B and C it recommends C, `eileen-desktop` taking
    `eileen-apps-linux` under its Linux target table as `eileen-apps` does, with `main_window`
    from `eileen-desktop-linux` through a wrapper over any `Apps`, and the note naming `bounded`
    and `keyfile` in `eileen-dbus-linux`. It builds on `main` at 31dca73 (head bc21bf6, whose CI
    run 50319040511 passed).
- The owner's and Dependabot's that touch WP10's files or plans:
  - The owner's #445 (`wp2/path-probe-win`, merged on 2026-12-20 as 1a3cffd2): `PathProbe` on
    Windows in `eileen-shell-win`, paths read for classification through a link walk. The trait in
    `eileen-platform`'s `paths.rs` is as #211 left it. It also enters a drive only when the drive
    names a local volume, which WP2's record proposes for an amendment of section 2.12
    (`docs/wp/WP2-runtime.md`, under its path probe); what Linux refuses by mount instead is in
    LINUX.md section 5, under `share`, beside each method's answer on both OSes (CS21, CS22 and
    point 37 of Findings for other packages).
  - The owner's #119 (`wp11/gaze-proposal`, draft, into `main`) proposes `docs/GAZE.md`, and
    WP10's #120 (`wp10/gaze-webcam`, ready, into #119) folds a webcam route into it, crediting
    Aaron's prototype. Both change only `docs/GAZE.md`; BUILD.md section 6.13's amendment (#218)
    leaves the number WP11 to #119's proposal. What becomes of them is the owner's call.
  - The owner's #144 (`amend/linux-desktop-toolchain`, draft, into `main`) amends WP10's
    `linux-desktop.yml`: the lane's `session` job gets the step `ci.yml`'s `logic-linux` has,
    which keeps only the pinned toolchain before rust-cache so that the cache key does not follow
    the runner image; xtask's workflow tests lose their one exception,
    `WITHOUT_THE_TOOLCHAIN_STEP`, and `ci.yml`'s `prune-caches` comment and WP0's record follow.
    Its checks, the lane's own `session` run 46556717880 among them, passed at ba91965
    (2026-12-01). It asks for WP10's review, which is written and not posted. Meanwhile the
    lane's rust-cache step finds no build cache in its scheduled runs on `main`, the last
    50271827834 of 2026-12-18, at 37c1f94.
  - Dependabot closed its #166 and #207 on 2026-12-16 ("updatable in another way", "Superseded by
    #447"). Its #446 (`dependabot/github_actions/actions-minor-and-patch-af8979be28`, ready, into
    `main`, opened on 2026-12-16) moves `taiki-e/install-action` from 2.87.29 to 2.90.12 and
    `zizmorcore/zizmor-action` from 0.7.1 to 0.9.2, in `ci.yml` and in the desktop lane's
    `linux-desktop.yml`, whose change is an amendment (#83), so the owner's to take; and its #447
    (`dependabot/cargo/cargo-minor-and-patch-496a3cfe6c`, ready, into `main`, opened on
    2026-12-16), a group of 12 updates, moves zbus from 6.5.0 to 6.6.0 and tokio from 1.53.3 to
    1.54.1 among them, past the root manifest's `=6.5.0` pin of zbus and section 4.1's tokio
    1.53.3, so it is the owner's call too.

Planned, not yet opened:

- What decision D86 gives WP10, in BUILD.md section 6.4's W1 order, now that #456 and #463 put the
  Linux forms of `eileen-supervisor`'s `ipc` module on `main` (items 3 and 4, on the types of
  #213, #438 and #439) and #486 the fuzz targets of their two parsers:
  - the rest of the `ipc` work on Linux: the one `getsockopt` of `SO_PEERPIDFD` in the
    supervisor's `ffi` module, with the `libc` that BUILD.md section 4.1 pins since #197
    (`wp10/idle-io-priority`), unless a rustix release that wraps it comes first (until then
    `Peer` opens `/proc/<pid>` by `SO_PEERCRED`'s process id and checks the start time, which
    leaves a window from the client's connect to the accept, plus a clock tick); the token files
    of `run/` under `$XDG_RUNTIME_DIR/eileen/run/`, which the runtime makes, the rest of `run/`
    staying under the data folder (point 29 of Findings for other packages); and L1's measurement
    of `tcp_client_pid`'s walk. The fuzz targets' rows are in section 4.7's
    table since #205 (above);
  - `PathProbe` in `eileen-shell-linux` (BUILD.md section 3.4, item 5), on the trait and fake that
    #211 put on `main`, as LINUX.md section 5 plans it: #298 built `full_path`, `final_path`,
    `link_names`, `short_path` and `share` as `LinuxPathProbe`, which applies Linux's form where
    `path_fully_qualified` and `path_allow_listed`, Windows' form on every OS, pass no Linux
    path; `PathForm::Linux` (`wp10/path-rules-linux`) holds Linux's (Findings for other
    packages), and #449
    `shortcut_target`, with the desktop-entry parser moved into `eileen-dbus-linux`, and
    `wp10/path-probe-handler` (#460, above) `handler`, whose reader of shared-mime-info's
    database has `linux_mime_database` (`wp10/fuzz-mime-desktop-target`), and whose reader of
    `mimeapps.list` has `linux_mimeapps` (`wp10/fuzz-mimeapps`).
    Since `wp10/cli-wire-shell-linux` (above) the run's servers have the probe, and the runtime's
    `place` reads its answers since `wp10/path-places-linux` (D86).
- `PrivateBus` starting its `dbus-daemon` through `eileen_supervisor::spawn`, which BUILD.md
  section 3.1 allows since #113 (above), with tests that the daemon dies on drop and on panic.
- The rest of PL7, an amendment to WP0's `eileen-stdx`: `spawn_named` states Linux's 15-byte
  limit and checks it, and its test's thread gets a name that fits.
- The cgroup scope of LINUX.md section 5, which kills what outlives a supervised child in a
  crash or is no longer below it, and sets a Claude session's CPU weight. A cancel ends the
  command a worker runs without it (`wp10/supervisor-tree-kill`), though the claude CLI starts
  each in a session of its own (point 44, `wp10/measure-cli-bash-session`); what a finished
  command left in the background, and what runs when the CLI exits by itself, run on until the
  scope. It also gives each `Jobs`
  entry its scope: the job memory limit and `memory_limit_hit`. No caller check reads it, since
  `wp10/jobs-by-parents-walk` places a caller by its parents, and it does not hold a process that
  leaves on purpose: a same-user process moves itself out of a user scope with one write to a
  `cgroup.procs` under `user@<uid>.service`, which belongs to the user (measured on Ubuntu 24.04).
  What a process outside the job starts for a member stays the "outside every Eileen job" risk on
  Linux until v0.2's sandbox, with or without the scope. The proposed record "On Linux, a caller's
  job is the one its proven parents reach, with the core as subreaper" (Decisions to record) would
  also end what a finished command left at the run's stop, leaving the scope what a crash leaves,
  the memory limit and the CPU weight.
- For jobs by proven parents, the rest of that record's choice 4: at the run's stop, ending the
  tree of each child the core adopted, which `wp10/run-adopts-orphans`' reaper leaves running.
- Idle I/O priority for builds, an amendment to WP0's build guard, beside #197's for Claude
  sessions.
- `TextInsertion` on the AT-SPI2 client, then synthetic input and capture through the portals
  (`Input`'s idle time is `wp10/desktop-input-idle`'s, above).
- Reading `zTXt` too, for thumbnails written through Qt (Surprises), which needs an inflater
  that BUILD.md 4.1 pins, such as `miniz_oxide`, which the lockfile has only under `image`'s
  `png`.

Pull request #26 was one large change, 5,192 lines in 56 files, more than BUILD.md section 6.1's
small pull requests allow. Since then each pull request has one purpose, and a plan change ships
as an amendment before the code that needs it, as pull request #22 did for `wp0/base-crates`. A
branch that needs an unmerged pull request sits on its head. Through 2026-10-25, when the pull
request below it merged, the branch moved with `git rebase --onto origin/main <old parent>`. Now
a branch is kept current by merging `main` in, as AGENTS.md asks, never by rebasing a branch that
is already pushed, and a branch built on a pull request that merged merges `main` in and then
builds on `main`. Since #258 (2026-12-13) pull requests merge through Mergify's queue, which
tests each on top of `main`, so a branch no longer has to be up to date with `main` to merge,
only free of conflicts with it.

The D-Bus work was first built as one branch per backend on `Ubuntu-Compatible-L1` (5559c92 and
92191c8, offered as #29). A critic of the six backends found the same helpers written several
times, with different deadlines, so they moved into one crate, `eileen-dbus-linux`: `DbusError`
and its mappings, the buses with a method timeout, name owners and their signals, the
signal-stream conventions, the portal `Request` client, and a private bus for tests behind its
`private-bus` feature. Each backend was then ported onto it as a stack of small pull requests,
reviewed and fixed. Stacks in the same crate edit the same `lib.rs`, so each crate's stacks merge
as one chain, in the critic's order: session, notifications, then power in `eileen-shell-linux`;
open, recent, then MPRIS in `eileen-apps-linux`. The two chains do not touch each other's files.
They merged on 2026-10-22. The repository squash-merges, and GitHub's "Update branch" cannot
replay a stacked branch whose lower commits a squash replaced, so after each merge the next
branch was rebased onto `main` with `git rebase --onto origin/main <old parent>`, its tree checked
against the tested one, and pushed with `--force-with-lease`.

The follow-ups after the chains merged as #55 to #57, and the trait implementations' own (#64 to
#66, #68 and #84) since, and the L2 pull requests' (#87, #90, #107, #110); #118 finished SU5,
#122, #123 and #124 fixed what this list named for the tray, RealtimeKit and MPRIS on
2026-10-27, and #199 what it named for the GlobalShortcuts holder, a portal that restarts and
the user's later changes, on 2026-12-13. Still open:

- The callers' deadlines for the file reads and writes, under the file-deadline record below.
  WP0 chose both a deadline parameter and a named helper thread: BUILD.md section 3.4 says so
  since #76, and the owner's #77 (open) changes the signatures. On `main`, `LinuxApps::index` and
  `LinuxRecent::recent` (and `thumbnail`, since #459) read on a named thread
  within `DEFAULT_DEADLINE` (`bounded`, #66, in `eileen-dbus-linux` since #298; `LinuxRecent`
  one read of each kind at a time, through `bounded::OneRead`), and
  `set_run_at_sign_in` writes on the caller's thread with no bound. #116 (into #77) moves the
  adapters to the caller's deadline; once both merge, which is the owner's call,
  `set_run_at_sign_in` takes the deadline and still writes on the caller's thread, and moves to
  a named helper thread, abandoned past the deadline. `open_url` and `open_uri` take no deadline
  in the trait and keep `DEFAULT_DEADLINE`. `bounded::OneRead` (#307, moved from
  `eileen-shell-linux` into `eileen-dbus-linux` by #485) runs one read of a
  kind at a time in place of a pool, for the machine's facts, the load's power read, the
  watches' first display counts and `LinuxRecent`'s three reads; the opener's checks have a cap
  of their own since #499, four threads (the #66 point below).
- `MachineProbe` (#307, `wp10/machine-displays`): `watch`'s `Displays` comes from the kernel's
  uevents, so it does not see a monitor turned on or off in the display settings, which changes
  no connector's status and which only the compositor announces (GNOME's `MonitorsChanged` on
  `org.gnome.Mutter.DisplayConfig`, the route not taken, Decisions to record), nor any change
  inside a network namespace of its own (most containers, a Flatpak without network access),
  where the socket opens and hears nothing; each watch keeps a reader thread for its life; the
  desktop lane cannot plug a monitor in, so a real hotplug is untested there; given a bridge,
  `facts` and `load` take battery saver from the profiles daemon that runs
  (`wp10/machine-saver-facts`), so with none running they read sysfs, which does not see a
  program's hold, while `watch` keeps the last state the stopped daemon gave; `load` asks the
  daemon again every 30 s rather than take the state a running `watch` keeps, and a daemon that
  hangs costs each call half its deadline; their power source still comes from sysfs, which does
  not count a UPS, while `watch` follows `UPower`'s `OnBattery`, which covers a discharging one,
  so the facts read after its `PowerSource` still say mains power; `watch`'s power changes end
  with its system-bus connection and nothing starts them
  again; a read past its deadline keeps its thread until it returns, at most one for the facts
  and one for the load's power files, however the calls overlap, one for the first display
  count, and one for each watch's later counts, which the watch gives up at `DEFAULT_DEADLINE`
  and logs, starting no other until it returns; `watch` waits at most twice `DEFAULT_DEADLINE`,
  the first count's and the bus's; `load` reads within `DEFAULT_DEADLINE`, since the trait gives
  it none; the composition root on
  Linux must give the probe a bridge, or `watch` is `Unavailable`, which
  `LinuxPlatform::machine_probe` does (`wp10/shell-linux-platform`) and nothing calls yet; Intel's
  integrated GPU and NPU report no memory in sysfs, so the owner's shape reads 0 MB for both
  where Windows gives the fixture's figures (`tests/it/fixture_shapes.rs`); and timing the facts
  on a real Ubuntu desktop.
- `PathProbe` (#298, #449, `wp10/path-probe-handler`): the MIME database's reading (the
  `globs2`, `aliases` and `subclasses` lines, `fnmatch`'s globs) and `shortcut_target`'s reading
  of an entry have the fuzz targets `linux_mime_database` and `linux_desktop_target`
  (`wp10/fuzz-mime-desktop-target`), and the `mimeapps.list` files' `linux_mimeapps`
  (`wp10/fuzz-mimeapps`), with their BUILD.md 4.7 rows and `.github/CODEOWNERS` corpus lines
  since #205 (Findings for other packages); the order `handler` takes those files in, and its
  two readings of their associations, are tested over fixture folders, not fuzzed;
  the cap on the threads hung walks keep
  (eight, and one for each hung mount: `wp10/path-probe-thread-cap`) is shown over held reads and
  a mount table that is a FIFO, not over a hung NFS or FUSE mount, and no test tells a link's read
  in its mount's turn from the lookup before it, which waits on the same mount; a hang in crossing
  into a mount is charged to the parent mount, `/` most often, and the one such crossing known to
  wait, into an `autofs` mount point, is refused by the mount table before the open, shown over a
  recorded `mountinfo` line, not a real automount; what one read at a time on each mount costs a
  burst of walks on a cold local disk is not measured; the probe reaches the runtime's servers in
  place of the `NoProbe` that answers `Unavailable` (`wp10/cli-wire-shell-linux`), and the runtime
  reads its answers since `wp10/path-classes-linux` and `wp10/path-places-linux`, by the proposed
  record "The runtime's path classes on Linux" (Decisions to record), whose cases for the suite, on
  the facts of this probe they lean on, are still to add; a real FUSE mount, an
  automount point and a network mount are tested only as recorded `mountinfo` lines; and two
  points stay inferred: that `fusermount3` sets `user_id` to its caller's id, and that the claude
  CLI's file tools read `..` by name.
- From `wp10/path-probe-desktop-entries`: GLib reads the last of a key or group written twice
  (Surprises), and the app index (`eileen-apps-linux`'s `interpret`) the first, so an entry with
  two `Exec` lines is indexed with the one GLib does not run; `shortcut_target` refuses such an
  entry. The moved parser now trims only the blanks GLib's `KeyFile` trims (ASCII whitespace but
  the vertical tab), where it trimmed any Unicode space, so the app index changes too: a file
  with a key that starts or ends with another space (U+00A0, U+2003, a vertical tab), which GLib
  reads as another key, is malformed and skipped, and a value keeps such a space at its start.
  `interpret`'s own `trim` of `Type`, the flags and `TryExec` still drops any Unicode space,
  where GLib does not, so the index can list an entry GLib reads with another `Type`.
- From `wp10/path-probe-handler`: the folders and `PATH` are the core's own environment's at
  `LinuxPathProbe::system`, so a core started outside the login session reads the default
  folders; GLib's associations come from each data folder's `mimeinfo.cache`, so a desktop
  entry installed without `update-desktop-database` is no association for it or the probe; an
  extension whose possible types open differently (`.ts`) is `Refused`, which the classifier
  takes as `Unknown`; and each call reads the whole `globs2` again, about 45 ms a call on this
  machine's 1243 lines with the walks, where a cache keyed by the files' change times would
  read it once.
- From `wp10/path-classes-linux`: the classes over a second mount and over a FUSE mount are tested
  on real files with recorded `mountinfo` lines, and a mount that folds case on data alone, since
  no test can make one without privilege; on an ext4 folder with casefolding, which compares names
  by their Unicode normal form too [inferred], a tier 3 folder spelled in another normal form is
  not tier 3 but `Elsewhere`, asked, or the job's own class, not asked, when the job folder holds
  it; a short name that `fsutil` set by hand, with no `~` and digits at its end, is not known for
  one, nor is a job folder that is itself a tier 3 folder under its short name; and Linux's
  invariants in the `windows_path` fuzz target have run over its corpus and the tables' names, not
  in a fuzz run.
- From `wp10/path-places-linux`: `eileen-cli` still names Eileen's data folder alone, so
  `$XDG_RUNTIME_DIR/eileen` and the machine root `$XDG_STATE_HOME/eileen` are `Elsewhere`, which the
  core does not pass, and not `EileenData`; the Windows user's folders under WSL
  (`/mnt/c/Users/<name>`) are `Elsewhere` too, since nothing in Linux's environment names that
  user; npm reads `npm_config_prefix` in lower case as well [inferred], and only
  `NPM_CONFIG_PREFIX` is read, so a prefix set that way is asked about; on WSLg and an ostree
  system every existing file of a job has a second name that is `Elsewhere` (point 10), so a
  worker's `Read` or `Edit` of one is refused there, and a `Write` of a new file passes; a desktop
  entry that opens a URL or runs a bare program name has that text placed as a name in the entry's
  folder (point 11); and Windows still registers a job folder behind a junction as written, where
  the proposed record's choice 5 would register its final path on both. Two more are to close
  before a job's folder can be the user's own, such as a repository, which S1's never is. The
  claude CLI opens a path's Unicode NFC form (read in the published code of 2.1.80 and 2.1.112),
  and `place` judges the name as written: a decomposed name (`e` and U+0301) that does not exist
  is a missing file of the job's, while the CLI opens the composed one, which there may be a link
  leading out, so a Linux path not in NFC is to be `Unknown` or its NFC form one more spelling.
  And `Endpoints::open` (`eileen-cli`'s `wiring/endpoints.rs`) reads each job folder outside
  Eileen's data folder on the thread that calls it, up to 500 ms each, which the harness does
  inside its async session start, so that call is to move to the blocking pool.
- `SecretStore`, which waits for the owner's answer on #111 (the SecretStore record below).
- `lint-repo` check 14 for tests that start a process: the private bus's `dbus-daemon` in
  `crates/eileen-dbus-linux/src/testing.rs` (the 2 problems `main` reports) is to start through
  `eileen_supervisor::spawn`, as #94's copy of its test binary does. BUILD.md section 3.1 allows the
  private bus that dependency since #113; the code is not written yet (Planned, above).
- The GlobalShortcuts holder (#107, #199, `wp10/shortcuts-backend-restart`): section 3's
  fallback on Ubuntu 24.04 (GNOME custom shortcuts that run `eileen ctl`); a restart of a
  portal backend other than GNOME's or KDE's that serves GlobalShortcuts, such as Hyprland's,
  which the holder does not see, since it follows only those two backends' names beside
  `org.freedesktop.portal.Desktop`; a check of a backend's restart on a real desktop, where the
  new session's call is to start a backend that has gone again (read in the sources), and of a
  portal's crash there, which the holder's own call is to end (`wp10/shortcuts-portal-returns`; on
  the private bus a stand-in program is started for the portal's name). Its waits are chosen, not
  measured.
- Physical activity (`wp10/shell-physical-activity`): no source is chosen for a desktop without
  GNOME's idle monitor, KDE Plasma's, a wlroots compositor's or weston's, where `watch_input`
  reports the dictation key alone; on Ubuntu 24.04's GNOME 46, whose idle monitor is there,
  `watch_input` is `Unavailable` for want of `GlobalShortcuts`, so no activity comes either; the
  500 ms pause is chosen, not measured against BUILD.md section 2.6's idle times (5 s before a
  lease is taken without asking, 2 s before a window comes forward), which an idle time read
  from the activity overstates by up to a pause; Mutter counts virtual devices' input as
  activity (Findings for other packages); and a check against a real GNOME desktop waits for the
  attended Linux desktop scenarios (LINUX.md section 6).
- The tray (#110, #122, `wp10/tray-watcher-retry`): the half second after which a registration
  counts as stalled and the retry waits are chosen, not measured: how long GNOME's
  `AppIndicator` extension takes to answer `RegisterStatusNotifierItem` at sign-in, and how
  often it turns an item down, wait for a desktop with a tray watcher, which the desktop lane's
  session lacks; and a watcher that never answers still holds each registration for the
  connection's 5 s method timeout, before the next wait begins (`host.rs`'s tray section and
  Traps).
- For the owner, from #107 and #110: a hotkey's press and a tray choice carry no device on Linux
  (any program on the session bus can send dbusmenu an `Event`), so they cannot meet BUILD.md
  sections 2.5 and 2.9's rule for approve, deny and unmute; and `ShellHost` has no way to return
  a press or a tray click to the core on any OS (section 3.4). Muting needs no proof, so since
  `wp10/shell-mute-inputs` `LinuxShell::with_inputs` turns the mute hotkey and the tray's mute
  item into `SetMute(true)`, as the owner's `WinShell::start(on_input)` does, which since
  `wp10/shell-component-mute` the shell component sends, and since `wp10/portal-press-unmutes`
  the mute hotkey's press unmutes too, as "The device rule on Linux" (Decisions to record) has
  it. Approve and deny have no hotkey or tray choice on Linux, so what stays open is `ShellHost`.
- The shell component (`wp10/shell-linux-component`): `eileen-cli` gives it the platform's
  config with `follow_hud` set (`wp10/cli-wire-shell-linux`), so it shares the process's one
  D-Bus bridge and its tray shows the core's mute; it asks for
  the session bus once, at start, so a bus that comes up later waits for the next run; it reads
  the server's capabilities for every toast, as `LinuxShell::toast` does; a toast that finds
  its queue of 16 full, while a server holds each toast to its deadline, is dropped unlogged; it
  does not register the mute hotkey again once the desktop has taken it, so a shortcuts session the
  portal closes, or a portal that goes soon after each bind until the holder opens no more, leaves
  the hotkey off until the next run, each later try of a hotkey no portal
  answered for can hold the toasts for a deadline (`wp10/shortcuts-portal-returns`), while the log
  says which of the hotkey and the tray are there ([shell-mute-lines.md](WP10-linux/shell-mute-lines.md));
  and its tray's icon would keep the microphone-on state shown at start without `follow_hud`, which has
  it claim `Hud` in place of a HUD (`wp10/shell-follows-mute`, point 34), and a Linux HUD, once
  wired, takes that claim back.
- The AT-SPI2 client (#87): the first reads of a just-launched app get 800 ms where libatspi
  allows up to 15 s (the AT-SPI2 record below). Its connect ends within `call_timeout` since
  `wp10/bus-connect-bound`, its handshake and `Hello` included.
- `Grounding` (#94): monitors, points, presentation state, microphone use and change events are
  `Unavailable`, and so is the clipboard, for a selection the `Text` interface does not give. A
  password field without the role `password text` is not known as one while it is empty, while its
  user shows its text, or where its app does not say what it displays (Qt before 6.5); and the rule
  has met the fakes alone, not a libadwaita password row on a real accessibility bus.
- The idle time (`wp10/desktop-input-idle`): `LinuxInput::user_idle_ms` reads GNOME's idle
  monitor alone, so it is `Unavailable` on KDE Plasma, wlroots compositors and weston, the
  desktop lane's session among them, where only CI's fake on the private bus checks it; Mutter
  counts input from virtual devices (libei, the RemoteDesktop portal, uinput), so once Eileen
  sends input its own resets the idle time, against the trait's "synthetic input does not reset
  it", whose "from Raw Input" is Windows' source (`wp10/shell-physical-activity`'s point in
  Findings for other packages); whether GNOME 50 lets any caller on the session bus call
  `GetIdletime` (GNOME Shell keeps some of its own interfaces to the callers it allows) is to be
  measured on a GNOME desktop; and nothing calls it until WP5's composition.
- RealtimeKit (#90, #123, #198, `wp10/rtkit-revert-policy`): a ticket's revert reads the thread
  just before its call, so a change between that read and rtkit's act is still undone, as is one
  to `SCHED_RR` or `SCHED_FIFO` at the granted priority between a grant and the read of the policy
  just after it (`wp10/rtkit-fifo-revert`), which the revert takes as the grant's, or, when that
  read failed, one made at any time before the revert's read; and the
  revert of a real-time thread asks for the nice level it had at registration, so a level set
  while it was real-time is not kept, since that revert would need `MinNiceLevel` again; and a
  real-time thread that something else takes off real-time at a negative nice level (another
  library's `MakeThreadHighPriority(thread, -5)`, say) is left there, and rtkit 0.14, which keeps
  any thread at a negative nice level, keeps the ticket's grant, so a resume after a suspend makes
  it real-time again with no ticket: no rtkit call forgets it without setting its nice level; and,
  for a thread registered by its id (`wp10/audio-thread-by-id`), a ticket kept past its thread's end
  cannot tell a new thread that has the same id and runs just as the promotion left the old one,
  as one registered in its turn does, and would revert it: the kernel gives ids in order, so they
  would have to come round while the old ticket lives, and the thread's start time (field 22 of
  its `stat`) would tell them apart. Its
  `AudioEndpoints` suite (`wp10/audio-endpoints-suite`) runs against the fake rtkit alone: the
  desktop lane's `APT_PACKAGES` (`.github/workflows/linux-desktop.yml`) hold no `rtkit`, so a stage
  against the real daemon waits for an amendment of WP0's `.github/` that adds it, by #83's route.
- The supervisor (#106, #115, #118, `wp10/supervisor-tree-kill`): the cgroup scope (Planned
  above), without which a cancel of a Claude session leaves what a finished Bash command had
  started in the background, whose parent has exited, and the CLI's own exit leaves a command
  that runs, since the CLI starts each in a session of its own (point 44). A Claude session runs in
  the idle I/O class (#197, `wp10/idle-io-priority`), but builds under `cargo xtask` do not: WP0's
  build guard (#108) could run cargo through `ionice -c 3` beside `nice -n 10`, skipped where
  `ionice` is absent, with a test in xtask's style, an amendment (Planned above; LINUX.md section
  5).
- The `ipc` module on Linux (`wp10/ipc-linux-pipes`, `wp10/ipc-linux-callers`): `Peer` from the
  peer's pidfd (`SO_PEERPIDFD`), which waits for its `getsockopt` (Planned above), so until then
  a process that took the peer's number between its connect and `since`, or within the tick
  after, passes; the sockets' folder from
  the runtime's data directory, an error of its own for an unsafe folder, and the clock a
  `Moment` counts on Linux, which wait for WP2's interface (points 2 to 4); the cost of
  `tcp_client_pid`'s walk, which L1 measures; and the inotify watch on the folder that LINUX.md
  section 5 proposes. A caller's job is the one its parents reach since
  `wp10/jobs-by-parents-walk`, and `eileen run` adopts and reaps what its jobs orphan since
  `wp10/run-adopts-orphans` (both #801); what it adopted runs on after its stop (Planned, above).
- The thirteen Linux fuzz targets (#109's three, #202's `linux_tzif`, #459's `thumbnail_text`,
  #471's `linux_uevent`, #486's `linux_proc_stat` and `linux_sock_diag`,
  `wp10/recent-xbel-fuzz`'s `recent_xbel`, `wp10/fuzz-mime-desktop-target`'s
  `linux_mime_database` and `linux_desktop_target`, `wp10/fuzz-mimeapps`'s `linux_mimeapps`,
  and `wp10/audioserver-client`'s `audioserver_packet`): `ci.yml` builds them all on each pull
  request that changes code (#1028). `recent_xbel` has an open failing input and
  `audioserver_packet` has not been fuzzed (Acceptance 4, Missing). The first eight were also
  fuzzed once locally, on 2026-12-18 at f8499449 under WSL2, each for 600 s with no crash
  (`wp10/fuzz-local-10m`; Measured, and not yet verified), by the steps LINUX.md section 11 lists
  but for the cargo-fuzz install. BUILD.md section 4.7's table lists all thirteen:
  `audioserver_packet` since `wp10/audioserver-crate-row` (#627) and the rest since #205.
  All thirteen entries also run under property tests on stable (`wp10/fuzz-entry-proptests`,
  #486, `wp10/recent-xbel-fuzz`, `wp10/fuzz-mime-desktop-target`, `wp10/fuzz-mimeapps` and
  `wp10/audioserver-client`). Those tests do not run the fuzz targets.
- The desktop lane (#83): tests that need input or a clipboard need a compositor with a seat; and
  the owner profile's `all()` filter takes the `linux_session` tests, so it must not run on a
  Linux desktop (it is harmless on the owner's Windows PC, where that binary is empty). Since
  #121 the first run on a new runner image misses the package cache and downloads from the
  mirror, so on a slow mirror that run fails at the install step's 10-minute limit, and the next
  run tries again: so it went on 2026-11-06 (run 42210445439, the first on image
  20261101.186.1), and the next night's run saved the key. Its rust-cache step finds no cache on
  `main` (the open #144 above amends that step's key).
- zbus 6.5.0 (#203; BUILD.md section 4.1's pin and the spawn ban followed in #204, above). The
  ban names `zbus::Connection::spawn`, public though `#[doc(hidden)]`, which zbus may take away
  without notice, so a zbus update checks that clippy still finds the path. #94, #112 and #111
  moved to zbus 6 on 2026-12-17; #116 moves when it next merges #77. Dependabot's #714 (open),
  which followed its #447 (closed on 2026-12-21), proposes zbus 6.6.0: section 4.1's block and the
  root manifest's comment change with it.
- A read-only file system (`EROFS`) is `Io` in both `FileError` and `AutostartError`; if it should
  be `Refused`, both crates change together.
- The build guard on Linux (WP0's `eileen-buildguard`, which every `cargo xtask` build on WP10's
  machine runs under; `wp10/neutral-crate-findings`): `disk.rs`'s `free_disk_bytes` is a
  `const fn` that answers `None` off Windows, macOS too, so the 20 GB free-disk rule
  (`MIN_FREE_DISK_GB`) never refuses a build there, and the crate's dependencies (std and
  `windows-sys`, BUILD.md section 3.1) give it no `statvfs` without an amendment;
  `memory.rs`'s Linux `sample` settles its interval before reading `/proc/meminfo` and
  `/proc/vmstat`, either of which can fail, so after a failed reading the next one divides every
  major fault since the last good reading by the time since the failed one and overstates
  paging; and each major fault counts as one 4 KB page (the overcommit record below), which
  understates paging on a kernel with 16 KB or 64 KB pages, as `LinuxSystemMemory` does. Each is
  an amendment to WP0's crate, the last with `eileen-shell-linux`'s change.
- The blocking-pool spawn forms: #84's follow-up is an amendment that bans them too, once it
  settles the `-linux` crates' calls, the pool seams `LinuxApps::reading_files_on` and
  `Opener::checking_files_on` and the test helpers that hold blocking threads
  (`stall_file_checks`, `take_blocking_threads`, `hold_the_blocking_thread`). The answer #84's
  entries name is a thread from `eileen_stdx::thread::spawn_named`.
- MPRIS (#65, #68, #124, `wp10/mpris-listing-bound`): a listing ends within one method timeout
  as a whole (`READ_BOUND`), its names, owners and reads together, and the watch reports each
  read as it finishes, but the bus itself can still hold `LinuxMedia::sessions` past its
  deadline while it connects: the connect before the listing can take up to one method timeout
  too, and one that never finishes answers `DeadlineExceeded` naming the session bus at it, since
  `wp10/bus-connect-bound` (`LinuxMedia`'s doc).
- The conformance suites (#299): they live in the `-linux` crates' tests until WP0 takes them into
  `eileen-platform` (CS4 below); `ShellHost`'s case of a chord another app owns is unchecked on
  every stage (CS15, CS16), and physical activity on the desktop lane's, whose weston serves no
  idle monitor (kept on CI's since `wp10/shell-physical-activity`); the lane's session runs no
  tray host and its portal backend no `GlobalShortcuts`, so `set_tray`, `register_hotkey` and
  `watch_input` are checked against the private bus's fakes alone
  (`wp10/conformance-shell-tray-autostart`), and a real desktop's check waits for the
  attended Linux desktop scenarios (LINUX.md section 6); the lane checks no display hold, since
  nothing in its session owns `org.freedesktop.ScreenSaver`; and the media unsubscribe case
  judges what a dropped subscription's sink took by the time a second subscriber had the change,
  so a break shows unless the dropped watch lags the kept one, while the input watch's reads the
  dropped sink once the kept one has a second edge, caused after it had the first.
- The `SystemMemory` and `MachineProbe` suites (#458): `MachineProbe`'s
  display case is kept on the fixture stage since #471, through the uevent
  sockets the stage gives the probe, and unchecked on the lane's runner, which cannot plug a
  display in; on the runner's own
  machine the cases that need a battery, a held read, a hidden fact, or a CPU load, hard faults or
  programs of the stage's making are unchecked, and so is the commit limit's case on a kernel that
  overcommits; and the case that asks the facts to show a battery saver change `watch` reported
  (`wp10/machine-saver-facts`), kept there since `wp10/session-saver-hold` holds `power-saver`
  on the session's power-profiles-daemon as the OS does (#543's run 50346480535), needs a
  runner that finds battery saver off: on one that finds it on, the case is unchecked from the
  OS's switch off, which needs a program's hold on performance, and the stage holds only
  `power-saver`.
  The unsubscribe case reads the dropped watch's sink once the kept one has a second change,
  caused after it had the first, so a break shows whichever watch an implementation calls first,
  unless it calls a sink with a change only after a later change reached another. On the fakes
  the stages set what the fake gives back, so their cases check the fake's own work, not the
  rules (Acceptance records, below).
- The recent files' watch (`wp10/recent-watch`): a file that no app adds to
  `recently-used.xbel` is not reported, since the roots' own folders are not watched (inotify
  is not recursive, and its watches come from a limit every app of the user shares); a sink
  that blocks holds the watch's thread, and past the kernel's queue limit the overflow reads the
  whole list again; a data folder on a hung mount holds that thread for good, so a dropped
  subscription cannot end it; a path through a symbolic link under a root is reported as
  written, though the file it names may be outside every root, since nothing is resolved on
  disk; and after a start whose list could not be read, a file added before the first read that
  succeeds is not reported, such as the one file in the list GTK writes in place of a broken one
  (`wp10/recent-watch-baseline`).
- The `Apps` and `RecentSources` suites (#452): `Apps::main_window` answers `Unavailable` on Linux
  until L2, so its case is unchecked there, the test asserting that; once it is served the case
  judges it, still unchecked where its stage shows no window (the private bus and the lane both).
  `RecentSources::thumbnail` is served since #459, and since #487 CI's stage writes the thumbnails
  its cases ask for into its cache, where `LinuxRecent` keeps them all but the held case: nothing in
  CI can hold a thumbnail's reads, whose files open without waiting, so only a hung mount would, and
  the trait gives `thumbnail` no deadline to pass (CS13). The desktop lane's stage asks the
  session's thumbnailer (`org.freedesktop.thumbnails.Thumbnailer1`) for each thumbnail its cases
  need since `wp10/session-thumbnailer`, and the lane runs tumbler since `wp10/lane-tumbler`
  (#549), so there the four cases that need one are kept. A thumbnailer program alone, such as
  `gdk-pixbuf-thumbnailer`, writes no `Thumb::URI` or `Thumb::MTime` (measured with gdk-pixbuf
  2.42.10 on this machine). `LinuxRecent` checks tumbler's timestamps to the microsecond since #563
  (Surprises). GNOME's own thumbnails, which its factory makes inside its apps, wait for the
  attended desktop. On both D-Bus activation stages the apps
  are connections of the test's own process, the caller's, so no pid tells `launch`'s answer for
  the app from one for the caller, and the launch case is unchecked at that step on both, until a
  stage serves an app from a process of its own, such as one the bus starts from a service file.
  In the desktop lane the URI case rests on xdg-desktop-portal launching the only app registered
  for a scheme without its chooser, as its `open-uri.c` does in 1.20.3 and in 1.21.1, the version
  the lane installs (1.21.1+ds-1ubuntu3.1 in run 49053270839), and on GIO sending a
  D-Bus-activatable app `Open` over the bus, which #452's `Linux desktop` run 49992806175 showed:
  its handler took the URI. GIO reads no `MimeType` key from a desktop entry, only each
  `applications` folder's `mimeinfo.cache`, so the stage registers its handler there, in the
  session's `$XDG_DATA_HOME/applications`, which starts empty on the lane (a GLib 2.80 check here:
  without the cache `gio mime` lists no app for the scheme, with it the handler, by its
  subfolder-prefixed desktop ID), and the case is unchecked where that folder has a cache of the
  session's. It is the one case per run that may reach the portal's app lookup, as a second would
  depend on GIO's monitor having seen the first one's handler go and its own come. The lane has no
  default browser or file type of the test's own, so `open_url` and `open_path` without an app are
  unchecked there. Nor has it an app that records openings through GTK's recent manager, so the
  `RecentSources` stage there is CI's run again on Ubuntu 26.04, over a list it writes in a folder
  of its own as GTK does, which no input of the session's reaches: it checks `LinuxRecent`'s
  reading on the lane's image, not how a session's list is found, and does not count toward the
  real-service half of acceptance 2.
- From #66: `LinuxApps::index` caps the threads that hung reads keep only where the caller
  gives it a pool (`reading_files_on`); `LinuxRecent` keeps one per kind of read since
  `wp10/bounded-one-read`, and the opener's checks hold at most four threads since
  `wp10/open-check-cap`, shared by every opener `LinuxApps` makes per call, through a
  semaphore awaited inside the bridge's jobs, where `bounded::OneRead`'s blocking wait would
  stall the bridge's thread; and which process ID a Flatpak app's `Activate` reply carries
  is yet to be measured on Ubuntu 26.04. The opener's calls before its wait take what is
  left of its deadline since
  `wp10/open-portal-close`, but `eileen-shell-linux`'s portal clients (the keep-awake holder's
  `Inhibit`, the GlobalShortcuts session's `CreateSession` and `BindShortcuts`) still give each
  call its whole method timeout until they move to `Request::call`; each runs on a connection of
  its own, whose requests the portal ends once it closes (`on_peer_disconnect`, Surprises). Those
  clients run as `spawn_local` tasks that a job starts (`host.rs`, `host/shortcuts.rs`), and a
  tokio task-local does not pass to a spawned task, so the late close, which checks the bridge's
  job marker and not the `LocalSet`, would take its close-at-once fallback there: the move wraps
  each holder task in the job's scope (a public `as_job`, or a `spawn_local` wrapper in
  `eileen-dbus-linux`). The index's app names, which #66 left as a desktop entry wrote them, are
  cleaned since #482; its `GenericName` and `Keywords`, which no trait carries,
  are still as written, bounded only by the entry's 1 MiB, until a reader of them, such as the
  app-name scorer, needs them cleaned too. A name of combining marks alone stays, since a
  renderer shows them. A recent file's app name and a media player's text go through
  `eileen_contracts::desktop::sanitize`, which keeps the Hangul fillers and runs of variation
  selectors (finding 18).
- From `wp10/apps-launch-systemd`: launching an app that is not D-Bus activatable is checked
  in CI against a fake systemd manager on the private bus, since the desktop lane's
  `dbus-run-session` bus has no user manager, and in the desktop lane against the runner's own
  manager where it has one (below), so no named app is shown starting on a real desktop.
  To measure on a GNOME desktop: Firefox, a Snap on Ubuntu 24.04 and 26.04, whose `snap run` moves
  the app into a `snap.*.scope` of its own and leaves the unit the launcher; a launcher that forks
  and exits, which `ExitType=cgroup` should keep alive; a hand-off to a running instance, which
  answers the launcher's pid; a Flatpak app's `flatpak run`; and the window's focus, since Eileen
  passes the app no activation token. Opening a file with such an app, or with a packaged one,
  takes the same route since `wp10/open-with-systemd`, checked against the same two managers: to
  measure there too, a file reaching a Snap app, and a Flatpak app's `--file-forwarding` handing
  the file between its markers to the document portal. Whether an entry with no file field code
  should get the file as a last `%f`, as `GLib` and KIO give it, or start without it, as it does
  now, is the owner's to say. The `Apps` suite runs its four cases that start an app on such apps
  in CI against the fake manager (`wp10/apps-suite-unit-stage`), which runs no program, so the
  file opened with such an app is checked there in the command of the unit started for it, not in
  the app. Since `wp10/session-user-manager` the desktop lane runs those four cases against the
  runner's own user manager, on its bus at `/run/user/<uid>/bus`, where the runner has one: there
  the apps are `sleep` and `busctl`, which the manager runs as processes of their own, so the pid
  and the file a real app took are checked, and no named app.

Not started yet:

- `Apps::main_window`, which answers `Unavailable` until L2 (`RecentSources::watch` and
  `thumbnail` are built, `wp10/recent-watch` and `wp10/recent-thumbnail`);
- the Linux stage of `SecretStore`'s conformance suite, which runs on its fake alone since
  `wp10/secret-store-suite` and comes with `LinuxSecretStore` (#111, which waits for the owner's
  answer), as the suites of `MediaSessions`, `ShellHost`, `SystemMemory`, `MachineProbe`, `Apps`,
  `RecentSources`, `PathProbe` and `MachineIdentity` run on theirs (LINUX.md section 6;
  `PathProbe`'s since #479, `MachineIdentity`'s on `FileMachineIdentity` since
  `wp10/identity-suite`);
- the endpoint list and its watch, and `SystemVolume` and #94's microphone use elsewhere in
  `eileen-desktop-linux`, which wait for the lists and the devices' events of
  `eileen-audioserver-linux`, after its codec and handshake (`wp10/audioserver-client`), its server
  information and devices by name (`wp10/audioserver-defaults`), the default endpoints from them
  (`wp10/audio-endpoints-defaults`) and the server's own event, a change of a default device
  (`wp10/audioserver-subscribe`); BUILD.md section 3.1 has the crate's row since
  `wp10/audioserver-crate-row` (Decisions to record);
- wiring `eileen-desktop-linux` into its process, which waits for WP5's composition, and
  `eileen-audio`'s Linux devices, which take `eileen-audio-linux`'s streams since
  `wp10/audio-linux-host`, into `eileen run`, which has the speakers since
  `wp10/run-speakers-linux` and the microphone since `wp10/run-microphone-linux`: what is left is
  the loopback, which no OS's run has, and the registration of their threads for real time through
  `eileen-audio-linux`, which waits for WP4's composition;
- opening the loopback again when the default sink changes on PulseAudio, which tells the open one
  nothing (Surprises): the client's `DefaultsWatch` hears of the change since
  `wp10/audioserver-subscribe`, and neither `eileen-audio-linux`'s streams nor `eileen-audio`'s
  host takes it yet;
- the rest of L2 (`TextInsertion`, synthetic input and capture through the portals, the HUD,
  slice S1 on Linux) and L3.

## Acceptance records

BUILD.md section 6.12's four acceptance items, each with what passes on `main` today and its
evidence, what is still missing, and the open pull requests that advance it. An item counts as
passing only when `main` shows it, and none does yet in full. `docs/progress/` reads this section
(#255): its `status.json` has the four judged on 2026-12-22 at 45fc4614, items 1, 2 and 4 partial
and item 3 open.

The CI evidence is `main`'s run 50107321285 at 973a0b2 (2026-12-17): `logic-linux` passed 3262 of
3262 tests on the `ubuntu-26.04` image, version 20261129.15.1, 986 of them the `-linux` crates'
(513 in `eileen-shell-linux`, 297 in `eileen-apps-linux`, 100 in `eileen-dbus-linux`, 49 in
`eileen-audio-linux` and 27 in `eileen-desktop-linux`) and 92 `eileen-supervisor`'s, the Linux
`ipc` forms' among them, with clippy over all targets and again over libraries and binaries alone
(#174). The desktop lane's is `main`'s scheduled run 50031964503 at 396ebbd (2026-12-17), which
passed the `-linux` crates' 763 tests of that head inside its session and 56 of 56 `linux_session`
tests; what merged after 396ebbd ran in its pull requests' own lane runs, named below (Measured,
below).

- Acceptance 1 (L0), partial.
  - Passes: the pull request lane's Linux checks over the neutral and the `-linux` crates, on each
    image at a different head: on `ubuntu-26.04` in run 50107321285, and on `ubuntu-24.04` in run
    41401194602 at 7209390 (2026-11-02, version 20261025.353.1, 1679 of 1679, the 520 `-linux`
    tests of then among them), `main`'s last run on that image. A `SystemMemory` sample equals the
    one a fixture tree gives, field for field
    (`eileen-shell-linux::it::memory::a_sample_reads_available_memory_headroom_paging_and_the_largest_other_process`,
    over the synthetic `intel-hybrid-laptop` tree; #26 and #64), and a live sample on the runner
    stays within 512 MB of the kernel's `MemAvailable` and below `MemTotal`
    (`eileen-shell-linux::it::memory::this_machine_samples_within_the_kernels_own_figures`); both
    pass in run 50107321285. Since `wp10/memory-recorded-tree` a sample also equals, field for
    field, the figures worked out by hand from a tree recorded under WSL2
    (`eileen-shell-linux::it::memory::a_recorded_machine_samples_exactly_what_its_proc_files_say`,
    over `wsl-ryzen-5600x-memory`, whose read commands the fixtures README gives for recording
    another machine), and the live sample's commit headroom stays within 512 MB of the overcommit
    mode's own figure and its largest process within `MemTotal`; both pass in `cargo xtask ci`
    on WSL2 Ubuntu 24.04 (2026-12-18). Since #307 the machine facts are read through
    `MachineProbe`, WP0's three fixture machines read as Linux trees
    (`eileen-shell-linux::it::fixture_shapes::each_fixture_machine_is_a_shape_the_linux_probe_expresses`,
    in run 50107321285), and the desktop lane's
    `eileen-shell-linux::session::linux_session::machine::the_machine_facts_are_read_within_200_ms`,
    which fails above 200 ms, passed on the hosted `ubuntu-26.04` runner, a virtual machine with
    no desktop (Ubuntu 26.04.1, kernel 7.0.0-1020-azure), in run 50031964503.
  - Missing: both images at one head, since `ci.yml` (WP0's) has no job pinned to `ubuntu-24.04`
    (#264, open, adds one); and the machine facts in under 200 ms on a real Ubuntu desktop, which
    neither WSL2, where they take about 1 ms (Measured, below), nor the hosted runner is. LINUX.md
    section 7 gives the attended procedure (`wp10/attended-desktop-checks`), which no machine
    has run yet.
  - Advanced by: #264, the amendment that runs the Linux tests on `ubuntu-24.04` too in the pull
    request lane, whose last run, 50316385825 at its head fb50168 (2026-12-18), passed them on both
    images.
- Acceptance 2 (L1), partial.
  - Passes, against fake services in CI: every L1 backend but `SecretStore` runs its trait's
    conformance suite (LINUX.md section 6) in `logic-linux` (run 50107321285), over fake services
    on `eileen-dbus-linux`'s private bus, the crate's fixture machines or folders of the test's
    own, and each suite also runs on `eileen-platform`'s fake, `SecretStore`'s on that alone
    (Missing, below), where what the fakes and the traits' docs lack is WP0's or WP2's to settle
    (CS1 to CS22, Findings for other packages):
    - `MediaSessions` (#299, `eileen-apps-linux::it::mpris::conformance`): `LinuxMedia` keeps all
      7 cases; `FakeMediaSessions` keeps 6 and breaks one (CS1).
    - `ShellHost` (`eileen-shell-linux::it::conformance::linux`), its toasts, keep-awake and lock
      state since #299, and its tray, hotkeys, input watch and sign-in entry since #490, over the
      private bus's `GlobalShortcuts` portal, idle monitor and tray watcher fakes and a scratch
      autostart folder: `LinuxShell` keeps 15 of 16 cases, a chord another app owns (CS16)
      unchecked, none broken, physical activity since `wp10/shell-physical-activity`
      (`eileen-shell-linux::it::conformance::linux::watch_input_takes_physical_activity`);
      `FakeShellHost` keeps 12, the hung tray host, another app's chord and the two cases that
      press a hotkey's chord unchecked (the last three CS15).
    - `SystemMemory` and `MachineProbe` with the power facts (#458,
      `eileen-shell-linux::it::conformance::memory::linux` and
      `eileen-shell-linux::it::conformance::machine::linux`): `LinuxSystemMemory` and
      `LinuxMachineProbe` keep every case over the laptop fixture machine with fake `UPower` and
      power-profiles-daemon services, the display count's since #471, whose stage marks a
      connector connected and sends the kernel's hotplug uevent on the socket it gave the probe
      (`eileen-shell-linux::it::conformance::machine::linux::watch_reports_a_display_count_change_once`),
      and since #491 the case that asks the facts and the load to show a battery saver change
      `watch` reported
      (`eileen-shell-linux::it::conformance::machine::linux::the_facts_show_a_battery_saver_change_watch_reported`),
      which `LinuxMachineProbe` broke while the facts read battery saver from the files alone. On
      their fakes the stage sets what the fake gives back (each memory sample, the load, the power
      state and each change), so a kept case there checks only the fake's own work, and the
      degraded case is unchecked, since `FakeMachineProbe` has no fact to fail to read; what the
      two traits' docs leave open is CS7 and CS8.
    - `Apps` and `RecentSources` (#452, `eileen-apps-linux::it::apps::conformance` and
      `eileen-apps-linux::it::recent_sources::conformance`): `LinuxApps` keeps 8 of 10,
      `main_window` and the launched app's process unchecked, and the four cases that start an app
      run again on apps that a fake systemd user manager starts as transient units
      (`wp10/apps-suite-unit-stage`, `eileen-apps-linux::it::apps::conformance::user_manager`): the
      uninstalled app's launch kept with no unit started, the file opened with an app kept since
      `wp10/open-with-systemd`, read in the command of the unit started for it, as the fake runs
      no program, and two unchecked, the same two, the process because the fake chooses the main
      process it answers; `LinuxRecent` keeps 11 of 12 since
      #487, over the `watch` and `thumbnail` that #453 and #459 built, the thumbnail held past its
      deadline alone unchecked, since CI can hold no read (CS13). `FakeApps` keeps 6 of 10,
      breaking 2 and leaving 2 unchecked (CS5), and `FakeRecentSources` 5 of 12, breaking 2 and
      leaving 5 unchecked (CS6 and CS13).
    - `PathProbe` (#479, `eileen-shell-linux::it::conformance::paths::linux`), over real files in
      a folder of each test's own and a recorded copy of the runner's `mountinfo` whose line for
      that folder's mount the stage rewrites as a local file system, a network mount of another
      host or of this machine, or a FUSE mount a user made: `LinuxPathProbe` keeps 20 of 22 cases,
      breaks the hard link case, where the trait's doc asks what no Linux call can list (CS10),
      and leaves the administrative drive share unchecked, which Linux has none of. The four
      cases that reach `handler` are kept since `wp10/path-probe-handler` serves it, over XDG
      folders of the stage's own in which it registers a file type as a desktop installs one.
      `FakePathProbe`, with Windows' paths, keeps 20, the two mount cases unchecked, since it
      answers by the path alone. Since `wp10/pathprobe-suite-both-oses` the case of another
      host's network mount checks the rule each stage declares, walked on Linux and refused on
      Windows (CS21), so `WinPathProbe` can keep it too; the missing-file case still asks
      `NotFound`, which Windows answers as `Refused` (CS22).
    - `MachineIdentity` (`wp10/identity-suite`, the suite
      `tests/conformance/machine_identity.rs` with its stages
      `eileen-shell-linux::it::conformance::identity::fake` and
      `eileen-shell-linux::it::conformance::identity::linux`), whose Linux form is WP0's
      `FileMachineIdentity` (#73, D74), over machine-id files under a root of each test's own:
      `FileMachineIdentity` keeps both cases, and the stage's two Linux properties of it, an id in
      `normalise_os_id`'s form and `Ok(None)` for no usable id, hold; `FakeMachineIdentity` keeps
      1 of 2, the unreadable store unchecked, since the fake has no error to answer (CS17). No
      desktop lane stage runs it, since no test may change a machine's own machine-id files; the
      live read of the runner's (`eileen-shell-linux::it::live::this_machine_has_one_id_in_normalised_form`)
      runs in both lanes.
  - Passes, against the real services on Ubuntu 26.04.1, in the desktop lane:
    - `LinuxMedia` against mpv (5 of 7 kept, a player that quits and the record of its calls
      unchecked) and `LinuxShell`'s toasts, keep-awake and lock against notification-daemon,
      logind and the Inhibit portal (5 of 6, the display hold unchecked), in #299's
      `Linux desktop` run 49053270839 at 63249be;
    - `LinuxApps` against the session bus and xdg-desktop-portal 1.21.1's `OpenURI` with its GTK
      backend, in #452's run 49992806175 at 9894431 (6 of 10 kept, with `main_window`, the
      launched app's process, `open_url` and `open_path` without an app unchecked);
    - `LinuxSystemMemory` and `LinuxMachineProbe` against the runner's `/proc` and sysfs and the
      session's `UPower` and power-profiles-daemon, which `main`'s scheduled run 50031964503 at
      396ebbd was the first on `main` to run: the facts, the empty fields, the busy range and the
      unsubscribe case kept, and the rest unchecked where the runner lacks a held read, a hidden
      fact, a CPU load, a battery or a display; #491's battery saver case, unchecked there from
      the OS's switch on until `wp10/session-saver-hold`, whose stage switches battery saver as
      the OS does with a program's hold on `power-saver`, is kept in #543's `Linux desktop` run
      50346480535 at 53803e7, whose runner found battery saver off
      (`eileen-shell-linux::session::linux_session::conformance::machine::the_facts_show_a_battery_saver_change_watch_reported`);
    - `LinuxPathProbe` on the runner's own file systems, mount table and name: 12 of 22 kept, the
      hard link case broken as in CI, and 9 unchecked, the five that need a held read or a mount
      of the stage's own, the administrative drive share, and the three others that reach
      `handler`. Since #460 (`wp10/path-probe-handler`), whose stage writes a file type in XDG
      folders of its own and gives the probe them before the session's, those three are kept,
      15 of 22, in `main`'s scheduled `Linux desktop` run 50271827834 at 37c1f94 (2026-12-18),
      where 95 of 95 `linux_session` tests passed;
    - `LinuxShell`'s sign-in entry on the session's own autostart folder, which the stage puts
      back as it found it, its tray, hotkeys and input watch unchecked there, since the session
      has no tray host and its portal backend no `GlobalShortcuts`.
    Every one of these cases gave the verdict its test expects in #490's run 50098630735 at
    3163ea5, which holds `main` at aa91a02 and #490: 95 of 95 `linux_session` tests passed. The
    lane also ran CI's `LinuxRecent` stage again, with one thumbnail case kept and five
    unchecked in that run. In `wp10/lane-tumbler`'s run 50358372893 at 08fc854, tumblerd in the
    session's scope made a thumbnail with `Thumb::URI` and `Thumb::MTime` before the tests, and
    95 of 95 `linux_session` tests passed. Both runs predate `wp10/session-thumbnailer`, which
    asks the session's thumbnailer for the thumbnails: with it and #563, the four cases that need
    one pass on tumbler's, as in run 51065716622 at 0875c234, among 105 of 105. The list stays the
    stage's own, so it does not count here until a list of the session's reaches it.
  - Missing: `SecretStore` itself, which nothing serves on Linux and which waits for the owner's
    answer on #111, and so its suite's Linux stage: since `wp10/secret-store-suite` the suite runs
    on `FakeSecretStore` alone (`eileen-shell-linux::it::conformance::secret_store::fake`), which
    keeps 8 of 10, the refused call (CS18) and the hung service unchecked; the real-service
    half of `RecentSources`, which waits for an app on the lane that records openings through
    GTK's recent manager, its thumbnails coming from the lane's tumbler since `wp10/lane-tumbler`
    (#549); `ShellHost`'s
    tray, hotkeys and input watch against a real desktop, which wait for the attended Linux
    desktop scenarios (LINUX.md section 6), its case of a chord another app owns on every stage
    (CS15, CS16), and physical activity against a real desktop, since the lane's weston serves no
    `org.gnome.Mutter.IdleMonitor`; the display hold, which nothing in the lane's session owns;
    the launch case's pid step, unchecked where the stage's app runs in the caller's process, as
    on both D-Bus activation stages, and in CI, where the fake manager chooses the main process it
    answers (#536), and judged against a real unit's process only where the desktop lane's runner
    has its own user manager (`wp10/session-user-manager`, whose pull request's run shows in its
    step summary whether it has); the case of `Apps::main_window`, which answers `Unavailable`
    until L2;
    `PathProbe`'s hard link case, broken on Linux until WP2 settles CS10, and the lane's cases
    that need a held read or a mount of its own making; and the thumbnail held past its deadline,
    on every stage (CS13).
  - Advanced by: #111 (draft) for `SecretStore`, which waits for the owner's answer, and which
    since it merged `main` at 356225a on 2026-12-18 holds the Linux stage of `SecretStore`'s suite
    (`eileen-shell-linux::it::conformance::secret_store::linux`), where `LinuxSecretStore` over
    the store's fake Secret Service keeps all 10 cases (CI run 50292809262 at fc85d7f).
    `wp10/session-user-manager`, for `Apps`, runs the four cases that start an app against the
    runner's own systemd user manager in the desktop lane
    (`eileen-apps-linux::session::linux_session::user_manager`), where the launch case's pid step
    meets a real unit's process if the runner has that manager's bus. (#460,
    which serves `handler` and turned its four `PathProbe` cases on, merged on 2026-12-17 as
    55ed3fa; Passes, above, keeps them. #511, `wp10/identity-suite`, the `MachineIdentity` suite,
    #513, `wp10/secret-store-suite`, the `SecretStore` suite on its fake, and #514,
    `wp10/shell-physical-activity`, which sends physical activity and turned its `ShellHost` case
    on, kept on CI's stage and unchecked on the desktop lane's, merged on 2026-12-18 as 96a140f,
    242712c and 3476ba4; Passes and Missing, above, keep them. #536, `wp10/apps-suite-unit-stage`,
    which runs the `Apps` suite's four cases that start an app on the user manager's route too,
    and #538, `wp10/open-with-systemd`, which keeps that route's case of a file opened with an
    app, merged after #531 in that order; Passes and Missing, above, keep them too.)
- Acceptance 3 (L2, slice S1 on Ubuntu 26.04), open.
  - Passes: on stand-ins, the slice's fast path and one brain answer, since the owner's #729. The
    real `eileen`, with `eileen-speech` on a recording for the microphone and scripted transcripts,
    a capture file for the speakers and `eileen-stub-harness` for `claude`, answers the time itself
    and a question through the brain; a muted run starts the scripted CLI and completes its capture
    when stopped; and a run refused because one of its pipes is taken makes no capture and no copy
    (`eileen-cli::it::run::e2e::eileen_answers_the_time_itself_and_a_question_through_the_brain`,
    `eileen-cli::it::run::e2e::a_muted_run_starts_the_scripted_claude_and_completes_its_capture_when_stopped`
    and `eileen-cli::it::run::e2e::a_run_refused_for_a_pipe_makes_no_capture_and_no_copy`, in
    `logic-linux` in `main`'s run 50933918287 at 9fad1925). They run on stand-ins alone: no
    devices, no models, and no session bus for the Linux shell, which the run has since
    `wp10/cli-wire-shell-linux`. Beside them on `main` are pieces of the slice, each
    tested in `logic-linux` (run 50107321285), of which `eileen run` has the tray, the mute
    hotkey's holder, `LinuxPathProbe` and the shell's component since #457, the pipes and
    the caller checks since #641 and #701, and the audio threads' registration since
    `wp10/audio-priority-linux`, and no process has the others yet:
    `register_audio_thread` through RealtimeKit (#90,
    #123, #198, #477); the tray and the mute hotkey's holder (#107, #110, #122, #199, #474, #475);
    the AT-SPI2 client (#87), each against fakes on the private bus; `LinuxPathProbe` (#298,
    #449), for the Claude job's path classes, a shortcut's target among them, over real trees and
    recorded `mountinfo` lines (`eileen-shell-linux::it::paths`, among them
    `eileen-shell-linux::it::paths::a_desktop_entry_names_its_link_or_program_as_stored_and_is_read_through_links`);
    the Linux transport of the speech and dispatcher pipes and the caller checks that the
    dispatcher's roles, the hooks' loopback endpoint and the speech transport decide over (#456,
    #463), over real sockets and processes in `eileen-supervisor` (`tests::ipc::linux`,
    `tests::callers::linux`, `tests::jobs::linux` and the `ipc::linux` modules' unit tests); and
    the shell's component for `eileen run`, which shows toasts, tested as the runtime drives it
    against a fake notification server (#455, six of `eileen-shell-linux::it::shell_component`'s
    fourteen tests; its eight others are its mutes and the tray's following of them, under
    Advanced by). The `AudioEndpoints` suite
    checks `register_audio_thread` too, since #527 merged on 2026-12-18 as 1b7e926
    (`eileen-audio-linux::it::conformance::linux`, ten tests, in `main`'s run 50312908705 at
    31dca73). Since `wp10/audio-thread-by-id`, `register_thread` registers
    another thread by its id in the same way, against the same fake
    (`eileen-audio-linux::it::endpoints::register_thread_promotes_the_thread_an_id_names_and_its_ticket_reverts_it`,
    in `logic-linux`). Since 2026-12-20 the owner's speech process on its stand-in, the core's speech
    transport, the server check both clients make (#596, #600, #603) and the shim (#576) run in
    `logic-linux` too, over real sockets and processes
    (`eileen-speech::it::core::the_speech_process_hears_and_speaks_for_the_core_that_started_it`,
    `eileen-runtime::speech::tests::os::a_real_speech_process_connects_and_is_followed_to_its_end`
    and `eileen-shim::it::core::the_shim_connects_its_session_to_the_core`, in `main`'s run
    50681040075 at 9c12b35). Since `wp10/run-hook-admission`, the hooks' loopback endpoint as
    `eileen run`'s servers make it (#641), with its real caller check, takes a worker's hook
    only from a process in that session's job, for a client the test starts in that job, in
    another session's or in none (three tests of `eileen-shell-linux::it::run_admission`, in
    `logic-linux`). And measured on this WSL2 machine with the claude CLI 2.1.353
    (`wp10/measure-cli-mcp-session`): the CLI starts the shim as its own child, in its process
    group and session, so the dispatcher's session check (`shim_caller` in
    `crates/eileen-runtime/src/dispatch.rs`) can admit a Linux session's shim, and
    (`wp10/measure-cli-bash-session`) it posts every hook from its own process, in its session,
    over one connection it alone holds, so the hooks' endpoint above can admit the real CLI's
    hooks (Measured, and not yet verified). Since #634, #641 and #657 (merged by 2026-12-21)
    `eileen run` makes the hooks endpoint and the dispatcher on Linux's sockets and starts the
    harness over their registry, on Linux with the platform's path probe since #457 and Linux's
    run-wide lists since `wp10/path-places-linux`, and since #671 the harness starts each
    session's process under its key in the registry of jobs it is given, which the run gives it
    since the owner's #674, each tested in `logic-linux`
    (`eileen-runtime::cli::run::servers::tests::os::the_servers_share_one_registry_and_a_second_owner_pipe_is_refused`,
    `eileen-cli::wiring::endpoints::tests::a_session_registers_with_its_own_grounds_and_the_runs_folders`
    and
    `eileen-stub-harness::it::worker::a_sessions_process_is_in_the_runs_jobs_under_its_key_while_it_lives`,
    in `main`'s run 50722164280 at 8e4ff4f4).
  - Missing: the default audio endpoints read from a real PipeWire, which
    `wp10/audio-endpoints-defaults` serves against a fake server from the defaults by name of
    `wp10/audioserver-defaults`, and `SystemVolume`, which waits for the rest of
    `eileen-audioserver-linux`, whose codec and handshake are `wp10/audioserver-client` (its row
    is in BUILD.md section 3.1 since `wp10/audioserver-crate-row`; the audio-server client under
    Decisions to record),
    the microphone and the speakers that `eileen run` has on Linux since
    `wp10/run-microphone-linux` and `wp10/run-speakers-linux` at work with the real engines on
    Ubuntu 26.04, where a laptop has shown each on its own, the microphone by GNOME's indicator and
    the speakers with the stand-in's tones
    ([real-speech-record.md](WP10-linux/real-speech-record.md); the sentence before point 28 in
    Findings for other packages, which joins #515's point 22): `eileen-audio` has the microphone,
    loopback and speakers there since `wp10/audio-linux-host`, through `eileen-audio-linux`'s
    streams (`wp10/audio-linux-streams`), on the client's record stream (`wp10/audioserver-record`)
    and its playback stream (`wp10/audioserver-playback`),
    and the speech process's engines at work on Ubuntu 26.04: under WSL2 on Ubuntu 24.04 all four
    held a conversation from a recording (the same file; point 28 in Findings for other packages),
    wiring the `-linux` crates into their processes (the shell's and the zone
    reader's are `wp10/cli-wire-shell-linux`'s, in the `eileen run` that #634 built, which runs
    its servers and the harness since #641 and #657, on Linux with the platform's path probe and
    Linux's run-wide lists, and `wp10/session-run-start-stop` starts and stops the Linux
    shell's composition in a test),
    a run of the real CLI against the endpoints' check of a Claude job's Bash commands, which the
    CLI starts in sessions of their own (point 44): `wp10/jobs-by-parents-walk` places them in
    their job by their parents,
    `wp10/run-adopts-orphans` has `eileen run` adopt what they orphan, and a cancel ends the one
    that runs since `wp10/supervisor-tree-kill`, all against stand-ins (the hooks themselves come
    from the CLI's own process, Measured, and not yet verified), the rest of LINUX.md section 6's
    attended steps for the tray and the shortcuts against GNOME 50, where the mutes of both and the
    hotkey's unmute have worked in `eileen run` (the same file), and slice S1 itself, which
    has not passed on any OS (WP2's acceptance 1);
    LINUX.md section 7 has the steps of its live run on Ubuntu 26.04, which nobody has taken yet.
  - Advanced by: #94 (`Grounding` on AT-SPI2, tested against fakes on two private buses,
    `eileen-desktop-linux::it::grounding`, 28 tests) and the draft #112 (`Automation` on it),
    #460 (merged on 2026-12-17 as 55ed3fa: `LinuxPathProbe::handler`, the default application of
    a file's extension, on which `apps_open_path`'s `runs_code` rests, tested over fixture XDG
    folders, `eileen-shell-linux::it::handlers`, ten tests, and by the `paths::mime`,
    `paths::handler` and `paths::entry` unit and property tests), #524 (merged on 2026-12-18 as
    45d80cf: `LinuxInput`'s idle time, which section 2.6's `Show` and lease read, from GNOME's
    idle monitor, tested against a fake monitor on the private bus,
    `eileen-desktop-linux::it::input`, six tests), the amendment #457
    (`wp10/cli-wire-shell-linux`, merged: the shell, its tray following the mute, and the zone reader in
    `eileen run`, `eileen-cli::it::commands::eileen_run_wires_every_component`,
    `eileen-cli::it::commands::eileen_run_claims_each_effect_family_once` and
    `eileen-cli::it::commands::eileen_run_gives_the_core_the_linux_zones_offsets`),
    `wp10/audioserver-client` (the client's codec and handshake against a fake server,
    `eileen-audioserver-linux::it::handshake`), `wp10/audioserver-defaults` (requests after the
    handshake: the default sink and source, and the default sink's monitor by name, against a
    fake server, `eileen-audioserver-linux::it::info`, eleven tests),
    `wp10/audioserver-record` (a record stream from the default source or a named one, such as a
    sink's monitor, deleted on its drop, against a fake server,
    `eileen-audioserver-linux::it::record`, eleven tests),
    `wp10/audioserver-playback` (a playback stream to the default sink or a named one, filled as
    the server asks and deleted on its drop, against a fake server,
    `eileen-audioserver-linux::it::playback`, eight tests),
    `wp10/audio-endpoints-defaults` (`LinuxAudioEndpoints`' default capture endpoint and its
    loopback, the default sink's monitor, against a fake server,
    eleven new tests in `eileen-audio-linux::it::endpoints::defaults`, and two cases of the
    `AudioEndpoints` suite), `wp10/audio-linux-streams` (the default microphone, loopback and
    speakers as streams a host opens and starts apart, against the same fake server,
    `eileen-audio-linux::it::streams`, fifteen tests, and
    `it::endpoints::defaults::a_default_source_that_is_a_monitor_is_no_microphone` and
    `a_servers_placeholder_sink_is_no_loopback_endpoint`),
    `wp10/capture-own-identity` (what the user sets on the loopback in a mixer kept from the
    microphone, and the default microphone opened where the server puts the stream on a monitor,
    `eileen-audio-linux::it::streams`, six tests more),
    `wp10/audio-linux-host` (`eileen-audio`'s devices over those streams,
    `eileen-audio::device::pulse::tests`, seven tests), `wp10/run-speakers-linux` (those speakers in
    `eileen run`, where no sink is named,
    `eileen-cli::wiring::sound::tests::this_system_s_devices_are_made_and_none_opened` since
    `wp2/real-sound` moved it to `wiring::sound`), `wp10/run-microphone-linux` (the microphone in a
    normal `eileen run`, the same test, and
    `a_person_on_linux_is_sent_to_the_sound_settings_and_to_no_privacy_switch` beside it),
    `wp10/audioserver-subscribe` (a new default sink or source told once by its name, which an open
    echo reference needs to follow it on PulseAudio, `eileen-audioserver-linux::it::defaults`, nine
    tests),
    `wp10/audio-session-tests` (the client's streams on the desktop lane's `pipewire-pulse`, with a
    tone played and recorded, `eileen-audioserver-linux::session::linux_session::audio`, five tests,
    and the default microphone, loopback and speakers there,
    `eileen-audio-linux::session::linux_session::streams`, four tests),
    #522 (merged on 2026-12-18 as 15577b3: the audio-server client's proposal, which builds
    nothing), #624 (merged on 2026-12-20 as c9939059: the `ipc` calls' fallback to
    `/run/user/<euid>`, so a shim whose session lacks `XDG_RUNTIME_DIR` finds a core in a logind
    session, `eileen-supervisor::tests::ipc::linux::bind_and_connect_find_the_folder_through_xdg_runtime_dir`;
    since `wp10/session-runtime-dir-fallback` the desktop lane checks it in its logind session,
    where a client with no variable reaches a server in `/run/user/<euid>` and misses one in the
    lane's own folder, `eileen-shell-linux::session::linux_session::runtime_dir`, two tests),
    `wp10/shell-mute-inputs` (the tray's mute item and the mute hotkey as mute-only inputs,
    `eileen-shell-linux::it::shell_inputs`, three tests), `wp10/shell-component-mute` (the
    shell component sends those mutes to the core's input queue,
    `eileen-shell-linux::it::shell_component`, four tests more), `wp10/shell-follows-mute`
    (with `follow_hud` the tray shows the core's mute where no HUD runs, from its first draw
    when the first snapshot is muted, `eileen-shell-linux::it::shell_component`, four tests more,
    and one in `component`) and `wp10/shell-mute-through-core` (the hotkey's and the tray's
    mutes through `eileen-runtime`'s driver and the real core, which sends audio capture off
    once and whose snapshot draws the tray muted, `eileen-shell-linux::it::core_mute`, three
    tests), `wp10/session-run-start-stop` (`eileen run` with the shell and the servers as
    #457 composes them, started and stopped at SIGINT on the private bus and, in the desktop
    lane's logind session, from `/run/user/<euid>`, `eileen-shell-linux::it::run_stop` and
    `eileen-shell-linux::session::linux_session::run`, one test each, on the test's own copy of
    the wiring; `wp10/s1-conversation-session` and `wp10/run-shell-mutes` run the real binary),
    `wp10/s1-conversation-session` (slice S1's stub conversation with the real `eileen`, its
    speech process and the scripted `claude`, the time answered by the core and the brain's first
    line, stopped at SIGINT with no pipe file left and its speech process reaped, from a runtime
    folder of the test's own and, in the desktop lane's logind session, from `/run/user/<euid>`,
    `eileen-shell-linux::it::run_stop::e2e` and
    `eileen-shell-linux::session::linux_session::conversation`, one test each),
    `wp10/s1-brain-and-doors` (in those two tests, the brain's process leads a session of its own
    and ends with the run, and the test's process, outside every job of the run, has its silent
    connections to the dispatcher's two pipes closed and the brain's `Stop` hook refused, 403 with
    the brain's token and 401 with another), `wp10/run-shell-mutes` (the real `eileen` muted by the
    hotkey and by the tray's mute item on the private bus, its tray showing the core's mute, and
    its shell found on the session's bus in the desktop lane,
    `eileen-shell-linux::it::run_stop::e2e`, two tests more), `wp10/portal-press-unmutes` (the
    hotkey's second press unmutes that run, and its tray shows the microphone on),
    `wp10/shown-mute-linux` (that press unmutes only while a tray watcher has the item that shows
    the mute, `eileen-shell-linux::it::shell_unmute`, three tests more), `wp10/mute-press-linux`
    (it unmutes only the mute the tray had drawn, not one the core has made since,
    `eileen-shell-linux::it::core_mute`, one test more, and `it::shell_unmute`, one more),
    `wp10/run-callers-table` (the run's three servers called with their right tokens from six
    places: a session's own job as its leader, another's, a job with no key, a child of the run
    in no registry, a session of its own started from a job, and outside;
    `eileen-shell-linux::it::run_callers`, one test, whose rows for the fourth and fifth places
    differed from macOS's, point 44, until `wp10/jobs-by-parents-walk`, below), `wp10/zone-oracle`
    (for the fast path's "what time is it", the zone reader #457 wires in gives every installed
    zone the offsets `zdump` does, and this machine's the one `date` does,
    `eileen-shell-linux::it::zone`, two tests more), #649
    (merged: a Linux `eileen run` keeps its data in `$XDG_DATA_HOME/eileen`, else
    `~/.local/share/eileen`, the folder `default_data_dir` names,
    `eileen-runtime::cli::incident::tests::the_data_folder_follows_section_2_15_on_each_os`),
    #512 (merged: a brain on Linux starts with `HOME` and its shim with the core's runtime folder,
    `eileen-harness::session::tests::brain_env`, four tests; its owner-run check against a
    signed-in CLI has not been run), #516 (merged: the two rules of a path's form in Linux's
    form, on which `wp10/path-classes-linux`, below, builds the classes of the Claude job's paths,
    `eileen-platform::it::paths`), #679 (merged: a log out, `systemctl --user stop` or a closed
    terminal stops `eileen run` as Ctrl+C does,
    `eileen-cli::it::process::eileen_run_stops_at_sigterm_and_writes_its_last_lines`),
    `wp10/jobs-by-parents-walk` (a caller's job by its proven parents, so a worker's command in a
    session of its own is in its worker's job, `eileen-supervisor::tests::jobs::linux`, seven tests,
    and those two rows of `run_callers`), `wp10/run-adopts-orphans` (`eileen run` adopts what its jobs orphan, so its servers know a
    caller from outside from what a job left, and reaps it;
    `eileen-supervisor::tests::linux::orphans`, eleven tests, `run_callers`' new place, a process a
    command left, and the real `eileen` in the two tests of `wp10/s1-conversation-session`),
    `wp10/path-classes-linux` (the runtime's classifier gives a Linux path its class,
    `eileen-runtime::paths::tests::linux`, ten tests, and over real files
    `eileen-shell-linux::it::path_classes`, three), `wp10/path-places-linux` (the placement before
    it, the run-wide lists and a session's own folders in Linux's form, so the core passes a
    worker's `Write` into its own job folder and refuses its file calls anywhere else, from the hook
    the CLI posts to the core's answer over real files, `eileen-shell-linux::it::path_places`, five
    tests, and over a fake on every OS, `eileen-runtime::paths::place::tests::linux`, nine; no job
    by the real claude CLI has run on Linux), `wp10/claude-locator-linux` (a run finds the `claude`
    npm linked under a named prefix or nvm off Eileen's `PATH`, one install more that the brain
    answer and the Claude job can start from, in scratch layouts and not with the real CLI,
    `eileen-harness::locate::unix::tests`, eighteen tests, and
    `eileen-cli::wiring::tests::a_run_finds_an_npm_claude_off_its_path`),
    `wp10/worker-path-linux` (a coding job's `PATH` ends with the toolchain folders it lacks, which
    a run started at sign-in can, in scratch home folders and not with the real CLI,
    `eileen-harness::locate::toolchains::tests`, eight tests,
    `eileen-harness::session::tests::worker_path::off_windows_a_coding_session_gets_missing_toolchain_folders_last`
    and `eileen-cli::wiring::tests::a_run_has_the_toolchain_folders_its_path_lacks`),
    `wp10/run-job-linux` (a job asked for by voice in the real `eileen` writes its file and is
    announced, with the scripted `claude`, `eileen-shell-linux::it::run_job::e2e`, one test) and
    `wp10/jobs-folder` (a general job of a run in the usual data folder writes in a folder of its
    own in `~/.eileen/jobs`, `eileen-core::tests::folders`, two tests,
    `eileen-harness::component::job_folders::tests`,
    `eileen-shell-linux::it::path_places::a_job_in_the_jobs_folder_is_not_let_into_another_jobs_folder_or_the_rest_of_it`,
    and one run by hand, with stand-ins only and not with the real CLI;
    [jobs-folder.md](WP10-linux/jobs-folder.md)), none of which makes the slice pass.
- Acceptance 4 (the fuzz targets), partial.
  - Passes: WP10's first eight targets are declared in `fuzz/`, pass `lint-repo`'s check 17
    (#350), and replay their corpora on Linux in `logic-linux`, all in run 50107321285. The
    first three: `linux_mountinfo` (#32, #109; 11 seeds,
    `eileen-shell-linux::it::fuzz_corpus::linux_mountinfo_corpus_replays`), whose invariants #298
    extended to the mount parser's new fields with the seed `fuse-and-network`;
    `linux_proc_status` (9,
    `eileen-shell-linux::it::fuzz_corpus::linux_proc_status_corpus_replays`); and `desktop_entry`
    (24, `eileen-apps-linux::it::fuzz_corpus::desktop_entry_corpus_replays`), whose
    invariants #482 extended to the index's cleaned names, and which #449 keeps over the parser it
    moved into `eileen-dbus-linux`; #528 added the seed `exec-field-codes`, which `main`'s run
    50312908705 at 31dca73 replays with the 20 before it, and #538 (`wp10/open-with-systemd`) the
    seeds `exec-one-file-code` and `exec-markers-without-file-code`; `wp10/apps-entry-fixes`
    extends its invariants to a listed app's booleans and bus name, with the seed
    `numeric-booleans`.
    Five more: `linux_tzif` (#202, 25 seeds,
    `eileen-shell-linux::it::fuzz_corpus::linux_tzif_corpus_replays`), `thumbnail_text` (#459,
    17, `eileen-apps-linux::it::fuzz_corpus::thumbnail_text_corpus_replays`), `linux_uevent`
    (#471, 18, `eileen-shell-linux::it::fuzz_corpus::linux_uevent_corpus_replays`), and
    `linux_proc_stat` and `linux_sock_diag` (#486, 9 and 5,
    `eileen-supervisor::it::fuzz_corpus::linux_proc_stat_corpus_replays` and
    `eileen-supervisor::it::fuzz_corpus::linux_sock_diag_corpus_replays`). And `recent_xbel`
    (`wp10/recent-xbel-fuzz`, 15 seeds with `wp10/record-nits-w28`'s two, and one regression,
    `eileen-apps-linux::it::fuzz_corpus::recent_xbel_corpus_replays`), which also runs
    under property tests on any bytes and on its seeds mutated
    (`eileen-apps-linux::it::fuzz_corpus::recent_xbel_holds_for_any_bytes` and
    `eileen-apps-linux::it::fuzz_corpus::recent_xbel_holds_for_mutated_seeds`). And
    `linux_mime_database` and `linux_desktop_target` (`wp10/fuzz-mime-desktop-target`, 12 seeds
    and 42, `eileen-shell-linux::it::fuzz_corpus::linux_mime_database_corpus_replays` and
    `eileen-shell-linux::it::fuzz_corpus::linux_desktop_target_corpus_replays`), which also
    run under property tests on any bytes and on their seeds mutated
    (`eileen-shell-linux::it::fuzz_corpus::linux_mime_database_holds_for_any_bytes`,
    `eileen-shell-linux::it::fuzz_corpus::linux_mime_database_holds_for_mutated_seeds`,
    `eileen-shell-linux::it::fuzz_corpus::linux_desktop_target_holds_for_any_bytes` and
    `eileen-shell-linux::it::fuzz_corpus::linux_desktop_target_holds_for_mutated_seeds`). And
    `linux_mimeapps` (`wp10/fuzz-mimeapps`, 12 seeds,
    `eileen-shell-linux::it::fuzz_corpus::linux_mimeapps_corpus_replays`), with the same two
    property tests
    (`eileen-shell-linux::it::fuzz_corpus::linux_mimeapps_holds_for_any_bytes` and
    `eileen-shell-linux::it::fuzz_corpus::linux_mimeapps_holds_for_mutated_seeds`). And
    `audioserver_packet` (`wp10/audioserver-client`, 21 seeds, 25 since
    `wp10/audioserver-defaults`, whose entry runs the three info replies' decoders too, and
    checks a device's description since `wp10/audio-endpoints-defaults`, 31 since
    `wp10/audioserver-record`, whose entry runs the record stream's creation and event decoders,
    35 since `wp10/audioserver-playback`, with the playback stream's creation, requests and events,
    38 since `wp10/audioserver-subscribe`, with the event of the server's own change,
    39 since `wp10/capture-own-identity`, with a creation that names no source,
    `eileen-audioserver-linux::it::fuzz_corpus::audioserver_packet_corpus_replays`), whose row in
    section 4.7 is `wp10/audioserver-crate-row`'s, not yet fuzzed.
    The nine others, `audioserver_packet` counted with them, are exercised on stable by property
    tests in `logic-linux`, which are not the 10 minutes of `cargo fuzz` this item asks for
    (Missing): the seven of the `-linux` crates on any bytes and on their seeds mutated
    (`wp10/fuzz-entry-proptests`, and `wp10/audioserver-client` for `audioserver_packet`),
    `eileen-shell-linux::it::fuzz_corpus::linux_mountinfo_holds_for_any_bytes`,
    `eileen-shell-linux::it::fuzz_corpus::linux_mountinfo_holds_for_mutated_seeds`,
    `eileen-shell-linux::it::fuzz_corpus::linux_proc_status_holds_for_any_bytes`,
    `eileen-shell-linux::it::fuzz_corpus::linux_proc_status_holds_for_mutated_seeds`,
    `eileen-shell-linux::it::fuzz_corpus::linux_tzif_holds_for_any_bytes`,
    `eileen-shell-linux::it::fuzz_corpus::linux_tzif_holds_for_mutated_seeds`,
    `eileen-shell-linux::it::fuzz_corpus::linux_uevent_holds_for_any_bytes`,
    `eileen-shell-linux::it::fuzz_corpus::linux_uevent_holds_for_mutated_seeds`,
    `eileen-apps-linux::it::fuzz_corpus::desktop_entry_holds_for_any_bytes`,
    `eileen-apps-linux::it::fuzz_corpus::desktop_entry_holds_for_mutated_seeds`,
    `eileen-apps-linux::it::fuzz_corpus::thumbnail_text_holds_for_any_bytes`,
    `eileen-apps-linux::it::fuzz_corpus::thumbnail_text_holds_for_mutated_seeds`,
    `eileen-audioserver-linux::it::fuzz_corpus::audioserver_packet_holds_for_any_bytes` and
    `eileen-audioserver-linux::it::fuzz_corpus::audioserver_packet_holds_for_mutated_seeds`; and
    `eileen-supervisor`'s two on any bytes and on lines and answers as the kernel writes them
    (#486), `eileen-supervisor::fuzz_entry::tests::linux_proc_stat_holds_for_any_bytes`,
    `eileen-supervisor::fuzz_entry::tests::linux_proc_stat_holds_for_any_line`,
    `eileen-supervisor::fuzz_entry::tests::linux_sock_diag_holds_for_any_bytes` and
    `eileen-supervisor::fuzz_entry::tests::linux_sock_diag_holds_for_any_answer`.
    Built and fuzzed locally, outside CI (`wp10/fuzz-local-10m`): on 2026-12-18 at f8499449,
    under WSL2 on Ubuntu 24.04, `cargo fuzz run` ran each of the eight for 600 s with
    AddressSanitizer, from a copy of its seeds, and each ended with exit 0 and no crash input
    written, the first three among them: `linux_mountinfo` (1,209,336 runs),
    `linux_proc_status` (5,605,978) and `desktop_entry` (2,204,186). Measured, and not yet
    verified, has every target's figures and the run's conditions.
    In `long.yml`, eleven of the twelve targets the item names since #205, all but `recent_xbel`,
    ran clean for 10 minutes each on 2026-12-24, in run 51664957791 at 1f5e126b, the head of the
    owner's #1029, whose own result is a failure, for four other targets and `recent_xbel`
    ([real-speech-record.md](WP10-linux/real-speech-record.md), Measured).
  - Missing: `recent_xbel` clean for 10 minutes. That run found an input on which the bookmarks
    read a byte at a time differ from those read whole, a file that starts with a byte order mark;
    it is neither fixed nor in `fuzz/regressions/` yet. `audioserver_packet`, which the item does
    not name, was not in that run and has not been fuzzed. Whether a run on another package's
    branch meets the item is open: BUILD.md section 6.1 says a `long.yml` run on the package's
    branch meets a "clean for 10 minutes" line. The local run of 2026-12-18 above does not.
  - Advanced by: #205 (`wp10/tzif-fuzz-row`, merged), the amendment of section 4.7 and of this
    item that adds the nine newer targets, `recent_xbel`, `linux_mime_database`,
    `linux_desktop_target` and `linux_mimeapps` among them. Nothing open fixes `recent_xbel`'s
    input.

## Findings for other packages

The Linux lane runs other packages' branches before they merge (LINUX.md section 6). On
2026-10-21 it ran over WP0's unmerged base crates, `backup/wp0-base-crates` at ca336be: 305 of
305 tests passed, and clippy and cargo-deny failed, two problems that the Windows jobs cannot
show. Reading the guard's Linux memory code then found a third.
[LINUX.md section 10](../LINUX.md#10-what-the-linux-lane-found-already) has the detail. With the
three patches below, as commits on ca336be, that branch passes every Linux lane with 306 of 306
tests. WP0 fixed all three on its own branch, as this write-up proposed (c74a8c8, 06898a7 and
9f27f20), and #73 brought them to `main` (a67d096). The QoS test ends the boost with its scope, the
lock has section 4.1's tokio (1.53.3 by then, #59), and the guard reads commit headroom by
`vm.overcommit_memory` (`eileen-buildguard`'s `memory.rs`).

1. **A Linux-only clippy error** in `eileen-supervisor`. The test `an_audio_boost_reverts_on_drop`
   (`qos.rs` line 106) calls `drop(boost)`. Off Windows `AudioBoost` has no `Drop`, so
   `clippy::drop_non_drop` fails under `-D warnings`. The patch puts
   `cfg_attr(not(windows), expect(clippy::drop_non_drop, reason = "..."))` on that statement.
   Tested patch ready.
2. **A yanked pin.** `tokio` 1.54.0, BUILD.md section 4.1's pin, is yanked, so
   `cargo deny --locked check` fails. The patch pins 1.53.2 in the base crates' lock. #27 made
   the same change in BUILD.md section 4.1 and the root manifest. Tested patch ready.
3. **Commit headroom that Linux does not enforce** in `eileen-buildguard`. The guard reads
   `CommitLimit` minus `Committed_AS`, which can read 0 under default overcommit while gigabytes
   are free, and slot 0's rule then refuses every build. The patch applies the overcommit rule
   recorded below, with a unit test of both modes. Tested patch ready.

On 2026-10-25 WP10 reviewed #73's `eileen-trace`, the logging stack the Linux crates write
through, and confirmed 17 findings, numbered TR1 to TR18 with no TR14 among them. Each is fixed by
an amendment from WP10 with a regression test, or by WP0's #75:

| Findings | What was wrong | Fixed by |
|---|---|---|
| TR1, blocking | The core's log pruning deleted the other processes' log files | #79 |
| TR4, TR5, TR13 | The span-parent check reported parents that are there as missing, and its remote lookup was untested | #81 |
| TR3, TR8, TR12 | The ring dump redacted its own structure, a key header with no end line broke its JSON, and the ring's bound counted lines' lengths, not their allocations | #82 |
| TR7, TR11 | A card number followed by its expiry or CVV was not found; and a registered literal could never be removed (fixed by #75, with #88's regression test) | #88 |
| TR6, TR10, TR15, TR18 | A `log` record lost its origin, the PII scan missed Linux and WSL user folders and took dates for phone numbers; and the crate doc's Boundaries left out `thiserror` (fixed by #75, with #89's regression test) | #89 |
| TR2, TR16, TR17 | A logged `SpanTrace` showed `pii.` fields, the log writer's thread name was cut on Linux, and `init` could half install | #86 |
| TR9 | The console wrote on the logging thread, so a stopped terminal blocked it | #92 |

The same two pull requests, #86 and #92, also fixed what their own reviews found: `init` still
half installed under a scoped default, and at an exit with a full console buffer tracing-appender's guard printed to the same
stopped terminal and held the process. Found and not fixed: a span trace writes each span's
`at <file>:<line>` from static metadata, which for a registry crate's span is a path under the
build PC's home folder; and when the file sink's buffer is full at exit, tracing-appender prints
"Failed to send shutdown signal" on stdout, which carries a sidecar's protocol.

The same review of #73 confirmed findings in WP0's `eileen-supervisor` (SU1 to SU6), in
`eileen-rt` and `eileen-stdx` (PL7) and in `eileen-buildguard` (BU5). Each is fixed, or partly
fixed, by an amendment from WP10 with a regression test:

| Finding | What was wrong | Fixed by |
|---|---|---|
| SU1 | Dropping a `Child` killed only its leader, and nothing tied the children to the core, so a crashed core left them running | #106 |
| SU2 | `spawn_detached` dropped the guard without waiting on Unix, so an exited guard stayed a zombie that a liveness check by PID reported alive | #117 |
| SU3 | `try_wait` reaped behind tokio's back, and the drop later killed the freed PID by number | #106 |
| SU4 | On Linux a Claude session ran at the core's nice value | #115, for the nice value; its CPU share against the core under autogroup is the cgroup scope's |
| SU5 | stderr was piped but drained only when a caller asked, so a child writing more than the pipe holds blocked and `wait` never returned | #115 in part (an awaited `wait` on Linux drained it), then #118: `spawn` forwards stderr on every OS, on Windows from a named thread so that a quiet child holds no blocking-pool thread, and `ChildSpec::raw_stderr` hands a caller the raw pipe instead |
| SU6 | A child stayed in the core's session, so reading `/dev/tty` from a background group stopped it with `SIGTTIN` | #106 |
| PL7 | Thread names longer than the 15 bytes Linux keeps were cut: `<name>-worker` in `eileen_rt::runtime::build`, `eileen-log-writer` in `eileen-trace`, and `spawn_named` checks none | #105 for `eileen-rt`, #86 (as TR16) for `eileen-trace`; `eileen-stdx`'s half is still open (Planned, above) |
| BU5 | Off Windows cargo ran as a plain child at nice 0, a kill took cargo alone, and a killed `cargo xtask` left cargo building while its slot was already free | #108 |

The guard's fix, #108, leaves three limits, documented in the guard: a process that makes its own group or session
(cargo nextest runs each test so) leaves cargo's group and runs to its end; the build is not in
the terminal's foreground group; and a program `nice` cannot start exits 127 instead of failing
the spawn.

On 2026-11-10 WP10 built `MachineProbe` on Linux against the owner's draft #191, as #201, and
#191 merged on 2026-12-12 as f85d33e with the trait and contracts as #201 found them. #307
replaces #201 with the same change on `main`, and its "Suggested guidance changes" carry
what they say only for Windows: the sources of `load` and `watch`, what the facts' deadline
bounds, deadlines for `load` and `watch`, the adapters' driver field, how core classes are
numbered, the OS build's form and what battery saver is. Two points concern WP1's plan: on Linux
`commit_limit_mb` binds only under strict overcommit (the overcommit record below); and none of
the three fixture machines runs Linux, though the Linux probe expresses each of them but the
owner's shape's GPU and NPU memory, which it reads as 0 MB with a `degraded` entry that a plan
reading adapter memory must take as unknown.

For WP2, from reading #211's `PathProbe` on `main` for its Linux implementation (D86): the
trait's module doc said "Paths are strings as Windows writes them", and both rules of form
every probe applied pass Windows paths alone. `path_fully_qualified` passes a drive and root, a
UNC share or a path under `\\?\`, `\??\` or `\\.\`, so a Linux path such as `/home/<user>/x`
is `Refused` (`not fully qualified`) and `full_path` had to refuse it; `path_allow_listed` passes
drive and volume paths alone, so every method that opens a file had to refuse every Linux path.
`handler` takes an extension, and `shortcut_target` reads a `.lnk` file. A Linux probe that
kept the trait's contract as written could therefore classify nothing. Either the two rules got
a Linux form, or the trait stated its paths per OS; either was an amendment to WP2's
`eileen-platform` (AGENTS.md rule 8), and which one was for the pull request that builds
`PathProbe` on Linux to propose, with LINUX.md section 5's plan (Planned, above) and the points
below, and for WP2 and the owner to decide; #298's proposal follows the points. #516
(`wp10/path-rules-linux`, merged) took the first, both forms in `PathForm` (the paragraph from
#298, below), a choice of WP10's that is open to the owner's word (Progress).

For WP2, from LINUX.md section 5's plan for the Linux forms of the `ipc` module and `PathProbe`
(decision D86), written on 2026-11-10, before #211: suggestions for their interfaces, which can
stay neutral and still take the Linux forms behind the same names. For the `ipc` module (points
1 to 6) the owner's #213 was a draft then and `wp2/supervisor-callers` not yet opened; #213, #438
and #439 merged on 2026-12-14, and the paragraphs after point 12 say what #456 and #463 found of
each point on the interface they merged with. For `PathProbe` (points 7 to 12) #211's
trait is on `main` with none of them, so they are for the amendment the paragraph above calls
for:

1. **`Peer` from a connection.** Let a `PipeConn` give its peer (`client_peer()`,
   `server_peer()`) beside `Peer::open(pid, since)`. On Linux the connection carries the peer's
   pidfd (`SO_PEERPIDFD`), which leaves no window for a reused process id; opening by number
   leaves one from the client's `connect` to the accept, plus a clock tick, since
   `SO_PEERCRED` names the process as it was at the connect, `since` is read at the accept, and
   `/proc/<pid>/stat` counts a start in ticks.
2. **`since` stays the module's own.** Keep it a value of the module that `Peer` compares, not a
   wall-clock time in the interface: Linux compares a boot-clock start time with it, Windows a
   `FILETIME` from `GetProcessTimes`.
3. **Short names, and the folder from the caller.** `PipeServer::bind` takes a short name,
   such as `eileen-dispatch-<session>`, never a `\\.\pipe\` prefix: a Unix socket's address
   holds 108 bytes. A Windows pipe name is global, but a Linux socket needs a folder, which
   follows the data directory, `EILEEN_DATA_DIR` or `eileen run --data-dir` (BUILD.md 2.15),
   and the runtime cannot export the flag (`std::env::set_var` is banned), so a module that
   read the environment itself would bind elsewhere than `run/` under `--data-dir`. So `bind`
   and `write_user_only` can take the folder, an `IpcDir` the runtime makes once from its data
   directory (empty on Windows), and what the runtime hands a child as the pipe (the shim's
   `--pipe`, BUILD.md 2.5 and 3.3.9, and the speech process's) can be an opaque address that
   `PipeConn::connect` takes as given: the pipe's name on Windows, the socket's full path on
   Linux. Fixed now, before WP2's pull requests merge, it costs Windows nothing.
4. **An error for an unsafe folder.** Linux refuses to bind or write a token when its folder is
   not the user's with mode 0700, or when the runtime folder is missing (`XDG_RUNTIME_DIR`, or
   `/run/user/<euid>` without it). An `IpcError` variant for that, apart from `NameTaken`, keeps
   the incident plain.
5. **`tcp_client_pid` may name no process.** After a `fork` several processes hold one socket,
   where Windows' table names one owner, so an `Option` lets the Linux form answer that no single
   process owns it, which the endpoint refuses. Optionally it can answer the owner as a `Peer`,
   or something `Peer` is built from, rather than a bare number: the Linux walk already holds
   the owner's `/proc/<pid>` descriptor, itself a pidfd, which then leaves the TCP path no
   window for a reused process id either.
6. **What being in a job means.** On Linux a process could leave its job (its session, with
   `setsid`) but not join another, until `wp10/jobs-by-parents-walk` made a job what descends from
   its child by living parents, which a process can neither leave for outside nor join. So
   `PeerFacts.jobs`' doc and the role tests can say "in" without assuming it cannot be left; the
   tests that a worker's process is refused hold on both OSes. The cgroup scope does not change
   that: a same-user process can move itself out of a user scope as well.
   `ChildSpec::job_memory_limit_mb` and `breakaway_ok` do nothing on Linux until the cgroup scope,
   and `Child::memory_limit_hit` never resolves there, which their docs can say.
7. **`PathProbe`'s paths are the OS's.** BUILD.md section 3.4 said the trait's paths are strings as
   Windows writes them, until #516 had it say as the OS does, and the classifier's grammar (drives,
   UNC, `\\?\`) was Windows' alone until `wp10/path-classes-linux`, and `place`'s until
   `wp10/path-places-linux`; on Linux a fully qualified path starts with `/`. `full_path` can apply
   `..` only where the OS reads it lexically: POSIX resolves it after the link before it, so the
   Linux probe leaves it to `final_path`. The claude CLI's file tools, Node code, may still read
   `..` by string (`path.resolve`), so the Linux probe answers `Refused` for a path in which a `..`,
   read by string, removes a component that is a symbolic link, where the two readings name
   different files; `FakePathProbe` can answer so for such a row. `FinalPath`'s missing parts never
   hold `.` or `..` on either OS (Windows' `GetFullPathNameW` removed them; Linux's `final_path`
   applies them within the missing parts), which `FakePathProbe` can keep as an invariant, so the
   classifier's tests never meet a missing part that climbs out of the folder it was found under.
   But on Linux the missing parts are not always missing: a path in a process's folder of `/proc`
   (`/proc/<pid>/`, `self`, `thread-self`) comes back unopened as existing `/` with its components
   as the missing parts, which may exist, so that the classifier sees the path and applies
   `Credential`. The classifier classes such an answer by the path alone and never takes missing
   parts to mean "does not exist yet" (to allow a create or skip the link and shortcut checks), and
   the fake keeps a row of that shape.
8. **`link_names` with the count.** Linux cannot list a file's other names, so its probe
   answers `Refused` for a file that is not a folder and has more than one link, and needs
   nothing from WP2 for that. If `link_names` answered the link count beside the names found,
   the classifier could take fewer names than the count as `Unknown` on any OS: an improvement,
   not a dependency.
9. **`runs_code` needs more than the extension's handler.** On Linux the program that opens a
   file follows its MIME type, which GIO may take from the file's first bytes, and scripts are
   often extensionless, so `runs_code` cannot rest on the extension's handler there: it needs
   whether the file is executable (its mode bits) and its type. The neutral runtime reads the
   OS only through `PathProbe`, and `handler(extension)` answers a program and a command, so
   #211's trait needs one of: `handler` takes the path, so the Linux probe can read the mode
   and the sniffed type; `FileHandler` gains the MIME type and a `runs_code` hint; or a small
   `is_executable(path)` method. Until the trait carries one, `runs_code` on Linux rests on the
   extension alone, and an extensionless executable script is not marked as running code
   (LINUX.md section 5).

   Looked at again for `wp10/open-linux-code-files`: `PathFact` carries `runs_code`, a `bool` with
   no word for "not known", and none of `PathProbe`'s seven methods answers a file's mode or
   whether a name is a file or a folder, so `eileen-apps` cannot tell `~/job/run`, a program, from
   `~/job/src`, a folder, and opens both at tier 1. The smallest interface that closes it is one
   method, with no change to `PathFact`: `fn executable(&self, path: &str, deadline: Deadline) ->
   Result<bool, PlatformError>`, on Linux true for a regular file with any execute bit whose type
   is `application/x-executable`, one of its subtypes (a script's among them) or
   `application/x-sharedlib`, and `Ok(false)` on Windows, whose extensions say it. The runtime sets
   `runs_code` for `Ok(true)` and gives the name the class `Unknown` for an error, which
   `open_path_tier` takes to tier 2, HUD only. The bit alone would ask about every document on a
   drive that keeps no modes, such as WSL's `/mnt/c`, where `win.ini` is `r-xr-xr-x`. What it costs
   until then: GNOME Files 46 starts such a file at a double click unless it is text, but the
   portal `eileen-apps-linux` opens files through hands a file to its type's default app and starts
   no file itself (xdg-desktop-portal 1.18, `open-uri.c`), so the file runs only where an app
   registered for programs runs it.
10. **`share` needs no change, but `link_names` covers folders.** No Linux path has a host and
    a share. A network mount whose source names this machine, and a FUSE mount a user made, are
    `final_path`'s `Refused` on Linux, which the classifier already takes as `Unknown`; another
    host's network mount is read within the deadline. A second mount of a local file system
    (a bind mount, WSLg's `/mnt/wslg/distro`, an ostree `/sysroot`) gives a folder second names
    as well as a file, and no one name is the one the path classes are written against, so the
    Linux `link_names` answers every name, a folder's included. Two things follow for the
    classifier: it asks `link_names` about the existing part of every final path, folder or
    not, and joins the missing parts to each name; and its rule for combining names decides
    what WSLg and ostree cost. There every file under the home has a second name that is
    `Elsewhere` (tier 2), so BUILD.md section 2.12's rule, that a file with more than one name
    takes the strictest class, asks about every job-folder call. A rule that would keep the
    protection without that cost: a name takes another name's class only when that class is
    tried before `JobFolder` in section 2.12's order or is `EileenData` (`Credential`,
    `BrowserProfile`, `GitInternals`, `SkillSnapshot`, `Notes`, `EileenData`), and another name's
    `Toolchain` or `Elsewhere` changes nothing. It also changes Windows' hard links: a job-folder
    link to a file that is only `Elsewhere` would be read at tier 0 without `private_read`. So it
    is not WP2's choice inside the classifier but an amendment of section 2.12 (AGENTS.md rule
    8), for the owner to accept; until then the classifier keeps the strictest class across
    names, the Linux probe still answers every name, and WSLg and ostree pay the questions.
11. **`shortcut_target` by a per-OS shortcut kind, with a typed answer.** On Linux the shortcut
    is a desktop entry (`.desktop`), both the `.lnk` form and the `.url` form: `Type=Link` names
    a `URL`, and `Type=Application` an `Exec` command line with field codes. Section 2.12's
    classifier asks `shortcut_target` by the `.lnk` and `.url` extensions, and section 3.4's
    answer is one string, a `.lnk` file's target, so on Linux the target was never classified,
    and if it had been asked, `env FOO=1 /usr/bin/x %U` would have been joined to the job folder
    as a relative path. So the classifier can ask by a shortcut kind the probe or a per-OS table
    gives (`.lnk` and `.url` on Windows, `.desktop` on Linux), and the answer can say whether it
    is a path (a `.lnk`'s target, a `file://` URL decoded), a URL (taken as a `.url` is) or a
    command line (an `Exec`, which sets `runs_code` and is never classified as a path). The
    classifier never asks it about a symbolic link, which `final_path` already follows. Since
    `wp10/path-places-linux` `place` asks it about a `.desktop` file in Linux's form and places the
    one string it gets, which can only make a call stricter; the typed answer is still open.
12. **The null device as a redirection target.** On Linux every path in `/dev` is `Refused`,
    so `Unknown`, and redirections are path positions, so `2>/dev/null` and `>/dev/null`, in a
    large share of the CLI's Bash commands, make each such command tier 2, HUD only; Windows'
    `NUL` is `Unknown` under section 2.12 as well. A fixed tier-0 rule for the null device by its
    literal name as a redirection target on both OSes (`/dev/null`, `NUL`), applied before any
    probe, would remove that cost; it changes section 2.12, so it is an amendment for the owner
    to weigh, and until then Linux pays it knowingly.

For the owner, from `wp10/shell-linux-component`, the shell's component for `eileen run` on
Linux: it shows toasts, and leaves out the tray, the hotkeys, the dictation key, notification
actions and mute. Each of them would reach the core as an input (`Input::User`: `SetMute`,
`ToggleMute`, `Approve`, `Deny`, `DictationKey`), and BUILD.md sections 2.5 and 2.9 count
approve, deny and unmute only when they came from a device, which nothing on Linux shows: any
program on the session bus can call the tray menu's `Event` or the tray item's `Activate`, a
`GlobalShortcuts` press names no device, and input injected through libei fires a shortcut as a
keyboard does. Muting needs no proof: the owner's `WinShell::start` reports `SetMute(true)` for
a press or a click nothing vouches for (#586, #590), and since `wp10/shell-mute-inputs`
`LinuxShell::with_inputs` turns the mute hotkey's press and the tray's mute item into
`SetMute(true)` alone in the same way, which the shell component sends to the core since
`wp10/shell-component-mute`. So the finding was then about unmute, approve and deny: until
`wp10/portal-press-unmutes` nothing on Linux was a way to unmute, and the rule had no Linux form
to say which of those inputs may reach the core and from which source.
`ShellHost` still hands no press or click to the core: the owner's Windows answer is a
sink given to the shell's constructor, not a trait method (CS15, below). The proposed record
"The device rule on Linux: what may unmute, approve and deny" (Decisions to record,
`wp10/device-rule-linux`) says what can make each of these inputs and recommends that the
portal's press of the mute hotkey unmute, with approve and deny by voice alone and the tray
mute-only. WP10 has taken that recommendation, as its Status line says, and
`wp10/portal-press-unmutes` builds it.

For WP2, from `LinuxPathProbe` (#298): `FakePathProbe` applied Windows' rules of form
(`path_fully_qualified`, `path_allow_listed`) to every path, so it refused `/home/u/job/x`, and the
classifier's table tests could hold no Linux row. #516 (`wp10/path-rules-linux`, an amendment,
merged) gives both rules Linux's form (`PathForm::Linux`, the target OS's as `PathForm::NATIVE`) and
the fake either form (`FakePathProbe::new(PathForm::Linux)`), and has BUILD.md 3.4 say paths are
strings as the OS writes them (on Linux absolute from `/`, section 2.12), with `full_path` on Linux
keeping `..`, which `LinuxPathProbe`'s `final_path` applies on its walk. `classify` takes a form too
since `wp10/path-classes-linux`: Linux's has the one root `/`, compares names as written where a
match can lower a tier and in any case for tier 3, and the `paths::tests::linux` rows hold it on
every OS. `place`, whose move #686 proposed ("The runtime's path classes on Linux", Decisions to
record), takes the form since `wp10/path-places-linux`. And `final_path`'s answer for a process's
folder of `/proc` is the root with its components missing, which may exist, so the classifier
classes that answer by the path alone, as `Credential`.

The first conformance suites (#299, LINUX.md section 6) ran on `eileen-platform`'s fakes and
the Linux backends, and found where the fakes, the backends and the docs disagree. `LinuxMedia`
answered `Unavailable` for a control of a player that is not on the bus, which that pull request
fixes to `NotFound`. The rest are WP0's:

| Finding | What the suites found | Suggested |
|---|---|---|
| CS1 | `FakeMediaSessions::control` records a control of a session it does not list and answers `Ok`, where the action reached nothing. `PlatformError::NotFound` is "the window, element, app or file is gone or never existed", the doc the suite's case cites, since `MediaSessions::control`'s doc ("Sends `action` to `session`") says nothing of it | The fake answers `NotFound` for a session it does not list, and `MediaSessions::control`'s doc says so. Its case asserts the break until then, with `FIXME(CS1)` |
| CS2 | `FakeShellHost`'s session locks only through `lock_workstation` and never unlocks, and one count stands for both of its holds, so a test can neither show `session_locked` following the session nor tell a display hold from a system one | A `set_locked` on the fake, and the two holds counted apart |
| CS3 | `MediaSessions::subscribe`'s doc, "calls `sink` with every change", says neither whether the sink first takes each session's state nor how a session that leaves reaches it. `LinuxMedia` sends both, the last state with `playing` false; `FakeMediaSessions` sends neither | The doc says which; the suite checks neither until it does |
| CS4 | The suites' home is `eileen-platform`, beside the traits and their fakes, where every OS's implementation can run them | An amendment of BUILD.md section 3.4 and of `eileen-platform`: a `conformance` module behind a feature, holding `tests/conformance/` of `eileen-apps-linux`, `eileen-audio-linux` and `eileen-shell-linux` as they are, `verdict.rs` once, their `use eileen_platform::` lines becoming `use crate::` |
| CS9 | `MediaSessions::sessions`' doc, "Every session the OS lists", gives the suite no rule for a session the OS lists that cannot be read within the call's deadline. `LinuxMedia` leaves out a player that never answers, or whose owner the bus never gives (`wp10/mpris-listing-bound`), so one stalled app hides no other | The doc says what a listing answers for such a session; the suite checks it once it does |

The `Apps` and `RecentSources` suites (#452) found one more WP10 bug, fixed there: `LinuxApps`
answered `Unavailable` for a launch of an app uninstalled since its last index, and for a path
opened with one, where the app is gone (`NotFound`). Two more are WP0's:

| Finding | What the suites found | Suggested |
|---|---|---|
| CS5 | `FakeApps` starts no process and answers 1000 and up, so no test can tie `launch`'s answer to the app; it launches an entry its index no longer lists and opens a path that names nothing, answering `Ok` to both, where `PlatformError::NotFound` is "the window, element, app or file is gone or never existed"; and it records a path opened with an app without the app. `Apps::launch`'s and `open_path`'s docs say nothing of an app or a file that is gone | The fake gives each launched app a process id a test can read, answers `NotFound` for an entry its index does not list and for a path a test has not made, and records the app a path is opened with; `launch`'s and `open_path`'s docs name `NotFound`. Their cases assert the breaks and the unchecked steps until then, with `FIXME(CS5)` |
| CS6 | `FakeRecentSources` keeps an item per opening, so a file opened twice is listed twice, once at an opening that is not its last (`RecentItem::opened_at`: "When it was last opened"); its `watch` hands the sink every file, whatever its `roots`; and its `thumbnail` answers `None` for every item, with no way for a test to give it one | The fake keeps one item per path, at its last opening, hands a watch only the files under its roots, and takes a thumbnail per item from the test; `recent`'s doc says a file is listed once. Their cases assert the breaks and the unchecked step until then, with `FIXME(CS6)` |

The `SystemMemory` and `MachineProbe` suites (`wp10/conformance-machine`) found no case that a
backend or a fake breaks: CS7 and CS8 are what the two traits' docs leave open, which the cases
step around and cite. CS19 is a third such point, and CS20 one of the machine's identity, which
no case can see; both are WP0's, from reading the neutral crates (`wp10/neutral-crate-findings`),
and CS17 and CS18 are #511's and #513's. CS20 is with CS17, the other `MachineIdentity` point,
below, since #511 merged first.

| Finding | What the suites found | Suggested |
|---|---|---|
| CS7 | `MemoryPressure::paging_kb_s` is "the hard-fault paging rate over the last 30 s", but the runtime's sampler takes a sample every 5 s and averages its own 30 s windows from them (`eileen-runtime`'s `sampler`), and `LinuxSystemMemory` and `MacSystemMemory` give the rate since the sample before. And `paging_limit_kb_s`, "the effective `memory.max_paging_kb_s`", is the runtime's, which the sampler sets over whatever the implementation gave, though neither the field's doc nor `SystemMemory::sample`'s says so | `paging_kb_s`'s doc says what one sample covers, and `SystemMemory::sample`'s that `paging_limit_kb_s` is left to the runtime. Until then the paging case samples 30 s apart, where both readings agree, and no case checks the limit |
| CS8 | `MachineFacts::degraded`, "The facts that could not be read: unknown, never reported as zero", sets no form for an entry and no value for the field it names: `LinuxMachineProbe` starts each entry with the fact's name ("commit limit: ...") and leaves the field 0. And `MachineProbe::load` takes no deadline, though its power state can wait on a battery's `status`, which runs the embedded controller's ACPI methods; `LinuxMachineProbe` bounds it at `eileen-dbus-linux`'s `DEFAULT_DEADLINE` itself | `degraded`'s doc says how an entry names its fact and what the field holds meanwhile; `load` takes the caller's `Deadline` as `facts` does, or its doc says the implementation bounds it. Until then the degraded case takes an entry to name a fact when it holds the fact's name, and no case holds `load` |
| CS19 | `MachineProbe::load` is "CPU busy percent since the last call (`GetSystemTimes` deltas)", which leaves the first call's span open. `MacMachineProbe` gives the share since the probe was made, since `MacMachineProbe::new` primes its ticks, and so does `LinuxMachineProbe` since `wp10/machine-probe-primed`, whose `new` reads `/proc/stat`'s counters once as the first call's baseline, where it gave the share since boot; a Linux probe made where that read failed primes nothing, and its first share still covers the time since boot (`eileen-shell-linux::it::machines::the_first_load_is_the_busy_share_since_the_probe_was_made`, `eileen-shell-linux::it::machines::a_probe_made_without_proc_stat_gives_the_share_since_boot_first`). `FakeMachineProbe` gives the load a test sets | The doc says what the first call covers: the time since the probe was made, as on macOS and Linux, which keeps a probe made long after boot from giving the boot's average as the load, or no reading at all. Until then the busy-share case makes a first call that the next counts from and judges the later ones alone, and the other load case judges the first only as a percent from 0 to 100, on every stage, since the case is the trait's and not Linux's |

On `FakeSystemMemory`, which gives back the samples a test queues, the stage stands in for an OS
and queues the sample its state gives, and on `FakeMachineProbe` it sets the load, the power state
and each change, so a fake that gives back what it was given keeps those cases whatever the rules
say: there they check the fakes' queue, deadline and watchers. `FakeMachineProbe` cannot run the
degraded case, since it gives the facts a test sets whole.

The `PathProbe` suite (`wp10/conformance-path-probe`) found one WP10 bug, fixed there:
`LinuxPathProbe::short_path` answered `None` for any absolute path without reading it, so
`/dev/null`, a link into `/proc` and a file on a FUSE mount a user made were answered where the
trait's doc has every method that opens a file refuse a path off the allow-list, and no deadline
bounded it (`eileen-shell-linux::it::paths::short_path_refuses_what_the_walk_refuses_and_is_none_for_the_rest`),
and answered `None` for a path with a missing part, where the trait's doc speaks of "an existing
path" and `link_names` and `shortcut_target` answer `NotFound`
(`eileen-shell-linux::it::paths::short_path_of_a_path_with_a_missing_part_is_not_found`). Three
more are WP2's, whose trait and fake they are (BUILD.md section 6.4):

| Finding | What the suite found | Suggested |
|---|---|---|
| CS10 | `PathProbe::link_names` is "Every name of an existing file ... more than one when it has hard links", but Linux gives a file's link count and no call that lists its other names, which only a walk of the whole file system finds, so `LinuxPathProbe` refuses a file that is not a folder and has more than one link (LINUX.md section 5), which the caller takes as `Unknown` | The doc lets a probe refuse a file whose other names the OS cannot list, or the trait carries the link count (point 8 above), so the classifier can say why. Until then the hard link case asserts the break on both Linux stages, with `FIXME(CS10)` |
| CS11 | `PathProbe::shortcut_target`'s doc says what a shortcut answers, not what a file that is not one does: `FakePathProbe` answers `None`, as for a shortcut that names no file, and `LinuxPathProbe` refuses it ("not a desktop entry"), which the caller takes as `Unknown` | The doc says which. Until then the case checks only that no target is answered |
| CS12 | `PathProbe::final_path`'s doc says nothing of a `..` after a symbolic link, since `full_path` removes every `..` by name on Windows; on Linux `full_path` keeps it, and the kernel and Node's `path.resolve` read it differently where the link's target is in another folder than the link. `LinuxPathProbe` refuses every `..` that removes a link by name, where the two readings reach one file too (LINUX.md section 5), which the caller takes as `Unknown` | The doc says that a `..` after a link names no file other than one every program reaches, and lets a probe refuse it. Until then the case asks `Refused` where programs reach two files, and the file's final path or `Refused` where they reach one |

On `FakePathProbe`, which reads no OS, the stage stands in for Windows and sets each answer, so a
fake that gives back what it was set keeps those cases whatever the rules say; there they check
the fake's two rules of form, its simulated time and its unset answers. It cannot run the mount
cases, since it answers by the path alone; Windows reaches another host's files by a UNC path,
which the allow-list case covers, or by a drive letter mapped to a share, which `WinPathProbe`
refuses (CS21, below).

Reading the suite beside `WinPathProbe` (#445, merged on 2026-12-20 as 1a3cffd2;
`wp10/pathprobe-suite-both-oses`) found two more that the trait leaves to each OS, both WP2's,
where the Windows probe would break a case written for Linux's answers:

| Finding | What the suite found | Suggested |
|---|---|---|
| CS21 | Another host's network storage. The trait's doc keeps a probe to the allow-list "because ... opening a UNC path starts a connection with the user's credentials", and neither it nor section 2.12 says what a drive or mount that reaches another host answers. `LinuxPathProbe` walks a kernel network file system whose source names another host, within the call's deadline, whoever mounted it (its source is root's or root's fstab's, so no user can point it elsewhere), and refuses one whose source names this machine and every FUSE mount a user made (LINUX.md section 5). `WinPathProbe` enters a drive only when it names a local volume and refuses every other, a drive mapped to another host's share among them, as "the drive is not a local volume" (`crates/eileen-shell-win/src/paths.rs:264-293`, `NOT_LOCAL` at `:335-337`). The mount case asked every probe to walk it | The owner settles it in the amendment of section 2.12 that WP2's record proposes (`docs/wp/WP2-runtime.md`, under its path probe: "the allow-list admits a drive path only when its drive names a local volume"), worded per OS or as point 37 below suggests. Until then each stage declares its OS's rule (`MountRule`) and the mount case checks it: `Walked` on both Linux stages, `Refused` on the fake, which lacks the mount |
| CS22 | `link_names` ("every name of an existing file") and `short_path` ("the short (8.3) form of an existing path") do not say which error a path with a missing part answers, nor whether a path with a link on it is answered for the file it reaches. `WinPathProbe` takes only a path its walk finds unchanged and answers `Refused` ("not a final path") for a missing part, a link or a substituted drive (`exact`, `paths.rs:339-351`, which both call at `:117-140`); `LinuxPathProbe` answers `NotFound` for a missing part, as `PlatformError::NotFound` reads, and follows the links. `shortcut_target` is `Unavailable` on Windows until the shell's COM thread (`:160-166`) | The docs name the error for a missing part and say whether a link on the path is followed or refused. Until then the missing-file case asks `NotFound` of all three, as `PlatformError`'s doc reads, so a Windows stage's test asserts its break at `link_names` |

The `RecentSources` suite's `thumbnail` cases (`wp10/conformance-recent-thumbnail`) found no WP10
bug, and no case `FakeRecentSources` breaks beyond CS6: it keeps no thumbnail, so its cases that
need one are unchecked. Two more are WP0's, what the trait leaves open:

| Finding | What the suites found | Suggested |
|---|---|---|
| CS13 | `RecentSources::thumbnail` takes no deadline in `eileen-platform`, though BUILD.md section 3.4 gives it the caller's (`thumbnail(&self, item, edge_px, deadline)`, "Reads the file or the thumbnail cache, both possibly on another machine"), and `FakeRecentSources` keeps no simulated time, where section 3.4 has the fakes of these methods keep it on `eileen-stdx`'s `ManualClock` "so a test can answer within a deadline or pass one without sleeping". `LinuxRecent` bounds the reads at `eileen-dbus-linux`'s `DEFAULT_DEADLINE` itself. So the two deadline cases keep the implementation's own deadline, and the held one is unchecked on the fake, as it is on both Linux stages, which cannot hold a read | The trait takes the caller's `Deadline` as section 3.4 writes it (the owner's #77 changes the signatures), and `FakeRecentSources` keeps simulated time, so the held case passes a short deadline on the fake. Until then, `FIXME(CS13)` |
| CS14 | `RecentSources::thumbnail`'s doc, "The shell's thumbnail of `item`", does not say what an item that names no file answers, a file deleted since `recent` listed it or a path where none ever was: none, as the `Option` gives an item without a thumbnail, or `NotFound`, as `PlatformError::NotFound` reads ("the window, element, app or file is gone or never existed"). Nor does it say whether an item `recent` did not list has a thumbnail. `LinuxRecent` answers none for the first, since the Thumbnail Managing Standard reads no thumbnail of a file its reader cannot read, and the cache's thumbnail of any path for the second; `FakeRecentSources` none for both | The doc says which for each, and that the thumbnail keeps the shell's shape, which the shape case reads from "on its longer side". Until then the case takes none or `NotFound` for an item that names no file, a path where no file ever was among them, which `recent` never listed and which is judged only as none or `NotFound`; no case asks for the thumbnail of an unlisted item that names an existing file whose thumbnail the cache keeps |

The rest of the `ShellHost` suite (`wp10/conformance-shell-tray-autostart`): the tray, the
hotkeys, the input watch and the sign-in entry found no case that `LinuxShell` or the fake breaks.
CS15 and CS16 are what the fake and the trait's docs leave the cases to step around; they follow
CS9 (#466), CS10 to CS12 (#479) and CS13 and CS14 (#487).

| Finding | What the suite found | Suggested |
|---|---|---|
| CS15 | `FakeShellHost` records each hotkey and gives a test no way to read one or to press its chord, and refuses only a chord registered through itself, so on the fake no case can show a hotkey heard, nor one refused for a chord another app owns. `ShellHost` itself hands no press to anyone: no method takes a sink for it (Still open, above), so a stage reads a press where its implementation reports it, `LinuxShell::with_events` on Linux. The owner answered this for Windows with a sink given to the shell's constructor, `WinShell::start(on_input)` (#586, #590), not with the trait, and `LinuxShell::with_inputs` is Linux's twin (`wp10/shell-mute-inputs`); the fake still takes no press | The fake takes a press of a chord from a test and reports the hotkey's id to a sink the test reads, and takes a chord as another app's; the trait says where a press goes. Until then the two hotkey cases and the input watch's case that presses a chord are unchecked on the fake, with `FIXME(CS15)` |
| CS16 | `register_hotkey` "fails if another app owns the chord", which no Linux desktop lets it do: the `GlobalShortcuts` portal settles a clash in its dialog and tells the app nothing, so `LinuxShell` answers `Ok` (LINUX.md section 4) | The doc says that a desktop which settles a clash itself answers `Ok`, the user's choice reaching the implementation's own report of what is bound (`LinuxShellEvent::ShortcutsBound` on Linux). Until then the case is unchecked on both Linux stages, with `FIXME(CS16)` |

The `MachineIdentity` suite (`wp10/identity-suite`) found no case that `FileMachineIdentity` or
the fake breaks. CS17 is what the trait's doc and the fake leave the cases to step around, and is
WP0's, whose trait, fake and `machine` module they are. CS20, from reading the neutral crates
(`wp10/neutral-crate-findings`), is WP0's too, a transient id that no case can see:

| Finding | What the suite found | Suggested |
|---|---|---|
| CS17 | `MachineIdentity::os_machine_id`'s doc, "The id, or `None` when the OS has no usable one", says neither what form an id takes nor which ids are unusable: `FileMachineIdentity` answers `normalise_os_id`'s form, 32 lower-case hex digits, and `None` for an `uninitialized`, empty or all-zero file and where both files are missing, and `MacMachineIdentity` the same form, and `None` for an all-zero UUID, but nothing asks it of another implementation. Nor does the doc say that a store that cannot be read is an error, never `None`, which would give the install-id-only hash and change the machine's hash silently; `FileMachineIdentity` answers an error there (`machine.rs`: "a real read failure, which the runtime reports instead of silently changing the machine's hash"), and `FakeMachineIdentity` has no error to answer, so neither the suite nor a caller's test can give it a read that fails | The doc says that an id comes in `normalise_os_id`'s form, that an id `normalise_os_id` rejects counts as none, and that a store that cannot be read answers an error, never `None`; the fake can be set to answer an error. Until then the unreadable store's case is unchecked on the fake, with `FIXME(CS17)`, and Linux's stage checks the form and the unusable ids as properties of `FileMachineIdentity`, not as the trait's rules |
| CS20 | `FileMachineIdentity` (`machine.rs`) answers the id in `etc/machine-id`, then in `var/lib/dbus/machine-id`, whatever the file is. Where `/etc` is read-only at boot and its `machine-id` empty, systemd bind-mounts a temporary file with the id over it ([machine-id(5)](https://man7.org/linux/man-pages/man5/machine-id.5.html)), on a memory file system such as tmpfs, and commits the id to disk only once `/etc` turns writable ([systemd-machine-id-commit.service(8)](https://man7.org/linux/man-pages/man8/systemd-machine-id-commit.service.8.html)). On an image whose `/etc` stays read-only, a stateless or kiosk image, the id is new at each boot unless systemd took it from a stable source, such as a virtual machine's DMI product UUID. `normalise_os_id` takes it as usable, so `machine_hash` changes at each boot and the fleet sees a new machine. #511's reads all come within one boot, so no case sees it | `FileMachineIdentity` takes an id read from an `etc/machine-id` that is a mount point of its own on a memory file system as none, so the hash falls back to the salt and the install id, which persist (a sandbox's bind mount of the host's file, as Flatpak makes, comes from the host's disk and stays usable); or the trait's doc says that a transient id counts as none, and each OS's form finds its own. Until then such a machine's hash changes at each boot |

The `SecretStore` suite (`wp10/secret-store-suite`) runs on `FakeSecretStore` alone, since no
Linux store is on `main` (#111 builds one), and found no case the fake breaks. CS18 is what the
trait's docs and the fake leave the cases to step around, WP0's; it takes the number after
`wp10/identity-suite`'s CS17.

| Finding | What the suite found | Suggested |
|---|---|---|
| CS18 | `SecretStore`'s docs do not say which names a store takes: `FakeSecretStore` stores under any string, the empty one included, and #111's `LinuxSecretStore` answers `Invalid` for an empty name or one holding U+0000, which no D-Bus string may hold. And `FakeSecretStore` never fails, with no way for a test to give it an error to answer, so no test on it can show what a caller is told by a store that refuses, as a locked keyring does | The trait's doc says which names every store takes, at least none empty and none holding U+0000, and that any other is `Invalid`; the fake refuses the same names, and takes from a test an error for its calls to answer. Until then no case asks for another name, and the refused call's case is unchecked on the fake, with `FIXME(CS18)` |

For WP2, from building the Linux forms of the pipes on `main` (`wp10/ipc-linux-pipes`, D86),
on the interface #213 and #438 merged with: what the code shows of the points above, and two
more. Point 3 stands: `bind` and `connect` take a name only, so the Linux form reads
`XDG_RUNTIME_DIR` itself (absolute, or `/run/user/<euid>` when it is unset, empty or relative,
since `wp10/ipc-runtime-dir-fallback`), and `EILEEN_DATA_DIR` and `eileen run
--data-dir` do not move the sockets until the interface takes the folder and an opaque
address, a change to WP2's signatures. Point 4 stands: a missing runtime folder is
`Os { call: "open" }` at `bind` and at `connect` (an unset or relative
`XDG_RUNTIME_DIR` was `Os { call: "getenv" }` before that branch), and a folder that is not the
user's alone is `Os { call: "fstat" }` with `PermissionDenied`. Point 2 went the other way:
#438 makes `Moment::now` count the wall
clock in Windows file time on every OS (`tests::callers::a_moment_counts_from_1601_in_100_ns_steps`),
so on Linux `since` is that clock. A Linux process's start is in clock ticks since boot, so
`wp10/ipc-linux-callers`' `Peer` bridges the two through the boot's wall time, which a step of
the wall clock between `since` and the check moves (forward refuses, back passes), where on
Windows a step before `since` does. A `Moment` that counts the boot clock on Linux (`CLOCK_BOOTTIME`, which no
one can set), as the plan and #290 had it, would compare without that; it changes #438's rule
for every OS but Windows, so it is WP2's call, and the Linux `Peer` follows whichever it takes.

13. **One name length for both OSes.** A socket's address holds 108 bytes, so on Linux a name
    over 85 bytes fails at `bind` with `ENAMETOOLONG`, where `MAX_PIPE_NAME` allows 128. At 80,
    every valid name would be valid on both, and a longer one `BadName`.
14. **The name rule apart from the Windows path.** The check lives in `pipe_path`, which also
    builds `\\.\pipe\<name>`; the Linux form calls it and drops the path. A neutral check would
    serve both.

For WP2, from `LinuxPathProbe::shortcut_target` (`wp10/path-probe-desktop-entries`): on Linux the
method reads a desktop entry where the trait's docs say a `.lnk` file, and its one string carries
three kinds: a path (a `Link`'s `file:` URL, decoded), a URL (any other `Link`) and a program (an
`Application`'s first `Exec` argument, never looked up in `PATH`), whose own arguments may name
what runs (`env FOO=1 /usr/bin/x`, `flatpak run org.example.App`, `sh -c ...`). Point 11
above (#200's plan) asks for a shortcut kind per OS and an answer that says which kind it
is; for an `Application` that answer can carry the arguments too, so the classifier sets
`runs_code` and never takes the program alone for what runs.

For the owner, from the same pull request: AGENTS.md gives every parser of untrusted input a
fuzz target. The reading of a desktop entry's target (a `file:` URL's decoding, the `Exec`
program's unquoting, the rule against a key written twice) and, since `wp10/path-probe-handler`
reads them, the MIME database's reading have theirs in `eileen-shell-linux` since
`wp10/fuzz-mime-desktop-target`, before their rows, as `recent_xbel` (check 17 reads no table).
The 4.7 rows and the CODEOWNERS corpus lines are there since #205: `linux_desktop_target`, a
desktop entry file into `shortcut_target`'s reading and `handler`'s reading of an application,
and `linux_mime_database`, an extension and `globs2`, `aliases` and `subclasses` files into the
MIME database's reading, `fnmatch`'s globs among it, both WP10 (`eileen-shell-linux`). So do
those of `linux_mimeapps` (`wp10/fuzz-mimeapps`), a MIME type, an `aliases` file and
`mimeapps.list`, `defaults.list` and `mimeinfo.cache` files into the parser's MIME-type mode,
which `desktop_entry` does not reach, and the groups and IDs `handler` reads, WP10
(`eileen-shell-linux`) too. `keyfile::exec_args`, which
`LinuxApps::launch` reads an `Exec` line with (`wp10/apps-launch-systemd`), runs inside
`desktop_entry`, so it needs no row. And BUILD.md 3.1's note
says `eileen-dbus-linux` holds the D-Bus helpers; since #298 it also holds `bounded`, and since
#449 the desktop entry parser (`keyfile`), which an amendment of the note can name.

For WP2, from `LinuxPathProbe::handler` (`wp10/path-probe-handler`): on Linux the method takes
an extension as a `.` and a name (`.py`, `.tar.gz`), as `AssocQueryStringW` takes `.py`, and
answers the default application's `Exec` program and `Exec` line with its field codes as
stored (`vim`, `vim %F`), where Windows answers a full path and a command with `%1`. The
program may be a bare name looked up in `PATH` or a wrapper whose own arguments name what runs
(`env`, `flatpak run ...`), as `shortcut_target`'s may, so the classifier reads the command
line, not the program alone, for `runs_code`. GIO takes a file's type from its whole name and,
where that is ambiguous, from its first bytes, so one file can open otherwise than its
extension says; the probe refuses an extension whose possible types open differently. BUILD.md
3.4's doc comment names Windows' calls alone, and a sentence per OS, or a pointer to LINUX.md
section 5, would state both.

For WP2 and WP0, from building the caller checks on Linux (`wp10/ipc-linux-callers`, D86) on
#438's interface. Point 1 stands: `Peer::open` takes a number, so without `SO_PEERPIDFD`, whose
`getsockopt` is not written yet (Planned; #197 pins the `libc` it needs), a process that took
the number between the client's connect and `since`, or within the tick after, passes on Linux.
Point 5 is built as it asks: two processes that hold one socket give `None` when the walk can
read both, and a holder that is not dumpable, whose descriptors the kernel gives to root, is not
counted (`tests::callers::linux::a_holder_that_is_not_dumpable_is_not_counted`). Point 6 is in
`PeerFacts.jobs`' doc, which says since `wp10/jobs-by-parents-walk` (#801) that a member cannot
leave its job alone and that a process whose job cannot be shown has no facts. Three more:

15. **Fuzz targets for the two parsers.** `Peer` parses `/proc/<pid>/stat`, whose second field
    the process names itself, and `tcp_client_pid` the kernel's `sock_diag` answer: both are
    untrusted-input parsers, so AGENTS.md asks a fuzz target, a `fuzz_entry` and a seed corpus
    of each, and BUILD.md section 4.7's table lists every target. #486 added `linux_proc_stat`
    and `linux_sock_diag` to `fuzz/`, reached through a hidden `fuzz_entry` module of
    `eileen-supervisor` built on Linux only, as `eileen-shell-linux` serves its
    `linux_proc_status`; #205, the amendment of 4.7, added their rows: `linux_proc_stat`,
    `/proc/<pid>/stat` into the caller checks' parser (process names are user-controlled), and
    `linux_sock_diag`, the kernel's `sock_diag` answers into `tcp_client_pid`'s parser, both
    WP10 (`eileen-supervisor`, D86), and section 6.12's acceptance 4 names them. Since #801 the
    caller checks read the parent and the start with that parser, not the session, which 4.7's row
    for `linux_proc_stat` still says; the amendment that point 41 asks for can say it too.
16. **The caller checks block.** On Linux `tcp_client_pid` reads every descriptor of every
    process of the user's, and `Peer::image` and `Peer::facts` stat the executable on its own
    file system, which a stopped FUSE daemon holds without end. The loopback server on `main`
    already runs its whole check on the blocking pool (`spawn_blocking("loopback.caller")`)
    under a timeout; the speech process and the shim, when they check the server (BUILD.md
    section 3.1), need the same.
17. **`write_user_only` checks no folder.** On both OSes it writes where it is told, so the
    runtime's `run/` folder is checked when the runtime makes it: on Linux, the user's own with
    nothing for group or others, as the sockets' folder is, since a folder others can write lets
    them replace a token file with one of their own.

For WP0, WP6 and WP5, from cleaning the Linux index's names (`wp10/apps-name-clean`):
`AppEntry::name` is a plain `String`, "the name the Start menu shows", and neither its doc nor
`Apps::index`'s says what a backend may put there, though on every OS it is another app's text:
a desktop entry's `Name` on Linux, a package manifest's `DisplayName` or a shortcut's file name
on Windows, each of which can hold bidirectional controls, zero width characters and, on Linux,
line breaks. `eileen-desktop`'s `AppName::from_index` cleans a name again for the spoken line
(`sanitize`, then whole words within 32 characters), but the HUD, a tool's result and the
app-name scorer, which matches an utterance against the name, read the trait's string. Linux now
gives clean names (`eileen-apps-linux`'s `app_name` rule: one line, no control character, no
format or other default ignorable character but a joiner with a job and one variation selector
after a character outside ASCII, at most 256 characters), as it already did for a recent file's
app name, a plain `String` in `RecentItem` too. `sanitize`, which a recent file's app name and a
player's text go through, keeps what shows nothing outside the bidirectional controls and its
four invisible ranges: the Hangul fillers (U+115F, U+1160, U+3164, U+FFA0) and the variation
selectors, so a run of U+E0100 to U+E01EF after one letter still carries text a reader does not
see to a model, as the tag block it drops does.

18. **One rule for an app's name on every OS.** `AppEntry::name`'s doc can say what a name
    holds (Linux's rule, or another the owner prefers), so the Windows index (WP6) gives names
    the HUD, speech and the scorer read alike on both OSes; or the field can become
    `Untrusted<String>`, with the rule applied where the core reads it. Either changes
    `eileen-platform`, WP0's, by amendment. Until then each backend decides, and Linux's choice
    is in its module doc, bounded at 256 characters because a Windows package's display name
    holds at most that many (the app manifest's `uap:VisualElements`).

For WP13, from giving Linux's largest-process tie to the lower pid (`wp10/largest-process-tie`):
`eileen-shell-mac`'s `eileen_and_everything_it_started_are_left_out` (`processes.rs`) gives
`eileen` 300 MB, less than `Safari`'s 1500, so the test still passes if the scan counts Eileen's
own pid and leaves out only its children. Linux's test of the same name had the same gap, found
in review, and now gives `eileen` the most resident memory outside its tree.

19. **Make Eileen the biggest in the macOS tree test.** Giving `eileen` more than `Safari` (say
    2000 MB) makes that test fail when Eileen itself is counted. WP13's to change.

For WP0, WP2 and WP5, from sending physical activity on Linux (`wp10/shell-physical-activity`):
`ShellInputEvent::PhysicalActivity` is "The user moved a physical device", which Raw Input can
tell on Windows, but its Linux source, GNOME's idle monitor, counts input from virtual devices as
the user's. Mutter 46 passes over only Clutter's own synthetic events (`src/core/events.c`), so
input through libei or the `RemoteDesktop` portal resets its idle time and fires its watches:
another app's remote session, such as GNOME Remote Desktop or a screen-sharing tool given
control, reaches the core as physical activity, and so would the desktop server's own input on
Linux once it sends any, which BUILD.md section 2.6's rule 3 would read as the user taking over.
Eileen sends no synthetic input on Linux yet, so nothing misreads it today. `LinuxShell`'s doc
(Traps) and LINUX.md section 3 say so.

20. **Activity that may come from a virtual device.** `PhysicalActivity`'s doc can say whether a
    backend may report input it cannot tell from a device's, as Linux's must, or the event can
    say which it could tell (`eileen-platform`, WP0's, by amendment). The core's idle times
    (WP2's runtime feeds them) then know what they read, and the desktop server's stop on
    physical input (section 2.6, WP5's, with its Linux backend WP10's) needs a source on Linux
    that tells its own injected events apart, such as passing over the activity that comes
    while it sends, before it rests on this one. The same fact meets the portal's hotkey press:
    mutter 50.7's keybindings ask the key's device nothing that tells a virtual one apart
    (`src/core/keybindings.c`), so a virtual device's key fires a shortcut as a keyboard's does
    [inferred], which the proposed record "The device rule on Linux" (Decisions to record) weighs
    for unmute, approve and deny. Since `wp10/portal-press-unmutes` such a key can unmute.

From reading where Linux lags in other packages' neutral crates, on `main` at 37c1f94
(`wp10/neutral-crate-findings`): seven more, each with what it asks of whom and what holds until
then. Points 19 and 20, above, are #510's and #514's; the runtime's placing and classing of
paths is under #443, above, and the build guard under Still open.

21. **The brain's allowlist named Windows' variables alone** (WP3). Resolved by
    `wp10/brain-env-unix`, the amendment #512 (merged; its choices are WP10's and open to the
    owner's word, Progress). On `main` at 37c1f94 `BRAIN_ALLOWLIST` (`eileen-harness`'s
    `session/env.rs`), the variables section 2.12 lets a session with no shell keep (the brain, the
    librarian, the model-alias probe), was the one list on every host: it holds `SystemRoot`,
    `USERPROFILE`, `APPDATA` and thirteen more of Windows' names, of which a Linux session has only
    `PATH`, so a brain there started with no `HOME`. The claude CLI keeps its sign-in under
    `$HOME/.claude` on Linux, so L2's one brain answer (acceptance 3) could not rest on that
    session: whether the CLI then finds the home folder from the account's passwd entry is not
    measured. #512 gives hosts whose variable names keep their case a list of their own,
    `BRAIN_ALLOWLIST_UNIX`, with section 2.12's text, and writes the host's `XDG_RUNTIME_DIR` into
    the `eileen` shim's own `env` in the MCP config, which answers the item WP2's record gives WP10
    (`docs/wp/WP2-runtime.md:389`). Its owner-run test, which asks a signed-in CLI under that list,
    has not been run yet. The CLI passes its MCP servers the environment it has, not a default set
    (Measured, and not yet verified, `wp10/measure-cli-mcp-session`), so under #512's list alone,
    which lacks `XDG_RUNTIME_DIR`, the brain's shim would get none: its `ipc` calls would then take
    the fallback to `/run/user/<euid>` that `wp10/ipc-runtime-dir-fallback` gives, which reaches the
    core only where the core's folder is that one, which under WSLg it is not
    (`/mnt/wslg/runtime-dir`, with no `/run/user/1000`, so `Os` (`open`) at `connect`; Surprises).
    The literal `XDG_RUNTIME_DIR` #512 writes in the `eileen` server's `env` (`session.rs`,
    `mcp_config`) reaches it everywhere.
22. **An audio boost that does nothing off Windows** (WP4). Settled for Linux by
    `wp10/audio-priority-linux`: the threads of `eileen-audio`'s Linux streams are registered by
    their ids, with `AudioThreads`. `eileen_supervisor::qos`'s `boost_audio_thread` joins the
    calling thread to MMCSS on Windows, and off Windows returns
    `Ok` with an `AudioBoost` that does nothing, as its doc says, and logs nothing, so an audio
    thread registered through it on Linux would run at its normal priority with no sign of it.
    Linux's registration is `AudioEndpoints::register_audio_thread`, which
    `eileen-audio-linux`'s `LinuxAudioEndpoints` serves through RealtimeKit (#90, the
    RealtimeKit record below) and `eileen-audio-win` answers `Unavailable` until it is built.
    Asked of WP4: register the audio threads through `AudioEndpoints::register_audio_thread` on
    every OS, which BUILD.md section 3.1 gives `eileen-audio` through a Linux target table, in its
    `Cargo.toml` since `wp10/audio-linux-host`; or, for a stream whose callbacks run on a thread of
    the audio-server client's own (#779, #782), through `LinuxAudioEndpoints::register_thread`, from
    the thread that opened it (`wp10/audio-thread-by-id`). `AudioThreads` is that second way, from a
    thread of its own rather than the opener's, and the core is the process that lowers its
    `RLIMIT_RTTIME` (LINUX.md section 5).
23. **Linux's code-running files in `apps_open_path`** (WP6). Fixed by the amendment
    `wp10/open-linux-code-files`, which merged before any Linux path could class as a document in
    a run: the runtime's `place` read Windows' form until `wp10/path-places-linux`. `eileen-apps`'
    `open.rs` held Windows' extensions, interpreters and schemes alone (with `js`, `jar`, `py`,
    `bash`, `sh`, `zsh`, `node` and any name that starts `python`), so a Linux file that runs
    code would have opened at tier 1. Its `open/linux.rs` holds Linux's, which count on every OS:
    shell scripts, desktop entries, programs and packages; the apps that run the file they are
    given; and the GVfs schemes, with those of Yelp, LibreOffice, Java Web Start and the
    installers (`apt`, `snap`, `flatpak+https`). The rule also read only the first `PathFact` of
    the path, where the runtime gives one for each name it reaches, so a second name that runs
    code, is a credential or is `Unknown` went unseen, on Windows too; the strictest now decides.
    What is left is point 9's execute bit, which no name shows.
24. **Crash capture on Linux** (WP2). `eileen-crash` and `eileen-guard` are stubs on every OS,
    with `crash-handler` and `minidumper` under their Windows target tables alone (check 15).
    Both serve Linux (`crash-handler` 0.8.1, and `minidumper` 0.11.0 through `minidump-writer`
    0.13.0, all in the lock), so beyond an amendment of section 4.1 and check 15 that lists them
    under a Linux target table too, a Linux form needs three things. A dump: `minidump-writer`
    reads a crashed process through `ptrace`, which Ubuntu's Yama scope 1 allows only to an
    ancestor or to the process the target names, and `crash-handler` names one with
    `prctl(PR_SET_PTRACER)` as it hands a crash on, any process of the user's
    (`PR_SET_PTRACER_ANY`) unless `CrashHandler::set_ptracer` is given the guard's pid, as it
    should be. A hang dump: a core that has not crashed must name the guard at start, since the
    guard is no ancestor of the core it watches until it restarts one (rustix's
    `process::set_ptracer`, its `process` feature, with no unsafe code, a dependency section 3.1
    does not give `eileen-crash` yet). The socket: `minidumper` takes a path or, on Linux, an
    abstract name (`SocketName::Abstract`), which LINUX.md section 5 rules out for the `ipc`
    module, since no file mode guards one, so the guard's server listens at a path under
    `$XDG_RUNTIME_DIR/eileen/`, the sockets' folder of mode 0700. Asked of WP2, as a plan for
    when it builds the two; nothing waits on it until then.
25. **Linux's apps and reserved chords in the desktop server's rules** (WP5).
    `eileen-desktop`'s `app-categories.toml` names apps by process, package and window class as
    Windows has them: an app whose process name is the same on Linux matches there too
    (`firefox`, `thunderbird`, `kitty`, `alacritty`; `.exe` is optional), but no Linux-only app
    does: no terminal such as GNOME Terminal (`gnome-terminal-server`), Ptyxis, GNOME Console
    (`kgx`) or Konsole, no system tool such as System Monitor, dconf Editor or Passwords and Keys,
    no mail app such as Evolution or Geary. `keys.rs`' `SYSTEM_COMBOS` holds the chords Windows
    reserves (Win+L, Win+R, Win+X, Ctrl+Shift+Esc, Win+Ctrl+Shift+B, Ctrl+Alt+Del and End);
    GNOME's Alt+F2, its Run a Command dialog, and Ctrl+Alt+T, which opens a terminal, are not
    among them. Asked of WP5, before `eileen-desktop-linux` serves `Automation` (#112, draft):
    the Linux entries, or the file and the list per OS. Until then input to a Linux-only
    terminal or system tool is tiered as any app's, where section 2.6 makes it tier 2, and
    Alt+F2 is an ordinary chord.
26. **The machine profile's opens** (WP2). `eileen-runtime`'s `machine/bench.rs` opens the model
    file `DiskRead` reads (`disk_read`) and the benchmarks file (`merge_into`, under the
    benchmarks lock) with `File::open`, and no look at the file's type first. On Linux and macOS
    a FIFO at either path holds the open until a writer comes, with no deadline: the profile's
    `machine.work` step waits on the blocking pool past the `stop` flag, which only the read
    checks; every later piece of machine work waits for it ("a piece of machine work is slow;
    the next waits for it"); and `merge_into` keeps the lock, so no other writer adds results.
    `cli/machine.rs`'s `read`, which `eileen doctor machine` uses, checks
    `metadata(path).is_file()` first, which leaves only the race between that check and the
    open. Asked of WP2: open with `O_NONBLOCK` and check the opened file's type, as WP10's
    readers of desktop entries do, in all three. Until then a FIFO at one of those paths stalls
    the machine profile on Unix; Windows keeps its named pipes apart from files.
27. **The desktop contracts' bare element indexes** (WP0, WP5). In
    `crates/eileen-contracts/src/tools/desktop.rs`, `desktop_insert_text`'s
    `InsertTarget::Element { hwnd, element }` and `DesktopSetValue`'s `element` are each "The
    element's index", and `DesktopTypeText`'s optional `element` is "The element to focus
    first". None says what it indexes or how to find the element again, where
    `DesktopClickElement`'s `element` is "The element's index from `desktop_tree`", with a
    `selector` for when the index moved, and section 3.3.9 gives follow-up calls a
    `snapshot_id`, which the contracts do not carry yet. So no implementation on any OS,
    Windows' included, knows which element those three name: this is no Linux gap. Asked of
    WP0, whose contracts they are, and WP5, whose tools: for every desktop contract that takes
    an element, the index's source, as the click's names it, and a selector or a snapshot id.
    Until then those targets cannot be served alike on two OSes.

From proposing the audio-server client (`wp10/audio-server-proposal`, Decisions to record), on
`main` at 96a140f: one more point, and a sentence for point 22. Points 20 to 27, above, are
#514's and #515's (`wp10/shell-physical-activity`, `wp10/neutral-crate-findings`). Point 22
asks WP4 to register audio threads through `AudioEndpoints` on every OS, which section 3.1 gives
`eileen-audio` through a Linux target table, not in its `Cargo.toml` then; this sentence joins it
there: `eileen-audio`'s crate doc (`src/lib.rs`, its Owns and Boundaries) forbade it any `-linux`
crate and put cpal under the Windows target table alone, against section 3.1's `audio-linux
(Linux target)`, so what held back Linux streams was section 4.1's rule that allows cpal under
Windows target tables only, or else a stream path through the audio-server client. #802
(`wp10/audio-linux-host`, merged) took the second, a choice of WP10's that is open to the owner's
word (Progress), and brought that crate doc and `Cargo.toml` in line.

28. **The speech process's engines on Linux** (WP4). Settled: since `wp10/speech-engines-linux`
    Silero and Smart Turn load on Linux x64, through `ort` with `load-dynamic` on the ONNX Runtime
    section 4.1 pins there (decision D100, #771), which
    `cargo xtask fetch-native` fetches and `eileen-speech`'s `onnx::library` opens by its full
    path and checks by its commit. What was measured on this machine is under Measured, and not
    yet verified. No sherpa-onnx is built for Linux and no `native.yml` is written (D98). WP4's
    part has merged for every OS: one target table and one library opened by its path (#888), the
    recognizer (#930), the voice (Phonon through `ptts` since D101, #870) and the speech process
    that loads the engines (#1005), and all four have held a conversation on this machine
    ([real-speech-record.md](WP10-linux/real-speech-record.md)). What is left is WP10's: S1-L's
    acceptance (acceptance 3) waits for them on the real microphone and speakers of Ubuntu 26.04,
    where section 6.4's S1 live answers the fast path through `SpeechCmd::Speak`, its latency
    including the voice's first clause, and where the engines' bars are to be measured. Check 15
    reads the new table once WP0 builds it. Linux aarch64 is not pinned: the same release's
    `onnxruntime-linux-aarch64-1.28.2.tgz` (8,119,456 bytes, SHA256
    `f020b3d31106cc7db03889b4a5c21e7c38ce4a09ad26119c11d1ad6d3fa0ec04` by the release API, not
    downloaded) is a later row.

From reading the harness and the runtime along the paths that slice S1's brain answer and Claude
job take on Ubuntu (acceptance 3), on `main` at 242712c (`wp10/record-harness-findings`): five
more, each with what it asks of whom and what holds until then. A claim marked [inferred] rests
on how a real desktop behaves and stays so until measured there (Measured, and not yet verified).
Points 21 to 27, above, are #515's, and point 28, above, is #522's
(`wp10/audio-server-proposal`). One more thing was no gap: `OsCallers`, the loopback server's
caller check (`crates/eileen-runtime/src/loopback/server.rs:147`), which no test ran on any OS.
`eileen run`'s servers compose it since #641
(`crates/eileen-runtime/src/cli/run/servers.rs:139`), and since `wp10/run-hook-admission` a Linux
test runs it as they make it (`eileen-shell-linux::it::run_admission`), in WP10's crate, whose tests
take both `eileen-runtime` and `eileen-supervisor`, so no amendment of `eileen-runtime` is needed.
For WP2: `OsCallers`' own doc (`server.rs:143-145`) still says "Off Windows every check is
`Unsupported`, so no hook is taken there until WP10", which since #463 holds only
off Windows and Linux; it could read "Off Windows and Linux".

29. **The sessions' folders stay out of the runtime folder** (WP2, WP3). The harness writes what
    it keeps of section 2.15's `run/` under `<data_dir>/run`: each session's folder with its
    settings file and MCP config (`crates/eileen-harness/src/session.rs:213-215`), the resolved
    model ids (`models.rs:146-149`, the folder made at :228), the model probe's working folder
    (:290) and git's empty hooks folder (`git.rs:278`), as `HarnessConfig.data_dir`'s doc says
    (`lib.rs:272`). A session's scratch `cwd` and its learned-skill snapshot sit in its folder
    too, by sections 2.5 (`run\<session>\cwd`, BUILD.md:488) and 2.10 (`run\<session>\plugin\`,
    BUILD.md:821); the spec carries the `cwd`, which the harness joins to the data folder
    (`session.rs:219`). WP10's proposed decision put all of `run/` in
    `$XDG_RUNTIME_DIR/eileen/run/`, a tmpfs under logind's size limit (10% of RAM by default
    [inferred]), where a job's scratch folder and a skill snapshot, which grow with the work,
    would take memory and could fill it. None of those files holds a secret: the settings file
    and the MCP config only name the tokens, which travel in the session's environment
    (`session.rs:18-20`; section 2.12's "Who is calling", BUILD.md:1094). So the decision now
    puts only the sockets, the `ipc` module's and the guard's (which section 2.15 lists under
    `run\`, "guard socket", BUILD.md:1191-1192),
    and the token files, `run/bus.json` and `run/session.json`, in the runtime folder, and leaves
    the rest of `run/` at `<data_dir>/run/` (Decisions to record). Asked of WP3: nothing; the
    harness needs no run folder of its own. Asked of WP2, when the runtime writes the two token
    files and the shim reads `session.json` (section 2.9): on Linux, in the folder the runtime
    gives the `ipc` module (point 3), not under `<data_dir>/run`. Nothing writes either file on
    any OS yet (`crates/eileen-runtime/src/loopback.rs:5-6`).
30. **A worker's `PATH` on Linux** (WP3). Closed by `wp10/worker-path-linux`. Section 2.12's
    Workers bullet gave a worker "system plus user `PATH` read from the registry so a freshly
    installed toolchain is seen", with the toolchain folders in front for a coding job, which
    `HostEnv` carries in `registry_path` and `toolchain_dirs`
    (`crates/eileen-harness/src/session/env.rs`). Nothing filled either on any OS, so a worker on
    Linux got the `PATH` Eileen was started with, which for a desktop autostart lacks what only
    `~/.bashrc` adds [inferred], and `eileen doctor` read Windows' case there: a registry in its
    report, no linker checked, and any file named `cargo` or `node` taken, with an execute bit
    or without.

    Off Windows a coding job's `PATH` now ends with the folders it lacks of `$CARGO_HOME/bin`
    (else `~/.cargo/bin`), `~/.local/bin` and the one npm linked the found `claude` into
    (`locate/toolchains.rs`), last and not in front as this point had proposed;
    [worker-path-linux.md](WP10-linux/worker-path-linux.md) says why, and what is still not found.
    The doctor adds the same folders, says a worker's `PATH` is the one Eileen was started with,
    looks for `cc`, which cargo links with on Linux and a fresh Ubuntu desktop lacks until
    `build-essential` is installed [inferred], and passes over a file with no execute bit, as a
    shell does. Windows' two fields still wait for WP2.
31. **Where the locator looks for npm's `claude` on Linux** (WP3). Closed by
    `wp10/claude-locator-linux`. The search (`crates/eileen-harness/src/locate.rs`) walked the
    worker's `PATH`, then npm's global folder under `%APPDATA%`, on Windows alone, then
    `~/.local/bin`, the native installer's, so a `claude` npm had linked into a folder off the
    `PATH` Eileen started with (point 30) was `NotFound`. On Unix it now goes on to the `bin/` of
    the prefix `NPM_CONFIG_PREFIX` names and to nvm's node versions (`locate/unix.rs`), and
    the error, when no `claude` is found or none is usable, names the native installer there.

    Measured on 2026-12-22 on WP10's machine (WSL2 Ubuntu 24.04, npm 11.21.3, node 26.15.0, nvm
    0.40.3), offline, in scratch folders, with a made-up package whose `bin` field is the CLI's
    (`"claude": "bin/claude.exe"`), not with the CLI: `npm install -g` makes the link
    `<prefix>/bin/claude`, to `../lib/node_modules/<package>/bin/claude.exe`, the layout of the
    test `an_npm_link_on_unix_resolves_to_the_package_binary`, with `--prefix` and with
    `NPM_CONFIG_PREFIX` alike. npm takes that variable in any case (the search reads it in capitals
    and in small letters), counts a relative value from the current folder and `~/` from the home
    folder (the search takes neither). With no prefix set, it uses the folder above node's
    `bin/`: under nvm the node version's own, for a system node one whose `bin/` is on every
    `PATH`. By npm's source (`loadGlobalPrefix` in `@npmcli/config`), not measured, `$PREFIX`
    takes that folder's place, and `$DESTDIR` goes before it when `$PREFIX` is not set. Under
    umask 002 npm leaves all of it writable to the user's group, so the search accepts a group of
    the owner's own number, as Ubuntu gives each user.

    Not found still: a prefix set only in `~/.npmrc` or npm's global config file, which Eileen
    never opens, since either can hold npm's tokens; one set only by `$PREFIX` or `$DESTDIR`, names
    other programs use too, which the search does not read; an nvm in `$XDG_CONFIG_HOME/nvm`, its
    installer's default where that variable is set, unless `NVM_DIR` names it; and other version
    managers' folders. For these the native installer's `~/.local/bin/claude` is the route.

    Two leads for WP3, on `PATH` as off it. The package ships `bin/claude.exe` as a shell script
    that prints how to finish the install and exits 126, until its install script,
    `install.cjs`, hard-links the native executable of `@anthropic-ai/claude-code-linux-x64` over
    it (`wp10/measure-cli-bash-session`, with 2.1.353), and the script's own text says npm 12 and
    later skip install scripts by default: the locator takes that placeholder for the binary. And
    only `eileen doctor claude` holds the version found to the floor before a start
    (`VersionCheck::of`, `cli/doctor.rs`); `eileen run` starts an older one and ends the session at
    its first init, since `wp3/guard-floor`.

    WP10's own machine has no claude CLI Eileen can use, measured on 2026-12-20 and still so on
    2026-12-22: none is on `PATH`, under nvm or in `~/.local/bin`, and the one binary is the
    desktop app's managed copy under `~/.claude/remote/ccd-cli/`, where the locator does not look
    and which it would refuse by name (`refuse_by_name`), as the model probe refuses anything under
    a `.claude` folder (`models.rs`, #295). So an L2 brain or job run there first needs an install,
    a download that waits for Ayham's approval; `wp10/measure-cli-mcp-session` ran the managed copy
    by hand, with scratch folders, for its measurement alone (Measured, and not yet verified).
32. **Dictation's focus checks have no Linux source** (WP5, WP0). The owner's draft #240
    (`wp5/dictation-insertion`, at 5c2085d) checks focus again before each insertion attempt
    through `eileen-desktop`'s `Focus` (`insertion.rs`): `SecureDesktop` and `ExcludedWindow`
    stop it, and `Editable` and `ReadOnly` carry a "stable identity of the process, window and
    field". Linux has no secure desktop. GNOME Shell draws its own prompts, polkit's
    authentication dialog, the keyring's unlock prompt, the lock screen and Alt+F2's Run a
    Command, inside its own accessible application, so AT-SPI2 shows a field there as an
    ordinary field of `gnome-shell`, a password entry by its role [inferred until measured on a
    desktop]. And `ElementInfo` (`crates/eileen-contracts/src/desktop.rs:149-167`) carries
    `is_password` but no read-only state, no identity that outlives one tree read and no
    application, though AT-SPI2 gives each: the `READ_ONLY` state, which WP10's AT-SPI2 client
    on main already reads (`crates/eileen-desktop-linux/src/atspi/kinds.rs`), the accessible's
    bus name and object path, and the application it belongs to. Point 25, above, asks for
    Alt+F2 among the reserved chords; this asks for the shell's surfaces as focus. Point 27,
    above, asks the same packages for a way to name an element again in the desktop contracts'
    element indexes, which a stable `ElementInfo` identity would also serve. Asked of WP5 and WP0, before `Focus` is filled
    on Linux: what focus inside the compositor's own application maps to (`SecureDesktop` or
    `ExcludedWindow`), and `ElementInfo` fields for a read-only state and a stable identity, or
    a Linux source named for each beside #240. Until then focus in a shell prompt reads on Linux
    as an ordinary field, and a field that turns read-only cannot be told through `ElementInfo`.
33. **What Linux can serve of `apps_office` and `apps_explorer`** (WP6). `tools/apps`, which #242
    (`wp6/resolve-timecode`, draft) pins as it stands, names `OfficeOp`'s ops for products Linux
    does not run, `WordSelection` and `ExcelActiveCell` ("Word and Excel over COM"), and
    `ExplorerOp`'s `Selection` and `OpenFolder` for File Explorer
    (`crates/eileen-contracts/src/tools/apps.rs:506-542`). On Linux the office documents are
    LibreOffice's, which LINUX.md section 4 reaches through its own scripting bridge, so the two
    ops would mean Writer's selection and Calc's active cell. The file manager's D-Bus interface,
    `org.freedesktop.FileManager1`, has three methods, `ShowFolders`, `ShowItems` and
    `ShowItemProperties` (its specification, read on 2026-12-18), and none reads a selection, so
    `OpenFolder` has a route on Nautilus and `Selection` none over D-Bus; Nautilus's view may give
    its selected rows over AT-SPI2, by name rather than path [inferred until measured on a
    desktop]. Asked of WP6, before the pin merges, since a pinned contract changes only by
    amendment: op names for what they read (a document's selection, a spreadsheet's active cell),
    which a LibreOffice backend can serve, or a line on each op saying it is Windows' alone, so
    that a Linux `AppHost` answers `Unavailable` with that reason. Until then no Linux `AppHost`
    is planned past LINUX.md section 4's row.

For WP2 and the owner, from the shell component's mutes (`wp10/shell-component-mute`), which
reach the core's input queue in `eileen run` on Linux:

34. **The shell component follows the mute only in place of a HUD** (WP2, WP0). The core's
    mute reaches two components: the one that claims `Audio`, as `AudioCmd::SetCapture(false)`,
    "the mute control" (`crates/eileen-contracts/src/core_io.rs`), and the one that claims
    `Hud`, in every snapshot's `HudState::mic` (`MicState::Muted` while muted; `eileen-core`'s
    `hud.rs` and `life.rs`), besides `Effect::Emit(BusEvent::MuteChanged)` to the runtime's bus.
    Each family has one claimant (`eileen-runtime`'s invariants: a second claim refuses to
    start), the audio component and the HUD hold those two, and `ComponentCtx` gives a component
    no subscription to the bus. So a shell component keeps the tray's icon, tooltip or check mark
    true only where it claims `Hud` itself: `WinShell::start` draws the `TrayState` it is given.
    Since `wp10/shell-follows-mute`, Linux follows the mute where no HUD runs: with
    `ShellConfig::follow_hud`, `false` by default, the shell component claims `Hud` and the tray
    shows each snapshot's `mic` (its icon and tooltip; the item still has no check mark), and
    #457 turns it on in `wiring::wire`'s Linux arm, since nothing else there claims `Hud`. With
    the real core behind `eileen-runtime`'s driver, a press of the mute hotkey or a choice of the
    tray's mute item draws the tray muted from the core's own snapshot
    (`eileen-shell-linux::it::core_mute`, since `wp10/shell-mute-through-core`), so where no HUD
    runs `follow_hud`, which #457 sets, closes this point. A Linux HUD (the planned
    `eileen-hud-linux`) would take the claim back, and the tray would stop following. Asked of
    WP2, for `wp2/s1-live`, which wires the shell on both OSes: a general way for the shell
    component to follow the core's mute beside a HUD, such as an `Effect` family for the tray or
    a bus subscription in `ComponentCtx` (WP0's contracts, by amendment). Until then the
    tray follows the mute only while nothing else claims `Hud`, on Linux and, since its shell
    component (#743), on Windows.
35. **A Linux mute that nothing undoes once the snapshot persists** (WP2, the owner).
    `CoreSnapshotV1::muted` (`crates/eileen-contracts/src/record.rs`) keeps the mute, a core
    restarted muted turns capture off at its first step (`eileen-core`'s crate doc, invariant 9),
    and the driver resumes from `Setup::snapshot` (`eileen-runtime`'s `driver.rs`), so the mute
    is meant to outlive a restart. Nothing persists the snapshot yet, so today a restart unmutes.
    On Linux nothing else did before `wp10/portal-press-unmutes`: no HUD sends `Typed` or a
    device's `Hud` click there, `eileen say` never unmutes (`eileen-core`'s
    `tests::eileen_say_cannot_unmute`), and no hotkey press or tray click is vouched for by a
    device. Since `wp10/shell-component-mute`, a press of the mute hotkey or a choice of the
    tray's mute item, the user's or any program's on the session bus, mutes Eileen in `eileen
    run`. Since `wp10/portal-press-unmutes` the hotkey's press unmutes where the portal serves
    `GlobalShortcuts` and gives its signals their times, as on 26.04 ("The device rule on Linux",
    Decisions to record), so the point is closed there and S1-L's hotkey and tray checks need no
    restart between them (LINUX.md section 7).
    It stays for 24.04, whose GNOME 46 serves none, for KDE Plasma, whose kglobalacceld sends
    every signal with the time 0 (`src/component.cpp`, read on 2026-12-23), so that no press
    there can show that it is new, and, since `wp10/shown-mute-linux`, for a desktop with no tray
    watcher, as GNOME without its `AppIndicator` extension, where nothing shows the mute: from the
    day the store persists the snapshot, a mute there lasts. Asked of WP2: the store's pull request
    says that on those desktops a restart no longer unmutes and nothing else does.

For WP2, from reading the Linux shell's hotkey chords with the key chord grammar
(`wp10/shell-chord-grammar`):

36. **A chord whose spelling the key chord grammar does not read back** (WP2). `Chord`'s
    `Display` writes "the canonical spelling, which `Chord::parse` reads back to the same chord"
    (`crates/eileen-platform/src/chord.rs:314`), but `win+lwin` and `super+metaleft` parse to the
    Windows key held with itself, since `NAMED` gives `lwin` and `metaleft` the generic Windows
    key's code, 0x5B, and that chord is written `win+win`, which `Chord::parse` refuses as a
    repeated modifier. `wp10/shell-chord-grammar`'s property found it
    (`eileen-shell-linux::shortcuts::trigger::tests::every_chord_the_grammar_reads_gives_a_trigger_or_a_named_refusal`,
    which compares a chord's spelling only where it reads back). The grammar's own round-trip
    property draws no `lwin`, and the desktop server's `key_chord` fuzz target, which guards the
    same read-back (`crates/eileen-desktop/src/fuzz_entry.rs:19-21`), would report this input,
    but its seed corpus (`fuzz/corpus/key_chord/`) holds no such entry. Neither shell registers
    it, since both refuse a chord whose key is a modifier. Asked of WP2: write that chord in a
    spelling that reads back, or refuse a key that is a modifier the chord already holds, add
    `lwin` to that property's words, and add a `win+lwin` seed to `key_chord`'s corpus with the
    fix.

For the owner and WP2, from comparing the two path probes (`wp10/pathprobe-suite-both-oses`):

37. **The local-volume amendment, worded for Linux too** (the owner, WP2). WP2's record proposes
    an amendment of section 2.12 in which "the allow-list admits a drive path only when its drive
    names a local volume" (`docs/wp/WP2-runtime.md`, under its path probe), which `WinPathProbe`
    does since #445 and which keeps a mapped drive from starting an SMB connection. Linux has no
    drives, and "a local volume" read on Linux would refuse every network mount, which
    `LinuxPathProbe` walks within the call's deadline when its source names another host, a
    source no user can repoint (LINUX.md section 5; CS21 is the suite's side). Asked of the
    owner, before the amendment is written: word it per OS, or
    as the neutral rule "never open a root or mount a user can repoint without privilege, or one
    that shows this machine's files under another name". That rule keeps Windows' refusals, a
    drive letter being the user's own name (`DefineDosDeviceW`, `net use`) and a share of this
    machine a second name, and Linux's, a FUSE mount a user made and a network mount of this
    machine. Linux keeps its walks of another host's network storage either way; whether a cifs
    `multiuser` mount, which reaches the server with each user's own credentials, joins the
    refusals is LINUX.md section 5's caveat, for the same decision.

For WP2 and the owner, from the Linux sign-in entry's command line (`wp10/autostart-run-args`):

38. **What command line the sign-in entry runs** (WP2, the owner). BUILD.md names the entry and
    not its command: section 2.1's rule 8 (an `HKCU\...\Run` entry that `eileen setup` creates
    on request), section 3.4's `set_run_at_sign_in` ("The `HKCU` Run entry; Linux: the XDG
    autostart entry under the home folder") and section 4.2's setup step 4. Eileen's executable
    takes a required subcommand (`crates/eileen-cli/src/lib.rs:95-96`), so an entry that runs it
    bare is a usage error at every sign-in, and section 3.5's `eileen run` is what starts
    everything. Since `wp10/autostart-run-args` the Linux entry runs `<program> run`
    (`Exec="<program>" "run"`, with `eileen_shell_linux::SIGN_IN_ARGUMENTS`), where before it
    ran the program bare; the composition root gives the program, Eileen's own executable, and
    the arguments in `LinuxShellSettings`. On Windows `WinShell::set_run_at_sign_in` answers
    `Unavailable` (`crates/eileen-shell-win/src/lib.rs:139-141`), so there is no Run entry and
    no command line yet. Asked of WP2: when `eileen-shell-win` writes the Run entry, its value is
    the executable's quoted path and then `run` (`"<path>\eileen.exe" run`), so that both OSes
    start the same command. Asked of the owner: a line in section 2.1's rule 8 or section 4.2's
    step 4 that names that command line (an amendment), and whether `eileen setup` adds
    `--data-dir` for a data folder that `EILEEN_DATA_DIR` names, since a variable set in a
    terminal does not reach what the session starts at sign-in, and neither entry carries the
    flag today.

For WP1 and WP2, from the shell component's claim of `Hud` (`wp10/shell-follows-mute`):

39. **With no HUD, a reply's screen part is lost, and `--no-hud` is not read** (WP1, WP2). The
    core puts the part of a reply meant for the screen on the HUD's panel (`eileen-core`'s
    `brain.rs`, `show_screen`) and counts a reply that reached the panel as answered
    (`brain.rs:150` and `:329`), so an error after it adds no "no answer" line and a new
    utterance is not merged into the turn. Where nothing claims `Hud`, as on Linux today, the
    driver drops each snapshot with its panel (`eileen-runtime`'s `driver.rs`, `route`), and
    the shell component's `follow_hud` claim reads `mic` alone and drops the panel the same way:
    the user never sees that part, and nothing says so. `eileen run --no-hud`
    (`RunArgs::no_hud`) has been accepted since #634, but `wiring::wire` does not read it, so it
    can switch neither a HUD off nor `follow_hud` on. Asked of WP1: where no HUD runs, the
    panel's text goes where the user sees it, such as a toast (`Effect::Notify`), or a reply
    shown only there does not count as answered. Asked of WP2: `wire` reads `--no-hud` and
    gives `Hud` to the HUD, or with none to the shell component.

For WP2 and the owner, from giving the data folder its Linux form (`wp10/data-dir-linux`):

40. **The data folder on Linux** (WP2, the owner). Resolved by `wp10/data-dir-linux`, the amendment
    #649 (merged; its choices are WP10's and open to the owner's word, Progress). On `main` at
    14af8c6e, `eileen-runtime`'s one resolver of the data folder, `cli::incident::data_dir`
    (`crates/eileen-runtime/src/cli/incident.rs:48-70`), which `eileen run` takes since #634
    (`cli/run.rs:96`) and hands every component as `Root.data_dir`, read `EILEEN_DATA_DIR`, then
    `LOCALAPPDATA` on every OS, then `$XDG_STATE_HOME/eileen` or `~/.local/state/eileen`, and took
    relative values. LINUX.md section 5 and `eileen-shell-linux`'s `default_data_dir`
    (`probe.rs:367-383`) said `$XDG_DATA_HOME/eileen`, else `~/.local/share/eileen`, and BUILD.md
    2.15 gave only `%LOCALAPPDATA%\eileen`. So the first Linux runs would have put `eileen.db`, the
    learning store and the notes in the state folder, or under any `LOCALAPPDATA` the session
    happened to have. The amendment gives section 2.15 its Linux form, and the resolver follows it.
    Left as it is, and not amended here: WP0's build guard reads a set `LOCALAPPDATA` first on Linux
    too for the machine-wide root (`crates/eileen-buildguard/src/samples.rs:291`), which its tests
    set on every OS; without it the root is `$XDG_STATE_HOME/eileen`, else `~/.local/state/eileen`,
    as LINUX.md section 5 has it.

For the owner, WP0, WP2 and WP3, from the owner's merges of 2026-12-20 and 2026-12-21
(`wp10/record-owner-merges-1221`):

41. **Section 2.12 still says Linux's checks answer `Unsupported`** (the owner, WP0). The list
    "Where the checks run" ends: "Linux. Every call of the module answers `Unsupported` until
    WP10 builds the socket forms of LINUX.md section 5, so no Linux build accepts a caller it
    could not check" (`docs/BUILD.md:1108`). WP10 built them: the pipes as Unix sockets in a
    0700 `eileen/` folder of the user's runtime folder (#456, falling back to `/run/user/<euid>`
    since #624), and the caller checks, the token files and the `Jobs` registry (#463), which
    the run's servers use on Linux since #641. The bullet also leaves out the difference a
    reader of section 2.12 needs: a Linux job is its child and what descends from it by living
    parents since `wp10/jobs-by-parents-walk` (LINUX.md section 5, under the `Jobs` registry; the
    session its child leads before that), where a Job Object without breakaway also holds what a
    member orphans, which on Linux is refused every role. Asked of the owner and WP0, as an
    amendment of section 2.12: "Linux. The module serves the socket forms of
    [LINUX.md](LINUX.md) section 5: each pipe is a Unix socket in `eileen/` in the user's
    runtime folder, the user's own with mode 0700, each caller's facts come from its
    `/proc/<pid>` folder and the hooks' port's owner from sock_diag, and a caller's job is that
    of the first registered child its chain of proven parents reaches. The core is the subreaper of
    what it starts, so an orphan of a job is the core's child in no registry, unknown and refused,
    never outside, and so is a caller of another PID namespace, a container's, in no job. On an
    OS other than Windows and Linux every call answers `Unsupported`, so no build there accepts a
    caller it could not check." Section 3.1's paragraph on the `ipc` module says the same of Linux
    (`docs/BUILD.md:1370`, "On Linux each constructor and call answers `IpcError::Unsupported`
    until WP10 builds the forms") and names the cgroup scope among those forms. Asked for that
    sentence, in the same amendment: "On Linux the same names hold the forms of
    [LINUX.md](LINUX.md) section 5 (sockets under `$XDG_RUNTIME_DIR/eileen/`, `SO_PEERCRED`, the
    caller's `/proc/<pid>` folder with its `exe`, its job by its chain of proven parents, and
    sock_diag), which the Linux lane builds and tests. On an OS other than Windows and Linux each
    constructor and call answers `IpcError::Unsupported`, so no build there accepts a caller it
    could not check." Until then section 2.12 describes a Linux build that refuses every caller,
    which `main` has not been since #463.
42. **The run-wide lists in Linux's layout** (WP2). #648's `RunWide::read` lists the toolchain,
    credential and browser folders as Windows lays them out and leaves "Linux's names" to WP10
    (`crates/eileen-runtime/src/paths/wide.rs:9-10`), and `eileen-cli` gave Linux an empty
    `RunWide` "until WP10 reads Linux's" (`crates/eileen-cli/src/wiring/harness.rs:180-184`).
    The layout cannot live in a WP10 crate: it names the vendor CLIs' credential files, which
    check 14 refuses in any source outside the files it exempts, `paths/wide.rs` and its tests
    among them since #653 (`xtask/tidy/credential-boundary.toml:24-30`); `RunWide`'s `bases`,
    the folders a toolchain may not hold, is private (`wide.rs:62`), so a list built elsewhere
    would leave `finals` nothing to check a toolchain's final path against; and BUILD.md 3.1
    gives `eileen-shell-linux` no dependency on `eileen-runtime` (`docs/BUILD.md:1361`). Asked
    of WP2: a Unix layout of `RunWide::read` in `paths/wide.rs`, under #648's rules, with
    LINUX.md section 5's `Credential`, `BrowserProfile` and `Toolchain` lists as its data: `HOME`
    in place of the profile and the two application data folders; `XDG_CONFIG_HOME`,
    `XDG_DATA_HOME` and `XDG_CACHE_HOME` read as the tools read them, a tier 3 folder listed both
    there and at its default and a toolchain only where the tool keeps it now; `KUBECONFIG`
    split at `:`; and `/` for the separator `join` writes. It takes the classifier's parse in
    Linux's form, which `wp10/path-classes-linux` adds: `full` asked for Windows',
    so no Linux path was a full path there, and until `place` classed in Linux's form a Linux
    folder in a scope made every path tier 3 (`tier_three`, the #443 item above). `eileen-cli`'s
    Linux arm then reads the lists through `LinuxPathProbe`, as its Windows arm does through
    `WinPathProbe` (`harness.rs:155-171`). Until then a Linux run had no `Toolchain`,
    `Credential` or `BrowserProfile` folder, which cost nothing, since every Linux path was
    `Unknown` before it was classified. The proposed record "The runtime's path classes on Linux"
    (Decisions to record, its choice 7) makes the same ask with lists of its own, after nono's
    Linux groups, for the owner to settle with it. Built by `wp10/path-places-linux` in
    `paths/wide/linux.rs`, with both lists, WP10's choice, open to the owner's word.
43. **No test on Windows or macOS reaches the dispatcher through the harness** (WP3, WP2; closed on
    Linux since `wp10/run-job-linux`). The stub CLI that the harness's integration tests start in
    place of `claude` "ignores other arguments" (`crates/eileen-stub-harness/src/lib.rs:8`),
    `--mcp-config` among them, so it never starts the `eileen-shim` a session's MCP config names.
    Since the owner's #729,
    `eileen run --stub-harness` runs over that stub (`crates/eileen-cli/src/wiring/routes/stub.rs`),
    and a test holds slice S1's conversation through it on Windows and Linux
    (`eileen-cli::it::run::e2e::eileen_answers_the_time_itself_and_a_question_through_the_brain`),
    but its script calls no tool and runs no worker's job. So until `wp10/run-job-linux`
    no test on any OS followed a session from the harness through its shim to the dispatcher
    #641 makes: the shim's own test serves the pipe itself, standing in for both the core and
    the CLI (`eileen-shim::it::core`), and #671's tests check the registry's entry, not a call
    through it. On Linux that chain rested until then on a measurement (the CLI starts the shim in the
    CLI's own session; Measured, and not yet verified), one link below the leader of its job, which
    #801's job by parents holds, as #463's by session did. Asked of WP3: the stub starts each stdio
    server its `--mcp-config` names, as the CLI does, when a script asks for it; of WP2: a test of
    `eileen run --stub-harness` whose script calls a tool, so that it reaches the dispatcher through
    the harness on both OSes, which W1 order item 13's stub scenario needs. Since #641 `eileen run`
    also composes the loopback server's `OsCallers`
    (`crates/eileen-runtime/src/cli/run/servers.rs:139`), which `wp10/run-hook-admission` tests on
    Linux as the run's servers make it (the paragraph before point 29); its doc still says every
    check off Windows is `Unsupported` (`crates/eileen-runtime/src/loopback/server.rs:143-145`), the
    line the #441 and #442 item above and that paragraph ask WP2 to update. The Linux test
    of `wp10/run-job-linux` uses the tools itself beside the stub
    ([run-job-linux.md](WP10-linux/run-job-linux.md)). What is asked of WP3 and WP2 stands for the
    other OSes.

For WP3 and the owner, from the claude CLI's Bash commands (`wp10/measure-cli-bash-session`):

44. **The claude CLI starts each Bash command in a session of its own** (WP3, the owner). Measured
    with the CLI 2.1.353 from npm on this WSL2 machine, with a worker's `argv` (less `--effort` and
    `--plugin-dir`) and under a worker's environment among others (Measured, and not yet verified):
    the Bash tool's shell is the CLI's child but leads a session and process group of its own, and
    what a command starts stays there, while the CLI's MCP servers and its hook connection stay in
    the CLI's session. A Linux job was the session its child leads (LINUX.md section 5, the `Jobs`
    registry), so every command a worker ran, and all it started, was outside the worker's job from
    its start, until `wp10/jobs-by-parents-walk` placed a process by its parents, by which they are
    in it. A Windows worker's Job Object, which "never allows breakaway" (section 2.12's
    Jobs bullet, `docs/BUILD.md:1107`), holds them.
    Two things followed. The kill of the CLI's process group misses them, as a kill of every process
    in its session would. So since `wp10/supervisor-tree-kill` the cancel of a CLI that still runs
    first ends everything below it (`start_kill`, `crates/eileen-supervisor/src/linux.rs`, through
    its `tree` module), the command that runs and its children among them. Until the cgroup scope
    (Planned) two kinds run on: what a finished command left in the background, whose parent has
    exited, and, when the CLI exits by itself, the command that runs then too, since the exit gives
    it another parent before `wait` or `try_wait` sees it. And, before `wp10/jobs-by-parents-walk`,
    they passed the "outside every Eileen job" check of the state, control, `say` and `handoff`
    endpoints and of the session role (section 2.12's `session` role and loopback bullets under "Who
    is calling", `docs/BUILD.md:1097-1098`; `other_caller`,
    `crates/eileen-runtime/src/sessions.rs:302`), so on Linux a worker's own commands met the
    endpoints' rule for a process Eileen did not start, routinely and not only when one left on
    purpose. Now those endpoints refuse them, and a hook or a shim's role that a command claims with
    its own session's tokens is taken, as from any process of a Windows worker's job
    (`hook_caller`, `sessions.rs:288-294`; row (d) of `eileen-shell-linux::it::run_callers`). The
    hooks hold:
    the CLI posts every hook from its own process, in its session, over one connection it reuses and
    holds alone. A `SIGTERM` to the CLI ends a command that is running with it, but not a process a
    finished command left behind. Asked of the owner: whether S1-L's Claude job (BUILD.md 6.12
    acceptance 3) waits for the cgroup scope, which holds what calls `setsid`, since that leaves a
    session and not a cgroup, which the proposed record "On Linux, a caller's job is the one its
    proven parents reach" answers (Decisions to record) with the no that #801 builds; and that
    section 2.12's Linux bullet under "Where the checks run" (`docs/BUILD.md:1108`) says what a job
    is there, for which point 41 has the text. Asked of WP3: a
    session's stop that asks the
    CLI to end first, by `SIGTERM` within a bound, before the supervisor's kill, so that a running
    command ends with a CLI that would exit by itself (the harness waits for its exit once its
    stdout has closed, and kills only past that wait); and the Bash tool's session among what the
    credential-free CLI drift job checks (section 4.6, which already installs the CLI from npm),
    against a fake model endpoint on loopback as here, since a later CLI that kept its commands in
    its session would change this point. Until then a worker's CLI that exits by itself leaves its
    commands running.

For WP4, WP13, WP0, WP2 and the owner, from the owner's #726 and #729 and WP13's start on macOS
(`wp10/record-after-s1-ci`):

45. **`eileen-speech setup` finds no data folder off Windows** (WP4, WP2, WP13). Fixed on Linux by
    `wp10/speech-setup-data-dir` (#816), an amendment of WP4's crate (Progress). `data_folder` read
    `EILEEN_DATA_DIR`, else `LOCALAPPDATA`'s `eileen` (`crates/eileen-speech/src/setup.rs:98-102`
    at 9fad1925), and with neither, as on Linux, setup failed with `NoDataFolder` before it fetched
    anything, asking for `EILEEN_DATA_DIR` set "to the one Eileen starts with". `eileen run` there
    takes `$XDG_DATA_HOME/eileen`, else `~/.local/share/eileen`, with `LOCALAPPDATA` read on
    Windows alone (`data_dirs`, `crates/eileen-runtime/src/cli/incident.rs:60-77`), since #649
    (point 40), and setup now does the same on Linux. The rule is written twice, since BUILD.md 3.1
    gives `eileen-speech` neither `eileen-runtime` nor `eileen-shell-linux` (its `eileen-speech`
    row); `eileen-speech::it::process::setup_and_eileen_run_take_the_same_data_folder` starts both
    programs and fails when either moves alone, in a run over the whole workspace as CI's is (a run
    of `eileen-speech`'s tests alone does not build `eileen` again). What stays open:
    - **macOS** (WP13). `eileen run` takes the XDG folder there too, since #649's rule is for every
      OS but Windows, and setup still reads `LOCALAPPDATA` after `EILEEN_DATA_DIR` there, which a
      Mac does not set, so it stops. Asked of WP13: the folder on macOS. Then one function can
      serve both programs on every OS, from `eileen-stdx`, which both use already.
    - **`eileen run --data-dir`** (WP2, WP4). The speech process looks for no model yet, since it
      runs with `--stub` alone (point 28), and nothing tells it the run's folder: it gets the
      pipe's name, its token, the core's process id and the run's environment
      (`crates/eileen-runtime/src/speech/process.rs:66-76`). The day it loads its models, every
      run with `--data-dir` has to hand it the folder, whether or not `EILEEN_DATA_DIR` is set: the
      run takes the flag before the variable (`crates/eileen-runtime/src/cli/run.rs:126-129`), and
      the process inherits only the variable, which may name another folder.
46. **One `TZif` parser for every Unix** (WP13, WP0). WP13's record asks that WP10 and WP13 share
    `eileen-shell-linux`'s `zone/tzif.rs` and `zone/rule.rs` from a neutral crate, so that the
    Mac's reader reads `/etc/localtime` itself, with no `TZ` and no silent UTC
    (`docs/wp/WP13-macos.md:99-103`). WP10 agrees, and the two files are ready to move: `tzif.rs`
    imports only `super::rule::Rule` (`crates/eileen-shell-linux/src/zone/tzif.rs:17`), `rule.rs`
    imports nothing, and neither names a Linux call or path. The byte API is `offsets_of`
    (`crates/eileen-shell-linux/src/zone.rs:115`), which takes a file's bytes and a year and which
    the `linux_tzif` fuzz target drives (`crates/eileen-shell-linux/src/fuzz_entry.rs:22`,
    :133-135); only the open (`read_localtime`, under a `SysRoot`) is Linux's. Neither shell can use the other's module,
    since each `-linux` and `-mac` crate builds empty off its OS, and both may depend on
    `eileen-platform` and `eileen-stdx` (`docs/BUILD.md:1361-1362`). A home in either, both WP0's,
    or in a crate of its own, takes an amendment of section 3.1. Asked of WP0 and WP13: which home;
    WP10 then moves the two files with their unit tests, the fixtures of `tests/fixtures/zoneinfo/`
    (Ubuntu 24.04's tzdata 2026c, fat and slim files) and the fuzz target with its corpus, in that
    amendment's pull request. Until then WP10 keeps the byte API and its fixtures as they are. The
    evidence a shared parser should carry with it: `wp10/zone-oracle`'s sweep, in which the two
    files give all 447 zones Ubuntu 24.04 installs the offsets glibc's `zdump` does, from the table
    and from the footer's rule (`eileen-shell-linux::it::zone::every_installed_zone_reads_as_zdump_has_it`).
47. **What of Linux's path form carries to macOS** (WP13). #516 gives `eileen-platform`
    Linux's two rules of form as `PathForm::Linux` and leaves macOS on Windows' form
    (`PathForm::NATIVE`, "macOS's is WP13's to propose"), and the proposed record "The runtime's
    path classes on Linux" (Decisions to record) carries that form from placement to the class.
    For WP13's proposal:
    - It carries: the Unix root (`Root::Unix`, the record's choice 1), with `/` the only separator
      and `\` a character of a name; the environment's names kept as spelled (choice 3), since
      macOS's are case-sensitive too; and the walk's rules (choice 5; LINUX.md section 5), one
      component at a time, each link's target read and checked before it is followed, and a mount
      a user made refused. Its calls do not carry: `openat2` and `/proc/self/mountinfo` are
      Linux's, and a Mac would walk with `openat`'s `O_NOFOLLOW` and read its mounts with `statfs`
      [inferred].
    - It does not carry:
      - case: APFS ignores case by default, so choice 2's exact match in the strict classes would
        ask about every path spelled in another case than the job folder, while ignoring case
        would pass a second folder on a case-sensitive volume; choice 2 (d), a probe that asks
        each volume (`pathconf`'s `_PC_CASE_SENSITIVE` [inferred]), fits macOS better;
      - the refused spellings: in place of `/proc`, `/sys` and `/dev`, the names that reach a file
        by something other than its path, `/.vol/<device>/<inode>`, by which #733 (open)
        addresses its sockets, and `/dev/fd`, and the automounts that reach other hosts, `/net`
        and `/Network` [inferred];
      - second names: the system volume's firmlinks give each file under `/Users` a second name
        under `/System/Volumes/Data` [inferred], as WSLg's `/mnt/wslg/distro` does on Linux
        (LINUX.md section 5);
      - the folders: `~/Library` holds much of what Linux keeps under the XDG folders, the
        keychains and the browsers' profiles among them, so point 42's run-wide lists need a
        layout of their own.
    - So #516's `PathForm::Linux` keeps its name: macOS takes a form of its own rather than a
      shared Unix one.
48. **Reading the zone again while Eileen runs** (the owner, WP2, WP13; every OS). WP13's record
    notes that every OS reads the zone once at start, so a laptop that lands in another zone speaks
    the old one until Eileen restarts, and that the fix is one for every OS: the shell hears that
    the zone changed, reads it again and sends the core a new `LocalTime`, a new input that needs
    an amendment to BUILD.md section 3.3.3 (`docs/wp/WP13-macos.md:113-117`). Linux's half, for
    that amendment: the signal is the `Timezone` property of timedated
    (`org.freedesktop.timedate1`). timedated sends `PropertiesChanged` for it after each change of
    zone it makes, whether `SetTimezone`, the call behind `timedatectl set-timezone`, came over
    D-Bus or varlink (systemd's `src/timedate/timedated.c` at a6154956, :840-842, :878 and :918,
    the property marked `EMITS_CHANGE` at :1493). timedated starts on demand and leaves when idle
    (:1705-1710), so the shell listens without starting it, as the power facts' stream does
    (`PowerChanges`, LINUX.md section 7), and reads `/etc/localtime` again when the signal comes.
    A zone changed around timedated, the link rewritten by hand or the file behind it by a tzdata
    upgrade, sends no signal [inferred], so the link itself is the second source, read again at
    the moments the amendment chooses. Asked of the owner and WP2: the input and its section 3.3.3
    text, with each OS's signal; WP10 then builds Linux's watch in `eileen-shell-linux`, tested
    against a fake timedated on the private bus.

For WP3, from the brain's process in slice S1's stub conversation (`wp10/s1-brain-and-doors`):

49. **`eileen run` can exit before its brain has** (WP3; every OS [inferred], seen on Linux). At
    shutdown the harness aborts each session's task, which drops its driver and so kills its
    process, and then waits for the tasks alone (`crates/eileen-harness/src/component.rs`:141-163),
    not for the process's exit, as `Ending::finish` does when a session ends while the run goes on
    (`crates/eileen-harness/src/worker/claude.rs`). On Linux the dropped child goes to tokio's
    orphan queue, which reaps it only while the runtime still runs. In slice S1's stub conversation
    the brain was reaped in 25 of 25 repeats on an idle 12-core machine, and left a zombie (state Z)
    in 2 of 13 on one CPU shared with three busy loops (WSL2, 2026-12-22). Init reaps it, so nothing
    stays, but a run started at once after another could meet a brain that is still ending
    [inferred]. The fix proposed: at shutdown, await each killed process's exit within
    `STOP_DEADLINE`, as the speech process's owner does
    (`crates/eileen-runtime/src/speech/process.rs`, `own`). Then `tests/common/conversation.rs`
    can hold the brain to the speech process's check, gone and reaped, where its `FIXME` names this
    point.

For WP4, from opening ONNX Runtime on Linux (`wp10/speech-engines-linux`):

50. **`ort` cannot try a library twice** (WP4; every OS). In `ort` 2.0.0-rc.13 a load that failed
    marks the lock that holds the library as done
    ([`once_lock_std.rs`](https://github.com/pykeio/ort/blob/002f41a8e175eac7f6695ff361d2e51a50874c48/src/util/once_lock_std.rs#L46-L58)),
    so the next `ort::init_from` answers `Ok` and every call after it reads a library handle that
    nobody wrote. Making an `ort::Error` is such a call too, and panics when no library is open.
    On Linux `onnx::library` opens the library once in the life of the process, keeps the answer
    and has errors of its own
    (`eileen-speech::onnx::library::tests::a_library_that_did_not_open_is_never_tried_again`).
    Windows links its library today and cannot meet this. Asked of WP4: that
    `wp4/s1-speech-native` opens it through the same module on Windows and macOS.

## Surprises

- zbus bounds no connect. With 5.19, `Builder::build` was still connecting after 3 s, with a
  500 ms method timeout, both against a socket that accepts and never answers and against a
  server that finishes the SASL handshake and never answers `Hello` (#62), so a hung bus held a
  bridge job to its whole deadline, and the keep-awake holder bounds its connects itself (#85;
  the record "A job may bound a bus connect" below). zbus 6.5 bounds none either: it sends its
  handshake and `Hello` in one write and reads `Hello`'s answer inside the connect, where no
  method timeout applies, so neither a bus that never answers the handshake
  (`a_connect_to_a_silent_bus_never_finishes`) nor one that never answers `Hello`
  (`zbus_alone_waits_for_hello_past_the_method_timeout`) ends it, and its socket's connect waits
  for room in a full backlog with no end (its `runtime/tokio_rt.rs`, read on 2026-12-17). Since
  `wp10/bus-connect-bound`, `eileen-dbus-linux` bounds every connect by its connection's method
  timeout and drops it, its socket with it, past that.
- zbus 6.0 reads an error reply whose name its `fdo` module defines as `Error::FDO`, no longer
  `Error::MethodError`, which changed three answers without a compile error, each caught by a
  test: `name_owner`'s `NameHasNoOwner`, the notifier's closed notification and the AT-SPI2 walk's
  `UnknownMethod` fallback (#203). zbus 6 also puts its client and server APIs behind the
  `proxy` and `service` features, connects a Unix socket on tokio's reactor rather than a blocking
  thread, removes a dropped stream's match rule through its connection's own runtime handle, so a
  stream dropped outside the runtime's context no longer panics, and builds no connection outside
  a tokio runtime while its own, `default-rt`, is off. Up to 6.2, a send dropped midway left
  part of its message on the socket, so a bridge job cancelled at its deadline in the middle of a
  send tore the shared connection: the bus read the next call as the rest of the message, and
  that call passed its method timeout. zbus 6.3 writes the rest ahead of the next send
  (`a_job_cut_off_in_the_middle_of_a_send_leaves_the_kept_bus_whole`). The Secret Service
  keyring store asks for zbus 5, so beside 6.5.0 it would bring a second zbus with its own
  async-io runtime rather than turn on the workspace's zbus's default features; `SecretStore`
  still waits.
- GNOME's GlobalShortcuts portal is not a key's state: `Activated` repeats while a key is held,
  and no `Deactivated` comes for a key let go after one of its chord's modifiers (LINUX.md section
  3, from #93). Hold-to-talk on GNOME cannot rely on the release.
- xdg-desktop-portal 1.18.4 to 1.21.2 keeps a session whose backend restarted, and its client
  hears nothing: the session hears only the backend session's own `Closed` (`src/session.c`,
  `src/xdp-session.c` from 1.20.0), and xdg-desktop-portal-gnome 48 to 50 and
  xdg-desktop-portal-kde 5.27 and 6.3 send none as they exit; GNOME's quits its main loop on
  losing its name, and KDE's sessions close only when asked. Read in the sources on
  2026-12-17; the shortcuts holder follows the backends' names for it
  (`wp10/shortcuts-backend-restart`).
- On 2026-10-26 `cargo deny --locked check` failed on `main`'s lock, which was green on
  2026-10-25: four RustSec advisories had their ids assigned that day, RUSTSEC-2026-0391, -0398,
  -0403 and -0410, against `zstd` 0.13.3, `zstd-safe` 7.3.0 and `zstd-sys` 2.1.1, which `zip`
  2.6.1 brings in through `sherpa-onnx-sys`'s build script. Every pull request's `hygiene` job
  failed on them until #114 ignored them in `deny.toml` with three bans (decision D80, accepted on
  `main`), and cargo-deny passes on `main` since 1013e1c. Ten informational `unsound` advisories
  against `zstd-safe` 7.3.0 pass only because `deny.toml` sets no `unsound` scope, which D80 leaves
  to the owner.
- `PR_SET_PDEATHSIG` fires when the thread that forked the child ends, not the process, so a
  child spawned from a tokio blocking-pool thread, which exits after 10 s idle, would die with it
  (#106). An unreaped leader, even a zombie, keeps its PID, so killing its group by that PID is
  safe exactly while tokio still holds it.
- `setsid` gives every child a new autogroup, which defeats nice-based ordering against the core
  in the root CPU cgroup on Ubuntu's default kernels (#115).
- tokio reaps only the children it spawned, so nothing reaped the detached guard on Unix (#117).
- The `/proc/<pid>` folder of a process that is not dumpable stays its user's: the kernel gives
  only the files in it to root, keeping the owner of a folder anyone may read, so a check of
  the folder's owner would pass such a process. `Peer` reads the owner of its open `stat` file
  instead (`wp10/ipc-linux-callers`).
- A `sock_diag` request for one socket, without `NLM_F_DUMP`, can answer another: the kernel's
  lookup falls back to a listener bound at the asked socket's own end, and finds an IPv6 socket
  that connected through IPv4-mapped addresses, answered as IPv6. `tcp_client_pid` reads a
  socket of other ends as no connection, and names the dual-stack one
  (`wp10/ipc-linux-callers`).
- rustix's `Signal` is never 0, so `pidfd_send_signal(pidfd, 0)`, the plan's test that a job's
  leader still holds its session's number, has no safe form. The leader is the supervisor's own
  child, so `waitid(P_PIDFD, WEXITED | WNOHANG | WNOWAIT)` answers it without reaping
  (`wp10/ipc-linux-callers`).
- A connect to a file that is not a socket is refused with `ECONNREFUSED`, as one to a socket
  nothing listens on is, so a stale-socket check that trusted the refusal alone would delete
  any file at the name; the `ipc` module's `bind` reads the file's type first
  (`wp10/ipc-linux-pipes`).
- A socket between its `bind` and its `listen` refuses a connect as a stale one does, so two
  servers that start at once could both pass the stale check and both bind, one at a name with
  no file; the `ipc` module's server holds its name with a `flock` on `<name>.lock` for its
  whole life, on a descriptor that closes on exec, since the supervisor's spawn closes no other
  descriptor in the child and every child would otherwise keep the name
  (`wp10/ipc-linux-pipes`).
- The build guard's slot lock lives on `cargo xtask`'s close-on-exec descriptor, so a killed
  `cargo xtask` freed the slot at once while cargo kept building (#108).
- RealtimeKit refuses every client that speaks only D-Bus on a default Ubuntu desktop: Linux's
  `RLIMIT_RTTIME` is unlimited by default, and rtkit asks for a hard limit at most its
  `RTTimeUSecMax`, with an `AccessDenied` that cannot be told from polkit's. rtkit 0.14 keeps a
  record of each thread's priority, which `MakeThreadHighPriority` leaves, and makes recorded
  threads real-time again after a suspend; rtkit 0.13 answers `Get` but not `GetAll`, so zbus's
  property cache cannot be used (#80, #90). Both take a thread id of 0 for the caller's main thread,
  and answer an id that is no thread of the caller's with `org.freedesktop.DBus.Error.Failed`,
  before the rate limit counts the call (`lookup_client`, `wp10/audio-thread-by-id`).
- Neither std nor rustix 1.1.6 has `sched_getscheduler` or `sched_getparam`, so a crate with no
  unsafe code reads a thread's policy from procfs: fields 40 (`rt_priority`) and 41 (`policy`) of
  `/proc/self/task/<tid>/stat`, counted after the last `)`, since a thread's name may hold spaces
  and parentheses. A join returns once the kernel clears the thread's id, a little before procfs
  unlists the thread, so the test that an ended thread reads as an error tries again within a bound
  (`wp10/rtkit-realtime-threads`).
- notification-daemon crashes on Wayland, so the desktop lane runs it on an Xvfb display of its
  own; WirePlumber exits if it starts before PipeWire's sockets; logind refuses a VT number on a
  seat without VTs and one another session holds; and xdg-desktop-portal exports `Inhibit`
  whether or not its backend can start, so the lane pings the GTK backend too (#83).
- polkit on Ubuntu 26.04 gives `org.freedesktop.login1.inhibit-block-sleep` `auth_admin_keep` to
  any process and `no` on 24.04, so a process outside every session cannot take the sleep lock
  unattended (#83).
- tracing-error's `ErrorLayer` formats a span's fields once, when the span opens, and has no
  `on_record`, so a span trace shows only the fields a span had then (#86). tracing-appender's
  guard prints to stdout when its buffer is full at drop (#92).
- Cargo unifies features across the build, so one crate that asks for `zbus` with its default
  features turns them on for every crate. The Secret Service keyring store does, which is why
  `SecretStore` waits (its record below).
- `cargo xtask` finds the repository from `CARGO_MANIFEST_DIR`, fixed when xtask compiles
  (`repo_root` in `xtask/src/lib.rs`). With a `CARGO_TARGET_DIR` shared between worktrees,
  `cargo xtask pr-meta` ran a binary that another worktree had built, and checked that worktree's
  head. Each worktree keeps its own target folder, as BUILD.md section 6.1 rule 6 asks.
- On Ubuntu 26.04 GTK loads every image through glycin, whose loaders run in a sandbox that
  bwrap makes, and bwrap refuses to start in a non-root process that holds any permitted
  capability, a refusal glycin does not fall back from, so GTK 3 aborts on its first icon.
  pam_systemd in systemd 259 gives a regular user's seat login `CAP_WAKE_ALARM` in its ambient
  set, and systemd keeps it for a unit with `PAMName=`, so the lane's session unit leaves it out
  of its bounding set (#91).
- With no GNOME session manager, xdg-desktop-portal-gtk answers an idle `Inhibit` with
  `Response` 0 before its own `org.freedesktop.ScreenSaver` call returns, and that call fails
  where nothing owns the name, as in the lane's session: `DesktopHolder::Portal` there says that
  the portal took the request, not that the screen stays on (#91).
- The runner's Ubuntu mirror can serve the desktop lane's 99.6 MB of packages at 45 to 50 kB/s,
  a download that keeps moving, so no apt timeout ends it: the scheduled run of 2026-10-27 on
  `main` (40479985013) was cancelled at the job's 30 minutes inside the install. apt takes a
  trusted index's copy of a version over a local `.deb` of it, so the cached packages install
  without the mirror only from apt's archive folder, with `--no-download` (#121).
- zbus marks a connection whose socket failed closed only in the socket's reader, once it has
  failed the pending calls and handed the error to the connection's streams, so a caller that
  connects again through `Buses` right after the failure can get the failed connection back;
  `eileen-audio-linux`'s promoter waits for the mark, at most `METHOD_TIMEOUT` (#123).
- On Windows tokio reads a child's pipe as a blocking file, each pending read holding a thread
  of the blocking pool, so forwarding every child's stderr that way would fill the pool's 16
  threads; #118 reads it on a named thread of its own (`supervisor.err`).
- Ubuntu's tzdata (2026c on 24.04) ships fat zone files, each transition written out to 2037
  (New York's is 3552 bytes, the slim one 1744, and the last of its 64-bit block is in November
  2037), so its footer rules matter only after 2037. glibc 2.39 reads RFC 9636 section 3.3.1's
  all-year daylight saving rule (`XXX3EDT4,0/0,J365/23`) as standard time for the first hours of
  each year; no zone of 2026c has such a rule, and `zone` keeps daylight saving time all year, as
  tzcode does (#202).

- Under WSLg, `XDG_RUNTIME_DIR` is `/mnt/wslg/runtime-dir`, a tmpfs of mode 0777 without the
  sticky bit on this machine (2026-11-10), where the XDG Base Directory specification asks for
  the user's own folder with mode 0700, so Eileen's socket and `run/` folders check their own
  owner and mode and never rely on the parent's (LINUX.md section 5). And a core there serves
  from `/mnt/wslg/runtime-dir/eileen/`, so a client without the variable, which falls back to
  `/run/user/<euid>`, looks in `/run/user/<euid>/eileen`, where the core is not: `NoServer`
  where logind made that folder (WSL with systemd), `Os` (`open`) where it is missing, as on
  this machine, WSL without systemd, whose `/run/user/` is empty, root's with mode 0755
  (2026-12-20).
- rustix 1.1.6, the workspace's since #214 (1.1.5 before), wraps `SO_PEERCRED` but not
  `SO_PEERPIDFD` (Linux 6.5), so the one call that gives a peer's pidfd from its socket needs
  `libc`, which BUILD.md section 4.1 did not pin until #197 (`wp10/idle-io-priority`) took it
  for `ioprio_set` (Planned).
- WSLg mounts the distribution's own root file system a second time, read-only, at
  `/mnt/wslg/distro` (same device, root `/`), so every file under `/home` has a second name
  there. A bind-mount rule by mount root (field 4 of `mountinfo` other than `/`) misses it, and
  would refuse every path on a btrfs install whose subvolumes mount with roots `/@` and
  `/@home`, so `PathProbe` on Linux finds second names by device (LINUX.md section 5).
- A D-Bus service that quits with a call unanswered leaves its caller dbus-daemon's
  `org.freedesktop.DBus.Error.NoReply`, not `ServiceUnknown`, which comes only for a call sent
  after it left; and a service may answer any error name itself, the bus's own included. So
  `MprisSessions::control` finds a player gone only from an error the bus can have sent in its
  place, after the bus confirms its unique name has no connection (#299). zbus 6 reads
  `ServiceUnknown` and `NoReply` without their sender, so those two count as the bus's.
- tokio 1.53.3, the workspace's, deprecates `AsyncFd::new` as unsound (tokio#8587) for
  `AsyncFd::register`, which is `unsafe`, so a crate that forbids `unsafe` cannot put a raw socket
  on the reactor at all; `wp10/machine-displays` reads its netlink socket on a named thread that
  waits in `poll`. And the kernel refuses an unprivileged process's send to a
  `NETLINK_KOBJECT_UEVENT` socket, to a port id as well as to a group (`EPERM`, measured on
  WSL2's 6.18 kernel), so only a process with `CAP_NET_ADMIN` or the kernel can reach it, and no
  test without privilege can send to one. WSL2 opens the socket but lists no DRM connector, and
  `/sys/class/drm` holds only `version` there.
- In tokio's paused time a test's clock jumps to the next timer as soon as its task waits, while
  a thread of its own still runs in real time: once each display count had a deadline, the unit
  tests saw counts they had answered given up at it. An answer in a tokio channel is not yet a
  wake either: the oneshot puts it there before it wakes the receiver, and the clock can jump in
  between. Their helper now polls until the half has taken the answer of the count under way
  before the clock may move (`wp10/machine-displays`, `wp10/steady-display-test`,
  `eileen-shell-linux/src/displays/tests.rs`); any test of a deadline on a thread's answer
  under paused time needs the same.
- std's `Path::starts_with` compares components as written, so `/home/sam/Documents/../.ssh`
  starts with `/home/sam/Documents`, and the empty path starts every path. `recently-used.xbel`
  is written by any process of the user and its paths keep their `..`, so the recent files'
  watch counts only absolute paths with no `..`, as roots and in the list (`wp10/recent-watch`).
- GLib 2.80 (Ubuntu 24.04) reads the last of a key or a group written twice in a key file, where
  Eileen's desktop entry parser keeps the first; its `g_filename_from_uri` drops a `file:` URL's
  query and fragment and answers another host's path with the host beside it; and its
  `g_shell_parse_argv`, which reads `Exec`, takes `'a b'` as one argument and `"a"b` as `ab`.
  Measured with GLib's own `KeyFile`, `filename_from_uri` and `shell_parse_argv` on 2026-12-13;
  `shortcut_target` refuses each such entry (`wp10/path-probe-desktop-entries`). And its
  `KeyFile` trims only ASCII blanks, the vertical tab not among them, at a line's start, around
  the `=` and (a space, tab or carriage return only) after a group's `]`: `Exec=` followed by a
  no-break space and `/usr/bin/x` keeps the space, and `shell_parse_argv` gives the relative
  program that starts with it, which runs from the entry's `Path` folder. Measured on
  2026-12-17; the parser trims what GLib trims, and `shortcut_target` refuses a value that
  starts with any other space and a relative program with a `/`.
- Qt's PNG writer stores any text of 40 characters or more compressed, as `zTXt` or a compressed
  `iTXt` (`set_text` in qtbase's `qpnghandler.cpp`), and nearly every `Thumb::URI` is that long.
  `GLib`'s check of a thumbnail reads `tEXt` alone (`gio/thumbnail-verify.c`), so it finds no
  URI in a thumbnail written through Qt and calls it invalid, and so does
  `wp10/recent-thumbnail`'s reader, which reads uncompressed `iTXt` too. Whether KDE's
  thumbnailer writes its keys through Qt's text API is to be measured on KDE.
- `image` 0.25.10 with `png` and `jpeg`, BUILD.md 4.1's pin, brings four crates whose newest
  releases were inside the 14-day cooling-off period on 2026-12-17, when `wp10/recent-thumbnail`
  first locked it: moxcms 0.8.2 (2026-12-11), pxfm 0.2.2 (2026-12-14), zune-core 0.5.5
  (2026-12-15) and zune-jpeg 0.5.17 (2026-12-16). Cargo takes the newest, which check 13
  (`deps-age`) refuses, so the lock holds releases past the period, set with
  `cargo update --precise`: moxcms 0.8.1, which takes pxfm 0.1.30, zune-core 0.5.4 and
  zune-jpeg 0.5.15. The newer ones pass the check from 2026-12-30.
- xdg-desktop-portal makes a request before it replies to the call that asks for it, and a late
  `Close` dismisses a chooser but cannot take back a launch (read on 2026-12-17 at tag 1.21.1,
  the desktop lane's version: `src/open-uri.c` and `src/xdp-request.c`; the same code at 1.18.4,
  Ubuntu 24.04's, in `src/open-uri.c` and `src/request.c`). `handle_open_uri` calls
  `xdp_request_export`, then `xdp_dbus_open_uri_complete_open_uri` with the handle, then
  `g_task_run_in_thread (task, handle_open_in_thread_func)` (lines 993, 994 and 998 at 1.21.1;
  965, 966 and 970 at 1.18.4). That function holds the request's lock while it either calls
  `launch_application_with_uri` (line 871) or sets the backend's request and asks the backend to
  show the chooser (908 and 916); `if (request->exported)` guards only the `Response` it sends.
  `xdp_request_handle_close` (line 74) takes the same lock and, for a request still exported,
  closes the backend's request (`xdp_dbus_impl_request_call_close_sync`), which dismisses the
  chooser, and unexports it; `send_response_in_thread_func` launches the chosen app only on a
  response of 0 (lines 364 and 384). So a `Close` that comes after the reply dismisses a chooser
  shown and keeps its choice from opening, and does nothing to an app launched without one; a
  `Close` sent before the portal has made the request finds no object there; and one the portal
  handles before the thread takes the lock unexports the request, after which the thread still
  launches the app, or shows a chooser that no later `Close` reaches. The portal also ends a
  sender's requests when its connection closes (`on_peer_disconnect`, line 203; at 1.18.4
  `close_requests_for_sender`). `Request::call`'s late close therefore waits for the reply, and
  closes the handle the reply names (`wp10/open-portal-close`).
- GLib 2.80 reads file types otherwise than the specifications in nine ways, each measured with
  `gio mime` and `gio info` over fixture XDG folders on 2026-12-17 (`wp10/path-probe-handler`).
  It takes a type's associations from `mimeinfo.cache`, never from the desktop entries'
  `MimeType` lines (with no cache, `gio mime text/plain` finds nothing); it runs a default the
  type has no association with, even one a `Removed Associations` line in the same file
  removes; it passes over an entry whose `TryExec` or `Exec` program is missing for another
  folder's entry of the same ID, and does the same for a `Hidden` entry and one that is not an
  application; it reads the deprecated `defaults.list` after `mimeapps.list` in each data
  folder; `xdgmime` takes the longest suffix before the weight and ignores a more important
  folder's `__NOGLOBS__` (and it gives every type of that suffix whatever its weight, trying
  `*.[1-9]` and other such globs only when the simple ones found fewer than two); it matches an
  unflagged pattern as written, against the name and its lower case; it reads a data folder's
  `mimeinfo.cache` as that folder's additions, before its `Removed Associations`; and it keeps a
  type's removed associations removed while it falls back to the type's parents. And
  shared-mime-info 2.4 writes each case-sensitive glob twice in `globs2`, flagged and not, which
  a reader that keeps both, as the specification's merge rule allows, reads as `.c` being C or
  C++ alike. `handler` follows GLib where the specification is silent and refuses where the two
  disagree.
- Mutter fires a user-active watch at the next input event, not only at a return from idleness:
  mutter 46's `meta_idle_monitor_reset_idletime`, which every input event but Clutter's own
  synthetic ones and pointer crossings calls, fires every user-active watch it holds, and a watch
  is gone once it fires (`src/backends/meta-idle-monitor.c` and `src/core/events.c`, read on
  2026-12-18). So it marks a return from idleness only when it is added once the user is idle, as
  its doc's pairing with an idle watch has it; added again at once after each firing, it would
  fire at nearly every event while the mouse moves, and `LinuxShell` waits `ACTIVITY_PAUSE`
  (500 ms) before it adds the next (`wp10/shell-physical-activity`).
- GlusterFS and davfs2 mount through FUSE, so `/proc/self/mountinfo` never names a mount
  `glusterfs` or `davfs`, the types `mount -t` takes, which the path probe's list of network file
  systems had. GlusterFS's client calls `mount(2)` with `fuse.glusterfs` and `server:volume` as
  the source (`contrib/fuse-lib/mount.c` and `xlators/mount/fuse/src/fuse-bridge.c`), and davfs2
  with plain `fuse` and its URL as given, whose scheme mount.davfs(8) lets the user leave out
  (`src/kernel_interface.c`, `src/mount_davfs.c`), both with `user_id` the caller's, 0 when root
  mounts them (all read on 2026-12-18). So a mount of this machine that root made with either was
  walked, where Findings for other packages, point 10, has it refused; `LinuxPathProbe` now checks
  their hosts, and those of any FUSE source that holds a URL (`wp10/shell-linux-fixes`). A
  Gluster source names only the first server the client may fetch the volume file from
  (`mount.glusterfs` turns `h1,h2:/gv0` into a `--volfile-server` for each, and `fuse-bridge.c`
  gives the kernel the first), while files reach the hosts of the volume's bricks, which no mount
  line names: a volume with a brick on this machine, mounted by another server's name, is still
  walked. And a plain `fuse` mount that root made whose source is a name, not a path, counts as
  davfs2's, so one that reaches no network is refused when that name names this machine, the
  price of davfs2's URL with no scheme.
- RealtimeKit grants `SCHED_FIFO`, not `SCHED_RR`, when rtkit-daemon runs with
  `--scheduling-policy=FIFO`: rtkit 0.13's and 0.14's `rtkit-daemon.c` keep one policy for every
  grant in `sched_policy`, `SCHED_RR` unless that option sets `SCHED_FIFO`, and use it in
  `process_set_realtime`, for each `MakeThreadRealtime` and, on 0.14, for each thread a resume
  after a suspend makes real-time again; none of rtkit's three properties reports it, and the
  upstream `rtkit-daemon.service` of both starts it with no option, so a daemon grants `SCHED_FIFO`
  only where someone has added it (read on 2026-12-18). `eileen-audio-linux`'s docs and the
  RealtimeKit decision below said rtkit grants only `SCHED_RR`, and a ticket's revert took a FIFO
  grant for a change since, which left the thread real-time with no ticket
  (`wp10/rtkit-fifo-revert`).
- GLib reads a desktop entry's booleans as `true` or `1` with any ASCII blanks after them, and
  `false` or `0`, where the Desktop Entry Specification's value types allow only `true` and
  `false`: `g_key_file_parse_value_as_boolean` (`glib/gkeyfile.c` at 2.80.0, read on 2026-12-18)
  compares the value up to its last byte that `g_ascii_isspace` does not take, and GLib 2.80.0's
  `g_desktop_app_info_get_boolean` read `1` and `true` with a space or a tab after it as true, and
  `true` with a no-break space after it, `yes`, `t` and nothing as false, measured that day. GNOME's
  menu reads `Hidden`, `NoDisplay`, `Terminal` and `DBusActivatable` so; the app index took only
  `true`, and Rust's `trim` dropped a no-break space that GLib keeps (`wp10/apps-entry-fixes`).
- A D-Bus-activatable app's well-known name is its desktop entry file's own name less `.desktop`,
  not its desktop file ID, which names a subfolder too: the specification's D-Bus Activation
  section says so, and GLib 2.80 takes the file's basename (`gio/gdesktopappinfo.c`,
  `g_desktop_app_info_load_from_keyfile`), only when it is a well-known name, and starts any other
  entry from `Exec`. Measured on 2026-12-18 under `dbus-run-session` with `dbus-monitor`:
  `applications/vendor/org.example.Editor.desktop` was activated at `org.example.Editor` on
  `/org/example/Editor`, and an `editor.desktop` with `DBusActivatable=true` ran its `Exec` line;
  one with no `Exec` either GLib lists and cannot start ("Desktop file didn't specify Exec
  field"), and its ID hides the lower folders' copies of it. GLib also compares `Type` with
  `strcmp`, keeping any blank after `Application`. The opener had named the app by its desktop
  file ID (`wp10/apps-entry-fixes`).
- tumbler writes `Thumb::MTime` with microseconds, the seconds, a point and six digits
  (`1797612361.002841`): tumbler 4.18.1, Ubuntu 24.04's, measured on a private session bus on
  2026-12-18, and 4.20.1's and master's `plugins/xdg-cache/`, which print it as the seconds and
  `.%.6` of the microseconds where `xdg_cache_thumbnail_save_image_data` (`xdg-cache-thumbnail.c`)
  writes a new thumbnail and where `xdg_cache_cache_write_thumbnail_info` (`xdg-cache-cache.c`)
  serves `Copy` and `Move`, and read it back with `g_ascii_strtod` (read the same day). The
  Thumbnail Managing Standard gives the modification time in seconds, as `stat` does, and `GLib`'s
  check (`gio/thumbnail-verify.c`, `check_integer_match`) takes digits alone, so `GLib` finds none
  of tumbler's thumbnails valid. Before `wp10/thumbnail-session-fix`,
  `LinuxRecent` refused them too. With tumbler on the bus,
  the desktop lane's stage (`wp10/session-thumbnailer`) found the thumbnails tumbler wrote, 128 by
  72 pixels for a picture of 256 by 144, and its four cases that need one broke where `LinuxRecent`
  found none; with a scratch change that compared the seconds alone, all four were kept and the
  stage left no thumbnail behind. Tumbler 4.20.1's `tumbler-file-info.c` takes GIO's seconds and
  microseconds. `LinuxRecent` now checks all six digits against the file's nanoseconds divided
  by 1000, dropping the remainder. Whole seconds still suffice for the standard form.
- mpv-mpris 1.2, which Ubuntu 26.04 ships as 1.2-1 (packages.ubuntu.com, read on 2026-12-18),
  answers `CanGoNext` and `CanGoPrevious` false whenever mpv's playlist holds one item, whatever
  its loop setting: its `can_go_next` and `can_go_previous` return false for a `playlist_count`
  of 1 before they look at the loop (`mpris.c` at tag 1.2, read on 2026-12-18). The desktop
  lane's mpv plays one `lavfi` item (`.github/linux-desktop/session.sh`, where it starts mpv),
  so `LinuxMedia` refuses `Next` and `Previous` there, as it does for any player that says it has
  no next or previous track (`plan` in `eileen-apps-linux`'s `src/mpris.rs`), and
  `control_sends_each_action_to_the_session`, which sends both, could not be kept on that mpv even
  with the record of the calls it received that the lane lacks today. With two items and
  `--loop-playlist=inf`, both answer true wherever mpv is in the list; that change to
  `session.sh`, WP0's file by #83's amendment, is an amendment. Read in the source alone: the lane
  has not shown it.
- Two Linux tests that take about a second here timed out on loaded hosted runners. In the
  desktop lane's scheduled run 50471673144 on 2026-12-19,
  `machine_probe::a_profiles_daemon_that_does_not_answer_leaves_battery_saver_to_the_files`
  failed after 1.048 s in `facts` (`machine_probe.rs:392`), with `DeadlineExceeded` naming
  `MachineProbe::facts`, not in `load_within`: of its 1 s, the daemon that never answers waits
  out half, and the fixture's files, which take under 4 ms here, did not finish in the other
  500 ms. That night's session tests passed, and the run failed. In merge-queue run 50665420723
  on 2026-12-20 (`mergify/merge-queue/d56272ff04`), the required `logic-linux` job stopped
  `recent_watch::an_overflowed_queue_reads_the_list_again` at nextest's 60 s limit, failing the
  whole batch with every pull request in it. That test flooded the inotify queue with `fs::write`
  about 16,400 times, each an open with `O_TRUNC`, a write and a close, the pattern ext4's
  default `auto_da_alloc` meets by forcing the file's data to disk at the next journal commit
  (the kernel's ext4 documentation, read on 2026-12-21). Since `wp10/fix-loaded-runner-flakes`
  each call of the two hung-daemon tests has 3 s, and the overflow test opens its two files for
  writing and closes them, with no truncation or write.
- A press of the dictation key does not order an idle watch's firing before it. `shell_activity`'s
  module doc called a key press after a firing the barrier that shows how many activities the
  firing sent, and four of its checks fired a watch and pressed the key at once. In push run
  50694903805 on `main` at 8b541a8c on 2026-12-20, the required `logic-linux` job failed
  `shell_activity::a_restarted_idle_monitor_gets_a_new_watch` at `shell_activity.rs:287`, where
  the sink took the key's `Down` with no `PhysicalActivity` before it. Both reach the sink through
  one channel in the order they were sent, but different tasks send them, each from a signal on a
  connection of its own: the watch's follower sends the activity at `WatchFired`, the shortcuts
  holder the edge at the portal's `Activated`. The fake monitor also reports a watch added before
  zbus sends its reply, so the follower can still be waiting for that reply when the test fires,
  with the firing queued behind it. Since `wp10/fix-shell-activity-barrier` each of those checks
  waits for the firing's activity before it presses the key.
- quick-xml 0.42.0 passes a raw NUL in an attribute value on, though XML allows no NUL character:
  it refuses `&#0;` (its `escape.rs`), not the byte itself. So the bookmark reader read
  `href="file:///a<NUL>b"` as the path `/a<NUL>b`, where an escaped `%00` was refused, until
  `wp10/recent-xbel-fuzz`, whose property tests found it at about 33,000 cases of seeds mutated.
  The 256 cases of a pull request's run would rarely meet it.
- WSLg's PulseAudio lets a cookie of zeros in at `$XDG_RUNTIME_DIR/pulse/native` only when the
  kernel attaches the client's uid to its `AUTH`, and a client that sends no credentials gets
  that by a race (`wp10/audioserver-client`, Measured). PulseAudio 17.0 lets a client in by the
  uid of the credentials on its packet before it checks the cookie (`command_auth` in
  `pulsecore/protocol-native.c`). Linux attaches the sender's credentials to a write when either
  end has `SO_PASSCRED` on or the server has not yet accepted the connection
  (`unix_maybe_add_creds` in `net/unix/af_unix.c`, 6.18), and PulseAudio turns the option on
  for each connection only after accepting it (`pa_iochannel_creds_enable`), so an `AUTH`
  written in between carries no uid (the overflow uid, 65534) and the cookie of zeros is
  refused. That explains #522's error 1, access denied, there on 2026-12-18, and the first
  measurement of this branch, which was let in. libpulse sends `SCM_CREDENTIALS` with its
  `AUTH`; the client turns `SO_PASSCRED` on for its own socket before its first write, which
  attaches its uid to every write whatever the server's timing.
- With no microphone, the default source is what the speakers play (`wp10/audio-linux-streams`).
  PulseAudio 17.0 takes the best of all its sources and only ranks a sink's monitor below the
  others, and above one with nothing plugged in (`compare_sources` in `pulsecore/core.c`), so a
  machine with speakers has a default source, and a record stream that names no source gets it
  (`pa_namereg_get` in `namereg.c`). WirePlumber counts sinks among the candidates for the default
  audio source too (0.4.17's `modules/module-default-nodes.c`, 0.5.8's
  `scripts/default-nodes/rescan.lua`), and `pipewire-pulse` 1.4.0 then names the sink's monitor
  (`get_default` in `module-protocol-pulse/pulse-server.c`). An open microphone whose headset is
  unplugged moves there the same way. Taken as it comes, Eileen would hear its own voice as the
  user's, so `default_capture` and `CaptureStream::microphone` answer `NotFound` for a default
  source that monitors a sink (`SourceInfo::monitor_of_sink`), and a microphone that has moved
  hands on no more audio, so its host opens it again and the check runs again. A default that turns
  into a monitor between that check and the stream's creation was not seen until
  `wp10/capture-own-identity`, whose open looks up the source its stream was given too. Read in the
  sources, and the default source of a server with no microphone seen on both (Measured); an
  unplugged one is not (Not yet verified).
- On PulseAudio, an open loopback stays on the old sink when the default sink changes, while there
  is a microphone, and nothing says so (`wp10/audio-linux-streams`). PulseAudio 17.0 moves only the
  streams of the old default to the new one: a new default sink takes the old sink's inputs
  (`pa_sink_move_streams_to_default_sink` in `pulsecore/sink.c`), and a new default source the old
  source's outputs (`pa_source_move_streams_to_default_source` in `source.c`), which a monitor is
  not while there is a microphone. Naming the monitor does not hold the stream there: that function
  spares only a stream whose `preferred_source` is the old one, which a client's own choice of
  source never sets (`pa_source_output_new_data_set_source` with `save` false in
  `protocol-native.c`). So once a headset is plugged in, the speakers' stream hears `Moved` while
  the loopback goes on recording the old sink's silence, whose buffers `eileen-audio`'s device
  thread takes for a device at work, since it counts buffers and not sound (`Watch::quiet` in
  `crates/eileen-audio/src/device/keeper.rs`), and echo cancellation would lose its reference. The
  server's events tell a client that asks for them (`SUBSCRIBE`), as the client's `DefaultsWatch`
  does since `wp10/audioserver-subscribe`; no host takes the watch yet, and
  `eileen-audio-linux::it::streams::an_open_loopback_hears_nothing_of_a_new_default_sink` holds how
  a loopback is without it. PulseAudio does move the loopback, and says so, in two cases: when the
  sink itself goes, to the default source (`pa_source_unlink`), the microphone where there is one;
  and when its monitor is the default source, there being no microphone, and another source takes
  over, the new default sink's monitor or a microphone just plugged in, with the loopback's own sink
  still there. So a loopback that has moved hands on no more audio, and the user's own voice never
  passes for what the speakers play. Read in the sources; that a new default sink leaves the stream
  on the old one, in silence and with no word, is seen on PulseAudio 17.0 too, where a WirePlumber
  session moves it ([audio-session-tests.md](WP10-linux/audio-session-tests.md), Surprises and
  Measured), and the two moves are not (Not yet verified).
- With no output device, the default sink is a placeholder that plays into nothing
  (`wp10/audio-linux-streams`). PulseAudio 17.0's `default.pa` loads `module-always-sink`, which
  holds a null sink, `auto_null`, "Dummy Output", while there is no other sink but a filter's, and
  `pipewire-pulse` 1.4.0's own configuration loads one that does the same with PipeWire's
  `module-fallback-sink`, by the same name. A playback stream opens there, or is moved there when
  the last device goes, and its buffers are taken as a device takes them, so a host would count it
  as working and a reply as played. So the speakers' open looks the default sink up first, within
  its one deadline, and it and the loopback's lookup answer `NotFound` for a default sink of that
  name, as where there is none. A stream moved there reports `Changed`, and its host's next open is
  refused; with no stream left for the server to move back, a device that returns is found by the
  host's next try. The name alone tells: a null sink of the user's own by another name counts as
  speakers, and so does a filter over the placeholder. Seen on both servers (Measured).
- A playback stream's first fill says nothing of its sink (`wp10/audio-linux-host`). The server asks
  for the prebuffer before the sink runs, and for more only as it plays. `eileen-audio`'s device
  thread counts buffers, and gives a device 5 s for its first and 1 s between any two after it, so
  a sink that took 2 s to start (a null sink just loaded) was counted from the prebuffer, taken for
  a quiet one at 1 s and opened a second time. So the host fills the prebuffer itself, with silence.
- The placeholder sink (above) is no device to `eileen-audio` (`wp10/audio-linux-host`). Its device
  thread counts buffers, which the placeholder takes as a device does, so on it the core would hear
  `DeviceChanged` where Windows gives `Stalled`, and a reply would count as played. The refused open
  is `AudioError::NoDevice`, and the device thread asks again after 0.25 s, then after longer waits
  of at most 4 s, until a device is back
  (`eileen-audio::device::pulse::tests::the_speakers_open_once_a_real_sink_replaces_the_servers_placeholder`).
  `pipewire-pulse`'s own configuration (`pipewire-pulse.conf`) loads the placeholder's module,
  `module-always-sink`, in 1.0.5 on Ubuntu 24.04 and in 1.6.2 on 26.04: the first is seen on a
  server (Measured), the second read alone (Not yet verified).
- quick-xml 0.42 drops a UTF-8 byte order mark only when the first fill of its buffer holds all
  three bytes (`remove_utf8_bom` in its `reader/buffered_reader.rs`). Through a smaller buffer
  the mark is read as text and every offset after it moves by three, so the nightly fuzzer found a
  `recently-used.xbel` whose error named another byte read a byte at a time (#1188). Since
  `amend/recent-xbel-bom` the reader takes the first three bytes whole and hands them to quick-xml
  from memory
  (`eileen-apps-linux::recent::xbel::tests::a_byte_order_mark_reads_the_same_through_any_buffer`,
  `fuzz/regressions/recent_xbel/crash-8150a3c2ca7cf8a3f7c238c99d5abab169261446`).

## Decisions to record

Twenty-three proposed decision records for the owner, in the shape of
[DECISIONS.md](../DECISIONS.md), whose last record is D100 (`wp10/onnxruntime-linux-row`, #771,
proposed), after D99 (#759, of 2026-12-21; WP10's own D80 came from #114, accepted under the owner's
standing rule); D87 and D88 are not on `main`, since the owner's open #169, which conflicts with
`main`, numbers its two records so, and `xtask/tidy/decisions.toml` holds both for it. They have no
numbers here: a record of these takes the next number that neither `main` nor an open pull request's
record holds when the pull request that adds it to that log is published, D101 on 2026-12-22. The
pull request that adds them changes `docs/DECISIONS.md`, so it also updates `docs/PLAYBOOK.md` or
says why not (BUILD.md section 4b.3, check 30), which `pr-meta` checks since #232, and keeps the
log's grammar and numbering, which `lint-repo`'s check 12 checks since #291.

### Linux support, Ubuntu first, as WP10

- Date: 2026-10-21
- Status: proposed (by the assistant, for the owner to accept, change or strike)
- Decision: The plan supports Linux, Ubuntu first, through a new work package, WP10, whose text
  is LINUX.md section 8. The reference desktop is Ubuntu 26.04 LTS with GNOME on Wayland; Ubuntu
  24.04 LTS is supported where its desktop allows, and KDE Plasma and wlroots compositors come
  second. WP10 runs beside W0 to W6 on a Linux machine of its own, holds none of the owner PC's
  build slots, and lands in phases L0 to L3 with the acceptance of LINUX.md section 7. It owns the
  `-linux` crates (the five that mirror a Windows crate, and `eileen-dbus-linux`), `docs/LINUX.md`, `docs/wp/WP10-linux.md`, `scenarios/linux/` and, by
  amendment with WP0, the Linux desktop lane's workflow file. It does not own the traits, the
  contracts or the neutral servers.
- Why: The owner asked on 2026-10-21 that the plan support Linux (the entry proposed below).
  BUILD.md section 3.4 marks the traits "Linux later" and ROADMAP.md lists Linux for v0.2, but
  nothing said how, in what order or who builds it. A package on its own machine leaves the
  Windows waves and the owner PC's build slots as they are, and its small pull requests keep the
  owner's review time the only shared cost.
- Consequences: #31 added WP10 to BUILD.md as section 6.12. Nothing in L0
  or L1 makes a Windows package wait, and whether L2 ships with v0.1 or v0.2 is the owner's call.
- Source: the owner's ask of 2026-10-21 (the entry proposed below); LINUX.md sections 1, 3, 7
  and 8; BUILD.md sections 3.4 and 6; ROADMAP.md;
  [D38](../DECISIONS.md#d38-windows-first-not-windows-only-the-python-scaffold-is-retired).

### The -linux crates mirror the -win crates and compile empty elsewhere

- Date: 2026-10-21
- Status: proposed (by the assistant, for the owner to accept, change or strike)
- Amends: D38, which says a Linux port adds `-linux` crates and names none
- Decision: Linux implements the traits of BUILD.md section 3.4 in five crates, each the
  counterpart of a Windows crate in the same process: `eileen-shell-linux` (core),
  `eileen-audio-linux` (core and speech), `eileen-desktop-linux` (desktop), `eileen-apps-linux`
  (apps) and `eileen-hud-linux` (HUD). Each is gated with `#![cfg(target_os = "linux")]` and
  declares its dependencies only under `cfg(target_os = "linux")` target tables, so on Windows it
  is an empty library with no dependencies, as the `-win` crates are empty on Linux. The traits,
  the contracts and the neutral crates stay as they are; a Linux need that a contract or trait
  cannot express gets an amendment, not a workaround. One more crate, `eileen-dbus-linux`, has
  no Windows twin: it holds the D-Bus helpers the others share and depends on no workspace crate.
- Why: A port is new platform crates, not a rework of the core (D38; PLAYBOOK.md section 2.4).
  Pairing each Linux crate with a Windows one keeps one process map for both systems, and the
  empty build keeps Linux code and its dependencies out of the Windows jobs.
- Consequences: BUILD.md section 3.1's crate table gained the `-linux` crates in #31.
  `eileen-shell-linux` and `eileen-apps-linux`, merged in #26, already follow the rule and say
  `owns = "WP10"` in their metadata, and `eileen-dbus-linux` does too. Section 3.1 lists those
  three, and #78 and #80 added the rows of `eileen-desktop-linux` and `eileen-audio-linux`, whose
  crates are on `main` since #87 and #90 and follow the rule too.
- Source: LINUX.md sections 4 and 9; BUILD.md sections 3.1 and 3.4;
  [D38](../DECISIONS.md#d38-windows-first-not-windows-only-the-python-scaffold-is-retired) and
  [D55](../DECISIONS.md#d55-the-crate-graph-and-the-lint-bans-agree-secrets-volume-and-app-hooks-are-platform-traits);
  [PLAYBOOK.md section 2.4](../PLAYBOOK.md#24-platform-crates-behind-traits-windows-first-and-linux-next).

### D-Bus through zbus on Eileen's tokio runtime

- Date: 2026-10-22
- Status: proposed (by the assistant, for the owner to accept, change or strike)
- Decision: The Linux crates reach the desktop's D-Bus services through `zbus` (MIT), 5.19.0,
  then 6.5.0 since #203, with its default features off and only `tokio` on in the workspace's
  entry, so zbus spawns its tasks on Eileen's tokio runtime; zbus 6's client and server APIs
  (`proxy`, `service`) are on in the crates that use them, and its `tracing` in
  `eileen-dbus-linux`. Every client takes its `zbus::Connection` from the caller and never connects by
  itself. Tests serve fake services on a private bus, one `dbus-daemon` per test with no service
  activation, so a fake never meets a real service and CI needs no desktop. One `DbusError`, in
  `eileen-dbus-linux`, has the variants of `eileen-platform`'s `PlatformError` and keeps D-Bus
  error names and kinds, never a service's message text, nor an error name an app chose that no
  mapping knows (`DbusError::from_app`). Every method call is bounded by its
  connection's method timeout, 5 s; only a wait that a signal answers takes its own deadline.
- Why: zbus is pure Rust under a licence `deny.toml` allows. 5.19.0 (2026-08-09) was the newest
  release outside the cooling-off window on 2026-10-21; 6.0.0 (2026-10-16) is inside it. Its
  default features, `async-io` and `blocking-api`, bring a second async runtime, which zbus drives
  from a thread of its own when no tokio runtime is current, and a blocking API that Eileen does
  not use. `mpris-server` is MPL-2.0, outside `deny.toml`'s list, and the client is small enough
  to write.
- Consequences: #27 added the root manifest's `zbus` line; `eileen-dbus-linux` (order 8 above)
  holds the private bus, `DbusError` and the other shared helpers. A crate added later that turns
  on zbus's default features turns them on for the whole build, which is why `SecretStore` waits
  (the next record). Since #62 the traits reach the clients through `eileen-dbus-linux`'s
  `Bridge`, whose `Buses` connect on a job's first use, so a client still takes its connection
  from its caller. The record "A job may bound a bus connect" below adds a third bound, and "D-Bus
  clients of Eileen's own" keeps the other D-Bus crates out.
- Source: LINUX.md sections 4 and 6; 5559c92 and 92191c8 on `Ubuntu-Compatible-L1`; zbus
  5.19.0's `Cargo.toml` (`default = ["async-io", "blocking-api"]`) and its executor source, and
  crates.io's version list, read on 2026-10-22.

### SecretStore waits, because the Secret Service keyring store turns on zbus's default features

- Date: 2026-10-22
- Status: proposed (by the assistant, for the owner to accept, change or strike)
- Decision: The first L1 pull requests leave `SecretStore` out. LINUX.md section 4's route,
  `zbus-secret-service-keyring-store` 1.0.1 behind keyring-core, asks for `zbus` 5 and
  `secret-service` 5 with their default features, and Cargo unifies features across the build,
  so adding it would turn on zbus's `async-io` and `blocking-api` for every crate (the previous
  record). The other L1 backends land first, and the Secret Service route comes back to the owner
  as its own record.
- Why: One dependency would undo the tokio-only zbus build for the whole workspace. Deferring
  costs little now: the one secret allowed today, the DeepSeek key, is used by no v0.1 route
  (BUILD.md section 2.12).
- Consequences: L1's acceptance counts `SecretStore` among the D-Bus backends, so L1 stays open
  until it lands or the owner moves it. Windows is unchanged: `eileen-shell-win` implements it on
  Windows Credential Manager through keyring-core (BUILD.md sections 2.12 and 4.1). The route
  planned for the owner is a Secret Service client of Eileen's own on `zbus` with its default
  features off, a `plain` session and no prompts: #111 (`wp10/shell-secret-service`, a draft that
  waits for the owner's answer), which would supersede this record if accepted.
- Source: the `Cargo.toml` of `zbus-secret-service-keyring-store` 1.0.1, read on 2026-10-22;
  5559c92's message; BUILD.md section 4.1's comment (#27); LINUX.md sections 4 and 7; BUILD.md section 2.12.

### Linux commit headroom follows vm.overcommit_memory, in the runtime and in the build guard

- Date: 2026-10-21
- Status: proposed (by the assistant, for the owner to accept, change or strike)
- Amends: [D54](../DECISIONS.md#d54-memory-admission-and-the-build-guard-read-available-memory-commit-headroom-and-paging)
  (commit headroom, which BUILD.md section 2.5 reads as the commit limit minus the commit charge)
- Decision: On Linux, commit headroom is `CommitLimit` minus `Committed_AS` only under strict
  overcommit (`vm.overcommit_memory` = 2), the one mode in which the kernel enforces that limit,
  as Windows enforces its commit limit. In modes 0, the default, and 1 it is `MemAvailable` plus
  `SwapFree`, the memory that can still be backed. The runtime's sampler (`LinuxSystemMemory` in
  `eileen-shell-linux`) and the build guard (`eileen-buildguard`'s memory source) use the same
  rule, because both write the machine-wide memory samples (D69, D73).
- Why: In mode 0, `Committed_AS` can pass `CommitLimit` while gigabytes are free. The headroom
  then reads 0, and slot 0's rule refuses every build. Measured on 2026-10-21 under WSL2 with
  16 GB: a 12 GB mapping that was never touched left `MemAvailable` at 13,957 MB and took
  `CommitLimit` minus `Committed_AS` from 9,691 MB to 0 (LINUX.md section 10).
- Consequences: The guard's change is the third base-crates patch above, with a unit test of
  both modes, on `main` since #73. In `eileen-shell-linux`, the tests
  `a_sample_reads_available_memory_headroom_paging_and_the_largest_other_process` and
  `strict_overcommit_makes_the_commit_limit_binding` cover the two modes in the sampler. The
  sampler and the guard both still count 4 KB per major fault, which understates paging on kernels with 16 KB or 64 KB
  pages, so a fix there changes both.
- Source: LINUX.md sections 4 and 10; BUILD.md sections 2.5 and 6.1; D54, D69 and D73.

### tokio pinned to 1.53.2, because 1.54.0 is yanked

- Date: 2026-10-21
- Status: applied in BUILD.md section 4.1 by #27 (merged 2026-10-22), and since moved to 1.53.3 by
  #59; the owner numbers the record
- Amends: BUILD.md section 4.1's pin, `tokio` 1.54.0
- Decision: The workspace pins `tokio` 1.53.2 (2026-10-03), the newest release outside the
  14-day cooling-off window, with the same feature union as before. 1.54.0 (2026-10-19) is yanked
  on crates.io, so `cargo deny --locked check` fails on any lockfile that holds it.
- Why: cargo-deny is one of the lanes every pull request must pass, and it failed this way on the
  Linux lane over `backup/wp0-base-crates` at ca336be (LINUX.md section 10). Section 4.1's
  cooling-off rule picks 1.53.2: 1.53.3 (2026-10-13) and 1.54.1 (2026-10-21) become eligible on
  2026-10-27 and 2026-11-04. The owner may prefer 1.54.1, which is newer but inside the window.
- Consequences: #27 changed BUILD.md section 4.1 and the root manifest together, with a line in
  section 8's revision log. #59 then moved the pin to 1.53.3 for RUSTSEC-2026-0386, under section
  4.1's security-patch rule. The three findings of the Linux lane are fixed on `main`: #73 merged
  WP0's base crates with the pin's tokio in their lock, so `main` locks 1.53.3 and no lock on
  `main` holds the yanked 1.54.0.
- Source: crates.io's version list for tokio, read on 2026-10-22; LINUX.md section 10; BUILD.md
  section 4.1.

### File reads that can block on another process have a deadline

- Date: 2026-10-22
- Status: proposed (by the assistant, for the owner to accept, change or strike). BUILD.md
  section 3.4 states the rule for every platform since #76, so the owner may mark this record
  superseded.
- Decision: In the `-linux` crates, reading or writing a file in the user's home or data
  folders, which a FUSE or NFS mount can serve, is bounded by the caller's deadline, as a D-Bus
  method call is bounded by its connection's method timeout. Reads of `/proc` and `/sys`, which
  the kernel answers, stay unbounded.
- Why: BUILD.md section 2.1, rule 2: every call to another process has a deadline. A FUSE or NFS
  home is another process. `Opener::open_path` already bounds its file checks, while
  `RecentlyUsed::recent` and `set_run_at_sign_in` would block a thread for as long as a hung mount
  does. `eileen-dbus-linux`'s deadline model covers method calls and signal-answered waits only,
  and says not to change without a decision record, so the file rule needs its own. Dropping
  `open_path`'s bound instead would make the three agree by making all of them unbounded.
- Consequences: #76 chose a `Deadline` parameter and a helper thread for every synchronous method
  that reads the user's files, and the owner's #77 (open) changes the signatures, with WP10's
  #116 into it for the Linux adapters. On `main` the
  reads of `LinuxApps::index` and `LinuxRecent::recent` run on a named thread within
  `DEFAULT_DEADLINE` (#66), and `set_run_at_sign_in` still writes unbounded; the list under
  Progress has the rest. The L1 critic's finding 7 is closed when the adapters take the caller's
  deadline and `set_run_at_sign_in` writes within it. `MachineProbe::facts` takes the caller's
  deadline and reads every fact on a named thread within it (#307): the data
  folder's volume is the reason, and the `/proc` and `/sys` reads come along, since some sysfs
  files ask a driver or the firmware (a battery's `status` runs ACPI methods) and a hung device
  holds them. `MachineProbe::load`, which takes no deadline, reads the same power files within
  `DEFAULT_DEADLINE`.
- Source: the L1 critic of 2026-10-22, finding 7; `within` in `crates/eileen-apps-linux/src/open.rs`
  on `wp10/open-portal`; BUILD.md section 2.1.

### D-Bus clients of Eileen's own, in place of ashpd, ksni and atspi

- Date: 2026-10-25
- Status: proposed (by the assistant, for the owner to accept, change or strike)
- Amends: LINUX.md section 4's crate column as first written, which named `ashpd` 0.13.13 for
  the portals, `ksni` 0.3.6 for the tray and `atspi` 0.30.0 for AT-SPI2
- Decision: WP10 writes these D-Bus clients itself on `zbus` 5.19.0, as it wrote the MPRIS client
  and the desktop-entry parser: the portals through `eileen-dbus-linux`'s `Request`, the tray's
  `StatusNotifierItem` and dbusmenu objects with `#[zbus::interface]`, and AT-SPI2 and
  RealtimeKit as small proxies. All are on `main`: the GlobalShortcuts client, `ShortcutsSession`
  (#93), and the holder behind `LinuxShell` that uses it (#107); the tray (#110); the AT-SPI2
  client, `Atspi` (#87); and the RealtimeKit client, `RealtimeKit` (#90).
- Why: BUILD.md section 4.1 pins none of the three, and a new external crate needs its own
  amendment. The portal client they would bring already exists: `Request`, which the OpenURI and
  Inhibit portals use, and the GlobalShortcuts protocol takes four calls and three signals. A
  client of Eileen's own keeps the deadlines, the sender checks and the error rules of the other
  clients, on the zbus build the workspace has, tokio only.
- Consequences: The clients are Eileen's to keep current with the specifications. For
  GlobalShortcuts, #199 follows a portal that restarts (the owner of
  `org.freedesktop.portal.Desktop`, whose new owner gets a new session, the app registered
  again and the set bound again) and the user's later changes (`ShortcutsChanged`, reported as
  `ShortcutsBound`).
  The client passes GNOME's signals on as they come, repeats and missing releases included, and
  its caller decides what they count as: #107's holder counts a press only when the shortcut was
  up. The holder's session lives on a connection of its own, whose registry call is its first; a
  changed set is bound again in a new session, after the old one closes; and a refused change
  binds the set the desktop had again.
- Source: #93's description; the GlobalShortcuts and host Registry documentation;
  xdg-desktop-portal's `global-shortcuts.c` and `registry.c` and its NEWS for 1.19.4 and 1.21.0,
  xdg-desktop-portal-gnome's `globalshortcuts.c`, GNOME Settings' global shortcuts provider and
  mutter's `src/core/keybindings.c`, read on 2026-10-25; GNOME Settings'
  `global-shortcuts-provider/cc-global-shortcut-dialog.c` (no dialog when every ID asked for is
  stored, and a stored trigger kept over the one offered), read on 2026-11-10; BUILD.md section
  4.1; LINUX.md section 4.

### A job may bound a bus connect

- Date: 2026-10-25
- Status: proposed (by the assistant, for the owner to accept, change or strike)
- Amends: the deadline model of `eileen-dbus-linux` (its crate doc's Invariants, and
  `src/bus.rs`), and the record "D-Bus through zbus on Eileen's tokio runtime" above, which bounds
  method calls and signal-answered waits only
- Decision: A bridge job may bound a bus connect, the SASL handshake and the `Hello` call
  included, by a budget of its own counted from the trait call's start, since zbus bounds
  neither (5.19, and 6.5 still). A connect not done by then is a bus that is there and has not answered:
  `DbusError::DeadlineExceeded` naming the bus, never `Unavailable`, which stays for a bus that is
  not there. The keep-awake holder in `eileen-shell-linux` bounds its two connects by half the
  call's deadline, and gives the portal's answers half of what is left. Method calls keep their
  connection's method timeout, and a wait that a signal answers its explicit `Duration`. Every
  connect `eileen-dbus-linux` makes is bounded by its connection's method timeout as well, with
  the same answer (`wp10/bus-connect-bound`), so a job's own budget is for a shorter bound or one
  counted from the call's start, and a connect whose own bound passes first is late there too.
- Why: BUILD.md section 2.1, rule 2: every call to another process has a deadline, and a connect
  starts the first call on a bus. The bridge's deadline bounds a job as a whole, but a job with a
  holder on each of two buses needs a hung bus to cost it part of the deadline only, so that the
  other holder still answers in time. A connect made once its call has answered, by a holder
  task or a revert, has no deadline above it at all: only a bound of the connect's own ends it.
- Consequences: `eileen-dbus-linux`'s crate doc and `src/bus.rs` name the connect bound beside
  the other two (`wp10/bus-connect-bound`). Other jobs connect without a bound of their own: a
  connect that hangs ends at the method timeout, half a second before `DEFAULT_DEADLINE`, as its
  doc says, and one outside any call, a holder's or a revert's, ends there too.
  `wp10/bus-connect-bound` makes this change ahead of the record's acceptance; striking the
  record reverts `connect_within`'s bound in `eileen-dbus-linux`'s `src/bus.rs`, the crate docs
  that name it, and the `DeadlineExceeded` arm of `within` in `eileen-shell-linux`'s `host.rs`.
- Source: #85, on `main` as 2d5acb8; `DEFAULT_DEADLINE`'s doc in
  `crates/eileen-dbus-linux/src/bridge.rs`; BUILD.md section 2.1; #64's "Left for later";
  `wp10/bus-connect-bound`'s tests in `crates/eileen-dbus-linux/tests/it/bus.rs`, and zbus
  6.5.0's `connection/handshake/client.rs` and `runtime/tokio_rt.rs`, read on 2026-12-17.

### The desktop lane is a logind session on the hosted runner

- Date: 2026-10-25
- Status: proposed (by the assistant, for the owner to accept, change or strike)
- Decision: The nightly Linux desktop lane makes a real logind session of the runner's user:
  `.github/linux-desktop/session.sh` enters it through `systemd-run` with PAM's `login` stack and
  makes it the active session on seat0, so polkit's defaults apply as on a desktop. Considered
  and not taken: a seatless session with a polkit rule for the runner's user (a JavaScript rule,
  an owner decision, kept as the fallback should seat0 refuse the session), and a nested VM.
- Why: logind and polkit treat a process by its session, and the lock, the inhibitors and the
  power profile need an active local one, which a plain `dbus-run-session` on the runner is not.
- Consequences: Tests that need such a session live in `linux_session` modules in a crate's
  `tests/session/` binary, which the lane's `linux-session` profile runs, and the owner
  profile's `all()` filter takes too (Still open); the `ci` and default profiles leave them out.
  systemd 259's logind defaults to `RemoveIPC=yes`, so the runner user's SysV IPC and POSIX
  shared memory go when a session step's session is the user's last; no step of the lane keeps
  any between steps. PAM's `login` stack on seat0 gives the session's programs `CAP_WAKE_ALARM`,
  which stops bwrap, so the session's unit leaves it out of its bounding set (#91, Surprises).
- Source: #83, on `main` as d446972; #91, on `main` as b13e05c; `.config/nextest.toml`; BUILD.md
  section 4.6; LINUX.md section 6.

### What outlives a supervised child in a crash is the cgroup scope's

- Date: 2026-10-26
- Status: proposed (by the assistant, for the owner to accept, change or strike)
- Decision: On Linux `eileen-supervisor` kills a child's whole process group on drop, on
  `start_kill` and when the leader exits, and the parent-death signal kills each child when the
  core dies. What kills a group's members that outlive their leader when the core dies without
  unwinding, or that leave the group, is the cgroup scope of LINUX.md section 5 (`cgroup.kill`),
  which a containment pull request of its own brings. Until then they run on.
- Why: The kernel clears the parent-death signal on fork, so it never reaches grandchildren, and
  a process that calls `setsid` or `setpgid` leaves the group a kill reaches. A cgroup holds
  every descendant that does not move itself out, but a same-user process can, with one write
  to a `cgroup.procs` under `user@<uid>.service`, which belongs to the user (measured on Ubuntu
  24.04, 2026-11-10), so the scope catches daemons and processes that leave by accident, not
  one that leaves on purpose.
- Consequences: `child.rs`'s module doc names the gap. BUILD.md section 4.7's invariant 8 holds on
  Linux for descendants that stay in the group, and since `wp10/supervisor-tree-kill` for what
  is below a child when it is killed, up to the 256 processes, the child among them, that the walk
  takes, until the scope lands. The same scope sets a Claude session's CPU weight, which a nice
  value cannot under autogroup (LINUX.md section 5).
- Source: #106, on `main` as 7bded52; #115; `crates/eileen-supervisor/src/child.rs`; LINUX.md
  section 5.

### AT-SPI2 through Eileen's own client on zbus, each call bounded at 800 ms

- Date: 2026-10-25
- Status: proposed (by the assistant, for the owner to accept, change or strike)
- Decision: `eileen-desktop-linux` reads the accessibility bus through `Atspi`, a client of
  Eileen's own on `zbus`, not the `atspi` crate. Each call waits at most `CALL_TIMEOUT`, 800 ms,
  from the first call to an app on.
- Why: BUILD.md section 4.1 pins no `atspi`; the four pull requests of the desktop lane need some
  fifteen calls; and the timeout, the walk's bounds, the password rule and the error rules stay in
  one place.
- Consequences: libatspi bounds a call to an app it first saw less than 15 s ago by what is left
  of those 15 s, and by 800 ms only after; this client keeps 800 ms from the start, so a read
  right after an app starts can time out where a screen reader waits. Whether the trait adapters
  give the first reads of a just-launched app a longer bound, within `eileen-dbus-linux`'s
  deadline model, is still open: `Grounding` (#94) keeps `CALL_TIMEOUT`.
- Source: #87, on `main` as 4729302; libatspi 2.52's data, its `set_timeout` and its enum
  tables, and at-spi2-core 2.52's introspection.

### Real-time audio threads through RealtimeKit, with RLIMIT_RTTIME bounded to its maximum

- Date: 2026-10-25
- Status: proposed (by the assistant, for the owner to accept, change or strike)
- Decision: On Linux, `AudioEndpoints::register_audio_thread` makes the calling thread real-time
  (`SCHED_RR`, or `SCHED_FIFO` where rtkit-daemon runs with `--scheduling-policy=FIFO`) only
  through RealtimeKit (rtkit) on the system bus, never through `RLIMIT_RTPRIO`
  or `CAP_SYS_NICE`. Before its first request the process lowers its hard `RLIMIT_RTTIME` to
  rtkit's `RTTimeUSecMax` (200 ms by default) and keeps its soft limit within it, never raising
  either. It asks for priority 10, capped at rtkit's maximum, and falls back to nice -11, floored
  at rtkit's minimum, when rtkit refuses, unless the thread's nice level is already that level or
  lower, which it then leaves alone with nothing to revert. The ticket reverts the thread to the
  nice level it had, floored at rtkit's minimum, and then makes one more call, so that rtkit 0.14
  forgets the thread's priority. A request whose answer never came, which rtkit may still grant, is
  reverted the same way at once: over the same connection after a method timeout, and over a new
  connection to the system bus after a failed one. A thread already under a real-time policy
  (`SCHED_FIFO`, `SCHED_RR` or `SCHED_DEADLINE`, read from procfs) is left as it is, whatever its
  priority, since rtkit has no call that puts a real-time policy back; one whose policy cannot be
  read is asked for as before. The ticket's revert reads the thread again, and leaves one that
  something else changed after its promotion, with a log line saying why.
- Why: rtkit grants real-time only to a process whose hard `RLIMIT_RTTIME` is at most its maximum,
  and Linux's default is unlimited; it needs no privilege and no group, and polkit lets the active
  local session use it. Priority 10 leaves PipeWire's threads, which get rtkit's maximum, 20,
  above Eileen's [inferred: PipeWire 1.0.5 asks for 88, which rtkit refuses past its maximum].
  rtkit waits for polkit inside a call and acts after a caller has given up, and serves its calls
  in order, so a revert sent then lands after the grant.
- Consequences: The bound is process-wide and permanent, and every process the core starts after
  it inherits it; a real-time thread that runs past it without a blocking call ends the process
  with `SIGKILL`. A run's audio threads are registered once each, by their ids
  (`LinuxAudioEndpoints::register_thread`), on threads that do only that while the streams play
  (`wp10/audio-priority-linux`), and end just after their tickets are let go of.
  `eileen-audio-linux`'s crate doc lists the bound, and that
  real-time comes only through RealtimeKit, under "Do not change without a decision record".
- Source: LINUX.md sections 4 and 5; rtkit 0.13's and 0.14's `rtkit-daemon.c`; PipeWire 1.0.5's
  `pipewire.conf`; #80, on `main` as d4945f2; #90, on `main` as aac5055; #123, on `main` as
  2fda2e9.

### On Linux, the ipc sockets and token files live under XDG_RUNTIME_DIR, and a job is a session until the cgroup scope

- Date: 2026-11-10; narrowed on 2026-12-18 from all of `run/` to its token files; the
  fallback to `/run/user/<euid>` added on 2026-12-20
- Status: proposed (by the assistant, for the owner to accept, change or strike). Its job half no
  longer holds: since #801 a caller's job is the one its proven parents reach, and no caller check
  is to read the cgroup scope (the record "On Linux, a caller's job is the one its proven parents
  reach", below)
- Decision: On Linux the `ipc` module's sockets and the guard's socket (section 2.15's `run\`
  lists it) live in `$XDG_RUNTIME_DIR/eileen/` and BUILD.md section 2.15's token files, `run/bus.json` and `run/session.json`, in
  `$XDG_RUNTIME_DIR/eileen/run/`, each folder the user's own with mode 0700, checked for owner
  and mode before a socket is bound or a token written. The rest of `run/`, the sessions'
  folders and `models.json`, stays at `<data_dir>/run/`, where `eileen-harness` writes it
  (Findings for other packages, point 29). With
  `EILEEN_DATA_DIR` or `eileen run --data-dir` set both follow it, so the module takes its folder
  from the runtime and never reads the environment for it (Findings for other packages, point
  3); with no `XDG_RUNTIME_DIR`, or a relative one, the `ipc` calls take `/run/user/<euid>`,
  the folder logind makes for the user in a `/run/user` only root can write, and never a shared
  folder; that finds the core only where its own folder is that one, so where it is not (WSLg's
  `/mnt/wslg/runtime-dir`) whoever starts a client hands it the variable. Until the cgroup scope
  of LINUX.md section 5 exists, a caller's job on Linux is the
  session each child's `setsid` gives it: `PeerFacts.jobs` names the keys whose session the peer
  is in. Once the scope exists, `in_any_job` also counts a process under any entry's scope, and
  `jobs` stays by session. Neither closes the "outside every Eileen job" gap: a process can
  leave its session, and a same-user process can leave a user scope too. A peer counts as in an
  entry's session only while the entry's pidfd shows its leader running or a zombie
  (`pidfd_send_signal(pidfd, 0)`), so a session number reused after the leader is reaped matches
  no entry.
- Why: The XDG runtime folder is the user's, per machine, local, mode 0700, and gone at the last
  logout and at reboot, so a per-boot token never reaches a disk, a backup or a second machine
  that shares an NFS home, as `~/.local/state/eileen/run/` would let it. A session can be left
  but not joined (`setsid(2)`, `setpgid(2)`), and the leader's pidfd shows the session's number
  still held, so membership by session cannot be forged, where a process of the user can write
  itself into, or out of, a scope that the user's service manager made: moving a process needs
  write access to the `cgroup.procs` of the common ancestor (the cgroup v2 documentation), and
  `user@<uid>.service/cgroup.procs` and `app.slice/cgroup.procs` belong to the user (measured on
  Ubuntu 24.04, 2026-11-10; L1 checks 26.04). Without the pidfd check, a same-user process could
  wait for an emptied session's number and take it with `setsid`.
- Consequences: LINUX.md section 5's data folder table gains the row and its path classes the
  folder, as `EileenData`. The runtime folder sits in memory under logind's size limit, so only
  the sockets and the token files go there: a session's scratch `cwd` and skill snapshot grow
  with its job and hold no secret. A process that leaves its session loses every role
  and passes the "outside every Eileen job" checks, and so does a member that outlives its
  leader in another process group once the leader is reaped, and, with the scope, a process that
  moves itself out of it: BUILD.md section 7's open risk, cheaper on Linux, until v0.2's
  sandbox, with or without the scope. Under WSLg the parent folder is 0777 (Surprises): the
  folder's own check keeps tokens from other users, though another local user can still take or
  move the folder and deny the service. The `ipc` pull requests under Planned build it. The
  first, `wp10/ipc-linux-pipes`, reads `XDG_RUNTIME_DIR` in the module, since `bind` and
  `connect` take a name only, so until WP2's interface takes the folder (Findings for other
  packages, point 3) the sockets do not follow `EILEEN_DATA_DIR`.
- Source: LINUX.md section 5; the XDG Base Directory specification; unix(7), setsid(2),
  setpgid(2), proc_pid_stat(5) and the cgroup v2 documentation, read on 2026-11-10; BUILD.md
  sections 2.5, 2.10, 2.12, 2.15 and 3.1; `eileen-harness`'s `session.rs`, `models.rs` and
  `git.rs`, read on 2026-12-18; D86.

### Conformance suites in eileen-platform, and in the backends' tests until then

- Date: 2026-12-13
- Status: proposed (by the assistant, for the owner to accept, change or strike)
- Amends: LINUX.md section 6's "one conformance suite per trait", marked proposed, which said
  neither where a suite lives nor how a backend runs it
- Decision: A trait's conformance suite is one module, generic over the trait, naming no type of
  any OS, with plain data in and out and one function per documented rule (the trait's docs,
  `PlatformError`'s, BUILD.md), named after the rule and citing its source. A backend runs it by
  implementing the suite's stage, which hands over the implementation, drives the world around it
  and reports what the services saw; each case answers kept, unchecked from a step the stage lacks
  (naming it), or broken. A method the implementation does not serve yet leaves a case unchecked
  at its call when it answers `Unavailable` and the stage names why, so the case checks the
  method once it is served. Each suite runs on the trait's fake, on the Linux backend over fake
  services on the private bus, or over the crate's fixture machines, in CI, and against the real
  services and machine in the desktop lane. Its home
  is `eileen-platform` (CS4 above); until that amendment merges, it is a file under the `-linux`
  crate's `tests/conformance/`, included by each test binary with `#[path]`.
- Why: BUILD.md section 6.12's acceptance 2 and section 6.14's acceptance 2 ask the same suites
  of Linux and macOS, and the Windows implementations must keep to them too, so a suite belongs
  where all of them, and the fakes, already depend. A crate of its own, or a home in
  `eileen-dbus-linux`, adds a crate or a dependency and is Linux only; each backend's own tests
  would be copied per OS and drift. Each case cites the doc its rule comes from, and the fake's
  run checks the suite against WP0's reference, so a case the fake breaks is a finding against the
  fake or the trait's doc, not a case to bend.
- Consequences: Until the move, the Windows and macOS implementations cannot run the suites, and
  the three `verdict.rs` copies stay equal by tests. A trait rule the docs leave open (CS3) has no
  case until WP0 writes it down, but where the docs allow more than one answer, its case takes each
  (CS14: the thumbnail of an item that names no file, the path no file ever was included, is none
  or `NotFound`); a rule another doc of `eileen-platform` sets and the trait's doc does not
  repeat (`PlatformError::NotFound`, CS1) has its case, which cites that doc.
- Source: #299 (`wp10/conformance-suites`), `wp10/conformance-machine`, #452
  (`wp10/conformance-apps-recent`), `wp10/conformance-path-probe`,
  `wp10/conformance-recent-thumbnail` and `wp10/audio-endpoints-suite`; BUILD.md sections 3.4,
  6.12 and 6.14; LINUX.md section 6.

### Display changes from the kernel's DRM uevents, and the monitor count as connected connectors

- Date: 2026-12-17
- Status: proposed (by the assistant, for the owner to accept, change or strike)
- Amends: LINUX.md section 4's monitor count, which counted a DRM connector only when it was
  `connected` and not `disabled`, and its "Changes" line, which left `Displays` waiting for a
  source: the DRM connectors' uevents or GNOME's `MonitorsChanged`
- Decision: `MachineProbe::watch` reports `Displays` from the kernel's uevents: each watch opens a
  `NETLINK_KOBJECT_UEVENT` socket bound to the kernel's multicast group 1, takes a message only
  from port id 0 whose `SUBSYSTEM` is `drm`, and once a burst of them is quiet for 250 ms (at
  most 2 s after its first) counts the connectors whose `status` reads `connected`, reporting
  the change when the count differs. The facts' `monitors` is the same count, so a monitor the
  user turned off in the display settings counts. Where the socket does not open, the watch has
  no display half and logs why once; it is no error.
- Why: The kernel sets a connector's `status` before it sends the uevent, while `enabled` follows
  the compositor's mode set, which comes after the uevent and sends none: a count that waited for
  `enabled` would miss each monitor plugged in, and facts that kept it could change with no
  report. The uevent works on every desktop (GNOME, KDE, a wlroots compositor, a login with none),
  needs no D-Bus service, and is what udev itself reads. `MonitorsChanged` on
  `org.gnome.Mutter.DisplayConfig` is GNOME's alone, carries no count (the caller reads
  `GetCurrentState` again, a call of its own), and is Mutter's view: it does see a monitor turned
  off in the settings, which the kernel never announces, and it sees nothing outside a GNOME
  session: Kubuntu's KDE, a wlroots desktop, a session with no compositor.
- Consequences: The count differs from Windows' monitor count for a monitor turned off in the
  settings, which Windows leaves out; a compositor's own outputs, their positions and the
  monitors it drives are the desktop process's (L2), where `MonitorsChanged` or `wl_output`
  belong. In a network namespace of its own (most containers, a Flatpak without network access)
  the socket opens and hears nothing, since the kernel sends these uevents to the host's; under
  a confinement that refuses netlink (a strict snap) it does not open. Each watch keeps a reader
  thread, because tokio 1.53.3 puts a raw socket on its reactor only through the `unsafe`
  `AsyncFd::register` and the crate forbids `unsafe` (Surprises). The message parser is the
  `linux_uevent` fuzz target, whose row in BUILD.md section 4.7's table came with #205.
- Source: `wp10/machine-displays`; BUILD.md section 2.16; LINUX.md section 4;
  `lib/kobject_uevent.c` and `drivers/gpu/drm/drm_sysfs.c` in Linux 6.8.

### A portal request's deadline bounds the calls that make it

- Date: 2026-12-17
- Status: proposed (by the assistant, for the owner to accept, change or strike)
- Amends: the deadline model of `eileen-dbus-linux` (its crate doc's Invariants), and the record
  "D-Bus through zbus on Eileen's tokio runtime" above, in which only a wait that a signal
  answers takes its own deadline
- Decision: A portal request is one wait that a signal answers, and the caller's deadline bounds
  the calls that make it as well as its `Response`: `Request::call` subscribes, sends the portal
  call and reads its reply within what is left of it, the call keeping its method timeout too. A
  request the deadline ends is closed: at once when its handle is known, else by a local task
  beside the bridge's job, which waits the connection's method timeout more for the reply and
  closes the handle the reply names. The call goes out with `Connection::send`, its reply read
  from streams of the connection's replies, since zbus's `call_method` drops a reply that comes
  after its method timeout.
- Why: BUILD.md section 2.1, rule 2. With a whole method timeout for each call, a slow one ran
  past the caller's deadline, and a request the bridge's deadline cut off stayed open, so the
  portal could show a chooser or open a target after Eileen gave up (#66's point, Still open).
  xdg-desktop-portal makes a request before it replies (Surprises), so the reply is the first
  moment a `Close` can reach it.
- Consequences: The opener uses it; `eileen-shell-linux`'s portal clients keep a method timeout
  for each call until they move to it. The late close starts a local task only within a bridge
  job, which the bridge marks; elsewhere it closes the predicted handle at once. It lives at most
  a method timeout past the caller's answer, and the bridge's end drops it. A bridge job dropped
  once the call is sent, or in `Request::answer`'s wait, starts the same close as it drops.
- Source: `wp10/open-portal-close`; `crates/eileen-dbus-linux/src/portal.rs`; xdg-desktop-portal
  1.21.1 and 1.18.4 (Surprises).

### Physical activity from GNOME's idle monitor, at most once per pause

- Date: 2026-12-18
- Status: proposed (by the assistant, for the owner to accept, change or strike)
- Amends: LINUX.md section 4's `ShellHost` rows, in which `watch_input` sent no
  `PhysicalActivity`, since no source of it was chosen
- Decision: `LinuxShell::watch_input` takes `PhysicalActivity` from GNOME's idle monitor, the
  core monitor of `org.gnome.Mutter.IdleMonitor` on the session bus. Each watch keeps one
  user-active watch there, on a session connection of its own, sends one `PhysicalActivity` for
  each firing of it, and adds the next 500 ms later (`ACTIVITY_PAUSE`). It follows the name's
  owner, adding a watch with each new one, and removes its watch when its subscription drops.
  Where nothing owns the name the watch reports the dictation key alone and logs why once; it is
  no error. An owner that refuses a watch or does not answer is asked again after the pause, the
  wait doubling up to 4 s, and each loss of the watch is logged once.
- Why: The trait's sink keeps "a timestamp of the last physical input", which the core's idle
  times read (BUILD.md section 2.6: 5 s before a lease is taken without asking, 2 s before a
  window comes forward), so activity has to keep coming while the user works, not only at a
  return from idleness. Mutter fires a user-active watch at the next input event (Surprises), so
  a watch added at once would cost a call and a signal for nearly every event; the pause holds
  that to two a second while the user keeps going, and the first input after a longer stillness
  still comes at once. The monitor is on every GNOME session's bus and counts every device with
  no permission asked; reading the devices themselves (evdev) needs the `input` group, which
  Eileen never asks for (LINUX.md section 3).
- Consequences: The last activity can come up to a pause before the user's last input, so an
  idle time read from it can run up to 500 ms long. KDE Plasma, wlroots compositors and weston
  serve no idle monitor, and Ubuntu 24.04's GNOME 46 serves it but not `GlobalShortcuts`,
  without which `watch_input` is `Unavailable`: neither gets activity. Mutter counts virtual
  devices' input too, so the activity may not be physical (Findings for other packages, 20).
  Each watch costs one session connection.
- Source: `wp10/shell-physical-activity`; BUILD.md sections 2.6 and 3.4; LINUX.md section 4;
  mutter 46's `src/backends/meta-idle-manager.c`, `src/backends/meta-idle-monitor.c` and
  `src/core/events.c`.

### Apps that are not D-Bus activatable start as transient units of the user's service manager

- Date: 2026-12-18
- Status: proposed (by the assistant, for the owner to accept, change or strike)
- Amends: LINUX.md section 4's `Apps` row, which had such an app start with `gio launch` through
  `eileen_supervisor::user_launch`; and BUILD.md section 2.1 rule 1, which has
  `desktop_launch_app`, `apps_open_url`, `apps_open_uri` and `apps_open_path` start every app
  through `user_launch`, naming no system: accepting this needs an amendment there that names the
  Linux route
- Decision: `LinuxApps::launch` starts an app whose desktop entry is not `DBusActivatable=true`,
  or whose file's name is no well-known bus name (GLib starts it from `Exec` too), as a transient
  service of the user's systemd manager (`StartTransientUnit` on
  `org.freedesktop.systemd1`, on the session bus), named `app-<desktop file ID>@<random>.service`
  as systemd's desktop convention names an app's service, in `app.slice`, with `Type=exec`,
  `ExitType=cgroup`, `AddRef`, `CollectMode=inactive-or-failed` and no `Environment`. Its
  `ExecStart` is the entry's `Exec` line, the field codes expanded for no files and the program
  found in the session's `PATH`. The start job's `JobRemoved` says whether it started, and the
  unit's `ExecMainPID` is the answer. An app that runs in a terminal stays `Unavailable`.
- Why: The launch waited for WP0's `user_launch`, which BUILD.md section 2.1 describes in Windows
  terms alone and section 6.2's phase B builds in that form alone (AUMID activation,
  `ShellExecute`, breakaway), and section 3.1's table
  gives `eileen-apps-linux` no `eileen-supervisor` edge, so the wait would not end. ab65bc-2 asks
  that an app Eileen launches run outside every Eileen job with the user's normal environment: a
  unit of the user's manager does both, and Eileen starts no process, as KDE's KIO does with its
  `SystemdProcessRunner`. Firefox, Chrome, VS Code and LibreOffice, none D-Bus activatable, are
  apps users name to example E2's "Open any app" (`desktop_launch_app`, W3), which needs
  `Apps::launch` on Ubuntu.
- Consequences: A session without a systemd user manager answers `Unavailable`. `ExitType` needs
  systemd 250 or later; Ubuntu 24.04 has 255. The app gets no activation token, so Mutter may
  leave its window unfocused, and a Snap's `snap run` moves the app into a scope of its own: both
  are to be measured (Still open). Opening a file with such an app, or with a packaged one, takes
  the same route, the file in the `Exec` line (`wp10/open-with-systemd`). Should the owner keep
  `user_launch` for Linux, the route moves into it as it is.
- Source: `wp10/apps-launch-systemd`; `crates/eileen-apps-linux/src/launch.rs`; systemd's
  [Desktop Environment Integration](https://systemd.io/DESKTOP_ENVIRONMENTS/); KIO's
  `src/gui/systemd/systemdprocessrunner.cpp`.

### The audio-server client on Linux, and the crate that holds it

- Date: 2026-12-18
- Status: proposed (by the assistant, for the owner to accept, change or strike). It ends in one
  recommendation, which the owner can answer yes or no. BUILD.md (sections 3.1, 4.7 and 6.12) has
  that recommendation, option 1 in home 1, since `wp10/audioserver-crate-row` (#627), as WP10's
  choice, merged under the owner's word of 2026-12-20 that an amendment may merge once its checks
  pass; not an owner decision, and open to the owner's word. The desktop lane runs `pipewire-pulse`,
  the option's last amendment, since `wp10/lane-pulse-server` (#689), as WP10's choice too. The
  owner numbers the record.
- Amends: `eileen-audio-linux`'s endpoints doc (`src/endpoints.rs`) and LINUX.md section 4's
  `AudioEndpoints`, `SystemVolume` row, which leave the client to the owner's choice of crate
- Needs: one client of the audio server, for six things in three processes. In the core and the
  speech process, which both take `eileen-audio-linux` (section 3.1): `default_capture`, the
  server's default source; `default_render_loopback` and `AudioFacts::loopback`, the default
  sink's monitor, the far-end reference of section 2.2's echo cancellation; `endpoints`, each
  sink and source with its mix rate and channels and an `EndpointForm` and `EndpointBus` mapped
  from the device's form factor and bus (`device.form_factor` and `device.bus` in the PulseAudio
  protocol); and `watch_endpoints`, from the server's events for sinks, sources and its
  defaults. In the desktop process (`eileen-desktop-linux`): `SystemVolume`, the default sink's
  volume and mute; and `Grounding::mic_in_use_elsewhere`, another client's capture from a source
  that is not a monitor, which #94 answers `Unavailable` with a doc that names
  this record. Beside them, `eileen-audio`'s `AudioSource` and `AudioSink`
  need capture, playback and monitor streams on Linux (`crates/eileen-audio/src/stream.rs`),
  whose production streams were to be cpal's then, under its Windows target table alone.
- Options, each held to section 2.1's rule 2 (every call to another process has a deadline) and
  to the bridge's rules (zbus keeps the runtime's two blocking threads, and what is not D-Bus
  stays off the bridge's thread, section 3.1's note on the `-linux` crates):
  1. Eileen's own client of the PulseAudio native protocol, on tokio's `UnixStream`, at
     `$PULSE_SERVER` when it names a `unix:` path, else `$XDG_RUNTIME_DIR/pulse/native`, which
     `pipewire-pulse` serves on Ubuntu (LINUX.md section 3, inferred there). No new external crate:
     tokio's `net` feature is in the workspace's set, and the D-Bus clients that replaced
     `ashpd` and `atspi` added none either (the record above). It serves all six:
     `GET_SERVER_INFO` for the defaults; the sink and source lists, with each device's
     properties and each sink's monitor source; `SUBSCRIBE` and its events; the sink's volume
     and mute (`SET_SINK_VOLUME`, `SET_SINK_MUTE`); and the list of source outputs for other
     clients' capture, Eileen's own left out by process. It can carry PCM too: record streams on
     the default source and on the monitor, and a playback stream on the default sink, whose
     audio comes on the socket when the client offers no shared memory in its `AUTH`, so nothing
     is mapped and the crate keeps no `unsafe` code; each stream takes a connection of its own,
     read and written on its audio thread. Deadlines: each request carries a tag and waits for
     its reply within the caller's deadline, the connect, `AUTH` and `SET_CLIENT_NAME` included,
     since a Unix socket's connect can wait on a full backlog with no end, as zbus's does
     (Surprises); a reply that comes late is dropped by its tag. Threads: a named thread of its
     own with a current-thread runtime, one per process, as the bridge is, and each stream's
     audio thread. Ducking: the client writes every property of Eileen's streams, so none
     declares a `media.role` (`set_communications_ducking` in `endpoints.rs`). Its packet and
     tagstruct parser reads other apps' text (client names, stream properties), so it is a fuzz
     target, with a row in section 4.7's table.
  2. The `pipewire` binding, 0.10.1 (MIT, released 2026-08-19), over libpipewire: the defaults
     from the `default` metadata, sinks, sources and their devices' properties from the
     registry, a capture stream on the default sink for the monitor, volume and mute from the
     sink's properties, and other clients' capture streams as nodes [inferred, none of it
     measured]. Its streams carry PCM, and the ScreenCast portal's video for `Capture` too,
     which neither other option can. It builds against libpipewire's headers with `pkg-config`
     and `clang` (`libpipewire-0.3-dev`, LINUX.md section 9) in every Linux CI job and on every
     developer machine, so section 11's setup without `sudo` no longer builds it. Deadlines: a
     caller waits on a channel from its loop within the deadline, and a daemon that hangs holds
     the loop's thread, which is then abandoned as a hung file read's thread is. Threads: its
     loop and its objects stay on a named thread of their own, and libpipewire starts its data
     threads itself [inferred], outside `spawn_named` and the `RealtimeKit` tickets of
     `register_audio_thread`. Ducking: Eileen sets its streams' properties. It is a native
     library in the core and speech processes, which loads PipeWire's plug-ins there, and
     section 4.1 neither pins it nor lists it in the native table.
  3. The `pulseaudio` crate, 0.3.2 (MIT, released 2026-10-16; seven releases since 2023-12-29,
     all by one publisher; "A native rust implementation of the PulseAudio protocol"), pure
     Rust: option 1's client, written by someone else. It depends on `bitflags` 2, `byteorder` 1,
     `enum-primitive-derive` 0.3, `futures` 0.3, `log` 0.4, `mio` 1 (with `os-ext`,
     `os-poll` and `net`), `num-traits` 0.2 and `thiserror` 1, and on tokio only for its
     tests; all but `enum-primitive-derive` are in the lock already (`thiserror` 1.0.69
     beside the workspace's 2.0.21). It serves what option 1 serves, PCM included [inferred
     from its description; its API was not read], and cpal 0.18.2 takes it, beside `pipewire`
     0.10, as an optional dependency under its Linux target. Deadlines and threads: it runs on
     `mio`, not tokio, so its calls run on a thread of their own, waited for within the
     caller's deadline and abandoned past it; whether a call takes a timeout of its own was not
     read. It logs through `log`, not `tracing`. Ducking: as option 1, if it leaves a stream's
     properties to its caller [inferred]. Section 4.1 does not pin it.

  With any of them, cpal through ALSA, which PipeWire serves (`pipewire-alsa`), stayed WP4's
  option for capture and playback, which `wp10/audio-linux-host` does not take: cpal 0.18.2 takes
  `alsa` 0.11 on Linux whatever its features (LINUX.md section 11), and section 4.1 allows cpal
  under Windows target tables only. The monitor is the audio server's to give, not ALSA's
  [inferred], so echo cancellation's reference comes through the chosen client either way. Read in
  cpal 0.18.2's source on 2026-12-22 for `wp10/audio-linux-host`: its ALSA host opens the device
  `default`, has no loopback and reports no new default; its `pulseaudio` host opens the default
  device by its index and has nothing that says the server moved a stream, its `play` waits with no
  deadline, and its audio callback takes a mutex; its `pipewire` host records a sink's monitor and
  reports a new default for each stream, the loopback's too, but over libpipewire, and with ALSA
  linked all the same.
- Where it lives: section 3.1 gives `eileen-audio-linux` and `eileen-desktop-linux` the same
  dependencies, `platform, contracts, stdx, trace, dbus-linux`, so neither may take the other,
  and `eileen-dbus-linux` holds the D-Bus helpers (its row, and the note after the table). Three
  homes:
  1. a new crate, `eileen-audioserver-linux` (lib, Linux, the core, speech and desktop
     processes, unsafe forbidden, WP10, on `platform`, `contracts`, `stdx` and `trace`), which
     `eileen-audio-linux` and `eileen-desktop-linux` take: a row in section 3.1,
     `audioserver-linux` in those two rows, and a sentence in the note; like
     `eileen-dbus-linux`, it has no Windows twin;
  2. `eileen-dbus-linux`, by widening its note: no row changes, but the crate stops being the
     D-Bus helpers, every `-linux` crate builds the client, and its crate doc is at check 1's
     80 lines;
  3. an edge from `eileen-desktop-linux` to `eileen-audio-linux`: one row changes, and
     `eileen-audio-linux`'s processes gain the desktop, but the desktop process then links the
     `RealtimeKit` client it never calls, where `eileen-desktop-win` takes no audio crate.
- Amendments each option needs, beside its home's row or note in section 3.1. Option 1: no pin
  (tokio is pinned with `net`), a row in section 4.7 for its parser's fuzz target, and
  `pipewire-pulse` in the desktop lane, in `APT_PACKAGES` (`.github/workflows/linux-desktop.yml`)
  and started after WirePlumber in `.github/linux-desktop/session.sh`, an amendment by #83's
  route. Option 2: a pin in section 4.1 and a Linux row in its native table, with check 15;
  `libpipewire-0.3-dev`, `pkg-config` and `clang` in `ci.yml`'s `logic-linux` (WP0's) and in
  the desktop lane; no row in section 4.7, since libpipewire does the parsing. Option 3: a pin in
  section 4.1 (0.3.2 is past the 14-day rule), `pipewire-pulse` in the desktop lane as for
  option 1, and no row in section 4.7 for a parser that is not Eileen's.
- Decision (recommended, for the owner's yes or no): option 1, Eileen's own client of the
  PulseAudio protocol on tokio, in a new crate, `eileen-audioserver-linux`, which
  `eileen-audio-linux` and `eileen-desktop-linux` take; through amendments that add its row to
  section 3.1, `audioserver-linux` to those two rows and a sentence to the note, a row to section
  4.7 for its parser's fuzz target, no pin to section 4.1, and `pipewire-pulse` to the desktop
  lane's `APT_PACKAGES` and `session.sh`.
- Why: It needs no native library in the core and speech processes and no new external crate, and it
  keeps the deadlines, threads and error rules of WP10's other clients, as the record "D-Bus clients
  of Eileen's own" did for the portals, the tray and AT-SPI2. The part of the protocol the six needs
  use is small and stable: one handshake, the server's information, three lists, one subscription
  and two setters, at protocol version 35; WSLg's PulseAudio 17.0 answered all but the setters on
  this machine to a scratch client of about 80 lines (Measured). PulseAudio and `pipewire-pulse`
  serve the same protocol, so one client covers Ubuntu and a desktop still on PulseAudio. It can
  carry PCM without shared memory, so WP4 has a stream path on Linux with no native library, beside
  cpal. Option 3 saves writing the codec but brings an unpinned crate with a reactor of its own,
  deadlines of its own and logs outside `tracing`; it is the fallback, in the same home, if the
  owner would rather not keep a codec. Option 2 is PipeWire's own graph, and `Capture` needs
  PipeWire in the desktop process for the ScreenCast stream whatever is chosen here (LINUX.md
  section 4), but in the always-on core it brings a C library that loads plug-ins and starts threads
  of its own, and build packages that need `sudo` on every Linux job and machine. The new crate is
  the home because three processes' crates share the client and it is not D-Bus.
- Consequences: The default endpoints answer from the crate since `wp10/audio-endpoints-defaults`;
  until it serves the rest, the endpoint list and its watch answer `Unavailable`, `SystemVolume` is
  not built, and #94 answers `Unavailable` for the microphone. The amendments come first; then
  the crate, with the codec, its fuzz target and a fake server on a Unix socket for the tests, as
  the private bus is for D-Bus; then `LinuxAudioEndpoints`' defaults
  (`wp10/audio-endpoints-defaults`), list and watch; then
  `SystemVolume` and the microphone check in `eileen-desktop-linux`. `eileen-audio`'s
  streams are the client's and not cpal's since `wp10/audio-linux-host` (#802), as WP10's choice,
  merged under the owner's word of 2026-12-20 that an amendment may merge once its checks pass; not
  an owner decision, and open to the owner's word. The client records since
  `wp10/audioserver-record`: each stream on a connection and a thread of its own, created
  corked and started apart, its frames handed to a callback, and deleted on its drop, which waits at
  most 50 ms for the server's answer (`RecordStream`), and plays the same way since
  `wp10/audioserver-playback`, each request filled from a callback in whole sample frames
  (`PlaybackStream`). Since `wp10/audioserver-subscribe` a watch on the default devices
  (`DefaultsWatch`) has a connection and a thread of its own too: a server keeps one subscription
  for each connection, and closing the connection ends it. The codec is Eileen's to keep current
  with the protocol, as the D-Bus clients are with their specifications. The volume reads as a
  percent of the server's normal volume, capped at 100. The client sends a cookie of zeros and
  reads none
  (`wp10/audioserver-client`): a server lets it in by the uid Linux attaches to its writes, which
  `SO_PASSCRED` on the client's socket makes sure of; without it WSLg's `pulse/native` refused 21 of
  900 handshakes on 2026-12-21, and #522's on 2026-12-18 (Measured; Surprises).
  `pipewire-pulse` 1.6.2, Ubuntu 26.04's, reads the cookie's length alone and lets it in
  ([audio-session-tests.md](WP10-linux/audio-session-tests.md), Measured); a server that lets it in
  neither way would need the user's cookie as libpulse reads it (`PULSE_COOKIE`, then
  `~/.config/pulse/cookie`), which the client does not read. A desktop with neither
  `pipewire-pulse` nor PulseAudio has no default endpoints, as one without rtkit has no real-time
  threads.
- Source: `wp10/audio-server-proposal`; `crates/eileen-audio-linux/src/endpoints.rs`;
  `crates/eileen-platform/src/audio.rs` and `desktop.rs`; `crates/eileen-audio`'s `stream.rs`
  and `Cargo.toml`; #94's `grounding.rs`; BUILD.md sections 2.1, 3.1, 4.1 and 4.7; LINUX.md
  sections 3, 4, 9 and 11; crates.io's API for `pulseaudio` and `pipewire` and for cpal 0.18.2's
  dependencies, read on 2026-12-18; WSLg's PulseAudio, measured on 2026-12-18 (Measured).

### The device rule on Linux: what may unmute, approve and deny

- Date: 2026-12-21
- Status: proposed (by the assistant, 2026-12-21). WP10 takes its recommendation, option 2, and
  `wp10/portal-press-unmutes` builds it: the choice is WP10's, merged under the owner's word of
  2026-12-20 that an amendment may merge once its checks pass; not an owner decision, and open to
  the owner's word. Since `wp10/mute-press-linux` that press asks `MutePress` where this record
  says `ToggleMute`, and `Unmuting` (`src/host/mute.rs`) makes it where it says `mute_input`.
- Amends: LINUX.md section 3's "Global shortcuts", which let a Linux composition root map no hotkey
  press or tray choice to `Approve`, `Deny` or an unmuting `SetMute` or `ToggleMute` while the owner
  had not decided how BUILD.md sections 2.5 and 2.9 apply on Linux (they still have not: the choice
  is WP10's, as Status says); and those sections and the others Consequences names, by the amendment
  `wp10/portal-press-unmutes`.
- Needs: BUILD.md takes approve, deny and unmute from the user's own hands alone. An approval
  comes from the HUD's Allow or Deny (physical clicks only), the approve and deny hotkeys, or
  speech in the voice window, and never from the tray (section 2.5, BUILD.md:541). A HUD click is
  physical when Raw Input named a device for it, or named none and `GetCurrentInputMessageSource`
  says `IMO_HARDWARE` from a touchpad, a touch screen or a pen (section 2.9's "HUD." paragraph,
  :792, since #587, merged as a6774ccf), and the HUD's `physical` flag is false otherwise
  (section 3.3.6's wire, "`physical` is false unless", :2054). The tray's unmute counts only
  when physical (the same paragraph, "an unmute from the tray counts only when physical", :792),
  and the approve, deny and unmute chords only when the hotkey's message came from a keyboard
  and a device held each modifier (section 2.9's "Tray and hotkeys", :794, as
  #591, merged as 0f2c8462, wrote it when the shell dropped the global-hotkey crate). The
  owner's Windows shell does so: the tray's mute item unmutes only when Raw Input saw a device's
  button edge on the open menu in the 50 ms before the command (#586, merged as a2bcdb4f,
  `eileen-shell-win`'s `click.rs`), the mute hotkey only when its message's source is
  `IMO_HARDWARE` from a keyboard and Raw Input saw a device hold each of the chord's modifiers in
  the last 2 s (#590, merged as f5f77d77, `hotkey.rs`), and any other press or click only mutes,
  as does the user's own toggle within 1 s of a mute nothing vouched for (`doubt.rs`). Nothing on
  Linux names a device for a press or a click, so when this was proposed LINUX.md section 3 held
  every Linux input to mute alone: nothing on Linux unmuted but a restart, and once WP2's store
  persists the core's snapshot nothing would (point 35 of Findings for other packages, from
  `wp10/shell-component-mute`, #629).
- What can make each Linux input. The inputs are the `GlobalShortcuts` portal's `Activated` for a
  hotkey, the tray's dbusmenu `Event` on its mute item, and, once `eileen-hud-linux` is built, a
  `wl_pointer` button event on the HUD's own surface. Each row is something that can make them,
  with the Windows check that meets its like:

  | Maker | The portal's `Activated` | The tray's `Event` | A HUD's `wl_pointer` click | On Windows |
  |---|---|---|---|---|
  | A keyboard, mouse or touchpad the user touches | Yes | Yes, through the tray host's menu [inferred] | Yes [inferred] | Passes: Raw Input names the device, or the message is `IMO_HARDWARE` |
  | libei through the `RemoteDesktop` portal's `ConnectToEIS`, after the user's yes in the portal's dialog; a remote session the user turned on, such as GNOME Remote Desktop | Yes | Yes, as a click on the host's menu [inferred] | Yes [inferred] | Refused: `SendInput` names no device and is not `IMO_HARDWARE` |
  | The same program again with the portal's restore token | Yes, with no dialog [inferred] | Yes [inferred] | Yes [inferred] | Refused, as `SendInput` |
  | uinput, a kernel virtual device | Yes [inferred] | Yes [inferred] | Yes [inferred] | Not told apart: a virtual device driver, which an administrator installs, names a device to Raw Input [inferred] |
  | Xwayland's XTest, from an X11 program | Only through libei, as the rows above [inferred, to verify] | The same | The same | Refused, as `SendInput` |
  | Any program of the user's, by a D-Bus call on the session bus | No: `ShortcutEvents` checks the sender | Yes: the menu answers any caller | No [inferred] | Refused: the tray needs a device's edge on its open menu, and a message posted to the HUD has no source |
  | Any program of the user's outside a sandbox that takes the portal's name on the session bus, or its backend's (found by `wp10/portal-press-unmutes`, below) | Yes: the shell's next session is with it | Yes, as above | No [inferred] | Nothing like it |

  - The portal's press. xdg-desktop-portal-gnome 50.0 has GNOME Settings' dialog choose the
    triggers (`settings_bind_shortcuts_done`), has GNOME Shell grab them, and turns GNOME Shell's
    `AcceleratorActivated` into the portal's `Activated` with a timestamp and an activation token
    alone (`on_shell_activated`), so no device reaches Eileen (`src/globalshortcuts.c`). Mutter
    50.7 looks a binding up by key code and modifiers, asks the event's device only whether the
    focused window inhibits shortcuts (`process_event`), and passes a grabbed accelerator's press
    on through `meta_display_accelerator_activate` (`handle_external_grab`,
    `src/core/keybindings.c`), whose signal GNOME Shell sends as `AcceleratorActivated`
    [inferred]: nothing there passes over a virtual device's key. That libei's and uinput's keys
    reach that code is [inferred] from mutter 46's `src/core/events.c`, which passes over only
    Clutter's own synthetic events (the physical activity record, above; point 20 of Findings
    for other packages).
  - The sender check is not new. `ShortcutEvents` subscribes to the signals whose sender owns
    `org.freedesktop.portal.Desktop` and passes over any whose sender is not the unique name of
    the connection that answered the session's `CreateSession` (`eileen-shell-linux`'s
    `src/shortcuts.rs`, the module doc's rules and `event_of`). The bus writes each message's
    sender, so no other program can send that signal [inferred from the D-Bus specification].
    So `ShortcutEvents` relies on its own check of the unique name, not on the bus's match rule
    alone. The check stops a program that calls Eileen; it cannot stop one that drives the
    keyboard.
  - The portal's name (added by `wp10/portal-press-unmutes`). The check trusts whichever
    connection answers `CreateSession`, and that need not be the desktop's portal:
    xdg-desktop-portal 1.21.2 (`src/xdp-main.c`) and xdg-desktop-portal-gnome 50.0
    (`src/xdg-desktop-portal-gnome.c`) take their names with
    `G_BUS_NAME_OWNER_FLAGS_ALLOW_REPLACEMENT`, so another connection can take either at once
    (read on 2026-12-22). The shell then opens its next session with the new owner, as it must
    after `xdg-desktop-portal --replace`: in
    `eileen-shell-linux::it::shell_unmute::a_new_sessions_first_press_only_mutes_and_a_closed_sessions_asks_nothing`
    a second portal's second press unmutes. A sandboxed app cannot own the name [inferred]. So
    such a program needs no yes in a dialog, and what "Why" says of the tray's `Event`, that any
    program of the user's can send it with no grant, is in part true of the press too. What stays
    different is that taking the name takes the portal from every other app.
  - The restore token. xdg-desktop-portal 1.21.2 takes `restore_token` and `persist_mode` in
    `SelectDevices`, swaps a token for the grant it stored before it asks the backend, which never
    sees the token, gives a granted session a new token in `Start`'s results, and serves
    `ConnectToEIS` only on a started session (`src/remote-desktop.c`). That GNOME's backend then
    starts the session with no dialog, and that `persist_mode` 2 keeps the grant until the user
    revokes it, is [inferred] from the portal's documentation, since the backend's
    `remotedesktop.c` was not read. So "the portal shows a consent dialog" holds the first time
    only.
  - uinput. `/dev/uinput` is root's on Ubuntu, unless a package's udev rule gives it to the
    seat's user, as Steam's controller rules do [inferred]; its device is an evdev device that
    libinput reads as it reads a keyboard [inferred]. LINUX.md section 4's `Input` row already
    counts it among the virtual devices whose input mutter takes for the user's.
  - XTest. Under GNOME on Wayland an X11 program's XTest reaches the X11 programs inside
    Xwayland; Xwayland 23.1 and later can pass it on through libei and the `RemoteDesktop`
    portal, which makes it the libei rows' [inferred, to verify on 26.04: whether mutter 50
    starts Xwayland so was not read].
  - The HUD. A Wayland client gets pointer events only from the compositor, for the seat, with no
    device named [inferred], so a `wl_pointer` click is of the portal press's class: whatever
    drives the seat makes one, and no other program can.
- Options, each with what it means on Ubuntu 24.04. GNOME 46 serves no `GlobalShortcuts`
  backend (LINUX.md section 3), so no portal press comes there whatever the answer, and the GNOME
  custom shortcuts LINUX.md offers there run `eileen ctl mute`, a command any program can run,
  which stays mute-only under every option [inferred: `eileen ctl` is not built]:
  1. Status quo. Nothing on Linux unmutes, approves or denies by hotkey or tray, and approvals go
     by voice in the voice window. Until WP2's store persists the snapshot a restart unmutes;
     after that nothing does (point 35). A question asked while voice approval is off (another
     app on the microphone, audio still playing after the pause, a fleet or nightly run; section
     2.5) has no answer on Linux and is declined at its deadline, 30 minutes on. S1-L's hotkey
     and tray checks run with a restart between them (LINUX.md section 7, since
     `wp10/shell-component-mute`). BUILD.md gains a sentence in sections 2.5 and 2.9 that Linux
     has none of their physical sources, and WP2's store needs a Linux answer to point 35. On
     24.04 the same.
  2. A portal press counts as the user's for unmute only. A press of the mute hotkey that comes as
     the portal's `Activated` from the session's portal connection, as `ShortcutEvents` checks
     today, and that counts as a press under `wp10/shell-mute-inputs`'s rule (#625,
     `PRESS_GAP`), asks `ToggleMute`, with Windows' 1 s doubt after a mute nothing vouched for.
     Approve and deny stay voice-only, the tray's mute item only mutes, and a Linux HUD sends
     `physical: false`. On 26.04 the hotkey unmutes with no restart, so S1-L's checks need
     none and point 35 blocks nothing. Besides the user's keyboard, the makers in the table's
     second to fifth rows can unmute: a program the user let drive the desktop through the
     portal, once or with a restore token, a remote session, a uinput device, and XTest where it
     goes through libei. GNOME Shell's microphone indicator then shows the capture [inferred,
     LINUX.md section 7]. Eileen's own desktop server must refuse to press the mute trigger once
     it sends input on Linux (section 2.6's blocked combos), and on GNOME that trigger is the
     user's choice, read back only as GNOME's translated text ("Press %s",
     `shortcuts_to_response_variant`). On 24.04 nothing changes: no portal press comes, so
     option 1 holds there.
  3. As 2, and the approve and deny hotkeys count too, each chord with at least two modifiers.
     Every maker of option 2 can then approve a tier-2 call, which section 2.5 keeps for the user
     alone and Windows refuses to `SendInput`. The two modifiers cannot be held to: the user
     picks each trigger in GNOME Settings' dialog, where Eileen's `preferred_trigger` is a
     suggestion [inferred], and the bound trigger comes back only as translated text, so section
     2.9's settings validator has nothing to check but that text, and the desktop server's block
     of the approve chord rests on reading it right. On 24.04 nothing changes.
- Decision (recommended, and taken by WP10 as its Status says): option 2. On Linux a press of the
  mute hotkey that comes as the `GlobalShortcuts` portal's `Activated`, from the connection that
  answered the session's `CreateSession`, counts as the user's for unmute; approve and deny stay
  voice-only on Linux; the tray stays mute-only; and a Linux HUD sends `physical: false` until a
  record of its own decides otherwise; through amendments of BUILD.md sections 2.5, 2.6, 2.9,
  3.3.3, 3.3.4 and 3.3.6 and section 7's risk that say so.
- Why: Mute is the user's control of the microphone, and a Linux that cannot unmute without a
  restart, and not at all once the snapshot persists, fails S1-L's "mute and the tray". The
  makers of a portal press are the user's keyboard, a program or remote session the user let
  drive the desktop, and a virtual device that takes root or an installed rule: each of them can
  already type and click anywhere on the desktop [inferred], so an unmute gives them little they
  lack, while the tray's `Event` takes any program of the user's with no grant at all. An
  approval is another matter: it lets a worker act for the user (a push, a delete), section 2.5
  builds it from the user's own input alone, and Windows refuses a program's input for it, so on
  Linux its one source of that kind stays speech in the voice window. Approve and deny by hotkey
  would also rest on GNOME's translated text for the two modifiers and for the desktop server's
  block. Option 1 is safe but leaves Linux with no unmute once the snapshot persists. The sender
  check option 2 rests on is in the code already, so the change is a mapping and its tests, not
  a new mechanism.
- Consequences: `wp10/portal-press-unmutes` made these changes together, code and text, in one
  amendment on 2026-12-22. It also departs, for the Linux mute hotkey alone, from D51's "The
  approve, deny and unmute hotkeys count only when Raw Input saw the chord come from a keyboard",
  which this record had not named. What it decided where the recommendation left room: a press
  whose own time cannot show that it is new and made just now, as a doubled one's cannot, one
  made while the shell does not know the core to be muted, and an input the core's queue refused
  each only mute (`host.rs`'s
  "Inputs" and `component.rs`). The desktop server's refusal to press the mute trigger waits for
  that server. The plan was: section 2.5 (:541), where the approve
  and deny hotkeys count on Windows alone; section 2.9 ("HUD." and "Tray and hotkeys", :792 and
  :794), for a Linux HUD's `physical` and the Linux mute hotkey's rule; section 3.3.3's comment
  on `UserInput` (:1832 and :1833) and section 3.3.4's `ApprovalSource` (`HudClick` and `Hotkey`,
  :1943 and :1944), which say "Raw Input"; section 3.3.6's wire (:2054), for `physical` on Linux;
  section 2.6 (:575), whose stop on physical input has no device source on Linux (point 20);
  and section 7's risk on telling "a device from a program" (:4850); with a line in the revision
  log. The docs of `physical` and `UserInput` in `eileen-contracts` are WP0's, and
  `wp10/device-rule-linux`'s Suggested guidance changes give them. Then in `eileen-shell-linux`
  `mute_input` (`src/host/mute.rs`, #625) turns the mute hotkey's counted press into
  `ToggleMute` with the 1 s doubt, the tray's choice stays `SetMute(true)`, each with a test,
  and the crate docs (`host.rs`'s Traps, `host/mute.rs`, `component.rs`) and LINUX.md sections 3
  and 7 follow. Should the owner's word be option 1, an amendment says instead in sections 2.5
  and 2.9 that Linux has none of their physical sources, `mute_input` answers `SetMute(true)` for
  every press again, and point 35's ask of WP2 stands. Either way 24.04 is unchanged, and a Linux
  HUD sends `physical: false`; one drawn by a GNOME Shell extension (LINUX.md section 3's first
  option) would send its clicks over D-Bus, where a sender check like the portal's could apply
  [inferred].
- Source: `wp10/device-rule-linux`; BUILD.md sections 2.5 (:541), 2.6 (:575), 2.9 (:792 and
  :794), 3.3.3 (:1832), 3.3.4 (:1943 and :1944), 3.3.6 (:2054) and 7 (:4850), and the revision
  log's entries for #587 and #591; `eileen-shell-win`'s
  `click.rs`, `hotkey.rs` and `doubt.rs` (#586, #590); `eileen-shell-linux`'s `src/shortcuts.rs`,
  `src/tray.rs` and `src/host/mute.rs`; `crates/eileen-contracts/src/hud.rs`; LINUX.md sections
  3, 4 and 7; points 20 and 35 of Findings for other packages; mutter 50.7's
  `src/core/keybindings.c`, xdg-desktop-portal-gnome 50.0's `src/globalshortcuts.c` and
  xdg-desktop-portal 1.21.2's `src/remote-desktop.c`, each read on 2026-12-21; mutter 46's
  `src/core/events.c`, as the physical activity record read it.

### The runtime's path classes on Linux: the classifier and placement in Unix form

- Date: 2026-12-21
- Status: proposed (by the assistant, for the owner and WP2 to accept, change or strike). Each
  of its eight choices ends in a recommendation the owner can answer yes or no. Built in part by
  `wp10/path-classes-linux` (#822): choices 1 (a) and 2 (a) in the classifier, choice 4's rule for a
  process's folder, choice 6's `data_dirs` and choice 8's fuzz invariants; and by
  `wp10/path-places-linux` (#855): choices 1 (a), 4 and 6 in `place`, choice 3 (a), with the form in
  place of the harness's flag, choice 5 (i) in Linux's form alone, since Windows' verdicts were
  not to change, and choice 7's lists. That part goes past the text below in four places, each
  stricter: a session's folder in Eileen's data folder, or whose final path is the root, holds
  the home or meets Eileen's data folder, keeps its written form; a `HEAD` that is a link counts
  though its target does not exist; a desktop entry's target is placed; and a path that starts or
  ends with a blank is `Unknown`, since the claude CLI trims it. Still open: choice 4's checked
  conversions, whose gap the classifier closes by refusing U+FFFD; the runtime folder and the
  machine root in `data_dirs` (6); and choice 8's cases for the probe's suite. The choice
  is WP10's, merged under the owner's word of 2026-12-20 that an amendment may merge once its
  checks pass; not an owner decision, and open to the owner's word. For `/proc` the classes' part
  follows the Decision line below and not the wider words of choices 4 (i) and 8, so it is less
  strict than those: only a process's folder is `Credential`, the rest of `/proc` is `Unknown`,
  tier 2, and the fuzz invariant says the same of each. It goes past the text below in five
  places, each stricter: the rule for a process's folder reads the path as written too, since
  `self` is whoever reads it; the classifier applies the allow-list itself, to the path as written
  and the final one, where the text leaves that to `place`; it refuses U+FFFD in a path or a
  scope's folder, whatever choice 4's conversions do; an empty `data_dirs` counts as a broken
  entry; and a path that an 8.3 short name could put in a tier 3 folder, a git directory or the
  snapshot is `Unknown`, which choice 2 does not weigh. Two points below are wrong or out of date.
  Choice 8's "a change of case never lowers a class" holds for the scope's tier 3 folders alone:
  the folders that lower a tier match exactly, so another case of one is another folder, and
  `/PROC` is no kernel folder. And `eileen-shell-linux`'s tests do take `eileen-runtime`, so they
  class real files.
- Amends: BUILD.md section 2.12's worker built-in tools paragraph (BUILD.md:1018), which places a
  path in Windows' grammar alone (drive and UNC roots, `\\?\`, `%VAR%` and `$env:VAR`,
  `GetFinalPathNameByHandleW`, `.lnk` targets), and its class table (:1022 to :1028), whose folders
  are Windows' (`%LOCALAPPDATA%\eileen`, `.config\gh`, "Windows credential folders"); section 3.4's
  `PathProbe` comment (:3352 to :3354) said "strings as Windows writes them" until #516 (merged)
  amended it with the two rules of form; and, by WP2's pull requests or amendments,
  `eileen-runtime`'s `paths.rs`, `paths/place.rs` and `paths/wide.rs` and `eileen-cli`'s
  `wiring/endpoints.rs` and `wiring/harness.rs` (both crates WP2's, line 13 of each `Cargo.toml`).
- Needs: S1's Claude job ("create a file called hello dot txt containing hi in the scratch repo",
  LINUX.md:388) passes the core only when every `PathFact` of the worker's `Write` is `JobFolder`
  or `JobTemp` with no git component (`crates/eileen-core/src/worker.rs:286-292`); anything else
  is no allow, the CLI then raises `PermissionRequest`, and the core denies that as the tripwire
  (:312-317). On `main` at 9e3775a9 every Linux path is `Unknown`, each step reading Windows'
  grammar:
  - Placing (`crates/eileen-runtime/src/paths/place.rs`). An absolute path, the form the CLI's
    `Write` takes [inferred], fails `path_fully_qualified`
    (`crates/eileen-platform/src/paths.rs:128-131`), and `qualify` then gives it the working
    folder's drive (place.rs:347-349), which a Linux folder lacks, so it is `Unknown` unopened
    (:192-194). A relative path is joined with a
    backslash (:351) and refused by `path_allow_listed` (:218; platform `paths.rs:146-158`). The
    git-directory test's `root_len` knows a drive or a volume alone (:519-534), the final path is
    joined with backslashes (:399-410), and `is_git_dir` asks for `<folder>\HEAD` (:507-517).
  - The probe. `eileen-cli` handed the servers `NoProbe` off Windows
    (`crates/eileen-cli/src/wiring/servers.rs`), which #457 replaces on Linux with
    `LinuxPathProbe`.
  - Classifying (`crates/eileen-runtime/src/paths.rs`). `Parsed::new` reads every `/` as `\`
    (:264) and splits at `\` (:275-276), and `split_root` knows a drive letter, a volume or
    nothing (:339-352), so `/home/u/job/hello.txt` has `Root::Other` and is unclear (:105). Every
    scope entry has that root too, so `malformed` (:281-284) holds for each and
    `PathScope::problem` (:165-187) finds one; and since Eileen's data folder is always in the
    scope and never a full path in this grammar, `tier_three` gives every path `EileenData`,
    tier 3, whatever the path (:34-40, :114-134). Placing refuses first, so the core sees
    `Unknown`.
  - The session's environment. `eileen-cli` stores its names upper-cased
    (`crates/eileen-cli/src/wiring/endpoints.rs:42-46`), so on Linux two names that differ only
    in case collide and the later wins (:7-9); `expand` looks names up upper-cased (place.rs:287),
    and `~` reads `USERPROFILE` before `HOME` (:293). The harness itself keeps case off Windows
    (`HostEnv::names_ignore_case`, set at `crates/eileen-cli/src/wiring/harness.rs:64`;
    `crates/eileen-harness/src/session/env.rs:94`).
  - The run-wide lists of #648 read Windows' layout (`USERPROFILE`, `APPDATA` and `LOCALAPPDATA`,
    `crates/eileen-runtime/src/paths/wide.rs:223-234`; `;` lists, :140-141; `\` joins,
    :400-403), and Linux gets none (`wiring/harness.rs:116-120`).

  #516 gives `eileen-platform` Linux's two rules of form as `PathForm::Linux` and changes
  no runtime code; #649 gives the data folder its Linux form. Nothing open changes the
  classifier, the placement or the environment's case.
- Choices, each with what it costs:
  1. **How the classifier knows the grammar** (the Unix root in `Parsed` and `Root`).
     - (a) One form value, #516's `PathForm`, which `classify`, `place` and `RunWide` take:
       `PathForm::NATIVE` in `eileen-cli`, either form in tests. In Linux's form `Parsed` has
       `Root::Unix`, the one root `/`, splits at `/` alone, and keeps `\` inside a name. The table
       tests keep their Windows rows and gain Linux rows over `FakePathProbe::new(PathForm::Linux)`,
       all run on every OS, as section 2.12 asks of the classifier's tests ("its table tests run on
       Linux over the trait's fake", BUILD.md:1018; platform
       `paths.rs:5-6`). Cost: a parameter through three entry points and their callers
       (`eileen-cli`'s endpoints and harness, the fuzz entry).
     - (b) The root read from the string: a path from `/` with no drive is Unix. Cost: on Windows
       `/x` is a rooted path placed against the working folder's drive (section 2.12, "resolved
       against the root of that folder", BUILD.md:1018), and on Linux `C:\x` is a relative name,
       so a string would take its meaning by guess, and no test could hold one row in each form.
     - (c) `cfg(target_os)` inside the classifier. Cost: the Windows tables stop running in
       `logic-linux`, and the Linux rows never run on Windows.
     - Under any of them `\` stops being a separator in Linux's form: read as one, a folder
       `/home/u/job\x` beside the job folder parses as `job/x`, inside it (paths.rs:264, :276),
       which only today's `Root::Other` hides.
     - Recommended: (a).
  2. **Case.**
     - (a) The strict match, which only the classes that can lower a tier use (the job's folders
       and temporary folders, its git directories, the snapshot and the toolchains; paths.rs:19-24,
       :231-238), compares components exactly in Linux's form, where Windows' ignores ASCII case
       (:324). The broad match of the tier 3 lists (credentials, browser profiles, Eileen's data)
       keeps its key in both forms: cut at a colon, trailing dots and spaces off, Unicode's simple
       case folding (:372-391). Cost: on a mount that folds case (WSL's `/mnt/<drive>`, FAT and
       exFAT, ext4 folders with casefolding; LINUX.md:274) a path spelled in another case than
       the job folder is `Elsewhere`, asked, never lower; and a Linux name that folds to a
       credential's (`~/.SSH`, `~/.ssh:x`) is tier 3, a cost only for such names. No trait change.
     - (b) ASCII case ignored in the strict match, as on Windows. Cost: on ext4 `/home/u/JOB` is
       another folder, so a worker's `Write` of `/home/u/JOB/x` beside the job folder
       `/home/u/job` would be `JobFolder`, tier 1, outside the job.
     - (c) Exact in every match. Cost: on WSL `/mnt/c/Users/<name>/.SSH/id_ed25519` reaches the
       Windows user's key, which LINUX.md:275 makes `Credential`, and it would read as
       `Elsewhere`, tier 2; so would a casefolded ext4 folder's.
     - (d) The probe says whether the final path's mount or folder folds case, and each match
       follows it. Exact, but a new field or method of WP0's `PathProbe`, and a fact
       `LinuxPathProbe` does not read (ext4 marks casefolding per folder [inferred]).
     - `.git` keeps its rule in both forms (`is_dotgit`, paths.rs:212-229: any ASCII case,
       trailing dots and spaces, NTFS short names). It only flags a path, so a write there takes
       at least tier 2, HUD only: strict on ext4, exact on the mounts above. This replaces
       the rule of LINUX.md:274 until #822, which applied the spellings by file system (as :247 did
       `GIT~<n>`):
       the OS-wide rule is a superset of it, costs only a flag, and needs no per-mount fact the
       probe does not read. Git does the same,
       `core.protectNTFS` being on by default on every OS in its source (`environment.c` lines
       66-67, `PROTECT_NTFS_DEFAULT 1`), though its documentation says "false elsewhere"
       (`Documentation/config/core.adoc` line 62; both read on 2026-12-21).
     - The runtime fuzz target's invariant "ASCII case changed a path's class"
       (`crates/eileen-runtime/src/fuzz_entry.rs:179-182`) is Windows' form's alone; Linux's form
       needs its own (choice 8).
     - Recommended: (a).
  3. **The session's environment.**
     - (a) Names kept as the harness spells them where the host's names are case-sensitive:
       `Grounds` (place.rs:74-85) carries the harness's `names_ignore_case` beside `env`,
       endpoints.rs:42-46 upper-cases only when it is set, `expand`'s lookup (place.rs:287)
       matches exactly when it is not, and `~` reads `HOME` alone in Linux's form (:293). Cost: one
       flag; Windows unchanged.
     - (b) Upper case on every OS, as on `main`. Cost: `http_proxy` and `HTTP_PROXY`, which tools
       set apart [inferred], collide (endpoints.rs:7-9), and placement reads a variable the shell
       does not: with `JOB=/home/u/job` set and `job` unset, `$job/x` places as `/home/u/job/x`,
       and as written under the working folder, both the job's, where bash opens `/x`, outside
       it. File tools expand nothing [inferred], so this bites once shell command lines are placed
       (place.rs:37-38, not built), when the name classified and the name opened differ.
     - (c) The exact lookup, and the upper-cased one as one more spelling. Every spelling must
       pass (place.rs:170-175), so it adds `Unknown`s and nothing else.
     - `%VAR%` and `$env:VAR`, which no Linux tool expands, stay extra spellings in both forms:
       they only add strictness.
     - Recommended: (a).
  4. **Which spellings are refused.**
     - `/dev`, `/sys`, and `/proc` but a process's folder (`/proc/<pid>`, `self`, `thread-self`):
       off Linux's allow-list in #516, the rule of `LinuxPathProbe`'s `KERNEL_FOLDERS`
       (`crates/eileen-shell-linux/src/paths/walk.rs:41-42`), so `Unknown` unopened at
       place.rs:218; `/dev/null` among them, whose cost for shell redirections point 12 of
       Findings for other packages weighs, for the owner.
     - A process's folder passes and comes back unopened as the root with its components missing
       (walk.rs:21-22; LINUX.md:245), to be classed `Credential` by the path alone (LINUX.md:270),
       since a session's tokens live in its environment. Options: (i) a fixed rule of Linux's form
       in `tier_three` (paths.rs:114-134): a final path under `/proc` is `Credential`, whatever
       the scope; (ii) `/proc` as an entry of Linux's run-wide credentials. With (ii) a scope built
       without the run-wide lists, as every Linux scope is on `main` (`wiring/harness.rs:116-120`),
       reads `/proc/self/environ` as `Elsewhere`, tier 2. Recommended: (i).
     - A NUL: refused by both forms before any probe call (platform `paths.rs:126-131` and :157;
       #516; walk.rs:70-79). A tool's argument is a JSON string (place.rs:145-150), so a NUL comes
       only as `\u0000`. No change.
     - Not UTF-8. A tool's argument cannot be (`serde_json` reads a string as Unicode and refuses
       an unpaired surrogate's escape [inferred]). From the disk, the probe refuses a link target,
       a final path or a mount line that is not UTF-8 (walk.rs:381, :399, :120-163); from the
       host, the harness drops such a variable (`wiring/harness.rs:49-52`), so `$VAR` for it is
       `Unknown` (place.rs:300). But two scope entries are converted lossily: the session's
       working folder, its first job folder (`crates/eileen-harness/src/session.rs:266`), and
       Eileen's data folder (`wiring/harness.rs:122-126`). A folder whose name is not UTF-8 then
       becomes a string with U+FFFD for its bad bytes, the name of another folder that a UTF-8 name
       can hold, which would then be classed as the job's. Options: (i) checked conversions: a
       session whose working folder is not UTF-8 is refused at its start, and a data folder that
       is not UTF-8 is an entry the classifier cannot read, which makes every path tier 3
       (paths.rs:34-40); (ii) lossy, as now. Recommended: (i), on both OSes, since a Windows name
       with an unpaired surrogate converts the same way.
     - A component ending in a dot or a space (place.rs:359-370) has one reading on Linux, but
       stays `Unknown` in both forms, a cost only for rare names. No change proposed.
     - Windows' spellings in Linux's form (`C:\x`, `\\host\share`, `\\?\C:\x`) are relative
       names, joined to the working folder like any other: placement skips the verbatim, share and
       administrative-drive steps (place.rs:196-217) in Linux's form.
  5. **Links and mounts** (what `LinuxPathProbe` gives the classifier).
     - The facts. `final_path` walks each link, answers the kernel's name for the deepest part
       reached (walk.rs:394-400), refuses a `..` that removes a link by name, which the kernel and
       Node read differently (walk.rs:12-15), and refuses a FUSE mount a user made, a network
       mount of this machine and an automount point (LINUX.md:245, :248-249). `link_names`
       answers every name a file or a folder has across the mounts of its file system, bind
       mounts and WSLg's `/mnt/wslg/distro` among them, and `Refused` for a file that is not a
       folder and has more than one hard link (`crates/eileen-shell-linux/src/paths.rs:14-16`;
       LINUX.md:246, :250-251).
     - The job's folders as final paths. The classifier compares final paths with entries that
       "should be final paths themselves" (paths.rs:32), which `RunWide::finals` and `data_folder`
       make of the run-wide lists and the data folder (wide.rs:282-328), but the job's folders,
       temporary folders, git directories and snapshot are registered as the harness wrote them
       (endpoints.rs:47-55; `eileen-harness`'s `session.rs:265-277`). A job under a link (on an
       ostree system `/home` is a link to `/var/home` [inferred]) then never matches its own
       files' final paths, and every call is asked. Options: (i) registration takes each of those
       entries' final path through the probe within a bound, in place of the written one, as
       `finals` does for the toolchains (wide.rs:291-303), and keeps the written one when the
       probe cannot read it, which is strict (`Elsewhere`); (ii) as now. A job folder behind a
       junction is the same case on Windows. Recommended: (i).
     - Second names. `place` classes each other name of an existing file (place.rs:235-251), and
       the core passes only when every one is the job's (worker.rs:289-292). Under WSLg every file
       under the home has a second name under `/mnt/wslg/distro` that is `Elsewhere`
       (LINUX.md:251), so there every `Read` and `Edit` of an existing job file is asked, and a
       `Write` of a new one is not (other names are read only when nothing is missing,
       place.rs:235). Options: (i) the strictest class across names, as section 2.12 has it
       ("takes the strictest class", BUILD.md:1018); (ii) point 10's rule, an amendment of section
       2.12: another name changes the
       class only when its class is tried before `JobFolder` or is `EileenData`; (iii) the probe
       leaving out names on read-only mounts, which would pass a read through a read-only second
       mount of `~/.ssh` and moves a class decision into the probe. Recommended: (ii), proposed
       apart as point 10 is, since it also changes Windows' hard links; until the owner answers,
       (i), and WSLg and ostree pay a question for each existing file.
     - Hard links: `Refused`, so `Unknown` (place.rs:250); point 8's count stays an improvement,
       not a dependency. No change.
  6. **#516's rules of form and #649's data folder.**
     - #516: `place` calls `PathForm::fully_qualified` and `allow_listed` of its form in place of
       the free functions at place.rs:340 and :218, as #516's own list of what WP2 still needs says,
       with `qualify`, `read_two_ways`, `is_verbatim`, `share_of`, the `AdminDrive` rewrite and
       `other_names`' `.lnk` test (place.rs:207, :252-255, :339-397). The same value reaches
       `Parsed` (choice 1), so one form decides from the allow-list to the class, and the runtime's
       piece builds on `PathForm`, which merged with #516. Should the owner's word change #516 to
       its option 1 (b) (the free functions follow the OS), the runtime's Windows tests must pin
       Windows' form first: #516 measured 11 of `eileen-runtime`'s 25 `paths` tests failing on Linux
       under it.
     - #649: the data folder (`$XDG_DATA_HOME/eileen`, else `~/.local/share/eileen`) reaches the
       scope through its final path (`RunWide::data_folder`, wide.rs:318-328, as
       `wiring/harness.rs:98` does on Windows), in place of the written path off Windows
       (:116-120). But one `data_dir` (paths.rs:64-65; endpoints.rs:52) no longer holds all of
       Eileen's data on Linux: the sockets and the token files `run/bus.json` and
       `run/session.json` sit under `$XDG_RUNTIME_DIR/eileen` (LINUX.md:226-227, :269), and #649
       keeps the machine-wide files at the build guard's root, `$XDG_STATE_HOME/eileen`, where
       Windows keeps them under `%LOCALAPPDATA%\eileen` (section 2.15, "machine-wide",
       BUILD.md:1202). Section 2.12's class table makes the token files `EileenData`, tier 3
       (BUILD.md:1027); with one entry a worker's `Read` of
       `$XDG_RUNTIME_DIR/eileen/run/session.json` would be `Elsewhere`, tier 2, asked. Nothing
       writes the token files yet (`crates/eileen-runtime/src/loopback.rs:5-6`). Options: (i)
       `data_dir` becomes a list, `data_dirs`: the data folder, the runtime folder's `eileen` and
       the machine root, each matched broadly and each through `data_folder`; (ii) the runtime
       folder as a credential, tier 3 too, but the wrong class in what the HUD explains; (iii)
       nothing until the token files are written, the day the gap opens. Recommended: (i).
  7. **#648's run-wide lists in Linux form.**
     - Where: in `wide.rs`, WP2's, as a second layout read through the same `Env` and chosen by
       the form. Not in a WP10 crate: check 14 refuses the vendor credential files' names in every
       source but `wide.rs` and its tests (`xtask/tidy/credential-boundary.toml:6-12` and :24-30),
       `RunWide`'s `bases`, which `too_wide` checks, are private (wide.rs:62), and BUILD.md 3.1
       gives `eileen-shell-linux` no edge to `eileen-runtime` (its `eileen-shell-linux` row,
       BUILD.md:1361).
     - Bases: `HOME`, which must be absolute (else no home lists, and `HOME` in `unread`), and the
       XDG folders, `XDG_CONFIG_HOME` (else `~/.config`), `XDG_DATA_HOME` (else `~/.local/share`)
       and `XDG_CACHE_HOME` (else `~/.cache`); a relative one is to be ignored, the XDG Base
       Directory specification says, so the default is listed and the variable named in `unread`.
       A moved folder is listed where the variable points and at the default (wide.rs:11-16).
       Linux's form reads no `USERPROFILE`, `APPDATA` or `LOCALAPPDATA`, which wide.rs:228-234
       would name in `unread` on every Linux run were it read there (it is not today,
       wiring/harness.rs:116-120), and splits list variables at `:`, not `;` (`KUBECONFIG`,
       wide.rs:140-141).
     - `Credential`: wide.rs:79-102's profile list under `HOME`, with `/` (`.ssh`, `.gnupg`,
       `.aws`, `.azure`, `.kube`, `.docker`, `.git-credentials`, `.netrc`, `.npmrc`, `.pypirc`,
       `.vault-token`, `.terraform.d`, `.terraformrc`, `.cargo/credentials` and
       `credentials.toml`, the vendor CLIs' credential files), its four under `.config` (`gh`,
       `git/credentials`, `gcloud`, `op`) under the config base as well; nono's Linux groups
       (`deny_credentials` and `deny_keychains_linux` in `crates/nono-cli/data/policy.json` at
       2568fb93bb, the file wide.rs:28-37 cites, read on 2026-12-21): `.password-store`,
       `.1password`, `.op`, the data base's `keyrings` (GNOME Keyring's files), `.pki`, `.gcloud`,
       `.credentials`, `.secrets`, `.keys`, `.bunfig.toml` and the config base's
       `bun/bunfig.toml`; KDE's wallet files under the data base's `kwalletd` [inferred]; and the
       moved folders of wide.rs:124-138, with `PASSWORD_STORE_DIR`. Under WSL the Windows user's
       folders (LINUX.md:275) need that user's profile, which Linux cannot name without Windows'
       interop: left out, and said so in the layout's doc.
     - `BrowserProfile`: nono's Linux group (the config base's `google-chrome`, `chromium`,
       `microsoft-edge`, `BraveSoftware`, `vivaldi` and `opera`, and `~/.mozilla/firefox`), with
       every channel as Windows lists them (`google-chrome-beta`, `google-chrome-unstable`;
       wide.rs:143-161); the same names under the cache base, since Windows' cache sits inside
       `User Data` and Linux's apart [inferred]; Ubuntu's snaps (`~/snap/firefox`,
       `~/snap/chromium`) [inferred]; and Flatpak's by app ID (`~/.var/app/org.mozilla.firefox`,
       `com.google.Chrome`, `org.chromium.Chromium`, `com.brave.Browser`, `com.microsoft.Edge`)
       [inferred]. LINUX.md:271's whole `~/.var/app` would put every Flatpak app's data at tier 3.
     - `~/.config` and `~/.cache` themselves are no list. Each holds settings or caches beside the
       entries above, and what no list names stays `Elsewhere`, as `%APPDATA%` does on Windows.
       Listing either whole as `Credential` would make every settings read tier 3, never asked,
       and neither can be a toolchain, which `too_wide` refuses for a folder that holds a tier 3
       entry (wide.rs:384-393).
     - `Toolchain` (section 2.12's class table, BUILD.md:1026, read at tier 0):
       `$CARGO_HOME/registry` and `git` (else under
       `~/.cargo`), `$RUSTUP_HOME/toolchains` (else `~/.rustup`), npm's global modules at
       `$NPM_CONFIG_PREFIX/lib/node_modules` (a Unix prefix keeps them under `lib/`, where Windows'
       keeps them at the prefix, wide.rs:260 [inferred]) and uv's cache (`$UV_CACHE_DIR`, else the
       cache base's `uv` [inferred]). npm's default prefix, the folder above node's
       `bin/` (under nvm the version's own, point 31), is not listed. Not LINUX.md:272's
       `~/.cargo` whole, which holds `credentials.toml`, nor `/usr` or `/opt`, which would read
       every file in them at tier 0 with no `private_read`.
     - Never read: `finals` reaches each listed path through the walk's `O_PATH` opens, which read
       no file's contents (LINUX.md:244), and `RunWide`'s `Debug` shows counts alone
       (wide.rs:65-76), so no listed path is read or logged.
     - Recommended: the Unix layout in `wide.rs` with these lists, read in `eileen-cli`'s Linux arm
       through `LinuxPathProbe`'s `finals`, as Windows' is (`wiring/harness.rs:91-107`).
  8. **The order of the pieces.**
     1. The owner answers this record's choices 1 to 7. #516, WP10's amendment, is merged, its
        choices open to the owner's word.
     2. WP2, `eileen-runtime`, one pull request under about 500 lines of logic: `classify`,
        `Parsed` and `Root` take the form (choices 1 and 2, and choice 4's `/proc` rule); `place`
        calls the form's rules and skips the Windows steps in Linux's form (4, 6); `Grounds`
        keeps the environment's case (3). Table tests with Linux rows over
        `FakePathProbe::new(PathForm::Linux)`, on every OS; and Linux's invariants for the fuzz
        entry (fuzz_entry.rs:59-85): a change of case never lowers a class, a `\` never separates,
        nothing under `/proc` is below tier 3; in the same target or a new one with a row in
        BUILD.md 4.7.
     3. WP2, `eileen-cli`, with WP3's line in `eileen-harness`: `data_dirs` (6), the job's entries
        as final paths at registration (5), the case flag from the harness (3) and the checked
        conversions (4).
     4. WP2: `RunWide`'s Unix layout (7), and `eileen-cli`'s Linux arm of `run_wide`.
     5. The owner: the amendment of BUILD.md sections 2.12 and 3.4 that says this for Linux,
        after #516's; point 10's rule and point 12's null device each apart.
     6. WP10, beside 2 to 4: `LinuxPathProbe` in the servers (`wiring/servers.rs`), done since
        #457; Linux cases in the `PathProbe` suite
        (`crates/eileen-shell-linux/tests/conformance/path_probe.rs`) for the facts the
        classifier then leans on: a process's folder answered by its path, a second name across a
        bind mount, a `..` that removes a link refused, a name that is not UTF-8 refused, and the
        spelling of a final path; and in the desktop lane, whose stage has no mount of its own
        making (`crates/eileen-shell-linux/tests/session/linux_session/conformance/paths.rs:5-6`),
        a bind mount and a FAT loop mount made by a workflow step with the runner's `sudo`
        [inferred], an amendment of `.github/workflows/linux-desktop.yml` by #83's route, to
        measure `link_names` across a real bind mount and the spelling the kernel gives on a mount
        that folds case.
     7. Then S1-L's Claude job, whose `Write` the classifier classes `JobFolder`, checked first by
        a Linux test in `eileen-cli` (WP2's), since `eileen-shell-linux` takes no
        `eileen-runtime`.
- Decision (recommended, for the owner's yes or no): Linux's form of section 2.12's placement
  and classes through #516's `PathForm`, carried from the allow-list to the class, with
  `Root::Unix` (1 (a)); exact case in the strict match and today's broad key for tier 3 (2 (a));
  the environment's case kept where the host keeps it (3 (a)); `/dev`, `/sys` and `/proc` but a
  process's folder refused by #516's form, a process's folder `Credential` by a fixed rule of the
  form, and the scope's entries converted with a check, never lossily (4); the job's entries
  registered as final paths, with point 10's rule proposed apart (5); `data_dirs` for the data
  folder, the runtime folder's `eileen` and the machine root (6); `RunWide`'s Unix layout in
  `wide.rs` with the lists above (7); in the order of 8.
- Why: S1-L's Claude job needs the runtime to place a Linux path, and WP10's record has named
  the gap since #211 merged (its item under Progress, and Findings for other packages' "For WP2,
  from `LinuxPathProbe` (#298)"), with no proposal for the runtime. #516's own description lists
  what WP2 still needs but leaves case, the environment, the refusals, the lists and the data
  folders open, and each is a call on
  section 2.12's protection for the owner and WP2, not WP10. The recommendations keep the
  classifier's rule that a match errs strict both ways (paths.rs:19-31): the strict match turns
  exact where Linux's names are, so no spelling outside a job folder takes its tier; the broad
  match stays folded, so a mount that folds case cannot hide a credential, with no new trait
  method; one form value keeps the fake-first tables of both grammars on every OS, as #516 chose
  for the rules of form; and the lists stay where check 14 lets them name what they forbid. The
  lists follow nono's Linux groups, the source #648 took Windows' from, and the `.git` rule
  follows git's own choice to apply its NTFS rule on every OS.
- Consequences: Until the pieces of 8 are in, every Linux path stays `Unknown` in a run and S1-L's
  Claude job is refused at its first `Write`; nothing else on Linux changes. On yes, WP2's three pieces come
  in the order of 8, each with its tests, and LINUX.md section 5's class lists (:269-272) and
  its by-file-system `.git` and `GIT~<n>` rules (:247, :274) follow by WP10, the rules and the
  data folders' list with #822. Windows keeps its
  behaviour (its form is today's grammar, its strict match still ignores ASCII case, its
  environment stays upper-cased) but for choice 4's checked conversions and choice 5's final
  paths at registration, which apply on both OSes. Linux keeps three costs:
  a question for each existing file on WSLg and ostree until point 10, one for each file with
  hard links (point 8), and one for a job folder on a mount that folds case reached by another
  spelling.
- Source: `wp10/propose-unix-classifier`; on `main` at 9e3775a9, `crates/eileen-runtime/src/`'s
  `paths.rs`, `paths/place.rs`, `paths/wide.rs`, `fuzz_entry.rs` and `loopback.rs`,
  `crates/eileen-cli/src/wiring/`'s `endpoints.rs`, `harness.rs` and `servers.rs`,
  `crates/eileen-core/src/worker.rs`, `crates/eileen-harness/src/session.rs` and
  `session/env.rs`, `crates/eileen-platform/src/paths.rs`, `crates/eileen-shell-linux/src/paths.rs`
  and `paths/walk.rs`, `xtask/tidy/credential-boundary.toml`; #516's and #649's descriptions and
  diffs, read on 2026-12-21; BUILD.md sections 2.12, 2.15, 3.1, 3.4 and 4.7; LINUX.md sections 5
  and 7; points 7, 8, 10, 12 and 31 of Findings for other packages; nono's
  `crates/nono-cli/data/policy.json` at 2568fb93bb, and git's `environment.c` and
  `Documentation/config/core.adoc` on its `master`, read on 2026-12-21.

### On Linux, a caller's job is the one its proven parents reach, with the core as subreaper

- Date: 2026-12-22
- Status: proposed (by the assistant, for the owner to accept, change or strike). Choices 1, 2
  and 3 are built as recommended, by `wp10/jobs-by-parents-walk` (#801) and
  `wp10/run-adopts-orphans` (#818, merged with it), with choice 5's tests and `run_callers` rows but
  not its order (its last two bullets say how), and choice 4 (a)'s kill at a cancel by #792: the
  choices are WP10's, merged under the owner's word of 2026-12-20 that an amendment may merge once
  its checks pass; not an owner decision, and open to the owner's word. It answers
  point 44's question to the owner (Findings for other packages), whether S1-L's Claude job
  waits for the cgroup scope. Each of its five choices ends in a recommendation the owner can
  answer yes or no. The rest, choice 4's ends at the run's stop, is only proposed.
- Amends: BUILD.md section 2.12's Linux bullet under "Where the checks run" (BUILD.md:1108),
  which also still says that every call of the module answers `Unsupported` (point 41); section
  3.1's `ipc` paragraph, which names the cgroup scope among the module's Linux forms (:1370);
  LINUX.md section 5's `Jobs` bullet (LINUX.md:189-192), and for a cancel its Supervision
  bullet's "is not reached" (:155) and the record above "What outlives a supervised child in a
  crash is the cgroup scope's"; and the job half of the record above "On Linux, the ipc sockets
  and token files live under XDG_RUNTIME_DIR, and a job is a session until the cgroup scope". The
  code is WP10's: the walk, the subreaper and the reaper in `eileen-supervisor`'s `ipc/linux/`
  and `ipc/jobs.rs` under D86 (DECISIONS.md:886; BUILD.md:1370 leaves the module's Linux forms
  to WP10), as #463's were; the kill in its `linux.rs` by an amendment to WP0's crate, as #106's
  was; and one call at `eileen run`'s start in `eileen-runtime`, which is WP2's
  (`crates/eileen-runtime/Cargo.toml:13`).
- Needs:
  - A Linux job is the session its child leads (LINUX.md:188), and `Peer::facts` compares
    sessions alone (`crates/eileen-supervisor/src/ipc/linux/callers.rs:112-127`, through
    `Leader::holds_session`, `ipc/jobs.rs:44-73`), so a process that calls `setsid` is in no
    job: `tests::jobs::linux::a_grandchild_is_in_its_job_until_it_leaves_the_session` asserts it
    (`crates/eileen-supervisor/src/tests/jobs/linux.rs:60-88`), all at 4f858ed0, before
    `wp10/jobs-by-parents-walk` (choice 5).
  - Point 44 (#687) measured that the claude CLI 2.1.353 starts each Bash command in a session of
    its own. So every command a worker runs passes the "outside every Eileen job" check of the
    session role and of the state, control, `say` and `handoff` endpoints (BUILD.md:1097-1098)
    from its start, and a cancel, which kills the CLI's process group
    (`crates/eileen-supervisor/src/linux.rs:156-180` at 4f858ed0), leaves it running.
  - The cgroup scope does not hold a process that moves itself: under systemd the cgroups a move
    needs belong to the user (LINUX.md:192).
  - macOS has the same process model and no Job Objects. The owner's #734
    (`origin/wp13/supervisor-jobs`, 8287bc41) places a caller by its proven parents
    (`crates/eileen-supervisor/src/ipc/macos/lineage.rs:1-35` there), where leaving a session or
    a group changes nothing (`tests/jobs/macos.rs:132-169` there), and #737 made macOS 15.4 the
    floor so that a link can be proven (MACOS.md:16-19).
  - #775 (`wp10/run-callers-table`) pins the gap over the run's three servers as rows (c) and (d)
    of its table (`crates/eileen-shell-linux/tests/it/run_callers.rs:21-26` and :114-123, as at
    its 4a2d97c6).
- Choices, each with what it costs:
  1. **What a Linux job is.**
     - (i) Lineage: a process is in the job of the first registered leader that its chain of
       proven parents reaches.
       - The walk starts at the peer, pinned as its `/proc/<pid>` folder by `Peer::open`
         (callers.rs:44-64). At each process it reads the parent's id, field 4 of `stat`, one
         field more for the parser that reads fields 6 and 22 after the last `)`
         (`ipc/linux/stat.rs:30-50`), opens the parent's folder and steps up. It stops at a
         registered leader whose entry's pidfd shows it unreaped (`waitid` with `WNOWAIT`,
         jobs.rs:66-72): in that leader's job. At the core itself, it has found a child of the run
         that no registry holds, or not yet: unknown, and refused, as macOS answers it
         (lineage.rs:147-150 there). At PID 1, a parent id of 0, or a process that started before
         the core (field 22 against the core's own), it answers outside, since everything a job
         holds started after the core. After 256 links, #734's bound (lineage.rs:59-61 there), or
         at a link it cannot prove, it answers unknown. An unknown is an error of `facts`, which
         every caller check refuses (`crates/eileen-runtime/src/loopback/server.rs:467-485`).
       - A link is proven when, with the parent's folder open, the child's `stat` read again
         still names that parent, and the parent started no later than the child by the start
         ticks of field 22. The kernel gives a process a new parent when its parent exits, before
         that parent is a zombie (`exit_notify` calls `forget_original_parent` before it sets
         `EXIT_ZOMBIE`, `kernel/exit.c:736-741` at v6.8), so a parent that a child still names
         had not exited when its folder was opened, and the folder is that process.
       - `setsid` and `setpgid` change no parent, so point 44's Bash commands stay in their
         worker's job.
       - An orphan goes to a live thread of its parent's process, else to the nearest ancestor
         that set itself as a child subreaper, else to PID 1 (`find_new_reaper`,
         `kernel/exit.c:616-656` at v6.8; prctl(2), `PR_SET_CHILD_SUBREAPER`). Without a
         subreaper, an orphan of a job would be the child of the user's service manager, older
         than the core, and so outside: any `cmd &` left by a command that ends, or a double fork,
         would leave the job by the walk. So the core is the subreaper (choice 2), and an orphan
         of any job becomes the core's child that no registry holds: unknown, as on macOS, where
         an orphan is unknown by its parent's version (lineage.rs:17-18 and :22-27 there).
       - Measured on this WSL2 machine (kernel 6.18) on 2026-12-22, with a scratch Perl script
         that calls `prctl`, `pidfd_open` and `waitid` by their syscall numbers: with the
         subreaper set, a grandchild that called `setsid` and whose parent then exited had the
         subreaper for its parent, a session of its own, and was listed in the subreaper's
         `/proc/<pid>/task/*/children`; without it, its parent was WSL's `Relay(57)`. An orphan
         that had exited was the subreaper's zombie, and `waitid(P_PIDFD, WEXITED)` on a
         `pidfd_open` of it reaped it with its exit status.
       - Cost: each link reads a few `/proc` files (the parent's folder opened, its `stat`, and
         the child's `stat` again). A worker's command itself is two links below its leader (the
         command, the Bash tool's shell, the CLI; point 44), and what the command starts sits
         deeper (a build or a test run, `npm run` to `sh` to `node`), each process a possible
         caller, down to the 256-link bound, which is what bounds the walk. A hook's caller is
         the leader itself (point 44: the CLI posts every hook from its own process), a shim is
         one link below it, and an outside caller stops at its first ancestor older than the
         core. The code pull request measures the walk at those depths and at the bound. The
         loopback check already runs on a blocking task within `read_within`
         (loopback/server.rs:470-475), which bounds the caller's wait, not the task, which runs
         on to its end.
     - (ii) The cgroup scope's membership. Cost: a process of the user can write itself into a
       scope and out of one (LINUX.md:192), so membership proves neither in nor out, and the scope
       keeps only the kill, the memory limit and the CPU weight, which it keeps under (i) too.
     - (iii) The session, as now. Cost: point 44 stays whole. Every Bash command passes the
       endpoints' check, and rows (c) and (d) stay apart from MACOS.md section 6's table
       (MACOS.md:282-287).
     - Recommended: (i).
  2. **Where the subreaper is set.** It is an attribute of the whole process, which a child does
     not inherit and `execve` keeps (prctl(2)). rustix 1.1.6 has it as the safe
     `set_child_subreaper` and `child_subreaper` (`src/process/prctl.rs:866` and :849), under
     the `process` feature that `eileen-supervisor` already enables
     (`crates/eileen-supervisor/Cargo.toml:39`).
     - (a) Once, at `eileen run`'s start, before its first child: one call of
       `eileen-supervisor`'s Linux code beside `Jobs::new()`
       (`crates/eileen-runtime/src/cli/run.rs:131`, before `wire` starts any child at :140), a
       line WP2 adds; and in each test that asks for it, under nextest, which runs each test in a
       process of its own and which `cargo xtask` runs every test through
       (`xtask/src/cargo_run.rs:91-97` and :181-186). `facts` reads the setting, and where it is
       not set answers unknown in place of outside, since an orphan of a job cannot then be told
       from a process outside the run: a missing call fails closed.
     - (b) In `Jobs::new`, or at the first `spawn`. Cost: every process that makes a registry
       becomes a subreaper, each supervisor test among them, and keeps its helpers' orphans as
       zombies unless it also runs a reaper: the grandchild that leaves its session in
       `a_grandchild_is_in_its_job_until_it_leaves_the_session` (tests/jobs/linux.rs:60-88), for
       one.
     - (c) Not at all. Cost: an orphan of a job reads as outside (choice 1).
     - Recommended: (a).
  3. **Reaping what the core adopts.** An adopted orphan is the core's child, and once it exits
     the core's zombie, holding its process id until it is reaped. tokio reaps only the children
     it spawned, each by its id (tokio 1.53.3's `process/unix/reap.rs:89` and `orphan.rs:118`),
     and the supervisor only its own. The thread name `supervisor.reap` is taken by the guard's
     reaper (`crates/eileen-supervisor/src/detached.rs:81`).
     - (a) A task, `supervisor.orphans`, started with the subreaper. On each `SIGCHLD` (tokio's
       `signal` feature, in the workspace's tokio, `Cargo.toml:68`) and on a slow tick, it lists
       the core's children from `/proc/self/task/*/children`, every thread's, since an orphan goes
       to any live thread of the subreaper; where that file is missing, from a scan of `/proc` for
       a parent id equal to the core's. For each it opens a pidfd (`pidfd_open`, rustix's
       `src/process/pidfd.rs:29`) and waits for it with `waitid(P_PIDFD, WEXITED | WNOHANG)`
       (`src/process/wait.rs:398-399` and :488), by pidfd and never by PID or group, as the
       supervisor waits (LINUX.md:154), unless the supervisor spawned it (the set below) or it is
       in the core's own session.
       - The skip set is every child the supervisor spawned, not the registry's entries, since
         two kinds of supervised child are the core's and in no registry. One is spawned with no
         registry: `ChildSpec::new` defaults to `jobs: None`
         (`crates/eileen-supervisor/src/child.rs:162`), and the harness's git calls run that way
         in the core (`crates/eileen-harness/src/git.rs:401-404`). The other is a registered
         child whose `Child` dropped: its entry leaves at once (`ipc/jobs.rs:178-189`,
         child.rs:394-398), and tokio puts the child in its orphan queue and reaps it later by
         its id (tokio 1.53.3's `src/process/unix/pidfd_reaper.rs:203-209`). Both lead a session
         of their own (linux.rs:3-5), so the session test skips neither. Reaping one would take
         its exit status from the harness's wait, which would get `ECHILD`, or from tokio's
         later `waitpid`, which would get `ECHILD` or, once the id is reused, reap another child
         of the core: the reused-id hazard LINUX.md:154 rules out.
       - So `eileen-supervisor`'s Linux code keeps one set for the process, `Supervised`: each
         child it forks, by its pid and a pidfd of it. The fork thread (linux.rs:3-4 and :68-95)
         takes the set's lock before `wrap.spawn()` and lets it go only once the child is in, and
         the reaper takes that lock around each check and wait, so it never meets a supervised
         child that the set does not hold. An entry leaves only once its child is reaped, by the
         supervisor or by tokio, its wait or its orphan queue: under the lock the reaper drops
         each entry whose pidfd answers `ECHILD` to `waitid(P_PIDFD, WEXITED | WNOHANG |
         WNOWAIT)`, which happens only after that reap. Dropping a `Child` leaves its entry in,
         so the window from the drop to tokio's reap is closed, and no caller has to pass a
         registry: the harness's git calls need no change.
       - For each listed pid the reaper opens its pidfd first and reads the set after, and it
         reaps only when no entry with that pid is unreaped. An unreaped entry's pid names its
         child and no other process, so the pidfd opened is that child, and the reaper skips it.
         An entry that answers `ECHILD` is stale, and the listed process is not the supervisor's,
         since a supervised child holding that pid would have an unreaped entry of its own.
       - A child that some library in the core forks for itself, outside the supervisor, stays
         in the core's session unless it calls `setsid`, and so does the guard, which leads only a
         process group (`process_group(0)`, detached.rs:88), so the reaper skips both. Eileen's
         own code starts no child but through the supervisor (`clippy.toml:18-19`), and every
         orphan of a job is in a job's session or one of its own, since every job's leader leads
         a session of its own (linux.rs:3-5) and no call joins an existing session.
       - The children file lists children reliably only while they are stopped, and a child that
         exits while it is read can hide others (proc_tid_children(5)), so a listing can miss
         one, and a later listing, at the next `SIGCHLD` or tick, finds it. Its kernel option is
         set here (`CONFIG_PROC_CHILDREN=y` in `/proc/config.gz`) and on Ubuntu's kernels
         [inferred]; the scan of `/proc` serves where it is not.
       - Cost: one listing per `SIGCHLD`, and a pidfd and a `waitid` per adopted child.
     - (b) `waitid(P_ALL, WEXITED | WNOHANG | WNOWAIT)` to peek, then reap what is not held.
       Cost: a peek answers one zombie, the kernel's choice, so a child of tokio's or the
       supervisor's that has exited and is not yet reaped hides every adopted zombie behind it.
     - (c) No reaper. Cost: each adopted orphan that exits stays a zombie, holding its process id
       and counting toward the user's process limits [inferred], until the run ends.
     - Recommended: (a).
  4. **Ending what a job leaves when its leader is killed.** Point 44's first consequence: the
     supervisor kills the CLI's process group (linux.rs:156-180 at 4f858ed0), so a command that
     runs at a cancel runs on with its children, and what a command left in the background
     outlives the session.
     - (a) Stop, then kill, the tree below the leader before the group's kill. The supervisor
       walks down from the leader: it takes a pidfd of each process, stops it with
       `pidfd_send_signal(SIGSTOP)` (rustix's `src/process/pidfd.rs:41`), which no process can
       catch, and reads its children once its `stat` shows it stopped (field 3, `T`), within a
       bound, reading them again once those are stopped too, since the file is reliable only for
       stopped children (proc_tid_children(5)). Then it kills each process it stopped through its
       pidfd, the deepest first, and the leader's group as now. A stopped process forks no more,
       so nothing a running command starts during the kill escapes it. Deepest first, so that no
       kill leaves a stopped process group orphaned, which the kernel would wake with `SIGHUP`
       and `SIGCONT` (`kill_orphaned_pgrp`, `kernel/exit.c:679` at v6.8). What the kills orphan
       comes to the core, whose reaper (choice 3) reaps it.
       - What it cannot reach: a process whose parent exited while the job ran, which is already
         the core's and below no process of the job (a double fork, a `cmd &` that a finished
         command left, `setsid -f`, `nohup`). A command that double-forks is in the job's tree
         only while the middle process lives, and once that exits the kernel gives the
         grandchild to the nearest subreaper, the core, not to the job. So at the run's stop the
         reaper also ends the tree of every child the core adopted, all of them some job's
         leftovers, since the core adopts only what descends from its own children.
       - What it closes of point 44 before the scope: a cancel ends the command that runs and
         everything below it, and what a finished command left behind ends when the run stops,
         no longer after it. A crash of the core still leaves both to the user's service manager
         (the record "What outlives a supervised child in a crash is the cgroup scope's").
         BUILD.md 4.7's invariant 8, "killed children leave no descendants" (BUILD.md:3892), then
         holds on Linux for what is below a leader at its kill.
       - Cost: a walk and a bounded wait per level at each cancel. A process the user cannot
         signal (set-user-ID) is not stopped, and one in uninterruptible sleep stops only when it
         wakes, so the bound lets the kill go ahead without it.
     - (b) After the group's kill, end the tree of each child the core adopts at that moment, as
       a Job Object's kill-on-close would. Cost: an adopted process carries no mark of whose it
       was, so the moment is the only tie, and with two jobs ending together, or another job's
       command ending then, it ends another job's process; each kill orphans the next level, so
       the cascade races every fork below it.
     - (c) End every orphan as the core adopts it. Cost: a worker's background process (a server
       it starts with `&` and then queries) would end with the command that started it, where
       Windows keeps it until the job ends (BUILD.md:1107); and the kernel tells a new parent of
       an adoption only when the orphan is already a zombie (`reparent_leader`,
       `kernel/exit.c:670-677` at v6.8), so the core finds the others only by listing.
     - (d) Nothing before the scope. Cost: point 44's first consequence stays whole.
     - Recommended: (a), with the ends at the run's stop.
     - Built ahead of the rest: `wp10/supervisor-tree-kill` (#792, merged; Status, above) brings
       (a)'s kill without the ends at the run's stop, which need choice 3's reaper, and without
       the `Supervised` set of choice 5's item 3, which only that reaper reads. The set and the
       reaper came with #801; the ends at the run's stop are not built.
  5. **The order of the pieces and their tests.**
     1. The owner answers choices 1 to 4.
     2. WP10, a feature under D86, under about 500 lines of logic: the walk in `ipc/linux/` (a
        `lineage` module beside `callers.rs`, field 4 in `stat.rs` with the `linux_proc_stat`
        target's invariants), `facts` by the walk, the subreaper call and the reaper, which
        merges only once 3's `Supervised` set is on `main`. Its tests mirror #734's
        (`tests/jobs/macos.rs:91-207` there) against real processes, this test binary run again:
        a child in its own job alone (:91-119); a descendant that leaves its session still in
        its job, and one whose parent exited unknown (:132-169); what a reaped leader left
        behind unknown (:171-193); and a child that exits at once still leading its job until it
        is reaped (:195-207). Linux adds an adopted orphan reaped with no child of the
        supervisor's taken, and a supervised child whose `Child` dropped and one spawned with
        `jobs: None`, each reaped by tokio or the supervisor, never by the orphan reaper.
        `a_grandchild_is_in_its_job_until_it_leaves_the_session` (tests/jobs/linux.rs:60-88)
        becomes the second of these.
     3. WP10, an amendment to WP0's `eileen-supervisor` as #106 was, in `linux.rs`: choice 3's
        `Supervised` set, joined on the fork thread, with a test that every child forked is in
        it until it is reaped, a dropped one included; and choice 4's kill, with a test that a
        cancel ends a command running below the leader in a session of its own, and its child,
        which #792 has brought already.
     4. WP2: the call at the run's start (choice 2), in its own pull request or by amendment.
     5. `wp10/run-callers-table`'s rows flip with 2: (c) from closed, welcome and 403 to closed,
        closed and 403, as MACOS.md:287 has an unknown caller; and (d) from closed, welcome and
        403 to welcome, closed and 2xx, as row (a) reads (run_callers.rs:114-123).
     6. The owner's amendment of BUILD.md sections 2.12 and 3.1 that says this for Linux, beside
        point 41's text; LINUX.md section 5 follows by WP10.
     - Recommended: this order. The code of 2 can be drafted before the answer, since #734 builds
       the same design for macOS.
     - Built ahead of the answer: `wp10/jobs-by-parents-walk` (#801), on
       `wp10/supervisor-tree-kill`, has 2's walk, `facts` by it, the subreaper call and 5's rows,
       without the reaper. Where it goes further than choice 1's text, the core's own process is
       outside whatever the setting, a parent is opened whosever process it is, and a caller in a
       PID namespace below the core's that its chain places in no job is unknown, not outside. It
       goes to `main` with the branch below, 3's set, the reaper and 4's call, merged into it:
       without them `eileen run` would refuse every caller from outside its jobs.
     - Built on that branch: `wp10/run-adopts-orphans` (#818), with 3's set, 2's reaper and 4's call
       in one pull request, since none is of use alone. Where it differs from choice 3's text or
       goes further: the reaper holds the set's lock for the check alone and not for the wait, which
       is safe since the wait is by a pidfd opened before the check, and so reaches no process but
       the one checked; the sweep runs on the blocking pool, since it can wait for a fork that is
       under way; two sweeps are 20 ms apart, so children that exit without end cannot keep it
       running; the slow tick is 5 s; and `adopt_orphans` answers an error outside a runtime, before
       it sets anything.
- Decision (recommended, for the owner's yes or no): On Linux a caller's job is the job of the
  first registered leader that its chain of proven parents reaches, as on macOS (1 (i)). The core
  is the subreaper of what it starts from `eileen run`'s start, set only there and in the tests
  that ask (2 (a)). A task reaps what the core adopts by pidfd, never a child the supervisor
  spawned, which a set holds from before its fork until tokio or the supervisor reaps it, a
  dropped child and one in no registry included, nor one in the core's own session (3 (a)). A
  cancel stops and kills the tree below the leader, and the run's stop ends what the core adopted
  (4 (a)). The pieces come in the order of 5. The kill stays the leader's process group with that
  walk, and the cgroup scope stays planned for what a crash leaves, the memory limit and the CPU
  weight. S1-L's Claude job does not wait for the scope.
- Why: Point 44 makes the session rule wrong for every Bash command, not only for a process that
  leaves on purpose, and the scope cannot hold a process that moves itself (LINUX.md:192). A
  process cannot change its parent but by that parent's exit, and with the core as subreaper
  that exit hands it to the core, where it is unknown and refused, never outside. The owner chose
  the same rule for macOS, so both Unix OSes would give MACOS.md section 6's table the same
  answers. The subreaper that the walk needs also hands the core what a cancel leaves, which is
  why choice 4 can close most of point 44's first consequence before the scope.
- Consequences: The session rule, by which a worker's Bash commands are outside its job, stood on
  `main` until #801 merged `wp10/jobs-by-parents-walk` and `wp10/run-adopts-orphans`, with which
  rows (c) and (d) flip. A cancel ends the command that runs since `wp10/supervisor-tree-kill`
  (choice 4). A child the core spawned that is not yet in the registry is unknown for that moment,
  as on macOS (lineage.rs:147-148 there). A member that a leader leaves behind is unknown from the
  leader's exit, where the session rule kept it in the job until the leader was reaped
  (jobs.rs:60-72): it fails closed. The guard, the one child outside every job (detached.rs:1-2),
  is the core's child in no registry and so unknown, which changes nothing, since it reaches the
  core only over its own local socket (BUILD.md:333) and no caller check reads that. A process
  started through the user's service manager or D-Bus activation stays outside, as LINUX.md:190
  says now and as on Windows through the shell, WMI or the Task Scheduler (BUILD.md:1107), so
  BUILD.md section 7's open risk stays open until v0.2's sandbox. When the scope comes it keeps
  the kill on a crash, the memory limit with `memory_limit_hit` and the CPU weight, and no caller
  check reads it: LINUX.md:191's `in_any_job` by scope goes.
- Source: point 44 (#687) and its measurement under Measured, and not yet verified; #775's
  `run_callers.rs`, read at 4a2d97c6; on `main` at dd08ab9a, `crates/eileen-supervisor/src/`'s
  `ipc/jobs.rs`, `ipc/linux/callers.rs`, `ipc/linux/stat.rs`, `linux.rs`, `detached.rs` and
  `tests/jobs/linux.rs`, `crates/eileen-supervisor/Cargo.toml`, `crates/eileen-runtime/src/`'s
  `cli/run.rs` and `loopback/server.rs`, `xtask/src/cargo_run.rs` and `clippy.toml`; #734's
  `ipc/macos/lineage.rs` and `tests/jobs/macos.rs` on `origin/wp13/supervisor-jobs` at
  8287bc41; rustix 1.1.6's `src/process/prctl.rs`, `pidfd.rs` and `wait.rs` and tokio 1.53.3's
  `src/process/unix/`, read in the registry's sources; Linux v6.8's `kernel/exit.c`; prctl(2),
  proc_tid_children(5), proc_pid_stat(5), pidfd_open(2), pidfd_send_signal(2) and waitid(2),
  read on 2026-12-22; the measurement above; BUILD.md sections 2.12, 3.1 and 4.7; LINUX.md
  section 5; MACOS.md sections 1 and 6; D86.

## Owner direction to record

A proposed entry for [OWNER-DIRECTION.md](../OWNER-DIRECTION.md), under its `## 2026-10-21`
heading. The owner gave this direction on 2026-10-21 outside the repository, and that file does
not hold it yet. Only the owner adds entries there.

> - **Linux in the plan, Ubuntu first.** The plan supports Linux as well as Windows, starting with
>   Ubuntu. Ayham works on the Ubuntu side and tests Eileen there, with free rein in how, as long
>   as the work respects BUILD.md's foundation and what is already built.

Once it is there, the first record above cites it as its source.

## Measured, and not yet verified

Measured so far, each where it is recorded:

- The Linux lane on `main` at daf8e13, under WSL2: every lane passes, 165 of 165 tests (LINUX.md
  sections 1 and 11). On `main` at db428f3, after #26 to #28: every lane passes, 229 of 229; at 39e389e, after #30, 231 of 231.
- #32's head, e5e83a3: every lane passes with 243 of 243 tests.
- The D-Bus pull requests #35 to #53, at each of their 19 heads on `main` at a5dfa2f: every lane
  passes, from 251 to 378 tests up the shell chain and 291 to 365 up the apps chain.
- `main` at 8734897, with every L1 D-Bus backend merged: every lane passes, 473 of 473 tests.
- `main` at 7fc7518, after the follow-ups #55 to #57: every lane passes, 489 of 489 tests.
- `main` at 5a4b11b, with the base crates, the bridge and the trait implementations: every job of
  CI run 40238334151 passes (2026-10-25), `logic-linux` with 948 of 948 tests on the
  `ubuntu-24.04` image, version 20261012.334.1.
- `main` at a84c198, after #117: every job of CI run 40414356056 passes (2026-10-26),
  `logic-linux` with 1057 of 1057 tests and the 4 `linux_session` tests skipped, on the
  `ubuntu-24.04` image, version 20261012.334.1.
- `main` at 7f493bf, after #124: every job of CI run 40564307456 passes (2026-10-27),
  `logic-linux` with 1078 of 1078 tests and the 9 `linux_session` tests skipped, on the
  `ubuntu-24.04` image, version 20261012.334.1.
- `main` at 18f71fd, after WP0 to WP4's 57 commits: CI run 42405160476 (2026-11-07) ran
  `logic-linux` on the `ubuntu-26.04` image, version 20261101.186.1: 1807 of 1807 tests passed,
  and the ci profile skipped 10, the 9 `linux_session` tests among them. `main`'s last run of
  2026-11-02 (41401194602 at 7209390) still ran on `ubuntu-24.04`. Its `windows-test` failed one
  test, WP1's `eileen-core::it::job_model::the_registry_agrees_with_the_reference_model`.
- `main` at ad0201d, 22 merges after 18f71fd, #191 and #211 among them: CI run 49039219751
  (2026-12-12) ran `logic-linux` on the `ubuntu-26.04` image, version 20261129.15.1: 1912 of
  1912 tests passed, 520 of them the `-linux` crates' (241 in `eileen-shell-linux`, 156 in
  `eileen-apps-linux`, 66 in `eileen-dbus-linux`, 32 in `eileen-audio-linux` and 25 in
  `eileen-desktop-linux`), and the ci profile skipped 10, the 9 `linux_session` tests among
  them. Every job of that run passed, `windows-test` included.
- `main` at 973a0b2, after WP10's merges of 2026-12-17: CI run 50107321285 ran `logic-linux` on
  the `ubuntu-26.04` image, version 20261129.15.1: 3262 of 3262 tests passed, 986 of them the
  `-linux` crates' (513 in `eileen-shell-linux`, 297 in `eileen-apps-linux`, 100 in
  `eileen-dbus-linux`, 49 in `eileen-audio-linux` and 27 in `eileen-desktop-linux`) and 92
  `eileen-supervisor`'s, and the ci profile skipped 96. Every job that ran passed (`mesh` was
  skipped, since nothing under `mesh/` changed), `windows-test` and `logic-macos` included. At
  8be9778, before the last five of the day, run 50085637689 had passed 3207 of 3207, 931 of them
  the `-linux` crates'.
- #83's `session` job, on the hosted `ubuntu-26.04` runner: its four session tests pass against
  the real services in the headless session, at e24cb4a and at its last head 8aca526 (run
  40404308881 of 2026-10-26, on the `ubuntu-26.04` image, version 20261012.163.1: Ubuntu 26.04.1
  with systemd 259.5, which the job's package install moves to 259.9), in about 2 minutes with
  the Linux build cache restored. A run at 1ca07be failed after 34 minutes because
  WirePlumber started before PipeWire's sockets.
- #91's lane runs 40406035648 at 2d7d033 and 40414700997 at 54f9f5f, on `ubuntu-26.04`: nine
  `linux_session` tests pass. Its first run at 43b8fc8 failed the three notification tests:
  notification-daemon aborted on a GTK icon load because bwrap refused to start with a
  capability.
- The desktop lane's scheduled runs on `main`: run 40479985013 at 71b8dad (2026-10-27) was
  cancelled at the job's 30 minutes while apt downloaded the session's packages at 45 to 50 kB/s
  (#121). Run 40668602200 at 7f493bf (2026-10-28), the first to pass, missed the package cache,
  installed from the mirror, saved the key, and passed 520 of 520 integration tests and 9 of 9
  `linux_session` tests in about 2.5 minutes. Every scheduled run since has passed but one: run
  42210445439 at 7209390 (2026-11-06), the first on image 20261101.186.1, missed the cache and
  ended at the install step's 10 minutes, and run 42364908679 (2026-11-07) installed from the
  mirror and saved that image's key. At 18f71fd, runs 42472734272 (2026-11-08), 42614231101
  (2026-11-09) and 42809906168 (2026-11-10) restored the packages from the cache and passed 520 of
  520 integration tests and 9 of 9 `linux_session` tests; the last took 4.5 minutes, with no build
  cache found. Every scheduled run on `main` from 2026-11-11 to 2026-12-12 passed, 31 runs (none
  ran on 2026-12-02): 20 at 18f71fd, 10 at 5965325 and run 49012799674 at fff61ab (2026-12-12),
  which restored the packages from the cache key of image 20261129.15.1 and passed 520 of 520
  integration tests and 9 of 9 `linux_session` tests in about 4 minutes; its rust-cache step still
  found no build cache. The five scheduled runs from 2026-12-13 to 2026-12-17 passed too:
  49146755202 at e7a1983, 49379210502, 49677215579 and 49824651398 at 67fd816, and 50031964503 at
  396ebbd, the first with WP10's conformance suites on `main`, which passed 763 of 763 of the
  `-linux` crates' tests in its session and 56 of 56 `linux_session` tests on image 20261129.15.1
  (Ubuntu 26.04.1, kernel 7.0.0-1020-azure); its rust-cache step found no build cache either.
- #121's runs on `wp10/desktop-lane-apt` at 3ca7c67: a cold install from the mirror took 59 s
  and 63 s, and a warm one from the cache, with no download, 42 s (run 40526956903); one manual
  run on a slow mirror ended at the install step's 10 minutes (40524629042).
- Whether the desktop lane's runner has a systemd user manager on its own bus, at
  `/run/user/<uid>/bus`: `wp10/session-user-manager`'s stage judges the `Apps` suite's four cases
  that start an app against it, and each test writes the branch it took (the manager's systemd
  version, or which of the bus and the manager on it the runner lacks) and its verdict to the
  run's step summary, which a passing run keeps, since the `linux-session` profile shows no output
  of a test that passes. Under WSL2 (Ubuntu 24.04, systemd not running) each line says "no user
  bus: /run/user/1000/bus is not there", and the four are unchecked from their first step. The
  hosted `ubuntu-26.04` runner's answer, the four verdicts and the pid step's against a real unit
  are for its pull request's `Linux desktop` run to measure, read in that run's step summary
  [inferred: that the runner has a user manager, since the lane's login is in
  `/user.slice/user-1001.slice/session-<n>.scope` (the summary of `main`'s run 50271827834), for
  which `pam_systemd` starts `user@1001.service`. Whether that manager has a bus at
  `/run/user/1001/bus` the run alone settles: the lane installs `gnome-keyring` and
  `xdg-desktop-portal`, which depend on `default-dbus-session-bus | dbus-session-bus`, and that
  run's install adds no package that provides one, so some provider is preinstalled, but it may
  be `dbus-user-session`, which gives that bus, or `dbus-x11`, which does not].
- #106 at a9a3536, under WSL2 (Ubuntu 24.04): the six supervisor process tests pass 30 of 30 runs
  with `--stress-count 30`, and a mutation that forks off the fork thread fails 30 of 30.
- #105, under WSL2: before the fix the kernel showed `eileen-guard-wo` for the thread
  `eileen-guard-worker`.
- #92 at 5a642af and 2c4385e, under WSL2 with a real pty and IXON on: before the fix the core
  stopped at 20 warnings after Ctrl-S, and with 5,000 warnings queued never exited until Ctrl-Q;
  after it, warnings kept returning and the exit took 1.25 s. The console's 4,096-line buffer
  costs 244 to 316 KiB resident at start, where tracing-appender's default 128,000 lines cost
  4,084 to 4,136 KiB.
- #114: `cargo deny --frozen check` on 5a4b11b, with the advisory database of 2026-10-26, failed
  its advisories step on exactly the four `zstd` advisories; at edf4515, with the ignores, every
  step passed (cargo-deny 0.20.2).
- This WSL2 machine's `/proc/self/limits` reads "Max realtime timeout unlimited unlimited", and
  Ubuntu 24.04's systemd leaves `DefaultLimitRTTIME` unset (#80).
- Pull request #26's head, 132c11b: every lane passes under WSL2 with 229 of 229 tests, and every
  job of CI run 39700538734 passes on the hosted runners (the pull request's Evidence).
- #307, under WSL2 (Ubuntu 24.04 on a Ryzen 5 5600X, no desktop), in a debug build
  with other builds running: `MachineProbe::facts` through the trait, its thread included, the
  first call in each process, read this machine in 0.89 to 1.21 ms over 20 local runs of the
  desktop lane's `linux_session::machine::the_machine_facts_are_read_within_200_ms`. WSL2 lists
  no GPU, power supply or display, so a desktop reads more files. For BUILD.md 6.12 acceptance 1
  the machine facts are now read through the trait, and the desktop lane times them on the
  hosted `ubuntu-26.04` runner, a virtual machine, failing above 200 ms and putting the time in
  the run's summary; the real Ubuntu desktop the item names is still to measure, so the item
  stays partial.
- Under WSL2, in a release build, each live test reads the facts, the load and a memory sample in
  about 5 ms, against BUILD.md section 2.16's 200 ms budget, and the recorded WSL2 fixture matches
  a live reading field for field (the pull request's Evidence). The sampler's live sample matches
  the kernel's figures (LINUX.md section 7).
- Commit headroom under default overcommit, under WSL2 with 16 GB: the 12 GB mapping in the
  overcommit record (LINUX.md section 10).
- The base crates at ca336be: 305 of 305 tests, with clippy and cargo-deny failing; with the three
  patches, every lane passes with 306 of 306 (the findings above).
- The hosted runner: pull request #26's `logic-linux` job asked for `ubuntu-latest` and ran on the
  `ubuntu-24.04` image, version 20261012.334.1 (Ubuntu 24.04.5 LTS), as its log's header says.
- #203 on zbus 6.5.0, under WSL2 (Ubuntu 24.04): the five `-linux` crates' 544 tests pass, the
  526 that passed on 6.1.0, the new bridge test, the six #199 added, ported to zbus 6, and the
  eleven #198 added, which build on zbus 6 unchanged. That keeps acceptance items 1 and 2's
  Linux checks and fakes green on the new zbus. With the lock put back to 6.1.0 in the
  worktree, and the bridge test's two reads of `Connection::unwritten_len` left out, since zbus
  has it only from 6.3, that test failed: the call after a send cut off midway passed its 5 s
  method timeout (`DeadlineExceeded` naming `GetId`), since the bus read it as the rest of the
  torn message.
- For LINUX.md section 5's `ipc` plan, this WSL2 machine (Ubuntu 24.04.4, kernel
  6.18.33.2-microsoft-standard-WSL2, glibc 2.39, `linux-libc-dev` 6.8.0) on 2026-11-10:
  `XDG_RUNTIME_DIR` is `/mnt/wslg/runtime-dir`, a tmpfs of mode 0777; `getconf CLK_TCK` is 100;
  Yama's `ptrace_scope` and `fs.protected_hardlinks` are 1; `/mnt/c` and `/mnt/d` are `9p`
  mounts of `C:\` and `D:\`; the kernel headers define `SO_PEERPIDFD` and
  `INET_DIAG_CGROUP_ID`; an owner can set a file's sticky bit (`chmod 1600`); and
  `/mnt/wslg/distro` is a read-only second mount of the root file system (`8:64`, root `/`,
  the same as `/`), where `/mnt/wslg/distro/home/ayham` has the device and inode of
  `/home/ayham`; `user@1000.service/cgroup.procs` and `app.slice/cgroup.procs` belong to the
  user (`ls -l`), cgroup2 is mounted `nsdelegate`, and `pid_max` is 4194304.
- For `wp10/recent-thumbnail`, on this WSL2 machine on 2026-12-17: `GLib` 2.80.0's own check
  (`gio info -a 'thumbnail::*'` with `XDG_CACHE_HOME` on a scratch cache) finds thumbnails
  written as the crate's tests write them, one in each size folder for a file `beach #1.jpg`,
  at the names the crate's MD5 and URI give (`.../beach%20%231.jpg`,
  `47c37ec125b1749cc795eefc12ec987c.png` for that tree), and calls each valid; after `touch`
  moves the file's modification time by one second it calls them invalid, as the crate does.
  `gio info`'s `uri` of files with each of ASCII's reserved and unreserved marks in their names
  gave `recent::uri`'s test vectors.
- For `wp10/audio-server-proposal`, on this WSL2 machine (WSLg 1.0.73.2) on 2026-12-18: WSLg's
  audio server is PulseAudio itself, not `pipewire-pulse`, so this measures the protocol, not
  Ubuntu's server, which is to measure on 26.04. A scratch client of about 80 lines, in Node on
  the socket alone, sent `AUTH` at protocol version 35 with a cookie of 256 zero bytes (no cookie
  file read), `SET_CLIENT_NAME`, `GET_SERVER_INFO`, the sink, source and source output lists, and
  `SUBSCRIBE` for sinks, sources, source outputs and the server. At `/mnt/wslg/PulseServer`, the
  socket `PULSE_SERVER` names, each had its reply: version 35, with no shared memory offered or
  given; the server `pulseaudio` `17.0-25-gc3305`; default sink `RDPSink` and default source
  `RDPSource`; the sink's monitor `RDPSink.monitor`, listed among the sources with
  `device.class` `monitor`; neither device has `device.form_factor` or `device.bus` (their
  `device.class` is `abstract`); no source output. At `$XDG_RUNTIME_DIR/pulse/native`
  (`/mnt/wslg/runtime-dir/pulse/native`) the same `AUTH` had error 1, access denied.
- For `wp10/measure-cli-mcp-session`, on this WSL2 machine (Ubuntu 24.04.4, kernel
  6.18.33.2-microsoft-standard-WSL2) on 2026-12-20: the claude CLI starts each stdio MCP server
  its config names as its own child, in its own process group and session, so a shim it starts
  is in its session's job (LINUX.md section 5, the `Jobs` registry). The CLI was 2.1.353
  (`--version`), the desktop app's managed copy, a native executable, run by its full path
  (`~/.claude/remote/ccd-cli/2.1.353-c6b40d24e5f2`), since this machine has no other (point
  31). Each run gave it a scratch `CLAUDE_CONFIG_DIR` and `HOME` under the worktree's
  `target/scratch/`, a dummy `ANTHROPIC_API_KEY`, `ANTHROPIC_BASE_URL` at
  `http://127.0.0.1:9`, `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1`,
  `DISABLE_AUTOUPDATER=1`, and `MARKER`, `EILEEN_SHIM_TOKEN` and `EILEEN_CORE_PID` with
  dummy values, inside a network namespace of its own whose loopback was down (`unshare --user
  --map-current-user --net`, util-linux 2.39.3). So it had no sign-in but the dummy key (its
  `init` message gave `apiKeySource` `ANTHROPIC_API_KEY`), its settings and cache went to the
  scratch folders, and it sent no model request: each attempt failed at once, the CLI reported
  `api_retry`, and each run ended after 15 s with `SIGTERM` to the CLI's process group. As
  `eileen-supervisor` starts a `ClaudeSession` child (#106), `setsid` made the CLI lead a
  session of its own (one number for its PID, process group and session), and it ran `claude
  -p --output-format stream-json --verbose --setting-sources "" --strict-mcp-config
  --mcp-config <file> --no-session-persistence probe`, with `--tools ""` before
  `--no-session-persistence` for a brain's flags and the default tools for a worker's. These
  are a subset of `argv`'s (`session.rs`): its output, MCP config and session-persistence
  flags, and the brain's `--tools ""`. Left out were `--input-format stream-json` (a positional
  prompt took its place), `--include-partial-messages`, `--include-hook-events`, `--model`,
  `--system-prompt` or `--append-system-prompt`, `--settings` (which carries the `http`
  hooks), a worker's `--tools` list, `--allowedTools`, `--disallowedTools`,
  `--permission-mode`, `--permission-prompt-tool`, `--plugin-dir` and `--no-chrome`. The file
  named one stdio server, `eileen`, a `/bin/sh` script, with the `env` the harness
  writes (`EILEEN_SHIM_TOKEN` and `EILEEN_CORE_PID` as `${...}`; `session.rs`,
  `mcp_config`) and, for the brain, `alwaysLoad`. The script appended one line and exited; in
  a second set of runs it also answered `initialize` and `tools/list`, with no tools, and
  stayed until the end. The line gave its PID, process group and session and its parent's, from
  `/proc/<pid>/stat`; whether `MARKER`, `HOME` and `XDG_RUNTIME_DIR` reached it, with
  `XDG_RUNTIME_DIR`'s path and no other value; whether the two `${...}` values came expanded;
  and how many variables it had. Each flag set ran under three environments with each script,
  twelve runs in all (variables counted as the CLI starts and in the script's `/bin/sh`, dash,
  which adds `PWD` when it is missing):

  | Environment | The CLI's variables | The server's | `XDG_RUNTIME_DIR` at the server |
  |---|---|---|---|
  | The probe shell's, less what section 2.12's worker denylist removes and two vendor sign-in switches | 45 | 54 | `/mnt/wslg/runtime-dir` |
  | `env -i` with `PATH`, `HOME` and `MARKER` | 11 | 23 | absent |
  | A brain's: those of #512's Unix list set here (`USER`, `LOGNAME`, `LANG`, `PATH`) and the session's own variables | 24 | 36 | absent |

  In all twelve the server's parent was the CLI and its process group and session were the
  CLI's, and nothing was left in the session after the group's `SIGTERM`; `MARKER` and `HOME`
  reached it, and both `${...}` values came expanded. The script that exited at once was
  started twice in each run, the CLI's own MCP log saying that it respawns, "pinned legacy", a
  stdio server that closes before `initialize`; the one that answered was started once, the
  CLI's `init` message listed it as `connected`, and it was still in the CLI's session when it
  had listed the tools. A control run, the `env -i` set with a brain's flags and the config
  starting the script through `setsid`, gave each start a session and process group of its own
  (its own PID) under the same parent, so the probe tells a server that left apart. So the CLI
  passes its servers the environment it has, with some variables added (12 more at the server
  under each `env -i` set and 9 under the shell's, of which one may be the `PWD` that dash adds
  where it was missing; names not logged), not a default set: a worker, whose environment
  keeps `XDG_RUNTIME_DIR`, passes it to its shim, which then needs no fallback to
  `/run/user/<euid>` (`wp10/ipc-runtime-dir-fallback`) wherever the core has the variable, while
  a brain under #512's list gives its shim none (point 21). The hooks' connections come from
  the CLI's own process, measured since by `wp10/measure-cli-bash-session` (below), which also
  saw the MCP server in the CLI's session with a worker's argv (without `--effort` and
  `--plugin-dir`) and from an npm install. Not yet verified: with `--effort` and `--plugin-dir`,
  on Ubuntu 26.04, with a native install, with `eileen-shim` in the script's place, and on later
  CLI versions.
- For `wp10/measure-cli-bash-session`, on this WSL2 machine (Ubuntu 24.04.4, kernel
  6.18.33.2-microsoft-standard-WSL2) on 2026-12-21: the claude CLI starts each Bash command's
  shell in a session and process group of its own, so on Linux a worker's commands, and what
  they start, are outside its job from their start (LINUX.md section 5, the `Jobs` registry;
  Findings for other packages, point 44), while it posts every hook from its own process,
  inside its session. The CLI was 2.1.353 (`--version`), installed from npm for this
  measurement alone, not the desktop app's managed copy: `npm install --prefix <scratch>
  --ignore-scripts @anthropic-ai/claude-code@2.1.353`, with a scratch npm cache, fetched the
  package and its platform package `@anthropic-ai/claude-code-linux-x64` 2.1.353, and the
  package's own install script, `install.cjs`, run by hand, hard-linked that package's native
  executable over the package's `bin/claude.exe`, a placeholder shell script until then (point
  31). It ran by its full path, with a scratch `CLAUDE_CONFIG_DIR` and `HOME` under the
  worktree's `target/scratch/`, a dummy `ANTHROPIC_API_KEY`, `ANTHROPIC_BASE_URL` at a fake
  model endpoint on `127.0.0.1`, `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1` and
  `DISABLE_AUTOUPDATER=1`, in a user and network namespace of its own whose one interface was
  its loopback: `unshare --user --map-current-user --keep-caps --net` (util-linux 2.39.3), `ip
  link set lo up`, then `setpriv --inh-caps=-all --ambient-caps=-all`, so neither the CLI nor
  anything it started had a capability (`--keep-caps` alone hands them on as ambient ones, and
  without it `ip` cannot bring the loopback up: "Operation not permitted"). No credential or
  settings file was read, and nothing left the namespace. The fake, a scratch Node script (Node
  26.15.0), answered each `POST /v1/messages` whose `tools` held `Bash` with one `Bash`
  `tool_use` until a `tool_result` had come, and every other one with an `end_turn` text,
  streaming when asked; the model requests, two a run and one where the command still ran when
  the run ended, all streamed and all had `Bash` among their tools. As `eileen-supervisor`
  starts a `ClaudeSession` child, `setsid -w` ran a `/bin/sh` script that recorded its PID,
  process group and session, one number in every run, and exec'd the CLI. Two flag sets: the
  subset `-p probe --output-format stream-json --verbose --setting-sources "" --settings <file>
  --strict-mcp-config --allowedTools Bash`, and a
  worker's `argv` as `session.rs` writes it (`argv`, :347), with the user message on stdin,
  `--model` a full id, `--append-system-prompt`, `--tools Bash`, `--allowedTools Bash`,
  `--disallowedTools Task,Agent,Workflow`, `--permission-mode dontAsk`,
  `--permission-prompt-tool mcp__eileen__approve`, `--no-session-persistence`, `--no-chrome` and
  an `--mcp-config` naming one stdio server, `eileen`, a scratch Node script with one tool,
  `approve`; it left out `--effort`, `--plugin-dir`, `--resume` and `--fork-session`. The
  settings file had `settings`'s shape (`session.rs:454`): an `http` hook for `PreToolUse` and
  `PermissionRequest` (10 s, `onFailure` `block`) and for each of `BUS_HOOKS` (5 s), with
  Eileen's two headers and `allowedEnvVars`, and one more for `PostToolUse`, which Eileen does
  not set, all to a second listener of the fake's on `127.0.0.1`, which allowed the
  `PreToolUse`. Two environments: the probe shell's less what section 2.12's worker denylist
  removes and two vendor sign-in switches, with the git configuration and the session's own
  variables from `env.rs` (`add_off_switches` and `add_session_vars`, with
  `CLAUDE_CODE_DISABLE_BACKGROUND_TASKS=1` among them) with dummy tokens; and `env -i` with
  `PATH` and the two variables the hooks' headers name. The fake's one `Bash` command was
  `sleep 60 </dev/null >/dev/null 2>&1 & /bin/sh <probe> $$ $! <folder>`: the probe wrote
  fields 4 to 6 of `/proc/<pid>/stat` (parent, process group, session) for the command's shell
  (`$$`) and each of its ancestors up to the CLI, and for the sleeper (`$!`). At each
  connection to the hook listener, and again at each request on it, the fake found the client
  socket's inode in the namespace's `/proc/net/tcp` and every process with a `/proc/<pid>/fd`
  link to it, the walk `tcp_client_pid` makes after its sock_diag query
  (`crates/eileen-supervisor/src/ipc/linux/diag.rs:79`), and recorded each holder's PID,
  process group and session. Each flag set ran under each environment with three ends, twelve
  runs in all:

  | End of the run | Runs | The sleeper after it | Hooks, all on one connection |
  |---|---|---|---|
  | `kill -KILL -<the CLI's process group>` (#106's cancel) while the CLI waits for the model's answer to the `tool_result` | 4 | alive | `PreToolUse`, `PostToolUse` |
  | `SIGKILL` to every process in the CLI's session, at the same point | 4 | alive | `PreToolUse`, `PostToolUse` |
  | The turn ends, the CLI exits 0, then the same group kill, as `try_wait` makes it | 4 | alive | `PreToolUse`, `PostToolUse`, `Stop` |

  In all twelve the command's shell was the CLI's child and led a session and process group of its
  own (its PID, process group and session one number, not the CLI's), and the sleeper was in that
  shell's session and group. The CLI's session held the CLI and, with a worker's flags, its MCP
  server, in the CLI's process group and session as #622 measured, now with a worker's argv less
  `--effort` and `--plugin-dir`, so the probe told a process in the CLI's session from one outside
  it within each run; the command's shell and the sleeper were never in it. After each end the
  CLI's session was empty and the sleeper ran on, reparented to PID 2758, a WSL init process, once
  its shell had exited. Eight more runs, two with each flag set and environment, ran `<probe> $$
  $$ <folder>; sleep 60` and, while the `sleep` ran, killed the CLI's group in four and every process
  in the CLI's session in the other four: in all eight the command's shell and its `sleep` ran on.
  Four more, with a worker's flags under both environments, sent `SIGTERM` to the CLI's group
  instead, two during that foreground `sleep` and two once the first command had finished: in the
  first two the CLI ended on the signal (status 143) and the command's shell and `sleep` were gone
  with it, and in the other two the sleeper the command left ran on. The hooks: in all twenty-six
  runs the CLI opened one connection to the listener at its first hook and sent each later hook of
  the run on it; every walk on the CLI's hook connection, at its opening and at each request, found
  one holder, the CLI itself, in its own process group and session, so neither a command's shell
  nor the sleeper held the socket; and the `Authorization` and `X-Eileen-Session` headers came
  expanded from `$EILEEN_HOOK_TOKEN` and `$EILEEN_SESSION_ID`. Two of the twenty-six, one with each
  flag set, were controls whose command also connected to the listener from `bash` under `setsid`
  and from a plain `bash`: the walk named each connection's `bash`, the first in a session of its
  own and the second in the command shell's, so it tells the CLI's connection from another
  process's. So a Linux cancel of a Claude session misses every command its worker runs: #106's
  kill of the group and a kill of the whole session leave a command that runs and anything a
  command started in the background, and the CLI's own exit leaves the latter, where a Windows
  worker's Job Object, which never allows breakaway, holds them; the cgroup scope would hold them,
  since `setsid` leaves a session and not a cgroup (Planned). And the hook check admits the real
  CLI: its hooks come from its own process, in the session's job, over a connection whose one
  holder is the CLI [inferred: Eileen's own `tcp_client_pid` and `hook_caller` were not run on
  these connections]. Not yet verified: on Ubuntu 26.04, with a native install, on later CLI
  versions, with the Bash tool's `run_in_background`, which
  `CLAUDE_CODE_DISABLE_BACKGROUND_TASKS=1` turns off in Eileen's sessions, with a subagent's
  commands, and against Eileen's own hooks endpoint in the fake's place.
- For `wp10/supervisor-tree-kill`, on this WSL2 machine (Ubuntu 24.04.4, kernel
  6.18.33.2-microsoft-standard-WSL2, 12 cores) on 2026-12-22, at load averages of 3.7 to 5.1: how
  long the kill of what runs below a child holds its thread, from the `SIGSTOP` to the child to
  the last `SIGKILL`, in a test build (no optimisation). The child and what is below it are
  `eileen-supervisor`'s test binary run again, of two threads each, one under the other, each in a
  session of its own; three runs of 100 kills at each depth, and of 20 in the last row, with the
  range of the three medians:

  | Below the child | Least | Median | Most |
  |---|---|---|---|
  | nothing | 0.14 ms | 0.15 ms | 0.42 ms |
  | 1 process | 0.32 ms | 0.33 ms | 0.80 ms |
  | 3 processes | 0.73 ms | 0.76 to 0.79 ms | 1.5 ms |
  | 16 processes | 5.2 ms | 6.3 to 6.4 ms | 9.4 ms |
  | 2, below a child that never stops | 50.7 ms | 50.9 to 51.0 ms | 51.2 ms |

  The kill of the group alone, as before, took a median of 4 us. The walk saw everything stopped
  in each of the first four rows. The wait between looks starts at 0.1 ms and doubles up to 1 ms:
  with 1 ms from the start, measured the same way, the most in the first four rows was 1.4, 2.6,
  3.2 and 19.1 ms. Not yet verified: a machine under more load, a release build, the real claude
  CLI with a command below it, and a build tree of many processes with many threads.
- For `wp10/audioserver-client`, on this WSL2 machine (WSLg 1.0.73.2, kernel 6.18.33.2) on
  2026-12-21, with the crate's own client in a scratch test that was not kept, and no cookie file
  read: `AudioServer::connect_to` at `/mnt/wslg/PulseServer` answered version 35 and client
  index 0, at `/mnt/wslg/runtime-dir/pulse/native` version 35 and index 1, and
  `AudioServer::connect`, which took `$PULSE_SERVER` (`unix:/mnt/wslg/PulseServer`), version 35
  and index 2: `AUTH` with a cookie of 256 zero bytes and no `SCM_CREDENTIALS` was let in at
  both sockets. The same `AUTH` sent with an explicit `SCM_CREDENTIALS` (uid 1000) through
  rustix's `sendmsg` had the same reply at both, version 35. That first result was luck: a
  review the same day had `pulse/native` refuse a socket-only `AUTH` 2 times in about 170. Then
  `AudioServer::connect_to` in batches of 15 at once, 450 handshakes at each socket per run:
  without `SO_PASSCRED` on the client's socket, two runs had 10 and 11 refusals (error 1, access
  denied) at `pulse/native` and none at `/mnt/wslg/PulseServer`; with it, two runs had none at
  either. In every run 1 to 20 connects at each socket failed with `EAGAIN` ("operation would
  block"), the listening socket's backlog full under 15 connects at once, which libpulse's
  non-blocking connect meets too; Eileen keeps one connection per process.
- For `wp10/audioserver-defaults`, on this WSL2 machine (WSLg 1.0.73.2) on 2026-12-21, with the
  crate's own client in a scratch test that was not kept, and no cookie file read: at
  `/mnt/wslg/PulseServer` and at `/mnt/wslg/runtime-dir/pulse/native` alike, `server_info`
  answered the default sink `RDPSink` and source `RDPSource`, signed 16-bit stereo at 44100 Hz,
  within a millisecond; `sink_by_name("RDPSink")` index 1, the monitor `RDPSink.monitor` and the
  channel map front left, front right; `source_by_name` of that monitor index 1, monitoring sink
  1, and of `RDPSource` index 2, mono, monitoring none; a sink of no such name `NotFound` (error
  5); `@DEFAULT_SINK@` the sink `RDPSink`; and a name with spaces and `!` `Invalid` (error 3).
  The decoders left unread what PulseAudio 17.0 sends at version 35 after the fields they keep.
- For `wp10/audioserver-record`, on this WSL2 machine (WSLg 1.0.73.2) on 2026-12-22, with the
  crate's own client in a scratch test that was not kept, no cookie file read, and the default
  sink's monitor, `RDPSink.monitor`, as the only source (no microphone was opened): a `RecordStream`
  at 16 kHz mono opened in 517 ms, the first open of the run, and one at 48 kHz stereo in 5 ms;
  neither gave a buffer in the 300 ms before `start`, which took 42 ms and then 0.25 ms; fifty
  buffers then came in 496 ms and 492 ms, each 160 samples (640 bytes, the 10 ms fragment asked for)
  or 960 (480 stereo frames) but the first, 150 and 942; no trouble was reported; and each drop
  returned in under a millisecond, so the server answered `DELETE_RECORD_STREAM` well within the
  50 ms bound. Run again on 2026-12-22 with early requests asked for and then, for comparison,
  without, both gave the same: fifty buffers in 478 to 480 ms, in pairs 20 ms apart (24 of the 49
  gaps near 20 ms, the rest near none), so this monitor source paces itself and shows nothing of the
  flag; the bursts the flag prevents need a PulseAudio ALSA source, which this machine lacks (Not
  yet verified).
- For `wp10/audioserver-playback`, on this WSL2 machine (WSLg 1.0.73.2) on 2026-12-22, with the
  crate's own client in a scratch test that was not kept, no cookie file read, and silence on the
  default sink, `RDPSink`, twice: a `PlaybackStream` at 48 kHz stereo opened in 19 ms, the first
  open of the run, then in 2 ms; nothing was filled in the 300 ms before `play`, which took under
  half a millisecond; the first fill came at once, 1440 samples (5760 bytes, 15 ms: the server's
  target length once latency adjusting gave the sink its part of the 20 ms asked), then fills of
  956 and 484 samples about every 10 ms, 101 and 104 fills in the second after `play`, about
  96,000 samples a second; `Started` came 10 ms and 5 ms after `play`, and no underflow; and each
  drop returned in under a millisecond, so the server answered `DELETE_PLAYBACK_STREAM` well within
  the 50 ms bound.
- For `wp10/audio-linux-streams`, on this WSL2 machine (WSLg 1.0.73.2) on 2026-12-22, in a scratch
  test that was not kept, with no cookie file read, no microphone opened, nothing recorded of the
  user's own sink and no audio kept. The loopback ran on a null sink that the test loaded and
  unloaded (`module-null-sink`, its `device.class` set to `modem`, which gives it no priority over
  `RDPSink`; the server's defaults read the same before, with it and after), through a socket of the
  test's own that passed every frame to the server and back but the default sink's name, which it
  gave as the null sink's. Twice: `CaptureStream::loopback_at` opened in 2.9 and 2.6 ms, both
  connections included, and asked for `eileen_scratch_null.monitor` in float32le 48 kHz mono;
  nothing came in the 300 ms before `start`, which took half a millisecond; the first buffer came
  1.70 s after it on the sink just loaded and 6.5 ms after it the second time, 480 samples; a 1 kHz
  tone played to the null sink was heard 7.2 and 9.1 ms after its first fill, in buffers of 240
  samples, a hundred in 495 ms; and the tone, 0.25 on the left channel alone, came at 0.125, the
  average of the two. `RenderStream::speakers` played silence on `RDPSink`, twice: opened in 18 and
  2.3 ms, before its open looked the default sink up (one connection and one request more), nothing
  filled in the 300 ms before `start`, half a millisecond for `start`, then a first fill of 1440
  samples at once and 102 and 101 fills in the second after it. No loss was reported, and each drop
  returned in under a millisecond.
- For the placeholder sink of `wp10/audio-linux-streams`, on the same machine and day, in a scratch
  test that was not kept, on two servers of its own with no device at all: PulseAudio 16.1 and
  `pipewire-pulse` 1.0.5 with WirePlumber 0.4.17, from Ubuntu 24.04's packages, unpacked in a
  scratch folder, not installed, each with a socket and a home folder of its own and its hardware
  modules off. WSLg's server was not used, no cookie file of the user's was read, and only silence
  was played. On each: the default sink was `auto_null` and the default source `auto_null.monitor`.
  Before the lookup, the speakers opened there, in 0.9 and 16 ms, and filled buffers, 95 of them in
  half a second on `pipewire-pulse`, and the loopback opened too. With it, each answered `NotFound`,
  in 0.6 to 1.6 ms. With a null sink loaded as the device, which took the default over with its
  monitor as the default source, the speakers opened in 1.6 ms on PulseAudio and 7.8 ms on
  `pipewire-pulse`, lookup and all, and filled 203 and 563 buffers in three seconds, the loopback
  recorded, and the microphone was `NotFound` still. With that sink unloaded, the open speakers
  heard `Changed`, `auto_null` was back, and the next open was `NotFound`.
- For `wp10/audio-linux-host`, on this WSL2 machine (WSLg 1.0.73.2) on 2026-12-22, with
  `eileen-audio`'s own `microphone()`, `loopback()` and `speakers()` in a scratch test that was not
  kept, three times, the last with the host as it is. All three ran through a socket of the test's
  own, which gave the first of two null sinks it had loaded as the default sink and that sink's
  monitor as the default source, sent the speakers there and refused any other record stream; so
  no microphone was opened, nothing was heard, and the server's defaults (`RDPSink` and
  `RDPSource`) read the same before, with the sinks and after. The loopback opened in 5.3 and
  5.7 ms, and its first buffer came 2.0 s after its start, since the sink was just loaded; the
  speakers opened in 2.1 ms, before their open looked the default sink up (one connection and one
  request more). A 1 kHz tone at 0.25 left and 0.125 right came back at 0.1875 in 16 kHz mono,
  5.8 and 6.3 ms after the first fill, and 15.3 ms after it behind the silent prebuffer. The
  microphone, whose default source was a monitor, gave no buffer and counted as stalled with no
  device. When the speakers' stream was moved to the second null sink, as a new
  default moves it, the device thread heard `Changed` and had opened the new default within 25 ms;
  that sink started after 2.0 s, and before the host filled the prebuffer itself the stream was
  opened again at 1.0 s as `Quiet`. The open loopback stayed on the first sink, heard silence and
  counted as well, and heard the tone again once stopped and started. Each stop returned in under a
  millisecond, and no buffer or fill came after the loopback's or the speakers'.
- For `wp10/audioserver-subscribe`, on this WSL2 machine on 2026-12-22, with the crate's own client
  in a scratch test that was not kept and no cookie file read. A default cannot be changed on WSLg's
  server without changing the user's own, so there a `DefaultsWatch` was only opened, three times,
  in under a millisecond each: `RDPSink` and `RDPSource`, nothing told in a second, and a drop of
  0.2 ms. The changes were made on two servers of the measurement's own, unpacked from Ubuntu
  24.04's packages and stopped after it, each on a socket of its own with two null sinks and no
  device: PulseAudio 16.1, and `pipewire-pulse` 1.0.5 with WirePlumber 0.4.17. On both, the default
  sink set to `two` with `pactl` was told once, and so was `one` after it; `one` set again told
  nothing in 1.4 s, nor did a volume or a sink added; and `two`, `one` and `two` in a row, read
  after the last, gave `two` alone. The change was there to read when `pactl` returned on
  PulseAudio, and within 0.5 ms of that on `pipewire-pulse`. On PulseAudio the default source, a
  sink's monitor there, was told with the sink, and by itself when set; on `pipewire-pulse` it was
  `one.monitor` throughout. Each server's end ended the watch at once with a typed error, which
  stayed the answer.

Not yet verified:

- A real Ubuntu desktop. WSL2 has no GNOME, no portals and no PipeWire by default, and WSLg's
  compositor and audio are no measure of GNOME (LINUX.md section 6). L0's 200 ms budget has to
  hold on a real Ubuntu desktop (the desktop lane times it on the hosted runner since #307), and
  L1's backends have to pass against the real services.
- Ubuntu 26.04, the reference desktop. The desktop lane's `session` job (#83, on `main`)
  runs there on a headless session rather than GNOME, and since `ubuntu-latest` moved, so does
  `logic-linux` (below).
- The hosted runner's move to 26.04. GitHub moves `ubuntu-latest` to 26.04 between 2026-10-19
  and 2026-11-19 (LINUX.md section 3). Pull request #26 ran on 24.04, and so did `main`'s runs
  through 2026-11-02 (the last 41401194602 at 7209390); from run 42382710213 at ec2950e
  (2026-11-07) they run on 26.04, and run 42405160476 at 18f71fd ran `logic-linux` there and
  passed. L0's acceptance needs the pull request lanes green on both images: each has
  passed on `main`, at different heads, and `ci.yml`, WP0's, has no job pinned to
  `ubuntu-24.04`, so 24.04 is no longer checked on each pull request. Run 49039219751 at ad0201d
  (2026-12-12) ran on 26.04 too.
- The L2 pieces on a real desktop. To verify on Ubuntu 26.04, attended: that GNOME's
  `AppIndicator` extension is on by default and honours `ItemIsMenu`, and that Breeze names the
  muted microphone icon as Adwaita does (#110); the shortcuts holder against GNOME 50's portal
  (#107), beyond the mute shortcut's dialog and presses, which worked on 2026-12-24
  ([real-speech-record.md](WP10-linux/real-speech-record.md)); the AT-SPI2 client against real
  apps on a real accessibility bus (#87), a libadwaita
  password row's refusal and a short Firefox field's text among them (`wp10/atspi-hidden-text`);
  and a thread registered with RealtimeKit, with `chrt -p` (#90), by its id from another thread too
  (`wp10/audio-thread-by-id`), and one made `SCHED_FIFO` before it
  registers, which keeps its policy and priority (`wp10/rtkit-realtime-threads`), and one made
  `SCHED_FIFO` after it registers, which its ticket leaves as it is (`wp10/rtkit-revert-policy`),
  and one registered with a rtkit-daemon started with `--scheduling-policy=FIFO`, which its ticket
  reverts (`wp10/rtkit-fifo-revert`). A normal run has two such threads since
  `wp10/audio-priority-linux`, whose file
  ([audio-priority-linux.md](WP10-linux/audio-priority-linux.md)) has the command to see them.
- `pipewire-pulse` on Ubuntu 26.04, for the audio-server proposal (Decisions to record): that it
  answers the handshake, lists, events and setters the proposal uses at
  `$XDG_RUNTIME_DIR/pulse/native`, whether it checks the cookie, which form factor and bus it gives
  real devices, that its source outputs include native PipeWire clients' capture, and whether it
  gives a stream that declares no `media.role` one. The desktop lane runs it since
  `wp10/lane-pulse-server` (#689), and its run's summary gives the version (1.6.2), the socket, the
  default sink and, as the default source, a microphone that is no sink's monitor. In the lane's run
  51133033590 on #793 (`wp10/audio-session-tests`), on null sinks, it answers the handshake without
  checking the cookie, the server's information, a sink by name and both streams; the lists and the
  setters wait for the client's own commands for them, and the events for a test of its
  `DefaultsWatch` there (below).
- A record stream on a real microphone (`wp10/audioserver-record`): that, with early requests,
  PulseAudio's ALSA source and `pipewire-pulse`'s give its 10 ms buffers every 10 ms rather than
  a source's buffer at a time, which WSLg's monitor source, pacing itself, cannot show.
- A playback stream on real speakers (`wp10/audioserver-playback`): what request sizes
  `pipewire-pulse` on 26.04 answers for the 20 ms asked with latency adjusting when a real
  device paces the sink. On a null sink they are measured, and so are `Underflow` and `Started`
  after a late fill ([audio-session-tests.md](WP10-linux/audio-session-tests.md), Measured).
- The default devices' streams on a real desktop (`wp10/audio-linux-streams`): what an open
  loopback hears once its sink goes, on `pipewire-pulse` and on PulseAudio (Surprises has what
  PulseAudio's sources say), where a new default sink is measured on null sinks, by the client's
  record stream on the monitor's name, which the loopback is: `Moved` on `pipewire-pulse`, nothing
  on PulseAudio 17.0 ([audio-session-tests.md](WP10-linux/audio-session-tests.md), Measured); and
  what a machine whose only microphone is unplugged while it records gives as its default source,
  the speakers' monitor by the sources of both servers (Surprises), as a server that has had none
  gives (Measured), which the microphone's open is to answer with `NotFound`.
- The speakers with no output device on Ubuntu 26.04 (`wp10/audio-linux-host`): that
  `pipewire-pulse` 1.6.2 names its placeholder `auto_null` too, which its configuration does not
  say: that loads the same module as 1.0.5's (Surprises), and the name was read only in PipeWire
  1.6.2's `module-fallback-sink`; and that `eileen-audio`'s own device thread opens them on a real
  server once a device is back, which the stand-in server alone shows.
- A watch on the default devices (`wp10/audioserver-subscribe`) on Ubuntu 26.04's `pipewire-pulse`,
  and on a desktop where a headset is plugged in and WirePlumber moves the default itself, not
  `pactl`: the first is left to the desktop lane's audio session tests, which
  `wp10/audio-session-tests` (#793) added and none of which opens a watch yet.
- The points of LINUX.md section 5's `ipc` and `PathProbe` plan marked [inferred], which their
  pull requests test first, among them: that the kernel frees a PID number only when no task
  holds it as a PID, a process group or a session, on which the jobs-by-session check rests;
  whether the CLI's Read, Write and Edit
  tools read `..` by string; that
  `fusermount3` sets a mount's `user_id` to its caller's; the cost of the `/proc` walk behind
  `tcp_client_pid`; the owner of a user scope's files on Ubuntu 26.04 (on 24.04 they are the
  user's); that Ubuntu's AppArmor restriction of unprivileged user namespaces blocks a cgroup
  namespace rooted at a scope; which types L1 lists as running code; how often cargo and git
  make files with more than one link; logind's 10% size limit on the runtime folder; whether a
  vfat 8.3 alias still opens a file (a `9p` one of a Windows drive does, LINUX.md section 5); the
  kernel of Ubuntu 26.04; and that the walk of `final_path` mounts nothing. Binding a socket through `/proc/self/fd/<n>/<name>`, inferred
  there too, is verified: `wp10/ipc-linux-pipes` binds and connects every socket so, and its 14
  socket tests pass on Ubuntu 24.04 under WSL2 (kernel 6.18). So is that a `/proc/<pid>`
  descriptor fails once its process is reaped: `wp10/ipc-linux-callers`' test
  `a_peer_that_ends_is_gone_from_its_descriptor` reads through one after the reap, there.
- The points of Findings for other packages 30 to 33 marked [inferred] (point 29's, logind's
  limit, is in the bullet above), each to measure on Ubuntu 26.04's desktop: that a desktop
  session's `PATH`, which an autostarted Eileen and so its workers inherit, has what
  `~/.profile` adds and not what `~/.bashrc` adds, since Ubuntu's skeleton `~/.bashrc` returns
  at once in a shell that is not interactive and its `~/.profile` puts `~/.local/bin` on `PATH`
  when the folder exists (both read in this machine's `/etc/skel` on 2026-12-18), so nvm's
  folder, and a `~/.bashrc` line such as the `. "$HOME/.cargo/env"` that LINUX.md section 11's
  rustup step (`--no-modify-path`) suggests, reach a worker only as the folders
  `wp10/worker-path-linux` adds to a coding job's `PATH`; that a fresh Ubuntu desktop has no
  `cc`; that the search finds the real CLI npm installed under nvm and under a user prefix, since
  its layout is measured with a made-up package alone (point 31);
  that GNOME Shell's prompts show in AT-SPI2 as fields of `gnome-shell`; and whether Nautilus's
  view gives its selection over AT-SPI2.
- WP10's eight Linux fuzz targets, built and fuzzed once outside CI, on `main` at f8499449 on
  2026-12-18, under WSL2 on Ubuntu 24.04 (12 cores, 15 GiB), by LINUX.md section 11's fuzz step
  (`wp10/fuzz-local-10m`). WP10's main session, an agent, ran the `cargo fuzz build` and
  `cargo fuzz run` commands from a script, with Ayham's approval and not the owner's, which
  departs from `fuzz/AGENTS.md`'s rule that fuzzing is "never an agent's direct `cargo fuzz`".
  It used the nightly `fuzz/rust-toolchain.toml` pins, nightly-2026-10-01 (rustc
  1.101.0-nightly 21b707e3f 2026-09-30), cargo-fuzz 0.13.2 from `cargo install cargo-fuzz
  --locked`, built from source against BUILD.md section 4b rule 10 (LINUX.md's step now
  installs the pinned prebuilt), and `fuzz/Cargo.lock` copied from the root one, to which the
  build added `libfuzzer-sys` 0.4.13 ("Locking 1 package", since the root lock has no
  `libfuzzer-sys`). `cargo fuzz build <target>`
  built each, in release with debug info and AddressSanitizer (cargo-fuzz's default), the eight
  in about 3 minutes (18:02:25Z to 18:05:23Z). Then the eight ran at once, from 18:05:24Z to
  18:15:26Z, on the 12 cores shared with other cargo builds (load average 9 to 10), each as
  `cargo fuzz run <target> <corpus> -- -max_total_time=600 -timeout=10 -print_final_stats=1
  -artifact_prefix=<folder>/`, `<corpus>` a scratch copy of `fuzz/corpus/<target>/`, so the
  committed corpus was not written and the grown corpora are not in the repository, and
  `<folder>` a scratch folder. Each exited 0 after "601 second(s)" by libFuzzer's count, with no
  crash, leak, timeout or out-of-memory input written: no artifact, `fuzz/regressions/`
  untouched, and no regression added. From each run's final lines (`cov` and `ft` are
  libFuzzer's coverage points and features at the end, the corpus is libFuzzer's `corp:` figure
  on the final `DONE` line, the inputs and total size in its corpus then, and the seeds are the
  committed corpus's files at f8499449, before #552 added `numeric-booleans` to
  `desktop_entry`. The scratch folders hold more files than that figure, since
  libFuzzer does not delete an input it replaces with a smaller one):

  | Target | Seeds | Runs | exec/s | cov | ft | Corpus | Peak RSS (MB) |
  |---|---|---|---|---|---|---|---|
  | `linux_mountinfo` | 11 | 1,209,336 | 2,012 | 421 | 2,561 | 637/215Kb | 550 |
  | `linux_proc_status` | 9 | 5,605,978 | 9,327 | 293 | 1,495 | 728/269Kb | 583 |
  | `desktop_entry` | 23 | 2,204,186 | 3,667 | 2,234 | 10,782 | 2101/501Kb | 561 |
  | `linux_tzif` | 25 | 4,195,419 | 6,980 | 815 | 2,115 | 507/203Kb | 462 |
  | `thumbnail_text` | 17 | 63,820,872 | 106,191 | 120 | 490 | 88/69Kb | 676 |
  | `linux_uevent` | 18 | 28,217,401 | 46,950 | 211 | 825 | 222/38Kb | 506 |
  | `linux_proc_stat` | 9 | 34,679,526 | 57,703 | 166 | 479 | 209/10639b | 459 |
  | `linux_sock_diag` | 5 | 2,514,186 | 4,183 | 221 | 709 | 189/38Kb | 560 |

  Not yet verified: any of it on Ubuntu 26.04. In CI all eight ran clean for 10 minutes each in
  `long.yml` on 2026-12-24 (Acceptance 4), at other speeds, since a target's executions a second
  depend on what else the shared cores ran.
- The speech engines on ONNX Runtime 1.28.2 on Linux x64 (`wp10/speech-engines-linux`), once, by an
  agent, on 2026-12-22 from 20:41Z to 21:17Z: WSL2, Ubuntu 24.04.4 with glibc 2.39, kernel
  6.18.33, an AMD Ryzen 5 5600X (12 logical cores) and 15 GiB. No figure here is an acceptance
  result: the machine is no Ubuntu 26.04 and not the owner's PC, and the tests are debug builds,
  though ONNX Runtime itself is Microsoft's release build.
  - The fetch: `cargo xtask fetch-native` took 3.1 s and left `libonnxruntime.so.1.28.2`,
    24,277,040 bytes, SHA256 `088f24b1fc56714d3efaaeb3ac2ee486a5d7b50ccfbb3dd26fd1a612534a05fb`. A
    second run downloaded nothing and took 0.5 s.
  - The load: `ort::init_from` opened it by its full path in 18 ms, and `ort::info()` gave
    `ORT Build Info: git-branch=HEAD, git-commit-id=33ca962823, fp8-kv-cache=1, build
    type=Release`. The process had that one ONNX Runtime file mapped. A copy with another commit
    in its build text was refused, on the second try too.
  - Silero, on the model of `models.toml` (2,327,524 bytes, its hash checked):
    `eileen-speech::silero::tests::owner_pc::the_real_model_scores_the_clip_as_silero_does` passed,
    its largest difference from the reference 7.7e-7 against a tolerance of 2e-3. Over 2,600
    windows of 32 ms, in two runs, a window took 95 and 140 us at the median and 350 and 542 us
    at the slowest. The model loaded in 61 and 44 ms, and the process peaked at 53 MiB.
  - Smart Turn, on its model (8,679,182 bytes, its hash checked): it loaded in 40 ms, and a vote
    took 82 to 84 ms at the median and 121 ms at the slowest over eight made-up clips, twenty
    votes each, in two runs, the process peaking at 126 MiB. Its scores are not checked:
    `eileen-speech::smart_turn::tests::owner_pc::the_real_model_scores_the_clips_as_smart_turn_does`
    stops at "no reference yet", since `tests/fixtures/smart-turn.txt`, which WP4's
    `tools/smart_turn_reference.py` writes, is not in the repository.

  Not yet verified: any of it on Ubuntu 26.04 or in CI, where three jobs fetch the library (#960,
  #888) and none a model; and Smart Turn's scores. The speech process has loaded both engines on
  this machine since ([real-speech-record.md](WP10-linux/real-speech-record.md)). The library, the
  archive and both models were deleted after.

## Outcome

Open.
