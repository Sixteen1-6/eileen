//! Which routes a run's flags open, what the log says of them, and what each flag refuses.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use eileen_audio::{StreamFormat, WavClip};
use eileen_runtime::cli::{CliError, RunArgs};
use eileen_trace::names;
use eileen_trace::test_support::capture;

use super::{CAPTURED, HARNESS, Routes, SINK, SOURCE, SPEECH, read, runs};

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

/// The format of what `routes` plays through, if anything, which tells the capture's one channel
/// from the speakers' two. It asks the sink and never starts it: a start would open the default
/// device of whoever runs the tests.
fn plays_in(routes: &Routes) -> Option<StreamFormat> {
    routes.sound.playback.as_ref().map(|sink| sink.lock().unwrap().format())
}

#[test]
fn a_run_without_the_flags_opens_no_route_and_logs_none() {
    let folder = Folder::new("none");
    let (routes, log) = capture(|| {
        let nobody = || -> io::Result<PathBuf> { panic!("a normal run looks for no stub") };
        let mut routes = read(&RunArgs::default(), &folder.data(), nobody).unwrap();
        routes.make().unwrap();
        routes
    });
    // What it plays through is no stand-in: the test below has it.
    let Routes { sound, transcripts, stub, captured } = routes;
    assert!(sound.capture.is_none() && captured.is_none(), "no recording and no capture");
    assert!(transcripts.is_none() && stub.is_none(), "no stub");
    assert_eq!(log.events_named(names::TEST_ROUTE).len(), 0, "and the log names none");
    assert!(!folder.data().exists(), "nothing was written");
}

#[test]
fn a_run_given_no_sink_plays_through_the_speakers_on_linux_alone() {
    let folder = Folder::new("speakers");
    let speakers = StreamFormat { sample_rate_hz: 48_000, channels: 2 };
    let expected = cfg!(target_os = "linux").then_some(speakers);
    let others = RunArgs { audio_sink: None, ..folder.args() };
    for (run, args) in [("a normal run", RunArgs::default()), ("the other flags", others)] {
        let mut routes = folder.read(&args).unwrap();
        routes.make().unwrap();
        assert_eq!(plays_in(&routes), expected, "{run}");
    }
}

#[test]
fn there_is_nothing_to_play_through_until_the_runs_files_are_made() {
    let folder = Folder::new("unplayed");
    fs::write(folder.data(), "in the way").unwrap();
    let args = RunArgs { audio_sink: None, ..folder.args() };
    let mut routes = folder.read(&args).unwrap();
    assert_eq!(plays_in(&routes), None, "the flags alone were read");
    routes.make().unwrap_err();
    assert_eq!(plays_in(&routes), None, "a copy could not be written");
}

#[test]
fn each_flag_opens_its_route_and_is_named_in_the_log() {
    let folder = Folder::new("all");
    let (mut routes, log) = capture(|| folder.read(&folder.args()).unwrap());
    let made = || [folder.data(), folder.file("says.wav")].map(|file| file.exists());
    assert_eq!(made(), [false; 2], "no file until nothing else can refuse the run");
    routes.make().unwrap();
    assert_eq!(made(), [true; 2]);
    assert!(routes.sound.capture.is_some());
    assert_eq!(plays_in(&routes), Some(CAPTURED), "the file, on every OS");
    let shown = format!("{routes:?}");
    assert!(!shown.contains("what time") && !shown.contains("said"), "no words: {shown}");
    assert_eq!(routes.stub.expect("a stub").exe(), folder.stub(), "beside eileen");
    let logged = log.events_named(names::TEST_ROUTE);
    let flags: Vec<_> = logged.iter().filter_map(|event| event.fields["flag"].as_str()).collect();
    assert_eq!(flags, [SOURCE, SINK, SPEECH, HARNESS]);
}

#[test]
fn a_flag_with_a_missing_or_wrong_file_says_which_and_why() {
    let folder = Folder::new("wrong");
    fs::create_dir_all(folder.file("folder")).unwrap();
    let format = StreamFormat { sample_rate_hz: 16_000, channels: 1 };
    WavClip::new(format, Vec::new()).unwrap().write(&folder.file("empty.wav")).unwrap();
    fs::write(folder.file("blank.txt"), "\n  \n").unwrap();
    fs::write(folder.file("mark.txt"), "\u{feff}\n").unwrap();
    fs::write(folder.file("long.txt"), format!("one\n{}\n", "a".repeat(4_097))).unwrap();
    fs::write(folder.file("bad.ndjson"), "{\"kind\":\"await_user\"}\nmy words\n").unwrap();
    // Each parses as a line of a script, and the stub refuses it.
    for (name, line) in [
        ("code.ndjson", r#"{"kind":"crash","code":300}"#),
        ("break.ndjson", r#"{"kind":"malformed","bytes":"a\nb"}"#),
        ("return.ndjson", "{\"kind\":\"event\",\"json\":{\"a\":\r1}}"),
    ] {
        fs::write(folder.file(name), line).unwrap();
    }
    let good = folder.args();
    let source = |value: String| RunArgs { audio_source: Some(value), ..good.clone() };
    let capture = |value: String| RunArgs { audio_sink: Some(value), ..good.clone() };
    let speech = |name: &str| RunArgs { stub_speech: Some(folder.file(name)), ..good.clone() };
    let harness = |name: &str| RunArgs { stub_harness: Some(folder.file(name)), ..good.clone() };
    let cases = [
        (source("said.wav".into()), "--audio-source: it takes `wav:<file>`"),
        (source("wav:".into()), "--audio-source: it takes `wav:<file>`"),
        (source(folder.flag("wav:", "none.wav")), "--audio-source: its file cannot be read"),
        (source(folder.flag("wav:", "folder")), "--audio-source: it names no file"),
        (source(folder.flag("wav:", "said.txt")), "--audio-source: the audio stream failed"),
        (source(folder.flag("wav:", "empty.wav")), "--audio-source: its file holds no sound"),
        (capture(folder.flag("wav:", "says.wav")), "--audio-sink: it takes `capture:<file>`"),
        (
            capture(folder.flag("capture:", "none/says.wav")),
            "--audio-sink: its folder is not there",
        ),
        (speech("none.txt"), "--stub-speech: its file cannot be read"),
        (speech("folder"), "--stub-speech: it names no file"),
        (speech("said.wav"), "--stub-speech: its file cannot be read"),
        (speech("blank.txt"), "--stub-speech: its file holds no line to hear"),
        (speech("mark.txt"), "--stub-speech: its file holds no line to hear"),
        (speech("long.txt"), "--stub-speech: line 2 is longer than 4096 bytes"),
        (harness("none.ndjson"), "--stub-harness: its file cannot be read"),
        (harness("blank.txt"), "--stub-harness: its file holds no line to play"),
        (harness("bad.ndjson"), "--stub-harness: line 2 is no line of a stub's script"),
        (harness("code.ndjson"), "--stub-harness: line 1 is no line of a stub's script"),
        (harness("break.ndjson"), "--stub-harness: line 1 is no line of a stub's script"),
        (harness("return.ndjson"), "--stub-harness: line 1 is no line of a stub's script"),
    ];
    for (args, expected) in cases {
        let said = folder.refusal(&args);
        assert!(said.starts_with(&format!("Eileen could not start: {expected}")), "{said}");
        assert!(!said.contains("my words"), "nor what the file holds: {said}");
    }
}

#[test]
fn a_capture_goes_only_where_nothing_is_yet() {
    let folder = Folder::new("taken");
    let recording = fs::read(folder.file("said.wav")).unwrap();
    fs::create_dir_all(folder.file("folder")).unwrap();
    fs::hard_link(folder.file("said.wav"), folder.file("again.wav")).unwrap();
    let refused = |name: &str| {
        let audio_sink = Some(folder.flag("capture:", name));
        let said = folder.refusal(&RunArgs { audio_sink, ..folder.args() });
        let expected = "--audio-sink: something is already at its path";
        assert!(said.contains(expected), "{name}: {said}");
    };
    for name in ["said.wav", "again.wav", "folder"] {
        refused(name);
    }
    assert_eq!(fs::read(folder.file("said.wav")).unwrap(), recording, "and it is as it was");
    // The copies this very run makes: nothing is there until it does.
    for name in ["data/run/stub-speech.txt", "data/run/model-probe/cwd/stub.ndjson"] {
        let audio_sink = Some(folder.flag("capture:", name));
        fs::create_dir_all(folder.file(name).parent().unwrap()).unwrap();
        let mut routes = folder.read(&RunArgs { audio_sink, ..folder.args() }).unwrap();
        let said = routes.make().unwrap_err().to_string();
        assert!(said.contains("--audio-sink: something is already"), "{name}: {said}");
        fs::remove_dir_all(folder.data()).unwrap();
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("nothing", folder.file("link.wav")).unwrap();
        refused("link.wav");
    }
}

#[test]
fn a_recording_is_taken_only_at_a_rate_the_audio_component_converts() {
    let folder = Folder::new("rates");
    for (rate, taken) in [
        (16_000, true),
        (44_100, true),
        (48_000, true),
        (8_000, false),
        (24_000, false),
        (32_000, false),
        (96_000, false),
    ] {
        let format = StreamFormat { sample_rate_hz: rate, channels: 1 };
        WavClip::new(format, vec![0.5; 960]).unwrap().write(&folder.file("rate.wav")).unwrap();
        let audio_source = Some(folder.flag("wav:", "rate.wav"));
        let args = RunArgs { audio_source, ..RunArgs::default() };
        if taken {
            assert!(folder.read(&args).unwrap().sound.capture.is_some(), "{rate} Hz");
        } else {
            let said = folder.refusal(&args);
            let expected = "--audio-source: its rate is none of 16, 44.1 and 48 kHz";
            assert!(said.contains(expected), "{rate} Hz: {said}");
        }
    }
}

#[test]
fn the_speech_process_hears_what_the_file_held_at_the_start() {
    let folder = Folder::new("words");
    let said = "\u{feff}Eileen, what time is it?\n\n";
    fs::write(folder.file("said.txt"), said).unwrap();
    let mut routes = folder.read(&folder.args()).unwrap();
    fs::write(folder.file("said.txt"), "changed since").unwrap();
    routes.make().unwrap();
    let copy = routes.transcripts.expect("the words").copy;
    assert_eq!(fs::read_to_string(&copy).unwrap(), said);
    assert_eq!(copy, folder.data().join("run").join("stub-speech.txt"), "in this run's folder");
}

/// The servers refuse a second run after its flags are read, since the first holds the owner's
/// pipe.
#[test]
fn a_second_run_refused_changes_nothing_the_first_one_plays() {
    let folder = Folder::new("second");
    folder.read(&folder.args()).unwrap().make().unwrap();
    let run = folder.data().join("run");
    let copies = [run.join("stub-speech.txt"), run.join("model-probe/cwd/stub.ndjson")];
    let played = || copies.clone().map(|copy| fs::read_to_string(copy).unwrap());
    let first = played();

    fs::write(folder.file("said.txt"), "Eileen, something else.").unwrap();
    fs::write(folder.file("script.ndjson"), "{\"kind\":\"await_user\"}").unwrap();
    let audio_sink = Some(folder.flag("capture:", "second.wav"));
    let second = folder.read(&RunArgs { audio_sink, ..folder.args() });
    assert!(second.is_ok(), "its flags are fine");
    assert_eq!(played(), first);
    folder.refusal(&folder.args());
    assert_eq!(played(), first, "nor one refused for its flags");
}

#[test]
fn a_stub_finds_its_copy_from_any_folder_when_the_data_folder_is_relative() {
    let full = Path::new(env!("CARGO_MANIFEST_DIR")).join("data").join("run");
    assert_eq!(runs(Path::new("data")).unwrap(), full, "tests run in their crate's folder");
}

#[test]
fn a_file_that_cannot_be_made_names_its_flag_and_why() {
    let folder = Folder::new("unmade");
    let too_long = Some(folder.flag("capture:", &"a".repeat(300)));
    fs::write(folder.data(), "in the way").unwrap();
    let only = RunArgs { stub_speech: None, stub_harness: None, ..folder.args() };
    for (expected, args) in [
        ("--audio-sink: the audio stream failed (", RunArgs { audio_sink: too_long, ..only }),
        (
            "--stub-speech: its copy cannot be written",
            RunArgs { stub_harness: None, ..folder.args() },
        ),
        (
            "--stub-harness: its copy cannot be written",
            RunArgs { stub_speech: None, ..folder.args() },
        ),
    ] {
        let said = folder.read(&args).unwrap().make().unwrap_err().to_string();
        assert!(said.contains(expected), "{said}");
        assert!(!said.contains("eileen-routes-"), "the path stays out of the message: {said}");
        assert!(!folder.file("says.wav").exists(), "no capture either");
    }
}
