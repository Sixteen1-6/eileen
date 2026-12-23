//! The test routes of `eileen run` (BUILD.md sections 3.5 and 4.7, "End to end without a sound
//! card or credentials"): what its flags put in place of a sound card, the speech models and the
//! claude CLI, read and checked before anything of the run is made; and what the run plays through
//! with no flag for it.
//!
//! - **Asked for, never found.** Only a flag on this run's command line opens a route: no
//!   setting, environment variable or file in the data folder does. A stub needs `--data-dir`
//!   too, so a scripted conversation never lands among the user's own, and the transcript stub
//!   needs a recording, since beside a live microphone any noise would speak its next line. The
//!   command line (`RunArgs`) refuses the rest, and `eileen_runtime::cli::run` a stub in a
//!   folder a run without `--data-dir` would use, with this terminal's variables or without.
//! - **Nothing weaker.** Each route swaps one end and keeps everything between: the same audio
//!   component, speech process, pipe, tokens, caller checks, session registry and harness.
//! - **Checked first.** A missing or wrong file ends the run at its start with the flag and the
//!   reason, never the path, before a port or a pipe is made. That includes a recording the run
//!   would hear nothing of (an empty one, or one at a rate the audio component does not convert),
//!   a line a stub does not take, and a capture whose folder is not there.
//! - **Made last.** [`read`] writes nothing. [`Routes::make`] makes the run's files once the
//!   servers and the speech parts are made: a copy of what was read, which each start of a stub
//!   plays, and the capture. Where the OS has pipes for Eileen the run holds the owner's by then,
//!   so one refused because another Eileen holds it changes nothing that one plays, and leaves
//!   only its log (`tests::a_second_run_refused_changes_nothing_the_first_one_plays`,
//!   `it::run::e2e::a_run_refused_for_a_pipe_makes_no_capture_and_no_copy`). What only making a
//!   file shows, as a full disk does, ends the run there, before any component starts.
//! - **A capture replaces nothing.** Its path must be free when the flags are read and again when
//!   it is made, so it is never an earlier capture, a file the run reads, one of its copies, or a
//!   named pipe, whose open would wait; the same command run again needs another name, or the old
//!   file gone.
//! - **In the log.** One `test.route` warning names each flag in use.
//! - **The speakers.** On Linux a run given no `--audio-sink` plays through the default speakers,
//!   which are the real part, so no `test.route` names them. [`Routes::make`] makes them after the
//!   run's files, so a refused run has none, and making them opens nothing: the audio component
//!   does as it starts, and with no audio server or no device the run goes on unheard. They stay
//!   open, silent, for as long as the run does (docs/wp/WP10-linux/run-speakers-linux.md says what
//!   that costs). No run is given its microphone yet, nor one on another OS its speakers.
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
    AudioError, CaptureSink, Pace, SharedSink, SharedSource, StreamFormat, WavClip, WavSource,
};
use eileen_harness::models::PROBE_FOLDER;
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

/// The rates of a recording the audio component takes: the speech process's own, and the two it
/// converts. At any other it logs that the capture did not start, and the run hears nothing.
const HEARD_HZ: [u32; 3] = [16_000, 44_100, 48_000];

/// The largest text file a stub reads, as `eileen-stub-harness` has it.
const MAX_TEXT_BYTES: u64 = 64 * 1024 * 1024;

/// The longest line the speech process's stub takes, as `eileen-speech` has it.
const MAX_LINE_BYTES: usize = 4_096;

/// The copy of the transcripts, in Eileen's `run` folder.
const TRANSCRIPTS: &str = "stub-speech.txt";

/// What a run uses in place of real parts, none in a normal run, and what it plays through.
#[derive(Debug, Default)]
pub struct Routes {
    /// The audio component's two ends. [`Routes::make`] adds the one it plays through.
    pub sound: Sound,
    /// What the speech process hears.
    pub transcripts: Option<Transcripts>,
    /// What plays the claude CLI.
    pub stub: Option<Stub>,
    /// Where the capture goes.
    captured: Option<PathBuf>,
}

impl Routes {
    /// Makes the run's files: the stubs' copies, then the capture. Without a capture, a run on
    /// Linux then gets the default speakers, which nothing opens before the audio component
    /// starts.
    ///
    /// # Errors
    ///
    /// [`CliError::Wiring`] naming the flag, when its file cannot be made, or the capture would
    /// now replace something, one of the copies included.
    pub fn make(&mut self) -> Result<(), CliError> {
        if let Some(Transcripts { copy, said }) = &self.transcripts {
            put(copy, said).map_err(uncopied(SPEECH))?;
        }
        if let Some(stub) = &self.stub {
            stub.place(PROBE_FOLDER).map_err(uncopied(HARNESS))?;
        }
        self.sound.playback = self.captured.as_deref().map(sink).transpose()?;
        #[cfg(target_os = "linux")]
        self.sound.playback.get_or_insert_with(eileen_audio::speakers);
        Ok(())
    }
}

/// The words the speech process hears, a turn a line, as they were read.
pub struct Transcripts {
    /// Where the process reads them, a full path.
    pub copy: PathBuf,
    said: String,
}

/// Shows neither the words nor a path, which can name the user.
impl fmt::Debug for Transcripts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Transcripts").field("bytes", &self.said.len()).finish_non_exhaustive()
    }
}

/// Where the audio component captures and plays. Without a flag it captures nothing, and plays
/// through the default speakers on Linux and nowhere on any other OS, until the run is given the
/// real microphone, and the speakers there.
#[derive(Default)]
pub struct Sound {
    /// The recording that stands in for the microphone.
    pub capture: Option<SharedSource>,
    /// The file that stands in for the speakers, or on Linux the speakers.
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

/// Reads the routes `args` ask for, for a run over the data folder `data_dir`, and writes
/// nothing. `eileen` names this process's executable, beside which the stub harness is looked for.
///
/// # Errors
///
/// [`CliError::Wiring`] naming the flag whose value has another form, whose file is missing,
/// cannot be read or holds something else, or whose capture has no folder or would replace
/// something.
pub fn read(
    args: &RunArgs,
    data_dir: &Path,
    eileen: impl FnOnce() -> io::Result<PathBuf>,
) -> Result<Routes, CliError> {
    let recording = args.audio_source.as_deref().map(|v| named(SOURCE, v, "wav:")).transpose()?;
    let captured = args.audio_sink.as_deref().map(|v| named(SINK, v, "capture:")).transpose()?;
    let capture = recording.map(source).transpose()?;
    captured.map(free).transpose()?;
    let transcripts =
        args.stub_speech.as_deref().map(|file| transcripts(file, data_dir)).transpose()?;
    let stub = args
        .stub_harness
        .as_deref()
        .map(|script| Stub::prepare(script, data_dir, eileen))
        .transpose()?;
    for (flag, used) in [
        (SOURCE, capture.is_some()),
        (SINK, captured.is_some()),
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
    let sound = Sound { capture, playback: None };
    Ok(Routes { sound, transcripts, stub, captured: captured.map(Path::to_path_buf) })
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
    let unheard = |error| refused(SOURCE, audio_reason(&error));
    let clip = WavClip::read(path).map_err(unheard)?;
    if clip.samples().is_empty() {
        return Err(refused(SOURCE, "its file holds no sound"));
    }
    if !HEARD_HZ.contains(&clip.format().sample_rate_hz) {
        return Err(refused(SOURCE, "its rate is none of 16, 44.1 and 48 kHz"));
    }
    let source = WavSource::new(clip, Pace::RealTime).map_err(unheard)?;
    Ok(Arc::new(Mutex::new(source)))
}

/// Refuses a capture at `path` when something is there, or its folder is not.
fn free(path: &Path) -> Result<(), CliError> {
    // A link counts whether or not it leads anywhere: the capture would follow it.
    if fs::symlink_metadata(path).is_ok() {
        return Err(refused(SINK, "something is already at its path"));
    }
    let full = std::path::absolute(path).unwrap_or_default();
    if !full.parent().is_some_and(Path::is_dir) {
        return Err(refused(SINK, "its folder is not there"));
    }
    Ok(())
}

/// The capture at `path`, made here.
fn sink(path: &Path) -> Result<SharedSink, CliError> {
    free(path)?;
    let sink = CaptureSink::create(path, CAPTURED, Pace::RealTime)
        .map_err(|error| refused(SINK, audio_reason(&error)))?;
    Ok(Arc::new(Mutex::new(sink)))
}

/// The transcripts at `path`, which must hold a line to hear and none the speech process
/// refuses, for a run over the data folder `data_dir`. The process reads them at each of its
/// starts, so it is given a copy of what was checked.
fn transcripts(path: &Path, data_dir: &Path) -> Result<Transcripts, CliError> {
    let said = text(SPEECH, path)?;
    // As `eileen-speech` reads it: Windows' Notepad can put a byte order mark first.
    let mut lines = said.strip_prefix('\u{feff}').unwrap_or(&said).lines().map(str::trim);
    if let Some(index) = lines.clone().position(|line| line.len() > MAX_LINE_BYTES) {
        let line = index.saturating_add(1);
        let reason = format_args!("line {line} is longer than {MAX_LINE_BYTES} bytes");
        return Err(refused(SPEECH, reason));
    }
    if lines.all(str::is_empty) {
        return Err(refused(SPEECH, "its file holds no line to hear"));
    }
    let copy = runs(data_dir).map_err(uncopied(SPEECH))?.join(TRANSCRIPTS);
    Ok(Transcripts { copy, said })
}

/// Eileen's `run` folder in the data folder `data_dir`: a full path, since a stub may run in
/// another folder.
fn runs(data_dir: &Path) -> io::Result<PathBuf> {
    Ok(std::path::absolute(data_dir)?.join("run"))
}

/// Writes `text` to the file `copy`, whose folder is made when it is not there.
fn put(copy: &Path, text: &str) -> io::Result<()> {
    copy.parent().map_or(Ok(()), fs::create_dir_all)?;
    fs::write(copy, text)
}

/// The refusal of `flag` because the copy of its file could not be written.
fn uncopied(flag: &str) -> impl Fn(io::Error) -> CliError {
    move |error| refused(flag, format_args!("its copy cannot be written ({})", error.kind()))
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
