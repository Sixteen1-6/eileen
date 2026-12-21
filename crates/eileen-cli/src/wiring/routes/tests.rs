//! Which routes a run's flags open, what the log says of them, and what each flag refuses.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use eileen_audio::{StreamFormat, WavClip};
use eileen_runtime::cli::{CliError, RunArgs};
use eileen_trace::names;
use eileen_trace::test_support::capture;

use super::{HARNESS, Routes, SINK, SOURCE, SPEECH, read};

pub(super) const SCRIPT: &str =
    include_str!("../../../../../tests/harness-scripts/brain-two-turns.ndjson");

/// A folder of a test's own, removed at its end, with one good file for each flag, and `eileen`
/// with the stub beside it.
pub(super) struct Folder(pub(super) PathBuf);

impl Folder {
    pub(super) fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("eileen-routes-{}-{name}", std::process::id()));
        let _left_by_a_crash = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let format = StreamFormat { sample_rate_hz: 16_000, channels: 1 };
        WavClip::new(format, vec![0.5; 1_600]).unwrap().write(&dir.join("said.wav")).unwrap();
        fs::write(dir.join("said.txt"), "Eileen, what time is it?\n").unwrap();
        fs::write(dir.join("script.ndjson"), SCRIPT).unwrap();
        let folder = Self(dir);
        fs::write(folder.stub(), "").unwrap();
        folder
    }

    pub(super) fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    pub(super) fn stub(&self) -> PathBuf {
        self.file(&format!("eileen-stub-harness{}", std::env::consts::EXE_SUFFIX))
    }

    pub(super) fn data(&self) -> PathBuf {
        self.file("data")
    }

    fn flag(&self, form: &str, name: &str) -> String {
        format!("{form}{}", self.file(name).display())
    }

    /// Every route, over the good files.
    fn args(&self) -> RunArgs {
        RunArgs {
            data_dir: Some(self.data()),
            audio_source: Some(self.flag("wav:", "said.wav")),
            audio_sink: Some(self.flag("capture:", "says.wav")),
            stub_speech: Some(self.file("said.txt")),
            stub_harness: Some(self.file("script.ndjson")),
            ..RunArgs::default()
        }
    }

    fn read(&self, args: &RunArgs) -> Result<Routes, CliError> {
        read(args, &self.data(), || Ok(self.file("eileen")))
    }

    /// Why `args` are refused, with nothing of this folder's path in it.
    fn refusal(&self, args: &RunArgs) -> String {
        let said = self.read(args).expect_err("the run is refused").to_string();
        assert!(!said.contains("eileen-routes-"), "the path stays out of the message: {said}");
        said
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _best_effort = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_run_without_the_flags_opens_no_route_and_logs_none() {
    let folder = Folder::new("none");
    let (routes, log) = capture(|| {
        let nobody = || -> io::Result<PathBuf> { panic!("a normal run looks for no stub") };
        read(&RunArgs::default(), &folder.data(), nobody).unwrap()
    });
    let Routes { sound, transcripts, stub } = routes;
    assert!(sound.capture.is_none() && sound.playback.is_none(), "no recording and no capture");
    assert!(transcripts.is_none() && stub.is_none(), "no stub");
    assert_eq!(log.events_named(names::TEST_ROUTE).len(), 0, "and the log names none");
    assert!(!folder.data().exists(), "nothing was written");
}

#[test]
fn each_flag_opens_its_route_and_is_named_in_the_log() {
    let folder = Folder::new("all");
    let (routes, log) = capture(|| folder.read(&folder.args()).unwrap());
    assert!(routes.sound.capture.is_some() && routes.sound.playback.is_some());
    assert_eq!(routes.transcripts, Some(folder.file("said.txt")), "a full path");
    assert_eq!(routes.stub.expect("a stub").exe(), folder.stub(), "beside eileen");
    let logged = log.events_named(names::TEST_ROUTE);
    let flags: Vec<_> = logged.iter().filter_map(|event| event.fields["flag"].as_str()).collect();
    assert_eq!(flags, [SOURCE, SINK, SPEECH, HARNESS]);
}

#[test]
fn a_flag_with_a_missing_or_wrong_file_says_which_and_why() {
    let folder = Folder::new("wrong");
    fs::create_dir_all(folder.file("folder")).unwrap();
    fs::write(folder.file("blank.txt"), "\n  \n").unwrap();
    fs::write(folder.file("bad.ndjson"), "{\"kind\":\"await_user\"}\nmy words\n").unwrap();
    let good = folder.args();
    let source = |value: String| RunArgs { audio_source: Some(value), ..good.clone() };
    let sink = |value: String| RunArgs { audio_sink: Some(value), ..good.clone() };
    let speech = |name: &str| RunArgs { stub_speech: Some(folder.file(name)), ..good.clone() };
    let harness = |name: &str| RunArgs { stub_harness: Some(folder.file(name)), ..good.clone() };
    let cases = [
        (source("said.wav".into()), "--audio-source: it takes `wav:<file>`"),
        (source("wav:".into()), "--audio-source: it takes `wav:<file>`"),
        (source(folder.flag("wav:", "none.wav")), "--audio-source: its file cannot be read"),
        (source(folder.flag("wav:", "folder")), "--audio-source: it names no file"),
        (source(folder.flag("wav:", "said.txt")), "--audio-source: the audio stream failed"),
        (sink(folder.flag("wav:", "says.wav")), "--audio-sink: it takes `capture:<file>`"),
        (sink(folder.flag("capture:", "none/a.wav")), "--audio-sink: the audio stream failed"),
        (sink(folder.flag("capture:", "said.wav")), "--audio-sink: it names a file this run reads"),
        (speech("none.txt"), "--stub-speech: its file cannot be read"),
        (speech("folder"), "--stub-speech: it names no file"),
        (speech("said.wav"), "--stub-speech: its file cannot be read"),
        (speech("blank.txt"), "--stub-speech: its file holds no line to hear"),
        (harness("none.ndjson"), "--stub-harness: its file cannot be read"),
        (harness("blank.txt"), "--stub-harness: its file holds no line to play"),
        (harness("bad.ndjson"), "--stub-harness: line 2 is no line of a stub's script"),
    ];
    for (args, expected) in cases {
        let said = folder.refusal(&args);
        assert!(said.starts_with(&format!("Eileen could not start: {expected}")), "{said}");
        assert!(!said.contains("my words"), "nor what the file holds: {said}");
    }
    let recording = WavClip::read(&folder.file("said.wav")).unwrap();
    assert_eq!(recording.samples().len(), 1_600, "the recording it named is as it was");
}

#[test]
fn a_run_that_is_refused_leaves_an_earlier_capture_as_it_was() {
    let folder = Folder::new("earlier");
    fs::write(folder.file("says.wav"), "an earlier capture").unwrap();
    fs::remove_file(folder.stub()).unwrap();
    let said = folder.refusal(&folder.args());
    assert!(said.contains("--stub-harness: eileen-stub-harness is not beside eileen"), "{said}");
    assert_eq!(fs::read(folder.file("says.wav")).unwrap(), b"an earlier capture");
}

#[test]
fn a_relative_file_reaches_the_speech_process_as_a_full_path() {
    let folder = Folder::new("relative");
    let args = RunArgs { stub_speech: Some("Cargo.toml".into()), ..RunArgs::default() };
    let routes = folder.read(&args).unwrap();
    let full = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    assert_eq!(routes.transcripts, Some(full), "tests run in their crate's folder");
}
