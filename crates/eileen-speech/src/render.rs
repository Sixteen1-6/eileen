//! `eileen-speech voice render` (BUILD.md sections 2.8 and 3.5): says a text in a voice, into a
//! WAV file, out loud, or both.
//!
//! It loads the voice alone: no recognizer, no ONNX Runtime and no pipe, so it runs beside an
//! Eileen that is up. It uses no network. The whole text is made before anything is written or
//! played, so a text whose model fails leaves no file and says nothing. `ptts` cuts a text into
//! sentences itself, so a long one needs no clauses here.
//!
//! **Playing** is the system's own player, as `setup` fetches with the system's own `curl`: this
//! crate may not use `eileen-audio` (BUILD.md section 3.1). macOS has `afplay`; no other system
//! has one here yet, and `--play` says so before anything loads. The player runs in a process
//! group of its own, which Ctrl+C does not reach, so the stop signals are heard here and end it.
//! Without `--out` what it plays is a file only this user can read, removed when it is over.
//!
//! **Windows** may slow down a process that has no window, so this one opts itself out as it
//! starts (BUILD.md section 2.1 rule 6). It keeps no log, so a refusal is said on stderr.
//!
//! **The watermark** of `voice.watermark_exports` is not built, and nothing reads the user's
//! settings yet, so no file carries one. Whoever builds either has to mark what `--out` writes.
//!
//! # Prior art
//!
//! kyutai-labs/pocket-tts `pocket_tts/main.py` (`generate`, at 796abfa0) streams its sound into a
//! file as it is made and plays nothing. Taken: one command that loads the voice, speaks and ends.
//! Better here: a model that fails part way leaves no half a file, and it can be heard at once.

use std::fs::{self, File};
use std::io::{self, BufWriter, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use std::{env, process};

use eileen_stdx::clock::{Clock, SystemClock};
use eileen_supervisor::qos::opt_out_of_ecoqos;
use eileen_supervisor::{ChildClass, ChildSpec, SupervisorError, spawn};
use tokio::io::AsyncReadExt as _;

use crate::cli::RenderArgs;
use crate::engines::StartError;
use crate::lane::Beat;
use crate::models::{self, ModelError};
use crate::phonon::{self, OpenError, Options, Phonon};
use crate::setup::data_folder;
use crate::synth::{Clause, Stop, Synth, SynthError};

/// The rate a [`Synth`] speaks at.
const RATE: u32 = 24_000;

/// What a player may take beyond the sound's own length, to open a device that sleeps.
const PLAYER_SLACK: Duration = Duration::from_secs(30);

/// The most kept of what a player says went wrong.
const MAX_SAID: u64 = 300;

/// Why a text was not rendered or not played.
#[derive(Debug, thiserror::Error)]
pub(crate) enum RenderError {
    #[error("cannot find Eileen's data folder, which holds the speech models: set EILEEN_DATA_DIR")]
    NoDataFolder,
    #[error("`--play` works on macOS only so far; write a file with `--out` instead")]
    NoPlayer,
    #[error("there is no voice of that name; the voice there is: {0}")]
    NoVoice(String),
    #[error("{0}")]
    Missing(#[from] StartError),
    #[error("{0}")]
    List(#[from] ModelError),
    #[error("{0}")]
    Open(#[from] OpenError),
    #[error("{0}")]
    Synth(#[from] SynthError),
    #[error("the text has nothing to say")]
    Nothing,
    #[error("{} could not be written: {source}", path.display())]
    Write { path: PathBuf, source: io::Error },
    #[error("the OS gave no random bytes")]
    Random,
    #[error("the process could not start its threads: {0}")]
    Runtime(io::Error),
    #[error("{0}")]
    Player(#[from] SupervisorError),
    #[error("the sound could not be played: {0}")]
    Unplayed(String),
    #[error("stopped before the end")]
    Stopped,
}

/// Runs `eileen-speech voice render`.
pub(crate) fn run(args: &RenderArgs) -> Result<(), RenderError> {
    if let Err(error) = opt_out_of_ecoqos() {
        // Said or not, it goes on: only slower.
        drop(writeln!(io::stderr().lock(), "Windows may slow this down: {error}"));
    }
    let player =
        if args.play { Some(Player::of_this_system().ok_or(RenderError::NoPlayer)?) } else { None };
    known(args.voice.as_deref())?;
    let models =
        data_folder(|name| env::var_os(name)).ok_or(RenderError::NoDataFolder)?.join("models");
    let files = phonon::pins()?.into_values().map(|model| models.join(model.file));
    let missing: Vec<PathBuf> = files.filter(|file| !file.is_file()).collect();
    if !missing.is_empty() {
        return Err(StartError::Missing(missing).into());
    }
    let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
    let mut phonon = Phonon::open(&models, Options::default(), &*clock)?;
    let sound = spoken(&mut phonon, &args.text.0, &Beat::new(clock))?;
    drop(phonon);

    if let Some(out) = &args.out {
        let file = File::create(out);
        written(file, &sound).map_err(|source| RenderError::Write { path: out.clone(), source })?;
    }
    let Some(player) = player else { return Ok(()) };
    let runtime = eileen_rt::runtime::build("eileen-play", Some(1), 1);
    let runtime = runtime.map_err(RenderError::Runtime)?;
    let within = length(&sound).saturating_add(PLAYER_SLACK);
    if let Some(out) = &args.out {
        runtime.block_on(player.play(out, within))
    } else {
        let passing = Passing::new(&env::temp_dir(), &sound)?;
        runtime.block_on(player.play(&passing.0, within))
    }
}

/// Refuses a voice that is not there. The one there is has the name of its file in `models.toml`.
fn known(voice: Option<&str>) -> Result<(), RenderError> {
    let file = PathBuf::from(models::listed("phonon-voice")?.file);
    let name = file.file_stem().unwrap_or_default().to_string_lossy();
    match voice {
        Some(voice) if !voice.eq_ignore_ascii_case(&name) => {
            Err(RenderError::NoVoice(name.into_owned()))
        }
        _ => Ok(()),
    }
}

/// All of `text` in the default voice.
fn spoken(synth: &mut impl Synth, text: &str, beat: &Beat) -> Result<Vec<i16>, RenderError> {
    let clause = Clause { text: text.to_owned(), voice: String::new(), ids_max: usize::MAX };
    let mut sound = Vec::new();
    synth.say(&clause, beat, &Stop::default(), &mut |samples, _| {
        sound.extend(samples);
        true
    })?;
    if sound.is_empty() { Err(RenderError::Nothing) } else { Ok(sound) }
}

/// How long `sound` plays.
fn length(sound: &[i16]) -> Duration {
    let samples = u64::try_from(sound.len()).unwrap_or(u64::MAX);
    Duration::from_secs(samples.div_ceil(u64::from(RATE)))
}

/// Writes `sound` to `file` as a mono 16-bit WAV file.
fn written(file: io::Result<File>, sound: &[i16]) -> io::Result<()> {
    let mut out = BufWriter::new(file?);
    ptts::wav::write_pcm_as_wav(&mut out, sound, RATE, 1)?;
    out.flush()
}

/// A WAV file only this user can read, there for as long as this lives.
struct Passing(PathBuf);

impl Passing {
    fn new(folder: &Path, sound: &[i16]) -> Result<Self, RenderError> {
        let mut random = [0; 8];
        getrandom::fill(&mut random).map_err(|_| RenderError::Random)?;
        let name = format!("eileen-say-{}-{}.wav", process::id(), models::hex(&random));
        let path = folder.join(name);
        // It never opens a file, or follows a link, that is already there.
        let mut options = File::options();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let failed = |source| RenderError::Write { path: path.clone(), source };
        let file = options.open(&path).map_err(failed)?;
        let passing = Self(path.clone());
        written(Ok(file), sound).map_err(failed)?;
        Ok(passing)
    }
}

impl Drop for Passing {
    fn drop(&mut self) {
        // A file that will not go is the temporary folder's to clear.
        drop(fs::remove_file(&self.0));
    }
}

/// The system's own player of sound files.
struct Player(PathBuf);

impl Player {
    fn of_this_system() -> Option<Self> {
        cfg!(target_os = "macos").then(|| Self(PathBuf::from("/usr/bin/afplay")))
    }

    /// Plays `file` to its end, for at most `within`. Leaving early ends the player.
    async fn play(&self, file: &Path, within: Duration) -> Result<(), RenderError> {
        let unplayed = |why: io::Error| RenderError::Unplayed(why.to_string());
        // A full path never reads as an option.
        let file = std::path::absolute(file).map_err(unplayed)?;
        let mut spec = ChildSpec::new("voice.player", &self.0).args([file]).class(ChildClass::Tool);
        spec.piped = false;
        spec.raw_stderr = true;
        // Heard from before the player starts, so no stop falls between the two.
        let stopped = stop_asked().map_err(RenderError::Runtime)?;
        let mut child = spawn(&spec)?;
        let ended = async {
            let mut said = Vec::new();
            if let Some(stderr) = child.take_stderr() {
                // What was read before an error is still worth showing.
                drop(stderr.take(MAX_SAID).read_to_end(&mut said).await);
            }
            child.wait().await.map(|status| (status, said))
        };
        let (status, said) = tokio::select! {
            ended = tokio::time::timeout(within, ended) => ended
                .map_err(|_| RenderError::Unplayed("the player does not end".to_owned()))?
                .map_err(unplayed)?,
            () = stopped => return Err(RenderError::Stopped),
        };
        if status.success() {
            return Ok(());
        }
        let said = String::from_utf8_lossy(&said);
        let why = said.trim().lines().next().map_or_else(|| status.to_string(), str::to_owned);
        Err(RenderError::Unplayed(why))
    }
}

/// Resolves at the next signal that asks this process to stop, heard from this call on.
#[cfg(unix)]
fn stop_asked() -> io::Result<impl Future<Output = ()>> {
    use tokio::signal::unix::{SignalKind, signal};
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut terminate = signal(SignalKind::terminate())?;
    let mut hangup = signal(SignalKind::hangup())?;
    Ok(async move {
        tokio::select! {
            _ = interrupt.recv() => {}
            _ = terminate.recv() => {}
            _ = hangup.recv() => {}
        }
    })
}

/// Resolves at the next Ctrl+C, heard from this call on.
#[cfg(windows)]
fn stop_asked() -> io::Result<impl Future<Output = ()>> {
    let mut ctrl_c = tokio::signal::windows::ctrl_c()?;
    Ok(async move {
        ctrl_c.recv().await;
    })
}

#[cfg(test)]
mod tests;
