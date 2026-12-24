# WP15: Handoffs to screen drivers

The living plan for work package 15 of [BUILD.md](../BUILD.md) section 6.16. It builds decision
[D97](../DECISIONS.md) and section 2.18. [HANDOFF-CONTROLS.md](../HANDOFF-CONTROLS.md) says to the
user what of it holds today.

## Goal

Eileen hands a task to a product that controls the computer itself, OpenAI's Skydive first, keeps
working beside it, and can always stop it. A driver is a manifest and a test run, never a change to
the core.

## Branch, dependencies and files

- Branch: `wp15/<topic>`.
- Depends on: slice S1, WP1's job model, WP5's accessibility routes and input lock, and WP12's link
  for the stop from the phone. The pure machine and its simulator checks need only WP1, and touch no
  file of the slice.
- Owns: the `handoff` modules of `eileen-core` and `eileen-sim`, invariant 17, the `handoff` module
  of `eileen-contracts` when an amendment adds it, the driver manifests, `scenarios/handoff/`,
  `docs/HANDOFF-CONTROLS.md` and this file.
- Shares: the rule for "stop" in section 2.19 with WP16 (outside agents). One stop reaches both.

## Done when

The acceptance list of BUILD.md section 6.16, each recorded under Progress with its evidence.

1. Invariant 17 holds over every seed and in every state one handoff can reach.
2. The stand-in driver in CI, in three forms: stops when asked, ignores the request, refuses to exit.
3. While a handoff runs, a brain answer and a second job that needs no pointer start and finish.
4. Every handoff leaves a receipt, a crash of Eileen in the middle included.
5. A second driver is added with a manifest and no change to Rust code.
6. On the owner's Mac, "stop" ends a live Skydive task, measured over ten runs.

## Progress

- [x] The plan's text for the machine, invariant 17 and the search (#975, #995).
- [x] The pure machine: `eileen_core::handoff`, with a unit test for each rule. Acceptance 2 is
  shown at the level of the rules by
  `a_driver_that_stops_when_asked_is_stopped_once_it_was_seen_idle`,
  `a_driver_that_ignores_the_request_has_its_processes_ended_after_2_seconds` and
  `a_driver_that_refuses_to_exit_is_reported_and_keeps_its_desktop`.
- [x] The simulator: a driver model, invariant 17 and the search over every state of one handoff
  (`every_state_of_a_handoff_keeps_invariant_17`), and twelve broken cores that it finds
  (`the_search_finds_every_broken_core_that_one_handoff_can_show`).
- [x] The simulator: handoffs on three desktops from seeds, in the default run and on each pull
  request (`eileen-sim::it::pr_seeds::handoffs`), and sixteen broken cores that they find
  (`most_seeds_catch_every_broken_core`).
- [x] Check 31 of BUILD.md section 4b.3 (`xtask::pr_meta::controls`), which fails a pull request that
  leaves the controls page naming a test that is gone, calling a control built without a test, or
  listing as not there what is there.

Next, after slice S1: the manifest and its lint, the contracts, the stand-in driver, receipts,
Skydive's manifest, the stop from the phone, and skill drafts from handoffs.

## What was read, and what came of it

| Project, at the commit read | How it stops something | Taken | Better here |
|---|---|---|---|
| [systemd](https://github.com/systemd/systemd/blob/415091c52e906c49b3f3900826adc66063481290/src/core/service.c) `service.c` | A state and a deadline for each step: the stop command, SIGTERM, SIGKILL. A second stop finds it "already on it" | One deadline for each step. A second stop moves none | After its last SIGKILL it gives up and calls the unit failed with processes still there. Here `NotStopped` stays open, keeps the desktop, tells the user, and another stop tries again |
| [Docker](https://github.com/moby/moby/blob/ca531e74f4bc56829ed940802be727c0991f874f/daemon/stop.go) `stop.go`, `kill.go` | A signal, a wait, then a kill. A signal it cannot send shortens the wait to 2 s. A container that will not die still counts as running | What will not go is not over | It learns the end from the system. A driver reports nothing, so the end rests on looks that have to agree |
| [UI-TARS desktop](https://github.com/bytedance/UI-TARS-desktop/blob/3ac2cb8d946d78d5ff92ad17b318eaafa18c178c/apps/ui-tars/src/main/ipcRoutes/agent.ts) `agent.ts` | Sets the state to ended, then aborts the agent's loop. No deadline | Nothing | "Stopped" is said only once it was seen |
| [browser-use](https://github.com/browser-use/browser-use/blob/68dd14f0b5203a086dac0f50acee6b3322e4bd7f/browser_use/browser/local.py) `local.py` | Asks the browser to close, ends it after 5 s, then its whole process group. A browser that is still there is a warning in the log | End all of a driver's processes, not the first | The user is told, with the name of the process |
| [Codex](https://github.com/openai/codex/blob/7a0bcab5565c6d03567ea54057d93ffe0a8bcf56/codex-rs/core/src/tasks/mod.rs) `tasks/mod.rs` | 100 ms for a turn to end by itself, then it aborts the task | Ask first, always with a deadline | It stops its own task. Someone else's program gets 2 s |
| [cua](https://github.com/trycua/cua/blob/0c90e01d6fb749c95daae79a2f1177619713239b/libs/cua/crates/cua-spaces-cluster/tests/pool_model.rs) `pool_model.rs` | A model of its pool, checked in every state, with rules switched off to show that the checks notice, and states that must be reached | The same three ideas for the search | It checks a model of the code. The search here runs the machine itself |

For the check that keeps the controls page true: rustc's
[tidy](https://doc.rust-lang.org/nightly/nightly-rustc/src/tidy/unstable_book.rs.html) fails when its
Unstable Book still has a section on a feature that is gone, and the Rust Reference
[links its rules to tests](https://rust.googlesource.com/rust-lang/reference/+/refs/heads/beta/mdbook-spec/src/test_links.rs)
but only counts a rule with no test and only notes a test that names no rule. Taken: the text is held
to the code, and it fails. Better here: both ways. A test that went away fails, and so does something
built that the page still calls missing.

## Decisions

- **Two questions, one answer.** A look asks whether the driver has a task in hand and whether its
  processes are there. If something acts, an empty process list does not count.
- **Unknown counts as acting.** A driver that cannot be read keeps its handoff open. After a stop
  its processes are ended.
- **Good news takes half a second, bad news none.** Drivers look idle between two steps. With a look
  every quarter of a second, each a tenth of a second long, a driver that stops within 0.9 s of being
  asked is seen to have stopped before the 2 s to the end of its processes are over. The half second
  is an estimate until it is measured.
- **A run of looks has no holes.** Half a second without a look starts it over: the driver may have
  gone on meanwhile, or the computer slept.
- **Proof has to be new.** A run of good looks starts with one that began after the last command and
  after the last bad news came in. Looks may then overlap, so a slow one never holds up the next. They
  are reported in the order they began, so none that found the driver at work is still out when a
  newer one ends the handoff.
- **Idle proves nothing before the driver was seen at work.** It may be about to begin. It has 30 s
  for that. Declined: ending the processes of a driver that does not begin, because nobody said stop.
- **A request may come too early.** A driver first seen at work after it was asked is asked once
  more, so its own Stop is tried on something. One that is not seen at work is ended after 2 s
  although it looks idle, because it may still begin. Declined: waiting out the 30 s, because a stop
  has to be over, or known to have failed, within 5 s.
- **A request that cannot be delivered changes no deadline.** Declined: ending the processes at once,
  as Docker shortens its wait. The looks may still show that the driver stopped, and ending the
  ChatGPT app closes the user's other chats.
- **What a look shows of the driver holds from the last change to it.** That is when it was opened, got
  the task or had its processes ended. Being asked to stop is none: a look under way then can still
  show that the driver had begun, which saves one that stops when asked from being ended.
- **`NotStopped` is not an end.** The driver may still act, so the handoff keeps its desktop.
- **Evidence before deadlines.** A look that arrives together with a deadline is taken first, so a
  driver that was just seen to have stopped is not ended.
- **No deadline ends the handoff of a driver that has the task.** D97 gives a driver no time limit.
- **A shorter wait in the search.** The 30 s are 3 s there. What a handoff remembers is forgotten
  within 2 s, so each further second adds the same states again.

## Surprises

Four gaps in the machine, all found by its checks and closed:

1. A driver that never began its task kept the desktop for good.
2. A look that found the driver at work, but arrived late, was passed over.
3. A look that began before the 30 s to begin were over could start the run that proved that the
   driver would not begin.
4. A look that began before the driver was seen at work, and arrived after, could start the run that
   proved that it had stopped.

Reviews by a fresh reader found three more, closed as well:

5. A driver that began only after its 30 s, with a stop under way, was not asked again.
6. Looks could arrive in any order, and a handoff could then end while an older look that had found the
   driver at work was still out. The simulator had assumed that away without saying so.
7. A look that began before the stop and found the driver at work was passed over, so a driver that
   stopped when asked could still have its program ended.

## Known limits

- A driver that stands idle, or is gone, for longer than half a second in the middle of its task and
  then goes on by itself is taken for done ("What looks cannot show" in section 2.18).
- Work of its own that the user gives the driver during a handoff counts as the task: the handoff ends
  when that is over, and a stop reaches it too.
- On Windows the clock runs on while the computer sleeps, so the 30 s to begin can pass in sleep. A
  driver that had yet to begin is then reported as not begun, and counts as done if it stays idle for
  half a second after the wake. The machine has no input for a wake yet.
- If the way to read `acting` breaks, a handoff ends only when the driver's processes go.
- A driver the user opens by hand is not a handoff, and "stop" does not reach it.

## For the wiring, after slice S1

- `Core::step` gives the machine the user's stop in the same step it stops everything else, and one
  timer for `next_deadline`. New `Input` and `Effect` variants come by amendment.
- The input lock of section 2.6 follows `Handoffs::on`.
- The core's snapshot carries the open handoffs. Instants count from the core's start, so a core that
  starts again moves the saved ones to its own clock first. It goes on looking at the drivers. To ask
  one once more when a stop was under way takes an input the machine does not have yet, and so does a
  wake from sleep, which should give a driver its 30 s again.
- What carries out the acts does them in order for each handoff, but `Act::Kill` waits for nothing: an
  act still under way is given up. The hand-over of the task has a second. One that takes longer is
  given up, one not begun when `Act::AskStop` or `Act::Ended` comes is dropped, and both are reported
  with `Handoffs::undelivered`, after which the task must not arrive.
- What looks reports its looks in the order they began, and one that failed or took longer than half a
  second as unknown.
- `Act::NotStopped` is said aloud and on the phone with the name of the process, which the process
  check supplies.
