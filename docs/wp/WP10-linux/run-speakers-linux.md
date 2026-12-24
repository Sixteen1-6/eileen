# wp10/run-speakers-linux

## Progress

- `wp10/run-speakers-linux`, #853 (amendment to WP2's `eileen-cli`): on Linux an `eileen run` given
  no `--audio-sink` plays through `eileen_audio::speakers()`, the default speakers, which
  `wp10/audio-linux-host` built and no run was given. It is one Linux arm at the end of
  `wiring::routes`' `Routes::make`, after the run's files, so a run refused for a flag, a port or a
  pipe has no speakers, and nothing is opened before the audio component starts. `--audio-sink
  capture:<file>` is played to in their place, as before. They are the real part, so no
  `test.route` warning names them. With no audio server or no output device the run goes on, and
  the device thread asks again after waits of at most 4 s. A run on Windows or macOS still plays
  nowhere, and no run on any OS has its microphone.
  - Since `wp2/real-sound` the Linux arm is `wiring::sound::devices`, called after the run's files
    are made, with the same effect; Windows' runs have their microphone and speakers there too, and
    Linux's their microphone since `wp10/run-microphone-linux`
    ([run-microphone-linux.md](run-microphone-linux.md)).
  - What is heard today is the tone of `--stub-speech` alone, which sounded nowhere without a sink
    before: `eileen-speech` without `--stub` is not built, so a normal run is silent and holds an
    open, silent stream from its start to its stop, muted or not (Findings for other packages).
  - The stream's thread, `eileen-playback`, runs at normal priority, so on a loaded machine the
    sound can drop out. Nothing registers it for real time yet: that is asked of WP4 in point 22 of
    [the record](../WP10-linux.md)'s Findings for other packages, and needs the D-Bus bridge, which
    nothing gives the audio component.
  - The choice, that Linux's run has its speakers ahead of `wp2/s1-live`, is WP10's, merged under
    the owner's word of 2026-12-20 that an amendment may merge once its checks pass; not an owner
    decision, and open to the owner's word. BUILD.md section 6.4 has `wp2/s1-live` wire the real
    components and run on the owner's PC with the real microphone and speakers. It does not say
    whether that wiring covers Linux and macOS.
  - Tests: `eileen-cli::wiring::routes::tests`, two new and two changed, none of which starts the
    speakers. The two tests that start a run with no sink
    (`eileen-cli::it::process::eileen_run_stops_at_sigterm_and_writes_its_last_lines` and
    `eileen_run_under_nohup_leaves_sighup_ignored`) give it an emptied environment and a runtime
    folder of its own, so it finds no audio server.
  - It advances BUILD.md 6.12 acceptance 3 by the speakers in `eileen run`. The microphone there is
    `wp10/run-microphone-linux`'s; the slice itself is left.

## Findings for other packages

- **An open, silent playback stream keeps the machine's sink from resting** (WP4). The component
  holds the render stream open for as long as it runs, so that a reply's first sample waits for no
  device; WP4's record chose that and names resting it after some minutes of silence as the next
  step, with the idle budget measured first. On Linux every run now pays for it, while nothing in a
  normal run can speak. The cost measured here (Measured, below) is some 200 wake-ups of `eileen`'s
  threads a second in place of 4, about 1.2 percent of one logical core in a debug build, where
  BUILD.md section 4.5 gives the whole of `eileen.exe` under 2 percent, and a sink that never
  suspends. Both servers suspend a sink 5 s after its last stream that is not corked has gone
  (`module-suspend-on-idle` and `pa_sink_check_suspend` in PulseAudio 17.0;
  `src/scripts/node/suspend-node.lua` in WirePlumber 0.5.13, of a node that is idle), so a sound
  card or a Bluetooth headset stays powered for as long as Eileen runs [inferred: no battery was
  measured]. Corking the stream, as `eileen-audioserver-linux` opens it, would let the sink rest
  without closing it (read for PulseAudio; for `pipewire-pulse` [inferred]); what a reply then
  waits for the sink to resume is to be measured first. The device thread's rule that a stream with
  no buffer for a second is lost has to learn of a rest, as WP4's record says of the loopback.

## Measured, and not yet verified

- The open, silent stream, on this WSL2 machine (WSLg's PulseAudio 17.0) on 2026-12-23: two real
  `eileen run`s side by side for 60 s after 12 s to settle, a debug build, each with an emptied
  environment and a data and a runtime folder of its own, one given the server's socket and the
  other finding no server. Nothing could sound: neither had a stub for speech. No cookie file was
  read, nothing was recorded, and no volume or default was changed.

  | | With the stream | With no server |
  |---|---|---|
  | CPU time of `eileen`, a second | 12.5 ms | 0.34 ms |
  | Wake-ups of its threads, a second | 205 | 4.3 |
  | Of these, the stream's thread, `eileen-playback` | 12.2 ms, 200 | no such thread |
  | Resident memory | 27.7 MB | 27.7 MB |
  | The default sink, `RDPSink` | running, after 12 s and at the end | not its own |

  The sink was suspended before the runs, idle as they ended, and suspended again when it was next
  read, 7 s later. The server's own CPU time could not be read: it runs in WSLg's system
  distribution.
- What a run with no sink plays, the same day: the real `eileen` and `eileen-speech`, with a
  recording and one scripted line, on a stand-in audio server of a scratch script's own, which is
  not kept. The server was sent 8.9 s of sound, 0.71 s of it the stub's tone, as the run's console
  said the time. With the arm taken out it was sent nothing, and the console said the same.
- Not yet verified: the CPU time in a release build, which the owner's PC makes; the wake-ups on
  Ubuntu 26.04's `pipewire-pulse`, whose requests may come in larger pieces; a run heard through a
  real desktop's speakers, or through any speakers at all, since this machine's are Ayham's own and
  were sent silence alone; and that the run's speakers follow a new default sink, which
  `wp10/audio-linux-host` measured of the device alone.
