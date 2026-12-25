//! A text's sound with a scripted voice, the file it goes to, and (`owner_pc`) the real voice.
//! Nothing here makes a sound: what the real player is given is silence.

use std::fs::{self, File};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use clap::Parser as _;
use eileen_contracts::ids::WallTime;
use eileen_contracts::speech::LanguageSupport;
use eileen_stdx::clock::ManualClock;
use eileen_supervisor::qos::is_opted_out;

use super::{Passing, RenderError, known, length, run, spoken, written};
use crate::cli::{RenderArgs, SpeechCli, SpeechCommand, VoiceCommand};
use crate::lane::Beat;
use crate::synth::{Clause, Stop, Synth, SynthError};

/// Says its runs, then ends as told.
struct Scripted(Vec<Vec<i16>>, Result<(), SynthError>);

impl Synth for Scripted {
    fn say(
        &mut self,
        _clause: &Clause,
        _beat: &Beat,
        _stop: &Stop,
        sink: &mut dyn FnMut(Vec<i16>, bool) -> bool,
    ) -> Result<(), SynthError> {
        assert!(self.0.drain(..).all(|run| sink(run, false)), "every run is wanted");
        self.1.clone()
    }

    fn languages(&self) -> LanguageSupport {
        LanguageSupport::Any
    }

    fn measured_cost(&self) -> Option<Duration> {
        None
    }
}

fn beat() -> Beat {
    Beat::new(Arc::new(ManualClock::new(WallTime(0))))
}

/// Asks Windows about this process, which is a test's own under nextest. Refused by the voice's
/// name, the command ends before it looks for a model.
#[test]
fn windows_may_not_slow_the_command_down() {
    let args = parsed(&["--out", "never-made.wav", "--voice", "nobody"]).unwrap();
    assert!(matches!(run(&args), Err(RenderError::NoVoice(_))));
    assert_eq!(is_opted_out(std::process::id()), Ok(true));
}

/// A folder of this test's own, removed at its end.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("eileen-render-{name}-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn files(&self) -> usize {
        fs::read_dir(&self.0).unwrap().count()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.0));
    }
}

fn parsed(args: &[&str]) -> Result<RenderArgs, clap::Error> {
    let line = [&["eileen-speech", "voice", "render", "Hello."][..], args].concat();
    match SpeechCli::try_parse_from(line)?.command {
        Some(SpeechCommand::Voice(VoiceCommand::Render(args))) => Ok(args),
        other => panic!("{other:?}"),
    }
}

#[test]
fn it_goes_to_a_file_or_out_loud_or_both_and_never_nowhere() {
    assert!(parsed(&[]).is_err() && parsed(&["--voice", "hadley"]).is_err());
    let to = |args: &[&str]| {
        let args = parsed(args).unwrap();
        (args.out.is_some(), args.play)
    };
    assert_eq!(to(&["--out", "a.wav"]), (true, false));
    assert_eq!(to(&["--play"]), (false, true));
    assert_eq!(to(&["--play", "--out", "a.wav", "--voice", "hadley"]), (true, true));
}

#[test]
fn only_a_voice_that_is_there_is_known() {
    for voice in [None, Some("hadley"), Some("Hadley")] {
        assert!(known(voice).is_ok(), "{voice:?}");
    }
    assert!(matches!(known(Some("sam")), Err(RenderError::NoVoice(name)) if name == "hadley"));
}

#[test]
fn every_run_is_kept_however_many_there_are() {
    let runs = (0..100).map(|run| vec![run; 3]).collect();
    let sound = spoken(&mut Scripted(runs, Ok(())), "", &beat()).unwrap();
    let expected: Vec<i16> = (0..100).flat_map(|run| [run; 3]).collect();
    assert_eq!(sound, expected);
}

#[test]
fn a_text_with_no_words_and_a_voice_that_fails_part_way_are_errors() {
    let silent = spoken(&mut Scripted(Vec::new(), Ok(())), "...", &beat());
    assert!(matches!(silent, Err(RenderError::Nothing)), "{silent:?}");
    let why = SynthError::Failed("broken".to_owned());
    let failed = spoken(&mut Scripted(vec![vec![1]], Err(why)), "", &beat());
    assert!(matches!(failed, Err(RenderError::Synth(_))), "{failed:?}");
}

#[test]
fn the_file_is_mono_wav_of_16_bits_at_24_khz() {
    let folder = Folder::new("wav");
    let path = folder.0.join("a.wav");
    written(File::create(&path), &[1, -2]).unwrap();
    let mut expected = b"RIFF\x28\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0".to_vec();
    expected.extend([24_000_u32.to_le_bytes(), 48_000_u32.to_le_bytes()].concat());
    expected.extend(b"\x02\0\x10\0data\x04\0\0\0\x01\0\xfe\xff");
    assert_eq!(fs::read(path).unwrap(), expected);
    assert_eq!(length(&vec![0; 24_001]), Duration::from_secs(2));
}

#[test]
fn what_is_only_played_leaves_no_file() {
    let folder = Folder::new("passing");
    let passing = Passing::new(&folder.0, &[0; 10]).unwrap();
    assert_eq!(fs::metadata(&passing.0).unwrap().len(), 64);
    #[cfg(unix)]
    assert_eq!(
        std::os::unix::fs::PermissionsExt::mode(&fs::metadata(&passing.0).unwrap().permissions())
            & 0o777,
        0o600,
        "the user's words are theirs alone"
    );
    drop(passing);
    assert_eq!(folder.files(), 0);
}

#[cfg(unix)]
mod player {
    use std::path::Path;
    use std::time::Duration;

    use super::super::{Player, RenderError};

    async fn played(program: &str, file: &str, within: Duration) -> Result<(), RenderError> {
        Player(program.into()).play(Path::new(file), within).await
    }

    #[tokio::test]
    async fn a_player_that_fails_is_told_with_its_own_words() {
        const LONG: Duration = Duration::from_secs(60);
        assert!(played("/bin/ls", "/", LONG).await.is_ok());
        let failed = played("/bin/ls", "/not-there-at-all", LONG).await;
        let Err(RenderError::Unplayed(why)) = failed else { panic!("{failed:?}") };
        assert!(why.contains("not-there-at-all"), "{why}");
        let none = played("/not-there-at-all", "/", LONG).await;
        assert!(matches!(none, Err(RenderError::Player(_))), "{none:?}");
    }

    #[tokio::test]
    async fn a_player_that_does_not_end_is_given_up() {
        // It copies a file with no end, so it ends only when it is killed.
        let late = played("/bin/cat", "/dev/zero", Duration::ZERO).await;
        let Err(RenderError::Unplayed(why)) = late else { panic!("{late:?}") };
        assert!(why.contains("does not end"), "{why}");
    }

    #[tokio::test]
    async fn a_stop_signal_ends_the_player_too() {
        let folder = super::Folder::new("signals");
        for signal in ["INT", "TERM", "HUP"] {
            // A player that asks this process to stop, as Ctrl+C does, and plays on for good.
            let script = folder.0.join(signal);
            std::fs::write(&script, format!("kill -{signal} $PPID; exec cat /dev/zero")).unwrap();
            let long = Duration::from_secs(60);
            let stopped = played("/bin/sh", script.to_str().unwrap(), long).await;
            assert!(matches!(stopped, Err(RenderError::Stopped)), "{signal}: {stopped:?}");
        }
    }
}

/// The real voice and the real player: `EILEEN_PHONON_MODELS` names a models folder, as for
/// `phonon::tests::owner_pc`. Nothing is heard: the player gets silence.
mod owner_pc {
    use std::path::PathBuf;
    use std::time::Duration;

    use eileen_stdx::clock::SystemClock;

    use super::super::{Passing, Player, RATE, length, spoken};
    use super::{Folder, beat};
    use crate::phonon::{Options, Phonon};

    #[test]
    fn the_real_voice_says_a_text_longer_than_a_clause_may_be() {
        let Some(dir) = std::env::var_os("EILEEN_PHONON_MODELS") else {
            println!("skipped: set EILEEN_PHONON_MODELS to a models folder");
            return;
        };
        let clock = SystemClock::new();
        let mut phonon = Phonon::open(&PathBuf::from(dir), Options::default(), &clock).unwrap();
        let text = "The meeting moved to Tuesday, and the tickets are on the table. ".repeat(20);
        let sound = spoken(&mut phonon, &text, &beat()).unwrap();
        assert!(length(&sound) > Duration::from_secs(40), "{:?}", length(&sound));
        assert!(sound.iter().any(|sample| sample.unsigned_abs() > 1_000), "it is not silence");
    }

    #[tokio::test]
    async fn the_system_s_player_plays_a_file_to_its_end() {
        let Some(player) = Player::of_this_system() else { return };
        let folder = Folder::new("player");
        let silence = vec![0; RATE as usize / 5];
        let passing = Passing::new(&folder.0, &silence).unwrap();
        player.play(&passing.0, Duration::from_secs(30)).await.unwrap();
    }
}
