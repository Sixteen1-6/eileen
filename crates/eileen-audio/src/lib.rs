//! Eileen's audio (BUILD.md sections 2.8 and 4.7): capture, playback and loopback, on Windows
//! through cpal at the endpoint's own rate (see Traps), on Linux through Eileen's client of the
//! audio server and on macOS through Core Audio, with no loopback there yet, echo cancellation in
//! the capture path with the loopback or Eileen's own PCM as the far-end reference, the 16 kHz
//! frames into the speech ring buffer and the core end of the speech pipe (decision D81), mute,
//! duck, pause and playback accounting, and the test sources and sinks. WP4 builds it in parts.
//!
//! # Owns
//!
//! - The audio [`component`]: capture, render and loopback (cpal only under the Windows target
//!   table, `eileen-audio-linux` under the Linux one, `eileen-audio-mac` under the macOS one, the
//!   logic around them neutral), sonora's AEC, resampling, the ring buffer, and every frame of the
//!   speech pipe, over connections taken from a [`SpeechTransport`].
//! - [`AudioSource`] and [`AudioSink`]: over the default devices (`device`; on Windows and Linux
//!   `microphone`, `speakers` and `loopback`, on macOS the first two), each with a device thread
//!   that keeps a stream open on whichever device is the default; and [`WavSource`],
//!   [`CaptureSink`] and [`RoomMixer`] on paced virtual time ([`Pace`]), and the in-memory speech
//!   transport (`fake`), so the end-to-end tests run without a sound card.
//! - Samples-played accounting, the energy barge-in fallback and the audio heartbeat; and a second
//!   component, [`elsewhere`], which tells the core when another program uses a microphone or
//!   plays, from looks that the operating system gives (macOS today).
//!
//! # Does not own
//!
//! - The endpoints, MMCSS and the Communications category (`eileen-audio-win`), the streams on
//!   Linux's audio server and `RealtimeKit` (`eileen-audio-linux`), the Core Audio calls and asking
//!   the user for the microphone on macOS (`eileen-audio-mac`), speech models
//!   (`eileen-speech`), the speech pipe's transport (`eileen-runtime`), or barge-in decisions
//!   (`eileen-core`).
//!
//! # Invariants
//!
//! - The audio callbacks allocate, free and log nothing (WP4's tests check it in test builds with
//!   `allocation-counter`, a dev-dependency; product builds carry no check, decision D82).
//! - Mute stops the capture stream within one buffer (WP4 acceptance 9 tests it), even while a
//!   write on the speech pipe waits: the component takes effects during every wait on the pipe,
//!   and after a mute writes no audio frame it had not begun (`tests/it/speech_pipe.rs`).
//! - A stopped device stream gives the component's callback nothing more, even if the driver
//!   hangs, and is closed, not only silenced: the microphone is let go of on a mute, and one that
//!   was still opening is not started, or is closed at once. A stop waits at most 50 ms for that
//!   (`device::tests`).
//! - A call's edge (`AudioCmd::MicElsewhere`) is answered with `VoiceEvent::MicElsewhereAt`,
//!   stamped with the `seq` the next captured frame takes when the command arrives, even while a
//!   write waits, and sent in the task that forwards the speech process's events, ahead of its
//!   next input, so it reaches the core before every event caused by that frame or a later one. A
//!   stamp the core's full queue refuses is sent again, never dropped (decision D107;
//!   `tests/it/speech_pipe/calls.rs`).
//! - A device that is lost, changed, failed, or quiet for a second is opened again with the same
//!   callback: at once, then after 0.25 s, doubling to 4 s, for as long as the stream is wanted.
//!   Opens that gave nothing no longer count once a device works. Every call into cpal, a Linux
//!   stream or Core Audio is made on the device thread, a panic there is a failed open, and a start
//!   never waits for a device (`device::tests`).
//! - A microphone the system keeps from Eileen is never opened, nor asked for: its stream's health
//!   and the log name the refusal, and it opens within 4 s of being allowed. One that gives exact
//!   zeros for 5 s is told from a quiet room, in both places too (`device::tests`,
//!   `capture::tests`).
//! - The core hears `Stalled` once when the speakers' device is lost and at the first PCM of each
//!   utterance until one is back, and `DeviceChanged` when another device has taken the sink's
//!   buffers; nothing of a stopped reply plays on it, a reply that was not stopped plays on, and
//!   one whose first PCM comes once a device is back plays whole (`tests/it/lost_device.rs`).
//! - While looks at other programs work, one that takes a microphone reaches the core within half a
//!   second, and a short alert sound does not count as playing. When they do not for five seconds,
//!   something counts as playing and the log tells the person so (`tests/it/elsewhere.rs`).
//! - Every accept, read and write on a speech connection has a deadline, and every queue of the
//!   memory transport a maximum (tests in `fake::tests`). A shipped binary never enables `fake`.
//! - On each new speech connection the component sends the latest `SetMode` and `SetHotwords`
//!   before any audio, then the commands held while none was up, then the ring's unconfirmed
//!   frames, then live ones; so a late connect, a restart and a reload each recognise a turn once,
//!   and an open turn again under a new turn ID (`tests/it/speech_pipe.rs`).
//! - The component never restarts anything: a broken connection, or one whose frame the codec
//!   refused, goes back to the transport, which only closes it (`tests/it/speech_pipe.rs`).
//! - Commands held while no connection is up are bounded (64), each one dropped past that logged
//!   (`tests/it/speech_pipe.rs`).
//! - The speech ring's capture callback and its reader share only an SPSC handoff (`rtrb`) and
//!   two atomics, the next `seq` and the count of frames lost. Loom models in `ring::concurrency`
//!   explore every order of those two under `cfg(loom)`; rtrb's own tests cover the handoff, and
//!   a test on real threads in the same module drives a 4-frame handoff through 10 000 frames.
//!   Its capture side allocates nothing (`allocation_counter::measure` in `ring::tests`).
//! - Every resampler conversion meets BUILD.md section 6.6's bar (capture flat within 0.1 dB to
//!   7 kHz and 60 dB down from 9 kHz; synthesis flat within 0.1 dB to 10 kHz, its images 60 dB
//!   down from 14 kHz), measured through `realfft` in `resample::tests`, which also check that
//!   buffers of any size lose no sample and that the downmix and conversions allocate nothing.
//! - The ring keeps every frame the speech process has not confirmed, up to 180 s, numbered from
//!   the core's start (decision D81); a mute empties it, so nothing captured before a mute is
//!   written after it (`ring::tests`).
//! - The speech process's PCM goes straight from the connection into playback, never through
//!   `Core::step` (section 3.3.7), and plays on `AudioConfig::playback` bit for bit as the
//!   interpolator gives it; `Duck`, `Unduck`, `Pause`, `Resume` and `Stop` reach playback from
//!   their effect, and `Played`, `Paused`, `Stopped` and `Drained` reach the core as
//!   `Input::Playback`, a `Stopped` with the exact samples played (`tests/it/playback_link.rs`).
//!   No `Drained` reaches the core between a clause's `ClauseReady` and its audio while that
//!   utterance is the newest, and one held for audio that never comes reaches it when the
//!   connection closes. A sink that was given and
//!   did not start reports `Stalled` at each utterance's first PCM and answers each `Stop` with
//!   `Stopped` at the first sample, so no reply holds the floor unheard. `PlayPhrase` and
//!   `Record`, W2 work, fail a `never!` soft assertion and are dropped with a logged reason,
//!   never silently (the same tests).
//! - Playback takes a duck or unduck in the next output callback (simulator invariant 2), even
//!   while a write on the speech pipe waits, since the component serves the five playback
//!   commands as they arrive; it stops a paused utterance at a sample and resumes it from exactly
//!   that sample, and never plays audio of a stopped utterance (`playback::tests`, and through the
//!   component `tests/it/playback_link.rs`). Its queues are bounded: a PCM frame that does not fit
//!   the sample or marker queue is refused and logged, and so is a new utterance past the live
//!   limit, an early pause past the ones it remembers and an event the player reports itself past
//!   the event limit; its render side allocates nothing
//!   (`allocation_counter::measure` in the same tests, and around every render callback the
//!   component gives a sink in `tests/it/playback_link.rs`).
//! - Echo cancellation runs on the speech pipe's 16 kHz mono in 10 ms chunks, against the
//!   loopback while it carries Eileen, her own PCM once she has sounded for 50 ms without it or
//!   while none runs, and bypassed (high-pass filter and noise suppression only) once the
//!   reference and her PCM have both been silent for 500 ms; the bypass leaves AEC3's state
//!   alone, so the next reply is cancelled from its first words (`aec::tests`). sonora allocates
//!   as it runs AEC3, so echo cancellation runs off the audio callbacks (`aec::tests` pins it).
//!   No NaN or infinite sample from a device reaches sonora (`aec::tests`).
//! - A component that both captures and plays takes the echo out of every frame before the ring
//!   stores it (`echo`): against the loopback while one is given and runs, and Eileen's own PCM,
//!   what the render callback handed the device, always; each reference placed by its device
//!   stamps on a 16 kHz timeline, so a chunk of microphone audio meets the reference of its own
//!   time however late the reader runs. A frame keeps its number and capture time and gains the
//!   capture flags, and leaves at most one frame (32 ms) late, two while a reference is waited
//!   for. The render and loopback callbacks only convert and queue it, allocating nothing
//!   (`echo::tests`, and the whole path in a room with open speakers in `tests/it`). The
//!   loopback's stream runs only while capture does.
//! - The energy barge-in fallback counts no speech while AEC3 learns the room (its first 3 s of
//!   sounding reference, and again after its reference changes), reports one onset per run of
//!   speech windows, at the third (`energy::tests`), and allocates nothing.
//!
//! # Boundaries
//!
//! - Called by `eileen-cli`, which builds the component and implements [`SpeechTransport`] over
//!   WP2's transport; WP2's tests use `fake`. Cross-crate items: [`SpeechTransport`],
//!   [`SpeechConnection`] and its halves and byte traits, [`AudioSource`], [`AudioSink`],
//!   [`AudioStream`] with its [`StreamHealth`] and [`Refusal`], `microphone` and `speakers`
//!   (Windows, Linux and macOS), `loopback` (Windows and Linux), Linux's `AudioThreads` for the
//!   three, [`AudioConfig`] with its [`SharedSource`] and [`SharedSink`], [`SetupError`], and the
//!   component of [`elsewhere`] with its `Look` and `Uses`, and on macOS its `programs`, the
//!   test audio `eileen run --audio-source wav:<file> --audio-sink capture:<file>` selects and
//!   other crates' tests use: [`WavClip`], [`WavSource`], [`CaptureSink`], [`RoomMixer`] with its
//!   speaker, microphone and loopback, [`RoomConfig`], [`Bed`] and [`BedSource`], [`Pace`], and
//!   `fake::played`, what playback hands a device for given synthesized samples. The component
//!   never names the pipe, spawns a process or sees the token.
//! - May depend on `eileen-platform`, `eileen-rt`, `eileen-contracts`, `eileen-stdx`,
//!   `eileen-trace`, `tracing`, `tokio` and `thiserror`; `eileen-audio-win` and `cpal` under the
//!   Windows target table, `eileen-audio-linux` under the Linux one and `eileen-audio-mac` under the
//!   macOS one; `rtrb` for the ring's and
//!   playback's handoffs, `hound` for WAV files, `sonora` for AEC3, noise suppression and the
//!   high-pass filter, and `loom` only under `cfg(loom)`. `realfft` (the resamplers' measurements)
//!   and `allocation-counter` (decision D82) are dev-dependencies, never outside
//!   `[dev-dependencies]`.
//! - Must not depend on `eileen-core`, `eileen-runtime`, `eileen-speech` (its own process) or
//!   rmcp, nor know vendor CLI flags (section 3.1); nor on any other `-win`, `-linux` or `-mac`
//!   crate, or on these outside their own target table (check 15).
//! - Wire types: the speech pipe's frames (`eileen-contracts::speech`).
//!
//! # Testing
//!
//! - Fast command: `cargo xtask test -p eileen-audio`.
//! - Layers: integration tests of the component's end of the speech pipe in
//!   `tests/it/speech_pipe.rs` (WP4 acceptance 15: a `WavSource` microphone and a scripted stand-in
//!   for the speech process over the memory transport, on paused tokio time: a late connect, a kill
//!   and a reload each recognising every command once, the latest mode and hotwords first, an
//!   overrun's break flag, mutes, the heartbeat and confirmation, a refused frame, the answers
//!   while no connection is up and the held commands' maximum, a write that misses its deadline, a
//!   command whose own write fails, the transport shutting down, a mute while a write waits, one
//!   `Pong` for a read's `Ping`s, and the logs of a clean stop, a dropped command, refused inputs
//!   and an overrun); integration tests of its playback in `tests/it/playback_link.rs` (a
//!   stand-in's PCM on a `CaptureSink` whose render callbacks run inside
//!   `allocation_counter::measure`, on paused tokio time: a reply's clauses bit for bit with
//!   `Played` and `Drained` at the core, a `Drained` held while an announced clause's audio is on
//!   its way and one released when the connection closes, a duck from the next output callback, a
//!   duck and a stop while a write waits, a pause and resume, a stop's exact position and the PCM
//!   refused after it, `PlayPhrase` and `Record` dropped and logged, and speakers that do not
//!   start reporting `Stalled` and `Stopped`), and in `tests/it/lost_device.rs` on the same rig (a
//!   device lost mid-reply, lost while nothing plays, back just before a reply, and changed
//!   mid-reply); unit tests for the devices over a host the tests play, on every OS
//!   (`device::tests`: each rate and the refused ones, a changed, lost, quiet, late, hanging and
//!   panicking device, one that opens and does nothing, the waits between opens on a manual clock,
//!   a mute and unmute, and the callbacks inside `allocation_counter::measure`), while of
//!   `device::wasapi`, the thin layer over cpal on Windows, only how it takes cpal's errors is
//!   tested yet, and of `device::pulse`, the one over the audio server's streams on Linux, how it
//!   raises their threads and takes their errors, losses and prebuffer, and no server or output
//!   device, while `device::coreaudio`, as thin over Core Audio, also runs on a Mac's own devices
//!   in its `owner_pc` tests; unit tests for
//!   the capture framing (`capture::tests`, a buffer that ends inside a device frame among them,
//!   and the callback inside `allocation_counter::measure`), the DSP, the ring's rules and the
//!   memory transport (paused tokio time), loom for the ring's shared atomics
//!   (`RUSTFLAGS="--cfg loom"`, with `--lib ring::concurrency`; no CI lane runs it yet, section 4.6
//!   plans one; without the flag the same models run once on a real thread), the test sources and
//!   sinks under paused tokio time (`wav::tests`, `room::tests`: a WAV round trip, the pacing, the
//!   read and capture limits, the room's delay and attenuation on an impulse, its loopback, and a
//!   room stopped and started again), playback over a `CaptureSink` under paused tokio time
//!   (`playback::tests`: each command, compared bit for bit with the interpolator over the whole
//!   clause), echo cancellation and the energy fallback over a 16 kHz `RoomMixer` with synthetic
//!   voices, music and a speech video, made bit for bit the same on every platform, with the
//!   loopback two chunks behind her stream (`aec::tests`: an ERLE floor against the loopback and
//!   against own PCM, after a handover once AEC3 has learned her PCM's delay afresh, and after a
//!   NaN, a near-end command's energy kept alone, over Eileen and over each bed, the reference
//!   switch to the chunk, the learning time, the flags, and no false onset in ten minutes of each
//!   bed, counted from a fresh canceller, in four runs of 153 s that each stay under the test
//!   profiles' time limit), the window assembly and the detector's rules (`energy::tests`), and
//!   device tests on the owner's PC under `desktop.lock`.
//! - A bug here starts as Eileen hearing herself, or a word lost at a buffer boundary.
//!
//! # Traps
//!
//! - Echo cancellation is bypassed after 500 ms of loopback silence and Eileen's own PCM becomes
//!   the reference: once her PCM has sounded for 50 ms since the loopback last did (or no
//!   loopback runs), the loopback does not carry her, so her PCM is the reference; once the
//!   reference and her PCM have both been silent for 500 ms, AEC3 is bypassed. While the
//!   loopback works the rules agree, since her voice is in it a buffer or two late. Starting
//!   from the bypass, AEC3 runs again in the first chunk that either sounds in.
//! - The playback flag is true of its own chunk: her PCM for it is at or over -60 dBFS. Her echo
//!   tail is the canceller's business, not the flag's.
//! - A device can hand over a NaN or infinite float. The canceller makes such a sample silence
//!   before sonora sees it, since AEC3 is never reset and one bad sample would spoil it for the
//!   rest of the process.
//! - The other-audio flag compares energies over 100 ms, not samples, since the loopback lags
//!   Eileen's own stream by a buffer or more on a real endpoint; so other audio quieter than her
//!   voice shows only in her pauses, which its 1 s hold bridges.
//! - The ring's break flag follows from the numbers: a frame carries it when its `seq` is not one
//!   more than the frame written before it on the connection, so a frame lost at the handoff, one
//!   dropped from a full store and one written to a connection that ended all show as gaps. Only a
//!   mute skips no number, so the first frame pulled after one is marked in the store, and keeps
//!   the flag when a later connection replays it.
//! - A frame's replayed flag is its age on the capture clock, which the ring estimates from the
//!   newest frame pulled plus 32 ms per number taken since; a mute forgets that clock, since the
//!   next source may start its own at zero.
//! - cpal opens WASAPI capture and loopback streams only at the endpoint's own rate, so a 44.1 kHz
//!   endpoint's microphone and echo reference both take Eileen's 160:441; only render streams get
//!   Windows' converter. The device sink always renders at 48 kHz through it, 44.1 kHz endpoints
//!   included, so a queued reply outlives a change of device (`device`'s doc has the reasons); the
//!   147:80 conversion serves sinks at 44.1 kHz, which only tests have. macOS works the same way,
//!   and a Bluetooth headset's microphone there often runs at 24 kHz, which takes a 2:3 of its own
//!   on macOS alone. A microphone at any other rate is refused, logged, and tried again; that is 8
//!   kHz too, which an older hands-free headset gives.
//! - macOS gives a microphone it keeps from Eileen as exact zeros, with no error, so silence alone
//!   never proves that a room was quiet. The user's permission belongs to the app macOS holds
//!   responsible: a build started from a terminal has the terminal's.
//! - A device source's format never changes: it converts in its own callback, so a framer behind
//!   it sees 16 kHz mono from every device. A change of device leaves a gap in capture that
//!   nothing marks: the frame being filled then holds samples from both sides of it.
//! - A device source's or sink's start succeeds with no device there. What the component sees of
//!   it is the stream's health, which counts buffers, so it also catches a driver call that never
//!   returns. Such a call holds that device's thread for good, and only a restart frees it.
//! - A speech connection's halves need a tokio runtime with its timer; a failed write leaves the
//!   stream inside a frame, so the writer refuses every later write and the connection goes back.
//! - A read on the speech connection that misses its deadline is not a failure, and the component
//!   closes nothing for silence: the core counts missed heartbeats (each `Pong` is one) and
//!   decides a restart, and during a reload it counts none until its load deadline passes.
//! - The component's pending accept, read and effect are owned futures kept across its loop's
//!   turns, so none is dropped part way; a read in flight when a write fails is awaited within
//!   its deadline, so the two halves rejoin before the connection goes back.
//! - A mute and the playback commands do not wait on the speech pipe. While a write, or a closing
//!   connection's last read, waits, the component keeps taking effects: a mute stops capture at
//!   once and drops any `SetCapture` parked before it, `Duck`, `Unduck`, `Pause`, `Resume` and
//!   `Stop` go to the player at once while playback runs (each an atomic store or a bounded queue
//!   operation, never parked, so they keep their order), and any other effect is parked, at most
//!   64, for the loop to serve in order after the wait; past 64 the loop takes no more effects
//!   until the wait ends, at most a write's 2 s deadline, mute and playback commands included.
//!   Audio goes a frame at a time under one
//!   deadline for the batch, so after a mute only the frame already begun is finished. A new wait
//!   on the pipe goes through the same race.
//! - A speech command frame's `span` is 0: an effect's envelope carries no span id, so the
//!   speech process cannot open `tts.synth` under the core's `speak` span until the plan says
//!   how one reaches this component.
//! - A capture buffer that ends inside a device frame loses that partial frame only: the framer
//!   takes whole device frames before it chunks, since the downmix refuses a chunk that is not
//!   whole frames.
//! - Tests turn on `fake` for the whole workspace's build: under resolver 3 a dev-dependency's
//!   features join the one library unit whenever test targets are built, and `eileen-cli` links
//!   that unit, so clippy over `--all-targets` never lints the shipped configuration. #174 amends
//!   section 4.6 to add the one check of it, a clippy run over libraries and binaries alone.
//! - Inputs the component sends carry zero for `seq`, `at` and `mono`: the runtime's input queue
//!   gives each its place in the replay order and its times.
//! - The test sources and sinks pace their buffers on the tokio clock and take their buffers'
//!   times from sample positions, so under paused tokio time a test's audio moves only when the
//!   test waits. Their callbacks run on a tokio task under the device's lock: a callback that
//!   stops its own stream deadlocks. A `CaptureSink`'s task runs from its first stream until the
//!   file is completed, writing silence while no stream runs, so no restart writes a long gap in
//!   one step.
//! - Playback's `samples_played` counts the clause's own 24 kHz samples, as `ClauseReady.samples`
//!   does, not the device's; and a paused utterance with audio left holds every utterance behind
//!   it, so the core stops one before it speaks the next.
//! - Playback's `Drained` means every sample queued so far for the utterance has played (the
//!   queue ran dry, or a later utterance began), as the core reads it, not that the reply is
//!   over: it comes once per dry spell, so more than once while synthesis is behind, and the
//!   utterance keeps taking audio after it. `SpeakDone` ends nothing here; only the core knows
//!   when a reply is closed.
//! - The render callback reports through a queue the component polls, not by waking it, since
//!   the callback may not block or allocate. The component takes those events on its 10 ms pump,
//!   which runs while capture does, and with capture off while playback has had something to do
//!   (audio queued, an event, a frame or a command) in the last 200 ms; the once-a-second report
//!   takes any later one. So a reply heard while muted still reaches the core within a pump, and
//!   a muted, silent component wakes once a second.
//! - The render stream runs from the component's start to its stop, silent while nothing is queued.
//!   A real endpoint's does too, so a reply's first sample waits for no device and every `Stop` is
//!   answered by the next callback; its cost is a callback each 10 ms, and an idle PC may not sleep
//!   while an audio stream runs (to be measured). It also keeps buffers on Windows' loopback,
//!   which has none while nothing plays and is opened again when it goes quiet. A sink at a rate
//!   playback cannot convert to, or one that does not start, leaves the component without
//!   playback, logged at warn: its PCM is dropped, the core hears `Stalled` at each utterance's
//!   first PCM (it stops the utterance) and `Stopped` at the first sample for each `Stop`. With no
//!   sink given at all, as in the stub runs, PCM is dropped and nothing is reported.
//! - The component relies on the speech process sending a clause's PCM before its `ClauseReady`,
//!   as `VoiceEvent::ClauseReady` says, since the player's filter of a stale `Drained` sees only
//!   audio already queued. Should a `ClauseReady` come first, or its PCM span reads the pump runs
//!   between, the component holds a `Drained` for that utterance until the announced samples have
//!   come, then drops it (the renderer reports the next dry spell) unless no audio was queued
//!   since; a later live utterance's audio or `ClauseReady`, a refused frame or a closed
//!   connection ends that wait, and a `Stop` drops the held `Drained`, since `Stopped` ends the
//!   utterance in the core. A `ClauseReady` of an utterance that takes no more audio, such as a
//!   late one of a stopped utterance, is ignored, and one with no samples is never waited for.
//!
//! # Logs and tracing
//!
//! - `channel.full` from the speech link, each with its running total as `times`, as every
//!   other emitter gives it: frames the ring dropped (`audio.speech.ring`, with the store's
//!   capacity) and inputs the core's queue refused (`core.inputs`, with the capacity the queue
//!   gave with its last refusal), each in the once-a-second report when its total changed; and
//!   a command held while no connection was up dropped past the queue's maximum
//!   (`audio.speech.held`), as it happens. A connection handed back logs its id and reason at
//!   warn, or at info when the component is stopping, a connection made at info, and each accept
//!   wait that ends with none at debug.
//! - Playback that did not start (a sink at a rate with no conversion, or one whose stream
//!   failed) at warn, with the error and the format; PCM refused for its rate at warn; PCM for an
//!   utterance that takes no more audio (stopped, or overtaken by a later one), PCM with no
//!   playback, and a playback command with no playback, each at debug.
//! - Each device by its kind (`device`: `microphone`, `speakers` or `loopback`), never by its
//!   endpoint's name: open at info, once a buffer has moved; lost at warn with the reason, or not
//!   opened at warn with the error, each once until the trouble changes or a buffer moves; and one
//!   that did not close within a stop's 50 ms at warn. A refused microphone is one that did not
//!   open, and its error names the refusal. A microphone that gives nothing for 2 s, or only exact
//!   zeros for 5 s, at warn, and one that is back, at info, come from the component, which a stuck
//!   driver does not hold. None from an audio callback.
//! - A `PlayPhrase` or `Record` effect, which the audio series does not serve, at warn with the
//!   command and the reason, beside the failed `never!` (`soft_assert.failed` once tracing runs).
//! - `channel.full` when playback drops something for want of room, each `channel` with its own
//!   `times`: a frame refused by the sample queue (`audio.playback`) or the marker queue
//!   (`audio.playback.markers`), a new utterance past the live limit
//!   (`audio.playback.utterances`), an early pause past the ones it remembers
//!   (`audio.playback.waiting`), a `Stopped` the player reports itself past the event limit
//!   (`audio.playback.reported`), and events its render side lost (`audio.playback.events`); all
//!   logged from the component's side, never inside the audio callback. WP4 reports the
//!   callbacks through the tick ring.
//!
//! # Do not change without a decision record
//!
//! - The sample rates and frame sizes of the speech pipe (devices at 48 or 44.1 kHz, and 24 kHz on
//!   macOS; 16 kHz 512-sample frames), and who owns which part of the pipe (D81).

#![forbid(unsafe_code)]

use std::fmt;
use std::sync::{Arc, Mutex};

use eileen_contracts::ports::Component;

mod aec;
mod capture;
#[cfg_attr(
    not(any(
        test,
        windows,
        target_os = "linux",
        all(target_os = "macos", target_arch = "aarch64")
    )),
    expect(dead_code, reason = "this OS has no devices behind it yet")
)]
mod device;
mod echo;
pub mod elsewhere;
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the component wires the energy fallback in a later part")
)]
mod energy;
#[cfg(any(test, feature = "fake"))]
pub mod fake;
mod link;
mod playback;
mod resample;
mod ring;

pub mod pace;
pub mod room;
pub mod stream;
#[cfg(test)]
mod testing;
pub mod transport;
pub mod wav;

#[cfg(any(windows, target_os = "linux"))]
pub use device::loopback;
#[cfg(any(windows, target_os = "linux", all(target_os = "macos", target_arch = "aarch64")))]
pub use device::{microphone, speakers};
#[cfg(target_os = "linux")]
pub use eileen_audio_linux::AudioThreads;
pub use pace::Pace;
pub use room::{Bed, BedSource, RoomConfig, RoomLoopback, RoomMixer, RoomSink, RoomSource};
pub use stream::{
    AudioError, AudioSink, AudioSource, AudioStream, CaptureCallback, CaptureInfo, Refusal,
    RenderCallback, RenderInfo, SetupError, StreamFormat, StreamHealth,
};
pub use transport::{
    AcceptError, ByteRead, ByteWrite, ConnectionError, ConnectionId, SpeechConnection,
    SpeechReader, SpeechTransport, SpeechWriter,
};
pub use wav::{CaptureSink, WavClip, WavSource};

/// A capture source the component and its creator share: the component starts and stops its
/// stream (mute stops it), and a test keeps a handle to the same source.
pub type SharedSource = Arc<Mutex<dyn AudioSource>>;

/// A playback sink the component and its creator share: the component starts its stream, and a
/// test keeps a handle to the same sink to read back what was played.
pub type SharedSink = Arc<Mutex<dyn AudioSink>>;

/// What the audio component reads at start.
#[derive(Clone, Default)]
pub struct AudioConfig {
    /// The speech process's connections; `None` runs without the speech pipe, as the stub and
    /// tests that need no speech process do.
    pub speech: Option<Arc<dyn SpeechTransport>>,
    /// Where the microphone's audio comes from: the endpoint (`microphone`, on Windows, Linux and
    /// macOS), or a test's [`WavSource`] or [`RoomMixer`] microphone. `None` captures nothing.
    pub capture: Option<SharedSource>,
    /// What the speakers play, everything this computer sounds: echo cancellation's far-end
    /// reference while it carries Eileen (`loopback`, on Windows and Linux, or a test's
    /// [`RoomMixer`] loopback). `None`, as on macOS, cancels against her own PCM alone, so other
    /// audio the computer plays is heard. Opened only while capture runs and she also speaks.
    pub loopback: Option<SharedSource>,
    /// Where Eileen's speech plays: the endpoint (`speakers`, on Windows, Linux and macOS), or a test's
    /// [`CaptureSink`] or [`RoomMixer`] speaker. `None` plays nothing, and the speech process's
    /// PCM is dropped.
    pub playback: Option<SharedSink>,
}

impl fmt::Debug for AudioConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AudioConfig")
            .field("speech", &self.speech.is_some())
            .field("capture", &self.capture.is_some())
            .field("loopback", &self.loopback.is_some())
            .field("playback", &self.playback.is_some())
            .finish()
    }
}

/// The audio component. It takes the audio and speech effect families: it captures into the
/// speech ring from its start, plays the speech process's PCM on `cfg.playback` and serves the
/// playback commands, and serves the speech pipe over the connections `cfg.speech` gives.
#[must_use]
pub fn component(cfg: &AudioConfig) -> Box<dyn Component> {
    Box::new(link::AudioComponent::new(
        cfg.speech.clone(),
        cfg.capture.clone(),
        cfg.loopback.clone(),
        cfg.playback.clone(),
    ))
}

#[cfg(test)]
mod tests {
    use eileen_contracts::core_io::EffectFamily;

    use super::{AudioConfig, component};

    #[test]
    fn the_component_takes_the_audio_and_speech_families() {
        let audio = component(&AudioConfig::default());
        assert_eq!(audio.name(), "audio", "its name");
        assert_eq!(audio.accepts(), [EffectFamily::Audio, EffectFamily::Speech], "its families");
    }
}
