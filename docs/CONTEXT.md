# Where Eileen stands

The one page to read before picking up work on Eileen: what it is, what works, what was decided
lately and what comes next. It changes after every batch of merges and every owner decision; the
last section says how. Where it disagrees with a file it links to, that file wins.

**Updated 2026-12-21**, just after #674 merged.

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
Ctrl+C. The pieces of the first conversation are built and tested one by one and are being joined.

That first conversation is **slice S1**: the real microphone and speakers, a mute key, one command
that needs no model, one interruption, one answer from the brain and one Claude job. 25 of the 31
steps that [docs/progress](progress/README.md) counts are merged as of 2026-12-21. No desktop or app
work starts until S1 passes on the owner's PC.

| Part of S1 | State |
|---|---|
| Core: turn-taking, interruptions, jobs, restarting a crashed brain | On `main`, tested in the simulator |
| Runtime: the driver loop, the hooks endpoint, the dispatcher's pipes | On `main`, started by `eileen run` |
| Tray, mute hotkey (only a real press unmutes) | On `main` |
| Claude: the brain's slots, a worker job, model names, each session's folders and tokens | On `main`; giving its tool calls their permissions is in review |
| Microphone and speakers: the real device streams | Not built; mixing, echo cancellation and playback are tested on recorded sound |
| Speech process: its pipe, turn detection's rules, a stand-in for the voice models | On `main`; not started by `eileen run` yet |
| Speech engines: voice activity, recognition, end of turn, Eileen's voice | Voice activity is built and in review; the others are not built |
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
  the core (#570, #575, #576, #579). Every such call is refused until `wp2/run-origins` merges.
- **2026-12-20, Linux.** The shell component's tray, mute and hotkeys send inputs for the core,
  and a sign-in entry can start `eileen run` (#625, #629, #661, #665, #666). `eileen run` does
  not start that component yet (#457).
- **2026-12-21.** `eileen run` gives the harness the brain and model names of the settings (#674).

## In review or being built

- #691: a record of which turn or job each Claude session is on. Next, the dispatcher reads it, so
  a tool call gets the permissions of the turn that made it (`wp2/run-origins`).
- #692: a brain stopped during shutdown is no longer reported as a crash.
- `amend/call-tool-use-id`, then `wp3/late-calls`: a tool call that arrives after the user
  interrupted it is refused by its own id.
- `wp2/run-speech`: `eileen run` starts the speech process.
- `wp1/brain-ignore`: what the core does when the brain says a sentence was not meant for it, or
  that it is not sure.
- `wp4/s1-speech-vad`: the first speech engine, Silero voice activity, for Windows.

## Next

1. Merge the list above.
2. Run a whole conversation in CI against stand-ins for Claude and the voice models.
3. Build the real microphone and speaker streams for Windows.
4. Finish the speech engines for Windows: recognition, end of turn, a voice, and the command that
   downloads their models.
5. Run slice S1 live on the owner's PC and record its timings.
6. Mesh, which the owner put ahead of every package not yet started (2026-12-12), then the feature
   waves of [BUILD.md](BUILD.md) section 6: the desktop and apps, learning, the HUD, dictation and
   handing tasks to screen-driving models.

## Open questions for the owner

- "Trust and receipts only" while away: for handed-off models only, as D97 applies it, or for
  Eileen's own Claude workers too?

## How this page stays true

- Whoever merges a batch of pull requests or takes an owner decision updates this page in a small
  pull request of its own. Feature pull requests do not touch it, so parallel branches never
  conflict over it.
- It holds only what is already public in this repository: no names, accounts or machine details.
- Keep it to one page: move what is old out of "Merged lately". Details belong in the
  [work package files](wp/), decisions in DECISIONS.md, and the plan in BUILD.md.
