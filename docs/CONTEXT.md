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
| Speech engines: voice activity, recognition, end of turn, Eileen's voice | Voice activity and end of turn are on `main` for Windows, not run with their real models yet; recognition has its sound features and its decoding on `main`, and the model behind them is still to come; the voice is being built |
| Speech models: one command that fetches and checks them | On `main` (`eileen-speech setup`); the whole download has not been run |
| Live run on the owner's PC | Not yet |

## Decisions that steer the work now

The full records are in [DECISIONS.md](DECISIONS.md) and [OWNER-DIRECTION.md](OWNER-DIRECTION.md).

- **Research first, then the better design** (2026-12-20). The first rule of
  [AGENTS.md](../AGENTS.md).
- **Any model that can drive the screen can be handed a task** (D97, 2026-12-20). OpenAI's Skydive
  is one of them; Eileen picks unless told which. "Stop" or "silence" ends the task through the
  model's own chat box or pause button, with ending its process as the fallback. A handoff never
  blocks Eileen. While the user is away: trust, and a receipt for every run.
- **Mesh is Eileen's own Rust node and link** (D96, 2026-12-13), so Claude on one computer can
  drive coding agents on another.
- **macOS is a v0.1 platform** (D90, 2026-12-12).
- **Every speech engine runs through `ort`** (D98, 2026-12-21), on Windows and macOS.
- **Any AI's name is a valid route, and everything saved says its format** (D102, 2026-12-23), so a
  new agent or a new version never makes old data unreadable.
- **The notes about you are Eileen's own** (D103, 2026-12-23), and Claude's format is one rendering.
- **An AI Eileen cannot stop before each action works on a copy** until you accept (D104, 2026-12-23).
- **Voice engines register by name** (D94), so a new voice model needs no change to the core.

## Merged lately

- **2026-12-20, starting Eileen for real.** `eileen run` starts the core (#634), makes the hooks
  endpoint and the dispatcher first (#641), and runs the Claude harness over one registry of
  sessions and folders (#657). Each session gets its own grounds (#630), the run-wide folders to
  protect (#648), exact model ids from the CLI's own list (#664) and a place in the run's job
  registry (#671).
- **2026-12-20, the brain and the voice.** The harness runs the brain's slots (#614); the core
  starts a crashed brain again (#616); speech plays, ducks, pauses and stops (#183); the speech
  process connects over a checked pipe (#596, #600) with a stand-in for the models (#603); "hey
  Eileen" (#609) and "go on" (#606) work in the core; the core sends the part of a reply meant for the
  screen to the HUD (#618), whose own process is not built.
- **2026-12-20, tools.** A small bridge of Eileen's own carries a Claude session's tool calls to
  the core (#570, #575, #576, #579).
- **2026-12-20, Linux.** The shell component's tray, mute and hotkeys send inputs for the core,
  and a sign-in entry can start `eileen run` (#625, #629, #661, #665, #666). `eileen run` does
  not start that component yet (#457).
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

## In review or being built

- #743, `wp2/shell-win-component`: `eileen run` starts the Windows tray and the mute hotkey.
- #744, `wp4/s1-speech-seams`: the joints that let slow engines run beside listening. On top of it:
  the recognizer's thread, the voice's thread, and the order of what is sent to the core.
- #735, `wp4/s1-speech-phonemes`: paused. The voice is now Phonon 31M, which needs no phonemes.
- `wp4/s1-speech-native`: one ONNX Runtime for Windows and macOS, opened by its full path.
- `wp1/clause-cut`: cutting a reply where a person would pause.
- #733 and #734: Eileen's own sockets and caller checks on macOS. Without them `eileen run` on a
  Mac serves neither the speech process nor Claude's tool calls.
- `wp13/audio-devices` and `wp13/local-time`: the Mac's microphone, speakers and time zone.

**The design for recognition and the voice** was chosen on 2026-12-21 from three independent ones
and then attacked by a critic. Each slow engine gets a thread of its own, so a slow or hung model
never blocks listening, the heartbeat or "stop". Every engine runs through one library, `ort`, on
Windows and macOS, and sherpa-onnx is dropped (D98, which replaces that part of D24 and D58). The
reason is that the core uses a confidence to decide when to doubt what it heard, and sherpa-onnx's
Rust interface gives none for streaming recognition. The voice is the one exception since
2026-12-23: Phonon 31M replaces Kokoro and runs through its maker's own pure-Rust crate, which
keeps its text handling and sampling up to date and adds no native library (D101).

## Next

1. Merge the list above.
2. Finish recognition and Eileen's voice, then join them into a speech process that runs without
   its stand-in.
3. Hand the real microphone and speakers to `eileen run`, and make the console say what is
   happening: loading, ready, muted, heard but not addressed, or a part that failed.
4. A first talk on the owner's PC with headphones. On open speakers Eileen would hear herself
   until echo cancellation is connected to the real devices.
5. Connect echo cancellation, then interrupting by voice. That completes S1; record its timings.
6. The same conversation on a Mac (WP13).
7. Mesh, which the owner put ahead of every package not yet started (2026-12-12), then the feature
   waves of [BUILD.md](BUILD.md) section 6: the desktop and apps, learning, the HUD, dictation and
   handing tasks to screen-driving models.

## Open questions for the owner

- May the four speech models (about 1 GB unpacked) be downloaded to a development machine, so that
  the engines are tested against them before the live run? Asked 2026-12-21.
- "Trust and receipts only" while away: for handed-off models only, as D97 applies it, or for
  Eileen's own Claude workers too?

## How this page stays true

- Whoever merges a batch of pull requests or takes an owner decision updates this page in a small
  pull request of its own. Feature pull requests do not touch it, so parallel branches never
  conflict over it.
- It holds only what is already public in this repository: no names, accounts or machine details.
- Keep it to one page: move what is old out of "Merged lately". Details belong in the
  [work package files](wp/), decisions in DECISIONS.md, and the plan in BUILD.md.
