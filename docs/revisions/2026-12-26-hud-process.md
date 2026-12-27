# The HUD's process: what it answers, who keeps it alive, and a line for notes

`claude/project-thread-4aet1j`, 2026-12-26, before `eileen run` starts the HUD on a Mac.

- **A state line has a number, and the HUD answers with it** (section 3.3.6). Section 2.1 gives
  every sidecar a heartbeat, and the HUD's protocol had none. A HUD that hangs keeps its last
  picture on the screen: it can say "Muted" while Eileen listens, for as long as nobody notices. The
  answer comes from the thread that the windows live on, after it has shown the state, so it says
  more than that the process is there. The number is the one that the core gave the effect, so
  nothing has to count the states anew. Only an answer to a state that this process was sent, and
  had not answered yet, counts.
- **The next state waits for that answer** (section 6.4), or for a second without one. A HUD that is
  slow then skips states, where a queue would have it show old ones, one after another.
- **The core decides the HUD's life, as it does the speech process's** (sections 3.3.3 and 6.4): the
  same steps before a restart, and the same wait for a killed process's end. `CoreConfig` says
  whether the run has a HUD. The limits are its own: 30 s for the start and 10 s for a heartbeat.
  The speech process gets 5 s because nothing is heard without it, while a HUD that is replaced for
  being slow blinks for no reason.
- **A click that finds the core's queue full is dropped** and logged (section 6.4), as the HUD
  already drops one that finds its own queue full, but for one that mutes. Late or not, that one can
  only turn the microphone off, and a user who clicked on it must not talk on in the belief that
  nobody listens. So the core gets it once there is room. A HUD gone wild could fill that queue by
  itself, and what the user says would be lost with the rest. So a process that says more than 100
  things in a second for which no state asked is killed, and the core starts another.
- **What the HUD writes has a fuzz target**, `hud_output` (section 4.7), as everything has that
  comes from another process.
- **The core looks twice before it has a process killed** (section 6.4), when half of its time is
  over and at the end, half of the time later at least. That holds for the speech process as well.
  On Windows the clock goes on while the computer sleeps, so a single look after it would find both
  processes silent for hours and have them killed, the speech process with its loaded models among
  them. It is the same when something holds the core up for some seconds: the heartbeats of that
  time wait in its queue behind the timer. Chromium's watch over its GPU process ignores a check
  that comes more than five seconds late (`gpu/ipc/service/gpu_watchdog_thread.h`,
  `kUnreasonableTimeoutDelay`), but what is late is a guess. Erlang's nodes count their own ticks in
  place of the time (`lib/kernel/src/dist_util.erl`, `send_tick`), and two looks do the same with
  one timer.
- **A HUD whose windows hang ends itself** 3 s after its input closed (section 6.4). It would stay
  on the screen when Eileen crashed, because macOS ends no process with the one that started it.
- **Eileen's short notes have a line of their own** (section 3.3.6, `HudState::hint`): what came of
  a lookup that nobody asked for, or why a click did nothing. The state had no place for them, and
  the core put the first among the suggestions, which the HUD offers as things to say: "Try saying
  'Also looked up lunch prices.'"
- **The simulator gets a profile with a HUD**, `flaky-hud` (section 6.3). The other profiles stay
  without one, so that the failures stored for them replay as they were found.
