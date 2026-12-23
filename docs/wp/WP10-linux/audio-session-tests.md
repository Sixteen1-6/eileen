# wp10/audio-session-tests

## Progress

- `wp10/audio-session-tests`, #793 (feature, on the streams of `wp10/audio-linux-streams`, #790, and
  the lane of `wp10/lane-pulse-server`, #689): the first tests of `eileen-audioserver-linux` and of
  `eileen-audio-linux`'s streams against a real server, which the desktop lane runs on its
  `pipewire-pulse` and two null sinks. Five are the client's, in
  `tests/session/linux_session/audio.rs`. The handshake is let in with its cookie of zeros, and
  another client, `pactl`, lists Eileen under its name; a 1010 Hz tone that `PlaybackStream` plays
  on the default sink comes out of that sink's monitor on a `RecordStream`, and one played into the
  microphone feed comes in on a `RecordStream` that names no source, the microphone's path, each for
  half a second with no gap at its level on each channel (one Goertzel bin, whose phase from one
  window to the next shows lost audio; `tone::a_gap_ends_a_steady_tone` holds that on made samples
  in every lane); a record stream that dropped is no longer among the server's source outputs once
  the drop returns, within its 50 ms (that the delete is sent,
  `it::record::a_dropped_stream_is_deleted_before_its_connection_closes` shows); and when `pactl`
  makes a third null sink the default, the speakers' stream and the echo reference, a record stream
  on the old default's monitor by name, both hear `Moved` and go on with the new sink (Surprises).
  Four are in `eileen-audio-linux`'s `tests/session/linux_session/streams.rs`, on the default
  devices as an audio host opens them: `CaptureStream::microphone` hears the tone played into the
  feed, `CaptureStream::loopback` hears the one that `RenderStream::speakers` plays, the speakers
  ask for no audio before their start and leave no stream on the server when they drop, and with the
  default source set to a sink's monitor the microphone is `NotFound`. Both crates' tests include
  the same `lane.rs`, the session, its guards and an ear for the tone, by `#[path]`, with
  `eileen-supervisor` a dev-dependency of each to start `pactl`. Guards set the default sink and
  source back and unload a sink, a panicking test's included. A test looks at the server's defaults
  before it plays or records anything: where they are not the lane's speakers and its remapped
  microphone it skips, saying why, and in the lane it fails. Each writes what it measured to the
  run's step summary. All nine passed in the lane's run 51133033590 at cb06fbe1, with 114 of 114
  `linux_session` tests. No product code changes. It advances BUILD.md 6.12 acceptance 3 by the
  first proof that audio moves both ways through Eileen's own client on Ubuntu 26.04's server, by
  the microphone, the loopback and the speakers a host is to open, and narrows
  [WP10-linux.md](../WP10-linux.md)'s Not yet verified bullets on `pipewire-pulse`, the playback
  stream and the default devices' streams.

## Surprises

- Under WirePlumber, a record stream that names the default sink's monitor does not stay on it. The
  echo reference is one, and by its name it would stay on the old sink when the default changes. On
  Ubuntu 26.04's `pipewire-pulse` 1.6.2 and WirePlumber 0.5.13 it follows the new default and hears
  `Moved`, as the speakers' stream does, while one on the monitor of a sink that is not the default
  stays (Measured). WirePlumber does it: once a stream is linked to the target it names and that
  target is the default, it drops the name (`checkFollowDefault` in `scripts/lib/linking-utils.lua`;
  the setting is `linking.follow-default-target`, on by default). PulseAudio 17.0 moves only the
  playback stream: there the named one hears nothing and records the old sink's silence. So the
  server's own event, which the client's `DefaultsWatch` hears since `wp10/audioserver-subscribe`
  (#799), is what tells the echo reference of the change on PulseAudio, and with `pipewire-pulse` a
  host that takes both would hear of one change twice.
- A move is `Moved`, and the audio goes on by itself. On `pipewire-pulse` 1.6.2 (Ubuntu 26.04) a
  `Suspended` comes just before it, as the stream's old link goes; 1.0.5 with WirePlumber 0.4.17
  (24.04) sends `Moved` alone. On 1.6.2 a `Suspended` can come alone too: a record stream whose own
  sink became the default heard one in one run of two, and recorded on. So on Linux `Suspended` is
  no reason to open a stream again, which would open it twice for each move (Measured).

## Measured, and not yet verified

- For `wp10/audio-session-tests`, on this WSL2 machine on 2026-12-22, with the lane's own versions
  of the servers: Ubuntu 26.04.1's packages (`pipewire` and `pipewire-pulse` 1.6.2-1ubuntu1.3,
  WirePlumber 0.5.13-1ubuntu1.1, `pactl` 17.0) unpacked under the worktree's `target/scratch/`, run
  in a user namespace on a `dbus-run-session` bus with `session.sh`'s two null sinks and the feed's
  monitor as the default source, no real-time scheduling, and no real device. The five session tests
  passed there: 28 runs of each while they checked the tone's level alone, then 18 more since they
  follow its phase, each time 8 of them with the servers and the tests held to two CPUs beside two
  busy loops. `AUTH` with the cookie of zeros was let in: 1.6.2's `do_command_auth` reads the
  cookie's length alone. The handshake took 1.7 ms (3.8 to 70 ms on the busy CPUs) at version 35.
  The tone's first sound reached the default sink's monitor 9.9 to 10.7 ms after the first fill (6.3
  to 16.2 ms) and the default source, at 16 kHz mono, after 6.1 to 15.8 ms (9.6 to 20.2 ms), then
  stood at its level, 0.2500 and 0.1250 on the two channels and their mean, 0.1875, in mono. A
  record stream's drop returned in 0.5 to 0.9 ms (0.6 to 1.6 ms), and the stream was gone. That does
  not show the server took the delete: the end of the connection has it drop the stream as well, by
  the time `pactl` asks, and the drop returns as soon on a refusal; the fake server's test shows the
  delete sent. A new default sink moved both streams within 9 to 12 ms of the call to `pactl` (10 to
  134 ms), each hearing `Suspended`, then `Moved`, in every run, whatever else was open; a record
  stream on a third sink's monitor heard nothing and stayed. In scratch tests that were not kept: a
  playback stream's first request was 736 frames (15.3 ms), then 256 frames about every 5.3 ms; a
  fill held for 300 ms brought `Underflow`, then `Started`; and 200 record buffers of 10 ms came 5.3
  or 10.7 ms apart, never two at once. PulseAudio 17.0, from the same packages and with the same
  null sinks, passed the other four tests as they were before they followed the phase, but on it the
  echo reference heard nothing of the new default sink and then recorded silence, while the
  speakers' stream moved. Ubuntu 24.04's `pipewire-pulse` 1.0.5 and WirePlumber 0.4.17, run on the
  same machine and null sinks, passed all five in 4 runs, each stream hearing `Moved` with no
  `Suspended` before it. All of that is local. On the desktop lane (`ubuntu-26.04`, the same package
  versions) the five passed in run 51037374055 at 1708c39d on 2026-12-22: the cookie of zeros was
  let in, the handshake's whole test taking 12 ms; both tones stood at their level for half a second
  with no gap, in tests of 0.7 s; the quickest of five drops returned within its 50 ms; and both
  streams heard `Moved` and went on with the new sink, in a test of 1.7 s. The run's latencies are
  in its step summary, which neither its log nor GitHub's API gives, so they are still to copy here.
- For `eileen-audio-linux`'s four tests in `wp10/audio-session-tests`, on the same machine and day,
  with `session.sh`'s audio lines as `wp10/lane-pulse-server` has them now, so the default source is
  the remapped `eileen-microphone`: on Ubuntu 26.04's versions, in a root of their own as above,
  both crates' nine tests passed 20 runs, 10 of them with the servers and the tests held to two CPUs
  beside two busy loops, and on Ubuntu 24.04's (`pipewire-pulse` 1.0.5, WirePlumber 0.4.17) 4 runs.
  Those were too few to show a race in the tests' own guard: `pactl` can have its answer to
  `load-module` before a connection that is already open sees the new sink, since the server keeps a
  view of its objects for each client. On 24.04's versions, held to one CPU beside a busy loop, the
  monitor's test failed 20 of 900 runs on that lookup ("NotFound"). Since the guard waits until the
  test's own connection sees the sink, that test passed 1200 of 1200 (600 so, 300 on two CPUs beside
  two busy loops, 300 on one CPU with none), and the nine tests 60 runs on two CPUs beside two busy
  loops, all on 24.04's versions; on 26.04's, the lane alone has run it since. On 26.04's,
  `CaptureStream::loopback` had the first sound of what `RenderStream::speakers` plays 7.1 to 11.7
  ms after its first fill (9.1 to 17.2 ms on the busy CPUs) and `CaptureStream::microphone` that of
  a tone into its feed after 10.0 to 11.9 ms (6.6 to 23.9 ms), each at 0.1875 in 48 kHz mono; the
  speakers' first fill, 736 frames, came within 0.1 ms of the start, and their drop returned in 0.4
  to 0.8 ms. With the default source set to the monitor of a null sink of the test's own, the
  microphone's open was `NotFound`, and with the lane's source back it opened. All of that is local;
  the four passed in the desktop lane too, in run 51133033590 at cb06fbe1 on 2026-12-22, with the
  client's five and the default source `eileen-microphone`, the tones' tests in 0.7 s each.
