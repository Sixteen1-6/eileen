# wp10/lane-pulse-server

## Progress

- `wp10/lane-pulse-server`, #689 (amendment of BUILD.md section 4.6 and the desktop lane's workflow
  and script, on `wp10/lane-tumbler`, #549): the Linux desktop lane installs `pipewire-pulse` and
  `pulseaudio-utils` (for `pactl`), starts `pipewire-pulse` after WirePlumber, and gives the session
  a second null sink, `eileen-mic-feed`, below the speakers' `priority.session`. The session's
  microphone, `eileen-microphone`, is a source that `module-remap-source` makes from the feed's
  monitor, always processing so that no recording begins with the one before's last sound
  (Surprises), and `pactl` makes it the default source: the microphone of `wp10/audio-linux-streams`
  (#790), which `wp10/audio-linux-host` (#802) uses, refuses a source that is a sink's monitor, by
  design, so a lane whose default source is one could never test it. The step fails when the socket,
  the feed's monitor, a microphone that is no sink's monitor, or that microphone as the default
  source does not come within 20 s, and the run's summary records the socket, `pactl info`'s server
  and defaults, and both packages. A harness that ran `session.sh`'s audio lines on a
  `dbus-run-session` bus on WP10's machine, with Ubuntu 24.04's PipeWire 1.0.5, WirePlumber 0.4.17
  and pactl 16.1, came up in under 1 s; a tone into the feed came in on the default source at its
  level, one on the speakers did not, and without `pipewire-pulse`, the feed, the remap or the
  `set-default-source` the step ended at the check for it (Measured). On Ubuntu 26.04 the lane's
  first run on #689 (50740037123), before the remap, installed the session's 184 packages in 26 s
  with no cache and served `pipewire-pulse` 1.6.2; its run 51094969587 at 08fca4dd, the head before
  this merged, has the remap: the default sink `eileen-null-sink`, the default source
  `eileen-microphone`, the monitor of no sink, and 105 of 105 `linux_session` tests passed, none of
  which uses the server. It advances no acceptance item by itself: it gives the lane the server and
  the microphone that the audio-server client's session tests need, toward BUILD.md 6.12 acceptance
  3's fast-path command and barge-in, and narrows the Not yet verified bullet on `pipewire-pulse`.
  The choices are WP10's: a default source that is no sink's monitor, over the feed's monitor
  itself; checks through `pactl`, over PipeWire's own tools; and a step that fails when the server
  is broken, over one that only records it. Merged under the owner's word of 2026-12-20 that an
  amendment may merge once its checks pass; not an owner decision, and open to the owner's word.

## Surprises

- With no microphone, the default source is the speakers' monitor, as `wp10/audio-linux-streams`
  found too ([WP10-linux.md](../WP10-linux.md), Surprises). WirePlumber counts a sink among the
  nodes a default source may be (0.4.17, measured; `default-nodes/rescan.lua` at tag 0.5.13), and
  with no source it takes the sink of highest priority, whose monitor `pipewire-pulse` names
  `<sink>.monitor` (Measured). So a client that records the default source on a machine
  without a microphone records Eileen's own speech. The microphone of #790 therefore refuses a
  default source that is a sink's monitor (`NotFound`), and the desktop lane's default source is one
  that `module-remap-source` makes, the monitor of no sink. The speakers' monitor can win over a
  real source too: with 1000 as the speakers' `priority.session` and none on that remapped source,
  WirePlumber 0.4.17 left their monitor the default until `pactl` named the source (Measured).
- A source that `module-remap-source` makes can replay old sound. When its recorder stops while its
  master still plays, the module's loopback goes idle with its last buffer, and the next recording
  begins with it, at full level: one quantum, 2,048 frames for streams of 50 ms latency and 256 for
  10 ms. It was still there after 1 s and gone after 8 s, most likely because WirePlumber had
  suspended the idle source by then; the master's monitor, recorded directly, never had it. So a
  test that expects silence before its tone fails after one that recorded a tone, as #793's
  `a_dropped_record_stream_is_gone_from_the_server` did after its microphone test. The desktop lane
  makes the source with `node.always-process=true`, which drains the buffer (Measured). What stays
  is the loopback's own delay: a recorder that opens within one quantum of the tone's end can still
  hear that quantum.

## Measured, and not yet verified

- For `wp10/lane-pulse-server`, on this WSL2 machine on 2026-12-21, with Ubuntu 24.04's PipeWire
  1.0.5, WirePlumber 0.4.17 (its logind module off, since WSL2 runs no logind) and pactl 16.1
  unpacked under the worktree's `target/scratch/` and run on a `dbus-run-session` bus: of two null
  sinks with no `priority.session`, WirePlumber made the one created first the default sink, so
  swapping them in the configuration swapped the default; with 1000 for the speakers and 500 for the
  feed, the speakers stayed the default in either order. Unconfigured, the default source was the
  speakers' sink, `eileen-null-sink.monitor` to `pactl` (`default.audio.source` naming
  `eileen-null-sink`). `pactl set-default-source eileen-mic-feed.monitor` was taken:
  `pipewire-pulse` wrote `default.configured.audio.source` as `{ "name": "eileen-mic-feed" }`,
  WirePlumber set `default.audio.source` to that sink, and `pactl get-default-source` answered
  `eileen-mic-feed.monitor`. That source has `device.class` `monitor` and is the monitor of
  `eileen-mic-feed`; a source that `module-remap-source` made from it, `eileen-microphone`, has
  `media.class` `Audio/Source` and `device.class` `filter`, and is the monitor of no sink.
  WirePlumber 0.5.13, which Ubuntu 26.04 ships with PipeWire 1.6.2 (Launchpad, read on 2026-12-21),
  lists `Audio/Sink` among the classes a default source may have and adds 30000 to the configured
  node's priority (`default-nodes/rescan.lua` and `find-selected-default-node.lua` at tag 0.5.13,
  read on 2026-12-21), so 26.04 should take the monitor too. It did: #689's lane run, 50740037123,
  gave `Server Name: PulseAudio (on PipeWire 1.6.2); Default Source: eileen-mic-feed.monitor`.
  Eileen's microphone would refuse that source, so since 2026-12-22 `session.sh` always makes
  `eileen-microphone` the default source. Measured that day with the versions unpacked here:
  `pactl set-default-source eileen-microphone` was taken (`default.configured.audio.source` and
  `default.audio.source` both named it). With no `set-default-source`, the default source stayed
  `eileen-null-sink.monitor`, and was `eileen-microphone` once the two sinks had no
  `priority.session`. A 440 Hz tone played into `eileen-mic-feed` at peaks of 0.25 left and 0.125
  right came in on the default source at 0.250 and 0.125, and the same tone on `eileen-null-sink`
  left the default source at 0. #793's five session tests of the audio-server client, built before
  this change, passed on that session. Without the remap, the `set-default-source`, the feed or
  `pipewire-pulse`, the step ended at the check for each. The replay in Surprises, the same day,
  with those versions and with Ubuntu 26.04's (PipeWire 1.6.2-1ubuntu1.3, WirePlumber
  0.5.13-1ubuntu1.1, in a root of their own): the default source recorded during a tone, the tone
  stopped 0.3 s after that recording, and the source recorded again 0 to 0.5 s later. Without
  `node.always-process`, 51 of the 60 second recordings began with the tone on 26.04's versions and
  22 of 60 on 24.04's; with it, none of 60 on either. On 26.04's, #793's microphone test and then
  its dropped-stream test failed 6 of 8 times without it and 0 of 8 with it, and its suite, five
  times over in one session, failed 4 times and then none. With 50 ms of latency and no wait after
  the tone, 6 of 12 recordings still began with a quantum of it on 26.04's versions and 2 of 12 on
  24.04's; after 50 ms, none of 12.
