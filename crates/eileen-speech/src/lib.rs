//! Eileen's speech process (BUILD.md sections 2.8, 3.3.7 and 4.2): voice activity, streaming
//! recognition, end of turn, synthesis with the phrase cache, voices and cloning, the speaker
//! check, the embedding model, and the speech pipe to the core. A lib and the `eileen-speech`
//! binary. WP4 builds it in parts; so far the process (`run`) and its pipe (`connect`, `pipe`),
//! listening (`stages`, `listen`, `silero`), the end of a turn (`turn`, `smart_turn`, `mel`), the
//! models (`models`, `setup`), a stand-in (`stub`), slow engines' joints (`lane`, `decoder`,
//! `synth`), the recognizer's `nemo_mel` and `transducer`, and plans.
//!
//! # Owns
//!
//! - The speech pipe of section 3.3.7 (length checked before any allocation), the plug-in
//!   traits `VoiceActivity`, `Recognizer`, `TurnDetector` and `Synth`, and every engine behind
//!   them, on ONNX Runtime through `ort` (`onnx`), on Windows, macOS and Linux x64.
//! - `models.toml`, `eileen-speech setup`, `bench`, `voice ...`, the transcript-injection stub
//!   mode ([`cli`]), and the fuzz entries `speech_frame` and `download_head` (`fuzz_entry`).
//!
//! # Does not own
//!
//! - Audio devices and echo cancellation (`eileen-audio`), the core's turn decisions
//!   (`eileen-core`), or dictation cleanup (`eileen-dictation`).
//!
//! # Invariants
//!
//! - Nothing is sent before the OS has named the pipe's server as the core (`connect::tests`).
//! - The `Hello` goes first on a connection; each frame sent carries the newest audio frame read
//!   (an event that waited for an engine, the one that caused it); a `Pong` goes only after the
//!   stages took the audio read with its `Ping`, and names a turn while one is open or opening.
//! - A connection ends on a frame the codec refuses, when an engine keeps failing, when the core
//!   takes no byte for 2 s while some wait, and when it sends nothing for 5 s while this end reads.
//!   While over 2 MiB waits for it, nothing is read, handed to the stages or pumped from them.
//! - Engines and reads take turns, and an engine's call that hangs stops the `Pong`s alone.
//! - The shipped `eileen` binary never links ONNX Runtime but runs this one (3.1, check 15).
//! - `onnx::library` opens ONNX Runtime by the full path of the file beside this binary, never by
//!   name, once, before any other call of `ort`, and only as 1.28.2 (by its commit, all its build
//!   text names); the error gives the path. Only a debug build may name another file, by
//!   `ORT_DYLIB_PATH`. Acceptance 9's check at start comes once the run loads an engine.
//! - No watermark stage runs with default settings (WP4 acceptance 11).
//! - No GPL component in a release build (owner answer 12; check 13's license list for crates,
//!   WP4 acceptance 11 for the native libraries).
//! - `turn::Turn` counts silence in the source's audio; one vote per pause ends a turn early only
//!   when the partial has words and does not end on a continuation cue; a break resets it all.
//! - A turn's ID is minted at the first window of the 8-window run that opens it; the recognizer
//!   hears only speech, each onset after up to 320 ms before it, and nothing between turns.
//! - `mel`'s features are within 1e-5 of `transformers`' Whisper extractor (`mel::tests`).
//! - A model is put in place, and given to an engine, only with the size and SHA-256 listed.
//! - `silero` clears its memory every 5 s, in quiet only; a window it fails on reads as the last.
//! - Nothing waits for `smart_turn`'s vote; without one of 90 percent only silence ends a turn.
//! - Only `setup` uses the network: after the user's yes, over HTTPS, from the hosts listed.
//!
//! # Boundaries
//!
//! - Called by the core through the pipe; started by `eileen-runtime` through the supervisor.
//! - May depend on `eileen-supervisor`, `eileen-rt`, `eileen-contracts`, `eileen-stdx` and
//!   `eileen-trace`; `ort`, which no build links or downloads, under the target table of Windows,
//!   macOS and Linux x64; `eileen-audio-win` under the Windows one.
//! - Must not depend on `eileen-core`, `eileen-runtime` or `eileen-audio`, which it reaches only
//!   over the pipe, or on rmcp, nor know vendor CLI flags (section 3.1); nor on any other `-win`
//!   or `-linux` crate, or on `ort` or `eileen-audio-win` outside those tables (check 15).
//! - Wire types: the speech pipe's frames and JSON bodies (`eileen-contracts::speech`).
//!
//! # Testing
//!
//! - Fast command: `cargo xtask test -p eileen-speech`.
//! - Layers: neutral unit tests (pipe on paused time, turn fusion, log-mel, the engines on fake
//!   networks, setup against a local server), two fuzz targets, model tests (`owner_pc::`).
//! - A bug here starts as a turn that ended early, a misheard name, or a frame over its maximum.
//!
//! # Traps
//!
//! - `ort`, called before `onnx::library` has opened the file, looks for a library by itself, and
//!   `System32` holds an older `onnxruntime.dll`; a library that failed to open it takes for open
//!   (`onnx::library`).
//! - Model tests and benchmarks take the exclusive build slot (section 6.1 rule 2).
//! - A stage call that blocks holds back the heartbeat: slow work goes on a thread (`lane`).
//!
//! # Logs and tracing
//!
//! - No spans yet: WP4's are in `eileen_trace::names` (docs/wp/WP4-voice.md says what is next).
//!
//! # Do not change without a decision record
//!
//! - The pipe's frame header, the model pins in `models.toml`, and the pinned ONNX Runtime.

#![forbid(unsafe_code)]

mod asr;
pub mod cli;
mod connect;
mod decoder;
mod engines;
#[doc(hidden)]
pub mod fuzz_entry;
mod kokoro;
mod lane;
mod listen;
mod mel;
#[cfg_attr(not(test), expect(dead_code, reason = "the engines load through it once wired"))]
mod models;
mod nemo_mel;
mod nemotron;
#[cfg(any(windows, target_os = "macos", all(target_os = "linux", target_arch = "x86_64")))]
mod onnx;
mod outbox;
mod phonemes;
mod pipe;
mod run;
mod setup;
#[cfg_attr(not(test), expect(dead_code, reason = "the run uses it once every engine is there"))]
mod silero;
#[cfg_attr(not(test), expect(dead_code, reason = "the run uses it once every engine is there"))]
mod smart_turn;
mod speaking;
mod stages;
mod stub;
mod synth;
mod transducer;
mod turn;
mod voice;
