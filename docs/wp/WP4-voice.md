# WP4: Voice

The living plan for work package 4 of [BUILD.md](../BUILD.md) section 6.6: audio, speech,
dictation, voices and the first-run recording. The agent doing the work keeps it current.

## Goal

Audio capture, render and loopback with echo cancellation; the speech process (VAD, Nemotron,
end of turn, the voice, barge-in windows), where the voice is Phonon 31M through its maker's
pure-Rust crate `ptts` (decision D101); the cloning voices (Pocket TTS and Chatterbox); tier-0
dictation cleanup; consent enrollment and the speaker check; the first-run calibration; the
embedding model; the machine profile's speech part; and `models.toml` with the speech part of
`eileen setup`.

Its first work is slice S1's and comes before everything else, as two series of small pull
requests (BUILD.md section 6.6), each part under section 6.1's size and merged in order. The last
part of each series is the branch named here:

- `wp4/s1-audio` (parts `wp4/s1-audio-<part>`): capture, render and loopback, AEC, mute, the ring
  buffer, playback accounting, the energy barge-in fallback and the core end of the speech pipe
  (decision D81).
- `wp4/s1-speech` (parts `wp4/s1-speech-<part>`): the speech process's end of the pipe, VAD,
  Nemotron, end of turn, the voice (Phonon through `ptts`), barge-in windows and the
  transcript-injection stub.

## Branch, dependencies and files

- Branch: `wp4/<topic>`; the slice's series end in `wp4/s1-audio` and `wp4/s1-speech`.
- Depends on: WP0 phase A.
- Wave: W1 for the two slice series, W2 for the rest, which starts when both have merged.
- Desktop: yes (audio devices). Device tests take `desktop.lock` and never run during WP6's
  spike; speech-model tests and benchmarks take both build slots (`--exclusive`).
- Owns: `crates/eileen-audio`, `crates/eileen-audio-win`, `crates/eileen-speech` (including
  `models.toml`), `crates/eileen-dictation`, `scenarios/voice/`, `scenarios/dictation/`, the fuzz
  targets `speech_frame` and `dictation_cleanup` with their corpora and regressions, and this file.

## Done when

The acceptance list of BUILD.md section 6.6, items 1 to 15, each recorded under Progress with its
evidence when it holds. The lines below are reminders; the full text in BUILD.md is the bar.

1. Synthetic echo through `RoomMixer`: no far-end words leak, the command is recovered, and false
   barge-ins stay under 1 per 10 minutes of video.
2. Barge-in on the owner's PC with speakers: onset to silence at most 150 ms at p95 over 20
   trials, with the right heard prefix; a backchannel resumes; the loopback's lag behind her
   PCM is recorded, and over 40 ms it opens an amendment.
3. Idle listening: the speech process under 8 percent of one core and the full stack about
   1.25 GB resident, recorded with the machine state.
4. End of turn: half-finished sentences do not end early on the synthetic set, nor on the
   owner's consented recordings once they exist.
5. Speech timings measured with the exclusive slot: Phonon through `ptts`, quiet and under load,
   on Windows as on macOS, Parakeet against Nemotron, the embedding round trip and the first
   command after 30 idle minutes.
6. The owner's head-to-head of Pocket TTS, Chatterbox-Nano and Chatterbox-Turbo, and the engine
   per voice through the settings flow with the `VoiceRealtime` check.
7. Enrollment refuses another speaker's consent clip and an unconsented dropped clip, and
   deleting a voice or declining the reveal leaves no file.
8. Dictation cleanup passes all 79 SpeakoFlow cases and Eileen's negatives, and
   `dictation_cleanup` and `speech_frame` fuzz clean for 10 minutes each.
9. Mute stops capture within one buffer and the microphone indicator goes off; a wrong
   `onnxruntime.dll` stops `eileen-speech` with a clear error.
10. The transcript-injection stub runs end-to-end scenarios with no models or audio device, and
    the neutral speech and audio crates pass on `ubuntu-latest`.
11. No watermark by default, AudioSeal finds the mark only when exports are watermarked, and no
    GPL component or espeak-ng file ships.
12. The first-run calibration on the owner's PC records its measurements, and declining or a
    missed render limit leaves `calibration.toml` and no audio.
13. The speaker check against section 2.8's bar is recorded as a `SpeakerBar`; a check that does
    not pass, or lacks the people or utterances, gates nothing on voice.
14. The machine profile's speech part: setup benchmarks, thread counts, command accuracy,
    recognizer swaps, endpoints and execution providers, and `Bench` and `Providers` reaching the
    machine link, never `Input::Voice`.
15. The core end of the speech pipe, over an in-memory transport with a scripted stand-in: a late
    connect or a restart recognises each turn once, the latest `SetMode` and `SetHotwords` arrive
    before any audio and the held commands after them, a gap sets the break flag, muted frames are
    never written, and with no connection up the energy fallback raises `BargeInWindow` for the
    utterance playing, numbered modulo 256, so a run across window 255 still pauses.

Every pull request also meets the rules section 6.1 sets for every package.

## Progress

The amendments before the first part:

- #127 (`amend/wp4-slice-plan`, merged 2026-10-31): the slice as two series, and one owner for
  each part of the speech pipe (decision D81).
- #132 (`amend/wp4-pins`, merged 2026-11-01): pins `sha2` 0.11.1 for the model downloads' SHA256
  and `allocation-counter` 0.8.1, a dev-dependency of `eileen-audio` only, for the callbacks'
  allocation check in test builds (decision D82), and sets the bar the resampler is measured
  against, with `rubato` not pinned unless the own filter misses it.

The parts of the audio series, in merge order, as each opens:

1. `amend/speech-pipe-codec` (#136, merged 2026-11-01): the first part, an amendment to
   WP0's `eileen_contracts::speech`. It writes the frame codec both ends of the pipe use and
   D81's meanings: `FrameKind::Hello` (kind 7, at most 256 bytes), `AudioFlags` (replayed,
   break, playback, other audio, bits 0 to 3), the `seq` and `turn` meanings on `FrameHeader`,
   `SpeechStarted.replayed`, and the doc comments of `AudioCmd::Duck` and
   `AudioCmd::SetCapture`. It settles the two framing details WP0 left open: a PCM frame's JSON
   header ends at its first newline, within 256 bytes, and command and event bodies are at most
   256 KiB. `Frame` and `FrameReader` read and write every kind, and the reader reserves a body
   only after its header passed. A reader is made for one end (`for_core`,
   `for_core_after_hello`, `for_speech`) and refuses a kind its peer may not send, any frame
   before the speech process's `Hello` and a second `Hello`. `Frame::encode_audio_into` writes
   an audio frame from a borrowed window, so the ring needs no copy. The `Hello`'s token is a
   `SessionToken`, like the dispatcher pipe's. Evidence: the unit and property tests in
   `eileen_contracts::speech::codec`.
   The codec stays in `eileen-contracts`. WP4 owns its fuzz target in `eileen-speech`
   (BUILD.md section 4.7).
2. `wp4/s1-audio-transport` (#140, merged 2026-11-01): defines what WP2's
   `wp2/speech-transport` builds against, so it merges early. In `eileen-audio`: the `SpeechTransport` trait (`accept` a verified connection
   within a deadline, `close` one the component is done with), with std types only, as section
   3.3.15's ports use; `SpeechConnection`, a byte duplex over two std-only byte traits (`ByteRead`,
   `ByteWrite`) whose read and write halves give every read and write a deadline, and whose writer
   refuses every write after one fails part way; the in-memory transport under the `fake` feature
   (`fake::memory_transport`), whose `StandIns` side connects a stand-in late, kills it by dropping
   its end, connects a new one and sees each connection handed back, with every queue bounded;
   `AudioSource`, `AudioSink` and `AudioStream`, callback-driven as cpal's streams are, each
   callback told when its buffer was captured or will play on the source's or sink's own clock; and
   `AudioConfig::speech`, the transport the later parts read. Evidence: the unit tests in
   `eileen_audio::fake::tests` and `eileen_audio::transport::tests`.
3. `wp4/s1-audio-ring` (#145, merged 2026-11-01): the speech ring, crate-private in `eileen-audio`
   until the component takes it. `CaptureWriter`, the capture callback's end, numbers each
   512-sample frame (`seq` from 1, counted from the core's start and never restarting) and hands it,
   with its capture time and capture flags, over an `rtrb` SPSC ring; it allocates nothing.
   `SpeechRing`, the reader's end, moves frames into a replay store of at most 180 s (5,625 frames,
   allocated once) that keeps every frame the speech process has not confirmed, confirms through the
   `seq` of a `Pong` with no turn open or of the frame that carried an `EndOfTurn`, replays from the
   oldest unconfirmed frame on each new connection, drops the oldest on overrun, sets the break and
   replayed flags, and empties on a mute. Evidence: the unit tests in `eileen_audio::ring::tests`
   (each rule, WP4 acceptance 15's overrun and mute pieces at the unit layer, and the push inside
   `allocation_counter::measure`) and the loom tests in `eileen_audio::ring::concurrency`, which run
   once on a real thread without `--cfg loom`.
4. `wp4/s1-audio-resample` (#148, merged 2026-11-01): the resamplers, crate-private in `eileen-audio`
   (`resample`) until the component takes them. One polyphase engine, a Kaiser-windowed sinc
   split into phases, serves four conversions: capture from 48 kHz to 16 kHz (the 3:1
   decimator, 128 taps) and from 44.1 kHz (up 160, down 441, 120 taps per phase), and 24 kHz
   synthesis to 48 kHz (the 1:2 interpolator, 32 taps per phase) and to 44.1 kHz (up 147, down
   80, 32 taps per phase); and the stereo-to-mono capture downmix. Each filter is designed for
   80 dB when the resampler is made, and the callbacks' path allocates nothing. Evidence: the
   unit tests in `eileen_audio::resample::tests`, which measure every conversion through
   `realfft` against the bar (on Linux and Windows CI), check that buffers of any size give the
   same samples as one call and that every 10 ms buffer gives 10 ms, and run the downmix and
   all four conversions inside `allocation_counter::measure`. The cost bar is the `owner_pc::`
   benchmark in the same module, still to be run on the owner's PC; its result goes on the pull
   request's `owner-run:` line and here.
5. `wp4/s1-audio-sources` (#153, merged 2026-11-01): the test audio of section 4.7, "End to end
   without a sound card", public in `eileen-audio` for `eileen run --audio-source wav:<file>
   --audio-sink capture:<file>` and other crates' tests. `WavClip` holds a WAV file's samples
   (integer up to 32 bits or 32-bit float, read through `hound` 3.5.1, section 4.1's pin, at
   most 20 minutes, 8 channels, 192 kHz and 20 minutes of 48 kHz stereo in samples, so at most
   461 MB);
   `WavSource` captures one as a microphone would, then silence; `CaptureSink` writes what Eileen
   plays to a WAV of 32-bit floats, up to the 1.07 billion samples hound can count; `RoomMixer`
   joins a speaker, a microphone and the speaker's loopback. The speaker plays Eileen's playback
   plus a bed the PC plays (`BedSource::Speakers`, the default), and the loopback delivers
   exactly that, as the system loopback section 2.8 makes AEC3's far-end reference; the
   microphone hears the near-end talker, a bed something else in the room plays
   (`BedSource::Room`), and the speaker's mix delayed and attenuated. All run on `Pace`d virtual
   time: one task per device calls its callbacks once per 10 ms buffer when the tokio clock
   reaches it, and each buffer's time comes from its sample position. Evidence: the unit tests
   in `eileen_audio::wav::tests` (a float WAV round trip through the sink and the source, 8, 16,
   24 and 32-bit integer WAVs at full scale, the 20-minute and sample caps, refused channel
   counts, rates and 64-bit floats, the pacing and a faster pace on paused tokio time, a stop and
   restart, silence after the clip, a pause kept in the capture, silence written after a stop,
   and the capture's budget) and `eileen_audio::room::tests` (an impulse's echo exact to the
   sample at 37 ms and 12 dB down, in mono and in one stereo channel, the loopback in the same
   buffer at full gain, a bed from the speakers in the loopback and its echo, a zero delay, the
   talker and a bed in the room, each stream stopping alone with the last echo arriving after
   the speaker stopped, a room stopped and started again with an echo still due, one past due
   and the bed the speakers played meanwhile, and the setup checks). The tests make their audio;
   no recorded fixture is checked in.
6. `wp4/s1-audio-playback` (#158, merged 2026-11-01): playback, crate-private in `eileen-audio`
   (`playback`) until the component takes it. The `Player`, the component's half, takes PCM
   frames straight from the speech connection, never through `Core::step` (section 3.3.7),
   converts them from 24 kHz with part 4's interpolator (a fresh one per utterance), and queues
   them with a marker per utterance and clause in a bounded queue (30 s of device samples by
   default, which holds the largest PCM frame), refusing and logging a frame that does not fit.
   It serves `Duck`, `Unduck`, `Pause`, `Resume` and `Stop`. The `Renderer`, the render
   callback's half, hands the samples to the device on every channel, moves to a new gain over
   the first millisecond of the next callback, holds a paused utterance at a sample, drops a
   stopped one, and reports `Played` (at most every 50 ms of audio), `Paused`, `Stopped` and
   `Drained` (each time the utterance's queued audio runs out). Evidence: the unit tests in
   `eileen_audio::playback::tests` (each command over a `CaptureSink` on paused tokio time,
   compared bit for bit with the interpolator over the whole clause; a duck exact from the next
   callback; a resume from exactly the paused sample; a paused utterance holding the next; a
   reply in two batches playing both and draining after each; the clause counts of `Played`;
   the refusals and the logged drops, each queue with its own count; and the render callback
   inside `allocation_counter::measure`).
7. `wp4/s1-audio-aec` (#162, merged 2026-11-02): echo cancellation and the energy barge-in fallback,
   crate-private in `eileen-audio` (`aec`, `energy`) until the component takes them.
   `EchoCanceller` wraps sonora 0.2.0 at the speech pipe's 16 kHz mono in 10 ms chunks: AEC3
   with noise suppression and the high-pass filter against the loopback while it sounds,
   against Eileen's own PCM once she has sounded for 50 ms without the loopback or none runs,
   and bypassed (a second pipeline with only the high-pass filter and noise suppression) once
   the reference and her PCM have both been silent for 500 ms. Each chunk yields the `playback`
   and `other_audio` capture flags, whether AEC3 is still learning the room, and whether a NaN
   or infinite input sample was replaced. `WindowAssembler` gathers the chunks into 32 ms
   windows for `EnergyDetector`, which judges them against an adaptive floor, counts nothing
   while AEC3 learns, and reports an onset at the third speech window in a row. Evidence: the
   unit tests in `eileen_audio::aec::tests`, over a 16 kHz `RoomMixer` with synthetic voices,
   music and a speech video made bit for bit the same on every platform, the loopback two
   chunks behind her stream (an ERLE floor of 20 dB against the loopback, against own PCM,
   after the loopback stops or falls silent under her voice once AEC3 has learned her PCM's
   delay afresh, after a NaN and after an idle spell; a near-end command's energy kept alone, over Eileen and over Eileen with each
   bed, with the detector's onset within 250 ms of it; the reference switch exact to the chunk;
   the learning time; the flags; and no onset in ten minutes of Eileen over each bed, in four
   runs of 153 s from a fresh canceller, nor in a minute of each bed alone), and in
   `eileen_audio::energy::tests` (the window assembly, the detector's rules, and both inside
   `allocation_counter::measure`). Acceptance 1's transcript-level check needs the recognizer
   and comes after both series (W2).
   In `wp4/s1-audio-barge-windows` (acceptance 15), `EnergyFallback` returns one `BargeInWindow`
   per speech window over playback while disconnected. `energy::tests` checks runs across and
   after window 255, and `aec::tests` checks a command over a long reply in `RoomMixer`. The
   component still needs to pass in the playing utterance and forward the events to the core.
8. `wp4/s1-audio-link` (#164, merged 2026-11-07): the connection half of the component.
   `eileen_audio::component` now returns the audio component, which takes the audio and speech
   effect families, captures
   from `AudioConfig::capture` (a `SharedSource`, new) into the ring from its start, and serves
   each connection `AudioConfig::speech` gives: the latest `SetMode` and `SetHotwords` first,
   then the commands held while none was up, then the ring's unconfirmed frames with their flags,
   then live frames. It sends a `Ping` every second and answers the speech process's, reports
   each `Pong` as `Input::Sidecar(SidecarId::Speech, Heartbeat)`, confirms through the ring from
   each `Pong` and `EndOfTurn`, forwards every event as `Input::Voice`, and hands a connection
   back when it breaks or the codec refuses a frame. `SetCapture` stops and starts the capture
   stream, and a mute empties the ring. While no connection is up it answers `Speak` with
   `SpeakDone` and `Check` with `CheckResult` `Unavailable`, and holds other commands (at most
   64). The capture callback (`capture::Framer`) downmixes, converts to 16 kHz with part 4's
   resamplers and cuts 512-sample frames with their capture times, allocating nothing. Evidence:
   the integration tests in `tests/it/speech_pipe.rs` (acceptance 15's late connect, kill,
   reload, latest mode and hotwords, overrun and mute pieces, the heartbeat and confirmation, a
   refused frame, the `Speak` answer while no connection is up, the held commands' maximum of
   64 with the drop logged, and a clean stop logging no warning) and the unit tests in
   `eileen_audio::capture::tests`. The review's follow-up (#173) serves a mute while a write or
   a closing connection's last read waits on the pipe, answers a read's `Ping`s with one `Pong`
   and drains the handoff before every write, logs the link's `channel.full` as running totals
   with the inputs' capacity, and keeps a capture buffer's whole frames when it ends inside a
   device frame; its tests add a write that misses its deadline, a command whose own write
   fails and the transport's shutdown, and #174 amends section 4.6 so CI lints the shipped
   configuration, which tests compile with `fake` on. Still to come in later parts: PCM into
   playback and the playback commands (part 9), echo cancellation and the capture flags, the
   energy fallback while no connection is up with its `BargeInWindow` events (BUILD.md section
   2.8), and `PlayPhrase` and `Record` as `never!` (part 9). `Bench` and `Providers` to the
   machine link are not in the series: they land in WP4's first pull request after
   `wp0/machine-contracts`, with
   those events in `eileen_contracts::speech` (BUILD.md section 6.6, acceptance 14). The core's
   span id in each speech command frame stays 0 until an amendment of its own says how the id
   reaches the component; #173 proposed one way, and `amend/wp4-audio-settled` left it out,
   since it changes what an effect's envelope or its routing carries.

The amendment after the connection part:

- #180 (`amend/wp4-audio-settled`, merged 2026-11-07): writes into BUILD.md what the parts
  proposed under "Suggested guidance changes" and settles two open points. Capture and loopback
  run at the endpoint's own rate, 48 kHz through the 3:1 conversion, 44.1 kHz through the 160:441
  conversion or 16 kHz taken as it is, and a stream at any other rate (8, 32, 88.2 or 96 kHz) is
  refused with a logged reason, which `eileen doctor audio` shows (#148; sections 2.2, 2.8, 3.5,
  6.6 and 7). Eileen's own PCM becomes AEC3's reference once it has sounded for 50 ms since the
  loopback last did, or while no loopback runs, and AEC3 is bypassed once the reference and her
  PCM have both been silent for 500 ms; the loopback's lag is measured on the owner's PC, and
  over 40 ms it opens an amendment (#162; 6.6 acceptance 2). Components send inputs with `seq`,
  `at` and `mono` zero and the runtime's input queue stamps them, which WP2's section 6.4 builds
  and tests (#164; sections 3.3.15 and 6.4). Held commands go after the latest `SetMode` and
  `SetHotwords` and before any audio, and a full queue refuses the newest (#164). The energy
  fallback reaches the core as `BargeInWindow`, one per speech window of the detector's run for
  the utterance playing, numbered modulo 256, with no contract change (section 2.8). The machine
  link leaves slice S1's gate and lands after `wp0/machine-contracts`, and WP2's speech
  transport no longer tests it, as #178 also settled (sections 0, 3.3.17, 6.1, 6.4 and 6.6). A
  fuzz target's entry stays in a crate of the package section 4.7's table names
  (`fuzz/AGENTS.md` and `fuzz/README.md`, #136). Evidence: the sources each change cites, read
  on `main`, listed in its pull request.

`wp4/fuzz-speech-frame` feeds each input to all three `FrameReader` modes in pieces. At each
accepted header it checks the declared length against the kind's limit before feeding any
body bytes. Audio must be exactly 1024 bytes and heartbeats must be empty. The reader must
make progress within the bytes supplied and keep its first error. Each complete frame must
encode and decode to the same value, since JSON spacing can change. In `eileen-speech`,
`it::fuzz_corpus` replays the seeds and any regressions and checks a byte-for-byte round trip
for one seed of every kind. The ten-minute Linux fuzz run for acceptance 8 is still due.

The audio series after the amendment:

9. `wp4/s1-audio-commands` (#183, open): playback through the component (BUILD.md section 6.6,
   "The core end of the speech pipe" and "Duck, and what waits for W2"). `AudioConfig` gains
   `playback`, a `SharedSink`; the component starts its render stream as it starts, with part
   6's `Renderer` in the callback, and takes each PCM frame from the connection straight into
   part 6's `Player`, never through `Core::step`: 24 kHz up to the sink's rate, a fresh
   interpolator per utterance. `Duck`, `Unduck`, `Pause`, `Resume` and `Stop` go to the player,
   and `Played`, `Paused`, `Stopped` and `Drained` reach the core as `Input::Playback`. The
   render callback reports through a queue, so the component takes its events on the 10 ms pump,
   which now runs while capture does or while playback has had something to do in the last
   200 ms, and on the once-a-second report. `PlayPhrase` and `Record` fail a `never!` soft
   assertion and are dropped with a warning that gives the reason; an `Earcon` is still logged
   at debug for the next part. A sink at a rate playback cannot convert to, or one whose stream
   does not start, leaves the component without playback, logged at warn, and the core hears
   `Stalled` at each utterance's first PCM and `Stopped` at the first sample for each `Stop`. The
   five playback commands are served as they arrive, even while a write on the pipe waits, and a
   `Drained` never reaches the core between a clause's `ClauseReady` and its audio while that
   utterance is the newest (decisions below). `fake::played` gives what playback hands a device for given samples, so a test
   compares a capture bit for bit, and the integration tests' shared plumbing moved to
   `tests/it/support.rs`. The resampler's two accessors that only tests use are now `cfg(test)`,
   which retires the module's `dead_code` expectation, as playback's is. To keep modules under
   check 16's 800 lines, the component's playback and waits moved to `link/playback.rs` and
   `link/wait.rs`, its capture side to `capture.rs`, and the renderer to `playback/render.rs`.
   Evidence: the integration tests in `tests/it/playback_link.rs`, through the public API with a
   stand-in and a `CaptureSink` on paused tokio time, each render callback inside
   `allocation_counter::measure`: a reply's two clauses play as one stream bit for bit from the
   next buffer, with `Played` per 50 ms of audio and `Drained` at the core beside the stand-in's
   `ClauseReady` and `SpeakDone`; a dry spell before an announced clause's audio, which comes
   after its `ClauseReady` and across two writes, never reaches the core, and the one after that
   clause has played does, once; a `Drained` held for audio that never comes reaches the core when
   the connection closes, not before; a clause that comes back ready with no samples is not waited
   for, which leaves a closed reply's end to the core (since #607 the core ends such a reply at
   that `ClauseReady` once the queue has run dry); a late `ClauseReady` of a stopped utterance does
   not release a `Drained` held for the newest one; a duck takes effect from the next output callback
   (invariant 2) and an unduck lifts it; a duck and a stop take effect from the next output
   callback while a `Speak`'s write waits on a pipe the stand-in does not read; a pause holds at a
   sample and a resume continues from exactly that sample, with `Played` counted across the
   pause; a stop drops the rest and reports `Stopped` with the exact samples played, a position no
   `Played` had given (what issue #151's core fix needs), and a clause of the stopped utterance
   that comes after it is refused and logged; `PlayPhrase` and `Record` are dropped with a failed
   soft assertion and a warning each; and speakers at 96 kHz get no render stream, say why, report
   `Stalled` once per utterance and answer a `Stop`. Still to come: earcons (the next part), echo
   cancellation and the capture flags, the energy fallback while no connection is up, and the
   cpal device streams (part 10), whose part reports a render device lost mid-reply as `Stalled`
   or `DeviceChanged`.
10. `wp4/s1-audio-devices`: the real microphone, speakers and loopback on Windows. The crate root
   gains `microphone()`, `loopback()` and `speakers()` (Windows only), two `SharedSource`s and a
   `SharedSink`, ready for `AudioConfig`. Each is a `device::Device` with a device thread of its
   own that opens the default endpoint through cpal, watches its buffers and opens the next one
   when the device changes, is lost, fails or goes quiet, the loopback too. The source always
   gives 16 kHz mono, converted in its callback from 48, 44.1 or 16 kHz; the sink always takes
   48 kHz stereo. A mute closes the endpoint. `AudioStream` gains `health()`, which playback reads
   with its events: the core hears `Stalled` when no buffer has moved for 2 s, and `DeviceChanged`
   when the sink runs on another device. `capture.rs` gives its 16 kHz conversion its own type,
   `ToSpeech`, which the source and the framer share. `eileen-audio-win` gains its `ffi` module and
   `AudioThreadBoost`, MMCSS for the threads cpal starts; its endpoints stay a stub.
   Everything but `device/wasapi.rs` is neutral and tested on every OS over a host the tests play,
   with a manual clock (`device::tests`), and through the component in `tests/it/lost_device.rs`:
   a device lost mid-reply stalls it once and none of it plays when a device is back; while it is
   lost each utterance is stalled once and not kept; a reply that comes just after a device is back
   plays whole, though the last look, up to a second old, found it lost; a change mid-reply leaves
   the queue as it was, so all the reply loses is what the old endpoint had been handed and not
   played, some 10 to 20 ms, which counts as played; and a lost device with audio queued wakes the
   component once a second, not once a pump.
   Prior art, read in the code: cpal 0.18.2's WASAPI host, OBS Studio (`8057a2e642bd`,
   `plugins/win-wasapi/win-wasapi.cpp`), `RustDesk` (`0d0ed8b3ebaf`, `src/server/audio_service.rs`
   and its `audio_capture_error.rs`), Chromium (`e0a32e5a3929`,
   `media/audio/win/audio_low_latency_input_win.cc`), Zed (`424843ec7fd8`,
   `crates/livekit_client/src/livekit_client/playback.rs`), `LiveKit`'s Rust SDK (`3e9c6ef26537`,
   `examples/local_audio`) and Pipecat (`f5ebf3e39d0d`, `src/pipecat/transports/local/audio.py`).
   The module doc of `device.rs` says what was taken from each and what is better here.
   Not verified: what the lines under `cfg(windows)` (`device/wasapi.rs` and `eileen-audio-win`)
   do on a real device. They were read against cpal 0.18.2's and `windows` 0.62.2's source, and
   CI's Windows machines, which have no audio device, compile and lint them and test how
   `wasapi.rs` takes cpal's errors.
   Left: the wiring in `eileen-cli`; the `owner_pc::` test that decision D82 asks for, on the real
   callbacks, which also changes the default device twice while each of the three streams is being
   opened, and says of each whether it moves to a new default by itself (findings above the
   decisions); the loopback's consumer, which comes with echo cancellation, and the measure of the
   loopback's lag on which it depends: `plays_at` is when the device asked, sooner than the sound by
   what waits in its queue, and `captured_at` is late by as long as the audio thread was held up, so
   both use up part of the 40 ms `aec` allows; the Communications category and ducking opt-out,
   which cpal does not offer; a break flag for the gap a change of device leaves in capture; a HUD
   notice for a microphone that is gone, which no contract carries; and resting the render stream
   (decisions below).
   Since 2026-12-21 WP13 runs the same layer on macOS over Core Audio (`device/coreaudio.rs`,
   [WP13](WP13-macos.md)), which has no loopback yet. For it `StreamHealth` gained `refused` and
   `blank`, which serve every OS, and capture a 24 kHz conversion, `up` 2 and `down` 3, offered
   on macOS alone, as BUILD.md section 2.8 lists it since #873.

The speech series has not opened yet. When it does, `tts.synth` cannot take its remote `speak`
parent from the command frame, since the audio component sends `span` 0 until the plan settles
how the core's span id reaches it; so the series builds no span against that parent before then,
which would fail the span-parent check in every simulation run. It sends each clause's PCM before
that clause's `ClauseReady`, as `VoiceEvent::ClauseReady` documents: the audio component copes
with the other order (part 9), but only the contract's order lets the player's own filter of a
stale `Drained` do the work.

Since that planning note, work has begun on five parts of the speech series.

- The speech pipe part (#289, merged 2026-12-13; begun on `wp4/s1-speech-pipe`, whose fuzz entry and
  corpus merged on their own as #229): the protocol half of the speech process's end of the
  pipe. In `eileen-speech`, crate-private until the binary runs it: `pipe::PipeEnd`, the
  protocol of one connection with no I/O and no clock (the `Hello` first, the core's frames
  read with `FrameReader::for_speech`, the newest audio frame read, one `Pong` for the `Ping`s
  of a read with that frame's number and the open turn, its own `Ping`); `pipe::Stages`, what
  sits behind the pipe (the models or the transcript stub), which takes each audio frame and
  command in order and answers through `Replies` with events and PCM stamped with the audio
  frame they follow; and `pipe::serve`, which runs one connection over any byte stream,
  reading and writing on one task so neither waits for the other, with a `Ping` every second,
  writes of at most 64 KiB, at most 2 MiB waiting for the core before the stages take no more
  frames, reading stops, no `Ping` is added and `Replies` refuses more, and a typed end
  (`PipeError`) when the codec refuses a frame, when the core takes no byte for 2 s while some
  wait, when it sends nothing for 5 s while the speech end reads, or when it closes partway
  through a frame. Evidence: the unit tests in
  `eileen_speech::pipe::tests`, over an in-memory duplex on paused tokio time, the test
  playing the core with the contracts' codec. Still to come, in the order planned: the
  binary's run (the token and the core's process id from the environment, the check of the
  pipe's server through `eileen_supervisor::ipc`, connecting once it listens, serving, and
  exiting when the core closes the connection); the transcript-injection stub as the first
  `Stages`, which waits for the plan to give `eileen-speech --stub <file>` a format (below);
  then the engines behind the listening part below (Silero, Nemotron, Smart Turn), barge-in
  windows, and Kokoro with its front end, the last of them as `wp4/s1-speech`.
- `wp4/s1-speech-turn` (#231, merged 2026-12-12) covers the neutral part of acceptance 4
  (sections 2.2 and 2.8).
  In `eileen-speech`, one `turn::Turn` per source keeps up to eight seconds of audio. It
  asks a `TurnDetector` once per pause after 200 ms of silence. The vote can end a turn
  only when the latest partial contains words and ends without a continuation cue.
  A missing partial gets up to 1.2 s to arrive. The silence cap is 1.2 s, or 2.5 s
  after a continuation. A revision can change the cap without restarting the pause.
  With 32 ms frames the first eligible windows end at 224, 1,216 and 2,528 ms.
  In `turn::tests`, 14 synthetic partials, including "Save that as" and "What's the best
  place to eat near", stay open through 2,496 ms with a scripted 98 percent vote and
  finish 224 ms after speech stops again. With the same vote, "What am I looking at?"
  and "open the file I was working on" finish at 224 ms. "I was working on" still waits
  for an object. A word needs a letter or number, so `___` gets the ordinary cap,
  `jump to _` keeps the longer cap and `save_as` stays one word. The tests also cover
  late words, resumed speech, a capture break and the eight-second limit. The detector
  and recognizer still need wiring to the models and the pipe. The synthetic audio
  check with real models and the owner's consented recordings remain open. Recordings
  stay on the owner's PC.
- The listening part (#318, merged 2026-12-13): one source's listening, crate-private in
  `eileen-speech` (`listen`) until the stages behind the pipe use it. `listen::Listener` scores
  every window with a `VoiceActivity` (speech from a probability of 0.5, quiet again under
  0.35) and opens a turn once 8 speech windows come in a row (256 ms). The turn's ID is minted
  through `MintTurn` at the run's first window and `open_turn` reports it from then on, so each
  `Pong` keeps the run's audio in the core's ring; a run that falls short drops its ID unsent.
  `SpeechStarted` goes out at the opening window and at each later onset inside the turn with
  the same ID, `replayed` when the opening run began in a replayed window, and `SpeechEnded` at
  each offset. The `Recognizer` hears only speech windows, as section 2.2 step 2 says, each
  onset after up to 10 windows before it (320 ms, the section's 300 ms pre-roll), and nothing
  between turns. At each offset it settles the words it holds (`Recognizer::settle`), and its
  partial is read on every window of the turn, so each change goes out as `Partial` and reaches
  the vote, pauses included. `turn::Turn` hears the turn from its first speech window and
  decides the end, which goes out as `EndOfTurn` with the recognizer's final words and
  confidence and the level: the median of the turn's speech windows' RMS in whole dBFS, from a
  bounded count per dB. A capture break resets both engines and the turn, drops the open turn
  or the pending ID without an end and empties the pre-roll. Evidence: the unit tests in
  `eileen_speech::listen::tests`, with scripted voice activity, a recognizer that gains a word
  every few windows and settles a part chunk as a word, and a detector that votes as told. They
  include a unit-level stand-in for acceptance 12's measurement: constant windows 12 dB apart
  report -18 and -30 dBFS; the acceptance itself needs the committed clip and the calibration
  on the owner's PC. Barge-in windows, the stricter threshold while Eileen speaks, `SetMode`,
  the calibration's input gain and VAD offset, and the engines themselves come later; the
  stages that route each source to its listener are the listening stages below.
- Smart Turn's log-mel (#330, merged 2026-12-13): the features the end-of-turn model reads,
  crate-private in `eileen-speech` (`mel`) until Smart Turn's engine lands. `mel::LogMel::features` takes a
  turn's samples and returns 80 rows of 800 Whisper log-mel values, prepared as Smart Turn's
  own `inference.py` prepares them: the newest 8 s with zeros before a shorter turn, scaled to
  zero mean and unit variance, then `WhisperFeatureExtractor` with `chunk_length` 8 (25 ms
  periodic Hann frames every 10 ms with reflected edges, 80 Slaney mel filters to 8 kHz,
  each mel value floored at 1e-10 before its log10, raised to 8 below the clip's largest,
  (x + 4) / 4, the last frame dropped). The FFT is `realfft`, the pin section 4.1 lists, now a dependency of this crate.
  Evidence: `eileen_speech::mel::tests` compares two synthetic clips (3.2 s, and 9.4 s so the
  oldest audio is cut) with `transformers` 4.57.3's extractor, which
  `crates/eileen-speech/tools/mel_reference.py` runs on the extractor's numpy path (the script
  refuses to run with torch installed, whose float32 path lands about 1e-5 away). The compared
  means and values are within 1e-6, and the tests hold them to 1e-5, under the 1.1e-5 section
  2.8 records. Silence gives the floor,
  -1.5, everywhere.
- The listening stages (#343, merged 2026-12-13): the stages behind the pipe for listening,
  crate-private in `eileen-speech` (`stages`) until the binary serves the pipe.
  `stages::Listening` implements `pipe::Stages` with one `listen::Listener` per audio source,
  each on its own voice activity and recognizer streams from an `Engines` (section 3.3.7: "VAD,
  ASR and barge-in state are keyed by `source`"), one shared `TurnDetector` and one `MintTurn`.
  Each event goes out stamped with the audio frame that caused it, with an empty trace context
  and span 0 until the speech spans land. `open_turn`, which each `Pong` reports, gives a turn
  while any source has one open or opening. At most 8 sources are heard; a further source's
  frames are dropped unheard, and a `Listening` serves one connection. Commands are taken and
  answered with nothing until the parts that serve them land. The pipe now lets an event go up
  to 1 MiB past the 2 MiB that stops PCM, so the two events one frame can cause (a `Partial`
  and the `EndOfTurn` after it) are never split by that cap and a turn's end is not lost.
  Evidence: `eileen_speech::stages::tests`, with fake engines and the replies read back
  through the core's codec, and `eileen_speech::pipe::tests` for the event room.

The dictation cleanup of section 2.8 is being built one tier-0 step at a time:

- Typed-slot self-corrections (#366, merged 2026-12-13): step 5 of the dictation research's section
  6.1, in `eileen-dictation` (`correct`). `Cleaner` applies them in every field but code and
  terminal ones, which get the text as said, and counts them in `Cleaned::corrections`. A correction
  is a value, a cue and a second value of the same kind in one sentence: a number or a time (digits
  with an optional currency sign, number words, "noon" and "midnight", with "am", "pm" or "o'clock"
  after them), a weekday or a month. The cues are "no", "no wait", "wait", "sorry", "actually", "I
  mean", "or rather", "make that" and "correction". A missed correction costs the user one edit and
  a wrong one changes what they meant, so the rules keep ordinary sentences out: the first value
  ends with a comma and a cue of one word has one after it ("Out of 30, no one."); the second value
  ends its clause and is not followed by "no." or "yes." ("Can't make Friday, sorry, Saturday
  works."); the values differ ("When I say 10, I mean 10.") and the first has no more words than the
  second ("My number is 555 1234, no, 1235."); the sentence has no "yes" ("1, yes, 2, no, 3."); no
  "not", "never" or "n't" comes before the first value in its clause ("It's not 3, no, 4.") and no
  "a" or "an" just before it ("I got an 8, no, 9."); and a number run stops at "am", "pm" or
  "o'clock" and at a line break, so "at 9 a.m. Two, no, three." keeps the time. The first value,
  with any leading sign but not an opening bracket or quote, and the cue are deleted; the second
  value stays as said, raised to a capital when the dropped value began a sentence, a line or a
  quote and not with a small letter ("3, no, four." becomes "Four."), where a dot after "e.g." or
  "Mr." ends no sentence. Corrections repeat until none is left, so "3, no, 4, no, 5." becomes "5.".
  A noun phrase ("the red room, no, the blue room") is left for the scribe. Evidence:
  `eileen_dictation::correct::tests` (44 corrections and 56 texts left alone, each rule pinned by a
  case that fails without it), `eileen_dictation::tests` through the port, and the
  `dictation_cleanup` fuzz entry, which now checks that the cleaned text is the transcript with
  parts left out (ignoring ASCII case), that a counted correction removed something, that a
  transcript with no cue word comes back as said, that cleaning twice changes nothing more, and that
  code and terminal fields are untouched; its seed corpus is replayed by
  `eileen_dictation::it::fuzz_corpus`. Acceptance 8's 79 `SpeakoFlow` cases are not in the
  repository yet and remain open.
- "Scratch that" (#388, open): step 2 of the research's section 6.1, in `eileen-dictation`
  (`scratch`), run before the self-corrections as the research orders them. "Scratch that", said
  as a sentence of its own, drops the sentence before it: "Add milk to the list. Scratch that. Add
  oat milk." becomes "Add oat milk.". Text the user meant to keep costs more than a phrase left
  in, which takes one edit, so the phrase counts only as two bare words after a sentence end or
  line break, or after lead-ins such as "oh," or "no," that follow one, with a "." or "!" that
  ends the sentence or the end of the text after them ("Scratch that itch.", "Scratch that?
  Really?" and "Scratch that! she yelled." stay). The form inside a sentence ("We need eggs,
  flour, scratch that, sugar.") stays as said, since it may mean the sentence or only its last
  words. The sentence before must have a clear start: the way back crosses no dot after an
  abbreviation ("Dr.", "St.", "Blvd."), a single letter ("John F. Kennedy"), a bare number ("2."
  in a list) or a dotted short form ("the U.S. Army"), and none before a digit ("No. 4471"). It
  may hold no quote or bracket, none may still be open before it, it may not open with a greeting
  ("Hi Sam, I'll send it Monday."), and it may not be a bare "scratch that" itself. A dot or "?"
  before a small letter ends no sentence ("etc. for the party"). Between what stays, the gap after
  the phrase is kept unless the one before has more line breaks. Since a correction can make a
  "scratch that" clear ("Add milk. 3, no, four. Scratch that."), `Cleaner` repeats the two steps
  until neither changes the text. "Delete that" and "strike that", which the research also lists,
  are left out because people dictate them as instructions ("See the old file? Delete that.", "The
  second bullet is wrong. Strike that."), and a phrase with no sentence before it stays as said,
  since it means an earlier insertion that only the core's escape grammar (section 2.8) can take
  back. Removals are not counted in `Cleaned::corrections`, which counts self-corrections. The
  words of a transcript, split with their punctuation and offsets, moved to their own module
  (`words`) so both steps read them the same way. Fillers, stutters, spoken punctuation,
  vocabulary and formatting still leave the text as it was. Evidence:
  `eileen_dictation::scratch::tests` (34 cases dropped and 59 left alone, each rule pinned by a
  case that fails without it),
  `eileen_dictation::tests::scratch_that_comes_before_the_self_corrections` and
  `the_steps_repeat_until_neither_changes_the_text`, and three new seeds for the
  `dictation_cleanup` fuzz entry.
- `wp4/speech-process` (the first part of the binary's run): `eileen_speech::connect`, the speech
  process's half of section 3.3.7's mutual check. It reads the token and the core's process id
  from the environment, opens the core's pipe, and asks the OS who serves it before a byte is
  sent: that process, running `eileen` from the speech process's own folder. The shim did the same
  check with its own copy; both now ask `eileen_supervisor::ipc::ServerFacts`. The binary's
  run on it comes next, with the transcript stub.
- `wp4/speech-stub` (the second part of the binary's run, and the transcript stub): `eileen-speech
  --pipe <name> --stub <file>` runs. It logs to stderr, which the core's supervisor takes into the
  core's log, connects (above), and serves the connection with `stub::Stub`. It exits 0 when the
  core closes the connection with nothing left to send it and 1 on anything else (the core reads
  neither), and says what is missing when it is started by hand. The stub stands in only for the
  engines: sound within 45 dB of full scale is speech, each turn says the file's next line, word by
  word while the sound lasts, and the silence cap ends a turn, because a quarter of a second's pause
  inside a spoken sentence would otherwise use up two lines. A process that is started again begins
  at the first line. All of it runs behind the real `stages::Listening`, so the turn rules, the pre-roll, the partials, the
  IDs, the breaks and the heartbeat are the ones the models will run under. A `Speak` is answered
  with a 240 Hz tone as long as its words take to say, at the 24 kHz playback takes, each clause
  with its `ClauseReady`, and `SpeakDone` at the end; past the 40 s of sound that may wait, a clause
  is ready with nothing to hear, since the core waits for every clause it sent. A `Check` is
  `Unavailable`. Evidence:
  `stub::tests`, and on Windows and Linux `tests/it/core.rs`, where a copy of the test program plays
  the core over the OS's own pipe: the process hears a line and speaks a reply, ends with the
  connection, and tells a server that is not the core nothing. Not in it: barge-in windows, which
  the listening part sends in a part of their own, and a run with the real core, which is
  `wp2/s1-live`'s.

- `wp4/s1-speech-vad` (the voice activity engine): Silero VAD v6.2 behind `listen::VoiceActivity`,
  crate-private in `eileen-speech` until the run has every engine. `silero::Silero` holds one
  source's 64 samples of context and its memory, and is tested without a model through the
  `silero::Network` trait; `silero::session` is that trait on `ort` (Windows only then), one session
  shared by every source. `models.toml` opens with the Silero entry of section 4.2, and
  `models::Model::read` hands an engine a file's bytes only when their number and SHA-256 are the
  listed ones (`sha2` 0.11.1 and `toml`, both pinned in section 4.1). Evidence: `silero::tests` and
  `models::tests` on every OS, and `silero::tests::owner_pc`, which holds the real model to
  `tests/fixtures/silero-vad.txt`: 260 scores (0.0002 to 0.98) that `tools/silero_reference.py`
  made with Silero's own procedure from a clip built by arithmetic, so no audio and no model is
  committed. That test has not run on Windows. On the owner's Mac, with `ort` moved out of the
  Windows table for the trial only, it passed against ONNX Runtime 1.30.0 and 1.32.0, at most
  5e-7 from the reference. The model came from a package cache already on that Mac and has the
  pinned hash. Still to come: the run that loads it, the start-up check of `onnxruntime.dll`, the
  time per window, and what the process does when the model keeps failing.

- `wp4/s1-speech-setup` (the download of the models): `eileen-speech setup` lists every model of
  `models.toml` with its size, its license, its address and the hosts it may be sent on to, asks
  once (or takes `--yes`), and puts each missing file into the data folder's `models` folder when
  its size and SHA-256 are the listed ones. A license whose entry has `terms` is accepted by a yes
  of its own or `--accept-license <name>`; none in the list has them yet. The exit code is 0 when
  every model is in place, 1 when something failed, 2 for a wrong command line and 3 when only the
  user's yes is missing, as it is when the question or the answer would not be on a terminal. The
  data folder is `EILEEN_DATA_DIR`, else `%LOCALAPPDATA%\eileen`, and on Linux, since
  `wp10/speech-setup-data-dir`, `eileen run`'s own: `$XDG_DATA_HOME/eileen`, else
  `~/.local/share/eileen`.
  `setup::fetch` holds the rules over a small `Transport` trait and `setup::curl` is the OS's own
  `curl` behind it, so there is no new dependency. The entries gained `redirects` and `terms`.
  Evidence: `setup::fetch::tests` (scripted answers on paused time), `setup::curl::tests` (the real
  `curl` against a server on the same machine, with made-up bytes), `setup::tests`,
  `it::process::setup_with_nobody_to_ask_says_what_it_would_fetch_and_makes_nothing` and the fuzz
  target `download_head`. No model was downloaded: the answers for the Silero and Smart Turn files
  were read by their heads only, and have the listed sizes and hosts. Hugging Face picks the host
  it sends a download on to: from the Mac this was built on it is `us.aws.cdn.hf.co`. A user sent
  elsewhere gets a refusal that names the host, which then goes on the list. On Windows and Linux only the tests
  have run, in CI. Still to come: the other models' entries, unpacking an archive, choosing models
  by the machine's plan, the self-test and the timing of voice cloning, and `eileen setup` starting
  this command, which has to hand it `EILEEN_DATA_DIR` on macOS: there setup has no folder of its
  own accord, while `eileen run` falls back to one.

- `wp4/s1-speech-transducer` (the recognizer's search): `transducer::Transducer` turns log-mel
  frames into words and a confidence over the three networks of Nemotron speech streaming 0.6B,
  which stand behind the `transducer::Network` trait. `Shape::read` checks the encoder's metadata
  and `Tokens::read` the token list; loading also runs each network once. A `State` is one turn,
  about 7.7 MB with the real model's caches, and `flush` decodes it to its end, on a copy when the
  turn may go on, giving up between encoder runs when told to. Evidence: `transducer::tests`, on
  a toy network whose words are written into its mel frames. No real model has run in it:
  Nemotron's files wait for the owner's yes. Still to come: the three sessions on `ort`, which
  also have to check the graphs' own input shapes, and the word error rate of the whole recognizer.
  `MAX_TOKENS` counts on a turn of at most 120 s, which `turn::Turn` holds it to since
  `wp4/s1-speech-outbox`.

- `wp4/s1-speech-nemo-mel` (the recognizer's log-mel): what Nemotron reads, made from the
  microphone's windows as they come, crate-private in `eileen-speech` (`nemo_mel`) until its engine
  lands. `nemo_mel::NemoMel::feed` takes a stream's next samples and adds each frame of 128 values
  they complete, 12.5 ms after the frame's centre. A stream is a `MelState`, at most 400 samples
  between two calls, so the recognizer can copy one at every pause. The window, FFT and Slaney
  filters are one `mel::MelBank`, which Smart Turn's log-mel now runs on too, its features
  the same bit for bit. One 512-sample window costs 5 microseconds in a release build on an Apple
  silicon Mac (the median of 6,240; the slowest took 52).
  Evidence: `nemo_mel::tests` holds three synthetic clips, one at -71 dBFS and one cut off at full
  scale, to `tests/fixtures/nemo-mel.txt`, where `tools/nemo_mel_reference.py` repeats NeMo's
  arithmetic in numpy: within 4e-6, held to 1e-5. Digital silence gives ln(2^-24) everywhere, and a
  stream cut into parts of any size gives the exact bits of one feed. Not run: NeMo's own code and
  `transformers`' extractor, which need torch, and the model on these features; its word error rate
  is the engine's gate.
- `wp4/s1-speech-smart-turn` (the end-of-turn engine): Smart Turn v3.2 behind
  `turn::TurnDetector`, crate-private in `eileen-speech` until the run has every engine.
  `smart_turn::SmartTurn` puts each question to a thread of its own, which makes the log-mel and
  runs the model; `TurnDetector::vote` now returns a `turn::Ballot`, a vote or the place it will
  come to, and `turn::Turn` looks there at each quiet window. The rules around the vote are as
  they were. `smart_turn::session` is the model on `ort` (Windows only then). What the two ONNX
  engines share (the environment with telemetry off, sleeping threads, the check of input and output
  names, the read of an output) moved from `silero::session` to `onnx`; Silero does what it did.
  `models.toml` has the entry of section 4.2, with a download address that names a commit.
  - **Evidence.** `smart_turn::tests`, three new tests in `turn::tests`, and
    `models::tests::the_list_pins_the_end_of_turn_model_of_the_plan`, on every OS.
  - **Not run.** No model file was on the Mac this was built on, so the real model has never run
    here. The Windows code was only type-checked and linted there, with `ort` moved out of the
    Windows table for that check alone. To check the model: put it in the data folder's `models`
    folder; run `tools/smart_turn_reference.py` once, which writes the expected scores of eight
    synthetic turns; then
    `cargo xtask test --owner --exclusive --success-output final -p eileen-speech
    smart_turn::tests::owner_pc::`. It allows 0.05 and prints what a vote takes.
  - **Cost.** The log-mel takes 1.3 ms at p50 and 1.6 ms at p95 on the Mac (release build, 200
    runs), the same for a turn of 1 s and of 8 s, and the copy of 8 s of audio 3 microseconds,
    which is all that is left on the connection's task. The model itself is unmeasured here:
    section 4.3's 70 to 100 ms, up to about 250 ms on a busy PC, stand until the test above runs.
  - **Still to come.** The run that loads it, the `turn.detect` span, votes that keep up with a
    replay (decision below), and acceptance 4, on the synthetic set and on real sentences. `tests/fixtures/smart-turn.txt`, the reference the real-model test reads, is
    committed with the first run of the model; until then that test fails by saying so.
- `wp2/first-step` (WP2's, two of this package's files): the audio component takes a mute that
  already waits for it before it opens the microphone, so a run that starts muted does not open it
  until the user unmutes
  (`it::speech_pipe::a_mute_waiting_at_the_start_keeps_the_microphone_closed_until_it_is_lifted`).

- `wp4/s1-speech-seams` (how slow engines meet the pipe): the joints the recognizer's and the
  voice's threads will use, with no engine behind them yet, so the core sees what it saw before.
  - **The pipe.** `pipe::Stages` has three more calls. `ready` waits until an engine rings, `pump`
    sends what it has, between two reads, and `fit`, asked once a second and after each audio
    frame, says whether the engines still work. An engine and the core's audio take turns, so a
    replay does not hold up the engine's words and an engine that rings without end does not hold
    up the audio. A call that hangs stops the `Pong`s and nothing else, and they come back when it
    does; an engine that keeps failing ends the connection, and the process with it.
    `Replies::event_at` stamps an event that waited with the number of the audio frame that caused
    it, and `Replies::has_room` is what a pump asks before each reply, since a refused one is gone.
  - **The threads.** `lane` has what every engine's thread shares: the `Bell` it rings, the `Beat`
    around each call into its model, and `Unfit`. `decoder` and `synth` have what the two threads
    are given and what they drive, `Decoder` and `Synth`, with the `Stop` that takes a clause back
    and the `Pieces` it answers through, which always have a place left for the clause's end.
  - **Listening.** `listen::Recognizer` answers with a `Partial`, which says whether it covers every
    window heard, and with a `Final`, the words or the place they will come to. What happens to an
    end whose words are not there is the outbox part's.
  - **Voice activity that keeps failing** now ends the connection: 30 windows in a row, about a
    second, that could not be scored. The next process hears what the core's ring still holds, so
    until then nothing may tell the core that such audio is done with. A replay can bring all of it
    between two ticks of the clock, so `fit` is asked after each frame too. And a window that was
    not scored now reads as the one before it, not as silence: as silence it ended the turn of
    someone who spoke on, after 0.2 s with a vote of "complete" and after 1.2 s without.
  - **The contract.** Which `seq` an event carries that waited for an engine, and from when until
    when a turn counts as open for `turn`, are in `FrameHeader`'s comments by
    `amend/speech-through-ort` (decision D98). No field, type or byte changed.
  - **For the parts that follow.** Each later module is in `lib.rs` as a file that holds its plan
    only (`outbox`, `asr`, `nemotron`, `speaking`, `voice`, `kokoro`, `phonemes`, `engines`), so
    none of them edits `lib.rs`. `lane`, `decoder` and `synth` each expect `dead_code` at their
    top, and the part that first uses one takes that line out.
  - **Evidence.** `pipe::tests::engines` (paused time, one of them with a real thread inside a
    real call that hangs), `stages::tests::deaf` (voice activity that breaks in a full replay and
    at each point of live speech, over a real connection), `lane::tests`, `synth::tests`, and new
    tests in `listen::tests`, `stages::tests` and `silero::tests`. The stub's tests are unchanged
    but for a check, made as it compiles, that its script can move to another thread.
  - **Still to come.** The engines' threads themselves; the pipe leaving a replay unread while a
    question asked on it is open (Smart Turn's decision below). And a smaller hole: when voice
    activity breaks while no turn is open, a `Pong` or the end of a turn already in its pause can
    still free the windows that failed before the 30th, under a second of audio, with the start of a
    sentence if one began just then.

- `wp4/s1-speech-outbox` (the order of the listening events): a turn can now be over before its
  words are there. `outbox::Outbox`, crate-private in `eileen-speech`, holds what cannot go yet.
  - **The rules.** Nothing passes an end of its own source that waits for its words; other sources go
    on. An event carries the number of the audio frame that caused it, so a late end frees only its
    own turn's audio from the core's ring. A turn is open until its end is sent, and
    `Listening::open_turn` names the oldest over all sources, by the frame its ID was minted at. A
    break in capture takes back what is unsent of the turn it broke, and leaves the ends. At most
    1,024 events wait; when more would, the oldest waiting end goes out without its words.
  - **An end nobody answers.** When the place for the words closes empty, `outbox` asks the engines
    whether they are well, after it saw it closed. If they are, the turn has no words and its end
    says so. If not, the end stays and so does its turn's audio, for the next process.
    `pipe::serve` asks the same before anything leaves, and ends the connection when an engine keeps
    failing.
  - **The turn.** `turn::Turn` is told whether the partial covers all the audio (`current`). The
    words it has choose the silence cap either way, but a vote ends no turn before they are all
    there. A turn ends at 120 s with `MaxLength`; the speech that goes on opens a new turn at its next
    speech window, with no run of 8 to wait for, at the threshold of one who speaks, and with a
    `REPLAYED` mark of its own.
  - **Evidence.** `outbox::tests`; `stages::tests::core`, where the stages sit behind the real pipe
    with `eileen-audio`'s component and ring and `eileen-core`'s turns at the other end, and both of
    two commands are routed once and in order, with the first one's words up to 5 s late, the process
    dying at any of 11 moments around them, or the recognizer gone, and where speech held behind a
    late end through a call is routed to nobody; and new tests in `listen::tests`, `stages::tests` and
    `turn::tests`. The test on the core's code is a unit test, since the stages are not public. It
    needs `eileen-audio`, `eileen-core`, `eileen-config`, `eileen-dictation` and `eileen-skills` as
    dev-dependencies, the last three only as ports the core asks for.
  - **Not verified.** No recognizer answers late yet: the thread that will is `asr`'s part, and all
    of the above counts on it being unfit before it drops the places it owes words to. The two live
    streams a slow PC would send are only in unit tests; the core does not send a second one.

- `wp4/s1-speech-phonon` (2026-12-23): Phonon 31M behind `Synth` (`phonon`), the owner's voice
  of 2026-12-23 (decision D101, whose amendment this waits for), through `ptts` =0.8.2, with `xn`
  held at 0.2.15 in the lock until 2026-12-28, on the CPU in pure Rust.
  - **Files.** The four files it reads (config, tokenizer, default voice, q8 GGUF) are checked
    against their `models.toml` rows at Hugging Face revision a924866d (each `file` under the
    models folder, `tts/phonon-31m-en/...`), by `Model::check_file`, which hashes as it streams
    and returns the path `ptts` opens; no hub, no network. Since `wp4/one-model-list` `phonon`
    keeps only the rows' names: #1002 put the rows in `models.toml`, and `eileen-speech setup`
    fetches them.
  - **Streaming.** One `ptts` session per voice, kept; each item `ptts` yields (one 80 ms frame,
    or up to 16 when its decoder finds several queued) one `Beat::call`, with `Stop` read before
    each item and each piece. Pieces grow from one frame less 10 ms to one second however the
    sound comes, so the first sound leaves after one frame and a clause of about 28 s fits the 32
    runs; the held 10 ms makes the last piece always non-empty and marked `last`. The stream is
    dropped inside a `Beat::call` however the clause ends, since that joins `ptts`'s workers.
    24 kHz is the contract's rate and playback's `SYNTH_RATE`, so nothing is resampled. English
    with `Rules::DEFAULT`, normalized once, by `ptts` inside the stream; text with nothing left
    to say is silence.
  - **Threads.** `xn`'s pool is started through `xn::threadpool::start_pool_with` on threads of
    the engine's own, before the model's first operation; `xn::set_num_threads` is never called,
    since it writes `RAYON_NUM_THREADS` while other threads may read the environment. Two threads
    by default, as the brief asked; the D101 amendment says four (`speech.threads`), which the
    owner settles.
  - **Measured** on this Mac (release build, the sentence in `phonon::tests::owner_pc`, 5 runs,
    median): 2 threads, first piece 9.5 ms, real-time factor 0.044, warm-up 101 ms; 4 threads,
    6.4 ms, 0.030, 67 ms. The debug profile is about twice as slow. Peak resident memory of the
    test process at 2 threads, model loaded and 5 sentences said: 350 MB (not yet broken down).
  - **Prior art.** gradium-ai/xn-ptts `ptts-ws-server/src/tts.rs` at 3b4ddd91 (a primed session
    per voice, text that normalizes to nothing is silence); kyutai-labs/pocket-tts
    `pocket_tts/models/tts_model.py` at 796abfa0 (a stop read between frames). Both hand out one
    frame at a time; growing pieces and the held tail are what a capped run count needed.
  - **Evidence.** `phonon::tests` (scripted frames: order, the last piece, stop, a sink that wants
    no more, a failure part way, the beat, batches of 16 frames cut to one second, no empty piece
    however many went before, the stream dropped inside the beat, text with nothing to say, the
    pool and the environment, 25 s within 32 runs, the pins and the file check) and
    `phonon::tests::owner_pc` (the real model, with `EILEEN_PHONON_MODELS` naming a models folder
    that holds `tts/phonon-31m-en`; no piece over a second and 10 ms).
  - **Still to come.** `engines.rs` opens it on the data folder's `models` and gives it to the
    voice's thread; the pool's width holds for the life of the process.
  - **The default voice** (`wp4/voice-hadley`, 2026-12-23) is Hadley, `voices/bXwrkHhURL1VFJdG`
    in `gradium/phonon-voices` at revision 6eb68203 (Apache-2.0), which the owner took from
    samples of all 42 English voices and may still change. The model's own `default-voice` is that
    catalogue's Reuben, byte for byte. A models folder needs `hadley.safetensors` beside the rest.

- `wp4/s1-speech-nemotron` (2026-12-23): Nemotron speech streaming EN 0.6B at 560 ms, int8, as
  the recognizer's `Decoder` (`nemotron`), joining `nemo_mel`, `transducer` and the three graphs
  on `ort` (`nemotron::session`), crate-private until the recognizer's thread and the join part
  load it.
  - **Files.** The four files of section 4.2 are the `models.toml` rows `nemotron-*` (under
    `asr/nemotron-speech-streaming-en-0.6b-560ms`), with `tokens.txt`'s SHA-256 taken from the
    file, `dc0b4584...88ff`. #1002 put them there; since `wp4/one-model-list` `nemotron` keeps
    only their names and no copy of its own. The encoder is hashed as a stream and opened by path
    (`onnx::open_file`); the decoder and the joiner, a few megabytes, are handed over as the bytes
    that were hashed.
  - **Checked at load.** Every input and output of the three graphs, by name, order, element type
    and each size (one the graph leaves open, or the same), against what the code gives and reads,
    sized from the encoder's metadata and the token list. A graph that differs is refused with its
    path and the first difference, for example `.../joiner.int8.onnx is not the graph the
    recognizer runs: its output is `outputs` of F32 [-1, -1, -1, 1025], not `outputs` of F32
    [1, 1, 1, 1024]`. The search then checks every run's sizes and scores. A run that fails
    names its graph's file (`encoder.int8.onnx: ...`), so a graph that loads and then fails its
    warm-up is named too, and a token list that does not read gives its path.
  - **Streaming and settling.** Windows go in as they come; the encoder runs every 56 mel frames
    with its caches and attention length carried in the turn's state, which is plain values, so a
    settle runs on a copy. A flush pads the log-mel with 201 samples (the last frame centred on the
    last sample, as NeMo counts a clip's frames), then two runs of silence, then the search's own
    end. Those two runs are measured: the model wrote a lone "Pause" in the fourth run after its
    sound, and without them 10 of the 12 short commands were heard, with them all 12. A settle
    therefore costs four encoder runs, five when the padding's frames start a window of their
    own: the run that holds the last sound and the three of silence alone that the late words
    need (`a_settle_runs_the_encoder_four_or_five_times` counts them). The search's own end runs
    both of its runs, since the late runs leave its frames where they were, so stopping it at
    its first quiet run would save nothing that the late words do not need. A turn of digital
    silence, every sample 0, settles without a run.
  - **Measured** on an Apple silicon Mac in the debug test build (ONNX Runtime itself is a release
    build), one test at a time with the exclusive slot, while other worktrees built: on BUILD.md's
    corpus (the ten Kokoro commands of the research, 85 words) the word error rate is 2.35
    percent, the same 2 edits as sherpa-onnx 1.13.8 gave ("DaVinci" heard as "Da Vinci"); at -60
    dBFS of RMS 3.53 percent (a lone "Stop." lost) and at -70 dBFS 40 percent. sherpa-onnx's
    transducer gave 8.92 and 54.04 percent on LibriSpeech before its quiet-speech fix (#4283) and
    5.39 and 25.26 after it, on another corpus and its 80 ms models: the test holds -60 dBFS to
    the fixed 5.39 and -70 dBFS only to the broken 54.04, and that gap at -70 dBFS is open.
    12 of 12 one and two word commands spoken by Phonon (synthetic too, written to WAV files only,
    never played). With the encoder unpacked, as shipped there, one 560 ms chunk takes 56 to 75 ms,
    0.09 to 0.13 s of compute per second of sound; a settle 210 to 290 ms at p50. Resident memory
    after load and warm-up: 0.99 to 1.01 GB.
  - **Bars the owner's tests hold.** A chunk under its own 560 ms; a settle at p50 under 304 ms,
    section 2.8's final words about 0.4 s after speech ends less the 96 ms after which the settle
    starts (360 ms on Linux, where WSL2 does not always reach that); memory after load under 814 MB
    on Windows (section 2.8's 740 MB and a tenth, inside the 1.25 GB of the whole process), read as
    the working set through PowerShell, and elsewhere a tenth over the reading, a guard against a
    change, not a budget: 1.1 GB on macOS, 850 MB on Linux.
  - **Memory.** ONNX Runtime packs a second copy of the encoder's weights for its matrix kernels;
    that made 1.95 GB. `onnx::open_file` turns that off (`session.disable_prepacking`), for chunks
    about a third slower (57 ms against 41 ms with it packed, on a quiet Mac), but on Linux, where
    the first copy is freed instead ([settle-sooner-linux.md](WP10-linux/settle-sooner-linux.md)).
    Through sherpa-onnx on the owner's Windows PC the research read about 740 MB, so the 0.99 to
    1.01 GB here has to be measured there too, which the memory test does against 814 MB: with
    Phonon and the other engines the process is close to the 1.25 GB BUILD.md gives the speech
    process.
  - **Prior art.** sherpa-onnx at bf08db5e: `online-transducer-nemo-model.cc` and
    `online-transducer-greedy-search-nemo-decoder.cc` (Apache-2.0), whose export made the graphs;
    NeMo at 8e1deee6: `modules/conformer_encoder.py`, its cache-aware step and
    `streaming_post_process` (Apache-2.0); sherpa-onnx's pull request #4283. Ideas only, no code
    copied. Taken: the inputs and their order, caches starting at zero with an attention length of
    0 that the graph grows and clamps, the LSTM's two states carried by position, the joiner over
    one encoder frame at a time. Done better: sherpa-onnx reads only names and metadata, so a graph
    of other sizes fails at its first run and its error ends the process; here sizes and types are
    refused at load, with the file named. Its stream moves tensors and cannot be copied, so it
    settles by padding the live stream once by 0.3 to 1 s; here a copy is settled, by padding
    measured on this model. Tried and dropped: starting each turn from caches that runs of silence
    had warmed, which helped one quiet "Stop." and lost more words at -70 dBFS.
  - **Evidence.** `nemotron::tests` (a scripted network that writes a word for each loud encoder
    frame, optionally runs late: window by window equals the whole clip, a settle on a copy,
    the last sound and the last 100 samples, a word three runs late, a flush with nothing heard,
    the encoder runs of a settle, a turn of digital silence, a flush told to stop, a failing network, the cost of one chunk, the pins, and the ports of the
    exported graphs against changed ones) and `nemotron::tests::owner_pc` (the real model, with
    `EILEEN_NEMOTRON_MODELS` naming a models folder that holds the four files, the corpus folder in
    `EILEEN_NEMOTRON_CORPUS` and Phonon's in `EILEEN_PHONON_MODELS`).
  - **Still to come.** The recognizer's thread and the join part load it on the data folder and
    report `measured_cost`; the `models.toml` rows; the same measures on the owner's Windows PC,
    where the encoder's cost decides how many live streams it carries; the owner's consented
    recordings. Quiet speech is the weak point: 40 percent at -70 dBFS against the fixed
    sherpa-onnx's 25.26, and a lone "Stop." lost at -60; an input gain before the recognizer
    (the model normalises nothing) is worth measuring.

- `wp4/s1-speech-native` (one ONNX Runtime on Windows, macOS and Linux x64, and no sherpa-onnx):
  decisions D98 and D100 in the build. It merges `main` after #820 and #771, which gave Linux x64
  its loader and its `fetch-native` arm, and makes the two one for all three systems.
  - **No sherpa-onnx.** The dependency is gone, and with it 77 packages of `Cargo.lock`, the eleven
    advisory ignores of `deny.toml`, the bans that kept those crates on one path and the license
    exception for `webpki-roots`. One crate came in: `libloading` 0.9.1 (ISC, 2026-11-13), which
    `ort`'s `load-dynamic` uses. `zstd` 0.14.3, `zstd-safe` 8.2.0 and `zstd-sys` 2.1.2 stay for
    `eileen-record`, each at the release that patched its advisory. `eileen-speech` has one target
    table for `ort`, as section 4.1 has it.
  - **Opened, never linked: `main`'s loader on every system.** `onnx::library` (from #820) opens the
    library by its full path beside the program, once, keeps the answer, checks that its build
    text names the commit of v1.28.2, and makes the environment with its reports off; `session`
    and `open_file` ask it first. This branch widened it from Linux to Windows and macOS (the file
    name of each, and the doc of what the loader searches there), and added a test that holds the
    line that keeps a release from reading `ORT_DYLIB_PATH`.
  - **Large models (this branch).** `Model::check` hashes a file as a stream and `onnx::open_file`
    has ONNX Runtime read it by its path. `CheckedFile` says what that leaves open.
  - **`cargo xtask fetch-native`: `main`'s Linux arm on every system.** `machine::native::Library`
    (from #820) keeps one file of the archive, through tar's standard output, and checks its size;
    it now has a pin for Windows (the DLL of sherpa-onnx's archive, `--bzip2`) and for macOS
    (`libonnxruntime.dylib`, a plain file of 39,332,040 bytes, measured here; section 4.1's row
    gives no size yet). From this branch: a fetch holds `fetch-native.lock` in the shared native
    folder, so a second one stops with exit code 75; every file step names its file; `test`,
    `pre-push` and `ci` say when the library tests did nothing; `setup` fetches on Windows only;
    `windows-test` and `logic-macos` fetch before their tests, and no other job fetches.
  - **Where `main` and this branch chose differently.** Kept `main`'s all six times, to extend
    his code rather than undo it. (1) An `onnx::Runtime` token that only `start(path)` made, against
    `library::open()` inside `session`: kept `main`'s, which needs no type threaded through the
    engines and cannot be asked for a second path. (2) A missing file not remembered, against
    every failure remembered: kept `main`'s, since a process that started without the library
    has no use for it later. (3) A commit check by prefix of the full hash, against a text search
    for `git-commit-id=33ca962`: kept `main`'s, less code, and another commit that starts with
    those seven digits is not a real risk. (4) Unpacking the whole archive and taking its folder,
    against one file through standard output: kept `main`'s, so no name or link in an archive
    decides what is written; the message "the archive holds no folder" of this branch went with
    it, and "does not hold `<file>`" says the same. (5) Broad prefixes for older pins, against one
    prefix per pin: kept `main`'s. (6) This branch's `xtask::native` module, against `main`'s
    `machine::native`: kept `main`'s place, and `xtask::native` is gone.
  - **Evidence.** `onnx::tests`, `onnx::library::tests`, `models::tests`, and in xtask
    `machine::native::tests` (Linux), `machine::native::tests_everywhere` and
    `workflows::tests::native`. Three of `onnx::tests` open the pinned library: eight threads that
    open it at once, a model it refuses, and a graph of one node, written by hand, that runs from
    its bytes and from its file. Where nobody fetched the library they pass at once and the run
    says so; under CI's Windows and macOS jobs they fail. Two of `onnx::library::tests` make a
    process's first load through `session` and through `open_file`, and check that it asked the
    loader first, with the library and without; two hold source lines no test can see run: a
    release reads no variable, and the environment is made with its reports off.
  - **Seen on the Mac, 2026-12-23.** With `ORT_DYLIB_PATH` pointed at the library taken from the
    pinned macOS archive (its SHA256 checked), all tests of `onnx::` passed (thirteen after the
    second check), and the macOS file's build text was read for the first time: `ORT Build Info:
    git-branch=HEAD, git-commit-id=33ca962823, fp8-kv-cache=1, build type=Release`, the same as
    the Linux file's.
  - **Not verified.** The Windows code was read, not compiled: the DLL through bsdtar's standard
    output, and its size, have not been seen. The Linux build text was read in #820; the Windows
    one has never been read. `cargo deny` is not on this Mac.
  - **Until this merges, on Windows.** Every worktree of a computer shares the native folder. Once
    this branch's `fetch-native` has unpacked the Windows archive, its folder's `lib/` holds only
    `onnxruntime.dll`, under the `.verified` marker `main` writes too. `main` takes that marker for
    its own whole unpack and links `ort` against `lib/`, where `onnxruntime.lib` is now missing, so
    a worktree on `main` fails to link there. The way back until this branch merges: remove that
    folder and run `fetch-native` from a worktree on `main`. Its whole unpack serves both, since
    this branch accepts a folder whose `lib/` holds the DLL as it is; a computer that fetched with
    `main` first is in that state already.
  - **Still to come.** The process opens the library once its engines are wired (`engines`), and
    exits with the error (acceptance 9). `eileen-apps` moves `ort` to the same target table with
    its first tool that uses it. The release lane copies the library beside the binaries.
    Section 4.1's macOS row should give the library's size by an amendment.

- `wp4/linux-ci-onnx` (the pinned ONNX Runtime in Linux CI): `logic-linux` runs `cargo xtask
  fetch-native` after its clippy steps and before its tests, as `logic-macos` and `windows-test`
  do since `wp4/s1-speech-native`, which this follows. The archive, size and SHA256 are section
  4.1's, unchanged. So the tests that open the library run on Linux too, and fail under CI on
  every system where it is missing. The library is the only thing fetched: no job has a speech
  model, so the tests of a real model still run only where a person has one.
  - **Evidence.** `workflows::tests::native::the_jobs_that_open_onnx_runtime_fetch_the_pinned_one_first`
    names the three jobs, and failed before the step was there.
  - **Given up.** No CI test job is without the library now, so the half of
    `onnx::library::tests::opened_first` for a missing one runs only on a computer that has not
    fetched it. `without_the_variable_only_the_file_beside_the_program_is_opened` still refuses a
    missing file in CI.
  - **Still to come.** #264 runs the Linux tests on `ubuntu-24.04` in a job of its own, which needs
    the same step once both are on `main`.

- `wp4/s1-speech-speaking` (what Eileen says next): the rules of her speech and the thread her voice
  runs on, with no voice behind them yet, so `eileen-speech` does what it did before.
  - **Speaking.** `speaking::Speaking` takes `Speak`, `Cancel` and `Resume` on the connection's task
    and owes the core an answer to every clause, in order: its sound, then `ClauseReady`, and a
    `SpeakDone` after each `Speak`. Clauses are numbered on over the commands of one reply, as the
    stub does (a test compares the two). At most 256 clauses wait; one more is ready at once with no
    samples, and the core shows its words; a `Speak` none of whose clauses waits is done at once, so
    each `SpeakDone` that waits comes after its own clauses. Sound goes in frames of at most 1 s, at
    most 15 s ahead of playback, and only while there is room for it.
  - **The end of a clause leaves with its `ClauseReady`**, 0.1 s or more of it, or silence when the
    voice stopped short (decision below).
  - **The thread.** `voice::Voice::start` runs any `Synth` on `eileen-voice`, one clause at a time.
    The thread never waits for room, and a clause that is taken back is stopped and read to its end
    before the next one goes. Dropping `Speaking` stops the clause and closes the queue, and
    `VoiceThread::join_by` (since the join, `lane::EngineThread::join_by`) waits for the thread
    until a time that all engines' threads share.
  - **A voice that does not work** costs its sound and nothing else. A run gets 6 times what its
    length took on a quiet PC, between 10 and 20 s. One that takes longer is stopped, and until it
    comes back each clause is only shown. After three failures in a row the voice is not asked any
    more. `Speaking::fit` then ends the process so that the next one loads it again: after 10 s in
    which nobody said anything and no answer was owed, and not before `repair_from`, which the run
    sets.
  - **One suite for every voice.** `voice::conformance::check` goes through what `Synth` promises,
    for an engine that runs its model once a run of ids with a hook on the stop as well as for one
    that streams frames in short calls (Phonon's shape). A run is a call of the sink, not of the
    beat. It checks about 24 kHz mono; the order of the runs, by where the sound's two longest
    pauses fall (the clause's two sentence ends, one early and one late, each within a tenth of
    the sound); that model calls go through the beat and no run reaches the sink before the first
    or inside one (and, for an engine that keeps the limit, a call for each run at least); that a
    stop as any call of the clause begins ends it within 0.75 s with nothing after it; words that
    make no sound; and which run is called the last. The limit of a run in ids is checked only for
    an engine that says it keeps it (`conformance::Ids::Kept`). It passes on the scripted voice and
    on a streaming one (`scripted::Streamed`, Phonon's shape: short calls, no hook, model time on
    the clock for each frame and for letting go), and names the broken promise for each of 22 ways
    to break one on the scripted voice and 2 on the streaming one: letting go that takes a second,
    and a last piece sent though the stop landed on the call that ended the stream. It cannot tell
    a near rate (22.05 kHz passed on as 24 kHz) from the pace of speech, nor time a stop in the
    middle of a long call, so a real voice calls it with its model and also asserts its model's
    rate and times such a stop.
  - **Phonon held to the suite.** `phonon::tests::owner_pc::the_real_model_keeps_every_promise_of_the_voice_suite`
    runs it with the model when `EILEEN_PHONON_MODELS` names a models folder, and skips with a
    note otherwise. On this Mac at two threads Phonon broke three rules at first. Two were its own
    faults, fixed in `phonon.rs`: punctuation alone ("...", "?!", ",") came out as 1.1 to 3.4 s of
    quiet breath, since `ptts` passes it to the model, so text with no letter or digit is now
    silence; and the last piece went out though a stop came in the call that ended the stream. The
    third was the rule: a stop had to end the clause within 0.3 s, a guess, and Phonon took up to
    0.50 s (the call the stop finds waits for its decode, about 0.23 s for 16 frames, and dropping
    the stream joins `ptts`'s workers after one more). `ptts` cannot break into either, decision
    D101 accepts that wait, and playback pauses on barge-in whatever the voice's thread does, so
    the stop only frees the thread for the next clause. The limit is now 0.75 s, the measured
    worst and half again. `PAUSE_OFF` stays a tenth: Phonon's two longest pauses fell 1 and 74
    thousandths from the sentence ends (the closing "All good." takes more than its share), the
    same in five runs. The clause took 12 model calls for 8.0 s of sound, a pace of 17 characters
    a second.
  - **For the parts that follow.** The run starts the voice, gives `speak`, `cancel` and `resume`
    their commands, joins `ready`, `pump` and `fit` with listening's, drops `Speaking`, and then
    waits for the threads. `Speaking::fit` is told whether a turn is open or an event waits, and
    remembers for how long that was not so.
  - **Evidence.** `speaking::tests` (paused time, the thread played by hand),
    `speaking::tests::connection` (a real thread that hangs behind a whole connection, which goes on
    hearing the core for a minute) and `voice::tests`. Each rule above was broken on purpose and a
    test failed.
  - **Still to come.** The run that uses it, the first real voice, and remembering the last repair
    beyond the process (open question below). No sound has been heard from it yet.

- `wp4/s1-speech-asr-thread` (the recognizer's thread): `asr::Asr` runs one `decoder::Decoder`
  for every source on the thread `eileen-asr`, and `asr::Stream` is one source's
  `listen::Recognizer`, whose calls only put work into a queue or look at the last words. Crate
  private, on a scripted decoder until the real one lands; nothing starts it yet.
  - **What it does.** At most 8,192 items of all sources wait, the microphone's first. A pause is
    decoded to its end on a copy of the turn's state, which is skipped or given up when the speaker
    goes on. A turn that ends on settled words has its final at once; any other is told when it is
    there. A turn that finds the queue full, or that the decoder fails on, has no words, and no
    other turn is touched. A final whose receiver is dropped takes its turn's waiting windows with
    it, undecoded, and a dropped `Stream` takes its turn's state, also when the queue is full: a
    break is a mark of its own beside the queue, one number for each source, which the thread
    reads first. When a source's new `Stream` replaces the old one, only a window of a larger turn
    number opens a new turn, and what the old one sends or drops of its older turn touches nothing
    of the new one's: a turn of the old one that has no window frees nothing, even when the queue
    has no room for its end. `Asr::fit` says `Failing` after
    three such failures in a row or when the thread is gone, and `Stuck` while one call takes over
    30 s. A final that the end cuts short closes without an answer, never with empty words.
  - **How it ends.** `Asr::ended` stops the thread and is done when it and the decoder are gone.
    The part that joins the engines puts one limit of 1.5 s around this and the voice's end
    together. `Asr::start` takes a `synth::Stop`, the same kind a clause has: a decoder that hooks
    `RunOptions::terminate` on it is cut short, and one that does not is waited for.
  - **A replay.** The 5,625 windows of a full ring fit at once, in about 6 MB. The slow PC took
    0.47 s for a second of audio (voice-stack report, section 4), so ten seconds of speech have
    their words after 5 s. At worst the ring is all speech: a first turn of 120 s has its words
    after 57 s, the last word said is there after 85 s, and the thread has caught up with the live
    audio after 160 s. Once the pipe leaves a replay unread while a final is awaited (Smart Turn's
    decision below), at most one turn of it waits here. These times are for finals that are
    awaited: `listen.rs` today reads an awaited final once with `try_recv` and drops it, and such
    a turn is then not decoded at all, so a replay costs nothing and has no words until the outbox
    part waits for them.
  - **Evidence.** `asr::tests`, 32 tests on a real thread whose decoder stops before each run of
    its model until the test lets it go on. Nothing in them sleeps or waits for time. Each rule
    was broken once to see a test fail; one break goes unseen, because only the memory shows it:
    a settle's copy that is dropped after its words went out.
  - **For the parts that follow.** `lane` is in use, and its `dead_code` line is out. In `decoder`
    only `Flushed` keeps one, until the first real decoder answers with it. `Stream` says `current`
    when a settle's words cover every window, and never `stable`: the contract's "the recognizer
    will not change it" holds only for a final, since a speaker who goes on can change even the
    last settled word. Giving settled words a meaning of their own would be an amendment.
  - **Not measured.** The times above are arithmetic on the voice-stack report's figures. What the
    copy of a real state costs and what a settle costs beside Smart Turn on the slow PC wait for
    the real decoder.


- `wp4/s1-speech` (the join, 2026-12-24): `eileen-speech --pipe <name>` runs on the real engines,
  and `--stub <file>` on stand-ins for the models only, on the same threads and stages.
  - **The start** (`engines`, `engines::real`). Before anything loads, every listening and voice
    file is looked for in the data folder's `models`; a missing listening file stops the start
    with the whole list and the command that fetches it (`eileen-speech setup`). Then Silero
    (on the connection's thread, since its session is not `Send`), Smart Turn (`eileen-turn`),
    Nemotron (`eileen-asr`) and Phonon (`eileen-voice`) load one after another, each warmed up
    where it will run and its warm-up time logged. A load answers on a channel of one with its
    error as text, and each wait gets what is left of 100 s; past it the start fails naming the
    engine, under the core's 120 s. The watch thread `eileen-load` logs the engine that holds
    the start at 100 s also when Silero, on the main thread, is the slow one, and once Silero is
    back a start with no time left fails naming Silero, not the engine after it. A voice that is
    missing, fails or is late (the listening engines took the limit) is a warning and a process
    that listens without speaking; a late voice's thread goes on loading and is waited for at
    the end like the others.
  - **The stub** (`stub`). `Lines` is a `Decoder` on the recognizer's thread (a word every six
    windows, the whole line at the end of the turn, 95 percent sure) and `Tone` a `Synth` on the
    voice's thread (1,600 samples a character); a turn lost before its words were whole gives
    its line back. The stub's own stages are gone: the stub runs through `Speech`, `Speaking`,
    `Asr` and `Voice` as the real engines do.
  - **One `Stages`** (`stages::Speech`): audio to the listeners; `Speak`, `Cancel` and `Resume`
    to `Speaking`; `Check` is answered `Unavailable` and `Embed` logged; `fit` tells the voice
    the room is quiet only while no turn is open and no event waits.
  - **The end.** The connection drops `Speaking` first, so the voice's queue closes, and then
    the listening stages, which closes Smart Turn's. `engines::ended` stops the recognizer and
    joins its thread, Smart Turn's and the voice's within 1.5 s in all (ruling 2): the last two
    are a `lane::EngineThread` each, which says when its thread has ended. A start that gives
    up waits the same way (ruling 2, every way out): `engines::NotLoaded` carries the threads
    already started, a recognizer that failed or was late included (its `Starting::wait`, like
    Smart Turn's and the voice's, gives the thread back with the error), and `run` waits for
    them within 1.5 s before it says why. The runtime is built before any engine's thread
    starts, so a runtime that cannot be built leaves none behind. A late Nemotron's thread is
    now logged when it is left behind, and an `EngineThread` dropped without the wait logs a
    warning.
  - **Systems without ONNX Runtime** (D100, for example Linux on Arm) build the process, which
    says `--stub` is all that runs there. Nothing there loads the engines, so one crate-level
    `expect(dead_code)` under that system's `cfg` stands for all of them. CI builds no such
    system; it was checked by building the crate here with the ONNX Runtime `cfg` made false
    (clippy, `-D warnings`, lib, binary and tests).
  - **Kokoro is out** (D101): `kokoro.rs` and `phonemes.rs` held only their plan and are deleted;
    `models.toml` had no Kokoro rows. The temporary `dead_code` lines are out; two stay with a
    reason: `Clause::ids_max` (no voice runs over ids since D101) and `Stop::hook` (no engine has
    a run another thread can stop yet).
  - **Measured** (Mac, debug build, models warm in the page cache, 2026-12-24,
    `core::owner_pc`): the whole process up and its `Hello` sent 1.8 s after start; Phonon's
    "Open Chrome." (16 kHz WAV, never played) heard as "Open Chrome" at 74 percent; a two-second
    reply, its first sound 10 ms after `Speak`, written to a WAV file. Resident memory 1.31 GB
    after load and 1.33 GB after the reply: over the 1.25 GB BUILD.md gives the process, as the
    Mac counts it, where Nemotron alone reads 0.99 to 1.01 GB against about 0.74 GB on Windows.
    The test holds Windows and Linux to 1.25 GB and macOS to 1.46 GB, a guard, not a budget; the
    owner's PC has to measure it (a cold start too).
  - **Prior art.** `LiveKit` Agents at a1e3c415 (`livekit-agents/livekit/agents/ipc/supervised_proc.py`,
    `worker.py`, Apache-2.0): a child's prewarm answers its parent with an error string or none
    within `initialize_process_timeout` (10 s), else it is dumped and killed, and the time is
    logged. Pipecat at 3a1ca191 (`src/pipecat/pipeline/worker.py`, BSD-2-Clause): every
    processor's setup under one `setup_timeout_secs` of 20 s, then the `StartFrame` under another,
    each with an event but no name of the processor. Wyoming satellite at 7a3ba2bc
    (`wyoming_satellite/satellite.py`, MIT): each service is a task that connects and retries
    with no limit and no word that it is ready. Taken: an answer with the error as text, one
    limit for the whole start, the time in the log. Better here: the limit names the slow
    engine, loads go one at a time so the peak is never two, every missing file is named with
    the command that fetches it before anything loads, and a voice that fails costs the voice
    only. Ideas only; no code was copied.
  - **Evidence.** `stub::tests` and `engines::tests` (stub engines on their real threads, no
    sleeps), `process::without_the_stub_it_names_every_missing_model_and_the_command_that_fetches_them`,
    `core::the_speech_process_hears_and_speaks_for_the_core_that_started_it` (the stub through the
    real pipe), and `core::owner_pc::the_real_engines_hear_a_command_and_answer_it_with_sound`.
    After the review: `engines::tests::the_end_waits_for_smart_turn_s_thread_to_come_out_of_its_model`,
    and in `engines::tests::real` `a_voice_late_to_load_costs_only_speech`,
    `a_missing_voice_costs_only_speech` and
    `a_load_on_the_main_thread_that_took_the_whole_limit_is_named_late`. After the last check:
    `engines::tests::real::a_start_that_gives_up_waits_for_the_threads_it_started` (Smart Turn
    loaded and holding its session, then a recognizer that fails: the error waits for the
    session to close); it failed with the wait left out, and with the threads dropped.
    Each rule was broken once and a test failed, but these: telling the voice the room is always
    quiet goes unseen, since no test yet holds a repair back for an open turn through `Speech`;
    `engines::real::load` itself runs only with real models (`owner_pc`), so leaving out its call
    of the late check after Silero is unseen in CI; and the build of a system without ONNX
    Runtime is not in CI.
  - **Still to come.** Ruling 16 of the engines design (a replay waits for the slow engines while
    a question on a replayed frame is open): not built here, so a replayed pause still never ends
    a turn on Smart Turn's vote. (Done since: #1002 listed Nemotron's and Phonon's files in
    `models.toml`, so `setup` fetches all of them, and `wp4/one-model-list` made the engines read
    those rows alone.) `Stop::hook` is not tied to `RunOptions::terminate`. The process returns
    from `main` after an engine's thread is left behind; returning does not wait for that thread, so the process exits
    a turn on Smart Turn's vote. `setup` cannot fetch Nemotron and Phonon yet: their pins live in
    `nemotron.rs` and `phonon.rs` until the `models.toml` rows pass section 4.2's byte-for-byte
    comparison, so the missing-model message names a command that fetches only two of them.
    `Stop::hook` is not tied to `RunOptions::terminate`. The process returns from `main` after an
    engine's thread is left behind; returning does not wait for that thread, so the process exits
    while it is still in its model and the exit handlers run, which is what ruling 2 wanted to
    avoid. Its exit without exit handlers needs `process::exit`, which clippy forbids, so the
    ruling needs an amendment.

- `wp4/voice-render` (2026-12-24): `eileen-speech voice render TEXT` says a text in Eileen's voice
  into a WAV file (`--out`), out loud (`--play`) or both, by loading Phonon alone (`render`).
  `--voice` may be left out, and any name but `hadley` is refused, since no other voice is pinned.
  - **Playing** goes through macOS' own `afplay`, started by the supervisor as setup's `curl` is,
    because this crate may not use `eileen-audio` (BUILD.md section 3.1). Windows and Linux say
    that `--play` is not there yet, before anything loads.
  - **Prior art.** kyutai-labs/pocket-tts `pocket_tts/main.py` at 796abfa0 streams into its file
    and does not play. Here the sound is whole before a file is made, so a model that fails part
    way leaves none; at 25 to 40 times real time the wait is short.
  - **Windows** may not slow it down (`wp4/voice-render-qos`, 2026-12-25): it opts itself out of
    EcoQoS as it starts (BUILD.md section 2.1 rule 6). It keeps no log, so it says a refusal on
    stderr. `eileen-speech bench` has to do the same once it is built.
  - **Next.** Files carry no watermark; `voice.watermark_exports` waits for AudioSeal and for the settings.
- `wp4/one-model-list` (2026-12-24, on `wp4/s1-speech`): one list of model pins. `phonon` and
  `nemotron` each kept a `PINS` copy of the rows #1002 put in `models.toml`, and Phonon's had
  drifted: its config and tokenizer named `/resolve/` addresses, which Hugging Face sends on to an
  address with no host that setup refuses, where `models.toml` rightly names `/raw/` (the same
  bytes), and its weights and voice named one CDN host of the four. Both copies and their parsing
  are gone: each engine keeps the names of its rows (`FILES`) and reads them with
  `models::listed`, so what setup fetches is what the engine checks. Every check is the same
  (size, SHA-256, the file under the models folder), and so is every error.
  - **Tests.** `models::tests::the_engines_read_the_rows_of_this_list` failed before the change
    (`phonon-config`'s `/resolve/` address against the list's `/raw/` one) and passes after it; it
    also asks that every recognizer and voice row is one an engine reads.
    `phonon::tests::the_pins_are_models_toml_rows_under_the_models_folder` replaces the two tests
    that parsed Phonon's copy.
  - **Design.** The same way Silero and Smart Turn already took theirs (`models::listed` by a
    name constant in `models`), so all eight speech files and the two listening ones now come
    from one place. No outside project was read for this change: it removes a copy, and the
    rows themselves are #1002's.
- `wp4/speech-corpus-round-trip` (2026-12-25, on `wp0/speech-body-round-trip`): the
  `speech_frame` entry now meets the frames #260 suspected, and a PCM header in array form,
  which the reader took within their kind's limit but the writer could not write back. They are too big for the seed cap, so
  `it::fuzz_corpus::a_body_the_reader_takes_is_written_back_within_its_limit` builds them: an
  `Embedding` event of integer zeros, a command in serde's array form, and a PCM frame whose
  array header and samples fill `PCM_BODY_MAX`. Each must be refused with `BadLength` by the
  reader for its direction and pass the entry; a command object at `JSON_BODY_MAX` must read
  and be written back byte for byte. Against the codec before the fix the entry returned
  "a decoded speech frame did not encode" for the event.
- #1157 (`wp4/aec-arm64-music-onset`): the energy detector no longer takes echo AEC3 let
  through for a voice (#316). It learns the echo's gain from windows a converged AEC3 took 20 dB
  or more from, and counts a window as speech only if the microphone or the canceller's output
  stands 3 dB over the echo the reference explains. `ChunkReport` carries the reference's power
  for it. The music bed alone now runs on every architecture, and the arm64 `FIXME(#316)` test is
  gone.
  - **Tests.** `energy::tests::a_window_the_reference_explains_is_not_speech_however_little_the_canceller_took`
    failed before the change (the windows AEC3 took 2 dB from counted as speech, 4 dB over the
    thresholds) and passes after it; `the_echo_gain_falls_three_decibels_a_second_and_rises_one_decibel_a_window`
    and `the_echo_gain_is_learned_again_with_the_room` pin how the gain moves. With sonora 0.3.0,
    which loses the room at the same moment on `x86_64`, the music bed alone comes no closer than
    2.5 dB to an onset (it fired at -4.6 dB before), and every command test still fires in time;
    with 0.2.0 the closest approach is 11.7 dB, as before.
  - **Design.** WebRTC's residual echo detector (`residual_echo_detector.cc`, ported in sonora
    0.2.0 as `ResidualEchoDetector`) judges echo by the normalized covariance of the render's and
    the capture's power over 650 lags, smoothed over about 10 s: right for a call's statistics,
    too slow for a 96 ms onset. The detector keeps its idea, the capture's power against the
    render's at the echo's delay, but needs only two windows of lookback, since the canceller
    already lines the reference up with the microphone. A gain that rose at once let the first
    windows of a command over Eileen, which AEC3 took 22.8 dB from before it noticed the double
    talk, teach a gain as loud as the command and hold its onset back 350 ms; it rises 1 dB a
    window instead. Judging the microphone alone broke a command's run in a syllable gap where
    the output, a few samples behind, still carried it, so the louder of the two is judged.
- `wp4/aec-in-run`: echo cancellation runs in a run's capture path. What the speech process hears
  has what the speakers played taken out: against the system's loopback where `eileen run` has
  one (Windows and Linux), and against Eileen's own PCM, the render callback's buffers, where it
  has none (macOS, BUILD.md section 2.8 and docs/MACOS.md section 3). The canceller runs where it
  hears and speaks; a component with a microphone and no speakers, as most of this crate's
  tests, passes its frames as before. `eileen run`'s first line says what is taken out
  (`sound::heard_line`): with a loopback, her voice and whatever the computer plays; without one,
  her voice, and it still suggests headphones while music or a video plays. The new `echo`
  module: a `Tap` in the render (or loopback) callback converts each buffer to 16 kHz mono and
  queues it with its time; a `Line` on the reader's side places those samples on a 16 kHz
  timeline by their stamps; `Echo` sits between the ring's handoff and its store, cuts each frame
  into 10 ms chunks, runs `EchoCanceller` against the lines at the same time, and puts the frame
  back with its number, time and capture flags. Logic about 330 lines.
  - **Tests.** `echo::tests`: `her_reply_heard_by_the_microphone_is_taken_out_past_the_erle_floor`
    (her reply as the microphone hears it 30 ms later at -10 dB, with that reply as the reference:
    ERLE past 20 dB from 4 s, the playback flag on each frame she sounds in),
    `a_voice_over_her_reply_keeps_its_energy` (a command over her reply keeps -6 to +1 dB of its
    energy), `every_frame_comes_out_in_order_with_its_number_and_time_at_most_one_frame_late`,
    `a_frame_after_a_gap_completes_the_one_before_it`,
    `a_reference_is_placed_by_its_time_and_silence_fills_where_none_came`,
    `stamps_within_5_ms_run_on_and_further_ones_move_the_line`, `a_tap_allocates_nothing`,
    `a_running_loopback_is_the_reference_and_her_pcm_once_it_stops` and
    `a_tap_that_falls_behind_counts_what_it_lost`; in `eileen-cli`,
    `sound::tests::the_loopback_goes_with_the_real_microphone_alone_and_the_first_line_says_what_it_takes_out`.
  - **Prior art, read in the code.** `PulseAudio`'s echo canceller
    (`src/modules/echo-cancel/module-echo-cancel.c`, commit `5ec2aec56abe`): the playback and
    the capture each go into a queue, and `do_push` takes a block of each in step, with silence
    when playback has run dry; `calc_diff` works out from the two latencies how far apart they
    are, and `apply_diff_time` drops samples from one side to line them up, but only at a resync
    (after a playback underrun, or past a 5 ms tolerance with drift compensation). `PipeWire`'s
    (`src/modules/module-echo-cancel.c`, commit `318141257335`): ring buffers for the record and
    the play side, a second "delayed" play ring a fixed delay behind, and the play side's
    excess over what was recorded this cycle dropped as too old. Zed
    (`crates/audio/src/audio_pipeline.rs` and `audio_pipeline/echo_canceller.rs`, commit
    `51241d4560e9`): WebRTC's APM behind a mutex, `process_reverse_stream` in the output path
    and `process_stream` in the input callback, lined up by nothing but the order the two
    threads call in, and AEC3's delay estimate for the rest.
  - **Taken.** A queue from each reference into the canceller with silence where none came
    (`PulseAudio`, `PipeWire`), and `PulseAudio`'s 5 ms tolerance before a timeline takes a stamp
    again. AEC3's own delay estimate for the acoustic delay, as all three leave to WebRTC.
  - **Better here.** Every 10 ms of reference is placed by its device stamp on a timeline, and the
    canceller asks for the reference of the microphone chunk's own time, so a reader that runs
    late (a write waited 2 s) or a render thread that runs early pairs nothing wrongly; Zed's
    call order pairs whatever came last, and `PulseAudio` lines the two up only at a resync.
    Each side keeps its own sample count between stamps, so a late wakeup moves nothing, and a
    stamp further off than 5 ms moves the timeline at once, not only after an underrun. No lock
    is shared with an audio thread (Zed's mutex sits in both callbacks); the callbacks only
    convert and queue, allocating nothing, and AEC3, which allocates, runs on the reader. The
    loopback stops while she is muted, so it records nothing then; her own PCM goes on being
    queued, and each second with no microphone frame throws it away uncounted.
  - **Costs and limits.** A frame is 512 samples and a chunk 160, so four frames in five wait
    32 ms for the next frame's first samples before they leave: about 26 ms more from a word to
    the speech process on average, which barge-in's 150 ms budget (acceptance 2) must now carry,
    and the 14 ms that the canceller itself takes.
    Carrying 10 ms chunks through the handoff instead of frames would remove it, at the cost of
    changing the ring's capture side and its loom models; left for a later part. Noise
    suppression and the high-pass filter run on every frame of a run that hears and speaks, a
    test's recording included, as section 2.2 step 1 asks, so a recording's DC or steady tone
    reaches the speech process changed. Not verified: the Windows and Linux lines (the loopback in
    `sound::devices`), which this Mac cannot compile, and any real device: the lag of the
    loopback behind her PCM (acceptance 2) and the ERLE on open speakers are measured on the
    owner's PC, not here. Left: the energy fallback while no speech connection is up; the
    loopback on macOS (a Core Audio tap, which needs System Audio Recording); the HUD notice
    and the first-run calibration's echo figures.
  - **Review answered (2026-12-25).** Four findings of the review of #1288. (1) While capture
    is stopped nothing read her line, so the queue filled, `channel.full` was logged every second
    of a mute, and the first reference after it was lost: `Echo::take_counts` now throws the
    lines' queues away, uncounted, when no frame came since the last look (a mute, a failed or
    refused microphone). (2) A loopback buffer that came after its microphone chunk was read was
    dropped (at 30 ms late, ERLE 18.9 dB and the reference fell back to her PCM): a chunk now
    waits until the loopback's line holds its end, or until the microphone has run
    `echo::LOOPBACK_WAIT` (one frame, 32 ms, a guess to be measured on the PC) past it. At most
    one frame more wait in `Echo`. (3) `QUEUE_PIECES` held 5.12 s only for 480-frame buffers
    (2.7 s for Core Audio's 512): the tap now packs every piece full across buffers, breaking
    only where the stamps jump past the 5 ms tolerance, so the queue holds 5.12 s whatever the
    buffer size. (5) A loopback that does not start is said once at warn under `sound.device`
    with headphones (`device = "loopback"`), and so is echo cancellation that does not start
    (`device = "speakers"`, a format the tap cannot convert: no test reaches it, since every
    rate playback takes the tap takes too). Tests:
    `echo::tests::while_no_frame_comes_her_reference_is_thrown_away_uncounted_and_found_after`,
    `capture::tests::a_muted_run_logs_no_full_reference_queue`,
    `echo::tests::a_late_loopback_is_waited_for_and_stays_the_reference` (10, 20 and 30 ms
    late: ERLE past 20 dB, the loopback the reference),
    `echo::tests::a_loopback_that_gives_nothing_holds_a_frame_one_frame_at_most`,
    `echo::tests::four_seconds_of_512_frame_buffers_fit_the_queue` and
    `capture::tests::a_loopback_that_does_not_start_says_once_to_wear_headphones`. The real
    loopback's lag still has to be measured on the PC before `LOOPBACK_WAIT` is trusted.
  - **On main with main's newest devices (2026-12-26).** The work of #1288 on top of the Linux and
    macOS devices that changed since. A Linux trial of it on virtual devices, written up in #1288,
    heard none of the 6 or 7 turns a run that main took from her own echo, and every request; what
    it found:
    - A device that opens and then fails at once reports it later, on its stream, and the warning
      to wear headphones looked only at the start. `capture` now reads the loopback's health at
      each look and says the same once
      (`capture::tests::a_loopback_that_fails_once_started_says_once_to_wear_headphones`).
    - Turns seemed to end later. Measured with Smart Turn alone on 154 whole requests in 14 macOS
      voices: at -50 dBFS of room noise 87.7 percent end at the first look (200 ms of silence)
      with no filter and with the high-pass filter, 85.7 with low noise suppression and 81.8 with
      the moderate one used here; at -65 dBFS 77.9, 80.5, 77.3 and 77.3. So the filters move a few
      turns in a hundred to a later look, and the trial's larger difference is not from them alone.
      Section 2.2 asks for noise suppression, so it stays until a measurement in a real room says
      otherwise.
    - Buffers that come unevenly (`PulseAudio`, or `PipeWire` with every processor busy) move the
      timelines at each stamp further off than 5 ms, and the echo was only 16 to 23 dB down
      instead of 50. Left: a line that follows the stamps' trend and not each of them.
    - On `PulseAudio` the loopback stays on the old speakers when the default changes, as
      `pulse.rs` says. Left.
  - **A second review (2026-12-26)** found no severe bug. What it found, each fixed with a test
    that fails without its fix:
    - Headphones. With no echo to learn from, AEC3 takes the reference for one as loud as itself
      until its "transparent mode" finds that there is none. sonora's default detector had not
      found it after 10 s of her voice, and cut a command spoken over her reply by 10 to 60 dB for
      tenths of a second at a time. Its other detector, WebRTC's hidden Markov model, finds it
      after 2 to 3 s, and then all of the command comes through. The two cancel the same within
      1 dB in a room with 150 ms of echoes and speakers that distort; only where a badly distorted
      echo is also 26 dB down does the model leave 1 to 4 dB more of it
      (`echo::tests::with_headphones_a_voice_over_her_reply_comes_through_whole`).
    - The last samples of a render buffer stay in the tap until the next one, and a microphone
      with little delay reached them first: up to 8 ms of silence in her reference a few times a
      second, in about a third of runs by a model of the timing. A chunk now waits for them as it
      does for the loopback's
      (`echo::tests::a_frame_that_ends_in_what_the_tap_still_holds_waits_for_it`).
    - A look after a write that blocked threw away the reference of frames still waiting
      (`capture::tests::a_look_keeps_the_reference_of_frames_that_still_wait`), and a chunk that
      ended with its frame could flag the next one
      (`echo::tests::a_chunk_that_ends_with_its_frame_flags_no_other`).
    - Nothing held the wiring: with the taps taken out of both callbacks every test passed.
      `tests/it/open_speakers.rs` runs the whole component in a `RoomMixer`: her voice, and with a
      loopback a video, are more than 20 dB down in what the speech process reads.
  - **A voice over hers with headphones (2026-12-26).** A rehearsal with real models: the user
    paused after "Eileen, can you tell me", she began her first answer, and the rest of the
    question, said over it, reached the recognizer as "There is" or not at all. The model above
    needs 2 to 3 s of her voice to find that there is no echo, and a first exchange is over by
    then. Recordings showed more: AEC3's delay estimate takes two voices at once for an echo in
    about one overlap in four, at any time in a run, and then starts over and muffles the user
    for the next seconds. sonora offers no setting for either. Now `aec::likeness` compares the
    microphone's wave with the reference's by itself, and a sound that is loud and unlike it goes
    on without AEC3, whose pipeline runs on beside it.
    - Measured with two stretches of her recorded voice and four recorded requests, begun from
      0.5 s before to 6 s after her first word, over headphones: of 900 tenths of a second of
      request, 401 lost more than 10 dB before and 17 do now, 13 of them in the first 0.6 s of a
      request that began with her first word. In the rehearsal the rest of the question is heard
      and answered.
    - On open speakers, through a small speaker that plays nothing under 20, 200, 600 or 1500 Hz
      and a room with seven reflections, 0 to 30 dB down, 20 to 200 ms late, and with a room's
      noise at -62, -50 and -45 dBFS, her echo never passed AEC3 by for more than 50 ms in 360 runs
      of 10 s. In a harder set, 144 runs with a reverberant tail as loud as the direct sound or louder, an
      echo 14 to 18 dB down and noise at -50 and -45 dBFS, some passed in 4: 1.4 s in all, each in
      the loudest noise.
    - A review of the first version, by someone who had not written it, found what those sets had
      missed. One look without an echo ruled it out at the start of a run (19 of the 144 runs, and
      7.8 s): it takes three now. Under a reference too quiet to compare, a voice once found went
      on for ever, echo and all: it ends now. A click, a hum or a fan before her first word
      counted as somebody talking: now it takes 50 ms as loud as speech after noise suppression.
      And the pipeline without AEC3 is 8 ms faster than the one with it, so each switch skipped or
      repeated that much: its sound waits now. The microphone is compared after noise suppression,
      which hides fewer echoes than its raw sound (4 of the 144 runs, not 10).
    - A second review found that two real voices at once, alike by chance for one syllable, handed
      the user back to AEC3 for 1.7 to 3.9 s: the looks share two thirds of their sound, so one
      syllable fills three of them. Three unsure looks now count only until three without an echo,
      and one that finds the echo where the room's was before counts in full: chance does not
      choose that lag.
      In 256 runs of 20 s with her voice and four requests over it, 23 such finds last 0.3 s in the
      median and 0.8 s at most, and cost 8 tenths of a second of request, not 41. It also found
      that looks without an echo did not have to come in a row, and that AEC3's pipeline still gave
      14 ms from before a bypass when it came back.
    - Weighed and not taken. LiveKit Agents 1.9.7 (`voice/agent_session.py`) ignores every
      interruption for the first 3 s its agent speaks (`aec_warmup_duration`), which loses the
      words here. Letting AEC3 hear 3 s of noise without echo before the first chunk makes it
      start as with headphones, and with it 15 of 64 overlaps still lost words and a speaker in
      a room let her first word through. The quietest moments of the microphone bound the echo
      from above, but a small speaker is quiet in some of her words. The name of the output
      device tells wired headphones from speakers, and not a headset from a speaker on Bluetooth.
    - Left: a request that begins within the first half second of the first answer of a run may lose
      its first 0.6 s. After a change from speakers to headphones a voice over hers is muffled
      for 1.4 to 1.8 s more, once (3.1 s in one run of eight). After one to speakers up to 0.4 s
      of her echo passes, and AEC3 needs as long again to learn it. A voice more than 20 dB
      under her loudest words is left to AEC3, which muffles a good part of it over headphones:
      a microphone that quiet needs its level raised. On open speakers, a user who talks over a
      faint echo for more than a second can rule it out for a moment: in 7 of 128 runs with an
      echo 10 to 18 dB down, 0.5 s of it in all came through in the pauses between their words,
      at about -39 dBFS.

- `wp4/clause-pauses` (2026-12-26): the clauses of a reply follow each other like speech (`edges`).
  The owner heard the sentences "broken up" in the first live run.
  - **What was wrong.** Phonon reads each clause as a text of its own, with 0.07 to 0.19 s of quiet
    before the words and 0.43 to 0.85 s after them (39 clauses in Hadley's voice, quiet being
    samples of at most 32). One reply of six clauses had 644, 647, 720, 771 and 611 ms between
    them. The same voice, given a reply in one text, leaves 140 to 183 ms at a comma and 246 to
    345 ms between sentences.
  - **Now.** `edges::Edges`, between the engine and the clause's channel, keeps 30 ms of quiet
    before the first sound and as much after the last as the clause's mark asks for: 300 ms to the
    next clause's sound after a sentence, 160 ms after a comma, 200 ms after anything else. That
    holds for every engine. Quiet inside a clause stays as the voice made it, up to a second.
  - **What it costs.** The quiet before a clause also covered for a slow PC: its first piece was
    70 ms, and the next takes two frames more. So the first run waits until it has 120 ms, up to
    four frames more of the model's, and playback keeps up as long as the voice takes under 0.37 s
    for a second of sound (0.44 s before). On the Mac it takes 0.044 s on two threads, so the wait
    is under 15 ms, and her first word is heard about 0.1 s sooner than before all the same.
  - **Read.** `RealtimeTTS` 0.8.10 (MIT), `engines/base_engine.py` and `text_to_stream.py`: it trims
    each sentence's quiet at both ends, in windows, with a fade, and adds silence by the last mark
    when asked to. Pipecat 1.19.0 (BSD-2-Clause) and `LiveKit` Agents 1.9.7 (Apache-2.0) leave the
    engine's quiet as it is; `LiveKit`'s `SentenceStreamPacer` joins the sentences that wait, up to
    300 characters, for a better melody.
  - **Better.** The trim works on a stream and holds back quiet alone, never a word, and the pause
    follows from what the voice itself does in one text.
  - **Tests.** `edges::tests::*`,
    `voice::tests::the_quiet_around_a_clause_is_cut_and_a_quiet_run_is_not_sent`, and with the real
    voice `phonon::tests::owner_pc::the_clauses_of_a_reply_follow_each_other_like_speech`, which
    finds 300, 160, 300 and 300 ms.
  - **Left.** Where a reply is cut is the core's (`clauses::pause`): the first clause ends after
    three to six words, often inside a sentence, and the voice lets its tone fall there. The next
    change takes that up. Joining the clauses that wait into one text, as `LiveKit` does, would
    carry the melody over sentences too, but one `ClauseReady` a clause is how the core knows what
    was heard.

- The judge of unnamed speech has its place in the speech process (`wp4/judge`, BUILD.md section
  2.8, "Speech without the name", decision D113); its model comes in a change of its own.
  - **What it does.** `judge` runs the model on a thread of its own and answers the core's
    `SpeechCmd::Judge` with `VoiceEvent::Judged`. It loads after every other engine, runs twice to
    warm up and then says `JudgeState::Ready`; nothing waits for it. One that does not load, panics
    or fails three times in a row is said to be `NotLoaded`, and the name is needed again. A single
    failure is a not sure.
  - **Only the newest question counts.** The core asks about older words again together with newer
    ones, so one place for a question and one for an answer are enough, and nothing queues.
  - **Until there is a model** the real engines have no judge and say nothing of one. A script for
    `--stub-speech` can give a line the judge's answer, `@no`, `@unsure` or `@yes` in front, which is
    not heard. So the whole of it runs without a model: the thread, the pipe, the core's hold and
    the brain.
  - **Read.** `LiveKit` Agents (Apache-2.0), `livekit-plugins-turn-detector`'s `base.py` and
    `livekit-agents`' `voice/audio_recognition.py`: a small ONNX model of text in a process of its
    own reads the last six messages at the end of a turn. A run may take 3 s, and one that fails is
    logged and the turn goes on without it.
  - **Taken.** A place of its own, the lines before, and that a failure never holds words back.
  - **Better.** The core stops waiting after 0.6 s. A newer question takes the place of one that
    waits. After three failures nobody asks any more, and the user can be told why the name is
    needed.
  - **Tests.** `judge::tests::*`,
    `stub::tests::a_line_s_mark_is_what_the_judge_says_and_is_not_heard`,
    `stub::tests::a_file_without_a_mark_has_no_judge`, and in the real programs `eileen-cli`'s
    `run::e2e::words_without_her_name_go_to_the_brain_only_when_the_judge_lets_them`.

## Surprises

- sherpa-onnx 1.13.8 cannot serve `VoiceActivity`. Its Rust `VoiceActivityDetector` says only
  whether speech is going on, after its own minimum speech and silence, and queues segments; the
  score exists in its C++ `Compute`, which neither the C nor the Rust interface offers. The
  listening part's two thresholds and `BargeInWindow.prob_pct` need the score, so the engine runs
  the same model file through `ort`, which `amend/silero-through-ort` writes into BUILD.md.
- `ort` turns ONNX Runtime's Windows telemetry on by default. `onnx::library::start` turns it off
  as it makes the process's one environment (`onnx::library::tests` holds that line). One event,
  that a process started, comes before anything can turn it off. ONNX Runtime from 1.31 on is said
  to report from macOS and Linux as well
  ([headroom](https://github.com/headroomlabs-ai/headroom/blob/33b1fbfd908631b030f1267ac5aa5b04977f6bd5/crates/headroom-core/src/transforms/magika_detector.rs)),
  so whoever moves the pin past it has to look first.
- `ort` 2.0.0-rc.13 takes a library that did not open for open: its own `OnceLock` marks a failed
  try as done, and the next call reads memory nobody wrote. Of eight threads that asked for a file
  that was no ONNX Runtime, the first got the error and seven panicked inside `ort`, until
  `onnx::library::start` asked it only once. Cap met the same in `ort`'s DirectML part, where it
  ended the process. The code was replaced after rc.13.

- The `speech_frame` target found a `Hello` that reads but cannot be written (#227). Serde accepts
  a one-element JSON array as the body. With 245 ASCII bytes in the token the array takes
  249 bytes, but the object the encoder writes takes 257, one over `HELLO_BODY_MAX`.
  `it::fuzz_corpus::the_reader_refuses_an_array_hello_the_writer_could_not_write_back` pins
  the minimised input and both token lengths, 244 and 245 bytes. Since #259 the reader takes a
  `Hello` only as an object, so it refuses both arrays and the target finds nothing to write.

- `assert_no_alloc`, the observability report's reference design, is BSD-1-Clause, which
  `deny.toml`'s allow list lacks, and the allocator the report proposed writing instead needs the
  unsafe code `eileen-audio` forbids. `allocation-counter` 0.8.1 (MIT/Apache-2.0) does the same
  job with no license exception (D82).
- A dev-dependency that declares its own `#[global_allocator]` reaches only the test binaries whose
  code names it: rustc links a crate passed with `--extern` only when code uses it. So the check
  cannot run in product debug builds without a feature in `eileen.exe`; D82 checks the real
  callbacks in an `owner_pc::` device test instead.

- rtrb's newest release, 0.4.1, came out on 2026-10-25, inside the 14-day cooling-off period
  when the ring took the crate, so the lock holds 0.4.0, the release section 4.1 named.
- No CI lane builds with `--cfg loom` yet (section 4.6 plans one for pull requests that change
  `eileen-audio`), so the ring's loom tests are written to run once on a real thread in every
  other build: CI compiles and runs their bodies, and the loom exploration runs where the flag is
  set.

- realfft's newest release, 3.5.1, came out on 2026-10-26, inside the cooling-off period, so the
  lock holds 3.5.0, the release section 4.1 names.

- sonora 0.2.0 allocates and frees as it runs AEC3, converged too: about 33 allocations and
  13 KiB a chunk on average on Windows CI (`allocation_counter::measure` in `aec::tests`, over
  converged chunks against the loopback, own PCM and in the bypass), at most 6 KiB live at
  once. So the echo canceller cannot run inside the capture
  callback, which allocates nothing (D82). The callbacks hand their 16 kHz chunks (microphone,
  loopback, own PCM) on, and the component part runs the canceller beside the ring's reader,
  numbering frames after it; the ring's `CaptureWriter` then takes cancelled audio from that
  side rather than from the callback.
- With a -45 dBFS minimum, the energy detector fired on a syllable peak of Eileen's echo 4.2 s
  into a run, at -45 to -40 dBFS for three windows, so the minimum is -40 dBFS, still under a
  voice near the PC. It also fired 2.2 s into Eileen over music, where AEC3 had not converged:
  -26 to -27.5 dBFS at the microphone, -31 to -33.5 dBFS after the canceller. No threshold
  meant for a voice tells that apart, and the fallback runs mostly while the core starts and the
  speech process loads its models, when AEC3 is fresh, so the canceller reports when it is
  still learning the room (until 3 s of sounding reference since it started or since its
  reference changed between the loopback and her PCM), and the detector counts no speech then.
  The false-onset bar is counted from a fresh canceller's first chunk. The cost: while the
  fallback runs and AEC3 learns, a command over sound the PC plays is not heard as barge-in;
  over silence it is, since AEC3 is bypassed there.
- Once the music bed looped every 47 s instead of every 60 s, the ten minutes over it showed one
  more event on Windows CI only (the test audio then came from the platform's `sin` and `exp`,
  so the two runners heard slightly different signals; it is now made from IEEE 754's exactly
  rounded operations alone, a Taylor series for the sine, just-intonation ratios for the scale
  and a per-sample multiplier for the decay, the same bits everywhere): 78.7 s in, AEC3 took only 5.8 to 15 dB off
  for about 200 ms (-22 to -25 dBFS at the microphone, -30 to -40 dBFS after it), and the
  detector fired twice. Two changes answer it. The speakers' mix of Eileen and a bed peaked at
  0.99 of full scale, hotter than a device's mix gets, so the test voices and beds are 6 dB
  quieter (Eileen at -26 dBFS) and the bed tests assert the mix never reaches full scale. And
  the detector counts a window as speech only if the canceller took at most 6 dB from it while
  AEC3 ran, which leaves neither event a run of three windows and which a voice over the echo
  passes. Applied with AEC3 bypassed too, the test held back a command spoken into a silent
  room by 400 ms, as noise suppression took more than 6 dB from its first syllables.

- With the loopback two chunks behind her stream, a handover to her PCM moves AEC3's reference
  20 ms, and AEC3 has to find the new delay: from 500 ms after the switch until it had heard
  3 s of her PCM, the ERLE was 14.9 dB when the loopback stopped and 11.3 dB when it fell
  silent under her voice, under the 20 dB floor, and 61.3 to 62.6 dB after. So a change of
  reference restarts the learning time, in which the fallback counts no speech, and the tests
  hold the floor from its end. Holding her PCM back by the loopback's lag would shorten the
  relearning, but the lag is the endpoint's; that is for the component part to measure on the
  owner's PC.
- The margins each room test had in CI run 41395786735, the same on both runners to 0.01 dB
  but where noted, since the test audio is now the same bits everywhere and only sonora's
  SIMD kernels, chosen by the runner's CPU, can differ. ERLE (floor 20 dB): 32.1 dB for Eileen
  against the loopback over 3 to 12 s, 44.0 (Windows) and 44.1 (Linux) for the music bed,
  61.5 for the video bed, 58.4 against her own PCM, 59.3 in the first second after an idle
  spell, 60.8 after a NaN, and under a command without it 32.0 over Eileen, 48.3 over her and
  the music, 70.0 over her and the video. A command keeps -2.70 dB alone (bound -3 dB, the
  tightest margin), and -0.50, -0.85 and -1.24 dB over Eileen, with the music and with the
  video (bound -6 dB); its onset comes 120, 150, 180 and 210 ms after it starts (bound
  250 ms). The detector's closest approach to a false onset (over every three windows in a
  row, the most any fell short of speech, then the least of that) was 2.6 dB in the music run
  from 450 s, 26.1 to 42.7 dB in the other music runs, 42.5 to 53.2 dB in the video runs,
  11.8 (Windows) and 11.7 dB (Linux) for the music bed alone and 49.7 dB for the video bed
  alone. AEC3 learned the room at chunk 431 of Eileen over the loopback. A runner whose
  arithmetic moved AEC3 would show first in the command alone and the music run from 450 s.
- Each 153 s bed run took 5.3 to 5.9 s on Windows CI and 2.1 to 5.2 s on Linux, inside the
  default profile's 10 s slow mark.
- `AudioConfig` was a unit struct, which `eileen-cli`'s wiring named as a value. Giving it its
  first field changed that one call to `AudioConfig::default()`, a line in WP2's crate.

- cpal 0.18.2 goes on with a stream after it reports a new default device, waits for buffers
  without a limit, and joins its audio thread when a stream drops, also without one. So a stream is
  closed and opened again on any report but an `Xrun`, its buffers are counted and watched, and
  every cpal call is made on a thread the component never waits for unbounded.
- cpal 0.18.2 says in a comment that such a stream stays on the old device. That is wrong, and cpal
  has taken it back (issue 1339, pull request 1350): Microsoft's "Automatic Stream Routing" has
  streams opened the way cpal opens the default devices move to a new default by themselves, from
  Windows 10 1607. So opening one again on a change is a second move, about 50 ms by that issue's
  measure. It stays for now: it is safe either way, it takes the new device's own format, and
  nothing says that a loopback moves. If the owner's PC shows all three streams moving, a change
  could only count the new device. The next cpal release reports a new default as `DeviceChanged`,
  which `wasapi::report` takes already; `StreamInvalidated` then means a failure and should map to
  `Failed`.
- cpal 0.18.2 passes on a capture driver's timestamps without a look at the flag that marks them
  bad, and Chromium guards against a first stamp over 500 ms out (crbug 1439283). Stamps that stand
  still would send speech from before a restart of the speech process out as live, so the devices'
  buffers are stamped on Eileen's own clock as they come, a captured one less its own length.
- cpal 0.18.2 reports an `Xrun` at every start of a loopback, though nothing was lost (issue 1433),
  so a count of them would mislead; none is kept.
- A shared, event-driven stream that asks for no queue length gets the shortest there is, and one
  that asks for a shorter one gets the same (Microsoft's `IAudioClient::Initialize`). On capture a
  longer queue adds no delay, since only what waits in it does, and Chromium asks for 100 ms after
  glitches with the shortest, about 22 ms. So the speakers ask for none, and the microphone and the
  loopback for 100 ms.
- cpal's `default_input_config` and `default_output_config` activate the endpoint with no timeout,
  and its set-up has `expect` calls that a failing driver could reach. The device thread takes a
  panic there as a failed open.
- cpal raises its audio threads' priority only with its `realtime` feature, which brings another
  dependency. Joining MMCSS from the first callback needs neither.
- The false onset over the music bed alone on arm64 (#316) was not the NEON kernels. sonora
  0.2.0's NEON matched filter performs the operations of WebRTC's `MatchedFilterCore_NEON`, and
  AEC3's delay estimate is the same on both architectures, chunk for chunk. At 17.5 s a chord
  change meets the hi-hat's burst; the linear filters' error then reaches 1.3 to 2.3 times the
  capture's energy while AEC3 still counts the linear estimate usable, and the suppressor opens
  the bins of the chords' fundamentals (250, 375 and 500 Hz) to gains of 0.6 to 0.8 for about
  1.4 s, so the output tracks the microphone 1.5 to 2 dB under it. Floating-point order decides
  whether a run tips over: 0.2.0 on `x86_64` does not, 0.2.0 on arm64 and 0.3.0 on `x86_64` do.
  Moving to 0.3.0 is no fix, though it stops allocating per chunk, which
  `aec::tests::a_chunk_allocates_so_the_canceller_stays_out_of_the_callbacks` will show.

## Decisions

- Phonon 31M is the voice, run by `ptts` 0.8.2 (decision D101, `amend/phonon-voice`,
  2026-12-23). Phonemes are paused: #735 (`wp4/s1-speech-phonemes`) waits, and `phonemes.rs`
  and `kokoro.rs` hold their plan only until a part takes them out. Where an entry below or a
  brief names Kokoro as the engine behind `Synth`, read the voice. What was read for it: the
  `ptts` repository, `gradium-ai/xn-ptts` at commit `3b4ddd9` (`ptts/Cargo.toml`), and the 0.8.2
  crate (`src/checkpoint.rs`, `src/loader.rs`, `src/hub.rs`, `src/preprocess.rs`, `src/lib.rs`,
  `src/synth.rs`), with `xn` 0.2.15's `src/threadpool.rs`; what it gives Eileen that the ONNX
  export would not is in D101. For the voice's part: build the `Synth` with
  `Normalize::for_lang(Lang::En)` and call no `normalize_text` beside it; start the `xn` pool once
  with `start_pool_with`, never `set_num_threads`; time each thread count in a process of its own;
  hold `xn` at 0.2.15 in the lock until 2026-12-28; and measure how long a cancel waits for
  `ptts`'s two threads to join.
- D81: the audio component owns every frame of the speech pipe, WP2 the transport, and the core
  the speech process's life.
- D82: the callbacks' code runs inside `allocation_counter::measure` in tests, which assert an
  all-zero `AllocationInfo`, and an `owner_pc::` device test does the same on the real callbacks,
  passing the counts out through atomics. Product builds carry no check. `deny.toml` lets only
  `eileen-audio` take the crate, and check 15 keeps it under `[dev-dependencies]` once WP0's
  phase B builds it; until then the `bans` entry holds it to `eileen-audio`, whose manifest WP4
  owns.
- The speech connection: the transport supplies two std-only byte traits and `eileen-audio`
  wraps them in `SpeechConnection`, whose halves add the deadlines with tokio's timer. So every
  transport gets the same deadlines, the bytes go straight from the ring to the pipe with no pump
  task between them, and the trait never names a tokio type. A read must be cancel safe, so a
  read that misses its deadline loses nothing; a write that fails can leave half a frame, so the
  writer then refuses every write until the connection goes back.
- Playback's events reach the core by polling (part 9): the render callback may not block or
  allocate, so it cannot wake the component. The component takes them on its 10 ms pump while
  capture runs, and with capture off while playback has had something to do (audio queued, an
  event, a frame or a command) within the last 200 ms, which is longer than any endpoint's
  callback period; the once-a-second report takes any later one. A muted, silent component still
  wakes once a second, and a reply heard while muted reaches the core within a pump.
- PCM with no playback, or for an utterance that takes no more audio, is dropped and logged at
  debug (part 9): synthesis runs ahead of playback, so clauses of a stopped reply are ordinary.
- A sink that was given and did not start reports `Stalled` at each utterance's first PCM and
  answers each `Stop` with `Stopped` at the first sample, as the player reports an utterance
  stopped before its audio (part 9, from review): the core has no speaking watchdog, so without
  them every synthesized reply would hold the floor until a barge-in or a mute, and #151's core
  fix waits for `Stopped`. With no sink given (`playback: None`, as the stub runs) nothing is
  reported; whether it should be is the open question in #183. A device lost mid-reply is the
  device part's to report.
- The five playback commands never wait on the pipe (part 9, from review): while a write or a
  closing connection's last read waits, `Duck`, `Unduck`, `Pause`, `Resume` and `Stop` go to the
  player as they arrive, as a mute stops capture, since each is an atomic store or a bounded queue
  operation. Without playback running they are parked like any other effect, and the loop answers
  them.
- A `Drained` is held while a clause the core has the `ClauseReady` of has not all its PCM (part
  9, from review): the player's filter of a stale `Drained` sees only queued audio, so a
  `ClauseReady` that came first, or PCM split across reads, would let a dry spell from before the
  clause reach the core after its `ClauseReady` and end a closed reply with that clause unplayed.
  Once the clause's samples have come the held `Drained` is dropped, since the renderer reports
  the next dry spell, unless no audio was queued since. A later live utterance's audio or
  `ClauseReady`, a refusal of the clause's PCM and a closed connection end the wait and pass it
  on, and a `ClauseReady` of an utterance that takes no more audio is ignored (from the review of
  2026-12-20); a `Stop` drops it, since
  the renderer then reports `Stopped`, which ends the utterance in the core, and a `Drained`
  before that `Stopped` could only confuse the stopped utterance's accounting #151 adds.
- `SpeechTransport::accept` takes a deadline, as rule 7 asks of every wait on another process,
  and returns `AcceptError::TimedOut` when it passes, with the transport still usable. The core's
  120 s load deadline lives in another process's state machine, so it cannot stand in for one at
  this layer; the component loops on the timeout and reports there that speech is still not
  connected.
- The capture and render callbacks receive `CaptureInfo { captured_at }` and
  `RenderInfo { plays_at }` from the source's or sink's own clock, as cpal's callback infos do.
  The replayed flag (D81) and playback accounting need those times, and a callback that read a
  clock itself would read the real one on the audio thread, which no test can pace. A test source
  derives them from its sample position, so WP4 acceptance 15 runs in virtual time.
- The ring's break flag follows from the numbers: a frame carries it when its `seq` is not one
  more than the frame written before it on the connection, or, first on a connection, than the
  newest confirmed frame. A frame lost at the full handoff, one dropped from the full store before
  it was written and one written to a connection that ended before confirming it all show as such
  a gap, so one rule covers them. A mute skips no number, so it sets the flag on the next frame by
  hand.
- A confirmation never reaches past the newest frame written on the connection: the speech
  process can only have read what it was sent, and a `seq` beyond that would drop frames it never
  heard.
- The handoff is `rtrb`, whose producer cannot drop the oldest frame, so a full handoff loses the
  newest one. Its number is still used, so the gap shows, and the reader counts the loss. The
  store, on the reader's side, drops its oldest, as section 6.6 asks. A new capture stream gets a
  new handoff, since a stopped stream drops its callback and the producer with it; the next `seq`
  lives in an atomic both sides share, so numbering goes on across streams.
- A frame counts as written once the ring hands it out. A write that fails ends the connection,
  and the next connection replays from the oldest unconfirmed frame, so the ring needs no undo.
- Resampling: Eileen's own polyphase filter, measured against the bar of BUILD.md section 6.6
  (capture flat within 0.1 dB to 7 kHz and 60 dB down from 9 kHz, synthesis flat to 10 kHz with
  its images 60 dB down from 14 kHz, each at most 25 us per 10 ms buffer). Every filter is
  designed for an 80 dB stopband, 20 dB past the bar, and the tests measure each conversion
  against the bar itself, so `rubato` stays unpinned while they pass. One engine serves the
  integer ratios of the 48 kHz endpoint and the rational ratios of a 44.1 kHz one, so the
  44.1 kHz case costs no second implementation. The cost bar is the `owner_pc::` benchmark; if
  it misses, the rubato pin amendment follows, as section 6.6 says.
- A 44.1 kHz endpoint: cpal 0.18.2 opens WASAPI capture streams only at the device's own rates
  (only render streams take `AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM`), so capture from such an
  endpoint needs Eileen's 160:441 conversion. A render stream could be opened at 48 kHz through
  Windows' converter at its default quality, which CI cannot measure, so the synthesis path
  keeps Eileen's own 147:80 conversion as well; the render part chooses between them.
- The render part's choice (part 10) is 48 kHz through Windows' converter on every endpoint.
  Playback converts a reply as it queues it, up to 30 s ahead, so a queue at the endpoint's own
  rate would be wrong after a change to a device at another, and the sink would have to ask a
  device for its rate before the component starts. How Windows' converter sounds on a 44.1 kHz
  endpoint is for the owner's ears; 147:80 stays, tested, should it not be good enough.
- A device that changes does not restart the component (part 10): the source and the sink keep one
  format for life, and the component's callback, with a reply's queued audio in it, moves from
  stream to stream. The callback comes back when the audio thread drops its closure, so no callback
  takes a lock. The other way, a component that rebuilds its framer and player for each device,
  would lose the queued reply or convert it again.
- What the core hears of a lost device (part 10): `Stalled` after 2 s without a buffer, which ends
  the reply unheard, and `DeviceChanged` once the sink runs on another device. The device thread
  sees a quiet device within 1.5 s and opens it again at once, so a reply survives a device that
  comes back in the half second after; past that the user has heard two seconds of nothing. A
  device that opens and takes no buffer is not reported as a change. The component tells time
  without a buffer itself, from a count, so a driver call that never returns is a stall like any
  other. For the microphone the same count only logs, since no contract carries its loss.
- Retries (part 10): at once after a first loss, since most losses are a new default that is
  already there, then 0.25 s, doubling to 4 s, for as long as the stream is wanted; ten seconds of
  running count as a success. OBS waits a fixed 3 s. Opens that gave nothing stop counting once a
  device gives or takes a buffer: after a wake or an undocking there may be no device for a few
  seconds, and a headset that connects soon after the speakers are back must be opened at once.
- A stop holds the component's task for at most 50 ms while the device closes (part 10), half of
  what the core waits for a `Stopped`; the gate has shut by then either way. A stream opens and
  starts in two steps with a look at the stop between them, so a mute while the microphone is still
  opening leaves it unstarted; one that lands between the look and the start closes it at once.
- The render stream does not rest while Eileen is silent (part 10): a reply's first sample then
  waits for no device, and a `Stop` is answered by the next callback. The cost is a callback each
  10 ms, the device thread's look twice a second, and, to be confirmed with `powercfg /requests`
  on the owner's PC, that Windows does not let an idle PC sleep while an audio stream runs. An
  open microphone would do the same, so the speakers make a difference only while muted. Resting
  them after some minutes of silence and a mute is the suggested next step, with section 4.5's
  idle budget measured first. The running stream is also what gives the loopback buffers while
  nothing plays, so whoever lets it rest must look again at the rule that opens a quiet loopback
  again: it would do so every few seconds.
- `AudioThreadBoost` stands beside `AudioEndpoints::register_audio_thread` (part 10): that one's
  `ThreadTicket` is not `Send` and boxes its revert, and a cpal callback must be `Send` and may not
  allocate. The boost carries its thread's ID instead and leaves MMCSS only on that thread.
- The loopback is a capture stream too: cpal opens it as an input stream on the render endpoint
  with `AUDCLNT_STREAMFLAGS_LOOPBACK` and no converter, so a 44.1 kHz endpoint's echo reference
  also arrives at 44.1 kHz and takes the 160:441 conversion, even when playback runs at 48 kHz
  through Windows' converter. BUILD.md sections 2.2 step 1, 2.8 and 6.6 said capture and
  loopback run at 48 kHz; `amend/wp4-audio-settled` writes the endpoint's own rate there.
- A 16 kHz capture or loopback stream, such as a Bluetooth hands-free headset's wideband
  microphone, needs no conversion: `Framer` takes it as it is, and
  `sixteen_kilohertz_mono_is_framed_sample_for_sample_with_each_frames_time` pins that.
- An endpoint mixing at any other rate (8, 32, 88.2 or 96 kHz) gets `UnsupportedRates` from the
  resampler, and its capture or loopback stream is refused with a logged reason, as
  `amend/wp4-audio-settled` settles in BUILD.md sections 2.2 step 1, 2.8 and 6.6; with no
  loopback running, AEC3 takes her own PCM. Today the reason reaches only the log (`link.rs`
  warns "capture did not start"); the plan has `eileen doctor audio` name such an endpoint, and
  no contract carries a HUD notice for it. Conversions for those rates would each need their
  own measurement against the same bar first, an open risk in BUILD.md section 7.

- The test sources and sinks pace on the tokio clock, not on `eileen_stdx::clock::ManualClock`.
  The component's speech connections take their deadlines from tokio's timer, so a source on
  another clock would let paused tokio time jump past those deadlines while the source waited;
  on one clock, a test's audio and its deadlines move together, and paused tokio time is the
  manual clock the tests move. A buffer's time on the device's clock comes from its sample
  position, so a busy runtime that runs a buffer late changes nothing a test sees.
- A device's timeline runs on while its stream is stopped, as a room does: a `WavSource`
  started again skips the clip's stretch that played meanwhile, as a muted microphone hears
  none of it, and a `CaptureSink` writes the stretch as silence, so a sample's place in the file
  is its time.
- `RoomMixer` runs its speaker, loopback and microphone in one task, in that order in each
  buffer, so the echo is exact to the sample at any delay, zero included, the three streams
  carry the same times, and every run gives the same samples. All three share one format, the
  room's; a clip in another format is refused rather than converted. A bed defaults to playing
  from the speakers, so it is in the loopback and the echo canceller can remove it, as WP4
  acceptance 1's video bed needs; `BedSource::Room` stands for a television the PC does not
  play. When every stream was stopped and the room starts again, the echo line moves on by what
  the speakers played meanwhile: silence from Eileen and the bed from the speakers.
- `CaptureSink`'s task runs from its first stream until the file is completed and writes
  silence while no stream runs, instead of writing the stopped stretch at the next start: each
  step then writes one buffer, so a restart after a long idle never blocks the runtime. A
  writer thread was weighed and not taken: under paused tokio time the runtime would advance the
  clock while that thread wrote, so its queue would either drop audio or have to block the task
  anyway.
- `AudioError` gains `Setup(SetupError)`, a typed reason: a second stream while one runs, a test
  stream outside a tokio runtime, a clip of partial frames, a clip or capture over its limit, a
  mixer gain that is not a finite non-negative number, or an echo delay over 1 s.
- `eileen-rt`, `eileen-stdx` and `hound` are ordinary dependencies of `eileen-audio` now, since
  the test audio ships for `eileen run`; the `fake` feature no longer needs to turn `eileen-rt` on.

- Playback's `samples_played` counts the clause's own samples, at its `PcmHeader::sample_rate`
  (24 kHz), as `ClauseReady.samples` does, so the core divides one by the other to map the
  samples heard to characters (section 2.8, "What was heard"). The renderer counts device
  samples and scales them by 24 kHz over the device's rate; the interpolator's delay (16 input
  samples, under 1 ms) is not subtracted.
- Commands reach the renderer through atomics, not a command queue: the target gain, and one
  hold (playing, paused or stopped) per live utterance in slot `ordinal % 8`. The renderer reads
  the gain at the start of each callback and a hold at each step through the queue, so a duck
  or a pause given before a callback is in force from its start (one given during a callback
  may take effect within it), and there is no queue of commands to fill. The player gives a
  new utterance an ordinal only within eight of the one the renderer last reached, and writes
  a hold only for an utterance the renderer has not passed, so no write reaches a slot another
  live utterance holds; a new utterance past the limit is refused and logged, and so is an
  early pause past the 16 the player remembers before their audio.
- Each utterance starts the interpolator from silence, and the previous one's last 16 input
  samples (under 1 ms) stay unplayed in the old interpolator's history: speech ends in silence,
  and flushing them would add samples `ClauseReady.samples` does not count.
- Utterances play in the order their audio arrived, each whole: audio of an utterance after a
  later one's began is refused, so a stopped or overtaken utterance never sounds again, and a
  paused utterance with audio left holds those behind it, so Eileen never talks over herself.
  A new utterance past the live limit is refused as `PlayError::Utterances`, not `Full`, since
  room for it comes when the renderer moves on, not as samples play.
- `Drained` keeps the core's meaning (`eileen-core`'s crate doc, and the simulator's device):
  every sample queued so far for the utterance has played. The renderer reports it once each
  time the queue runs dry while the utterance plays, and when a later utterance's audio begins
  if that dry spell was not already reported, and keeps the utterance current, so its next
  batch continues it with the same interpolator. A reply is one `SpeakId` sent as several
  `SpeechCmd::Speak` batches as its text streams, and the speech process answers each batch
  with a `SpeakDone`, so `SpeakDone` ends nothing in playback: the core alone knows when a reply
  is closed, and ends it on the `Drained` after that. The player has no call that marks an
  utterance's last audio. It drops a `Drained` for the newest utterance while samples queued
  after it wait: the renderer ran dry before that audio came, and the core, reading the event
  after the audio's `ClauseReady`, would end a closed reply with its last clause unplayed. The
  next dry spell is reported instead.
- A pause cuts at a sample, with no fade: the duck at the first barge-in window (about 20 dB,
  section 2.8) comes two windows earlier, so the cut is quiet, and "resume from the paused
  sample" stays exact. A duck moves the gain over the first millisecond of frames from the next
  callback, on into later buffers when that one is shorter, so the step does not click, and a
  positive `db` counts as 0, since a duck only lowers.
- A frame that does not fit the queue is dropped whole, never cut, so each marker covers the
  samples it names; the drop is logged as `channel.full`, an existing name, so no name was
  added to `eileen_trace::names`. Each bounded queue or list logs under its own `channel` with
  its own `times` and capacity (`audio.playback` for the samples, `.markers`, `.utterances`,
  `.waiting` and `.reported`). Events the render side cannot queue are counted in an atomic and
  logged by the player when it next reads (`audio.playback.events`).
- `Earcon` stays for a later part: `Player::apply` serves only duck, unduck, pause, resume and
  stop, and reports any other command as not its own.

- Echo cancellation runs at 16 kHz mono, after the capture resampler, as section 2.2 step 1
  orders it: a third of the cost of 48 kHz, and the band the recognizer hears. The loopback
  and Eileen's own PCM take the same conversion to reach it.
- The reference: the loopback while it carries her; Eileen's own PCM once her PCM has sounded
  in five chunks (50 ms) since the loopback last sounded, or while no loopback stream runs;
  bypassed once the reference and her PCM have both been silent for 500 ms. Section 2.2 step 1
  bypassed on 500 ms of loopback silence alone, which, read literally, would bypass AEC3 under
  her voice when the loopback does not carry it (a broken loopback, or the default endpoint
  changed under it); while the loopback works the readings agree, since her voice is in it.
  An earlier rule waited for 500 ms of loopback silence before switching, which left AEC3
  cancelling against silence for half a second while her echo passed whole; 50 ms covers a
  loopback a buffer or two behind her stream, which the room tests now model. A loopback more
  than 40 ms behind her PCM, once placed on the microphone's clock, would hand the reference to
  her PCM and back at each reply after a pause, and each change restarts AEC3's learning time;
  the device part measures the real lag on the owner's PC, and a lag over 40 ms opens an
  amendment (BUILD.md section 6.6, acceptance 2). `amend/wp4-audio-settled` writes this rule
  into sections 2.2 step 1, 2.8 and 6.6, as the pull request proposed. A chunk is
  silent under -60 dBFS.
- The devices' samples are untrusted: a NaN or infinite sample in the microphone, the loopback
  or her PCM, or one past 24 dB over full scale, becomes silence before sonora or the flags see it, and the report says so, for the
  component part to count and log. AEC3 is never reset, so one bad sample in its filter would
  last for the process.
- The bypass runs a second sonora pipeline (high-pass filter and noise suppression) and leaves
  the AEC3 pipeline untouched, rather than switching AEC3 off in one pipeline with
  `apply_config`: sonora's `Config` warns that changing it during processing resets
  submodules, so AEC3 would learn the room again at the start of every reply and leak echo
  meanwhile. The cost is the second pipeline's
  memory and a noise estimate in each that goes stale while the other runs.
- The `playback` flag is true of its own chunk, as D81 and the contract say ("Eileen's own
  playback was sounding at capture"): her PCM for the chunk is at or over -60 dBFS. Sounding
  means her PCM's energy, not the player having a reply in hand, so the flag drops in her
  pauses. Her echo tail is the canceller's: her PCM stays its reference for 500 ms after she
  falls silent. The `other_audio` flag compares energies summed over 100 ms, not
  samples: on a real endpoint the loopback lags her stream by a buffer or more and may be
  scaled by the stream's volume, so a sample difference would leave her own voice behind. It
  needs more than twice the energy she played (3 dB), turns on after 200 ms and off after 1 s,
  so other audio quieter than her voice shows in her pauses and the hold bridges them.
- The energy fallback works on the 32 ms windows the VAD and the speech frames use. A window
  is speech at 12 dB over an adaptive floor, at least -40 dBFS and, while a converged AEC3
  runs, with at most 6 dB taken by the canceller (a double-talk test: a voice in the room passes AEC3 nearly
  whole, while a window it took more from was mostly echo; bypassed, noise suppression alone
  takes more than that from the first syllables after a silence, so the test is off), with an
  18 dB margin while
  other audio plays (section 2.8 asks barge-in for two VAD windows over its threshold then; the
  fallback's onset already takes three, so it raises its margin instead); the floor starts at the first window, drops to any
  quieter window and rises 5 dB a second, so a steady noise stops counting within seconds. An
  onset is the third speech window in a row, where barge-in pauses playback, once per run. In a
  quiet room the floor sits low under noise suppression, so the -40 dBFS minimum decides; the
  margin decides over a noisy one. The component makes a fresh detector each time the speech
  process disconnects, so no stale floor carries over. `WindowAssembler` builds the windows
  from the canceller's chunks: each pairs the cancelled samples with the microphone's, and
  carries the flags of every chunk it spans, a chunk split between two windows counting in
  both, so the component wires the same code the room tests run. It returns windows and onsets. The
  component part sends the core one `VoiceEvent::BargeInWindow` for the utterance playing per
  speech window of a run, numbered as that contract counts windows, modulo 256 (the low eight
  bits of the window's place since the utterance began playing, never saturated, since
  `window` is a `u8` and `Turns::barge_in_window` counts a run with wrapping addition, so a run
  about 8.2 s into a reply still pauses), and with `prob_pct` 100, so the core ducks at the
  first and pauses at the third with no contract change, as `amend/wp4-audio-settled` settles
  in BUILD.md sections 2.8 and 6.6.
- The tests run the room at 16 kHz, so each buffer is one chunk; the resamplers are measured on
  their own. Ten minutes of a bed in one test took 19.5 s and 20.1 s on Windows CI and 14 s on
  Linux, near the default nextest profile's 30 s limit on a loaded PC, so each bed runs as four
  tests of 153 s, starting 150 s apart into Eileen and the bed, each from a fresh canceller. Their audio is
  synthetic speech (harmonic syllables on vowel formants with word gaps), music (plucked
  chords and hi-hat bursts) and a video (a man talking over quiet music), since AEC3's delay
  estimator and noise suppression treat steady tones differently from speech. Eileen's voice
  loops every 60 s, the music every 47 s and the video every 53 s, so ten minutes of her over a
  bed never repeat a stretch. The room delivers the loopback in the microphone's buffer; the
  tests hold it back two chunks, as a real endpoint's loopback lags her stream, so the switch to
  her PCM moves AEC3's reference by 20 ms. A loopback that carries her at another volume is
  tested on the canceller directly. Lining the loopback's buffers up with the microphone's is
  the component's: the canceller takes `None` only while no loopback stream runs.

- The speech link runs in the component's one task. Its pending accept, read and effect are
  owned futures (each takes its half, source or transport handle and gives it back), so they
  live across the loop's turns and none is dropped part way; this also lets a read in flight be
  awaited when a write fails, so the halves rejoin before the connection goes back. A reader
  task per connection was weighed: it would read while a long replay writes, but it needs its
  own channel and a way to hand its half back. Writes go a second of audio at a time instead,
  with the loop reading between batches and sending a due `Ping` before the next, so a speech
  process that reads a long replay slowly still answers a heartbeat each second and the core
  does not count it dead. When a write fails, the read in flight is awaited and the frames it
  brought are still taken, so an `EndOfTurn` or `SpeakDone` sent just before the break reaches
  the core; a command whose write failed is served as one that came with no connection up.
- A mute never waits on the pipe (follow-up #173). Each write, and a closing connection's last
  read, races the pending effect: a mute stops capture at once and drops any `SetCapture` parked
  before it, and any other effect is parked, at most 64, for the loop to serve in order after
  the wait. Before, a slow speech process could hold a mute for a write's 2 s and a read's 1 s,
  with the capture stream and the mic indicator still on, past section 4.7's one-buffer budget
  and simulator invariant 9. Audio goes a frame at a time under one deadline for the batch, so
  after a mute only the frame already begun is finished and the rest of the batch, captured
  before the mute, is dropped with the ring. Handing the connection back once a write outlived
  one buffer was weighed: it would also stop the frames, but the speech process exits when its
  connection closes, so a mute during a slow replay would cost a 10 to 20 s model reload. A
  writer task per connection was weighed too; it frees the loop from writes, but frames already
  queued to it go out after the mute unless the queue is cleared, which is the same race again.
- The ring's handoff holds 128 frames (about 4 s), up from part 3's 64: a write that waits out
  its 2 s deadline and the read awaited after it (up to 1 s) stall the loop that drains the
  handoff, and 2 s of room would lose the very audio the next connection should replay. The
  component drains the handoff before every write and before that read, and one `Pong`
  answers all the `Ping`s of a read (follow-up #173; before, each `Ping` had its own write and
  deadline), so no stretch between two drains is longer than one write's deadline and one
  read's. A test stalls a connection until its write misses the deadline and finds no frame
  lost or flagged on the next.
- A read that misses its one-second deadline is started again, never a failure: silence is the
  core's business, counted as missed heartbeats, and during a reload it counts none until the
  120 s load deadline. A write that misses its two-second deadline ends the connection, as
  the writer can no longer tell where the stream is.
- While no connection is up the ring is drained from the handoff every 10 ms, so the handoff
  never fills; on a connection the same tick writes what the ring holds.
- Commands held while no connection is up go to the next connection after the latest `SetMode`
  and `SetHotwords` and before any audio, and leave the queue only once that write succeeds; a
  full queue refuses the new command, logged as `channel.full` on `audio.speech.held` (BUILD.md
  section 6.6 fixes that order, from `amend/wp4-audio-settled`). The
  link's other `channel.full` events, the ring's drops and the inputs the core's queue refused,
  go in the once-a-second report when they changed, each with its running total as `times`
  and the inputs' with the capacity the queue's last refusal gave, as every other emitter does
  (follow-up #173; before, each gave the count since the last report, and the inputs' had no
  capacity). `Speak`
  and `Check` are never held, since they are answered at once. With no transport, or after it
  has shut down, nothing is held, since no connection will come.
- While capture is off the 10 ms drain is off too: a mute empties the ring and nothing new
  arrives, and a component wired with no microphone (as `eileen-cli` still is) never gets a
  frame. So a muted component, connected or not, wakes once a second for its `Ping`, not a
  hundred times; a new connection's replay runs on the loop's own flag, not on the tick.
- A connection handed back logs at warn, except when the component itself is stopping, which
  is an ordinary end and logs at info, so a clean run and stop logs no warning.
- Inputs leave the component with `seq`, `at` and `mono` zero: only the runtime's input queue
  can give an input its place in the core-wide replay order, and the component reads no clock.
  `eileen-runtime` has no `InputSink` yet; WP2's queue fills them when it takes an input, as
  BUILD.md section 3.3.15 now says for every component (`amend/wp4-audio-settled`).
- The capture callback takes a buffer in chunks of 480 device frames (10 ms at 48 kHz) into
  scratch buffers allocated once, so a device buffer of any length allocates nothing. It takes
  whole device frames before it chunks, so a buffer that ends inside a device frame loses that
  partial frame only (follow-up #173; before, the downmix refused the last chunk whole). A frame's
  capture time is the buffer's plus its first sample's place in it at 16 kHz; the resampler's
  own delay (under 3 ms) is not subtracted. Every frame carries no capture flag until echo
  cancellation joins.
- The integration tests take the `fake` feature through a dev-dependency of `eileen-audio` on
  itself, so `cargo nextest run --workspace` builds them without a feature flag and no shipped
  binary carries the memory transport. Under resolver 3 that turns `fake` on in every build of
  the workspace that compiles test targets, clippy over `--all-targets` included, so #174
  amends section 4.6 with a clippy run over libraries and binaries alone, the one check of the
  configuration that ships.

- The speech series' first part is the pipe's protocol alone. Section 6.6 lists the series'
  scope and names no part; "the speech process's end of the pipe" comes first in that list and
  everything else in the series sits behind it. The binary's run needs the check of the pipe's
  server, and the stub needs a file format the plan does not give, so the part is the piece
  that needs neither: the protocol over any byte stream, tested over an in-memory duplex.
- The speech end is split as the codec is: `PipeEnd` holds the protocol with no I/O and no
  clock, and `serve` adds the reads, the writes and the deadlines from tokio's timer, so the
  protocol's rules are plain functions and the deadlines run on paused time in tests. Both are
  crate-private until the binary runs them, so the part adds no public item. It adds `tokio`
  from the workspace's table to `eileen-speech`, with `test-util` for the tests alone.
- "The newest audio frame it has read" (D81), which every frame the speech process sends
  carries, is the newest one handed to the stages: `serve` gives every frame of a read to the
  stages before it answers that read's `Ping`s, and asks them for the open turn only then. A
  `Pong` with no turn open lets the core's ring drop audio up to its number, so a number ahead
  of what voice activity has taken could drop the start of a turn at the next restart. A stage
  that later moves voice activity off the connection's task has to keep this.
- One `Pong` answers all the `Ping`s of a read, as the core's end does, and it carries the
  place after the whole read. A reply carries the audio frame it follows, not the newest of its
  read, so an `EndOfTurn` confirms exactly the audio that ended the turn.
- The stages' calls are synchronous and run on the connection's task, which fits voice activity
  (under a millisecond a window) and the transcript stub. Synthesis and recognition take longer
  and will run on threads of their own; the part that adds the first of them adds the bounded
  queue their frames come back through, as one more arm of `serve`'s loop. It is not built
  ahead of its first user.
- `serve` reads and writes on one task and never waits for one to do the other: each turn of
  its loop takes whichever is ready of the `Ping` tick, the write deadline, a write and a read.
  Writing a reply to the end before reading again was weighed and not taken: a megabyte of PCM
  does not fit a pipe's buffer, the core reads only between its own batches of audio, and with
  each end blocked in a write both would wait out their 2 s deadlines and the connection would
  break in the middle of a reply. What waits for the core is bounded instead: over 2 MiB (two
  of the largest frames) the stages take no more frames, even the rest of a read already in,
  and reading stops; the core then takes a byte within 2 s or the connection ends. `Replies`
  refuses a reply once over 2 MiB waits (`ReplyError::Full`, the stage's to handle, as a reply
  the codec refuses is), and no `Ping` is added then, so what waits is at most 2 MiB, one
  reply, one `Ping` and one `Pong`.
  Reading on while over the bound was weighed and not taken: what it read would have to wait
  somewhere, and that store would need its own bound.
- Holding reads back couples the two ends: the core's audio component does not read while one
  of its writes waits (`eileen-audio`'s `write_pieces`), so if the core also stopped reading
  PCM for long enough that over 2 MiB waited here, its audio would fill the pipe, both ends
  would wait in a write, and the write deadlines would end the connection. On `main` the core
  reads every frame as it comes, so this cannot happen; the audio series' part that plays PCM
  (#183) has to keep reading it as it comes rather than at playback's pace, or this bound has
  to change with it.
- The write deadline is the core's own 2 s, counted from when bytes began to wait and again
  from each byte the core takes, not from when a frame was queued: synthesis ahead of playback
  can keep bytes waiting for longer than 2 s while the core reads steadily. Each write offers
  at most 64 KiB: mio's named pipe client copies a whole write aside and reports it taken at
  once, then refuses the next until the copy has gone, so offering all that waits would make
  the deadline stand for megabytes on the real pipe and for a byte on the tests' duplex. In
  pieces it stands for 64 KiB on both.
- The speech end gives up on a core that sends nothing for 5 s. BUILD.md says only that the
  speech process exits when the core closes its connection, and rule 7 asks a deadline of
  every wait on another process; a core that hangs with the pipe open would otherwise hold the
  speech process on a dead connection for as long as the pipe's buffer takes its `Ping`s. The
  core sends a `Ping` every second and answers each of the speech end's, so 5 s, the time
  after which the core counts a heartbeat missed (D83), is five missed in a row. The cost is
  open: a core stalled for 5 s by memory pressure loses its speech process and pays a model
  reload, where a longer deadline would ride it out. The silence counts only while the speech
  end reads: while it holds back over 2 MiB, what the core sent waits unread in the pipe, so
  the count starts again when reading does. It is judged after any read that is ready, so a
  speech process held up for longer than 5 s (by memory pressure, or a stage that blocks)
  reads what the core sent meanwhile before it counts the core silent.
- A core that closes the connection partway through a frame ends it with `PipeError::Cut`, not
  as the ordinary close, so a broken stream does not read as a clean shutdown in the logs.
- A frame the codec refuses ends the connection with `PipeError::Refused`, and nothing after it
  is taken: the reader is out of step. A reply the codec refuses to write (an event over
  256 KiB, PCM over 1 MiB) is the stage's error to handle and is not sent in part; only a
  frame of the pipe's own that does not encode, a `Hello` whose token is over its 256 bytes,
  ends the connection, before any byte goes.

- A turn opens only after 8 speech windows in a row, Silero's own 250 ms minimum speech rounded
  up to whole windows, so a click or a cough opens none, and `SpeechStarted` comes 256 ms after
  the speech began. The core takes a turn's partials only after its `SpeechStarted`, and its
  barge-in verdict reads that partial, so the delay reaches barge-in too, and speech shorter
  than the run is never heard (see the open questions). The ID is minted at the run's first
  window, which section 2.2 calls the first speech onset, so the core's ring keeps the run while
  it is still being judged, and the recognizer and `turn::Turn` hear the turn from its first
  speech window once it opens. The thresholds are Silero's defaults (0.5 to start, 0.15 lower
  to stop); acceptance 4 and the first-run calibration's VAD offset are where they get measured.
- The recognizer hears only speech, with up to 300 ms before each onset, including onsets
  inside a turn: the quiet windows of a pause wait in a bounded pre-roll (17 windows), and the
  newest 10 go to the recognizer when speech resumes. After a break, or when a turn starts just
  after the last one ended, fewer windows are there to give. Between turns it is fed nothing,
  which keeps idle listening to voice activity alone (acceptance 3). `turn::Turn` hears every
  window of the turn, pauses included, since its silence count and its vote's audio need them.
- A recognizer fed only during speech still holds the end of the last chunk when speech stops
  (Nemotron decodes 560 ms at a time), and the vote 200 ms on needs those words: a missing
  continuation cue would end a turn early, and a short command with no word yet would wait for
  the 1.2 s cap. So the recognizer settles at each offset, as `turn::Turn`'s note on a partial
  revised while the recognizer flushes expects, and its partial is read on quiet windows too.
- A capture break drops the open turn with no `EndOfTurn`: its audio is gone. The core's `hear`
  in `eileen-core` forgets a turn once a new ID arrives, so until the next speech the core stays
  in its hearing phase; mute and a speech restart already clear it on the core's side, a ring
  overflow on a live connection does not. The next onset mints a new ID.
- Each turn's level counts its speech windows per whole dB, 121 counters, so a turn of any
  length keeps a fixed size; the median of an even count is the louder middle window.
- A `Pong` sent before an onset lets the core's ring drop the frames up to it, the next turn's
  pre-roll included. After a restart, a turn whose speech began just after that `Pong` loses
  that part of its pre-roll in the replay. The window is at most 320 ms, and only at a restart.

- Smart Turn's preparation puts the zeros before a short turn first and normalises after, so
  the variance scaling covers the zeros too; the log-mel does the same, since that is what the
  model was trained on. The reference file keeps each clip's 80 row means, 800 frame means and
  every 97th value (35 KB), not all 64,000 values, and its clips are integer signals the test
  rebuilds, so no audio is committed.
- The speech process exits when the core closes its connection (`wp4/speech-process`), as "The
  core end of the speech pipe" in section 6.6 says, since the core then starts another process.
  Only the speech process itself closes a connection to make another, around a reload that stops
  recognition (section 6.6); that comes with the models. For each connection it tries for 10 s,
  100 ms apart, because another program of the user can add an instance to the core's pipe and
  answer first. A wrong server is closed, told nothing, logged as a warning, and the pipe tried
  again: the core's own instance listens as long as the core lives. The shim instead keeps trying
  for as long as its session lasts, since a session outlives a core.

- The transcript stub (`wp4/speech-stub`): the audio decides when someone speaks, and the file
  decides only what they say, one turn a line.
  - **Read.** LiveKit's fakes
    ([fake_stt.py](https://github.com/livekit/agents/blob/35ad2fe58cfece5de1b05b0d4d8036a86267e4e2/tests/fake_stt.py),
    [fake_vad.py](https://github.com/livekit/agents/blob/35ad2fe58cfece5de1b05b0d4d8036a86267e4e2/tests/fake_vad.py),
    Apache-2.0). Ideas only; no code was copied.
  - **The same.** The transcript comes from a script, and voice activity and recognition are faked
    apart.
  - **Better here.** LiveKit's script gives each utterance a start and an end on the wall clock and
    ignores the audio, so a test must keep the two in step, and nothing between the microphone and
    the recognizer is tested. Here the sound itself opens and ends the turns, so a run depends on
    the WAV alone, the same file works for a person at a real microphone in a quiet room before the
    models exist, and the frames' numbers, the pre-roll, mute and a break in capture are all really exercised.
  - A file of plain lines needs no parser of its own, so it needs no fuzz target. Scripting times,
    confidence or synthesis would need a format; a scenario that needs one can add it then.

- Silero's memory (`wp4/s1-speech-vad`): a source starts warm, and its memory is cleared every
  5 s, only in clear quiet.
  - **Read.** Silero's
    [utils_vad.py](https://github.com/snakers4/silero-vad/blob/446da2ad95fc90d67a3b12e12ea3f5410b9b3ec4/src/silero_vad/utils_vad.py)
    (MIT), sherpa-onnx's
    [silero-vad-model.cc](https://github.com/k2-fsa/sherpa-onnx/blob/11afbd009a7f8c08f4bcf2fc1b265d0df4670fbf/sherpa-onnx/csrc/silero-vad-model.cc)
    (Apache-2.0), Pipecat's
    [silero.py](https://github.com/pipecat-ai/pipecat/blob/f5ebf3e39d0ddf1a268972f077a5f88a988ccf21/src/pipecat/audio/vad/silero.py)
    (BSD-2-Clause) and LiveKit's
    [vad.py](https://github.com/livekit/agents/blob/a65a4396f5c545251af7827fdcabbff8215d007c/livekit-plugins/livekit-plugins-silero/livekit/plugins/silero/vad.py)
    and `onnx_model.py` (Apache-2.0). Ideas only; no code was copied.
  - **The same.** Windows of 512 samples behind 64 of context, one thread, and the thresholds
    already in `listen`. From Pipecat, that the memory needs clearing and that clearing waits for
    5 windows in a row under 0.1; from LiveKit, that this model's threads must not spin.
  - **Where they differ.** Silero, sherpa-onnx and LiveKit clear the memory only when told to;
    Pipecat does every 2 s. LiveKit also smooths the score, which delays an onset, so Eileen does
    not. All four start from an empty memory.
  - **Measured** with the pinned model: "no", "stop" and "yes" in 11 of macOS's synthetic voices,
    and 60 instrumental loops at -30 dBFS for 2 minutes each. A word is missed when it gives no
    run of 8 speech windows, which `listen` needs to open a turn. None of the audio is committed.

    | Memory | Missed just after music, of 720 | Missed over music 10 dB quieter, of 720 | False turns in 2 hours of music |
    |---|---|---|---|
    | Never cleared | 100 | 103 | 9 |
    | Cleared every 2 s (Pipecat's) | 0 | 2 | 258 |
    | Cleared every 5 s (here) | 1 | 3 | 153 |
    | Cleared every 10 s | 12 | 13 | 104 |

    The false turns came from 12 of the 60 loops. They are the price: a false turn costs a
    recognizer run and a line the addressee gate greys, a missed "stop" costs the user's trust.
    The PC's own music mostly never gets here, since echo cancellation takes it out. Warming a
    second memory beside the first before switching to it was tried and not kept: at best it took
    over a third off the false turns, for 1.4 times the compute and 8 words missed over music
    in place of 3.
  - **Better here.** The start. A replay can begin right on a word, and with an empty memory 17
    of 198 words that began at once were missed; after two windows of silence none was. A cleared memory stays
    empty, because a warmed one takes music for speech about three times as often.
  - A window that fails, a score outside 0 to 1 or a memory that is not a number is not scored
    and starts the source afresh; `listen` takes it as the window before it. It is logged once until 5 s of good windows have passed. As
    read, none of the others checks the memory for this.
  - These are synthetic voices in clean audio. The owner's consented recordings (acceptance 4)
    still decide the thresholds, the 5 s and the run of 8.

- The recognizer's search and its confidence (`wp4/s1-speech-transducer`): greedy, begun and ended
  in silence, and as certain as its least certain word.
  - **Read.** NVIDIA NeMo's
    [rnnt_greedy_decoding.py](https://github.com/NVIDIA-NeMo/NeMo/blob/8e1deee609bf5cbf59f993c51c7d15378ec9d5f9/nemo/collections/asr/parts/submodules/rnnt_greedy_decoding.py),
    `streaming_utils.py`, `conformer_encoder.py`, `features.py` and `asr_confidence_utils.py`
    (Apache-2.0); sherpa-onnx's
    [greedy search](https://github.com/k2-fsa/sherpa-onnx/blob/bf08db5e635a17e2b16fb44fddc115a0c7b87dff/sherpa-onnx/csrc/online-transducer-greedy-search-nemo-decoder.cc),
    `online-transducer-nemo-model.cc`, `symbol-table.cc` and the model's `export_onnx.py`
    (Apache-2.0); NVIDIA's
    [NeMo-Speech.cpp](https://github.com/NVIDIA/NeMo-Speech.cpp/blob/6315159a53bb17472d36e0e08b38c805aa45a30d/src/asr/runner.cpp)
    (Apache-2.0); parakeet-rs's
    [nemotron.rs](https://github.com/altunenes/parakeet-rs/blob/ddf25e46963f8defea4ffe3170f0852abd5c52f0/src/nemotron.rs)
    (MIT). Ideas only; no code was copied.
  - **The same.** 56 new mel frames behind 9 old ones, 7 encoder frames a run, 10 tokens a frame at
    most, the blank as the last token and as the prediction network's first input.
  - **The first window.** The exported graph always drops the two encoder frames its old mel frames
    make. sherpa-onnx starts a stream with real sound in their place, so the first 80 ms or more
    of a word have no encoder frame of their own, and parakeet-rs fills it with 0.0, which is loud
    in this mel. Here it is the mel's own silence, -16.6355, as NeMo pads.
  - **The end.** A word can come out some encoder frames after its sound. sherpa-onnx pads once, by
    a length that differs: 0.3 s in this model's C example, 0.4 s in its Node one, 0.66 s in
    `online-decode-files.py`, 0.8 s in the command line tool and 1 s in the test script of this
    model's QNN export. NeMo-Speech.cpp pads 121 mel frames, enough for two runs, at the end of
    the stream only, because words can come out in them alone; it leaves a pause unpadded, since
    padding there can delete words from the next sentence. Here the late words come at a pause
    too, because a copy is padded. They have at least a whole run of silence, 560 ms, to come out
    in: a flush ends when a run of silence alone gave nothing, after two runs at most. So nearly
    every pause costs two encoder runs. Whether one would do has to be measured with the real
    model.
  - **The confidence** is not a mean of the tokens' probabilities. Laptev and Ginsburg
    ([arXiv 2212.08703](https://arxiv.org/abs/2212.08703), the basis of NeMo's confidence)
    measured a Conformer transducer on LibriSpeech's test-other. The area under the curve for
    telling a wrong word is 21 with probabilities, multiplied, and 47 with entropy of order 1/3
    and the minimum. At a cost of 5 percent of the right words, that finds 39 percent of the
    words heard in noise, against 18. NeMo offers the entropy in forms that rank a token the same.
    Its default, Tsallis with an exponential, reads low: a calibration error of 29 percent and a
    normalised cross entropy of -2.2, where 0 is a guess. Rényi's, linear, has 0.14, the best of
    the eight forms compared, and 6 percent, so it is used here. Its price is that the useful
    thresholds lie closer together.
  - **The minimum, not a mean.** In that paper the minimum (47) also beats the mean of the same
    entropy (33). In a short command the reason is plain: six tokens with the probabilities .99,
    .98, .99, .35, .99 and .98 have a geometric mean of .83, and one of them is the wrong word.
    Punctuation is left out, since a doubtful comma says nothing about the words.
  - **What it cannot say.** Words the model left out leave no trace. A long turn scores lower than
    a short one, having more tokens to be the least. The number depends on how the int8 joiner
    spreads its smallest scores: a token of 0.9999 reads 88 when the other thousand stand 22 below
    it, and 55 when they stand 15 below. So a threshold has to be measured with this model and
    this measure.
  - **Trust.** Softmax takes the highest score off first and sums in f64, so no score overflows;
    one that is not finite ends the turn with an error, as does a turn of over 2,000 tokens, so
    the text of any turn fits its `EndOfTurn` event. As read, none of the others checks its scores.

- The recognizer's log-mel (`wp4/s1-speech-nemo-mel`) follows NeMo, which trained the model, where
  sherpa-onnx, which exported it, differs.
  - **Read.** NeMo's
    [features.py](https://github.com/NVIDIA-NeMo/NeMo/blob/8e1deee609bf5cbf59f993c51c7d15378ec9d5f9/nemo/collections/asr/parts/preprocessing/features.py)
    and its cache-aware `streaming_utils.py`; the model's
    [processor_config.json](https://huggingface.co/nvidia/nemotron-speech-streaming-en-0.6b/blob/ebe59e5a817142986528bbbee5dba8db7b38ed50/processor_config.json);
    `transformers` 5.27.1's `feature_extraction_nemotron_asr_streaming.py`; sherpa-onnx's
    [export script](https://github.com/k2-fsa/sherpa-onnx/blob/bf08db5e635a17e2b16fb44fddc115a0c7b87dff/scripts/nemo/nemotron-speech-streaming-en-0.6b/export_onnx.py),
    which quotes the model's preprocessor settings, and
    [online-recognizer-transducer-nemo-impl.h](https://github.com/k2-fsa/sherpa-onnx/blob/11afbd009a7f8c08f4bcf2fc1b265d0df4670fbf/sherpa-onnx/csrc/online-recognizer-transducer-nemo-impl.h)
    (1.13.8); kaldi-native-fbank's
    [feature-window.cc](https://github.com/csukuangfj/kaldi-native-fbank/blob/b09e686fe2084732ddd30d1ef80acfc0f13eaf01/kaldi-native-fbank/csrc/feature-window.cc)
    (1.22.3, the one 1.13.8 uses); and `mlx_audio` 0.6.10's `stt/models/nemotron_asr/audio.py`.
    Ideas only; no code was copied.
  - **The same.** Every setting: 128 Slaney mels to 8 kHz, 25 ms symmetric Hann windows every 10 ms
    in an FFT of 512, pre-emphasis 0.97, `ln(energy + 2^-24)`, no normalising, no dither.
  - **Where they differ.** For this model sherpa-onnx 1.13.8 centres each frame 5 ms later, reflects
    the audio at the start, takes a periodic window and floors the energy at 1.2e-7 instead of
    adding 2^-24. By a copy of its arithmetic in numpy, a value moves by 0.6 on average, mostly
    from the 5 ms, and from the floor where it is quiet (2.0.4 adds 2^-24 again, and keeps the
    rest). It also starts pre-emphasis anew in each frame, which changes nothing, because the
    window's first weight is 0. The 2.35 percent word error rate of section 2.8 was measured with
    those features, so the engine's test decides whether NeMo's do better.
  - **The start.** NeMo padded by reflection until
    [0fd4de5](https://github.com/NVIDIA-NeMo/NeMo/commit/0fd4de534b7b6ad59271850904d0759deac3fd6a)
    (2025-07-02) and with zeros since. Section 4.2 pins the export of 2026-04-25, which is of the
    checkpoint NVIDIA released on 13 March 2026 in place of its first. Its card names NeMo 25.11,
    so zeros it is; `transformers` does the same, and `mlx_audio` reflects unless told not to.
    Only the first two frames differ. When its training began is not published.
  - **Better here.** A frame's numbers do not depend on how the audio was cut. NeMo's live pipeline
    ([cache_feature_bufferer.py](https://github.com/NVIDIA-NeMo/NeMo/blob/8e1deee609bf5cbf59f993c51c7d15378ec9d5f9/nemo/collections/asr/inference/streaming/buffering/cache_feature_bufferer.py))
    makes each chunk's frames from the chunk and the 10 ms before it, which cuts 40 samples off the
    window of the first and the last. `mlx_audio` keeps a stream as here, but waits for 256 samples
    from a frame's centre on where the window needs 200. The arithmetic is `f64`: the `f32` FFT of
    `mlx_audio` moves values beside a loud tone by up to 2e-4, and NeMo's is `f32` too.
  - The recognizer ends a stream with zero samples. NeMo pads after the pre-emphasis, so it lacks
    the one small step from the last sample to zero, which a pause makes smaller still.
- Smart Turn's vote (`wp4/s1-speech-smart-turn`): complete from 90 percent, on a thread of its own,
  and "not complete" whenever there is no answer.
  - **Read.** Smart Turn's
    [inference.py](https://github.com/pipecat-ai/smart-turn/blob/4e12f2bbef04e47c348836f57100885f6973a5ae/inference.py)
    and `train.py` (BSD-2-Clause), with its issues 41, 47 and 48; Pipecat's
    [base_smart_turn.py](https://github.com/pipecat-ai/pipecat/blob/f5ebf3e39d0ddf1a268972f077a5f88a988ccf21/src/pipecat/audio/turn/smart_turn/base_smart_turn.py)
    and `local_smart_turn_v3.py` (BSD-2-Clause); LiveKit's
    [inference/eot](https://github.com/livekit/agents/tree/8be63d8b8f2c15ce26892e99e5728f823ac4836f/livekit-agents/livekit/agents/inference/eot)
    and `voice/audio_recognition.py` (Apache-2.0); Deepgram's and AssemblyAI's published
    end-of-turn settings. Ideas only; no code was copied.
  - **The same.** One question per pause, 200 ms into it; at most 8 s of sound with zeros before
    it; an answer to a pause the speaker has left is dropped; the model runs off the thread that
    moves audio (Pipecat moved it there after it had held up its own loop).
  - **How 90 was chosen.** 50 is inherited from Smart Turn's own scripts, not chosen.
    LiveKit publishes this model's score at every pause of its
    [eot-bench](https://github.com/livekit/eot-bench/tree/d9b56757027dc0bc95d1cb31d70d030792872e0a/output/livekit__eot-bench-data__validation__min_silence_100ms/en/smart_turn_audio_adapter__cb4f57229a),
    real English turns: 2,158 hesitations of 0.2 to 5 s and 1,744 ends. Worked out from that file for
    one vote at 0.2 s and a cap of 1.2 s, without the words:

    | Complete from | Hesitations cut off | Mean wait after a real end | Ends the vote catches |
    |---|---|---|---|
    | 50 | 32.7% | 437 ms | 76% |
    | 70 | 28.3% | 500 ms | 70% |
    | 80 | 25.6% | 548 ms | 65% |
    | **90** | **21.7%** | **624 ms** | **58%** |
    | 95 | 17.4% | 724 ms | 48% |
    | never (cap only) | 8.6% | 1,200 ms | 0% |

    The table leaves out the model's own time. With a vote of 100 ms, which ends a turn at 352 ms, a
    bar of 90 cuts off 19.0% at a mean wait of 711 ms.
    From below: between 50 and 90 the model is guessing on this set, where 45% of the pauses are
    ends (326 ends, 287 hesitations), and a cut sentence costs more than a second of waiting; from
    90 it is right three times in four. In real calls, where more pauses are ends (84% in issue 41),
    most such scores would be ends, which then wait for the cap. From above: the voice-stack
    report's ten complete utterances scored 95 to 99, and a score moves by a few hundredths between
    builds of ONNX Runtime (issue 47), so a higher bar would make plain commands wait. No bar is
    enough alone: seven of that report's nine cut sentences scored 96 to 98, so only the words can
    hold those. 90 is provisional until acceptance 4. A second source agrees: of the 160 pauses inside spoken English numbers that
    [numhold](https://github.com/Rehansanjay/numhold/blob/ac82d615bd375b2521313197b45819de3edbe659/eval/results/smart_turn.csv)
    (MIT) scored with this very file, 50 calls 44% complete and 90 calls 17%.
  - **Better here.** Failures: Pipecat takes a timeout for "complete" and LiveKit any failure,
    which cuts the speaker off when the PC is busy. Here every failure is "not complete", since the
    1.2 s cap ends the turn anyway. Questions nobody waits for any more are skipped, the queue holds
    one for each source, and the words can still veto the vote. A model that cannot run is known
    before the connection opens.
  - **Different, and not measured.** Pipecat also gives the model a little of the sound before the
    speech. Here the turn's sound starts at the first window scored as speech, though the recognizer
    hears up to 320 ms before it. If the real model scores better with them, `listen` can hand them
    to `Turn` too.
  - **The price.** The vote counts from the first window after it arrives, up to 32 ms late. In a
    replay after a restart the audio comes faster than the model answers, so a pause of 224 ms to
    1.2 s that would have ended a turn live does not, and two commands arrive as one turn. The
    recognizer will fall behind in the same way, so one rule in the pipe should serve both: while a
    question asked on a replayed frame is open, read no further, up to a deadline.
  - **What these numbers do not say.** LiveKit ran the model's full-precision build, not the 8-bit
    one Eileen ships, on conversations and not on commands to a PC. The owner's recordings
    (acceptance 4) still decide.
- How setup fetches (`wp4/s1-speech-setup`): the OS's `curl`, checked by Eileen.
  - **Read.** rustup's
    [download/mod.rs](https://github.com/rust-lang/rustup/blob/8a5817139a439da992c1e28a65fb3fd94352dae0/src/download/mod.rs)
    and `dist/download.rs` (Apache-2.0 or MIT), Ollama's
    [download.go](https://github.com/ollama/ollama/blob/8a71c43b48a2f3adc89651b62d0ee95060f08cea/server/download.go)
    and `transfer/redirect.go` (MIT), and huggingface_hub's
    [file_download.py](https://github.com/huggingface/huggingface_hub/blob/be0facfca4a5ef2237a728ae1a51cdfc7e623465/src/huggingface_hub/file_download.py)
    (Apache-2.0). Ideas only; no code was copied.
  - **The client.** Section 4.1 does not use `hyper`, which rules out `reqwest`; `ureq` is in the
    lock only for a build script, and `deny.toml` bans it elsewhere. Section 2.5 already runs
    `curl.exe` through the supervisor for its registry query, so setup does the same: no HTTP or
    TLS crate to pin, and the OS keeps `curl` patched. Its price is a process for each request and
    an answer's head to read, which is why `download_head` exists.
  - **The same.** From rustup, hashing a partial file again before going on, starting once more when
    a resumed file has the wrong hash, and 1 MiB as the progress a try has to make. rustup does not
    count a try that made it; here the count of five starts again, but a try that threw bytes away
    stays in it, so a server that serves no ranges and keeps cutting is given up after five
    requests. From Ollama, giving up a silent connection and judging a redirect before following it.
  - **Better here.** The size is known beforehand, so a wrong one is refused before the first byte
    and no byte over it is written. Each entry names the hosts it may be sent on to, compared
    exactly; rustup and huggingface_hub follow a redirect to any host. Each MiB has 64 s to come,
    which is 16 KiB/s, so a server that sends a little now and then is given up after five tries,
    with what came kept for the next run. A connection just above that is not, nor one that breaks
    off after each MiB, so 464 MB can still take 8 hours or more. `curl` also ends itself after 30 s
    under that speed, since on macOS Ctrl+C leaves it running. One lock covers the folder: after its
    yes, a second run says so and touches nothing.
  - **Refused, not worked with.** An answer that names no length, since the size could then be judged
    only after the bytes. A proxy that strips the length is told so in plain words.
  - `curl` gets no configuration file and only the variables for the proxy, the certificates and
    Windows' own TLS. All a server learns is the user agent `eileen-setup`.

- How slow engines meet the pipe (`wp4/s1-speech-seams`): each on a thread of its own, heard
  through a bell, and watched from the connection's task.
  - **Read.** Chromium's
    [hang_watcher](https://github.com/chromium/chromium/blob/0cbe3453ec86d231fd41483b85653289e5c02cc0/base/threading/hang_watcher.h)
    (BSD-3-Clause); Kyutai's Moshi server,
    [batched_asr.rs](https://github.com/kyutai-labs/moshi/blob/e6a55d2722a65870ef52a6c9f6ecfc0e90f38362/rust/moshi-server/src/batched_asr.rs),
    `asr.rs` and `tts.rs` (Apache-2.0 for the Rust code); LiveKit agents'
    [supervised_proc.py](https://github.com/livekit/agents/blob/8be63d8b8f2c15ce26892e99e5728f823ac4836f/livekit-agents/livekit/agents/ipc/supervised_proc.py)
    and `inference_proc_lazy_main.py` (Apache-2.0); llama.cpp's
    [server-queue.h](https://github.com/ggml-org/llama.cpp/blob/d106dbe71754139eb02cee17317ee915e8ffc0cd/tools/server/server-queue.h)
    (MIT); .NET's
    [CancellationTokenSource](https://github.com/dotnet/runtime/blob/ed5178e2e200b3a083d37757e93b8cbc28f458d9/src/libraries/System.Private.CoreLib/src/System/Threading/CancellationTokenSource.cs)
    (MIT). Ideas only; no code was copied.
  - **The same.** The model runs on a thread of its own, and work for a listener who has gone is
    dropped (Moshi). The watched thread only notes a time, and another one compares (Chromium). A
    hook set on a clause that is already stopped runs at once (.NET), so a stop between two runs of
    a model is never missed.
  - **Better here.** As read, LiveKit answers its pings from an event loop beside the model, and
    Moshi pings its client whatever the model's thread does, so a model that hangs still looks
    alive in both. Here a hung call stops the `Pong`s, which is what the core already acts on.
    Only the call counts, never time in a queue, so an engine that is behind is not taken for one
    that hangs. Chromium has to set scopes aside after the PC slept; here the question is asked
    afresh every second and nothing is remembered, so a call that comes back is forgiven. Moshi
    looks for new work every 2 ms over channels without a limit; here a bell wakes the task, and
    every queue has a maximum.
  - **Turns, not a fixed order.** Putting the engines before the read keeps a replay from holding
    them up, but alone it lets an engine that always has more keep the core from being heard. So an
    engine that had its say waits for the next read, unless there is nothing to read.
  - **Asked by the clock.** The question whether the engines work is asked on the one second tick
    and never waits for a bell: an engine that hangs does not ring. It is asked after each audio
    frame and each pump too, because a replay brings minutes of audio between two ticks, and
    because what an engine said before it failed must not leave.
  - **For the voice.** `Failing` drops what was said and has not left. A voice that is to be loaded
    again therefore waits until no turn was open and nothing was said for longer than the 2 s a
    write may take, or it swallows a turn that had just ended.
- How ONNX Runtime is opened (`wp4/s1-speech-native`): by its full path, once, before anything else,
  and only the pinned build.
  - **Read.** `ort`'s
    [loader](https://github.com/pykeio/ort/blob/002f41a8e175eac7f6695ff361d2e51a50874c48/src/lib.rs)
    and [linking
    guide](https://github.com/pykeio/ort/blob/002f41a8e175eac7f6695ff361d2e51a50874c48/docs/content/setup/linking.mdx);
    libloading 0.9.1's
    [Windows](https://github.com/nagisa/rust_libloading/blob/617bf5f2f348be8f7df7ed6b5ab8ce2c6289ae82/src/os/windows/mod.rs)
    and unix parts; Chromium's
    [native_library_win.cc](https://github.com/chromium/chromium/blob/89442c8acc1480608e5aafbf3554e6d26f05b7b9/base/native_library_win.cc)
    and the
    [holder](https://github.com/chromium/chromium/blob/89442c8acc1480608e5aafbf3554e6d26f05b7b9/services/on_device_model/ml/chrome_ml_holder.cc)
    of its on-device models; Cap's
    [segmentation.rs](https://github.com/CapSoftware/Cap/blob/992c850f8dfd15cd28855019c95cefead19e5d52/crates/camera-effects/src/segmentation.rs);
    Maple's
    [onnxruntime.rs](https://github.com/MaplePrivacyLabs/Maple/blob/61b3be5febc915b2896e643e7c8a698efc852140/apps/maple-research/frontend/src-tauri/src/onnxruntime.rs);
    VOICEVOX's
    [onnxruntime.rs](https://github.com/VOICEVOX/voicevox_core/blob/252197e92659be5f9145fa13b6d8a4d88f86b801/crates/voicevox_core/src/core/infer/runtimes/onnxruntime.rs);
    and headroom's `magika_detector.rs` (above). ONNX Runtime 1.28.2's own `telemetry.cc`,
    `environment.cc` and `CMakeLists.txt`. Ideas only; no code was copied.
  - **Taken.** From Chromium: the file beside the program, by a path made from the program's own,
    and an override that only a test may use. From VOICEVOX: checking the library before an engine
    sees it, and making the environment at once.
  - **Better here.** Maple falls back to the bare name, Cap goes on to three more places, one of
    them a path of the computer it was built on, and headroom looks through Python's folders; all
    three read `ORT_DYLIB_PATH` in a release, so whoever sets a variable chooses the code that
    runs. Here a release has one path and no fallback. Cap and VOICEVOX check the version for a
    range that will do; here it is one commit. Cap opens the library itself first, because an older
    `ort` hung when a file was wrong. Here the file is looked at first, and what then fails is
    never tried again, which needs no unsafe code. And each error names the full path and the
    system's own reason, which `ort` drops.
  - **Dependencies on Windows.** Chromium asks Windows to look in the library's own folder for what
    the library needs. libloading does not, so Windows looks in the program's folder, then in its
    own, and last in the current folder and `PATH`. In a release the first is the library's folder
    too. The archive's build has the C runtime in it, so nothing should be looked for beyond
    Windows' own.
  - **macOS.** A signed app with the hardened runtime opens only a library signed by Apple or by
    its own team, so the release signs the dylib again (MACOS.md section 5); a wrong signature
    comes out as the loader's reason. A build on a developer's Mac or in CI has no hardened
    runtime.
  - **A file, not its bytes, for a large model.** Between the hash and ONNX Runtime's own read, a
    program that runs as the same user could swap the file on macOS and Linux. On Windows it is held
    open so that none can. Holding 653 MB twice was judged worse.
  - **The archives in CI.** Nothing caches them: 8 MB and 32 MB from GitHub's own release store
    cost a second or two, a cache entry would have to be fetched as well, and the hash is checked
    either way.

- What Eileen says next, and when (`wp4/s1-speech-speaking`): paced by what is left to play, one
  clause at a time, with the end of each clause tied to the word that it is ready.
  - **Read.** LiveKit agents'
    [stream_pacer.py](https://github.com/livekit/agents/blob/14f22c9bf4e2d02a7d96141126df797816d893f5/livekit-agents/livekit/agents/tts/stream_pacer.py),
    `fallback_adapter.py` and `voice/room_io/_output.py` (Apache-2.0); Pipecat's
    [base_output.py](https://github.com/pipecat-ai/pipecat/blob/f5ebf3e39d0ddf1a268972f077a5f88a988ccf21/src/pipecat/transports/base_output.py)
    and `services/kokoro/tts.py` (BSD-2-Clause); sherpa-onnx's
    [offline-tts-kokoro-impl.h](https://github.com/k2-fsa/sherpa-onnx/blob/bf08db5e635a17e2b16fb44fddc115a0c7b87dff/sherpa-onnx/csrc/offline-tts-kokoro-impl.h)
    (Apache-2.0). Ideas only; no code was copied.
  - **The same.** What is left to play is reckoned from what was sent (LiveKit). The tail of a reply
    is filled up with silence and leaves before the word that it is over (Pipecat). A long clause is
    several runs of the model, and between two of them it can be dropped (sherpa-onnx). A voice that
    failed is asked again later (LiveKit).
  - **Better here.** LiveKit looks every 0.2 to 0.5 s whether more is needed; here the bell or the
    exact time wakes the task, and a pause of playback is counted. Pipecat takes a silence of a fixed
    length for the end of speech; here the core is told each clause's samples. In sherpa-onnx, text
    that cannot be turned into sound gives an empty result without a word, and a run cannot be
    stopped; here a failure is named, counted and shown, and a stop reaches into the run. LiveKit
    gives up a request to a voice service after a time, which does not free a thread inside a local
    model, and neither sherpa-onnx's Kokoro nor Pipecat's sets a limit, as read. Here the clause is
    answered at the limit, the listening goes on, and the voice is used again if its run comes back.
  - **Why the end is held back.** The core counts a `Drained` for the clauses it knows to be ready.
    Tried on `Turns`: a clause whose sound had all played before its `ClauseReady` came kept the
    floor after `SpeakDone`, until some later sound ran dry. A voice knows its last run only if it
    is told, so when the clause ends on a run that was not marked last, 0.1 s of silence goes with
    the word instead and is counted in its samples.
  - **A late run is no broken voice.** A PC that slept or ran out of memory brings a run back after
    its limit. So the voice is asked again then, and only three failures in a row give it up. A
    voice that is not installed is an answer and counts as no failure: loading the engine again
    would not find it.
  - **Ending only in quiet.** The end of the process takes with it whatever was said and has not
    left, also the end of a turn. So 10 s have to pass in which no turn was open, no event waited,
    and nothing was said, owed or played, well over the 2 s a write may take.

- The order of the listening events (`wp4/s1-speech-outbox`): one queue, held back source by source
  behind an end that waits for its words.
  - **Read.** futures-rs's
    [futures_ordered.rs](https://github.com/rust-lang/futures-rs/blob/831a78e179bccc8792934550dc2797eec9c7d74b/futures-util/src/stream/futures_ordered.rs)
    (MIT or Apache-2.0); LiveKit agents'
    [audio_recognition.py](https://github.com/livekit/agents/blob/14f22c9bf4e2d02a7d96141126df797816d893f5/livekit-agents/livekit/agents/voice/audio_recognition.py)
    (Apache-2.0); Pipecat's
    [turn_analyzer_user_turn_stop_strategy.py](https://github.com/pipecat-ai/pipecat/blob/f5ebf3e39d0ddf1a268972f077a5f88a988ccf21/src/pipecat/turns/user_stop/turn_analyzer_user_turn_stop_strategy.py)
    and `user_turn_controller.py` (BSD-2-Clause); RealtimeSTT's
    [transcription.py](https://github.com/KoljaB/RealtimeSTT/blob/0fc5ffbdbc70068e88009b69f536957b0efdb99d/RealtimeSTT/core/transcription.py)
    (Apache-2.0). Ideas only; no code was copied.
  - **The same.** Results go out in the order the work was given, not in the order it was done
    (futures-rs). A turn that is over waits for its last words (Pipecat, LiveKit).
  - **Better here.** As read, a final has no turn's number in LiveKit, Pipecat or RealtimeSTT.
    LiveKit adds a late one to the turn that is then open, and Pipecat drops its conclusion when the
    speaker goes on before the words came, so two quick commands become one or lose words. Here each
    turn waits for its own words and the next one stands behind it. LiveKit and Pipecat also give up
    after a time and act on the words so far, perhaps half a command. Here no clock decides: a
    recognizer that hangs or is gone ends the process, and the next one hears the audio again.
    futures-rs's queue and RealtimeSTT's have no maximum; this one has, and says what goes first.
  - **The price.** A recognizer that hangs holds the ends back until the core gives the process up,
    and the commands come after the restart. A full outbox gives one turn's words up. It takes
    minutes of speech behind one end, longer than the 30 s a call into the recognizer may hang.
  - **Source by source.** All sources share one recognizer's thread, which takes the microphone's
    windows first. A second source gives a slow PC two live streams to decode, so both sources'
    words come later, and the second's latest. One rule over all sources would make the microphone
    wait for them.
  - **120 s.** Two thirds of what the core's ring holds. A turn stays open until its end is sent, so
    its start is there for the next process while its words come within about 60 s of its end. A
    recognizer that hangs longer, or a second restart before they come, can lose its first seconds.
  - **Late starts.** A `SpeechStarted` that leaves 8 frames (256 ms) or more after the frame that
    caused it says `replayed`, as one from a frame the ring replays does. The core judges a call by
    when a start arrives, so speech said during a call and held behind a late end until after it
    would otherwise come as live speech and be routed without the name (acceptance 9). It is a
    stopgap that also drops commands held behind a late end after a call; see the open questions.

- The recognizer's thread (`wp4/s1-speech-asr-thread`): one queue that both ends can look into.
  - **Read.** Kyutai's Moshi server,
    [batched_asr.rs](https://github.com/kyutai-labs/moshi/blob/e6a55d2722a65870ef52a6c9f6ecfc0e90f38362/rust/moshi-server/src/batched_asr.rs)
    (Apache-2.0 for the Rust code); sherpa-onnx's streaming server,
    [online-websocket-server-impl.cc](https://github.com/k2-fsa/sherpa-onnx/blob/bf08db5e635a17e2b16fb44fddc115a0c7b87dff/sherpa-onnx/csrc/online-websocket-server-impl.cc)
    (Apache-2.0); the dictation app Handy,
    [transcription.rs](https://github.com/cjpais/Handy/blob/da0efb5e43273ce8bd5901362079726b9843d62d/src-tauri/src/managers/transcription.rs),
    `transcription/live.rs` and `engine_supervisor/supervisor.rs` (MIT). Ideas only; no code was
    copied.
  - **The same.** One thread owns the model and the state of every stream (Moshi). Audio and the
    end of a turn take the same way in, so a final never overtakes its windows, and audio that
    waits for a turn nobody wants is dropped and not decoded (Handy). Time in the queue is no
    timeout; only the running call has a limit (Handy). A guard tells the others when the thread
    ends, also by a panic (Handy).
  - **Better here.** In all three the audio that waits has no limit; here a full queue costs one
    turn, and that turn's windows make room at once. sherpa-onnx looks for work every 10 ms and
    Moshi every 2 ms when idle; here an item wakes the thread. Moshi ends its model loop on the
    first error and only logs it; here one error costs one turn, and three in a row are reported,
    so that the process starts again. None of the three decodes a pause ahead of the end of the
    turn, so each pays for the end after it is known (sherpa-onnx pads 0.8 s then). Here the pause
    is decoded on a copy while the turn waits, and that work is the final's.
  - **A queue of its own, not a channel.** The thread has to see whether the pause it settles is
    over without taking what comes next, the microphone goes before the others, and a lost turn
    takes its windows back. A channel does none of these, and emptying one into a second queue
    would need a second limit. The lock is held for a look, never during a call into the model.
  - **The end of a turn is decoded once.** A settle that runs when the final is asked for goes on,
    since both need the same words, and one that has more work behind it does not start. A break
    gives up a running settle only when it drops the turn, so the break of a false start right
    after the end leaves the settle that the final waits on.
  - **Words that stand.** A turn's own state is up to 560 ms behind a settle. Its words are shown
    again only once they change, so a sentence that goes on does not first lose its last words.
  - **An error in a settle costs the turn too**, though the state it was copied from is whole. The
    same run would come again at the end of the turn, and with one rule each broken turn counts
    once, wherever it broke. What shows that the model works is a turn decoded to an end, not a
    window taken in: most windows only wait for the next run.

Open questions the speech series has raised, each proposed in its pull request:

- Setup's fuzz target (`wp4/s1-speech-setup`). Section 4.7's table does not list `download_head`;
  an amendment should add it, and section 4.2 could name `curl` as what fetches the models.
- The Silero entry's revision. `v6.2` is a tag, which its owner can move. The SHA-256 makes a moved
  one fail, not pass, but a commit in the address would keep the download working.
- When the voice was last loaded again (`wp4/s1-speech-speaking`). At most once an hour, but the
  process that ends forgets it. Proposed: the run notes the time in the data folder, so a voice that
  breaks in a process's first hour is repaired at once. Until then an hour counts from the start.
- The rest of a clause whose voice fails in the middle (`wp4/s1-speech-speaking`). The core shows a
  clause's words only when it had no samples, so the part that was not spoken is neither heard nor
  shown. It is at most one clause. Proposed: a flag on `ClauseReady` that says it was cut short.
- The stub's file (`wp4/speech-stub`). Section 6.6 builds `eileen-speech --stub <file>` and no
  section says what the file holds. It is plain UTF-8 text, one turn a line (decision below);
  section 6.6 should say so in an amendment.
- The 5 s of silence above.
- A turn's maximum length: settled by amendment #739 (decision D98), which gives 120 s in BUILD.md
  section 2.2 step 2 and in section 2.8's End of turn row.
- Speech held through a call (`wp4/s1-speech-outbox`). The core marks a turn as heard during a call
  by when its events arrive. With a late start marked `replayed`, call speech held behind a late end
  stays private, but a command said just before the call whose words come after the call started is
  dropped as call speech. The loss is wider: after any app takes the microphone, even briefly,
  every turn whose start waits behind a late end or for room in the outbox is dropped too, a
  command said after the call included (pinned in
  `a_command_held_behind_a_late_end_after_a_call_goes_to_nobody_as_well`), until a turn the core
  did not mark as call speech ends. Late ends are likely when the recognizer is slow or hangs:
  this branch lets words come about 60 s after their end (the 120 s entry above). Privacy wins,
  so the stopgap stays: a missed command is the smaller harm than call speech reaching the brain.
  The real fix is in the core, and it is now needed before the first live run: the audio link
  passes each event frame's number on, and a turn counts as heard during a call when its start's
  frame is at or after the capture frame at which the microphone was taken. Until then the
  contract's comment on `SpeechStarted.replayed` ("began in a replayed audio frame") should also
  cover a start sent more than 250 ms after its frame, in an amendment.
- The run that opens a turn. Section 2.2 mints the ID at the first onset and says nothing of a
  minimum, and the listening part waits for 8 speech windows (256 ms) so clicks open no turn. A
  short answer whose voice activity lasts under 256 ms ("no", "stop") is then never heard, and
  every first partial, which the core's barge-in verdict reads, comes 256 ms later. Acceptance
  4's clips and the calibration's VAD offset are where the run's length should be measured
  before the engines land; a shorter run is a one-line change.
  First numbers (`wp4/s1-speech-vad`, clean synthetic voices): every "no", "stop" and "yes" from
  a warm memory gave a run of at least 8 windows, but some only just, so a quick or quiet word
  can fall short. That speaks for a run of 5 or 6 once real recordings can confirm it.
- What the recognizer's confidence is compared with (`wp4/s1-speech-transducer`). BUILD.md
  section 2.8's accent check records the "mean token confidence" and has 0.80 as a placeholder.
  The recognizer gives its least certain token instead (decision above), whose usual values are
  not known yet, so an amendment should say "the recognizer's confidence" and drop the 0.80. Until
  the 10th percentile is measured with the real model, nothing should act on the percent.
- What a middling end-of-turn score does (`wp4/s1-speech-smart-turn`). Section 2.8 knows only
  "complete" and "not complete". On the same eot-bench file, ending at once from 95 and after 600 ms
  of silence from 50 cuts off about as many hesitations as one bar at 90 (21.6% and 21.7%) with
  70 ms less waiting (552 and 624 ms); from 97, 19.6% at 587 ms. It needs no second run of the model.
  Proposed as an amendment of section 2.8's end-of-turn row, once the owner's recordings can
  check it.
- A number broken off ("my number is five five"). It ends on no continuation cue, and the model
  often calls it complete (numhold's 17% above, even at 90). numhold's rule on the transcript took
  the spoken numbers cut off at least once, at a bar of 50, from 28% to 5% in English (30% to 8%
  with Hindi) and held back 6% of real ends; its audio is read speech at 8 kHz. Proposed as a part of its
  own in `turn`.
- A turn dropped by a capture break. The contract has no event for it, so the core stays in
  its hearing phase until the next speech brings a new ID (above). An `EndOfTurn` reason for a
  lost turn, or a rule that the core leaves hearing on a ring overflow, would close it.
- A turn's audio when the core sends more than one source. The core's ring confirms through
  the frame an `EndOfTurn` carries, whichever source's turn ended, so a second source with a
  turn open would lose the audio before that frame on a restart. Nor do the core's turns tell
  sources apart: a `SpeechStarted` of one retires the turn it was hearing from another, whose end
  is then dropped. Only the PC microphone is sent today; both are the core's change once a second
  source arrives.
- Whether the core may pace its reads of PCM to playback. The speech end's 2 MiB bound above
  assumes it does not; the audio series' PCM part (#183, open) settles it on the core's side.

## Outcome

Open.
