# Where Eileen stands

The one page to read before picking up work on Eileen: what it is, what works, what was decided
lately and what comes next. It changes after every batch of merges and every owner decision; the
last section says how. Where it disagrees with a file it links to, that file wins.

**Updated 2026-12-25**, just after #1253 merged.

## What Eileen is

A voice-first AI layer for the whole computer, open source (MIT). You talk to it while you work,
with no wake word, and it does what you ask: opens and drives any app, starts Claude jobs that run
beside you, says what it is doing, and is faster the second time. An always-on Rust core makes the
decisions; the models run through each vendor's own signed-in CLI, on the plan you already pay
for. Windows 11 comes first, macOS is a v0.1 platform beside it (D90), and Linux follows.

The goal is to be better than the alternatives, not only equal to them: every part starts from
reading how the strongest open-source projects solve it, then takes the better design.

## What works today

**Eileen does not hold a live conversation yet.** A normal `eileen run` opens the microphone and
speakers and starts the speech process on its real engines, but nobody has talked to it with real
devices, the real models and a real Claude together. CI runs a whole conversation from a
recording, with scripted stand-ins for the speech models and for Claude (#729).

That first conversation is **slice S1**: the real microphone and speakers, a mute key, one command
that needs no model, one interruption, one answer from the brain and one Claude job.
[docs/progress](progress/README.md) counts its steps. The parts of the desktop, the apps and the
HUD that need no live run are built beside it; what touches a real desktop waits until S1 passes
on the owner's PC.

| Part of S1 | State |
|---|---|
| Core: turn-taking, interruptions, jobs, restarting a crashed brain, words that were not meant for Eileen | On `main`, tested in the simulator; speech during a call is judged by the capture frames it was heard in (#994) |
| Runtime: the driver loop, the hooks endpoint, the dispatcher's pipes | On `main`, started by `eileen run` |
| Tray, mute hotkey (only a real press unmutes) | Started by `eileen run` on Windows (#743); on a Mac, the M key in the run's own terminal unmutes (#1211) |
| Claude: the brain's slots, a worker job, model names, each session's folders and tokens | On `main`; each tool call gets the permissions of the turn or job that made it, and one from a turn that has ended is refused |
| Microphone and speakers | Used by a normal run on Windows (#889), Linux (#935) and Macs with Apple silicon (#1108), where the run asks macOS once for the microphone; echo cancellation is tested on recorded sound and not yet joined to the devices |
| Speech process and engines | On `main` and joined: voice activity, Nemotron's recognition (#930), end of turn and Phonon's voice run in one process on their real models, or on stand-ins with `--stub` (#1005) |
| Speech models: one command that fetches and checks them | On `main` (`eileen-speech setup`), every file listed once in `models.toml` |
| Live run on the owner's PC | Not yet |

## Decisions that steer the work now

The full records are in [DECISIONS.md](DECISIONS.md) and [OWNER-DIRECTION.md](OWNER-DIRECTION.md).

- **Research first, then the better design** (2026-12-20). The first rule of
  [AGENTS.md](../AGENTS.md).
- **For a while, you can allow everything** (D109, 2026-12-24, BUILD.md section 2.20). For one
  task or named computers, an hour unless you say otherwise, Eileen asks nothing and refuses
  nothing. Only the system's check of the person turns it on; no agent reaches its switch or its
  log, and wiping the home folder or a whole disk asks again each time.
- **The system's own check of the person can answer an approval** (D108, 2026-12-24): Touch ID or
  the Mac's password first. It is the only answer to an agent on another computer.
- **An outside agent you connect may use Eileen's desktop and app tools** (D105, 2026-12-24),
  after a yes of its own and under the same controls as Eileen's own workers.
- **Codex is stopped by its own hook, which calls Eileen's guard** (D110, 2026-12-24), so the rules
  that judge Claude's calls judge Codex's too.
- **Call speech is judged by the capture frames a turn was heard in** (D107, 2026-12-23), not by
  when its words arrive.
- **Any model that can drive the screen can be handed a task** (D97, 2026-12-20). "Stop" ends it
  through the model's own controls, with ending its process as the fallback. While the user is
  away: trust, and a receipt for every run. Eileen's own Claude workers still ask on risky steps.
- **Mesh is Eileen's own Rust node and link** (D96, 2026-12-13), so Claude on one computer can
  drive coding agents on another.
- **One ask at the start** covers private sources and the notes about you, for every AI (D106).
  The notes are Eileen's own (D103), and an AI Eileen cannot stop before each action works on a
  copy until you accept (D104).
- **Any AI's name is a valid route, and everything saved says its format** (D102).
- **Eileen's voice is Phonon 31M** (D101), voice Hadley, through its maker's pure-Rust crate. Every
  other speech engine runs through `ort` (D98). macOS is a v0.1 platform (D90).

## Merged lately

- **2026-12-24 and 25, the first conversation's parts.** Nemotron recognizes speech (#930) and the
  speech process runs on its real engines (#1005). A Mac run gets its microphone and speakers
  (#885, #1108), starts each child in a session of its own (#1173) and unmutes with the M key
  (#1175, #1211). The console says what Eileen is doing (#900). Echo that the reference explains
  no longer counts as an interruption (#1157).
- **Mesh (WP12).** Two computers pair with a code and a yes on both (#1037), keep their connections
  (#1036) and their requests across a cut link (#999, #1203). A node runs, drives and stops Claude
  agents for another computer (#970, #1022, #1033), and your own Claude gets the tools to steer
  them (#1070).
- **Outside agents (WP16).** Which are connected and what they may do (#1126, #1137, #1153), with
  the user's stop reaching them (#1174), checked in every state of 13 scenes and with random seeds
  (#1201, #1239). Codex's guard is in the plan (#1195).
- **Approvals.** The system's check of the person answers an approval (#1116, #1213), through Touch
  ID on a Mac (#1165), and the bypass mode is planned (#1120, #1242).
- **Desktop control without a desktop (WP5).** The neutral rules: finding an element again, one
  wait for success and failure, a check before each input event, lending a job the screen and
  refusing an element that no longer reads as it did (#1078, #1092, #1218). BUILD.md says what
  they settled (#1245). The Windows half is not built.
- **The HUD's logic (WP8)** and **the apps (WP6).** What the HUD draws and when a click counts, each
  click reached by voice or a hotkey too (#1027, #1164, #1210). MCP servers found in the registry
  and installed from a checked lockfile (#963, #1019, #1219); Resolve's timeline and renders
  (#1091, #1117). No window draws the HUD yet.
- **Checks.** `main` is tested every night (#1142); fuzzing and long simulator runs go on GitHub
  (#982, #1061), and the fuzz corpus grows from night to night (#1253). An evaluation suite judges
  whether a skill beats doing the job without it (#913, #921).

## In review or being built

- #1193: the amendment of BUILD.md section 2.8 for #1157, waiting for the owner's review.
- The [open pull requests](https://github.com/sixteen1-6/eileen/pulls) list the rest, among them
  the command `eileen mesh` (#1131) and the bypass mode between two computers (#1240, #1265).

## Next

1. A first talk on a computer with headphones, with the real models and a real Claude. On open
   speakers Eileen would hear herself until echo cancellation is joined to the real devices.
2. Join echo cancellation to the real devices, then interrupting by voice (WP4). That completes
   S1; record its timings on the owner's PC.
3. The same conversation on a Mac (WP13).
4. The feature waves of [BUILD.md](BUILD.md) section 6: the desktop and apps on a real desktop,
   learning, the HUD's windows, dictation and handing tasks to screen-driving models. Their parts
   that need no live run are merging already, as is Mesh, whose gate falls on 2027-01-10.

## Open questions for the owner

None right now.

## How this page stays true

- Whoever merges a batch of pull requests or takes an owner decision updates this page in a small
  pull request of its own. Feature pull requests do not touch it, so parallel branches never
  conflict over it.
- It holds only what is already public in this repository: no names, accounts or machine details.
- Keep it to one page: move what is old out of "Merged lately". Details belong in the
  [work package files](wp/), decisions in DECISIONS.md, and the plan in BUILD.md.
