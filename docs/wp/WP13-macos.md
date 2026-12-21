# WP13: macOS

The living plan for work package 13 of [BUILD.md section 6.14](../BUILD.md#614-wp13-macos).
[MACOS.md](../MACOS.md) describes the port and the checks for each phase.

## Goal

Ship Eileen v0.1 on Apple Silicon alongside Windows 11. Implement the
[platform traits](../BUILD.md#34-platform-traits) in five macOS crates. Run slice S1
on the owner's Mac. Finish desktop control, app integration and the HUD, then
distribute a signed and notarized app.

## Branch, dependencies and files

- Use `wp13/<topic>` per pull request. After
  [WP12 acceptance 4](../BUILD.md#613-wp12-mesh-agents-on-every-computer), WP13 runs
  beside the Windows waves. No other package waits for WP13.
- WP0 phase A supplies the platform traits. Phase B supplies `MachineProbe` and the
  machine contracts in `wp0/machine-contracts`. Wiring each backend depends on the
  package that uses it (WP2 for runtime, WP4 for voice, WP5 for desktop, WP6 for apps
  and WP8 for the HUD).
- WP13 owns `crates/eileen-shell-mac`, `crates/eileen-audio-mac`, `crates/eileen-desktop-mac`,
  `crates/eileen-apps-mac`, `crates/eileen-hud-mac`, `scenarios/macos/`, `docs/MACOS.md`
  and this file. Changes to CI, the supervisor, the build guard, neutral crates and
  contracts need separate amendments.
- Hold `desktop.lock` with `cargo xtask desktop-lock --hold` for every desktop
  test on the owner's Mac, including the signed permission probes before A2.
  Touch only windows and devices the test created or the owner agreed to.

## Done when

Record evidence here for each acceptance item in BUILD.md section 6.14.

1. Before the A0 CI amendment, land a separate WP0 amendment for
   [`eileen-buildguard` on macOS](../MACOS.md#6-testing-on-macos). Record the
   memory and process test results, then the green pull request run over the
   neutral and `-mac` crates on GitHub's macOS arm64 runners.
2. Every backend passes its trait's conformance suite on the owner's Mac.
3. [Slice S1](../MACOS.md#6-testing-on-macos) passes there with the real microphone
   and speakers. Both the mute key and the menu-bar item stop capture and turn off the
   system microphone indicator. Record latencies for one fast-path command, one
   barge-in, one brain answer and one Claude job.
4. Withhold Microphone, Accessibility and Screen Recording in turn. Eileen names
   the disabled feature and the reason. Everything else keeps working. Repeat for
   Input Monitoring, Automation, Pasteboard and system audio as those features arrive.

## Progress

On 2026-12-12 the owner asked for work on every package, including macOS. At the
owner's request we wrote [the port plan](../MACOS.md) and this file on
`wp13/macos-plan` ahead of WP12 acceptance 4.

The owner then asked for work on every package at once, so the parts that CI can
check go ahead of that acceptance; runs on the owner's Mac still wait for it. Before
those runs, check `docs/wp/WP12-mesh.md` for the home network pairing time and the
times to start each agent and receive its first output.

On 2026-12-12 the build guard's macOS port landed as #226, with all 62 of its tests
passing on the owner's Mac. On 2026-12-13 the A0 CI amendment added `logic-macos`
to `ci.yml` on the `macos-15` arm64 image. It checks the neutral crates and every
`-mac` crate, and `all-green` waits for it. Its pull request's own run is the lane's first.

The lane's first run found 22 tests that fail only on macOS, in four places. The same
pull request fixes three: the workflow tests ran GNU `timeout`, the harness's locate
fixtures expected `/var` where macOS resolves `/private/var`, and the supervisor kept a
reaped child's id on macOS (process-wrap reaps the group leader behind tokio's back, so
tokio would later signal the freed id). The fourth, a false barge-in onset over the music
bed on arm64, is #316; its test asserts the onset on aarch64 until a fix lands.

The lane passed on its fourth run, in the merge queue too, and #304 merged on
2026-12-13: A0's acceptance 1 holds. A cold run takes about 12 minutes, most of it the
build. Record results against the
[phase table](../MACOS.md#7-phases-and-acceptance) as each phase lands.

Issue #254 found that Mach's `pageins` also counts file reads, so the guard refused every
build slot on the owner's Mac while other work ran. The guard now counts swap-ins alone.

A1 started on 2026-12-13 with `eileen-shell-mac`: `SystemMemory` by the guard's macOS
formula and `MachineIdentity` from the platform UUID through `gethostuuid`, both through
libSystem alone. The crate is Apple silicon only, since the layouts it reads are arm64's.
`MachineProbe` follows: the processor's performance levels as efficiency classes, the
OS build, memory, the data volume and the CPU load, again through libSystem. The GPU,
power, displays, Low Power Mode and disk media are named in `degraded` until a framework
is linked.
`SystemMemory` also names the largest process outside Eileen's own tree, read through
`libproc`, so admission can name what crowds a job out.

The build guard's crash cleanup tests run on the macOS lane too: killing `cargo xtask`
mid-build or a guarded cargo leaves no stand-in rustc running, and both run 10 nice levels
down. They wait on a socket each stand-in listens on, a short path in the temporary folder.

## Surprises

On macOS 27.2.1 arm64, `cargo xtask pre-push` stopped before formatting with
`xtask: cannot write the report: No such file or directory (os error 2)`.
The [guard](../../xtask/src/guard.rs) opened its [memory counter](../../crates/eileen-buildguard/src/memory.rs)
by reading `/proc/vmstat` on every non-Windows host, and that file is absent on a Mac.
#226 fixed it with Mach VM statistics. It also found that pageouts can stay flat while
macOS swaps heavily, so the guard counted page-ins and swap-ins instead. Then Mach's
`pageins` turned out to count every file read through the unified buffer cache: a build's
own reads ran it at 6 to 90 MB/s with memory to spare (#254). Swap-ins alone measure
paging; low memory short of swap still refuses through the headroom check.

On macOS, `/var` is a link to `/private/var`, so a temporary folder's canonical path
differs from `std::env::temp_dir()`. The runners have no GNU `timeout` either.

GitHub's macOS runners ship BSD `touch`, which has no `-d @seconds`. The step that dates
cached build artifacts before `main` saves them now uses `touch -t`, which GNU, Git Bash
and BSD all accept.

## Decisions

- [D90](../DECISIONS.md#d90-macos-is-a-v01-platform) sets Apple Silicon only and
  requires S1 on macOS and Windows before v0.1 ships.
- [The plan](../MACOS.md#1-summary) set macOS 15.0 as the oldest release so the
  hosted arm64 checks can run on the same major release as the deployment target. It is
  15.4 since 2026-12-21: before it the kernel does not record what Eileen needs to prove
  which job a session's tool call comes from, so every such call would be refused. The
  other way was to accept a weaker proof there, or to say at start that sessions have no
  tools; nobody has to stay on 15.0 to 15.3, since the same Macs run 15.4.
- Before A2, hold `desktop.lock` while verifying which signed process macOS names
  for each permission. Record the result for both manual start and start at login.

## Outcome

Open.
