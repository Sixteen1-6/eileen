# wp10/audio-priority-linux

## Progress

- `wp10/audio-priority-linux` (amendment to WP4's `eileen-audio`, in its Linux host, and WP2's
  `eileen-cli`, in `wiring::sound`): a Linux run's microphone and speakers have their audio threads
  registered with RealtimeKit, as Windows' join MMCSS. Before it they ran at normal priority, beside
  speech engines that use four threads at full tilt.
  - `eileen-audio-linux` gains `AudioThreads`. A stream's host gives it the kernel id of the
    stream's thread, and gets back at once a `Raised`, which it keeps beside the stream. A thread of
    its own (`eileen-rt-ask`, one for each open stream) registers that id with the client of #90 and
    `wp10/audio-thread-by-id`, keeps the ticket, and drops it as the stream closes. The host lets
    the priority go first and then ends the stream, whose id the kernel may give to another thread,
    so a registration that has not begun by then never does. Where the server ends the stream, its
    thread is gone before the host hears of it, and what stands in between is the check that a
    thread of this process has the id: ids are given out in turn, so that takes a full round of them.
  - `eileen-audio`'s Linux host does so at each open, of the microphone, the speakers and the
    loopback, which no run has yet. So a stream opened again after a lost device or a mute is
    registered again, and the thread that ended is not.
  - `eileen run` makes the one `AudioThreads` of the process over the platform's bridge.
  - A refusal, no system bus, no rtkit or a passed deadline leaves the thread at normal priority,
    and one WARN line says so for the whole run. Each thread that is registered is an INFO line with
    what it got: `RealtimeKit real-time`, or `RealtimeKit high priority` where rtkit refused only
    real time.
  - A record stream's thread now sleeps for a millisecond after each quarter of a second of audio.
    Without that, real time could have ended the core (Decisions to record, below).
  - It advances BUILD.md 6.12 acceptance 3, hearing and speaking, by that one piece. Nothing here
    has run against a real rtkit.
- The choices below are WP10's, merged under the owner's word of 2026-12-20 that an amendment may
  merge once its checks pass; not an owner decision, and open to the owner's word.

## Decisions to record

- **Who asks, and where from.** Three designs were compared.
  - The device thread registers each stream's thread in `Host::open`, before it plays, as
    `endpoints.rs` had planned. It is the smallest, with no new thread. But a registration waits for
    the bus, up to 5.5 s where rtkit or polkit does not answer, and for that long the device thread
    would open nothing in the middle of a reply and close nothing on a mute.
  - The composition root hands `eileen-audio` a function from a thread's id to a ticket, built in
    `eileen-cli` on `LinuxAudioEndpoints`. It borders best on paper, but `eileen-cli` would then
    depend on `eileen-audio-linux`, which its row in BUILD.md section 3.1 does not have, and every
    host would have to write the thread, the ticket's life and the one log line itself.
  - Taken: `AudioThreads`, in the crate that has the client. It is that function with those three
    things around it. `eileen-audio` takes it from a crate its row already has, names no type of the
    bus, and passes the type on, so `eileen-cli` needs no new dependency.
- **A thread for each open stream, not one for all.** PipeWire 1.4.0's `module-rt.c` queues its
  registrations to one loop thread. One thread here would need a queue, a bound on it, and a table
  of tickets, and one stream's slow answer would hold up the other's. Two parked threads cost less.
- **What `RLIMIT_RTTIME` means for a run.** rtkit makes a thread real-time only in a process whose
  hard limit is 200 ms or less. The bound lowers it for the whole process, for good, and each child
  inherits it.
  - The task's lead said a thread that runs past it gets `SIGXCPU`. With the soft limit equal to the
    hard one, as `bound_rttime` sets it, the kernel sends `SIGKILL` and no `SIGXCPU` first
    (`check_thread_timers` in Linux 6.18's `kernel/time/posix-cpu-timers.c`). Mozilla's
    `audio_thread_priority` keeps the soft limit lower, so that its user can catch the signal. A
    handler needs `unsafe`, and there is nothing useful to do in it that is not better done before.
  - The kernel counts only a thread under a real-time policy (`watchdog`, called from
    `task_tick_rt`, in `kernel/sched/rt.c`), and starts again from zero each time the thread wakes
    from a sleep (`enqueue_task_rt`).
  - So a child is not harmed. It runs under `SCHED_OTHER`: rtkit grants with `SCHED_RESET_ON_FORK`
    (`rtkit-daemon.c`), and no child starts from an audio thread. The same holds for `claude`, for
    `eileen-speech` and its engines, and for the core's own runtime threads, which are never
    registered: `AudioThreads` is given the ids that the streams tell, and no other.
  - What is left: a program started somewhere under the run that gets real time in another way, from
    an `rtprio` limit of its user's group (JACK's, say), has at most 200 ms at a time and cannot
    raise it. rtkit asks the same of each of its clients, and the user on this Ubuntu 24.04 has no
    `rtprio` (`ulimit -Hr` says 0).
  - The core itself was at risk in one place. A server keeps up to 4 MiB, 21.8 s of 48 kHz mono, for
    a record stream that does not read, as while the run is stopped with Ctrl+Z, and gives it all
    when the run goes on. The stream's thread took it without one sleep. That is 870 ms of CPU time
    in a debug build (Measured), over four times the limit. Now the thread sleeps for a millisecond
    after each quarter of a second of audio, some 10 ms of work, whether there is a backlog or not:
    the sleep comes just after a buffer, 9 ms before the next is due.
  - The speakers' thread fills what the server asks for. The server asks for 20 ms at a time, and
    the client owes a second at most.
- **Prior art.** PipeWire's `module-rt.c` (1.4.0) asks from another thread, by id, without a wait,
  as here. `audio_thread_priority` (f7823fea) has a caller promote a thread by id, and wait. rtkit's
  own `rtkit-daemon.c` says what is checked and granted. Better here: the thread is asked for only
  while it is there, a grant that comes after its stream closed is let go of, and a backlog cannot
  end the process.

## Surprises

- `thread_id`'s doc in `eileen-audioserver-linux` said that the first `on_audio` can register its
  own thread. That holds a callback for as long as the bus takes. It now says to ask from another
  thread.
- A shell that reads its own `/proc/self/stat` in a loop spends nearly all its time in the kernel,
  so field 14, user time, stands almost still. The child's test counts fields 14 and 15.

## Findings for other packages

- **No rtkit in the desktop lane** (WP0). `linux-desktop.yml`'s `APT_PACKAGES` have none, so no
  session test checks a real grant, and none was added. Asked of WP0: `rtkit`, if a real daemon is
  wanted there. `polkitd` is there already. Whether polkit lets the lane's active session have real
  time with no rule of its own has not been checked. Until then a person checks a grant.
- `eileen-cli`'s one line that gives the devices the platform's bridge has no test of its own: it
  would take a fake rtkit and a fake audio server in that crate. The compiler sees that an
  `AudioThreads` is given, and the check below sees which.

## Measured, and not yet verified

- Taking 21.8 s of 48 kHz mono, 2,184 buffers of 10 ms, through the decode, the resampler and the
  frames for the speech pipe: 870 ms of the thread's CPU time in a debug build, 0.4 ms for each
  buffer. One run on WSL2, by `/proc/thread-self/schedstat`, in a scratch test that is not kept. No
  release build was measured, nor a real stop with Ctrl+Z.
- Not measured: whether a reply crackles less with the engines at work. WSL2 has no rtkit, so a run
  here stays at normal priority.

### To check on a desktop

With a normal `eileen run` listening, on Ubuntu 26.04, in another terminal:

```sh
ps -eLo pid,tid,cls,rtprio,ni,comm | grep -E 'eileen-(record|playback)'
```

- Two lines with `RR` and `10`: the microphone's thread (`eileen-record`) and the speakers'
  (`eileen-playback`) are real-time. `chrt -p <tid>` says `SCHED_RR|SCHED_RESET_ON_FORK`.
- `TS` with a nice level of `-11`: rtkit refused real time and gave high priority.
- `TS` with `0`: neither. The run's log has one WARN line, "audio threads run at normal priority",
  with the reason.
- Muted, only `eileen-playback` is there; after an unmute `eileen-record` is back, with `RR`.
- `grep realtime /proc/<pid>/limits` says `200000` twice, for the run and for the `claude` under it.
- Ctrl+Z, a wait of half a minute, then `fg`: the run goes on.
