# Picking up Eileen

Start here if you are new to the project, whether you are a person or a coding agent. This page says
what Eileen is, how far it is, what comes next and how to take part. [CONTEXT.md](CONTEXT.md) is the
running record of recent merges and decisions. Where this page disagrees with the code or with a file
it links to, they win.

**Checked 2026-12-27** against `main` at 2c98b7f.

## Where Eileen stands

Eileen is an open-source, voice-first AI layer for the whole computer. An always-on Rust core makes
every decision, and the models run through each vendor's own signed-in CLI, on the plan you already
have. Windows 11 and macOS are the v0.1 platforms, and Linux follows.

**It does not hold a live conversation yet.** Most parts of the first one are merged, and CI runs a
whole conversation from a recording, with stand-ins for the speech models and Claude (#729). Two
live runs on a Mac on 2026-12-25, with the real devices and speech models, heard speech and spoke,
but held no whole conversation. The fixes for what they found are on `main` (#1391, #1425, #1441,
#1447, #1456, #1479) and have not been tried live yet.

That first conversation is **slice S1**: the real microphone and speakers, a mute key, one command
that needs no model, one interruption, one answer from the brain and one Claude job.

| Works on `main` | Does not work yet |
|---|---|
| The real microphone and speakers on Windows (#889), Linux (#853, #935) and Apple silicon Macs (#1108) | The Mac's menu-bar item and mute hotkey |
| The Windows tray icon and mute hotkey (#743) | Talking on open speakers in a real room: echo cancellation runs with the devices (#1469), but has been tried only on recordings, in simulated rooms and on virtual devices (#1521) |
| Recognizing speech with Nemotron and speaking with Phonon 31M on their real models, tried on recordings and in two live runs on a Mac (#930, #1005) | Asking for an okay in Eileen's own jobs, except before they go on at paid credits (#1498). Other approvals are not built, so a risky step is refused |
| The Claude brain and worker jobs. A job may only use file tools inside its own folder | The overlay and learning |
| Pairing two copies of Eileen and an encrypted link between them, over which an agent can ask for a permission, tried on one computer (#920, #1037, #1409, #1443) | Desktop control and app control |

## How it fits together

One core decides. Everything that can hang or crash runs as its own program, which the core starts,
watches and restarts. A dashed box is being built or planned.

```mermaid
flowchart TD
    you["You speak, click or type"] <--> core["eileen: the core, always on<br/>sound, mute, tray, every decision, jobs"]
    core <--> speech["eileen-speech<br/>hears and speaks"]
    core <--> claude["claude<br/>the brain and its workers"]
    core <-.-> desktop["eileen-desktop<br/>reads and drives the screen"]
    core <-.-> apps["eileen-apps<br/>works inside apps"]
    core <-.-> hud["eileen-hud<br/>the overlay"]
    core <-.-> mesh["Mesh<br/>your other computers"]
    classDef planned stroke-dasharray: 5 4
    class desktop,apps,hud,mesh planned
```

[ARCHITECTURE.md](../ARCHITECTURE.md) has the full map, with every crate and invariant.

## What comes next

Slice S1 comes before every feature but those that the table names. What is left, in order:

1. Hold a first talk on a computer with headphones.
2. Try echo cancellation in a real room, then interrupting by voice. That completes S1, and its
   timings are recorded.
3. Hold the same conversation on a Mac.
4. Build the features: desktop and apps, learning, the overlay, dictation, handoffs and Eileen's
   tools for outside agents.

| Work package | State |
|---|---|
| WP0 Foundation and checks | Fuzz, long simulator, nightly and weekly runs on GitHub are merged (#982, #1061, #1142, #1321); the generated docs, soak runs and coverage are left |
| WP1 Core and simulation | In progress; admitting jobs by free memory is not merged |
| WP2 Runtime and slice S1 | In progress; joining the real parts, then the live run |
| WP3 Claude harness and brain | In progress; mostly runs with real Claude on the owner's PC are left |
| WP4 Voice | In progress; trying echo cancellation in a real room, a small model that judges speech without Eileen's name (D113, #1582), dictation and the choice of voices are left |
| WP5 Desktop | Ten direct actions on real windows are being built ahead of S1, on a Mac first (D112, #1337); the mouse, the keyboard and pictures of the screen wait for S1 |
| WP6 Apps | Parts that need no live run are merged; the rest waits for S1 |
| WP7 Intent, settings and learning | Waits for S1 |
| WP8 Overlay | What it draws, when a click counts and its windows on a Mac are merged, with a demo there (#1516, #1538); having `eileen run` start it on a Mac is being added ahead of S1 (#1549, #1599) |
| WP9 Test fleet and demo | Only evaluation has started: the plan (D87, D88) and the judging of skills (#913) |
| WP10 Linux | In progress; S1 live on Ubuntu 26.04 is left |
| WP12 Mesh | In progress; pairing (#1037), starting Claude for another computer (#1033), the `eileen mesh` command (#1131), asking for a permission (#1409, #1443) and allowing everything for a while (#1455, #1483) are merged; starting a Codex and work in a repository are left |
| WP13 macOS | In progress; the menu-bar item and the mute hotkey, then S1 live on a Mac |
| WP14 Investigations | Not started |
| WP15 Handoffs to screen drivers | The part that needs only the simulator is merged (#1006, #1020, #1031); the rest waits for S1 |
| WP16 Outside agents | The rules and their checks in the simulator are merged (#1174, #1201, #1239); the rest waits for S1 |

[BUILD.md](BUILD.md) section 6 specifies each package, and [docs/wp/](wp/) records how far it is.

## Before you pick work

Several builders work here at once, so look at the open pull requests first. As of 2026-12-27:

- Voice, the runtime, the Claude harness, Mesh, overnight testing, handoffs, outside agents, and the
  desktop, app and overlay parts have one group for now. Skill evaluation has another. Telling
  Eileen's own echo from an interruption (WP4) has a contributor of its own.
- Linux (WP10) has its own maintainer.
- WP14 and the dictation step that removes stutters have nobody.

## Decisions that shape every change

[DECISIONS.md](DECISIONS.md) has the reasons, and [OWNER-DIRECTION.md](OWNER-DIRECTION.md) the
owner's words.

- Research how the strongest projects solve a problem, then build the better design. This is the
  first rule of [AGENTS.md](../AGENTS.md).
- Models run on the person's own plan. Eileen never touches a sign-in, and DeepSeek's is the only
  model key allowed (D18).
- Only the person's own input approves a risky step: a click, a hotkey, the spoken action word, or
  the system's own check of them, such as Touch ID (D43, D51, D108). Such a check can also allow
  everything for a while (D109). Text on a screen or from a model never does either.
- An AI that Eileen cannot stop before each action works on a copy of the files (D104).
- An outside agent that the person connects, such as Codex, may use Eileen's desktop and app tools,
  under Eileen's own controls (D105).
- One "stop" reaches Eileen's own jobs, every handoff and every connected agent at work, each in the
  way the person would stop it (D97, D105).
- One question at the start covers private sources and notes, for every AI that Eileen runs (D106).
- Any AI's name is a valid route, and everything saved says its format (D102).
- Voice engines plug in by name (D94), and the engines that listen all run through `ort` (D98).
- Mesh is Eileen's own node and link, and OpenHarness can plug in beside it (D96).
- An evaluation that calls a model runs on the owner's computers. CI holds no vendor sign-in (D88).

## When another AI drives the screen

A task can go to any product that controls the computer itself, such as OpenAI's Skydive (D97).
**None of Eileen's controls over such a product work yet.** The rules for stopping one are on
`main`, but only the simulator uses them (#1006, #1020).
[HANDOFF-CONTROLS.md](HANDOFF-CONTROLS.md) goes through them one by one, for Eileen's own jobs too,
with the test behind each one that is built. The design is in BUILD.md sections 2.18 and 6.16:

- A stop asks the product first, as the person would, with its own Stop button. If it has not
  stopped 2 seconds later, Eileen ends its processes, and says so aloud if they are still there 3
  seconds after that.
- Every run leaves a receipt, which names what Eileen could not see.
- Eileen cannot approve or refuse the product's own actions. Its vendor's safeguards are the only
  check, and a receipt reports what happened without preventing it.

## Making a change

[AGENTS.md](../AGENTS.md) and [CONTRIBUTING.md](../CONTRIBUTING.md) have the full rules.

1. Read your work package and its file in [docs/wp/](wp/), then the crate doc of the crate you change.
2. Set up once with `cargo xtask setup`, and build and test only through `cargo xtask`.
3. Write the test that shows the problem, then the smallest change that fixes it.
4. Run `cargo xtask pre-push`, and open a pull request on one topic, with `## Evidence` first.
5. A maintainer adds the `automerge` label. The merge queue then tests the change on top of `main`
   and merges it once `all-green` and `pr-meta` pass.

## Keeping this page true

Change a line here when it stops being true, and move the date at the top. Do it in a small pull
request of its own, as for CONTEXT.md, so feature branches never conflict over it. Like CONTEXT.md,
this page holds only what is already public here: no accounts, private pages or machine details.
