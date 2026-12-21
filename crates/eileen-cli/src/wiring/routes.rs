//! The test routes of `eileen run` (BUILD.md sections 3.5 and 4.7, "End to end without a sound
//! card or credentials"): what its flags put in place of a sound card, the speech models and the
//! claude CLI, read and checked before anything of the run is made.
//!
//! - **Asked for, never found.** Only a flag on this run's command line opens a route: no
//!   setting, environment variable or file in the data folder does. A stub needs `--data-dir`
//!   too, so a scripted conversation never lands among the user's own, and the transcript stub
//!   needs a recording, since beside a live microphone any noise would speak its next line. The
//!   command line (`RunArgs`) refuses the rest.
//! - **Nothing weaker.** Each route swaps one end and keeps everything between: the same audio
//!   component, speech process, pipe, tokens, caller checks, session registry and harness.
//! - **Checked first.** A missing or wrong file ends the run at its start with the flag and the
//!   reason, never the path, before a port or a pipe is made. The capture is made last, so a run
//!   that is refused leaves an earlier capture as it was, and it is never a file the run reads.
//! - **In the log.** One `test.route` warning names each flag in use.
//!
//! Prior art read, ideas only: Pipecat's evaluations (`src/pipecat/evals/suite.py` and
//! `transport.py`, `src/pipecat/runner/run.py`, commit f5ebf3e39d), the fakes of `livekit/agents`
//! (`tests/fake_session.py`, commit 8be63d8b8f), Home Assistant's debug recordings
//! (`homeassistant/components/assist_pipeline/run.py`, commit e9d82199c0) and Zed's fake model
//! (`crates/language_model/src/registry.rs` and `crates/zed_env_vars`, commit 424843ec7f).
//! docs/wp/WP2-runtime.md says what was taken and what is better here.

use std::fs::{self, File};
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::{error::Error as _, fmt};

use eileen_audio::{
    AudioError, CaptureSink, Pace, SharedSink, SharedSource, StreamFormat, WavSource,
};
use eileen_runtime::cli::{CliError, RunArgs};
use eileen_trace::names;

pub mod stub;

use stub::Stub;

const SOURCE: &str = "--audio-source";
const SINK: &str = "--audio-sink";
const SPEECH: &str = "--stub-speech";
const HARNESS: &str = "--stub-harness";

/// The format a capture is written in: the rate of a common endpoint, so Eileen's 24 kHz voice
/// passes the resampler as it would for a sound card, and one channel, since it is one voice.
const CAPTURED: StreamFormat = StreamFormat { sample_rate_hz: 48_000, channels: 1 };

/// The largest text file a stub reads, as `eileen-stub-harness` has it.
const MAX_TEXT_BYTES: u64 = 64 * 1024 * 1024;

/// What a run uses in place of real parts. A normal run's is empty.
#[derive(Debug, Default)]
pub struct Routes {
    /// The audio component's two ends.
    pub sound: Sound,
    /// The file whose lines the speech process hears, a full path.
    pub transcripts: Option<PathBuf>,
    /// What plays the claude CLI.
    pub stub: Option<Stub>,
}

/// Where the audio component captures and plays; neither without a flag, until WP4 builds the
/// endpoints.
#[derive(Default)]
pub struct Sound {
    /// The recording that stands in for the microphone.
    pub capture: Option<SharedSource>,
    /// The file that stands in for the speakers.
    pub playback: Option<SharedSink>,
}

impl fmt::Debug for Sound {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Sound")
            .field("capture", &self.capture.is_some())
            .field("playback", &self.playback.is_some())
            .finish()
    }
}

/// Reads the routes `args` ask for, for a run over the data folder `data_dir`. `eileen` names
/// this process's executable, beside which the stub harness is looked for.
///
/// # Errors
///
/// [`CliError::Wiring`] naming the flag whose value has another form, or whose file is missing,
/// cannot be read or made, or holds something else.
pub fn read(
    args: &RunArgs,
    data_dir: &Path,
    eileen: impl FnOnce() -> io::Result<PathBuf>,
) -> Result<Routes, CliError> {
    let recording = args.audio_source.as_deref().map(|v| named(SOURCE, v, "wav:")).transpose()?;
    let captured = args.audio_sink.as_deref().map(|v| named(SINK, v, "capture:")).transpose()?;
    let capture = recording.map(source).transpose()?;
    let transcripts = args.stub_speech.as_deref().map(transcripts).transpose()?;
    let stub = args
        .stub_harness
        .as_deref()
        .map(|script| Stub::prepare(script, data_dir, eileen))
        .transpose()?;
    let inputs = [recording, args.stub_speech.as_deref(), args.stub_harness.as_deref()];
    let playback = captured.map(|path| sink(path, &inputs)).transpose()?;
    for (flag, used) in [
        (SOURCE, capture.is_some()),
        (SINK, playback.is_some()),
        (SPEECH, transcripts.is_some()),
        (HARNESS, stub.is_some()),
    ] {
        if used {
            tracing::warn!(
                name: names::TEST_ROUTE,
                flag,
                "a test's part stands in for a real one in this run",
            );
        }
    }
    Ok(Routes { sound: Sound { capture, playback }, transcripts, stub })
}

/// The refusal of `flag` for `reason`, which never holds a path.
fn refused(flag: &str, reason: impl fmt::Display) -> CliError {
    CliError::Wiring(format!("{flag}: {reason}"))
}

/// The file `value` names after `form`.
fn named<'v>(flag: &str, value: &'v str, form: &str) -> Result<&'v Path, CliError> {
    match value.strip_prefix(form) {
        Some(file) if !file.is_empty() => Ok(Path::new(file)),
        Some(_) | None => Err(refused(flag, format_args!("it takes `{form}<file>`"))),
    }
}

/// The recording at `path`, played at the speed it was made.
fn source(path: &Path) -> Result<SharedSource, CliError> {
    regular(SOURCE, path)?;
    let source = WavSource::open(path, Pace::RealTime)
        .map_err(|error| refused(SOURCE, audio_reason(&error)))?;
    Ok(Arc::new(Mutex::new(source)))
}

/// A new capture at `path`, unless it is one of the run's `inputs`.
fn sink(path: &Path, inputs: &[Option<&Path>]) -> Result<SharedSink, CliError> {
    // A file that is not there yet has no canonical path, and is none of the inputs.
    if let Ok(there) = fs::canonicalize(path)
        && inputs.iter().flatten().any(|input| fs::canonicalize(input).is_ok_and(|p| p == there))
    {
        return Err(refused(SINK, "it names a file this run reads"));
    }
    let sink = CaptureSink::create(path, CAPTURED, Pace::RealTime)
        .map_err(|error| refused(SINK, audio_reason(&error)))?;
    Ok(Arc::new(Mutex::new(sink)))
}

/// The full path of the transcripts at `path`, which must hold a line to hear. The speech
/// process, which may run in another folder, reads it again and checks each line.
fn transcripts(path: &Path) -> Result<PathBuf, CliError> {
    if text(SPEECH, path)?.trim().is_empty() {
        return Err(refused(SPEECH, "its file holds no line to hear"));
    }
    std::path::absolute(path).map_err(|error| refused(SPEECH, unread(&error)))
}

/// The text of the file at `path`, for `flag`.
fn text(flag: &str, path: &Path) -> Result<String, CliError> {
    regular(flag, path)?;
    let read = |error: io::Error| refused(flag, unread(&error));
    let mut text = String::new();
    let file = File::open(path).map_err(read)?;
    let took = file.take(MAX_TEXT_BYTES.saturating_add(1)).read_to_string(&mut text);
    if u64::try_from(took.map_err(read)?).unwrap_or(u64::MAX) > MAX_TEXT_BYTES {
        return Err(refused(flag, "its file is too large"));
    }
    Ok(text)
}

/// Refuses anything but a regular file: opening a named pipe would hold the start up.
fn regular(flag: &str, path: &Path) -> Result<(), CliError> {
    match fs::metadata(path) {
        Ok(found) if found.is_file() => Ok(()),
        Ok(_) => Err(refused(flag, "it names no file")),
        Err(error) => Err(refused(flag, unread(&error))),
    }
}

fn unread(error: &io::Error) -> String {
    format!("its file cannot be read ({})", error.kind())
}

/// An audio error with what caused it, since its own words name the kind of failure only.
fn audio_reason(error: &AudioError) -> String {
    match error.source() {
        Some(cause) => format!("{error} ({cause})"),
        None => error.to_string(),
    }
}

#[cfg(test)]
mod tests;
