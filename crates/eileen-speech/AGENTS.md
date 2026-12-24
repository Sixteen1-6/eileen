# eileen-speech

The speech process: voice activity, recognition, end of turn, synthesis, voices and cloning, the
speaker check and the speech pipe (BUILD.md sections 2.8, 3.3.7 and 4.2). WP4 owns it. Read the
crate doc in `src/lib.rs` first; this file adds the rules only this folder has.

## Why this folder has its own rules

This crate opens a native library (ONNX Runtime) and loads model files of hundreds of megabytes, so
its model tests need the pinned library, the pinned models and the whole PC. Building, linting and
every other test need none of them.

## Rules

- `ort` sits only under the target table of Windows, macOS and Linux x64 and links nothing:
  `onnx::library::open` opens the library by its full path, once, and refuses any build but the
  pinned one. Every way to a session in `onnx` calls it first; never call `ort` before it, or
  `ort` looks for a library by itself and finds the older `onnxruntime.dll` of `System32`.
- `cargo xtask fetch-native` fetches and verifies the pinned archive, and every cargo run through
  `cargo xtask` then points `ORT_DYLIB_PATH` at the library in it. Only debug builds read that; a
  release build opens the file beside its own program and nothing else.
- A test that opens the library says it was skipped where nobody fetched it, and fails under CI.
- Models are listed in `models.toml` with URL, size, SHA256, license and residency, downloaded by
  `eileen-speech setup` into the data folder and verified. Never commit a model file.
- Any test or benchmark that loads a speech model takes every build slot (`--exclusive`), in a
  `owner_pc::` module when it needs the owner's PC.
- Consented recordings of the owner's or anyone's voice are never committed; test fixtures are
  synthetic or stock audio with a recorded license.
- No GPL component in a release build (owner answer 12): of the pinned archives a release takes
  ONNX Runtime alone, never `sherpa-onnx-c-api.dll`, which holds espeak-ng. No watermark stage runs
  with default settings.
- The neutral logic (the pipe protocol, turn fusion, the log-mel, the clause splitter, the phrase
  cache) is tested on Linux; the pipe checks a frame's length before it allocates.
