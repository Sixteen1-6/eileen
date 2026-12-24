# Where Eileen stands

The one page to read before picking up work on Eileen: what it is, what works, what was decided
lately and what comes next. It changes after every batch of merges and every owner decision; the
last section says how. Where it disagrees with a file it links to, that file wins.

**Updated 2026-12-21**, just after #729 merged.

## What Eileen is

A voice-first AI layer for the whole computer, open source (MIT). You talk to it while you work,
with no wake word, and it does what you ask: opens and drives any app, starts Claude jobs that run
beside you, says what it is doing, and is faster the second time. An always-on Rust core makes the
decisions; the models run through each vendor's own signed-in CLI, on the plan you already pay
for. Windows 11 comes first, macOS is a v0.1 platform beside it (D90), and Linux follows.

The goal is to be better than the alternatives, not only equal to them: every part starts from
reading how the strongest open-source projects solve it, then takes the better design.

## What works today

**Eileen does not hold a live conversation yet.** `eileen run` starts the core and stops on
Ctrl+C. The pieces of the first conversation are being joined: CI now runs one from a recording,
with scripted stand-ins for the speech models and for Claude (#729).

That first conversation is **slice S1**: the real microphone and speakers, a mute key, one command
that needs no model, one interruption, one answer from the brain and one Claude job. 31 of the 39
steps that [docs/progress](progress/README.md) counts are merged as of 2026-12-21; the count grows
as parts open. No desktop or app work starts until S1 passes on the owner's PC.

| Part of S1 | State |
|---|---|
| Core: turn-taking, interruptions, jobs, restarting a crashed brain, words that were not meant for Eileen | On `main`, tested in the simulator |
| Runtime: the driver loop, the hooks endpoint, the dispatcher's pipes | On `main`, started by `eileen run` |
| Tray, mute hotkey (only a real press unmutes) | Built and tested on `main`; `eileen run` does not start them yet, which is being built |
| Claude: the brain's slots, a worker job, model names, each session's folders and tokens | On `main`; each tool call gets the permissions of the turn or job that made it, and one from a turn that has ended is refused |
| Microphone and speakers: the real device streams | On `main` for Windows (#724), not run on a device yet and not handed to `eileen run` yet; mixing, echo cancellation and playback are tested on recorded sound |
| Speech process: its pipe, turn detection's rules, a stand-in for the voice models | On `main`, started by `eileen run` and started again after a crash |
| Speech engines: voice activity, recognition, end of turn, Eileen's voice | Voice activity and end of turn are on `main` for Windows, not run with their real models yet; recognition has its sound features, its decoding and its own thread on `main`, and the model behind them is being built; Eileen's voice, Phonon 31M, is on `main` and has run with its real model on a Mac |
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
- **Eileen's voice is Phonon 31M** (D101, 2026-12-23), the leader of the open voices on Artificial
  Analysis's board, through its maker's pure-Rust crate. It replaces Kokoro.
- **Jobs write into `~/.eileen/jobs`** (2026-12-23), one folder per job named by date and topic,
  changeable in the settings, so one job's files never reach another unasked.
- **Voice engines register by name** (D94), so a new voice model needs no change to the core.

## Merged lately

- **2026-12-21, joining the pieces.** `eileen run` gives the harness the brain and model names of
  the settings (#674) and starts the speech process (#701). The harness records which turn or job
  each Claude session is on (#691), and the dispatcher reads that record, so Claude's tool calls
  are no longer refused (#699). A brain stopped during shutdown is not reported as a crash (#692).
- **2026-12-21, the first speech engine.** Silero voice activity for Windows, through `ort`, with
  its model checked by size and digest before it loads (#705, #706).
- **2026-12-21, tool calls and interruptions.** A tool call carries the CLI's own id for it (#697),
  and the harness refuses one whose turn has ended (#722), so talking over Eileen cannot leave an
  old request running. When the brain says a sentence was not for it, the core keeps the words
  greyed for 30 s and a click runs them (#708, #746); the HUD that shows them is not built.
- **2026-12-21, the speech parts.** The engine that hears when a turn has ended (#725), the
  features the recognizer listens to, matched against NeMo's own (#740), its decoding with a
  confidence for each turn (#741), and `eileen-speech setup`, which downloads the models, checks
  each file and goes on after an interruption (#726). Every engine runs through `ort` (#739).
- **2026-12-21, a whole conversation in CI.** `eileen run` plays a recording, tells the time by
  itself, answers a question through a scripted Claude and writes what it said to a file (#729).
  Flags open these routes for one run only, never for the everyday data folder.
- **2026-12-21, sound and the Mac.** The real microphone and speaker streams for Windows (#724).
  macOS is supported from 15.4, the first version where a caller's job can be proven (#737).

- **2026-12-23, the voice and listening.** Phonon 31M speaks behind the voice's slot, about 5 ms
  to the first sound on a Mac (#870). A reply is cut into spoken clauses where a person would pause,
  never inside a name, a date, a time or an amount (#875). The recognizer runs on its own thread, so
  a slow or hung model never blocks listening (#892).
- **2026-12-23, the Mac.** Eileen's own sockets and caller checks on macOS (#734, which includes
  #733), so the speech process and Claude's tool calls are served there too.
- **2026-12-23, names and formats.** Any AI's name is a route (#881), and every saved row carries
  a format number (#882). Mesh's encrypted link between two computers (#872).

## In review or being built

All are set to merge once GitHub's checks pass.

- #743: `eileen run` starts the Windows tray and the mute hotkey. While the icon cannot be shown,
  the hotkey only mutes.
- #885: the Mac's own microphone and speakers through Core Audio, and a check that native
  libraries are linked only there.
- #888: one ONNX Runtime opened by its full path on Windows, macOS and Linux x64, joined with the
  Linux loader already on `main`; sherpa-onnx is gone.
- #889: a normal `eileen run` uses the real microphone and speakers, and says plainly when a device
  is missing or refused. No test opens a real device.
- #890: the core takes its first step when a run starts, so the speech models begin loading at
  once and `--muted` holds from the first sample.
- #893: every end of turn reaches the core in order, with its own words.
- #897: what Eileen says next, on the voice's own thread; Phonon passes the voice test suite.
- #900: the console says what Eileen is doing: loading, ready, muted, a failure and its fix.
- #894: a small plan change for what the last checks found out of date.
- Being built: Nemotron, the recognizer, on ONNX Runtime with the real model.
- #735 (Kokoro's phonemes) is closed: Phonon reads plain text.

**The design for recognition and the voice** was chosen on 2026-12-21 from three independent ones
and then attacked by a critic. Each slow engine gets a thread of its own, so a slow or hung model
never blocks listening, the heartbeat or "stop". Every engine runs through one library, `ort`, on
Windows and macOS, and sherpa-onnx is dropped (D98, which replaces that part of D24 and D58). The
reason is that the core uses a confidence to decide when to doubt what it heard, and sherpa-onnx's
Rust interface gives none for streaming recognition. The voice is the one exception since
2026-12-23: Phonon 31M replaces Kokoro and runs through its maker's own pure-Rust crate, which
keeps its text handling and sampling up to date and adds no native library (D101).

## Next

1. Merge the list above and finish Nemotron.
2. Join the engines into a speech process that runs without its stand-in.
3. A first talk on a computer with headphones. On open speakers Eileen would hear herself until echo
   cancellation is connected to the real devices. Before it, the core must judge speech during a
   call by its audio frame, not by when the words arrive: today a stopgap keeps call speech private
   at the cost of missing some commands.
4. Connect echo cancellation, then interrupting by voice. That completes S1; record its timings.
5. The same conversation on a Mac (WP13).
6. The feature waves of [BUILD.md](BUILD.md) section 6: the desktop and apps, learning, the HUD,
   dictation and handing tasks to screen-driving models.

## Open questions for the owner

None right now.

## How this page stays true

- Whoever merges a batch of pull requests or takes an owner decision updates this page in a small
  pull request of its own. Feature pull requests do not touch it, so parallel branches never
  conflict over it.
- It holds only what is already public in this repository: no names, accounts or machine details.
- Keep it to one page: move what is old out of "Merged lately". Details belong in the
  [work package files](wp/), decisions in DECISIONS.md, and the plan in BUILD.md.
