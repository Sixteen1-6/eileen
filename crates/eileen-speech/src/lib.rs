//! Eileen's speech process (BUILD.md sections 2.8, 3.3.7 and 4.2): voice activity, streaming
//! recognition, end of turn, synthesis with the phrase cache, voices and cloning, the speaker
//! check, the embedding model, and the speech pipe to the core. A lib and the `eileen-speech`
//! binary. The [voice engine registry and command adapter](engine) work without native
//! libraries; the binary is a stub, saying it is not built yet, until WP4 wires the pipeline.
//!
//! The library's `turn` module combines detector votes with transcript cues and silence.
//!
//! # Owns
//!
//! - The speech pipe of section 3.3.7 (length checked before any allocation), the plug-in
//!   traits `VoiceActivity`, `Recognizer`, `TurnDetector` and [`engine::Synth`], and every
//!   engine behind them, through `sherpa-onnx` and `ort` under the Windows target table; the
//!   voice engine [`engine::Registry`] (decision D94) with its manifests, its selection by
//!   `voice.engines.<voice>` and the one adapter that runs an external engine's command.
//! - `models.toml`, `eileen-speech setup`, `bench`, `voice ...` and the transcript-injection
//!   stub mode ([`cli`]).
//! - The `speech_frame` fuzz target's entry (`fuzz_entry`).
//!
//! # Does not own
//!
//! - Audio devices and echo cancellation (`eileen-audio`), the core's turn decisions
//!   (`eileen-core`), or dictation cleanup (`eileen-dictation`).
//!
//! # Invariants
//!
//! - The shipped `eileen` binary never links ONNX Runtime: `eileen voice` and `eileen setup`
//!   run this binary through the supervisor (section 3.1's table keeps this crate out of
//!   `eileen-cli`'s row; check 15 keeps `ort` in the target tables section 4.1 allows).
//! - At start it checks that the loaded `onnxruntime.dll` sits beside the executable and reports
//!   1.28.2, and exits with a clear error otherwise (WP4 acceptance 9).
//! - No watermark stage runs with default settings (WP4 acceptance 11).
//! - No GPL component in a release build (owner answer 12; check 13's license list for crates,
//!   WP4 acceptance 11 for the native libraries).
//! - A voice setting selects only a registered manifest's engine and command
//!   (`engine::tests::a_voice_selects_only_a_registered_name`); audio after a deadline on the
//!   command never plays (`engine::command::tests::audio_ready_after_the_deadline_never_plays`).
//! - `turn::Turn` counts silence in the source's audio. One detector vote per pause can end
//!   a turn early only when the partial has words and ends without a continuation cue.
//!   A break in capture must reset the turn, including its audio and its vote.
//!
//! # Boundaries
//!
//! - Called by the core process through the pipe; started by `eileen-runtime` through the
//!   supervisor.
//! - May depend on `eileen-supervisor`, `eileen-rt`, `eileen-contracts`, `eileen-stdx` and
//!   `eileen-trace`; `eileen-audio-win`, `sherpa-onnx` and `ort` under the Windows target table.
//! - Must not depend on `eileen-core`, `eileen-runtime` or `eileen-audio`, which it reaches only
//!   over the pipe, or on rmcp, nor know vendor CLI flags (section 3.1); nor on any other `-win`
//!   or `-linux` crate, or on `sherpa-onnx`, `ort` or `eileen-audio-win` outside the Windows
//!   target table (check 15).
//! - Wire types: the speech pipe's frames and JSON bodies (`eileen-contracts::speech`), also on
//!   an engine command's stdio, and the TOML engine manifest (`speech::EngineManifest`).
//!
//! # Testing
//!
//! - Fast command: `cargo xtask test -p eileen-speech`.
//! - Layers: neutral unit tests on Linux (pipe protocol, turn fusion, log-mel, clause splitter,
//!   phrase cache, the engine registry, and the command adapter against a fake engine written
//!   in Rust on paused time), a supervised process test of an engine that exits, the
//!   `speech_frame` fuzz target, and model tests under the exclusive build slot.
//! - A bug here starts as a turn that ended early, a misheard name, or a frame over its maximum.
//!
//! # Traps
//!
//! - `System32` holds an older `onnxruntime.dll` the loader searches first; `ort`'s
//!   `copy-dylibs` puts the right one beside every test binary.
//! - Model tests and benchmarks take the exclusive build slot (section 6.1 rule 2).
//! - A command engine starts on its first utterance, in the tokio runtime that drives it. A
//!   paused-time test cannot run a real process: time jumps to the deadline while it waits.
//!
//! # Logs and tracing
//!
//! - WP4's spans `speech.segment`, `turn.detect` and `tts.synth` take their remote parent from
//!   the pipe's `TraceCtx`; none is built yet. A command engine logs as the supervisor's child
//!   `voice.engine`, with `deadline.passed` and one warn per lost connection ([`engine`]).
//!
//! # Do not change without a decision record
//!
//! - The pipe's frame header, the model pins in `models.toml`, and the espeak-free build.

#![forbid(unsafe_code)]

#[expect(dead_code, reason = "later speech stages consume the turn decisions and model reports")]
mod turn;

pub mod cli;
pub mod engine;
#[doc(hidden)]
pub mod fuzz_entry;
