# Where Eileen stands

The one page to read before picking up work on Eileen: what it is, what works, what was decided
lately and what comes next. It changes after every batch of merges and every owner decision; the
last section says how. Where it disagrees with a file it links to, that file wins.

**Updated 2026-12-25**, just after #1264 merged.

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
devices, the real models and a real Claude together. CI runs a whole conversation from a recording,
with scripted stand-ins for the speech models and for Claude (#729).

That first conversation is **slice S1**: the real microphone and speakers, a mute key, one command
that needs no model, one interruption, one answer from the brain and one Claude job.
[docs/progress](progress/README.md) counts its steps. The parts of the desktop, the apps and the
overlay that need no live run are built beside it since 2026-12-24, because the owner asked for them
in parallel; what touches a real desktop still waits until S1 passes on the owner's PC.

| Part of S1 | State |
|---|---|
| Core: turn-taking, interruptions, jobs, restarting a crashed brain, words that were not meant for Eileen | On `main`, tested in the simulator |
| Runtime: the driver loop, the hooks endpoint, the dispatcher's pipes | On `main`, started by `eileen run` |
| Tray, mute hotkey (only a real press unmutes) | On `main` and started by `eileen run` on Windows (#743); on a Mac, the M key in the run's own terminal unmutes (#1211) |
| Claude: the brain's slots, a worker job, model names, each session's folders and tokens | On `main`; each tool call gets the permissions of the turn or job that made it, and one from a turn that has ended is refused |
| Microphone and speakers: the real device streams | On `main` and used by a normal run on Windows (#889), Linux (#935) and Macs with Apple silicon (#1108); echo cancellation is tested on recorded sound and not joined to the devices |
| Speech process: its pipe, turn detection's rules, its engines | On `main`, started by `eileen run` and started again after a crash; it loads the real models, or stand-ins for tests with `--stub` (#1005) |
| Speech engines: voice activity, recognition, end of turn, Eileen's voice | All on `main` through one ONNX Runtime opened by its path (#888), the voice through its maker's own crate; recognition is Nemotron (#930), measured with its real model on a Mac |
| Speech models: one command that fetches and checks them | On `main` (`eileen-speech setup`); the whole download has not been run |
| Live run on the owner's PC | Not yet |

## Decisions that steer the work now

The full records are in [DECISIONS.md](DECISIONS.md) and [OWNER-DIRECTION.md](OWNER-DIRECTION.md).

- **Research first, then the better design** (2026-12-20). The first rule of
  [AGENTS.md](../AGENTS.md).
- **Any model that can drive the screen can be handed a task** (D97, 2026-12-20). OpenAI's Skydive
  is one of them; Eileen picks unless told which. "Stop" or "silence" ends the task through the
  model's own chat box or pause button, with ending its process as the fallback. A handoff never
  blocks Eileen. While the user is away: trust, and a receipt for every run. This covers handed-off
  AIs only; Eileen's own Claude workers still wait for an okay on risky steps (owner, 2026-12-23).
- **Mesh is Eileen's own Rust node and link** (D96, 2026-12-13), so Claude on one computer can
  drive coding agents on another.
- **macOS is a v0.1 platform** (D90, 2026-12-12).
- **Every speech engine runs through `ort`** (D98, 2026-12-21), on Windows and macOS.
- **Any AI's name is a valid route, and everything saved says its format** (D102, 2026-12-23), so a
  new agent or a new version never makes old data unreadable.
- **The notes about you are Eileen's own** (D103, 2026-12-23), and Claude's format is one rendering.
- **One ask at the start** covers private sources and those notes, for every AI (D106, 2026-12-23).
- **An AI Eileen cannot stop before each action works on a copy** until you accept (D104, 2026-12-23).
- **Call speech is judged by the capture frames a turn was heard in** (D107, 2026-12-23), not by
  when its words arrive.
- **An outside agent you connect may use Eileen's desktop and app tools** (D105, 2026-12-24), after
  a yes of its own and under the same controls as Eileen's own workers.
- **The system's own check of the person can answer an approval** (D108, 2026-12-24), first Touch ID
  or the Mac's password. It is the only answer to an agent on another computer.
- **For a while, you can allow everything** (D109, 2026-12-24), an hour unless you say otherwise.
  Only that check turns it on, and wiping the home folder or a disk still asks for it.
- **Codex is stopped by its own hook, which calls Eileen's guard** (D110, 2026-12-24), so the rules
  that judge Claude's calls judge Codex's too.
- **Eileen's voice is Phonon 31M** (D101, 2026-12-23), the leader of the open voices on Artificial
  Analysis's board, through its maker's pure-Rust crate. It replaces Kokoro.
- **Jobs write into `~/.eileen/jobs`** (2026-12-23), one folder per job named by date and topic,
  changeable in the settings, so one job's files never reach another unasked.
- **Voice engines register by name** (D94), so a new voice model needs no change to the core.

## Merged lately

- **2026-12-25, desktop control without a desktop.** The rules that need no Windows, each made after
  reading how other projects solve it: finding a recorded element again (#969), a browser page's
  host (#983), a state of the desktop kept current (#1003), what closing a window could lose
  (#1023), monitors and placement (#1034), a window as an outline that fits a budget (#1045), one
  wait for success and failure (#1055), showing what input is about to do and holding it when the
  user speaks (#1067), a check before each input event (#1078), lending a job the screen (#1092),
  reading the selection (#1099), an app that hangs (#1109), and refusing an action when the window
  no longer shows what its element was chosen by (#1218). BUILD.md says what they settled (#1245).
  The server that answers these calls and its Windows half are not built.
- **2026-12-25, the overlay's logic.** What it draws and when a click counts: the first run (#988),
  where the next click lands (#1008), the mic button (#1060), a Fix button for errors (#1077),
  approvals and questions that show their whole text (#1110, #1129, #1145), route proposals and
  voices (#1164), the common settings (#1183), and Back and "Save a test" (#1210). Every control is
  reached by voice or a hotkey too (#1027). BUILD.md says what they settled (#1229). No window draws
  any of it yet.
- **2026-12-25, the apps.** The media history (#950), finding an app's own MCP server and installing
  it from a lockfile that Eileen checked (#963, #1019, #1219), and Resolve: its bridge (#1054,
  #1072), reading and editing a timeline (#1091) and following a render to its end (#1117). The
  Windows half that starts these is not built.
- **2026-12-25, other AIs.** In the simulator, handing a task to an AI that drives the screen, and
  stopping it (#1006, #1020, #1031); which outside agents are connected and what they may do (#1126,
  #1137, #1153), with the user's stop reaching them (#1174), checked in every order of events of 13
  scenes and with random seeds (#1201, #1239).
  [HANDOFF-CONTROLS.md](HANDOFF-CONTROLS.md) says which of Eileen's controls hold after a handoff.
- **2026-12-25, Mesh and the Mac.** Two computers pair with a code and a yes on both (#1037). A node
  starts, drives and stops agents for another computer (#970, #1033) and keeps the connections
  between them (#1036). The tools with which your own Claude will start and steer them are begun
  (#1070). Eileen can ask the person at a Mac through Touch ID (#1165); its window has not been
  shown on a real Mac yet.
- **2026-12-25, checks.** `main` is tested every night (#1142), and fuzzing and long simulator runs
  go on GitHub on demand (#982, #1061).
- **2026-12-24, the first conversation's parts.** Nemotron recognizes speech (#930), the speech
  process runs on its real engines (#1005), Windows, Linux and Macs give a run their microphone and
  speakers (#889, #935, #885, #1108), the console says what Eileen is doing (#900), and speech
  during a call is judged by the frames it was heard at (#994). Echo that the playback explains no
  longer counts as an interruption (#1157). Hadley is the default voice (#955).
- **2026-12-25, the Mac's mute key.** A Mac run has no tray or hotkey yet, so pressing M in the
  run's own terminal unmutes it (#1175, #1211), and each child starts in a session of its own
  (#1173).
- **2026-12-23, the voice and listening.** Phonon 31M speaks, about 5 ms to the first sound on a Mac
  (#870), in clauses cut where a person would pause (#875). The recognizer runs on its own thread,
  so a slow or hung model never blocks listening (#892).
- **2026-12-21 to 23, joining the pieces.** Eileen's own sockets and caller checks on macOS (#734),
  any AI's name as a route (#881), a format number on every saved row (#882), Mesh's encrypted link
  (#872), and a whole conversation in CI (#729). When the brain says a sentence was not for it, the
  core keeps the words for 30 s and a click runs them (#708, #746).

## In review or being built

- What the first conversation still waits for: echo cancellation joined to the devices, then the
  live run (below).
- #1193: the amendment of BUILD.md section 2.8 for #1157, which keeps echo the reference explains
  from counting as an interruption, waits for the owner's review.
- The [open pull requests](https://github.com/sixteen1-6/eileen/pulls) are the list of everything
  else; the first line of each says what it is for.

**The design for recognition and the voice** was chosen on 2026-12-21 from three independent ones
and then attacked by a critic. Each slow engine gets a thread of its own, so a slow or hung model
never blocks listening, the heartbeat or "stop". Every engine runs through one library, `ort`, on
Windows and macOS, and sherpa-onnx is dropped (D98, which replaces that part of D24 and D58). The
reason is that the core uses a confidence to decide when to doubt what it heard, and sherpa-onnx's
Rust interface gives none for streaming recognition. The voice is the one exception since
2026-12-23: Phonon 31M replaces Kokoro and runs through its maker's own pure-Rust crate, which
keeps its text handling and sampling up to date and adds no native library (D101).

## Next

1. A first talk on a computer with headphones. On open speakers Eileen would hear herself until echo
   cancellation is connected to the real devices.
2. Connect echo cancellation to the real devices, then interrupting by voice (WP4). That completes
   S1; record its timings.
3. The same conversation on a Mac (WP13).
4. The feature waves of [BUILD.md](BUILD.md) section 6: the desktop and apps, learning, the HUD,
   dictation and handing tasks to screen-driving models. Their parts that need no live run are being
   merged already.

## Open questions for the owner

None right now.

## How this page stays true

- Whoever merges a batch of pull requests or takes an owner decision updates this page in a small
  pull request of its own. Feature pull requests do not touch it, so parallel branches never
  conflict over it.
- It holds only what is already public in this repository: no names, accounts or machine details.
- Keep it to one page: move what is old out of "Merged lately". Details belong in the
  [work package files](wp/), decisions in DECISIONS.md, and the plan in BUILD.md.
