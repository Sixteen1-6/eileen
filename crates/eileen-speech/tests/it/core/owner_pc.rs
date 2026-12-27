//! The speech process on its real engines, behind the real pipe, on a computer that has the models:
//! `EILEEN_SPEECH_MODELS` names a models folder laid out as `eileen-speech setup` lays one out
//! (`vad/`, `turn/`, `asr/nemotron-speech-streaming-en-0.6b-560ms/`, `tts/phonon-31m-en/`), and
//! `EILEEN_SPEECH_COMMAND_WAV` a 16 kHz mono WAV of a command, such as the ones
//! `nemotron::tests::owner_pc` writes of Phonon's voice, with its words in
//! `EILEEN_SPEECH_COMMAND`. A debug build opens ONNX Runtime from `ORT_DYLIB_PATH`. The reply's
//! sound goes to a WAV file in the test's folder, or to `EILEEN_SPEECH_REPLY_WAV`; nothing is
//! played. It loads every model, so it takes the whole computer (`cargo xtask test --exclusive`).

use std::env::var_os;
use std::path::{Path, PathBuf};
use std::time::Duration;

use eileen_contracts::ids::{SpeakId, TraceCtx};
use eileen_contracts::speech::{
    AUDIO_FRAME_SAMPLES, FrameBody, FrameReader, SpeechCmd, SpeechCommandFrame, VoiceEvent,
    VoiceLoss,
};
use eileen_supervisor::{ChildClass, ChildSpec, spawn};
use tokio::io::AsyncReadExt as _;
use tokio::time::{Instant, timeout};

use super::{Core, FOLDER, HANG, Install, start_with};

/// What the core allows a start.
const LOAD_MAX: Duration = Duration::from_secs(120);

/// What BUILD.md gives the whole speech process, read as Windows' working set and Linux' resident
/// set; on macOS a guard against a change, not a budget: a tenth over the Mac's reading of 1.31 to
/// 1.33 GB, where Nemotron alone reads 0.99 to 1.01 GB against about 0.74 GB on Windows
/// (docs/wp/WP4-voice.md).
const RESIDENT_MAX: u64 = if cfg!(target_os = "macos") { 1_460_000_000 } else { 1_250_000_000 };

/// What the core adds on Linux to the environment it starts the process with (`OsLaunch` in
/// `eileen-runtime`), without which the process is over [`RESIDENT_MAX`].
const HEAP: &[(&str, &str)] = if cfg!(target_os = "linux") {
    &[("MALLOC_MMAP_THRESHOLD_", "1048576"), ("MALLOC_TRIM_THRESHOLD_", "67108864")]
} else {
    &[]
};

#[tokio::test]
async fn the_real_engines_hear_a_command_and_answer_it_with_sound() {
    for name in ["EILEEN_SPEECH_MODELS", "EILEEN_SPEECH_COMMAND_WAV", "EILEEN_SPEECH_COMMAND"] {
        if var_os(name).is_none() {
            println!("skipped: set {name} (the module's doc says to what)");
            return;
        }
    }
    let entry = "core::owner_pc::as_the_core_on_the_models";
    Install::new("eileen").runs_within("eileen", entry, LOAD_MAX + HANG * 3).await;
}

/// The core's side; nothing unless the test above started it.
#[tokio::test]
async fn as_the_core_on_the_models() {
    let Some(folder) = var_os(FOLDER).map(PathBuf::from) else { return };
    let models = PathBuf::from(var_os("EILEEN_SPEECH_MODELS").unwrap());
    let (audio, rate) = wav(Path::new(&var_os("EILEEN_SPEECH_COMMAND_WAV").unwrap()));
    assert_eq!(rate, 16_000);
    let command = var_os("EILEEN_SPEECH_COMMAND").unwrap().into_string().unwrap();
    let data = folder.join("data");
    std::fs::create_dir_all(&data).unwrap();
    link(&models, &data.join("models"));

    let began = Instant::now();
    let heap = HEAP.iter().map(|&(name, value)| (name, value.into()));
    let envs: Vec<_> = [("EILEEN_DATA_DIR", data.into())].into_iter().chain(heap).collect();
    let (mut server, mut child) = start_with(&folder, Vec::new(), &envs);
    let pid = child.id().unwrap();
    let pipe = timeout(LOAD_MAX, server.accept()).await.expect("no start within 120 s").unwrap();
    let mut core = Core { pipe, reader: FrameReader::for_core(), unread: Vec::new() };
    let FrameBody::Hello(_) = core.next().await else { panic!("not a hello") };
    let loaded = began.elapsed();
    let after_load = resident(pid).await;
    println!("loaded in {loaded:?}; resident after the load: {} MB", after_load / 1_000_000);

    // A third of a second of quiet before the command, and the silence cap after it.
    let mut sound = vec![0; 5_120];
    sound.extend(&audio);
    sound.extend(vec![0; 16_000 * 2]);
    for (seq, window) in (1..).zip(sound.chunks(AUDIO_FRAME_SAMPLES)) {
        let mut frame = [0; AUDIO_FRAME_SAMPLES];
        frame[..window.len()].copy_from_slice(window);
        core.say(FrameBody::Audio(Box::new(frame)), seq).await;
    }
    let heard = loop {
        if let VoiceEvent::EndOfTurn { text, asr_confidence_pct, .. } = core.event().await {
            println!("heard {:?}, {asr_confidence_pct} percent sure", text.get());
            break text.get().clone();
        }
    };
    assert_eq!(words(&heard), words(&command));

    let speak = SpeakId::from_parts(1, 1);
    let clauses = vec!["It is nine o'clock.".to_owned()];
    let cmd = SpeechCmd::Speak { speak, voice: String::new(), clauses, whole_line: String::new() };
    let frame = SpeechCommandFrame { ctx: TraceCtx::default(), span: 0, cmd };
    let asked = Instant::now();
    core.say(FrameBody::Command(frame), 0).await;
    let (mut reply, mut first) = (Vec::new(), None);
    loop {
        let body = core.next().await;
        if let FrameBody::Pcm { header, samples } = body {
            assert_eq!((header.speak, header.sample_rate), (speak, 24_000));
            first.get_or_insert_with(|| asked.elapsed());
            reply.extend(samples);
        } else if let FrameBody::Event(frame) = body
            && frame.event == (VoiceEvent::SpeakDone { speak })
        {
            break;
        }
    }
    let sink =
        var_os("EILEEN_SPEECH_REPLY_WAV").map_or_else(|| folder.join("reply.wav"), PathBuf::from);
    write_wav(&sink, &reply);
    #[expect(clippy::cast_precision_loss, reason = "seconds of sound")]
    let seconds = reply.len() as f64 / 24_000.0;
    println!(
        "the reply: {seconds:.2} s of sound, the first after {first:?}, in {}",
        sink.display()
    );
    assert!(seconds > 0.5, "{seconds} s");
    assert!(reply.iter().any(|&sample| sample.unsigned_abs() > 1_000), "it can be heard");

    let after_reply = resident(pid).await;
    println!("resident after the reply: {} MB", after_reply / 1_000_000);
    assert!(after_load.max(after_reply) < RESIDENT_MAX, "over {RESIDENT_MAX} bytes");

    drop(core);
    let mut log = String::new();
    let mut stderr = child.take_stderr().unwrap();
    timeout(HANG, stderr.read_to_string(&mut log)).await.expect("a hang").unwrap();
    println!("its log:\n{log}");
    let status = timeout(HANG, child.wait()).await.expect("a hang").unwrap();
    assert!(status.success(), "it ends with its connection: {status:?}");
}

/// It needs `EILEEN_SPEECH_MODELS` alone.
#[tokio::test]
async fn without_a_file_of_its_voice_the_process_says_so_once_and_still_answers() {
    if var_os("EILEEN_SPEECH_MODELS").is_none() {
        println!("skipped: set EILEEN_SPEECH_MODELS (the module's doc says to what)");
        return;
    }
    let entry = "core::owner_pc::as_the_core_without_the_voice";
    Install::new("eileen").runs_within("eileen", entry, LOAD_MAX + HANG * 3).await;
}

/// The core's side; nothing unless the test above started it.
#[tokio::test]
async fn as_the_core_without_the_voice() {
    let Some(folder) = var_os(FOLDER).map(PathBuf::from) else { return };
    let from = PathBuf::from(var_os("EILEEN_SPEECH_MODELS").unwrap());
    let (data, voice) = (folder.join("data"), Path::new("tts").join("phonon-31m-en"));
    std::fs::create_dir_all(data.join("models").join(&voice)).unwrap();
    for listening in ["vad", "turn", "asr"] {
        link(&from.join(listening), &data.join("models").join(listening));
    }
    // The model itself is left out. The other three are under 1 MB together.
    for file in ["config.json", "hadley.safetensors", "tokenizer.json"] {
        let file = voice.join(file);
        std::fs::copy(from.join(&file), data.join("models").join(&file)).unwrap();
    }

    let (mut server, _child) = start_with(&folder, Vec::new(), &[("EILEEN_DATA_DIR", data.into())]);
    let pipe = timeout(LOAD_MAX, server.accept()).await.expect("no start within 120 s").unwrap();
    let mut core = Core { pipe, reader: FrameReader::for_core(), unread: Vec::new() };
    let FrameBody::Hello(_) = core.next().await else { panic!("not a hello") };
    let lost = VoiceEvent::VoiceLost { why: VoiceLoss::FilesMissing };
    assert_eq!(core.event().await, lost, "before anything is asked");
    for n in 1..=2 {
        let speak = SpeakId::from_parts(1, n);
        let clauses = vec!["It is nine o'clock.".to_owned()];
        let whole_line = clauses.concat();
        let cmd = SpeechCmd::Speak { speak, voice: String::new(), clauses, whole_line };
        let frame = SpeechCommandFrame { ctx: TraceCtx::default(), span: 0, cmd };
        core.say(FrameBody::Command(frame), 0).await;
        let ready = VoiceEvent::ClauseReady { speak, clause: 0, chars: 19, samples: 0 };
        assert_eq!(core.event().await, ready, "shown, and nothing said of the voice again");
        assert_eq!(core.event().await, VoiceEvent::SpeakDone { speak });
    }
}

/// Puts `models` at `at` without copying hundreds of megabytes.
fn link(models: &Path, at: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(models, at).unwrap();
    #[cfg(windows)]
    std::os::windows::fs::symlink_dir(models, at).unwrap();
}

fn words(text: &str) -> Vec<String> {
    let plain = text.to_lowercase().replace(|c: char| !c.is_alphanumeric() && c != ' ', "");
    plain.split_whitespace().map(str::to_owned).collect()
}

/// A 16-bit mono WAV file's samples and rate.
fn wav(path: &Path) -> (Vec<i16>, u32) {
    let bytes = std::fs::read(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    assert_eq!((&bytes[..4], &bytes[8..12]), (&b"RIFF"[..], &b"WAVE"[..]));
    let (mut at, mut rate, mut bits, mut samples) = (12, 0, 0, Vec::new());
    while at + 8 <= bytes.len() {
        let size =
            usize::try_from(u32::from_le_bytes(bytes[at + 4..at + 8].try_into().unwrap())).unwrap();
        let body = &bytes[at + 8..(at + 8 + size).min(bytes.len())];
        match &bytes[at..at + 4] {
            b"fmt " => {
                assert_eq!(u16::from_le_bytes([body[2], body[3]]), 1, "mono");
                rate = u32::from_le_bytes(body[4..8].try_into().unwrap());
                bits = u16::from_le_bytes([body[14], body[15]]);
            }
            b"data" => match bits {
                16 => {
                    samples = body
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .map(|two| i16::from_le_bytes(*two))
                        .collect();
                }
                32 => {
                    #[expect(clippy::cast_possible_truncation, reason = "clamped to i16")]
                    let to_i16 = |four: &[u8; 4]| {
                        let value = f32::from_le_bytes(*four);
                        (value.clamp(-1.0, 1.0) * 32_767.0).round() as i16
                    };
                    samples = body.as_chunks::<4>().0.iter().map(to_i16).collect();
                }
                _ => panic!("{bits} bits"),
            },
            _ => {}
        }
        at += 8 + size + size % 2;
    }
    (samples, rate)
}

/// Writes `samples` at 24 kHz as a 16-bit mono WAV file.
fn write_wav(path: &Path, samples: &[i16]) {
    let data = u32::try_from(samples.len() * 2).unwrap();
    let mut bytes = Vec::with_capacity(44 + samples.len() * 2);
    bytes.extend(b"RIFF");
    bytes.extend((36 + data).to_le_bytes());
    bytes.extend(b"WAVEfmt ");
    bytes.extend(16_u32.to_le_bytes());
    bytes.extend(1_u16.to_le_bytes());
    bytes.extend(1_u16.to_le_bytes());
    bytes.extend(24_000_u32.to_le_bytes());
    bytes.extend(48_000_u32.to_le_bytes());
    bytes.extend(2_u16.to_le_bytes());
    bytes.extend(16_u16.to_le_bytes());
    bytes.extend(b"data");
    bytes.extend(data.to_le_bytes());
    bytes.extend(samples.iter().flat_map(|sample| sample.to_le_bytes()));
    std::fs::write(path, bytes).unwrap();
}

/// The resident memory of process `pid` in bytes: its working set as Windows' `PowerShell` reads
/// it, elsewhere its resident set as `ps` reports it.
async fn resident(pid: u32) -> u64 {
    let pid = pid.to_string();
    let (spec, unit) = if cfg!(windows) {
        let root = var_os("SystemRoot").unwrap_or_else(|| r"C:\\Windows".into());
        let program = PathBuf::from(root)
            .join("System32")
            .join("WindowsPowerShell")
            .join("v1.0")
            .join("powershell.exe");
        let command = format!("(Get-Process -Id {pid}).WorkingSet64");
        let args = ["-NoProfile", "-NonInteractive", "-InputFormat", "None", "-Command", &command];
        (ChildSpec::new("powershell", program).args(args), 1)
    } else {
        (ChildSpec::new("ps", "/bin/ps").args(["-o", "rss=", "-p", &pid]), 1_024)
    };
    let mut child = spawn(&spec.class(ChildClass::Tool)).unwrap();
    let mut out = String::new();
    let mut stdout = child.take_stdout().unwrap();
    timeout(HANG, stdout.read_to_string(&mut out)).await.expect("a hang").unwrap();
    timeout(HANG, child.wait()).await.expect("a hang").unwrap();
    out.trim().parse::<u64>().unwrap() * unit
}
