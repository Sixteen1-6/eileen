# WP1: Core logic, replay and simulation

The living plan for work package 1 of [BUILD.md](../BUILD.md) section 6.3: the core, the recording
format, the replayer and the simulator. The agent doing the work keeps it current.

## Goal

The core as a pure state machine, `Core::step` of section 3.3.3, with the recording format, the
replayer and the deterministic simulator that test it.

The first pull request is a minimal core that WP2 can wire for slice S1: turn-taking, barge-in
with pause-then-decide, the addressee gate with the name and the follow-up window, fast-path
dispatch through the `IntentResolver` port (a scripted fake), one brain turn, one job, mute and
completion announcements, with simulation tests that include "stop" while Eileen speaks.

The first follow-up, `wp1/speech-life`, adds the speech process's life (start, a missed heartbeat
or a late `Ready`, an exit, the backoff, and replies on the HUD while speech is down or the
microphone is muted) and merges before WP2's `wp2/speech-transport` (D83). The rule for turns
heard late follows in `wp1/speech-late` once WP4's first part adds `SpeechStarted.replayed`.

Then the full core (the addressee gate of section 2.8, intent dispatch, the fact path, `Act` jobs,
the brain turn, jobs, sessions and the warm pool, memory admission, the permission gate, approvals,
announcements, input leases, the journal, the settings flow, the regret window, forget, route
proposals and the first-run state machine), `eileen-record`, `eileen-replay` with strict and
scenario modes, and `eileen-sim` with the world of section 4.7, its eight profiles and all 16
invariants. The machine profile's core part and the speaker gate wait for WP0's
`wp0/machine-contracts`; the D77 parts wait for WP7's amendment of section 3.3.13.

## Branch, dependencies and files

- Branch: `wp1/<topic>`.
- Depends on: WP0 phase A. Wave: W1. Desktop: no.
- Owns: `crates/eileen-core`, `crates/eileen-record`, `crates/eileen-replay`, `crates/eileen-sim`,
  `scenarios/feel/`, `scenarios/jobs/`, `scenarios/first-run/`, `scenarios/machine/`, the fuzz
  targets `recording`, `expected_trace`, `sim` and `shell_command` with their corpora and
  regressions, and this file.

## Done when

The acceptance list of BUILD.md section 6.3, items 1 to 17, each recorded under Progress with its
evidence when it holds. The lines below are reminders; the full text in BUILD.md is the bar.

1. All 16 invariants hold on the PR seed set and on 30 minutes of random seeds per profile, each
   proved by a hand-written scenario that breaks a fake.
2. `turn::exhaustive` passes at depth 6 within the PR budget, and at depth 12 nightly.
3. A proptest-state-machine reference model of the job lifecycle agrees with the core
   (`tests/it/job_model.rs`).
4. Barge-in in simulation: onset to pause within 96 ms of virtual time plus one callback, the
   right heard prefix, and resume after a backchannel.
5. Approval safety: text from a tool result, a worker, `eileen say` or a video never approves; a
   tier-2 call needs the action word in the window, physical input or a matching pending ask.
6. Turn authority and the permission table: the `claude_tool_tier`, git, `url_vouched` and
   `observed_source` table tests, and `shell_command` fuzzing clean for 10 minutes.
7. Two speeds: a deep answer that arrives while the user talks goes to the HUD only; one that
   arrives in silence is spoken once.
8. Memory admission: a queued agent's spoken reason, the paging rule, "start it anyway", the 1 GB
   commit floor, the drop order and the per-job memory limit.
9. A recorded run replays in strict mode with no divergence, a router change reports the first
   divergent event, and scenario mode survives an extra minted ID.
10. `scenarios/feel/`, `scenarios/jobs/` and `scenarios/first-run/` replay green.
11. `eileen-core` has no build dependencies, and in its normal dependencies depends, of
    Eileen's crates, only on `eileen-contracts`, `eileen-stdx` and `eileen-trace`, and of
    third-party crates only on `tracing` and `serde_json` (check 24, D84).
12. The learning decisions in the core, in simulation: facts and their retirement, aliases,
    exact repeats, `rung_skipped`, forget, the `[match]` block, follow-ups, speech levels and calls.
13. Scenario mode: timers and playback synthesized, brain turns keyed by transcript digest and
    occurrence, hooks replayed in sequence, an unanswered effect reported rather than hung on.
14. The reserved job kind: a `jobs_dispatch` of kind `ml_project` is refused with
    `JobKindUnavailable` before routing and admission.
15. The speaker gate never refuses for voice without a passing `SpeakerBar`, stays in shadow until
    300 clean turns, and turns itself off after three false rejects.
16. The machine plan, table-tested over WP0's three fixture machines and in simulation, with
    `scenarios/machine/` green.
17. Notes and receipts (D77): the `Notes` rows of `claude_tool_tier`, `url_vouched`, the `[notes]`
    block, forget recycling, induced-template `[match]` blocks and receipts.

Every pull request also meets the rules section 6.1 sets for every package.

## Progress

- `wp1/minimal-core` (#130, merged): the minimal core slice S1 wires. `eileen-core` gains `turn` (a
  pure, cloneable turn-taking machine), barge-in with pause-then-decide, the addressee gate's
  rules 1, 3 and 4 in minimal form, fast-path dispatch through `IntentResolver::resolve` with
  mute, unmute, stop, cancel, "go on" and "what time is it" answered by the core, one brain turn
  spoken clause by clause, one job with a cold worker session and fail-closed hook answers,
  mute, the attributed completion announcement, its spans, and `Core::snapshot` from the live
  state. `eileen-sim` gains the parts that answer the core (the speech process, the playback
  device in 10 ms callbacks, a scripted brain and scripted workers), `SimResolver`, timers drawn
  from the world's pending timers, an incremental span collector for invariant 13, and the
  slice tests `eileen-sim::it::slice::*`. Acceptance 4 (barge-in in simulation) is shown by
  `stop_while_eileen_speaks_ducks_pauses_and_stops_within_the_decision` and
  `a_backchannel_resumes_from_the_paused_sample`; the exhaustive enumeration
  (`wp1/turn-exhaustive`) builds on `turn::Turns` next. "What time is it" speaks the offset of
  `CoreConfig.local_time` in force at the turn's wall time (section 3.3.3 as #134 amended it),
  shown across the United States' daylight-saving changes of 2026 by
  `eileen-core::clock::tests::the_hour_moves_at_a_daylight_saving_change`. The crate keeps
  `tracing` and `serde_json` as its only third-party dependencies and has no build dependencies
  (check 24 as #134 amended it, D84). It follows #134 and builds on it.
- `wp1/speech-life` (#141, merged): the core's half of the speech process's life (section 6.3 as #134
  and #146 amended it, D81, D83), which merges before WP2's `wp2/speech-transport`. `eileen-core` gains
  `life`: `Sidecar(Speech, Start)` on the first step; `HangDumpThenKill` then `Restart` when no
  `Ready` comes within 120 s of a `Start` or `Restart`, or no `Heartbeat` for 5 s from that
  `Ready` or the latest `Heartbeat`; `Restart` alone after an `Exited`; after a kill, `Restart`
  waits for the step and for the killed process's `Exited`, but for that `Exited` at most 10 s
  from the kill (`EXIT_WAIT_NS`); each `Restart` after a
  backoff step of 1 s doubling to 60 s, back to 1 s once the process stayed up a minute after
  its `Ready`; and `SidecarRestarted` on the bus with the reason. It gains `hud`: the HUD state
  with `MicState::LoadingSpeech`, `SpeechRestarting`, `Muted` or `Listening`, sent when it
  changes, and the line that carries every reply Eileen cannot say aloud (speech down, the
  microphone muted, a `SpeakDone` with no clause, the part of an utterance not synthesized when
  speech went down, what the user had not heard of an utterance muting stopped, and the rest of
  a brain reply after any of these), at most 4 KiB, added to only by the message it belongs to.
  A turn open when speech goes down is dropped and its late `EndOfTurn` never routed, and
  announcements wait while Eileen cannot speak. `eileen-sim`'s speech
  part answers `Start` and `Restart` with `Ready` after a 2 s load and pings with a `Heartbeat`
  every second, and takes injected hangs, crashes and loads that never finish; invariant 8,
  `children_restart_with_bounded_backoff`, is checked after every step. Tests:
  `eileen-core::life::tests::*` (the backoff sequence), `eileen-core::tests::life::*` (the two
  deadlines, an exit, the backoff's reset, replies on the HUD), `eileen-core::turn::tests::*`
  (`speech_lost`), `eileen-sim::invariants::tests::invariant_8_*` and five
  `eileen-sim::it::slice` tests plus a load that never finishes and a crash mid-answer.
- `wp1/turn-exhaustive` (#149, merged): acceptance 2 and 4. `eileen-sim::exhaustive`
  enumerates every sequence of section 4.7's eleven turn-taking inputs (speech start, speech end, end of turn,
  clause ready, playback tick, mute, unmute, brain text, backchannel, other audio, physical
  input) through the real `eileen_core::turn::Turns`, to depth 6 on pull requests, from five
  starts: idle, speaking the first clause of a streaming reply, paused by a barge-in, and two
  that run the clock to just before the 600 ms decision deadline (a pause, and a duck that
  never paused), so the timer's resume and unduck are enumerated. A bench plays the core's
  part around `Turns` for these inputs and the parts that answer it (a device that takes 32 ms
  of samples a tick and reports its position, a speech process that readies a clause at a
  time, the user's speech as one barge-in window a tick while captured, the decision timer at
  its own instant inside a tick), and checks invariants 2, 3, 9 and 10 after every input.
  States are pruned by a 64-bit FNV-1a hash of everything that can change what follows, with
  times taken as ages, which is why `Turns` now derives `Hash`. The search returns the facts
  it reached (phases, duck, pause, mute, capture off, a mute mid-utterance, a reply on the HUD,
  a callback across clauses, an utterance spoken to the end, a heard prefix told, a
  backchannel resume, and both deadlines), and `it::turn::exhaustive` asserts every one is
  reached and pins each start's state and input counts at depth 6. A broken machine (no duck,
  no pause, the whole reply told to the brain, capture left on when muted, a mute ignored, an
  utterance over another) is caught with a shortest counterexample
  (`eileen-sim::exhaustive::tests::*`). Invariants 2 (`barge_in_pauses_in_time`), 3
  (`heard_prefix_matches_playback`) and 9 (`nothing_sounds_while_muted`, its mute and
  microphone parts) are named functions in `eileen-sim::invariants`, each a watch the
  enumeration carries in its states, with hand-built violating traces
  (`invariants::tests::audio::*`); invariant 10 runs on the same watch as before. Invariant
  2 measures onset to silence from the user's `SpeechStarted` and judges a pause's 600 ms at
  every record, its resume included; invariant 9 learns a mute from the user's request as well
  as the core's announcement and wants capture off within one 10 ms frame. `Turns::set_mute`
  now announces an unmute before its earcon, so no earcon sounds inside a mute. A world keeps
  an audio trace (inputs, effects, and each callback's samples while the device holds an
  utterance and the first callback after) for tests and replays of invariant 3
  (`World::record_audio`). `eileen-sim::it::barge_in`
  shows acceptance 4 through the real core: onset to silence within 96 ms plus one callback,
  the heard prefix the brain is told equal to the scripted sentence cut at the samples handed
  to the device, and a backchannel that resumes from the exact paused sample, with invariants
  2, 3 and 9 holding over each trace. The two gaps it first asserted with a `FIXME`, a stop
  with no pause first telling a prefix a character short (#151) and Eileen speaking on while
  another app uses the microphone (#152), are both closed below. The nightly hook:
  `nightly.yml` runs every test with `EILEEN_EXHAUSTIVE_DEPTH=12`; the test reads the variable
  (`eileen_sim::exhaustive::DEPTH_ENV`) and runs depth 6 without it.
- `wp1/record` (#155, merged): `eileen-record`'s formats, store, reader, writer and trim
  (section 3.3.16). `line::encode` and `line::decode` write any contract value as one line of JSON with each
  string over 1 KiB in the blob store, through `record::stub_blobs` and `resolve_blobs`;
  `writer::Writer` and `reader::Reader` write and read a recording's `RecordLine`s, each line
  bounded at 1 MiB, a cut-off last line reported as `Truncated`, CRLF endings and blank lines
  read. `blob::BlobStore` keeps `blobs/<2 hex>/<hash>.zst`, named by BLAKE3 (pure) and
  zstd-compressed, with a `<hash>.refs` count beside it: one reference per stub a writer wrote,
  and `reader::release_blobs` releases a deleted recording's references, deleting each blob
  with its last, reading the whole recording before it releases anything. The store takes an
  exclusive lock on `blobs/.lock`, syncs each file before renaming it into place, rewrites a
  blob that does not hash to its name on the next put of its bytes, and reads a damaged count
  as `blob::UNKNOWN_COUNT`. A line that fails to write, is nested past `line::MAX_DEPTH` or is
  refused by the output part way keeps no reference the file does not hold. `trim::trim` keeps
  the inputs of the chosen turns and jobs (`trim::Selection`), the latest setup input of each
  kind before them (`trim::setup_kind`), the unclaimed setup inputs among them and each kept
  hook input's answer. Tests: `eileen-record::it::round_trip::*` (property tests through the disk store, the
  crate doc's promised inverse), `eileen-record::it::trim::*`, `eileen-record::it::blobs::*`
  (the reference count), `eileen-record::blob::tests::*`, `eileen-record::line::tests::*`, and
  the `recording` fuzz target's `fuzz_entry` with its seed corpus, replayed by
  `eileen-record::it::fuzz_corpus::*`. `eileen record` itself stays a stub until the runtime
  wires the flight recorder.
- `wp1/sim-world` (#160, merged): the world and profiles of section 4.7, with no change to the core.
  `eileen-sim` gains `pc`, the simulated PC: available memory, commit headroom and paging (pages
  in proportion to how far available memory is under the profile's floor), read into
  `Input::Memory` every 5 s as section 2.5 samples it, with Eileen's own share (the core, each
  running brain process, the speech process while it runs and each live worker session, at
  section 4.4's figures), and `MachineEvent::Load`'s fields as section 3.3.17 pins them: the
  CPU's busy percent, `PowerState` (`has_battery`, `on_battery`, `battery_saver`, so a laptop on
  mains differs from a desktop) and `build_slot_held` (a window in the profile); and a heavy app
  that opens, grows to its peak, holds it and closes. It gains `faults`, the world's fault
  points through `eileen_stdx::buggify`, switched per run from the seed (a runtime switch): the
  brain stalls (nothing for the profile's `stall_ms`, then its whole answer, with no interrupt
  heard until then) or fails, the speech process crashes or hangs at a heartbeat or loads 10 s
  slower, a worker session stops part way or runs 5 s late, and the slow bus subscriber skips a
  drain. Every fire is a `FaultRecord` with its step's `seq`; a replay fires exactly those
  records and refuses a site the world cannot fire, and a test can fire a site every time it is
  reached (`Faults::every`). The brain's pace (a first-text delay with jitter, the delta pace,
  how often an unscripted reply dispatches a job) comes from the profile, drawn from a fourth
  random stream. The fake brain keeps one process per slot with its own instance number, stamped
  on its `Ready`, deltas and `TurnDone`: `Start`, `Recycle` and `Promote` start a process with
  the next number, `Stop` ends one with `Exited`, each holds the profile's brain memory while it
  runs, and a stall in one slot holds up only that slot, so a fallback can answer while the
  stalled primary is silent. The core sends only to the primary today, so the per-instance
  fallback of invariant 15 is shown at the part (`parts::tests`) and waits for the core's
  fallback to be shown through it. The generator draws activity (other audio starting and
  stopping, physical input, another app taking the microphone) and takes the profile's barge-in
  chance. Profiles: `default`, `barge-in-heavy`, `many-jobs`, `flaky-sidecars`, `media-playing`
  and `low-memory`, with `profile.schema.json` regenerated. `cargo xtask sim` with no arguments,
  and CI's simulator step, run the pull request seeds of every profile, as `it::pr_seeds` does,
  whose tests and coverage list come from one seed list. Tests: `eileen-sim::pc::tests::*`,
  `eileen-sim::faults::tests::*`, `eileen-sim::parts::tests::*` (the brain's pace, its stall and
  its failure, a stall in one slot not holding up another, promotion, a slow load),
  `eileen-sim::world::tests::the_fault_points_written_here_are_exactly_the_known_sites`,
  `eileen-sim::cli::tests::*`, `eileen-sim::profile::tests::*`, `eileen-sim::inputs::tests::*`,
  `eileen-sim::run::tests::a_run_with_faults_replays_with_exactly_its_fault_records`,
  `eileen-sim::it::world::*` (the readings, the heavy app paging and closing, the CPU and power,
  media at the start, a stalled brain's late answer never spoken, and each fault breaking its
  part through the real core), `eileen-sim::it::regressions::*` (a run with faults written as a
  `SimRegression` file and replayed from it), and `eileen-sim::it::pr_seeds::<profile>::*`,
  every pull request seed of every profile, doublechecked.
- `wp1/jobs` (#163, merged): section 6.3's jobs, first half; acceptance 14, the registry half of
  acceptance 3, and invariants 4, 5 and 12 in the core. `eileen-core` gains `lifecycle`, a
  pure, cloneable `Registry` the core keeps: the eight states and one graph of steps (`Step`,
  `lifecycle::legal`), so every job ends in exactly one terminal state; names of two to four
  words given at accept; slugs collision-checked against seven days of jobs, kept or dropped
  to make room; fan-out children named "agent one" to "agent eight" with ordinals in accept
  order, counted on the parent so a dropped child never frees its number; the approval
  deadline and the jobs past it; cancel targets by id, slug, name or ordinal, the newest
  unfinished job first; a restart that interrupts every unfinished job; and the checkout of a
  coding job whose repository is an absolute path, in place behind `refs/eileen/<job id>` when
  it works alone and in a worktree `worktrees/<repo hash>/<slug>` on `eileen/<slug>`
  otherwise. The core does not send that checkout yet (see the decisions below). A
  `jobs_dispatch` of `ml_project` is refused before routing and admission (`user_error`): the
  `UserError` `JobKindUnavailable` goes on the bus, and its sentence is the call's error
  result. The core's first step, and only that one, emits `JobInterrupted` and the row of each
  job the snapshot held unfinished, and every ID the core mints carries a timestamp after the
  last one's, kept in the snapshot as `minted_ms`, and no earlier than the input's wall-clock
  millisecond, so no ID repeats across a restart, even from an older snapshot. Tests:
  `eileen-core::it::job_model::the_registry_agrees_with_the_reference_model` (the registry
  half of acceptance 3, proptest-state-machine), `eileen-core::it::job_model::*` (slugs over
  seven days and after a job is dropped, ordinals after a child is dropped),
  `eileen-core::lifecycle::tests::*`, and `eileen-core::tests::jobs::*` (acceptance 14, the
  restart, speech going down and up with a job running, slugs, the folder a coding job works
  in, cancel by name and ordinal). The `Core::step` half of acceptance 3 follows below in
  `wp1/job-model`.
- `wp1/job-steering` (#165, merged): section 6.3's jobs, second half. The core runs many jobs
  at once (at most 16 live worker sessions, `job::MAX_LIVE`). `jobs_dispatch` takes `fanout` 1
  to 8: a fan-out is a parent job with no session, which takes the focus, and one child per
  worker ("agent one" to "agent eight"), each with its own cold session, the whole task in
  `compete` mode and its own sub-task in `split` mode (one per worker, or refused); the parent
  runs with its first child and ends once after its last, completed when any child completed
  and announced once ("Flaky login tests is done: 2 of 3 agents finished."), cancelled with
  its children when the user cancels it, and cancelled by the source that cancelled its last
  child when the user cancelled each child. The router (`Core::route_for`) takes an override the
  brain passed on (model, then depth, then route), recorded on the job with the user's words
  (`override_words`), then the kind's policy, then the depth's model, and says why in
  `JobAccepted.reason`. `lifecycle::Registry::pick` names a job by section 2.5's order: an
  explicit id, slug, ordinal or name; a kind word ("the render"); a route word ("Claude's
  job"); then for a pronoun the job just announced, the focus job and the most recent; several
  fitting jobs with none in focus mean one question. The focus moves to a new job, a fan-out's
  parent, a job the user follows, steers or reroutes, and off a finished one to the newest
  unfinished job outside a fan-out, with the rows whose focus changed. `jobs_control` (from
  the brain's turn in flight, as `jobs_dispatch`) steers (an interrupt, then the words as a new
  user turn to the bound session; before the bind the words go with the task; a worker that
  already owes eight turns is told nothing, and the brain hears that it is still catching up),
  reroutes (a new job with the same task, name, ordinal and working folder on the model asked
  for, then the old one cancelled), focuses and cancels; a spoken "cancel" with words names
  its job the same way and says "I can't find that job." when none fits. App tasks: the apps
  sidecar's `RenderStarted` opens a running job named "the render" with no session,
  `RenderProgress` becomes `JobProgressed` with the percent on the row, and `RenderDone` ends
  it with the usual announcement. `eileen-sim`'s workers answer `Prompt` and `Interrupt`, a
  test can lengthen their work (`World::set_worker_ms`), the scripted brain can call
  `jobs_control` (`BrainReply::controlling`), and `SimResolver` reads "cancel" followed by a
  job's words.
  Tests: `eileen-core::lifecycle::tests::*` (pronoun and ordinal resolution, focus moves,
  successors, progress), `eileen-core::tests::steering::*` (fan-out children and split mode, a
  fan-out's one end, its cancel and the source of its cancel, focus moves, steer reaching the
  bound session and refused past eight owed turns, reroute, the router, spoken words naming
  jobs and the question, the render as an app task and its cancel),
  `eileen-core::tests::jobs::*` (a second job running beside the first), and
  `eileen-sim::it::jobs::*`: three parallel jobs side by side with a steer and a cancel, and a
  fan-out of three whose agent two moves to a stronger model and which ends once, the bases
  of `scenarios/jobs/`'s three parallel jobs and reroute. Still open from section 6.3's jobs:
  the simulator's checks of invariants 4, 5 and 12, narration for the focus job, the one spoken
  sentence on how a compete run's results differ (it needs the brain's completion turn; the
  parent says Eileen's own count until then), worktrees for a coding fan-out's children
  (`FIXME(#5)`), and the scenarios themselves once `eileen-replay`'s scenario mode runs them.
- `wp1/job-steering` again (#175): the review of #165. The router counts a depth as the user's
  override only when the user said it (the brain turn's L1 override, kept on the live turn, or
  a reroute's); a depth the brain chose, as it does for every deep answer, picks the depth's
  model after the kind's policy, with no `override_words`. A deep answer at deep depth takes
  `routing.deep`'s route and model. A policy naming a route v0.1 does not run falls back to
  Claude with the depth's model and says so, and a route asked alone is the reason given. A
  fan-out's parent settles from a tally kept beside the registry, so finished children dropped
  to make room still count, and a cancelled fan-out ends its children first and itself last.
  `job::MAX_LIVE` is kept in `start_worker` alone, and a reroute ends the old session before it
  starts the new one. A reroute carries what the user told the old worker (`Live.told`) and the
  old job's taint; the bind cuts the task, never the words. A steer to a fan-out names the
  agents still catching up. An ordinal picks the fan-out in focus as a name does; route words
  and the focus pass over an app's own render; a render cancelled through `jobs_control` says
  the app goes on; and renders end lost when the apps sidecar exits. `job.rs`, `lifecycle.rs`
  and `tests.rs` were split under check 16's 800 lines (`router.rs`, `worker.rs`,
  `lifecycle/pick.rs`, `lifecycle/tests.rs`, `tests/barge_in.rs`). Tests:
  `eileen-core::tests::router::*`, `eileen-core::tests::fan_out::*`,
  `eileen-core::tests::apps::*`, `eileen-core::tests::refusals::*`, and the new cases in
  `eileen-core::tests::steering` and `eileen-core::lifecycle::tests`.
- `wp1/deep-answer` covers acceptance 7 (section 2.3). A deep answer replaces the dispatching
  turn's fast reply if its first clause has yet to arrive. The core speaks up to two sentences
  once, in quiet, and leaves the details on the HUD; sentence ends count through closing
  quotes, brackets and Markdown marks. A user already talking while the request is current
  keeps the floor, and the answer goes to the HUD only. An answer that arrives while Eileen speaks, that has no spoken part,
  or that comes within 20 s of an unrelated request leaves a short notice about the panel for
  the next second of quiet instead. Focusing or steering the job keeps it relevant. Closing
  or replacing the panel cancels its notice, as does losing speech or muting, and a closed
  panel stays closed through later HUD changes. The panel has 32 KiB after JSON escaping and
  the completion event keeps the whole result. A blank result leaves the panel intact and
  adds a hint that the lookup found no answer.
- A deep answer uses one worker until the core can combine several workers' results, so a
  deep fan-out is refused before any worker starts. With anticipation enabled, the latest
  requested answer permits one extra lookup when the five-hour usage from the latest rate
  limit event is known and below the configured limit (50 percent by default); the core keeps
  that usage in the snapshot. Its hint uses a HUD suggestion so a reply streaming on the
  fallback line stays whole. The simulator exercises these cases in
  `eileen-sim::it::jobs::deep_answer`, with `World::with_config` for opt-in. The answers cache
  and refinements from it belong to acceptance 12.
- `amend/wp1-speech-reload` again (#188), from review of #146's merged text.
  Section 6.4 has `wp2/speech-transport` answer `HangDumpThenKill` with the kill alone, and
  spawn the process again only on the core's `Restart`, as section 6.3 and D81 have it; #178's
  wording read as a kill and a restart, which would have loaded the models twice for every
  hang. Sections 2.13, 3.3.16 and 6.3 treat the minimal core's snapshot as a resume snapshot
  (Surprises below) and name the contracts amendment that lifts the start-only rule for strict
  replay (item 4 of Next). The clause that a backoff step longer than 10 s is kept in full when
  the kill's `Exited` never comes gains its tests:
  `eileen-core::tests::life::a_kill_whose_exit_never_comes_keeps_a_16_s_step_in_full` (five
  kills in a row: no restart at 10 s, a restart at 16 s) and
  `eileen-core::tests::life::a_kill_whose_exit_never_comes_restarts_at_10_s_after_a_4_s_step`
  (three kills in a row: no restart at the 4 s step, a restart at 10 s).
- `amend/wp1-job-pronouns` (#190), which #165 asked for. Section 2.5 now gives the order
  `Registry::pick` implements: an explicit name, slug or ordinal; a kind word, never a fan-out's
  child; a route word, never a child, an app task or an `Act` job; then for a pronoun or no job
  words the job just announced, the focus job and the newest job outside a fan-out; two or more
  remaining candidates mean one question. It listed the announced job last, after the focus job,
  which would always have won. Section 3.3.4 lists `CancelSource` and plans `Typed`: a cancel
  asked for in a turn takes the variant named like the turn's `TurnSource`, else `Voice`
  (item 4 of Next).
- `amend/wp1-job-pronouns` again, from review of #190's merged text. Section 2.5's order holds
  over unfinished jobs only for a cancel, focus, steer, reroute or interrupt; a request about
  what a job did (a status question naming a job, `ShowChanges`, `Keep`, `Undo`, "why did you
  do that?") follows it over jobs that include finished ones, so "undo that" right after a
  coding job's completion is announced undoes that job, not the focus job. The announced job's
  window runs to when the request was heard, not to when the brain's call arrives. Section
  3.3.4 maps a turn's source to `CancelSource` in an exhaustive match (`Scenario` and
  `FirstRun` as `Voice`, no variant for `ClaudeSession`, `JobEvent` and `Connector`), says a
  cancel from a CLI turn is recorded as `Voice` today as well as a typed one, and keeps a
  provisional D79 line. Item 4 of Next covers the source of a cancel.
- `wp1/mic-in-use-elsewhere` (#152): section 2.8's call rule. On `MicInUseElsewhere(true)`,
  `Turns` stops playback and cancels synthesis. Capture and the user's mute setting stay as
  they were. Only speech beginning with the name or a calibrated alias reaches the resolver.
  Its transcript stays off the bus and out of job overrides, even across microphone release.
  The HUD shows the unheard words and the rest of the reply. The routing cue stays until the
  first clause arrives. A delayed mute stops capture with only the HUD as confirmation.
  The latest job notice uses the job row when the reply line is busy. Three counters keep
  completions, failures and jobs Eileen lost track of for one summary after release and a
  second of quiet. `MicInUseElsewhere(false)` allows new speech when unmuted and ready.
  The core tests are in `tests::calls`, `tests::router`, `announce::tests`, `addressee::tests`
  and `turn::tests`. In `eileen-sim::it::barge_in` playback stops, unnamed and trailing-name
  commands do nothing, an alias works on replay after a crash and a fresh request plays aloud.
  The world checks invariant 9 by turn ID at every step, even without an audio trace.
  `world::tests::invariant_9_catches_a_silent_route_without_a_leading_name` injects a bad
  fast-path route. The regressions `muted-call-partial.toml` and `muted-call-speech-end.toml`
  cover a second start after unmute for an ID first seen while muted. The new step in
  `turn::exhaustive` alternates taking and releasing the microphone. Invariant 9 catches
  continued playback on the next tick.
- `wp1/heard-prefix-stopped` (#151) covers a stop between playback reports. Muting or
  interrupting still stops playback and cancels synthesis at once. The device's `Stopped`
  position sets the character count, the prefix for the next brain turn and the rest for
  "go on" or the HUD. A confirmed pause already gives the exact position.
  `eileen-core::turn::tests` covers a stop across clauses and a stale drain. The world tests
  in `it::barge_in` check mute and a one-window interruption against the device's callbacks
  with invariants 2, 3 and 9. Both played "Rivers car" where the last `Played` covered only
  "Rivers ca". Replaying `regressions/heard-prefix-151.toml` runs the device's callbacks
  between recorded inputs. Substituting the last periodic position fails invariant 3.
  The world also holds back a stop report through the deadline and checks that a reply
  shown while muted stays on the HUD after unmuting.
- The exhaustive bench confirms a pause through `Turns::device_paused` just as the core
  does. Both paused starts settle an interruption before the stop report. A pause before
  the first clause is ready holds it at sample zero, the case the depth 8 search found.
  The search hashes the drain boundary and the text left for "go on", which excludes a
  fully heard last word. Across the five starts the depth 6 totals change from 4,388 states
  and 31,955 inputs on `main` to 4,435 states and 32,318 inputs. Both decision deadlines
  still fire 11 times each. Depth 8 covers 16,755 states and 163,086 inputs.
- Merging `main` into `wp1/mic-in-use-elsewhere` after #236 joins the call rule to the stop
  report. A call stops playback and cancels synthesis at once, as a mute does, and marks the
  reply in flight. Once `Stopped` or the 100 ms deadline fixes the position, the unheard part
  leads the HUD and the rest of the reply follows it there. A stop already owed when the call
  starts keeps its rest for "go on", and the request waiting on it answers on the HUD. A call
  turn waiting for the stop report keeps its words only until the brain turn is sent, and its
  thinking cue outlasts release. A "go on" asked during a call stays on the HUD even when the
  report arrives after release.
  `tests::calls::a_call_stops_playback_and_moves_the_unheard_reply_to_the_hud` now waits for
  the report, `turn::tests::a_call_cancels_a_pause_and_blocks_new_speech_and_earcons_until_release`
  settles an unconfirmed pause through it, and four tests cover the combination:
  `tests::calls::a_call_starting_while_a_stop_report_is_owed_answers_the_waiting_request_on_the_hud`,
  `tests::calls::a_call_request_waiting_for_a_stop_report_keeps_its_cue_across_release`,
  `tests::calls::a_go_on_during_a_call_stays_on_the_hud_when_the_stop_report_comes_after_release`
  and `eileen-sim::it::barge_in::a_call_while_a_stop_report_is_owed_keeps_the_exact_prefix_and_the_reply_silent`.
  `regressions/heard-prefix-151.toml` gains a `SpeechStarted` before each final, since the
  core now routes a final only for the turn it is hearing. The microphone step meets the
  bench's pause acknowledgment and its hashed drain boundary and rest, so the two paused
  starts reach more states at depth 6: Speaking 1,435 to 1,437 states, Paused 1,919 to 1,957
  states and 14,904 to 15,024 inputs, PausedDecisionDue 2,120 to 2,222 states and 16,596 to
  17,436 inputs. Idle and DuckedDecisionDue are unchanged. Across the five starts the totals
  go from 7,617 states and 57,240 inputs on this branch, and 4,435 and 32,318 on `main`
  without the microphone step, to 7,759 states and 58,200 inputs.
- `wp1/job-model` covers the pronoun rules of #190. In `tests::steering`, "cancel it"
  heard 3 s after a report announcement cancels the report at 12 s, even if the user adds
  "Eileen, please" at 9 s. In `eileen-sim::world::pronouns`, a stalled brain handles
  "Eileen, could you cancel it?" and the continuation while the hotel search keeps focus.
  Until the core announces progress, the simulator's tests enable `eileen-core`'s
  `testing` feature to queue the report's line for playback. In `lifecycle::tests`,
  "the coding job" asks which of two fan-outs, then picks the parent when one of its
  agents has the focus.
  `eileen-core::it::job_model::the_core_agrees_with_the_reference_model` drives
  `Core::step` through dispatch, fan-out, `Init`, `TurnDone`, `Exited`, steer, reroute,
  cancel and a restart from `snapshot()`. It checks the job events, persisted rows and
  worker commands in order and the jobs in each snapshot. The registry and core tests
  share the model's graph, naming, retention and restart rules (acceptance 3).
  `a_restored_job_keeps_its_slug_after_eviction` checks that four eight-agent fan-outs
  displace the restored parser job without freeing `parser-fix`.
- Merging `main` into `wp1/deep-answer` after #244 and #236 joins the two-speed answer to the
  call rule and the stop report. A deep answer that completes during a call goes to the panel
  alone: nothing is spoken, no notice waits and no job notice repeats it, and it counts as a
  completed job in the one summary after release, as section 2.5's table holds a
  `JobCompleted` during a call. A blank or anticipated result still leaves only its hint, and a
  failed deep answer counts as a failure. A notice no longer restarts the second of quiet when
  a call summary is already waiting for it. An answer that completes while a stop report is
  owed is shown at once and leaves its notice for the quiet after the report, which still
  fixes the heard prefix. Replacing an unstarted fast reply interrupts only the brain turn
  already sent (`interrupt_brain`), never a request waiting for the report. A call's job
  notice is cut at 2 KiB after JSON escaping, so a full reply line, the notice and a full panel
  still fit one HUD pipe line. `Turns::hearing` is `main`'s crate-private method. Tests:
  `eileen-sim::it::jobs::deep_answer::an_answer_during_a_call_waits_on_the_panel_for_the_summary`,
  `eileen-sim::it::jobs::deep_answer::an_answer_while_a_stop_report_is_owed_waits_for_the_report`,
  `eileen-sim::it::jobs::deep_answer::a_call_cutting_the_fast_reply_keeps_its_rest_beside_the_answer`
  and `eileen-core::tests::calls::a_full_line_and_a_call_notice_leave_the_answer_panel_room_in_one_hud_line`.
- `wp1/job-deadlines`: invariant 4 in the world's check after every step, from item 2 of Next
  (`eileen-sim::invariants::jobs`). Every job the core accepts ends once: one terminal event and a
  saved row in the same terminal state, and a row saved again after the end keeps that state. It
  ends within a minute of its acceptance (`JOB_DEADLINE_MS`) plus 10 s for the supervisor's kill
  (`KILL_BOUND_MS`). The job contract gives a deadline only to approvals, so the minute is the
  simulator's, and the core keeps no job deadline of its own: a worker slower than a minute breaks
  the invariant. A running job that a worker runs (not a fan-out's parent, an app task, an `Act` or
  a `Replay` job) is never without its live session for more than one 5 s heartbeat timeout
  (`HUNG_KILL_MS`). Tests: `eileen-sim::invariants::tests::jobs::*` (hand-built traces: an end past
  the deadline even while queued, a terminal event without its row or with another state, two
  terminal events, a row changed after the end, a job saved before it was accepted or accepted
  twice, a running job whose session is gone for over 5 s, and which jobs need a session) and
  `eileen-sim::it::jobs::a_worker_that_outlasts_the_job_deadline_breaks_invariant_4`. Workers send
  no heartbeat, so the timeout is the sidecars', and the 10 s kill bound is borrowed from the core's
  wait after `HangDumpThenKill`, since the core never kills a worker. Still open from item 2: the
  simulator's checks of invariants 5 and 12, and, once a simulated job waits on an approval, a
  deadline that counts from the approval's own.
- Invariants 5 and 12 in the world's check after every step, from item 2 of Next, with a core
  restart in the world (`eileen-sim::invariants::rows`). `World::restart_core` builds a new core
  from the running core's snapshot, and `World::restart_core_from` from one a test took earlier;
  every child of the old core goes with it, as its kill-on-close Job Objects have them (the
  speech process, the brain's processes and every worker session, with everything they had not
  sent, the device's utterances and the core's timers). The new core's random numbers start
  again from the seed, so only the snapshot keeps its IDs apart from the old core's, and the
  runtime starts a fresh primary brain for it and tells it about other audio and a call still
  going on. The fault point `sim.core.restart`, reached at each 5 s memory reading, restarts the
  core in seeded runs: 17 of the 72 pull request seed runs restart it at least once, 45 times in
  flaky-sidecars' twelve. Invariant 5 checks every saved job row against the job graph
  (`lifecycle::legal`): a job is first saved `queued`, and each later row keeps its state or
  takes one edge from its last row's, across restarts too. Invariant 12 wants the new core's
  first step to interrupt every job whose last row was unfinished, with its `JobInterrupted` and
  an `interrupted` row, no other step to interrupt a job, and no ID a core mints (a job, a worker
  session, an utterance or a timer) to repeat one an earlier core minted. Invariants 3 and 10
  follow the running core only, since what the old core was told the user heard and the
  utterance it was speaking end with it, and invariant 9's call watch keeps only whether the
  microphone is taken. Tests:
  `eileen-sim::invariants::tests::rows::*` (hand-built rows off the graph, a restart that leaves
  a job unfinished, gives an event without its row or interrupts an ended job, an interruption
  with no restart, and IDs minted again) and `eileen-sim::it::jobs::restart::*`: three running
  jobs interrupted on the new core's first step and a job after it on new IDs, a snapshot older
  than the last job and one without its counters each breaking invariant 12 through the real
  core, a restart during a call, a restart after a stop that owes the new core no heard prefix,
  and a seeded run that restarts and replays. The core's registry
  refuses every illegal step, so no fake part can make it save one, and invariant 5 is shown on
  hand-built rows. A turn the core mints for typed text and a call ID it fills in are not told
  apart from IDs that reach it, so invariant 12 does not count them yet.
- Invariants 2, 3 and 9 in the world's check after every step, from item 3 of Next. The world
  feeds the watches of `eileen-sim::invariants::audio` every input, effect and playback callback
  as it comes (`invariants::audio_watch`), so a seeded run checks them with no trace kept; a core
  restart starts the watches of 2 and 3 afresh and gives invariant 9's mute watch the snapshot's
  mute and the new device's capture. The generator no longer draws barge-in windows at random
  times: once the user starts speaking over Eileen, the speech process's windows come every
  32 ms, numbered by their place among the 32 ms windows of virtual time, for one to eight
  windows or until the user or Eileen stops (`inputs::Generator::window`). The 72 pull request
  seed runs send 1,084 windows in 308 runs, 179 of them long enough to pause her. The check
  found three things on its way in. The generator's injected early `Drained` was a report the
  device never made, which breaks invariant 3 by construction, so the generator injects only a
  stall and a device change. The world moved time in 10 ms callback steps, so a timer between
  callbacks fired up to 9 ms late, past invariant 2's 600 ms for a pause; time now stops at the
  millisecond anything is due. And a core restarted from a snapshot that held a mute left the
  new process's microphone captured (invariant 9), so the core's first step turns capture off
  when its snapshot holds a mute. That turn-off waits for the resumed core's first step, and
  `eileen-runtime`'s driver steps the core only when an input arrives, so until one does the
  microphone stays captured: the runtime should step a resumed core at once, or the audio
  component start with capture off (WP2 and WP4). Closed by `wp2/first-step`: the driver steps
  every core once before any component starts, and the audio component takes a waiting mute
  before it opens the microphone. Every replay runs the device's callbacks
  between its inputs, as the run did, so it judges 2, 3 and 9 as the run judged them. Tests:
  `eileen-sim::it::barge_in::every_step::*` (windows slower than the speech process sends
  them, reported at the next step and again by a replay, a stop report ahead of the device and
  a restart from a checkpoint older than the user's mute each breaking their invariant, a core
  restarted muted, and a seeded run's windows 32 ms apart), `eileen-sim::inputs::tests::*`,
  `eileen-sim::world::tests::a_timer_between_callbacks_fires_at_its_own_millisecond` and
  `eileen-core::tests::a_core_restarted_muted_turns_capture_off_on_its_first_step`.
- Cancels recorded by the turn's source, from item 4 of Next (section 3.3.4), on the `Typed`
  cancel source #338 added to the pinned `bus` module. A "cancel" on the fast path, a
  `jobs_control` cancel and the cancel that ends a rerouted job took `Voice` whatever the turn.
  The turn's `TurnSource` now maps to its cancel source in `control::cancel_by`, an exhaustive
  match with no catch-all arm, carried on the routed turn (`route::Routed.by`) and on the
  brain's turn in flight (`brain::Live.by`). A turn whose source is not the user
  (`ClaudeSession`, `JobEvent`, `Connector`) cannot cancel or reroute: on the fast path its
  "cancel" is routed as `cancel_by_user_only` and changes nothing, not even the reply in flight,
  and `jobs_control` refuses it before the words name a job, so such a turn learns nothing about
  the user's jobs. A brain turn merged from an unanswered one cancels only if both parts could,
  as the weaker authority wins, and is recorded by the newer part's source, the one its
  `TurnStarted` carries. No input makes a turn from those sources, a scenario or the first run
  yet, so the tests take one through `Core::typed`. Section 3.3.4's sentence that a typed or CLI
  turn's cancel is recorded as `Voice` until this lands now describes the past. Tests:
  `eileen-core::tests::cancels::*` (`eileen say` "cancel the render" gives `Cli`, typed text
  `Typed`, a scenario's turn `Voice`, a `jobs_control` cancel or reroute from a typed turn
  `Typed`, the refusals and the merge) and the job model, whose reroutes come from typed turns.
- The `sim` fuzz target's seed corpus (section 4.7, check 17), which it lacked. Three 512-byte
  seeds in `fuzz/corpus/sim/`, each the input buffer of a seeded 256-step run (`CoreRng` from the
  seed, two jumps on, as `run_seed_here` fills it), chosen from the first 300 seeds so that
  together they draw all 33 kinds of input the generator makes; 512 bytes is the most the entry
  reads, at two bytes a step. `eileen-sim::it::fuzz_corpus::sim_corpus_replays` replays them,
  with `fuzz/regressions/sim/` once it exists, on every OS.
- Invariant 11, two speeds, in the world's check after every step, from acceptance 1
  (`invariants::speeds`). It follows each deep answer the user asked for, from its first saved row
  (queued, no parent, not anticipated) to its `JobCompleted`. When it lands with text, the HUD's
  panel shows that text, or its head cut with " ...", by the end of the step; a fast reply of the
  dispatching turn that had not started by then never starts, while one already playing goes on;
  no utterance holds more than two of its sentences, counting clauses added later, and its text is
  said in at most one utterance; and if it lands while the user talks, its text is never said.
  The user talks while the core has a turn open, as the core counts it: a `SpeechStarted`, or
  during a call any speech event, opens its turn and closes the one before; the turn's
  `EndOfTurn`, a mute or the speech process going down closes it; a pause or another turn's final
  does not. Like the core, the watch remembers the turns it closed and those whose events came
  while muted, and a late start for one is not the user talking: a fresh seed found that case,
  kept as `regressions/deep-answer-muted-turn.toml`. A core restart forgets the old core's
  answers and turns, as the new core keeps none. The simulated brain now dispatches its own deep
  answer when the profile draws a dispatch for "tell me about", and a deep worker answers in
  three sentences with no write hook. The pull request seeds land 40 deep answers, none of them
  spoken, since the profiles that dispatch keep the user talking, muting or asking something new;
  the scripted cases of `it::jobs::deep_answer` cover the spoken brief, the replaced reply and
  the answer held on the panel under the same check. Tests:
  `eileen-sim::invariants::tests::speeds::*` (a hand-built step that breaks each rule, and the
  steps that keep it),
  `eileen-sim::it::jobs::deep_answer::a_question_the_profile_dispatches_gets_a_deep_answer_of_its_own`
  and
  `eileen-sim::it::jobs::deep_answer::a_late_start_for_a_turn_heard_while_muted_leaves_the_user_quiet`.
- `wp1/call-by-frame`: `call_frames::CallFrames`, which capture frames another app held the
  microphone in, so a turn counts as call speech when any frame it was heard in meets a call,
  whatever order its events arrive in: from 10 frames before its start (the recognizer's
  pre-roll) to its end's frame. A span runs from 16 frames before a take's stamp (the operating
  system reports a grab late) to its release's stamp; a release with no take counts back to the
  last span or the first frame; at most 32 spans, the oldest two merging over their gap. Wired
  in after the contracts amendment (#964, decision D107): `SpeechStarted.frame` and
  `EndOfTurn.frame` carry the turn's first and last frames, and the core answers each change of
  `MicInUseElsewhere` (not a repeated notice, since a second release would count back over the
  gap) with `AudioCmd::MicElsewhere`, which the audio component answers with
  `VoiceEvent::MicElsewhereAt`, stamped with the `seq` the next captured frame takes
  (`SpeechRing::next_seq`) when the command arrives, even while a write waits, and sent in the
  task that forwards the speech process's events, ahead of its next input, so it comes before
  every event caused at or after it. A stamp the core's full queue refuses is kept and sent again
  on the loop's next turn, a newer edge replacing it, because a lost release would leave the call
  open and every later command private. While it is owed every other input is refused too, so
  none overtakes it, and each refused edge is counted once in the `core.inputs` report. The core feeds the stamps to `CallFrames`, keeps the
  earliest start frame of the turn being heard (`CallFrames::started`), marks a turn whose start
  already meets a call at once, so its partial words never steer a barge-in, and at the turn's
  end marks it call speech when `CallFrames::ended` says its frames, pre-roll included, meet a
  call. `eileen record trim` keeps every stamp before a scenario's first turn, since the core
  adds their spans up. The rule by arrival stays beside it, either saying "call" winning: a
  start or end that arrives while the microphone flag is set, and a turn whose start was lost
  during a call (first seen by a partial or a speech end), stay call speech. `mark_call_overlap` stays for a
  turn open when a call begins. The playback stop still comes at once on the desktop's notice.
  Kept: the outbox's late mark and `replay_may_include_call`, because the grab notice's latency
  is not measured on any OS (no OS reports the grab yet) and `TAKE_GUARD` (16 frames) only
  assumes it, and the link's own delay to its stamp is bounded only by the time it takes to read
  an effect; so `a_command_held_behind_a_late_end_after_a_call_goes_to_nobody_as_well` still
  expects nobody, and its comment says why. Not covered: a core restarted from its snapshot
  forgets the spans (they are not in `CoreSnapshotV1`). Tests: `call_frames::tests::*`, among them
  `every_arrival_order_keeps_call_speech_private_and_other_speech_live` (4,000 seeds, 8 arrival
  orders each, under the order the audio link guarantees: an edge before every event caused at or
  after its frame), `a_turn_that_ends_in_the_guard_before_the_take_is_judged_by_which_came_first`
  and `a_take_stamped_later_than_the_guard_misses_speech_after_the_grab`, which pin the limits
  above; `tests::by_frame::*` through `Core::step` (speech said in a call whose events all come
  after it stays private, a command after the call is routed though a call turn ends late, the
  pre-roll and end edges, a lost start, a turn heard while the stamp is owed, one stamp request
  per change, no partial words kept for a call turn whose start comes after the call);
  `eileen-sim::it::calls::speech_inside_a_call_is_never_routed_and_a_command_after_it_always_is`
  (300 seeded calls, 4 arrival orders each, one turn's words late by up to 400 frames and the
  events after it held behind them, through the whole simulated world with every invariant
  checked: call speech stays private with the outbox's late mark and without it, and a command
  after the call is always routed without the mark, which models the pipeline once the mark goes;
  with it, some are still dropped, and the test asserts that too);
  `eileen-audio::it::speech_pipe::calls::*` (the stamp's frame and order, a stamp sent again
  after the core's full queue refused it, a newer edge replacing an owed one and counted once, a
  stamp read when its edge came though a write waited);
  `eileen-audio::link::tests::an_input_is_refused_while_a_stamp_the_queue_refused_is_owed_so_it_never_overtakes_it`;
  and
  `eileen-record::it::trim::trim_keeps_every_call_stamp_before_the_turn_since_the_core_adds_their_spans_up`.
  Prior art: Pipecat's user mute strategies judge by arrival
  (`src/pipecat/turns/user_mute/`, `bf3cf086`); LiveKit Agents rebuilds a start as wall time
  from VAD and recognizer durations (`livekit-agents/livekit/agents/voice/audio_recognition.py`,
  `9592e041`); Home Assistant's assist pipeline numbers chunks by stream position
  (`assist_pipeline/audio_input.py`, `825424ff`). Eileen takes the stream position, already exact
  in D81's frame numbers, and judges the call's edges in the same numbers rather than in time.
- What the console needs to say why Eileen does not answer (`wp2/console-says`, slice S1's first
  live talk), three things the plan and the contracts had and the core never sent. Words the
  addressee gate did not take as meant for her now show greyed on the HUD for 30 s, as section 2.8
  rule 6 says and as the words the brain ignored did already, so the user's click runs them too;
  not a backchannel, which was for her, and nothing said during a call. They still reach neither
  the bus nor a file. `BrainReady` goes on the bus when a primary that was not up becomes ready.
  And a primary that stops by itself gives a `UserError` (`user_error::brain_stopped`, with the
  `claude` doctor check as its fix): when it was up, and at the first exit of a row, not at every
  retry of one that never gets ready (the next entry says it again when the reason changes). Since
  the bus now has an event before the first turn, the two simulator tests of a stale snapshot keep
  its event counter, or invariant 6 would report first.
  Tests: `eileen-core::tests::room_talk_outside_the_window_is_greyed_and_never_a_bus_event`,
  `tests::brain_life::the_bus_says_when_the_brain_is_ready_and_when_it_stops`,
  `tests::brain_life::a_brain_that_never_gets_ready_is_said_to_have_stopped_once` and
  `eileen-sim::it::slice::an_unnamed_non_command_outside_the_window_produces_no_bus_event`.
- Why the brain stopped, in Eileen's words (`wp3/brain-exit-reasons`; the harness half and what was
  read for it are in WP3-harness.md). `BrainEvent::Exited` carries a `BrainExit`, and
  `user_error::brain_stopped` gives each one a plain sentence that says what to do next, with the
  `claude` doctor check as its fix, or none for a setting that names no brain, which that check does
  not read. The question the exit ended is answered with the same sentence in place of the apology,
  because the person who asked is the one who needs it and may have no screen. The bus gets it
  unless it is the last one the bus had since the primary was ready, so a CLI that is missing now
  and was slow a minute ago is told, and a retry that fails the same way is not. An exit the core
  ordered gives no error, and the primary is started again after it all the same. Tests:
  `tests::brain_life::a_question_hears_why_the_brain_can_not_answer_it`,
  `tests::brain_life::each_reason_has_its_sentence_and_the_check_that_can_tell_more`,
  `tests::brain_life::an_exit_the_core_ordered_is_no_error_and_still_leaves_no_one_without_a_brain`,
  `tests::brain_life::a_brain_that_never_gets_ready_is_told_again_when_the_reason_changes` and
  `tests::brain_life::a_brain_down_since_the_bus_said_it_is_ready_is_always_told`.
- The command line of a worker's `Bash` tool, read without running it (`amend/shell-parser`, the
  first half of acceptance 6; the tier rule of section 2.12 follows on it): `eileen_core::shell`.
  The tool hands the line to whatever shell the user has, so the reader knows only a small
  language that zsh, bash 3.2 and bash 5 read alike, whatever their user has set. Everything else
  is `Unclear` with its reason, which asks the user and never refuses. One reading gives the
  commands and their words, the folders each may run in (every `cd` followed through `&&`, `||` and
  `;`), and the marks: the paths the runtime has to place, each under a name that its `PathFact`
  answers to.
  Read for it: Codex (openai/codex at `1c48bf80c587`, `codex-rs/shell-command/src/bash.rs`), which
  parses with tree-sitter's bash grammar and allows a few kinds of node; Gemini CLI
  (google-gemini/gemini-cli at `65067659da4d`,
  `packages/core/src/sandbox/utils/commandSafety.ts`), which asks bash's grammar and lists bad
  options; Zed (zed-industries/zed at `51241d4560e9`, `crates/shell_command_parser`), on
  `brush-parser`; opencode (anomalyco/opencode at `bc69180b7006`, `packages/core/src/shell`), with
  a scanner for each dialect. Taken: allow what is known and refuse to read the rest, and say that
  not reading a line is a limit of the reader, not a verdict on it. Better here: the language is
  what the shells have in common instead of one shell's grammar, and the shells themselves decide
  what is in it; it depends on no parser; and the folders and the paths come out of the same
  reading, so nothing has to look at the text a second time.
  The proof is `eileen-runtime::it::shells`: every accepted line of up to three characters from an
  alphabet of 36, and random ones from a fixed seed, run in each bash and zsh of the computer in two
  set-ups, the shell's own and that of a user who set whatever changes how a line is read or where
  `cd` leads: the options, `CDPATH` and two of zsh's global aliases. Some folders are links. The
  words, the order, the folders and the files have to be the ones the reader said. On this Mac about
  7,600 different lines agreed in bash 3.2.57 and about 8,500 in zsh 5.9, in both set-ups; bash 5.3
  runs them on Linux.
  Left out are the options that only make a line fail or end early; zsh's `extended_glob`, for
  which `HEAD^` is a pattern: the CLI turns it off before each line; and an encoding such as
  `zh_CN.eucCN`, in which a Mac's bash takes the quote after a character for a part of it: section
  2.12 gives a worker's shell none. Each of zsh 5.9's 197 options and of bash 3.2's 61 was turned
  round by itself on 7,141 of the lines, and no other one changed a word.
  A second test asks each shell for the commands of its own. All but `cd`, `echo`, `false`,
  `printf`, `pwd`, `test` and `true` are unclear with any words, and in no line that is read does
  one of the last six run what a word of it holds, set a variable or move the shell. A third holds
  what a shell makes of the lines that are left out.
  What they, the shells' manuals and a review took out of the language: `~` after `=` or `:` (bash
  expands it, zsh does not); `=ls` (zsh puts the program's path there); `'a''b'` (a quote in between
  under zsh's `rc_quotes`); `<1-9>` (a pattern in zsh); `&>>` (`&` and `>>` in bash 3.2); `1<x` (zsh
  can refuse the command); a redirection without a command (zsh runs `cat`); `/dev/tcp/` (bash opens
  a connection); a line break after a backslash in quotes (zsh's `csh_junkie_quotes`), and in double
  ones a backslash after a character outside ASCII; `...` (a global alias of Oh My Zsh); `pushd`,
  `eval`, `hash` and all but seven of the shells' own commands; `printf` with anything but words to
  print, and `test` with more than one question about a file or a text, since zsh works a number out
  as a sum (`printf %d 'PATH=1'` sets `PATH`) and `printf %n PATH` sets one in every shell; and a
  commit message in a here document that holds a parenthesis, a quote, `$` or a backslash, since
  bash 3.2 ends the `$(` at the first `)` and runs what follows it. `cd src`, which `CDPATH` can
  lead elsewhere, and `make V=1`, which sets a variable under bash's `keyword`, have reasons of
  their own and a reading that takes them for `cd ./src` and `make 'V=1'`, so that whoever judges
  the line can tell the agent to write that.
  Not covered: Git Bash on Windows, whose translation of paths is the runtime's to do; a function
  or an alias the user made under a program's name; and who uses it, since nothing calls it yet.
  Tests: `eileen-core::shell::tests::*`,
  `eileen-core::it::fuzz_corpus::shell_command_corpus_replays`, `eileen-runtime::it::shells::*`.
- The rule that says what a tool call is (`amend/tool-tiers`, on top of it; section 2.12):
  `eileen_core::tiers::claude_tool_tier`. It takes one call of a worker's tool with what the runtime
  found out about it, a `PathFact` for every path and a `GitFact` for every folder a git command may
  run in, and says its tier, whether only a yes by hand counts, whether it reads anything private,
  and every reason, the one to refuse longest first. It knows no mode and decides nothing: what
  runs, what is asked and what is refused is for whoever reads the verdict. What it is not told it
  does not guess: a path or a repository without a fact, a field no rule knows and a line only a
  shell can read are tier 2 by hand. The known commands are one table (`shell/known.rs`): what each
  does at most, the options it may have and what each takes, and which of its words are files. An
  option that is not there, or is only the beginning of one, makes the command unknown. Where the
  agent can write a part of a line so that less is in doubt, `Verdict::rewrite` holds the words
  that tell it (`REWRITES` in `tiers/words.rs`, a row for each): `cd ./x` for `cd x`, `'a=b'` for
  `a=b`, `git switch` or `git restore` for `git checkout`, `rg` for `git grep`, `git stash apply`
  for `git stash pop`.
  Read for it: Codex (openai/codex at `1c48bf80c587`,
  `codex-rs/shell-command/src/command_safety/is_dangerous_command.rs`), which looks for a few
  dangerous commands, behind `sudo` and `bash -c` too; Gemini CLI (google-gemini/gemini-cli at
  `65067659da4d`, `packages/core/src/sandbox/utils/commandSafety.ts` and the tests of
  `packages/core/src/policy`), known commands with lists of bad options; Zed (zed-industries/zed at
  `51241d4560e9`, `crates/shell_command_parser`), whose user writes patterns over a command's text;
  and opencode (anomalyco/opencode at `bc69180b7006`, `packages/core/src/shell`), which asks by a
  command's first words. Taken: the look behind a command that starts another, and the cases of
  Gemini's tests (`what_gemini_asks_about_does_not_pass_either`). Better here: options are an
  allowlist, so `-if`, `-ofile` and `--outp=x` need no entry of their own; an option counts only
  where GNU's tools, the BSDs', `ugrep` and `bfs` mean the same by it, and what stands after the
  first file is looked up as a file too, because there they differ; a path is judged by where it
  leads and not by its text; and the reasons are data, so Eileen tells them in her own words.
  Tried in throwaway repositories with git 2.54 and git-lfs 3.8: which commands run a hook, start a
  program or ask a server, and which open a file through a link on the way to it (`git diff` of a
  stored file with one in the folder or of two files, `git blame`, `git grep`, and `git commit` with
  a path). Two reviews found those, `git stash pop`, `git merge --abort` and `git checkout`; the
  branch's file in `docs/revisions` has all of it.
  Not covered: what the facts cannot show yet stands in the module's documentation. Of acceptance 6
  the tools of Eileen's own, `url_vouched`, `observed_source` and the `Notes` rows are still to
  come, and `PowerShell` is all tier 2 by hand until it has a reader. Nothing calls the rule yet.
  Tests: `eileen-core::tiers::tests::*`.
- What wipes, and what reaches Eileen's own files (`amend/tier-words`, on top of it; section 2.20):
  `Verdict.wipes` and `Verdict.reaches_eileen`, the two limits that hold while the user allows
  everything. Neither changes a tier. The exact reader leaves out what wipes by accident, so
  `tiers/limits.rs` reads each line that is asked about once more, roughly (`limits/rough.rs`), and
  refuses nothing: where a line can be understood in two ways, the one that does more harm counts. A
  variable stands for its values and for nothing, what a command prints for nothing, every folder
  that the line enters may be the one, and a line in quotes is a line too, unless its command only
  shows, searches or keeps text. One that is too long to be looked through to its end counts as a
  wipe, so nothing hides behind what comes before it.
  The branch also has `takes` and `decide`, the one table of what a call takes to run and what
  becomes of it with and without the mode; a name and a sentence for every reason, with what the
  worker wrote in quotes that nothing in it can end; and `shell::FOR_AGENTS`, which tells an agent
  how to write lines that can be read. A test runs each example in it through the rule.
  Read for it: cc-safety-net (kenryu42/cc-safety-net at `20ea4d5fd174`), destructive_command_guard
  (Dicklesworthstone/destructive_command_guard at `ab134d2f53ff`) and the rules that Zed holds in
  every mode (zed-industries/zed at `51241d4560e9`, `crates/agent/src/tool_permissions.rs`). Taken:
  the look behind `sudo`, `xargs`, `find -exec` and `bash -c`, and to leave the text of a commit
  message alone. Better here: a variable that may be empty counts as the root it becomes, which is
  the accident to catch and which none of the three sees; and one that is sure is told apart from one
  that only an empty variable makes.
  Not covered, by design: what a script or a program does, where a link leads, a line more than four
  levels inside others. It is about accidents, and a program that an agent wrote has the user's
  rights. Of the systems' tools for enrolled fingers only macOS' `bioutil` is known.
  Tests: `eileen-core::tiers::tests::limits::*`, `eileen-core::tiers::tests::words::*`,
  `eileen-core::tiers::tests::what_a_call_takes_and_what_follows_is_one_table`.
- Every question to the brain ends, and the user hears of it (`wp1/question-ends`). The simulator's
  invariant 19, `questions_to_the_brain_end` (`invariants/questions.rs`), follows each turn the core
  routes to the brain. The step that routes it gives a sign that it was taken, and where that sign is
  the HUD's line, no older words cover it as the question is asked. It is asked within 100 ms, the
  core's own wait for the device's stop report. Its end, a `TurnDone` for it or the `Exited` of its
  process, is on its way from the moment it is sent, and the core waits for it and for no other,
  which the open `brain.turn` spans show. By the time its end came the user was told something for
  it: words sent to the voice or shown or, only when the core was unsure whom the question was for
  and the brain wrote no answer, the question itself greyed. What the bus was told counts for
  nothing, since nobody sees it. And it is taken back
  only for what takes its place: a newer question, a command, or a deep answer that it asked for and
  that found something. Each rule is judged in the step that can break it, with no time limit on an
  answer, since how long a brain may be silent is the harness's own deadline.
  What it showed in the core, with the runs that broke it kept as regression files:
  - A model may end a turn well with no text, above all after a tool's result, and Eileen said
    nothing. Now she says what the core did for the brain in that turn, at most eight things, each in
    the sentence it already had for it ("Started the hello file.", "Cancelled the river report."),
    and otherwise why the turn failed, or the apology. What was done goes before why it failed,
    since a reason asks the user to ask again, which would do it twice. A job is told of as it is by
    then: one that was cancelled since did not start, and a lookup that found nothing says so. A
    lookup that nobody asked for is left out. Words that may not have been for her are greyed
    instead, as before.
  - A reply of marks alone, such as "...", an emoji or an empty code fence, passed for an answer,
    though the voice is silent on it. Text without a letter or a digit is now left out everywhere:
    of her speech, the HUD, a deep answer and the rest that "go on" plays.
  - An answer for the screen alone that the panel shows already changed nothing, so nothing said that
    it came. Now she says "The answer is still on the HUD.", and only when it is there: at its end the
    reply takes the panel back from whatever came there since. Until then its lines leave a panel that
    begins with them alone, or a table asked for twice would shrink to its first line and grow again.
    One that breaks off leaves such a panel alone for good, and she says why it broke off.
  - An answer for the screen alone also lost the panel to a deep answer that landed while the brain
    was writing it, and nothing said that it came. Now such a reply takes the panel at its end, since
    the user asked for it last, and the deep answer stays under it with its name above, since the
    user asked for that too. A deep answer from before the question stays in the same way under any
    reply's part for the screen, if she has not told of it yet, neither with its first sentence nor
    with "The answer is on the HUD.": the user may have been asking the question just then. While the
    reply comes in, the panel has its lines alone, so that it only grows at its end: at any other
    change the HUD drops a click on Close that is under way, and the console prints all of the panel
    again. A reply that the user closes gives the panel to the deep answer, with its name, and does
    not come up again itself: a long reply leaves no room for what is under it, and the HUD does not
    scroll. A reply with spoken words leaves the panel to a deep answer that lands since the
    question, as before, but now only until the user closes that one. So does one that breaks off,
    and she says why it broke off.
  - A question typed while she was muted or without her speech process could leave an older answer
    on the HUD's line, as if it were the new one's, and a muted Eileen sounds no earcon either. Now
    the line says "Thinking...", as it did during a call, and the rest of a reply that was stopped
    for the question does not cover it.
  - "Go on" while she could not speak cut off the answer that was coming on the HUD, for what was
    left of an older one, or for the same words once more when a mute had cut that very answer. Now
    an answer that begins on the HUD ends what was left of the one before, as one that she begins to
    speak always did, and "go on" lets it finish there. An answer that was complete lost its end that
    way too, and a question that waited was dropped, for words that the HUD's line had already. Now
    "go on" leaves the line and the question alone when those words are anywhere on it (found by random
    runs beyond the seeds: `flaky-sidecars`, seed 609002). And words that "go on" could only show are
    still there for the next "go on", to be said once she can speak.
  - Her name over an answer stops it when the pause is decided, but the core took the answer for over
    only with the brain's next words. After a mute in between, those came on the HUD. Now the stop
    ends the answer.
  So that the seeds reach all this, the simulated brain can end a turn with no words
  (`sim.brain.empty`: nothing at all, or only marks), after its tool calls, and fail to start
  (`sim.brain.no_start`: its process exits during a turn, and the next one in place of its `Ready`),
  for the next reason each time. A test holds the seeds to every fault of the brain. As in the
  harness, a question taken back before its process was asked gives nothing at all. And two of the
  generator's phrases sound like a follow-up now, so the seeds have turns that the core is unsure
  of: the brain answers the one and ignores the other, which is talk to someone else. A third asks to
  be shown something, which the brain answers on the screen alone.
  Those turns showed a flaw in the runs themselves. After a restart of the core the user's open turn
  went on, though the speech process that gave it its ID goes with the old core. The new core, which
  had not heard it start, then routed speech from a call (invariant 9, `flaky-sidecars`, seed 6024).
  A turn now ends with the core that heard it. That has a test and no regression file, since the
  recorded inputs are what was wrong.
  Read first, for what to say: Home Assistant's `conversation/util.py` and `chat_log.py` (a02ad218),
  where an empty answer is a silent one and takes the place of the tool's own sentence; LiveKit
  Agents' `voice/agent_activity.py` (a1e3c415), which takes the tools away at the last step so that
  the model has to write something, and says nothing if it does not; Pipecat's
  `turns/empty_user_turn.py` (7d96b511), which answers a user's turn with no words but not a model's;
  and Anthropic's
  [stop reasons](https://platform.claude.com/docs/en/build-with-claude/handling-stop-reasons), which
  says that empty answers happen. Better here: no second model turn, which costs seconds of silence
  and may come back as empty, but at once what the core knows. For two answers on one screen:
  OpenVoiceOS' `ovos_gui/namespace.py` (c4a6c869), a stack of pages whose top is all the user sees.
  Closing that brings back the one below, but a newer page drops it if nothing marked it to stay, and
  nothing says so. Better here: what the user may not know of needs no mark to be kept, and it stands
  under the newer answer, not behind it. For the check: Coyote's and P's
  monitors (2772c205, 05038c89), where a state is hot while something is owed, and a run that stays
  or ends hot is a failure; TigerBeetle's `src/vopr.zig` (aea893f0), which heals every fault and
  then wants convergence in time; and Stateright's `eventually` (5cea78f2). Better here: what the
  parts still have to send is in a queue the check can read, so whether a question will end is known
  when it is asked, with no bound to tune and in the step that loses it.
  Not covered: a command such as "what time is it" still drops a question that waits for its answer,
  as the core is built to, and a core that restarts lets its question go with its brain. A brain that
  says "Let me check that." before a tool call and nothing after its result counts as having
  answered. A request that the core refused gets the apology, although the brain got a better
  sentence for it ("I can't find that job."). A deep answer is gone once a second one lands, or once
  a later reply takes the panel from the whole one above it, since the core keeps no answers yet.
  For the same reason a reply's part for the screen is gone once a deep answer lands after its end,
  whatever that one is about. She counts as having told of a deep answer as she begins to, though the
  next question can cut her off. A lookup that she started herself, or that found nothing, is still
  told of with a hint, which the HUD draws in quotes as something to say, and which the next deep
  answer clears. While the device still has to report where she stopped, the check cannot
  know whether "go on" will have anything to play, and takes it for a command that does something;
  the core's own tests cover that.
  Tests: `eileen-sim::invariants::tests::questions::*` (each rule kept, and broken by hand),
  `eileen-sim::world::tests::invariant_19_catches_a_question_that_nobody_ends`,
  `eileen-sim::parts::tests::an_empty_answer_ends_well_after_its_calls_with_no_words`,
  `eileen-sim::parts::tests::a_turn_waits_for_a_starting_process_whose_exit_ends_it_if_it_cannot_start`,
  `eileen-sim::it::world::an_empty_answer_is_answered_with_an_apology_or_what_the_brain_did`,
  `eileen-sim::it::world::a_question_that_waits_for_a_brain_that_cannot_start_is_told_why`,
  `eileen-sim::it::world::a_run_has_answers_for_the_screen_alone`,
  `eileen-sim::it::addressee::a_run_has_follow_ups_that_its_brain_ignores_and_others_that_it_answers`,
  `eileen-sim::it::addressee::text_that_a_tool_call_lets_out_while_she_is_muted_answers_the_question`,
  `eileen-sim::it::addressee::an_answer_in_the_words_of_the_line_is_told_by_it`,
  `eileen-sim::it::jobs::deep_answer::a_question_that_only_gets_an_anticipated_lookup_is_told_that_there_is_no_answer`,
  `eileen-sim::run::tests::a_turn_that_a_core_restart_cut_short_is_never_heard_of_again`,
  `eileen-sim::it::pr_seeds::the_seeds_reach_every_fault_of_the_brain`,
  `eileen-core::tests::no_answer::*`,
  `eileen-core::tests::ignored::only_a_question_surely_for_eileen_takes_an_older_line_away`,
  `eileen-core::tests::screen::*`, `eileen-core::clauses::tests::marks_go_out_only_with_words`,
  `eileen-core::tests::barge_in::go_on_plays_no_rest_older_than_the_answer_on_the_hud`,
  `eileen-core::tests::barge_in::go_on_lets_an_answer_that_was_cut_finish_on_the_hud`,
  `eileen-core::tests::barge_in::go_on_leaves_a_rest_that_the_hud_shows_where_it_is`,
  `eileen-core::tests::barge_in::go_on_leaves_a_line_with_the_rest_in_it_where_it_is`,
  `eileen-core::tests::barge_in::go_on_says_what_it_could_only_show_before` and
  `eileen-core::tests::barge_in::a_reply_stopped_by_her_name_shows_no_more_once_she_is_muted`.
- `wp1/name-kept`: requests that began with the name and were dropped as "without her name", from
  the first live runs. Three causes, each measured or shown by a test, and a rule for each.
  - **A pause.** A turn ends at a pause, and what follows is a turn of its own with no name. Smart
    Turn v3.2 scored 56 percent of 164 half sentences 90 or more (room noise at -50 dBFS), so a
    pause of 0.2 s is often enough. Now speech that starts within 2 s of a request's turn, before
    she says anything, goes on with it (`addressee::Floor`): it goes to the brain as an unsure turn
    does, where `send_brain_turn` already joins it to a request with nothing answered yet. Its words
    stay off the bus, and at most three turns in a row go on with one request, so talk in the room
    right after it does not reach the brain for long. How long the pause was is judged by the
    frames the sound was heard in as well as by when the events came (decision D107), so a replay of
    the ring, which gives minutes of speech at once, joins nothing that was said apart. A start that
    the speech process repeats inside a turn changes nothing.
  - **The name said alone**, which nothing planned: it went to the brain as a question, and the
    question after it was dropped, inside the conversation window too. Now it asks the brain
    nothing. The earcon says that she listens, she stops talking if she was, an answer that has not
    begun still comes, and what is said within `conversation.follow_up_s` is for her, until she
    speaks. An announcement waits that long too. "Okay, Eileen" and "Hi Eileen" still go to the
    brain, since they say something.
  - **Other spellings.** Fourteen macOS voices said "Eileen" alone and before two questions, and the
    recognizer started 0.3 to 1.5 s before the name. In twelve of the voices it wrote a form that the
    old rule takes in 98 of 108 cases, and in 107 with the new one: one word with the same sounds
    ("Iolen", "Ilene") is the name (`addressee::sounds`), and two ("I lean") are a near miss, which
    goes to the brain as unsure. The other two voices, both whispery, came out as "I mean" every
    time. That is not taken: it starts too many ordinary sentences.
  - **Prior art read.** Pipecat 1.19.0 (BSD-2-Clause),
    `turns/user_start/wake_phrase_user_turn_start_strategy.py`: the wake phrase opens a time, 10 s by
    default, in which every turn counts, or one turn with `single_activation`. `LiveKit` Agents 1.9.7
    (Apache-2.0), `voice/agent_activity.py`: a user who goes on cancels the reply that has not been
    heard, and the model sees both messages. Taken: a call opens a time, and one that goes on takes
    the unheard reply back. Better here: only the name said alone opens the longer time; what goes on
    with a request joins it in one message, and counts as unsure where it cannot, so the brain may
    still say that it was for somebody else.
  - Accepted: talk in the room that starts within 2 s of a request stops the answer that she has
    begun, until the brain says that it was not for her (`wp1/talk-over`). Holding her first clause
    back while somebody still talks would save the stop, and is the better design once a reply can
    wait after its brain turn has ended.
  - Not covered: "I mean" for the name, a name lost because it was spoken quietly (under about -50
    dBFS, where the gate's 0.3 s before speech starts too late), and a pause of more than about 2 s
    inside a request.
  - Tests: `eileen-core::tests::pauses::*`,
    `eileen-core::tests::ignored::a_near_miss_of_the_name_goes_to_the_brain_marked_unsure`,
    `eileen-core::addressee::tests::*`,
    `eileen-sim::it::addressee::a_request_that_a_pause_cut_is_answered_whole` and
    `eileen-sim::it::addressee::a_question_after_the_name_said_alone_is_answered`. The simulator's
    user says the name alone and a near miss too, and invariant 19 knows the call by name.
- `wp1/talk-over`: the rest of a request that comes once she has begun to answer the first part.
  Found in a rehearsal with the real voice and recognizer: "Eileen, can you tell me", 0.9 s of pause,
  "what the weather is like tomorrow?". Her answer to the first part began 0.6 s into the pause, and
  the rest was "without her name", since `wp1/name-kept` ended a request as soon as she spoke.
  - **Now** an answer leaves the request open for the same 2 s, so its rest goes to the brain as an
    unsure turn, with the words of hers that were heard before she stopped. Anything else she says
    (an announcement, an error) still ends it, and so does any speech after a call by name.
  - **Her own voice.** Once she has begun to answer, the microphone may pick her up. So what is heard
    does not go on with the request when at least two in three of its words are among those she has
    said so far, in her order (`addressee::is_echo`).
  - **Talk that was not for her.** When the brain ignores an unsure turn that cut her answer, or ends
    it with nothing said, or when she stopped for first words that came to nothing, she says the rest
    of that answer (`Core::finish_answer`), once nobody talks. She does not after anything else was
    said or typed to her, "stop" and her name alone among it, nor after a mute or a call. That holds
    for a follow-up in the conversation window too, where the user had to say "go on". What comes
    after ignored words goes on with nothing.
  - **Prior art read.** voiceloop 0.1.44 (MIT), `src/tuning.js`: words heard while the agent speaks
    are its echo when 70 percent of them occur in the reply so far, and only new words interrupt it. In its
    makers' benchmark with no echo cancellation it never interrupted itself in 30 turns, where
    Pipecat 1.8.1 did in 20 and OpenAI's realtime voice in 17 (`voice-agent-bench`,
    `results/RESULTS.md`). `LiveKit` Agents, turn handling options: `resume_false_interruption` goes on
    from where the agent stopped when no words came within 2 s. Taken: both ideas. Better here: the
    order of the words counts, so a request that shares common words with her answer is kept ("what
    the weather is like tomorrow" over "I can tell you the time, the weather or what is next"), and
    she also goes on when words did come and the brain says that they were for somebody else.
  - Not covered: with a reply cut while the brain still writes it, the rest is what had come by then.
    A user who says her own words back to her within those 2 s is taken for her echo, unless they say
    the name, and so is a turn that holds more of her voice than of the user's. The spoken part of a
    deep answer is not finished; the panel has all of it.
  - Tests: `eileen-core::tests::talk_over::*`,
    `eileen-core::addressee::tests::her_own_words_are_told_from_what_the_user_says_over_them`,
    `eileen-core::tests::ignored::the_rest_of_a_reply_cut_by_words_not_for_eileen_is_said_after_all`,
    `eileen-sim::it::addressee::a_request_goes_on_over_the_answer_to_its_first_part` and
    `eileen-sim::it::addressee::an_answer_that_room_talk_cut_is_finished`.
- Her name while a video or music plays (`wp1/beside-video`, BUILD.md section 2.8, rules 3 and 4).
  The core did nothing with `ActivityEvent::OtherAudio`, so the words of a video were a follow-up like
  the user's own. On a Mac `eileen-audio` sends it since #1545; elsewhere nothing does yet.
  - While it plays, the conversation window is suspended, over her own answer too: a video that says
    "and streams" neither asks the brain nor stops her. What needs no name then is stop, mute, cancel,
    undo and, once a resolver knows them, the words for what plays (`beside::needs_no_name`). "What
    time is it" needs it, and so does "go on": the plan does not name it, and "continue" is a word of
    many a video.
  - The name works as ever, and so does what comes right after it: what is said after the name alone,
    and the rest of a request that a pause cut, which the plan ends for a call and not for a video.
  - A turn counts as heard beside other audio when any of it was, since the news that a video has
    ended can come before the end of a turn that it began. So does what the speech ring replays until
    a turn has been heard in quiet, as after a call.
  - No voice says yes to paid credits meanwhile (section 2.5). A video's "yes" within twenty seconds
    of her question went on with the user's money. Her question now ends with "I can't take an answer
    aloud while something else plays", and the HUD's row says "Audio playing: click only", which it
    could show already. The key and a click count as before. A bare yes or no gets that once, when
    she had asked in quiet, and is greyed after it, so a video does not have her ask again and again.
    One with her name gets it each time. The news that other audio is over comes a second or so after
    the user has paused it, so a yes that was dropped less than three seconds before has her ask again.
    An answer to a question about a job alone that does not count gets the question again too, where
    she said nothing before.
  - Invariant 19 has the rule about the yes. Random runs of the simulator reach that too seldom to
    find it broken (none of 460), so a scripted run does. No invariant has the rule about the name yet.
  - Prior art. Alexa's follow-up mode is off while the speaker plays music or an audiobook, or is in a
    call ([TechRadar](https://www.techradar.com/how-to/what-is-amazon-follow-up-mode-and-how-it-makes-conversing-with-alexa-easier)).
    Of the ways to go on without a wake word that Home Assistant's users share, one that listens once
    more after each reply has no rule for a television at all, and
    [Wyoming Voice Match](https://community.home-assistant.io/t/i-built-a-speaker-verification-proxy-that-filters-out-tv-noise-from-voice-commands/986233)
    (MIT) lets only enrolled voices through. Taken: the first. Better here: the commands that somebody
    wants most while a video plays need no name, a request may still have a pause in it, and what counts
    is what any program plays, not only the assistant's own player. A check of the voice comes only
    once it clears its bar (section 2.8).
  - Not covered: the first moments of a video, until `eileen-audio` counts it as playing (1.5 s on a
    Mac), and talk from a television or a phone, which no program on the computer plays. What a video
    says right after her name alone is taken as said to her, and what it says right after a request
    joins that, as talk in the room does. Any request takes the place of the one that waits for the
    yes, "pause it" too.
  - Tests: `eileen-core::tests::beside::*`, `eileen-core::beside::tests::*`,
    `eileen-core::tests::credits::answers::a_yes_does_not_count_while_other_audio_plays`,
    `eileen-core::tests::credits::answers::a_yes_just_after_other_audio_has_her_ask_again`,
    `eileen-core::tests::job_credits::a_yes_that_does_not_count_gets_the_question_about_the_job_again`,
    `eileen-sim::invariants::tests::credits::a_yes_aloud_beside_other_audio_is_none`,
    `eileen-sim::it::addressee::a_follow_up_needs_the_name_while_a_video_plays` and
    `eileen-sim::it::world::a_video_does_not_say_yes_to_paid_credits`.
- Speech without the name goes to the judge (`wp1/judge`, BUILD.md section 2.8 "Speech without the
  name", decision D113). What rules 1 to 5 left undecided was greyed, so on the first live run the
  owner had to say the name for nearly everything. The core now holds it (`judge`), sends the speech
  process `SpeechCmd::Judge` and goes by the `VoiceEvent::Judged` that comes back. The setting
  `brain` sends such a turn to the brain at once, and `window` keeps things as they were.
  - A turn that ends while words are held joins them, three at most, and an answer for an older ID is
    dropped. No answer within 600 ms is a not sure. Three late ones of the last ten give the judge a
    minute's rest, and the state for the screen says why the name is needed
    (`Indicators::name_needed`): `None` only while in quiet it is not (`wp2/name-line`).
  - The judge reads at most four lines of the minute before. They are kept only while it can be asked,
    so a computer without it keeps none, and a mute and a call drop them.
  - Turns that make a command only together ("cancel the", "job") go to the brain too: what may be the
    room's runs none. A typed or sent turn ends the wait as a named one does, which section 2.8 does
    not say.
  - Nothing sends `VoiceEvent::Judge` yet, so the core asks nobody and nothing changes for a user
    until the speech process has a model.
  - Prior art. Apple's "Device-Directed Speech Detection for Follow-up Conversations Using Large
    Language Models" ([arXiv 2411.00023](https://arxiv.org/abs/2411.00023)) judges a follow-up by its
    words and by what was asked before it: that context takes the false accepts at 5% false rejects
    from 30% to 18%. LiveKit's turn detector shows that a small model beside the recognizer can answer
    in time. Taken: the words, the lines before them and a threshold of its own for each answer.
    Better here: three answers in place of two, so that what is hard to tell costs one question to
    the brain, which may ignore it, and not a request.
  - Not covered: the brake while the user's bypass mode is on, which the core is not told of and which
    must come before the judge does. The level that a quiet voice is measured against without a
    calibration.
  - Tests: `eileen-core::tests::unnamed::*`.
- The simulator has a judge (`wp1/judge-sim`): `parts::judge` answers no, not sure or yes from the
  seed's fifth stream, and is quick or slow for as long as the speech process runs. A slow one is
  often late, and at times says nothing. Invariant 20
  (`invariants/unnamed.rs`) has section 4.7's rules about speech without the name, but not when only
  a yes goes on, nor the judge's rest: those stay with the core's own tests. Invariant 19 forbids the
  sign at a question that the judge was not sure of. The profile
  `room-talk` is a room that talks: no other audio and no call, so most of what is said there goes to
  the judge, and turns often end while one still waits. It is not one of section 4.7's eight.
  With it a run of every profile takes 68 minutes at 30 minutes each, so `simulator.yml` gives that
  run 120 minutes and a profile at most 120 instead of 150, or the longest would not end before
  GitHub's limit.
  About 5,000 random runs of it found nothing wrong with the judge itself, and three older faults in
  what the HUD shows when the speakers' device is lost, the first and the last kept as the
  regressions `no-speaker-rest-after-command` and `no-speaker-news-left`:
  - A command was given in the 100 ms before the core knew where she had stopped, and somebody
    talked in that moment too. The rest of her older answer came to the HUD, and the answer to the
    command came nowhere. Now the HUD has that answer: talk in the room takes none away.
  - The same with "stop" and "cancel": what the user had stopped was shown.
  - News left the HUD at the answer to a question that was asked while a speaker still worked, when
    no news was there for the user to read.
  Tests: `eileen-sim::invariants::tests::unnamed::*`, `eileen-sim::it::unnamed::*`,
  `eileen-sim::it::pr_seeds::room_talk::*`,
  `eileen-sim::it::pr_seeds::the_seeds_reach_every_answer_of_the_judge`,
  `eileen-core::tests::no_speaker::a_command_right_after_the_loss_takes_the_place_of_the_rest`,
  `eileen-core::tests::no_speaker::a_reply_that_the_user_stops_right_after_the_loss_is_not_shown` and
  `eileen-core::tests::no_speaker::a_question_asked_while_a_speaker_worked_leaves_the_news_on_the_hud`.
- What no speaker plays is on the HUD (`wp1/no-speaker`). The audio component reports
  `PlaybackEvent::Stalled` when the speakers' device took no samples for 2 s, as when the only
  headset is gone, and then at the first samples of each utterance until a device works again. A PC
  that never had a speaker gets it at each utterance. The core stopped the utterance and did no
  more, so an answer was neither heard nor shown, and nobody heard the earcon that says that a
  question was taken. Now:
  - What was not heard of an answer goes to the HUD's line, as on a mute, and what the brain still
    writes of it follows there. The line begins with the word that she was on by the device's last
    report. It stays until the user asks or tells her something newer, and talk that may not be for
    her takes nothing away. What the user had stopped before is kept for "go on" and not shown.
  - Her next answer is tried aloud all the same, and goes to the HUD when it comes back as
    `Stalled`. So she speaks as soon as a device is there, and a report that never came cannot keep
    her silent. "Go on" tries all that was only shown, the end of the answer too.
  - News of a job waits for a speaker, as it waits for the end of a mute, and is on the HUD
    meanwhile: on the line when that is free and no answer is about to come there, otherwise in a
    row of its job. So it takes the place of no answer. A speaker that is lost in the middle of it
    leaves it waiting whole. What the jobs of a call came to is on the line after the call, at the
    end of what is there.
  - News leaves the HUD when it is told, once a speaker is back. A PC may never have one, and
    nothing says that the user read it. So it stays beside the answer to what they ask next, since
    that is when they look, and leaves with the question after that. Only an answer that has come
    counts, or one question that the recognizer cut in two would count as two, and so does no talk
    that may not be for her, nor a script's question.
  - While no speaker works the HUD's line says "Thinking..." for a question, as on a mute. Sound
    that a device took (`Played`) or `DeviceChanged` ends all this.
  The simulated device now does as the real one. From a `Stalled` until a `DeviceChanged` it keeps
  no samples and reports the first of each utterance, before the word that its clause is ready. It
  answers the stop of such an utterance at once, and of one that it had played only when another
  device is there. Before, it played on. The generator loses it in one draw of eight, so that an
  eighth of a run's steps have no speaker. Invariant 19 has the rules (`invariants/speaker.rs`): an
  earcon is a sign only while a speaker plays it; her speech is over within 100 ms; what she had not
  said is on the line from then on, and what the brain still writes of it after it; she tries an
  answer aloud before the line has any of it; and the newest three pieces of news are on the HUD
  until the user has asked for two things beside them. Invariant 3, now in a file of its own
  (`invariants/heard.rs`), goes by the last report of a device that was lost, since nobody knows how
  much of the samples after it was heard.
  Read first: LiveKit Agents (a1e3c415), where a reply is text in place of sound only if the session
  has no audio output at all. An output that is swapped in the middle of a reply counts as heard
  what it reported last (`voice/io.py`, `set_next_in_chain`), and what it had not played is cut from
  the history and lost to the user (`voice/agent_activity.py`). Pipecat (7d96b511) drops a frame
  that it could not write and keeps its words out of the history (`transports/base_output.py`,
  `_audio_task_handler`), and OVOS (`ovos_audio/playback.py`, 5e9250b5) logs that its player failed.
  None of them tells the user. Taken: the last report says what was heard. Better here: whoever
  cannot hear the answer reads it, from the word where the sound broke off.
  For the news: Home Assistant (207ec49e) refuses an announcement to a satellite that is busy, and
  has nothing in place of sound (`components/assist_satellite/entity.py`). OVOS's screen
  (`ovos_gui`, c4a6c869) keeps notices outside the page that it shows, each set and cleared by its
  id (`gui1.py`, `NOTIFICATION_TOPICS`). dunst (d2f02026), a notification daemon, lets no notice
  time out while nobody is at the computer (`src/queues.c`, `queues_notification_is_finished`).
  Taken: news has a place of its own and does not leave by the clock. Better here: it is told aloud
  once that is possible.
  Not covered: nothing says that no speaker works, so the words on the HUD are the only sign of it.
  The HUD draws three short lines of its line and one of a job's row, so of a long answer or of news
  with the worker's own words only the beginning can be read. "Go on" says all of it once a speaker
  is back. A computer that started with no speaker at all gets no `DeviceChanged` for the first one
  that is plugged in, so news waits until a reply plays on it.
  A question that may not be for Eileen gets no sign when an older line is there. News that is told
  once a speaker is back clears the line, as it does after an unmute. A device that is back with
  nothing to say so is noticed at the next reply, and news waits until then. "Go on" while the brain
  still writes the reply loses its end. And a device that takes the sound and plays nothing, such as
  a screen without speakers or a PC that is turned down to 0, passes for one that works: the core
  gets no word of the volume.
  Tests: `eileen-core::tests::no_speaker::*`,
  `eileen-core::announce::tests::a_line_that_was_cut_off_is_the_next_again_but_in_no_newer_ones_place`,
  `eileen-sim::invariants::tests::questions::speaker::*`,
  `eileen-sim::invariants::tests::audio::invariant_3_takes_what_a_lost_device_reported_last`,
  `eileen-sim::parts::tests::a_lost_device_takes_nothing_and_says_so_once_for_each_utterance`,
  `eileen-sim::it::world::an_answer_that_no_speaker_takes_is_shown_and_the_next_one_is_tried_aloud`,
  `eileen-sim::it::world::a_lost_speaker_says_so_before_a_clause_is_ready`,
  `eileen-sim::it::pr_seeds::the_seeds_lose_the_speaker_under_her_words`,
  `regressions/no-speaker.toml`, `regressions/no-speaker-newer-command.toml` and
  `regressions/go-on-after-a-call.toml`.
- A question whose calls to the model get no answer ends with the reason (`wp1/why-no-answer`,
  BUILD.md section 2.3, "When the model gives no answer"). The vendor's CLI tries a failed call
  again ten times, which takes about three minutes, and the core heard nothing of that. On a
  computer that was offline the user got silence for about a minute. Then the harness took the brain
  for one that hangs and ended it, and she said that Claude Code took too long to respond, which
  mends nothing. The harness now tells of each such call (`BrainEvent::Service`, WP3), and the core
  uses it (`brain/service.rs`):
  - From the first call that fails the HUD's line says what is wrong and that it is tried again,
    such as "Can't reach Claude, trying again". It does so while she can speak too, since there is
    nothing else to hear or see, but leaves a line that has her words.
  - The question ends 10 s after the first call that failed since one got through, or as soon as the
    next try would come only after that. With the CLI's waits that is after some 7.5 s, or five
    tries. She says what is wrong and what the user can do. The reset of a plan's limit is said the
    way people say a time: "3:45 pm", "tomorrow at 9:00 am", "Saturday at 3:45 pm" or "January 8 at
    9:00 am" (`clock.rs`, `spoken_end`).
  - The brain's process is not at fault. It gets `BrainCmd::Interrupt` and stays, so the next
    question needs no cold start. That one has at least 2 s, three tries, since the user knows by
    then and wants to hear whether it works. One that takes the place of a question that still
    waited has only that one's time left, or a user who keeps asking would never hear why. A minute
    after the last call that failed, also by the clock of a laptop that slept, it is 10 s again: its
    network may need a moment.
  - When part of the answer was heard or shown, she says that this is all she has, without the
    sentence that broke off. When she did something for the question she tells what, and that this is
    all, with no "ask me again", which would do it twice. A reply that the user stopped or closed
    ends without a word.
  - A call can fail in the middle of an answer. The model then goes on from there, and so does she,
    or it gives all of the message again (`FailedCall.starts_over`), in words of its own. Of the
    first one nothing is left to go on from: its unfinished sentence would run into the second. So
    she says "Let me start again." when any of it was heard, and the second takes its place on the
    HUD. What came before the turn's last tool call was a message of its own and stands
    (`brain/service.rs`, `Message`): "Let me check that." is not said twice, and a table shown before
    a lookup stays. A message begins with the first text after a tool call and not with the call,
    since what was held back is given out in between. And a new message can be a tool call alone.
    Then what broke off goes at once, and what follows the call is not glued to it.
  - The bus has the error (`UserErrorKind::NoAnswer`) in the words that she says, once for each cause
    until a call gets through. So the console does not repeat it for each question.
    Talk that may not be for her gets the reason only then too, or she would say it again with each
    sentence spoken in the room.
  The calls of the simulated brain fail in fifteen ways (`parts/outage.rs`), drawn at the fault
  site `sim.brain.no_answer`; in some of them its answer comes anew, in other words. Invariant 19 has
  the rules (`invariants/service.rs`): such a question ends in time and not sooner, the HUD's line
  says that it is tried again and says so no longer than that, at its end she names the cause, and
  nothing is left of a message that came anew, before which she says that she starts again
  (`invariants/anew.rs`).
  Read first: LiveKit Agents (a1e3c415), a voice agent that gives a model's call three more tries, 2
  s apart, with 10 s for each. Taken: a limit in seconds. Better here: it counts from the first
  failure and not for each try, whichever question it was for. Cherry Studio
  (e509dd3f) and hello-halo (7214f228) show a retry with a countdown for as long as it takes. Taken:
  the retry is shown at once and goes with the first sign that a call got through. Codex (f8cc658d)
  names the time of a limit's reset, with the day when it is not today. Taken.
  Runs in which a quarter of the calls fail found two older mistakes. The name above a deep answer
  that came back on the panel stayed when another answer had the same words, and news of a job left
  the HUD one question too early when it came while the brain decided whom an earlier one was for.
  A network that takes everything and answers nothing gives the first such event after ten seconds
  (`wp3/no-answer`), and the question ends ten later. Not covered: she does not come back to the
  question by herself once Claude can be reached.
  Tests: `eileen-core::tests::service::*`, `eileen-core::tests::starts_over::*`,
  `eileen-core::clock::tests::*`, `eileen-core::user_error::tests::*`, `eileen-sim::invariants::tests::questions::service::*`,
  `parts::outage::tests::*`, `parts::tests::an_answer_waits_for_a_call_that_gets_through` and
  `it::world::a_question_ends_soon_while_claude_cannot_be_reached_and_the_brain_stays`, and for the
  older mistakes `tests::screen::the_same_words_from_another_answer_lose_the_name_above_them` and
  `tests::no_speaker::a_question_that_proves_to_be_for_her_leaves_what_came_after_it_on_the_hud`.
  The file
  `no-answer-go-on.toml` keeps a run that is right: "go on" plays the rest of an older reply in place
  of a question whose calls fail.
- A job whose calls to the model get no answer says why it failed (`wp1/job-no-answer`, BUILD.md
  section 2.3). It said "the worker reported an error", whatever was wrong:
  - The core keeps the last failed call of a worker's turn (`WorkerEvent::Service`). When the turn
    ends in an error after one that the CLI gave up, that call is the cause: "The report failed:
    your Claude plan's limit is used up until 3:45 pm", "Claude could not be reached", or "Claude
    was having trouble". One that would be tried again explains nothing, since it may have got
    through since, and neither does one of a turn that a steer interrupted. A job has no patience
    of its own: it waits for as long as its CLI tries.
  - Such a call is a cause outside the job (`unserved.rs`), and so are a CLI that is missing, too old
    or signed out and an account that the vendor does not serve. Others are about to fail for the
    same, so an agent of a fan-out that fails for one gets no line while others work on. The
    fan-out's own line says it once, with how the others ended: "Flaky login tests is done: 2 of 3
    agents finished. The other failed: Claude could not be reached." When the agents failed for
    several such causes, the same line says first who failed for which: "Agent one and agent three
    failed: Claude could not be reached." It is one piece of news, since the queue has room for four.
    What went wrong with an agent itself is told at once.
  - The causes are compared, not their sentences: two agents can hear of one limit with different
    times, or with none, and it is one limit.
  - A line can wait for hours, for a mute or a speaker, and stay on the HUD through a long call. One
    that names a time is put into words when it is said or shown, and each time it is: "until
    tomorrow at 3:00 am" at midnight, "until 3:00 am" after it, and "was used up" once that has
    passed. What is left on the HUD of a line that a mute cut short stays in the words she began.
  - The one line after a call names the cause too, when one explains every job that failed. It
    counts a fan-out that failed as one job, and of one that is done the agents that failed too:
    "During the call, 1 job completed and 2 jobs failed: Claude could not be reached."
  - A lookup that nobody asked for says on the HUD what kept it from looking, and nothing aloud.
    That line stays until the next question, so its time too is put into words at each new state.
  - A missing CLI has its own words, "Eileen found no Claude Code to start". It was "the worker
    stopped before it finished". The answer to a question says no longer that the user should make
    sure it is installed: one with its files in another place than Eileen looked counts as missing
    too, and then an update of hers helps.
  Some turns of the simulator's workers meet a brain's kinds of outage (fault site
  `sim.worker.no_answer`, drawn at each `Bind` and `Prompt`). Invariant 4 adds what a CLI waits
  between its tries to the job's deadline and to its fan-out's, wants the cause of a call that was
  given up in the job's failure and one that all failed agents share in the fan-out's, and allows a
  cause in no other.
  The core's timers moved out of `lib.rs` into `timers.rs` as they are, since that file was full.
  Read first: Orca (stablyai/orca at 6a13c380, `src/main/bots/bot-item-usage-limit-wait.ts`) says
  one line for an item once all of its workers have stopped on their plan's limit, and none while
  one goes on. Taken for a fan-out. takt (nrslib/takt at 111e0282, `ParallelRunner.ts`) ends a
  parallel step as limited when one of its agents is, whatever the others did, because it then
  moves the step to another provider. Better here while there is one provider: what the others
  finished counts, and is said in the same line.
  Not covered: a fan-out that is cancelled whole drops what it held back of its agents' causes, and
  so does a restart of the core, which interrupts the fan-out. The simulated user asks for a fan-out
  only in the scenarios, not in the random runs. A job does not wait for the limit's reset to go on
  by itself, which Orca offers. The HUD shows no tries of a job, since the core fills no job rows
  yet.
  Tests: `eileen-core::tests::job_service::*`, `eileen-sim::invariants::tests::jobs::*`,
  `eileen-sim::parts::outage::tests::a_jobs_work_waits_for_the_call_that_gets_through` and
  `eileen-sim::it::jobs::unserved::*`.
- No question goes on to paid usage credits without the user's yes (`wp1/ask-credits`, BUILD.md
  section 2.3, "When answers begin to cost extra"). Past a limit of the plan that is used up, a
  vendor with credits turned on goes on and bills. Nothing here noticed:
  - The core has the limits that credits pay past (`credits.rs`): the plan's own and one for each
    model that is counted alone, each until its reset, or for five hours after it was last told when
    the vendor names none. A limit is new once for each reset, so an event that comes again, or that
    names the same reset a second later, asks nothing.
  - The answer that told her is given to its end. At the next pause she asks: "Your Claude plan's
    limit is used up until 3:45 pm, and that answer cost usage credits. Shall I go on with them?"
    The question is an approval of tier 1 and stands on the HUD (`HudState.approvals`, which nothing
    filled until now) for `approvals.deadline_min` after the user's last question that waits for the
    answer. It has a row in the approvals table. While she listens for the answer she says nothing
    else, a deep answer neither: a yes to what that one asks would count for hers.
  - A question for the brain meanwhile hears why it waits, and the newest one is kept, but none of a
    program's in the place of the user's. The yes or the reset sends it, with the authority that it
    came with. A no or the deadline lets it go. Whatever needs no model works as before, and no lookup
    is begun ahead of time.
  - Yes and no count with a click, with the key, or aloud: for 20 s after she has asked and 300 ms
    more have gone, by when the words began, only when they are nothing but a yes or a no, and only
    while her question is the last thing that she said, since a yes can be to something else then.
    "Okay" alone is neither, and takes no waiting question's place. An answer that comes while she still asks gets "Shall I go on with usage
    credits? Say yes or no once I have asked, or click it." Typed words, `eileen say`, a turn heard
    late and speech in a call never count. "Go on" after that time, or after she was stopped in the
    middle of her question, has her ask again and listen.
  - More of a question that a pause cut (#1425) joins the part that waits, and stops her so that she
    says why the whole of it does. Other talk without her name, and words that only sound like it, are
    greyed meanwhile: the brain would say whether they are for her, and it is not asked.
  - She names a time only when each limit that the calls wait for has told its reset, since a yes
    holds for all of them. If one has not, her question says "Your Claude plan's limits are used up,
    and answers cost usage credits until they reset": the reset that nobody told can be days after
    the one that somebody did.
  - Her question asked again takes no words off the HUD that the user has not had yet. "Go on", said
    before playback has reported where she stopped, leaves what that report brings on the line. A
    yes that was dropped beside other audio no longer brings her question back once she has said
    something newer, nor while she may not speak. Random runs of `flaky-sidecars` led to both (seeds
    2001233 and 2001275 at 3c83bf2), and `regressions/` keeps three short ones. In the first of the
    two she was right, which invariant 19 knows now: "go on" may bring her question in the place of
    what the user could read by then.
  - There are two new timers: the question's deadline and the seconds left for an answer aloud.
  - The simulator has a brain whose answers begin to cost extra (`sim.brain.paid`), in four ways, and
    a user who answers aloud, with the key and with a click. Invariant 19 has the rule: from the step
    after the news, nothing goes to the brain without a yes that counts, by the end of the step that
    took a question the user has read or heard why it waits, and the yes or the reset sends it.
  Read first: Hermes' official plugin (NousResearch/hermes-official-plugins at 4ee5f2e9,
  `claude-subscription-directsdk/extra_usage.py`) has four modes, and its `ask` refuses every call
  until the user allows this limit's window. Taken: one yes for each limit, until it resets. Better
  here: the question that was refused is kept and sent with the yes. clodfarm (matank001/clodfarm at
  2c839ec9, `governor.py`) starts no agent while the account draws on credits. Taken for the lookup
  that begins ahead of time; jobs come next, below.
  Chosen where the plan leaves it open: a question waits for half an hour at most, reset or not,
  since nobody waits for its answer any more hours later. A restart forgets the yes, so she asks again
  at the first question. The snapshot has room for one limit and not for the model that it counts, so
  the core keeps the one there that the brain waits for, and not the last that any session heard of.
  A question that is open when the core restarts keeps its row in the approvals table without an end.
  Not covered: a job still starts and goes on while credits pay (`wp1/jobs-ask-credits`, next). Media
  is not paused for her question, since nothing in the core does that for any approval yet (section
  2.5). Other audio turns the voice off since `wp1/beside-video`.
  Tests: `eileen-core::tests::credits::*`, `eileen-sim::invariants::tests::credits::*` and
  `eileen-sim::it::world::questions_wait_for_a_yes_once_paid_credits_go_on`.
- No job goes on to paid usage credits without the user's yes either (`wp1/jobs-ask-credits`, BUILD.md
  section 2.3, "When answers begin to cost extra"). A session worked on past the limit, and billed
  each further step of its task:
  - After every step the core works out which jobs wait (`credits/jobs.rs`): each one whose model a
    limit holds, whether its own worker told of the limit, another one's or the brain. News of a
    limit, a yes and a reset are thereby one case.
  - A job at work gets an interrupt and keeps its session, its row `Blocked` and the bus the reason.
    A yes has it go on, told why it was stopped and what the user added meanwhile. If its turn ended
    by itself before the interrupt came, it is over, unless the user added something, which is then
    its next turn. One that has not begun gets no session, or no task when its session is there
    already, and a steer is kept for it ("Told the report, which waits.").
  - Jobs go on by themselves at the reset, however late it is: the user still wants the work then,
    and nobody has to be there for it. A timer of the wall clock's time wakes the core. When nobody
    told when the limit resets, its end after five hours is a guess, at which no job goes on: she asks
    again.
  - The question is about one model, since a limit can count one alone: the brain's while the user's
    own questions wait, else that of the job that asks. It names what waits: "Your Claude plan's limit
    for the model that the report uses is used up until 1:31 am, so it waits. Shall I go on with usage
    credits?" The agents of a fan-out wait one by one, and are named as the whole, which stays
    `Running`. Words for the whole of it reach the agents at work, and she says which ones wait.
  - A limit of one model counts it by family, so the settings' name for it, the vendor's short one and
    a version in full are the same model.
  - A new job after a no brings the question back, and so does a reroute to a model that waits. One
    that comes while she asks about its model joins that question: she asks it again at the next
    pause, with the new job in it, and there is as much time for the answer as at first.
  - After a no to a limit of every model a yes to one of them would change nothing. So she asks about
    a limit of a job's own model once the other one has reset.
  - A lookup begun ahead of time does not wait but ends, as nobody asked for it. A job that waits can
    be cancelled, and no worker that never began is told so.
  - The simulator has workers whose turns begin to cost extra (`sim.worker.paid`). Invariant 19
    follows each job, session and model: no session starts and no turn begins while its model is held,
    a turn that goes on past the news is stopped in that step, and no job waits that costs nothing
    extra. Invariant 4 lets a job wait for as long as that lasts.
  Read first: clodfarm's `governor.py`, as above, starts no agent on credits and lets those under way
  go on. Better here: work under way stops at the step that would be billed next, with its session
  kept, so nothing is paid for that nobody agreed to and nothing is done twice.
  Not covered: a job that a restart of the core finds at work, which the restart ends as before. The
  snapshot has room for one limit and no name of a model, so a restarted core knows only the one that
  the brain waits for: a new job of another model pays for one step before she asks again.
  Tests: `eileen-core::tests::job_credits::*`, `eileen-sim::invariants::tests::credits::*` and
  `eileen-sim::it::jobs::paid::*`.
- Next, in this order. WP3's follow-up to #161, which binds a worker on `WorkerEvent::Ready`
  for slice S1, edits `job.rs` and builds on this pull request rather than beside it.
  1. `wp1/speech-late`: the rule for turns heard late (section 2.8), with the simulation test
     of a named command spoken while the speech process restarts and acted on once from the
     replay; WP4's first part added `SpeechStarted.replayed` (#136).
  2. Done for invariants 4, 5 and 12 (above). What remains is a deadline that counts from an
     approval's own, once a simulated job waits on an approval.
  3. Done for invariants 2 and 3 and for invariant 9's mute, microphone and call parts
     (above). Invariant 9's bound on "cancel" reaching the worker and the lease's physical
     input follow with those parts of item 4.
  4. The rest of the full `Core::step` in section 6.3's order: the addressee gate of section
     2.8, intent dispatch, the fact path, `Act` jobs, the brain turn (with narration for the
     focus job), sessions and the warm pool, memory admission (with the worker cap in place of
     `job::MAX_LIVE`), the permission gate, approvals, announcements as data, the input lock,
     the journal, the settings flow, the regret window, forget, route proposals and the
     first-run state machine (the source of a cancel is done, above);
     `jobs_control`'s `show_changes`, `keep` and `undo` once `FIXME(#5)`'s worktree and
     snapshot wiring lands, naming jobs that include finished ones (section 2.5), with a test
     that "undo that" right after a coding job's completion is announced, while another job
     holds the focus, restores the coding job; the contracts amendment that adds to
     `CoreSnapshotV1` the speech process's life, the HUD's line and the rest of the live state,
     each with a default, with a restore for replay that skips what only a resume does,
     lifting section 3.3.16's rule that strict replay of the minimal core starts only from the
     core's start, and tested by a strict replay from a mid-session checkpoint, taken while
     speech is up and a job is running, that matches the recording; `eileen-replay`'s strict and scenario modes (strict
     mode refusing any checkpoint of the minimal core but the start's, with a plain message, if
     it lands before that amendment); and the scenarios of `scenarios/feel/`,
     `scenarios/jobs/` and `scenarios/first-run/` (acceptance 10).
  5. `wp1/machine-fit` and the speaker gate once WP0's `wp0/machine-contracts` merges, with the
     `heavy-app` and `roomy` profiles and `scenarios/machine/`, and with the first reload the
     core orders that stops recognition, the speech process's reload rule (the 5 s count
     suspended until the reload's first `Heartbeat`, a kill when none comes within 120 s) and
     its simulation test (section 6.3 as #146 amended it); the D77 parts once WP7's amendment
     of section 3.3.13 merges (acceptance 17).

## Surprises

- The minimal core orders no reload that stops recognition, so the suspension of the 5 s
  heartbeat count from such a reload to its first `Heartbeat` has nothing to start it yet. #146
  amended section 6.3 to move it, with its simulation test of a reload whose first `Heartbeat`
  comes within 120 s, to the machine profile's core part, which orders the first such reload
  (item 5 of Next above).
- The minimal core's `CoreSnapshotV1` is a resume snapshot, not a replay checkpoint. It lacks
  the core's live state (the speech process's life, the HUD's line, the turn phase, the
  utterance holding the floor and what Eileen last said, live timers, the brain turn, the
  announcement queue and the speech turns already handled), and a core restored from it
  interrupts the unfinished jobs and starts speech again on its first step. So strict replay of
  the minimal core starts only from the checkpoint taken at the core's start, and an incident
  whose start checkpoint has left the flight recorder's ring replays in scenario mode (sections
  2.13 and 3.3.16 as #188 amended them), until the contracts amendment with the full
  `Core::step` carries every field and a restore for replay skips what only a resume does (item
  4 of Next above).

- A brain reply streams in, so it reaches the speech process as several `SpeechCmd::Speak`
  commands naming one `SpeakId`, clauses numbered on across them, and a `Drained` can come while
  the reply is still open (synthesis behind playback). The contract does not say this yet; the
  pull request proposes the wording for WP4's speech process and audio driver.
- Dumping and re-parsing the flight-recorder ring after every step costs time in proportion to
  everything recorded so far, which the real core's spans made too slow for the pull request
  seeds. The simulator now collects span records as they happen and checks invariant 13 only
  after a step that produced one.

- The exhaustive bench reports every tick. The world's 50 ms between `Played` reports can
  leave four 10 ms callbacks (960 samples) unreported when playback stops. A request can
  stop playback and need the prefix in the same step, before the device can answer (#151).

## Decisions

- One interrupted utterance and one next request can wait for `Stopped`. The request waits
  so the brain gets the prefix once and `SpeakingStopped` precedes the next `Speaking`.
  The stop normally takes one callback. After 100 ms (two reporting intervals) the core uses
  the latest known position once and ignores a late report. A `Drained` can describe an
  earlier batch of audio. The core keeps its inferred boundary for a dry queue that never
  answers the stop. An explicit stop or confirmed pause takes precedence. Without either,
  the count can be short between reports or long after a stale drain. A call turn waiting
  there holds its words until it is sent, and a newer request drops them rather than
  carrying them forward (section 2.8).
- The `heavy-app` and `roomy` profiles wait for `wp1/machine-fit`: section 6.3 runs them on
  WP0's fixture machines (the 32 GB fixture for the heavy app), which come with the machine's
  facts. `low-memory` already carries a heavy app on the owner's shape, so the world's app that
  grows and closes is exercised on every pull request.
- The CPU's busy percent and the power state reach the core in section 2.16's
  `MachineEvent::Load`, which arrives with `wp0/machine-contracts`; until then the world keeps
  them (`World::load`) and tells the core nothing, so no input is invented outside the
  contracts.
- A world fault site is reached only inside a step (while the step's input or effects are
  applied), so a record's `seq` is the same in the run and in the replay. A site the core names
  later is recorded after its step and refused by a replay, which cannot fire inside the core.
- A stalled brain process hears no interrupt until its whole late answer has been sent, judged
  by time rather than by turn, and answers the next turn sent to its slot only after it, as a
  stuck CLI would; the other slots answer at once. The core's per-turn filter (it accepts text
  only for the turn in flight) already drops the late answer, which `it::world` shows; the
  per-instance filter of invariant 15 is shown through the core once the core starts a fallback.
- A turn sent to a slot with no process is refused at once from instance 0, as the harness refuses
  it; the primary runs from the start as instance 1, as the runtime starts it before the core's
  first step.
- A memory reading is due every 5 s of virtual time and goes before a timer or a part's answer
  only when strictly earlier, so the readings never reorder what the slice tests deliver.

- The core strips the assistant's name before it calls the resolver and passes the lower-cased
  words that remain. A spoken turn during a call needs the name first. Otherwise the name can
  come first or last.
- The name may follow a greeting or a filler ("hey Eileen", "okay, Eileen", "no, Eileen, stop"),
  which is how people call an assistant: the wake words that openWakeWord ships are "hey jarvis",
  "hey mycroft" and "hey rhasspy" beside "alexa"
  ([its README](https://github.com/dscripka/openWakeWord/blob/368c03716d1e92591906a84949bc477f3a834455/README.md);
  its code is Apache-2.0, its models CC BY-NC-SA, and Eileen takes neither). Those engines listen
  for one fixed phrase; here the words before the name are a short list and the name is the
  user's own, so "I told Eileen about it" still does not call her. Words that also start talk
  about her ("so", "well", "oh", "yes", "yeah") are not on the list: "so Eileen said it would
  rain" stays room talk. The name is tried from the first word on, so a calibration alias that
  begins like a greeting ("hi lean") still matches, and "okay, Eileen" with nothing after it
  leaves "okay" for the resolver. During a call nothing may come before the name, since the
  people in it greet each other that way (BUILD.md section 2.8, "an utterance that begins with
  the assistant's name"). Tests: `addressee::tests::a_greeting_or_a_filler_may_come_before_the_name`,
  `tests::hey_and_the_name_address_a_request` and the simulator's `it::barge_in::a_call_rejects_unnamed_greeted_and_trailing_name_commands_even_after_release`.
- A dropped speech start can leave a partial or speech end as the first sign of a call turn.
  The core remembers its ID alone. Mute, speech loss and a newer turn retire the open ID.
  A final with no matching open turn is discarded because its origin is unknown. The speech
  ring replays unconfirmed audio in order under new IDs. After a call, replayed starts keep
  the call rules until a fresh live turn finishes and confirms the audio through that turn.
- A worker session's `SessionSpec` leaves the hook and shim endpoints empty for the runtime to
  fill at spawn (it mints the tokens), and names its working folder `run/<session>/cwd`
  relative to the data directory. A general job's is `jobs/<first session>/<day>-<slug>`, which the
  harness replaces with the full path of a folder in the user's jobs folder
  ([WP10-linux/jobs-folder.md](WP10-linux/jobs-folder.md)).
- Effects carry the core's own `seq` counter, kept in the snapshot as `effect_seq`.
- The local time reaches the core as `CoreConfig.local_time`, an initial offset and the
  changes the runtime read from the time zone's rules at start for the current year and the
  next; the core takes the change with the latest `from` at or before the step's wall time,
  whatever the order of the list.
- `jobs_dispatch` takes its turn and authority from the core's record of the brain turn in
  flight, not from the call's `CallOrigin`, and only from the brain's shim: the shim protocol
  carries neither, so the claim is filled outside the core and is not trusted.
- An `eileen say` turn may mute, stop and cancel, but an unmute from it is
  routed with the reason `unmute_by_hand` and capture stays off; nothing is spoken, since
  Eileen is muted. Cancel stays, because it only stops work the user started.
- A brain turn that replaces one still unanswered holds both utterances with the weaker
  authority, so an `eileen say` request neither rides on a spoken turn's authority nor drops
  the spoken request.
- The safety and control commands the minimal core does not run (section 2.4, precedence 1:
  "that was for you", undo, forget, off the record and the rest) are answered "I can't do that
  yet." and never reach the brain. Other core commands, such as "how's it going", still go to
  the brain, which can answer them from its read-only tools.
- A worker gets its kind's built-in tools narrowed to `Read`, `Grep`, `Edit` and `Write`, the
  file tools the minimal hook can check. `Glob` is left out: its pattern can reach outside the
  job's folder while only its `path` carries a path fact. `--allowedTools` repeats them with
  `mcp__eileen__*`.

- The backoff resets when the process goes down after a minute up, measured from its `Ready`
  to its last `Heartbeat` for a hang and to the `Exited` for an exit, rather than on a
  heartbeat a minute in: the reset needs no input of its own, and a hang is not credited with
  the 5 s it took to notice.
- The HUD's line keeps its start and is cut at 4 KiB with " ..." rather than keeping the
  newest text: a full line takes no more, so a long reply stops resending the HUD state, and
  the start of a reply is what the user reads first.
- Muting or a call during a reply puts its unheard part on the HUD ahead of any more text
  from the same reply. A newer answer shown while muted keeps the line even if the user
  unmutes before playback reports the stop. The unheard part stays available for "go on", shown or
  not, until she begins to say anything else or the brain's next answer comes on the HUD.
- A clause that comes back ready with no samples has nothing to hear, and no `Drained` will come
  for it, so a closed utterance ends with its last clause that has sound, or at once when none
  has. The words of such a clause were not heard: they go to the HUD and are left out of
  `heard_chars`, and on the HUD they go in front of any more of the same reply already shown there. Before `wp1/silent-clause` a reply whose last clause was silent held the floor
  for good once the queue had run dry. The core relies on playback to drop a `Drained` that audio
  queued since has made stale, as it already did. The simulator makes no silent clause yet. Tests:
  `turn::tests::a_clause_with_no_sound_never_holds_the_floor`, the three after it,
  `tests::a_reply_whose_last_clause_has_no_sound_still_ends` and
  `tests::life::words_with_no_sound_go_before_the_rest_of_the_reply_on_the_hud`.
- "Go on" ends the reply in flight only when there is something to play instead, the rest of one
  that was stopped (BUILD.md section 1, E9: "after a real interruption"). Said while Eileen is
  speaking, pausing or still thinking with no such rest, it lets that reply finish. Before
  `wp1/go-on-keeps-answer` it interrupted the brain first, so the words already synthesized
  played on and the rest of the answer never came. One case still loses part of an answer: a "go
  on" that begins with the name and is slow to be recognized, since a partial that has the name but
  not yet "go on" stops Eileen at the 600 ms decision. Tests: the `go_on` tests of
  `tests::barge_in`.
- A primary brain process that exits, while starting or once ready, is started again with
  `BrainCmd::Start` after one backoff step, the speech process's own (1 s doubling to 60 s, from
  1 s again once a process stayed up a minute after its `Ready`), or at once when a turn is sent
  while it is down, since someone waits for that answer; the harness holds the turn until the
  process is ready, and its own readiness deadline ends a start that never gets ready. Before
  `wp1/brain-recovery` nothing started it again, so every turn after a crash went unanswered for
  the rest of the run. An exit before the first `Ready` counts, since the core does not know
  the primary's instance until then; an exit of another slot or of an instance the core moved
  away from does not. Read first: LiveKit Agents' `llm/fallback_adapter.py` (commit 35ad2fe,
  Apache-2.0; nothing taken), whose recovery task retries a failed model in the background
  while requests go to the next one. Eileen has no second brain running in the owner's usual
  setup, so it restarts the same slot, bounded by the backoff so a CLI that exits at once
  (missing or broken, say) is not respawned in a loop, and a waiting user skips the wait. The
  simulator's fake brain now refuses a turn for an empty slot from instance 0, as the harness
  does (it used to start a process for it), and a new fault site, `sim.brain.crash`, ends the
  process after its answer's first text. Not here: the hot spare a crash would promote, and
  the stall swap, both of section 2.3; sending again a turn the crash ended unanswered (it is told
  why the process exited, since `wp3/brain-exit-reasons`); and a `Recycle` with a summary, since the
  core keeps none yet, so the fresh process knows nothing said before the crash. The simulator's first primary and each one after a
  core restart now send `Ready` at once, as the harness does, and a crashing process keeps its
  slot until its `Exited` is delivered, which ends a turn sent to it meanwhile. Invariant 8
  gains `the_primary_brain_restarts`: once the primary exits, the core starts it again within
  60 s, before any turn it sends it, and never while one runs; with the restart taken out, 10 of
  the pull request seeds fail on it. Tests: `tests::brain_life::*`,
  `parts::tests::a_turn_for_an_empty_slot_is_refused_and_a_crash_ends_the_process_after_its_first_text`,
  `invariants::brain::tests::*` and
  `it::world::a_brain_that_dies_mid_answer_is_started_again_and_answers_the_next_turn`.
- The part of a reply after its `---hud---` line (BUILD.md section 2.3, "Turn output") goes to the
  HUD's panel as Markdown, a whole line at a time while it streams, at most ten times a second
  (a line held back is shown by a timer once that time has passed, so a reply that stalls on a
  tool call still shows it), and the rest at the end, and is never spoken. Its first lines replace
  any panel shown before the turn started, unless that begins with them, and any notice still to be
  spoken about one. A deep answer that lands after the turn starts keeps the panel until the user
  closes it, unless the screen part turns out to be the whole reply, which then takes it at its end.
  That deep answer, or one from before the turn that she has not told of yet, stays under the reply,
  and the notice about it is still spoken. Once the user closed the panel with the reply's
  lines on it, no more of that reply comes up, and the deep answer has the panel. A reply that
  answered only on the panel counts as an answer while the panel has it: a failed turn after it gets
  no apology, and the user's next turn does not resend its request. A stopped reply shows nothing
  more, an ignored one nothing, and a
  Markdown rule before the marker ends the speech but keeps the screen part. Before `wp1/hud-part`
  the cutter threw it away. Read first: Pipecat's `utils/text/pattern_pair_aggregator.py` (commit
  a5dc0dd478, BSD-2-Clause; nothing taken), which pulls delimited spans out of the stream to TTS
  by start and end patterns, holding text while a span is open, and LiveKit Agents'
  `voice/transcription/filters.py` (commit 35ad2fe, Apache-2.0), which strips Markdown from what
  is spoken and shows the full text as the transcript. Eileen keeps section 2.3's single marker
  line: the screen part is last, so no closing pattern exists to wait for and the spoken part is
  never held for one (at most the start of a marker is, 11 bytes). The screen part is kept to 64
  KiB, more than the 32 KiB panel, where Pipecat's open span has no bound, and it goes out whole
  lines at a time, so the HUD never draws a half table row, and at most ten times a second rather
  than once a token.
  `---ignore---` and `[addressee: unsure]` came with `wp1/brain-ignore` (below). Tests:
  `tests::screen::*` and `clauses::tests::the_screen_part_*`.
- `wp1/brain-ignore`: words that may not be for Eileen (BUILD.md sections 2.3, "Turn output", 2.8
  rules 3, 5 and 6, and 2.12). An unnamed follow-up inside the conversation window that is no
  built-in command passes the gate on its score alone, so the brain's turn carries
  `[addressee: unsure]` under `[heard]`; a named, typed or sent turn and a command never do. Such a
  turn's reply is held in the core until it is clearly an answer: its first sentence is over and
  more follows, its part for the screen says something, the core accepts a `jobs_dispatch` or
  `jobs_control` from it, it ends with something to say, or 30 words came with none of these.
  Punctuation alone, such as "..." or a code fence, says nothing. Then `Heard` goes on the bus, the
  turn counts for the window and the HUD's topic, and what was held is spoken. When the reply has
  `---ignore---`, nothing is spoken or shown, `TurnRouted` with `Ignored` follows and no `Heard`, so
  the recorder keeps only the number of words of the transcript; the window and topic stay as they
  were, a tool call from the turn is refused, and the next turn does not carry its words. The marker
  has one rule: once complete, in capitals or not, anywhere in the reply before its `---hud---`
  part, it is taken out and never spoken, and neither are quotes or stars left around it or a clause
  it leaves with no letter or digit; fewer than six marks before the first words, such as "...", wait for
  those words, so they are not spoken ahead of it; a reply cut off inside it, past its first three
  dashes, counts as having it. On an unsure turn that has not acted it counts from that moment,
  without waiting for the end of its line; on any other turn it is only left out, and after a reply of
  nothing else she says what the brain did, or the apology. Where it stands is not judged: on an unsure
  turn a wrong guess only greys words that a click runs, while the other way round private words are
  published and she says the marker aloud. When the marker comes after an unsure turn's answer
  began, the speech stops and its HUD line is taken back, but no `Ignored` follows a `Heard`, the
  window and the topic stay moved, and what a mute had cut from that answer can still be asked for
  with "go on"; once the core accepted a job request from the turn it is only left out, since a
  click on the greyed words would start the job again. An unsure turn that ends or fails with
  nothing said was not judged, and neither was one a command cut off (the time, stop, cancel, mute,
  "go on" with something to play, or one not built yet): a second `TurnRouted` says `Brain` with the
  reason `no_answer` and no `Heard` follows. A failure is answered too, as on a sure turn: the
  brain's error with the apology, its exit with the reason. The words of all these turns, ignored
  or not judged, and those merged into them, show greyed on the HUD for 30 s
  (`HeardLine.addressed` false, in memory only), and the
  user's own click there (`HudInput::RunHeardLine` with `physical`) runs them as a new addressed
  turn. A turn the core accepted a job request from is never merged into the next, whose words go
  out alone, marked when unsure: sent again, the request could start its job twice. Accepted: talked
  over before its answer began, such a turn loses that answer, even when the new words are ignored;
  its job still runs and is announced when it ends. Accepted too: unsure words merged into a turn
  with words surely for Eileen are not marked, since an ignored reply would lose the sure request;
  they then stay off the bus and out of a job's `override_words`, which keeps only the words surely
  for Eileen. Unsure words over Eileen's speech still stop her within the barge-in's
  600 ms, and "go on" plays the rest after they were ignored. The cost for a real follow-up is the
  time the brain takes to write one sentence, and a model that writes two before the marker is
  caught late: the words are known by then, and only the speech stops. A brain that stalls while
  text is held keeps it until the turn ends, its process exits (what was held is then spoken), or a
  new turn or a command comes: section 2.3's swap after 30 s without a stream event, which ends any
  stalled turn, is not built yet.
  Read first: Pipecat's `turns/user_stop/llm_turn_completion/llm_extension.py` and
  `turns/speculation_gate.py` (commit f5ebf3e39d, BSD-2-Clause) and LiveKit Agents'
  `voice/agent_activity.py` (commit a65a4396f5, Apache-2.0); no code taken. Pipecat asks the model
  for a marker on every reply, holds the text until one is read, drops the rest after an
  "incomplete" marker, counts a tool call as the model's "complete", and speaks an unmarked reply
  whole at its end; its speculation gate holds, releases or drops a whole reply on a verdict from
  outside the model. Taken: holding the text, and a tool call as an answer. Better here: only an
  unsure turn is held, a plain answer needs no marker and is spoken after one sentence rather than
  at its end, and the words themselves are kept off the bus until then. LiveKit's `StopResponse`
  lets the app's own hook drop a finished user turn, cancelling any reply begun early and leaving
  the words out of the conversation; it is the app that decides there, not the model. LiveKit also
  resumes speech a false interruption paused; here the plan decides a barge-in within 600 ms, before
  the brain can answer, so she says the rest after it did (`wp1/talk-over`).
  Not here: greying words the gate itself turned away (rule 6), "that was for you" by voice, and
  the rest of rule 5's score, all with the full gate of item 4 above. The recorder keeps the brain's
  own text about such a turn (`TextDelta`), which may repeat the words: before anything writes its
  lane to disk, `recording_lines` must empty that text for every turn with no `Heard` among the
  events, as it does with the transcript. That covers a turn that was ignored, not judged, taken on
  by the next or not decided yet, and a missing event costs the replay a reply, never the user's
  privacy. A turn with a `Heard` that took unsure words on may still repeat them in its answer,
  which is on the bus too once spoken (`Speaking`).
  `Resolution::Brain.addressee_unsure` is still read by nobody: the gate decides, not the resolver.
  Tests: `tests::ignored::*`,
  `clauses::tests::the_ignore_marker_is_taken_out_and_noted_wherever_it_stands`,
  `addressee::tests::the_gate_applies_rules_one_three_and_four_in_order` and
  `it::addressee::*`.
- `wp1/clause-cut`: spoken clauses end where a person would pause (BUILD.md sections 2.3, "Turn
  output", and 2.8, the TTS row), in `clauses/pause.rs`. Before, every `.` with a space after it
  ended a clause and the count cut blindly at six or thirty words, so "Dr. Smith", "Dec. 21",
  "3 p.m. in Room 5", "No. 5", "12 GB" and "$5 million" were read apart. Now only a full stop
  after a word that may be shortened waits for what follows: a small letter or a digit goes on,
  a capital ends the clause except after a title (Mr, Dr, Prof, St, Mt and a few more), after
  "a.m." or "p.m." unless a day or a month follows ("3 p.m. Tuesday"), and after other initials
  only before a small word that starts a sentence. A list's "1." never ends one. The cut
  by words takes the latest place where a phrase begins (before "in", "to", "and"), up to two
  words past the most, and never beside a number or between two names. Waiting costs nothing
  after an ordinary word, one letter after a doubtful one, one word after initials or a time, and
  at most three words past the sixth for the first clause, four when the ninth ends in initials. There is no timer: a brain that pauses right after "at 3 p.m. "
  holds that clause until its next word or the turn's end. A `---` inside a line is no longer a
  marker line when the line was cut there while streaming, so a streamed reply and the same reply
  whole are spoken alike; `---hud---` still counts only as a line, as section 2.3 says. A clause
  given out before an ignore marker keeps its marks ("* Fine." in "Well. * Fine. ---ignore--- *
  No."), since a streamed reply has spoken it by then. A property test checks that
  any split into deltas gives the same clauses, markers and screen part; only a screen part past
  its maximum may end a few bytes apart. Prior art read, no code taken: Pipecat
  `utils/text/simple_text_aggregator.py` (f5ebf3e39d), `LiveKit` Agents
  `tokenize/_basic_sent.py` (14f22c9bf4), stream2sentence `quick_yield_boundary.py` and
  `avoid_pause_words.py` (0d94b786cf), Home Assistant's sentence-stream `sentence_stream.py`
  (ba166de913) and UAX 29 rules SB6 to SB8. Better: they wait after every full stop or keep word
  lists; here only a doubtful word waits, and the count looks for a phrase's start. Known misses:
  "No." opening a clause before a number is taken for an answer, "3 in. of rain" is cut, and a
  sentence that ends in initials or a short name before a name or a number ("Elm St. Anna has",
  "vitamin C. Doctors", "Anna. 3 friends") runs on into the next, so in a long one the cut by
  words may fall after the next sentence's first words; ranking that stop first would cut inside
  names ("J. K. / Rowling", "No. / 5"). Tests:
  `clauses::pause::tests::*` (102 replies), `clauses::tests::only_a_doubtful_end_waits_and_never_long`,
  `clauses::tests::a_reply_split_anywhere_gives_the_same_clauses_and_screen` and
  `clauses::tests::a_screen_marker_counts_only_as_a_line`.
- `wp1/whole-sentences` (2026-12-26): a reply is spoken sentence by sentence, not in scraps of one
  (`clauses/pause.rs`). The owner heard the speech "broken up" in the first live run.
  - **What was wrong.** With no comma in it, a first sentence was cut after three to six words, and
    a later one at any comma from its sixth word on. The voice reads each clause as a sentence of
    its own (`ptts` gives it a capital and a full stop), so "I'd start with the login page / because
    that's where most of the errors come from" was heard as two. The short first clause was for
    Kokoro, which gave no sound until the clause was done. Phonon gives its first frame in under
    10 ms whatever the length (decision D101).
  - **Now.** The first clause ends with its sentence, or at a comma from its third word on as
    before, and is cut by words only after sixteen. A comma ends a later clause from its twentieth
    word on. At least four words follow every cut by words, since "at noon." alone would be read as
    a sentence too.
  - **What it costs.** A first sentence of more than six words without a comma waits for up to
    thirteen words more of the brain's text. What Eileen says before a tool call does not wait for
    the call: since #1399 the harness ends each text with an empty line.
  - **Read.** Pipecat 1.19.0 (BSD-2-Clause, `services/tts_service.py`) and `LiveKit` Agents 1.9.7
    (Apache-2.0, `tts/stream_adapter.py`, `tts/stream_pacer.py`) give the voice whole sentences,
    however long. Taken: the sentence as the unit. Better: a long one still starts before it is
    written to its end, and the cut never leaves a scrap.
  - **Tests.** `clauses::pause::tests::a_first_sentence_is_whole_unless_it_is_long`,
    `clauses::tests::the_first_clause_ends_where_a_person_first_pauses`, and the older rows, whose
    sentences got more words around them so that the cut still falls in them.
  - The lengths and known misses in `wp1/clause-cut` above are those of its day.
- While speech is down announcements wait in their bounded queue, as they do while muted,
  rather than going to the HUD; a reply goes to the HUD because the user is waiting for it.
- Simulator invariant 8 bounds each restart to 1 to 60 s after the child went down (its kill or
  its exit, whichever came first), at most six restarts of one child in any 60 s, and no child
  left down past 60 s. Five restarts fit in the first minute of a child that crashes at once
  (1, 2, 4, 8 and 16 s steps), so six leaves one of margin.

- `turn::exhaustive`'s playback tick is one barge-in window, 32 ms, with one device callback
  of 768 samples, rather than the device's 10 ms: every tick is then the same, so states that
  differ only in time are one state, and onset to silence is bounded by three windows and one
  tick (128 ms, within invariant 2's 150 ms). The 10 ms device and acceptance 4's 96 ms plus
  one callback are shown in the world (`it::barge_in`).
- Invariant 2's onset is the user's `SpeechStarted` (or the moment Eileen began, if they were
  already speaking), and the run's first window less one window when no `SpeechStarted` came
  first, since a window covers the 32 ms before it. The 150 ms bound holds whatever the pace of
  the windows, as section 4.7 states it.
- Invariant 9 judges earcons against the mute the core announced, and judges speech, phrases
  and samples against that or the user's request: the mute earcon confirms the request before
  `MuteChanged { muted: true }`, and the unmute earcon follows `MuteChanged { muted: false }`.

- A setup input is one that leaves the core in a standing state a fresh core started from the
  scenario's configuration and fixtures lacks: `SetMute` and `ToggleMute`, `Memory`, the
  `Activity` states (other audio, the microphone taken, the session locked, a presentation),
  `Settings` `FileChanged` and `Voice` `Calibration`. Section 3.3.16 names setup inputs without
  listing them; the list is `trim::setup_kind`, an exhaustive match. Before the first kept input
  trim keeps only the latest of each kind (for mute, the latest `SetMute` and every `ToggleMute`
  after it), since a recording kept for days holds thousands of memory readings and scenario
  mode would schedule every one. Between the first and the last kept input it keeps every setup
  input no other turn or job claims, since those change the state while the turn and its jobs
  run.
- Trim selects by trace context, the turns and jobs a manifest lists (section 3.11: "that turn
  and its jobs"), not by a range of sequence numbers, so another turn's inputs never reach a
  shared scenario and a job's inputs after its turn's last one are kept. This needs the
  recorder to stamp each input with the turn or job it belongs to; turn IDs are minted by the
  speech process at the speech onset, so a turn's first input carries its own.
- A blob's reference count is a small file beside it, written beside its name, synced and
  renamed into place, rather than a database row: the store stays std and zstd only. Every
  failure leaves a count too high (a blob kept too long), never too low: a crash between the
  blob and its count, a line that fails to write part way, a damaged count file (read as
  `blob::UNKNOWN_COUNT`) and a stub `release_blobs` cannot find in a damaged line. The blobs so
  kept wait for a sweep that recomputes every count from every referrer (recordings, incidents,
  trajectories and the learning store's blobs), which eileen-learn's forget owns (section 2.10
  item 12); until it exists they are kept, never deleted early.
- Deleting a recording renames it to a tombstone, releases its blobs once with
  `release_blobs`, and deletes the tombstone, because releasing is not idempotent. The runtime's
  flight recorder and `eileen record` do this when they are wired.
- `float_roundtrip` on serde_json makes a float in a recorded line read back exactly; the
  default parser can be a unit in the last place off, which would break the exact inverse the
  crate doc promises. Features unify across a build, so the root manifest's `serde_json` entry
  carries it (#157), and `eileen-record` takes `serde_json` from the workspace like every other
  member, as section 3.1 requires (#194, an amendment from WP3's lane that closed #185).

- The job graph: `queued` goes to `running`, `failed`, `cancelled` or `interrupted`;
  `running` to `blocked`, `awaiting_approval`, `completed`, `failed`, `cancelled` or
  `interrupted`; `blocked` and `awaiting_approval` back to `running` (`Step::Resume`, which
  also carries the decline at the approval deadline) or to `failed`, `cancelled` or
  `interrupted`. Section 2.5 names the states without the edges. Only a running job
  completes, so a worker that ends before it was given its job fails with that reason.
- A restart interrupts queued jobs as well as running ones (invariant 12 names running
  ones): the admission queue is not in the snapshot and no worker outlives the core, so a
  queued job would otherwise wait for an admission no one will make.
- Ordinals belong to a fan-out's children, in accept order, as section 2.5 says; a job
  outside a fan-out has none, so "agent one" never names it. The contracts' "ordinal among
  live jobs" is read as among the live children of one fan-out. The registry counts each
  parent's children and never lowers the count while the parent is kept, and a child is
  accepted only while its parent is kept and unfinished (`Refused::NoParent`): a fan-out's
  children are accepted with it, and a finished fan-out takes no new ones.
- A child's slug is its parent's slug and its ordinal (`flaky-login-2`), so its branch and
  worktree sit beside its siblings'. A slug drops a leading article and keeps at most 40
  bytes, cut at a word, since it names a folder and a branch.
- The in-place snapshot is kept under `refs/eileen/<job id>` rather than the slug, since a
  slug may come back after seven days and the ref outlives that. The core does not send a
  checkout yet: a coding session works in `run/<session>/cwd`, and no row names a snapshot,
  worktree or branch (`FIXME(#5)` in `job::session_spec`). The harness reads only
  `SessionSpec.cwd` today, records no snapshot and creates no worktree, and the contract
  comments `snapshot_ref` as "a snapshot to restore before it starts". The in-place wiring
  lands with WP3's harness side and a contracts amendment that documents the field as the
  ref to record, so no row claims a snapshot that was never taken. A repository path in
  `cwd` would also be personal data in a field that is not `Personal`; that type change is
  raised with WP3 then.
- Only an absolute path with no `.` or `..` part (a drive letter and a separator, a UNC path,
  or a leading `/`) can become a checkout. The brain's `repo` is untrusted and may be a bare
  name; the harness puts a relative `cwd` under the data folder, so a name such as
  `learning` would make Eileen's own folder the job's, where the minimal hook lets file tools
  write. A name stays in the scratch folder until section 2.5's resolution (the utterance,
  the focused editor, a `project` fact, or asking once) is built.
- The core cannot see the user's uncommitted files, so the overlap rule of section 2.5
  (a worktree when they overlap the files the task names) waits for the runtime to report
  them; `Registry::checkout` takes the fact as an argument and the core passes false.
- Slugs are checked against the jobs the core keeps (at most 32) and the last seven days
  of reservations (at most 1024, `lifecycle::SLUGS_KEPT`). `Registry::resumed` restores
  each snapshot job's reservation from its creation time, so a later eviction leaves the
  rest of the week intact. Jobs dropped before the snapshot cannot supply a reservation
  until the snapshot or the store carries the week's slugs (a contracts change). The
  harness must refuse a worktree path that already exists.
- A repository's key ignores case and the kind of separator only in a Windows path (a drive
  letter or a backslash); a Linux path keeps its case.
- A cancel whose target names no unfinished job cancels nothing; with pronoun resolution
  (`wp1/job-steering`) Eileen says "I can't find that job." when words named one, and says
  nothing for a bare "cancel" with no job open.
- A step a job cannot take from where it is leaves it live, so a later event of its session
  still ends it; only a finished job stops being the live one.
- An `ml_project` refusal puts the `UserError` on the bus (`BusEvent::UserError`, for the
  HUD's card, section 2.13) and returns its sentence as the call's error result with no
  structured output, since a tool result's `output` must match the op's output schema,
  `JobsDispatchOutput`. The brain says the sentence.
- The restart's interruption runs on the core's first step, once, by a flag of its own, not
  on the first step with the speech process off: a later stop and start of speech never
  interrupts a job this core accepted.

- The focus job is the row's `focus` flag, held by at most one unfinished job. A new job
  takes it (a fan-out's parent for the fan-out), as does a job the user follows, steers or
  reroutes to; when it ends, the focus moves to the newest unfinished job outside a fan-out
  that is not an app task. A render the app started takes it only when no other job is open,
  since the user did not ask for it. Each change persists the rows whose flag changed.
- Section 2.5 listed "it right after an announcement" last among the pronoun rules; the core
  tries it first for a pronoun, since the focus job would otherwise always win, and only for
  an unfinished job announced within `conversation.follow_up_s` with no reply since. Section
  2.5 gives that order since #190. `send_brain_turn` records the announced job on the
  brain's `Live` when it routes the turn. A continuation keeps the unanswered turn's
  announcement with its words. `control` passes that job to `Registry::pick` so
  a slow `jobs_control` call cannot change what "it" meant when the user spoke.
  `pick` passes over finished jobs because its callers cancel, focus, steer and reroute.
  A request about what a job did names finished jobs too
  (section 2.5), which `show_changes`, `keep` and `undo` need when they are built. Names
  match after the articles and the words "job", "task", "please" and "now" are dropped. Kind
  and route words name only jobs outside a fan-out, whose children are named by ordinal or
  name, and route words never name an app task or an `Act` job, which no route runs (their
  rows say Claude only because a row needs a route). An ordinal, a name, a kind word or a route
  word that fits several jobs picks the one in focus among them (the focus job, a child or the
  parent of it, or a sibling of a focused child), or asks one question naming the newest
  three; the answer is a new request that names the job, since the core keeps no pending
  question yet.
- A fan-out's children announce only their failures (section 2.5's table interrupts for
  `JobFailed`); their completions are on the bus and the HUD, and the parent's end is the one
  announcement, with Eileen's own count rather than a worker's words. A parent whose children
  were all cancelled is cancelled by the source that cancelled the last of them (the HUD's
  cancel of the last agent cancels the fan-out from the HUD), and one whose children all
  failed fails. The parent settles from a tally the core keeps beside the registry (children
  accepted, completed, cancelled and failed, and the last cancel's source), not from the
  children still kept, since a running fan-out's finished children are among the oldest
  finished jobs the registry drops to make room. A cancelled fan-out cancels its children first,
  by their parent, and ends itself last, by the user's source, so it ends once, after its last
  child.
- Steer is `WorkerCmd::Interrupt` then `WorkerCmd::Prompt`. The core counts the user turns a
  worker owes (`Live.owed`): the bound task's and one per steer, at most 8, and the job ends
  with the last `TurnDone`, so the interrupted turn's own `TurnDone` (errored or not) never
  ends it. A steer to a worker that owes 8 is refused with "the test agent is still catching
  up; tell it again in a moment.", so the brain never says it told a worker that heard
  nothing. This assumes each user turn ends in one `result`, an interrupted one included,
  which WP3's mid-turn interrupt case (its acceptance 3) is to confirm. A steer before the
  session is ready waits and goes with the task in the bind, which cuts the task to make room,
  never the words (at most `job::STEER_CHARS`, the newest kept); a steer to a fan-out's parent
  goes to each running child, and when some owe eight turns the brain hears which ("Told flaky
  login tests; agent two is still catching up.").
- Reroute ends the old session first, so no more than `job::MAX_LIVE` workers run even for a
  moment (`start_worker` keeps that bound, the one place it is kept), then accepts the new job,
  then cancels the old job, so a fan-out's parent never sees all its children end in between.
  The new job keeps the name and ordinal the user knows (`Registry::successor`) with a slug of
  its own, works in the old job's folder, starts with the old job's taint (that folder holds
  what the old job read) and no grants, and is given what the user told the old worker
  (`Live.told`, sent or still waiting) with the task. The old transcript is not attached
  (`FIXME(#3)`): sessions run with no session persistence and the harness keeps no
  transcript. The old job's cancel is recorded by the source of the turn that asked for the
  reroute, as every cancel asked for in a turn is (section 3.3.4, Progress). The new session's
  `cwd` is the old session's, `run/<session>/cwd` or a general job's `jobs/<first session>/<name>`,
  as section 2.5 asks ("the same working directory"); section
  2.12's path classes name a session's own `run\<session>\cwd` its `JobFolder` and "another
  session's folder" `EileenData`, so the runtime's classifier must take the job folder from
  the session's `SessionSpec.cwd`, not from its id, or a rerouted worker's file tools are
  refused. The pull request suggests that wording for section 2.12.
- The router treats a route or a model the brain passes in `jobs_dispatch` or a reroute as the
  user's spoken override, and a depth only when the user said it: the brain turn's L1 override
  ("quick answer", "think hard about this"), which the core keeps on the live turn from
  `Resolution::Brain.depth`, or a reroute's. Section 2.3 has the brain pick the depth of every
  deep answer itself, so a depth it chose is no override: it picks the depth's model only after
  the kind's policy, and no words are recorded. An override is recorded with the brain turn's
  words; an asked model beats a said depth, which beats the policy's model. A deep answer at
  deep depth takes `routing.deep`'s route and model (section 2.3 configures the deep workers
  apart from the brain), after the kind's policy; other kinds at deep depth keep the strongest
  model, and a considered deep answer the mid one. An asked route v0.1 does not build is
  refused; a policy or `routing.deep` naming one falls back to Claude with the depth's model,
  never with a model meant for that route, and the reason says so. A route asked alone is the
  reason given.
- An app task the user started in the app has no turn: its `authorized_by` is the nil turn
  id and its bus events carry no turn. Its row needs a route, so it says Claude with an empty
  model, and its completion is announced with no attribution. Cancelling it, by voice or
  through `jobs_control`, stops the tracking, and Eileen says the app is still running it,
  since the adapter has no op to stop a render. When the apps sidecar exits, each render it
  reported ends as failed on its row and is announced as lost ("I lost track of the render
  when the app's bridge stopped."), and none stays remembered, so a render still running when
  the sidecar is back opens a job of its own. A bridge to Resolve lost mid-render while the
  sidecar runs on is WP6's to report as `RenderDone { ok: false }`. At most `RENDERS_KEPT`
  renders are remembered, the oldest whose job has ended forgotten first; while every one
  still runs, a new render is not tracked. A render started through Eileen's own
  `render_start` call opens its job once the core forwards tool calls to connectors
  (`FIXME(#3)`).
- `jobs_control`'s `show_changes`, `keep` and `undo` are answered "I can't do that to a job
  yet." until the worktree and snapshot wiring of `FIXME(#5)` lands. `interrupt` is answered
  the same way until the pause of section 2.5 is built (with the hands-off pause and the
  input lock): an interrupted worker waits with no turn in flight, which the job's states
  cannot show yet, and its errored `TurnDone` would end the job as failed.

## Outcome

Open.
