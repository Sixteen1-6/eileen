# WP13: macOS

The living plan for work package 13 of [BUILD.md section 6.14](../BUILD.md#614-wp13-macos).
[MACOS.md](../MACOS.md) describes the port and the checks for each phase.

## Goal

Ship Eileen v0.1 on Apple Silicon alongside Windows 11. Implement the
[platform traits](../BUILD.md#34-platform-traits) in five macOS crates. Run slice S1
on the owner's Mac. Finish desktop control, app integration and the HUD, then
distribute a signed and notarized app.

## Branch, dependencies and files

- Use `wp13/<topic>` per pull request. Start from WP12 acceptance 4, beside the Windows
  waves. No other package waits for WP13.
- WP0 phase A supplies the platform traits. Phase B supplies `MachineProbe` and the
  machine contracts in `wp0/machine-contracts`. Wiring each backend depends on the
  package that uses it (WP2 for runtime, WP4 for voice, WP5 for desktop, WP6 for apps
  and WP8 for the HUD).
- WP13 owns `crates/eileen-shell-mac`, `crates/eileen-audio-mac`, `crates/eileen-desktop-mac`,
  `crates/eileen-apps-mac`, `crates/eileen-hud-mac`, `scenarios/macos/`, `docs/MACOS.md`
  and this file. Changes to CI, the supervisor, the build guard, neutral crates and
  contracts need separate amendments.
- From A2, hold `desktop.lock` for work on the owner's Mac. Use only windows and
  devices the test created or the owner agreed to.

## Done when

Record evidence here for each acceptance item in BUILD.md section 6.14.

1. A0 has a green pull request run over the neutral and `-mac` crates on GitHub's
   macOS arm64 runners.
2. Every backend passes its trait's conformance suite on the owner's Mac.
3. [Slice S1](../MACOS.md#6-testing-on-macos) passes there with the real microphone
   and speakers. Both the mute key and the menu-bar item stop capture and turn off the
   system microphone indicator. Record latencies for one fast-path command, one
   barge-in, one brain answer and one Claude job.
4. Withhold Microphone, Accessibility and Screen Recording in turn. Eileen names
   the disabled feature and the reason. Everything else keeps working. Repeat for
   Input Monitoring, Automation and system audio as those features arrive.

## Progress

- 2026-12-12, A0, [Plan the macOS port for Apple Silicon](../MACOS.md)
  (`wp13/macos-plan`, this pull request). The plan maps all 18 traits to the five
  crates and sets out the permission checks. The arm64 CI lane needs a separate
  amendment to WP0's files. A0 stays open until the lane passes.
- A1 to A3 remain open. Record results against the
  [phase table](../MACOS.md#7-phases-and-acceptance) as each lands.

## Surprises

On macOS 27.2.1 arm64, `cargo xtask pre-push` stopped before formatting with
`xtask: cannot write the report: No such file or directory (os error 2)`.
The [guard](../../xtask/src/guard.rs) opens its [memory counter](../../crates/eileen-buildguard/src/memory.rs)
by reading `/proc/vmstat` on every non-Windows host. That file is absent on this Mac.
`cargo xtask lint-repo` runs without opening the counter.

## Decisions

- [D90](../DECISIONS.md#d90-macos-is-a-v01-platform) sets Apple Silicon only and
  requires S1 on macOS and Windows before v0.1 ships.
- [The plan](../MACOS.md#1-summary) sets macOS 15.0 as the oldest release so the
  hosted arm64 checks can run on the same major release as the deployment target.
- The signed process named for each permission remains **to verify on the owner's Mac**
  before A2. Record the result for both manual start and start at login.

## Outcome

Open.
