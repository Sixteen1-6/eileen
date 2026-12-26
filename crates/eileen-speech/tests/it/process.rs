//! The binary started wrongly: it says what is missing and ends. And `setup` with nobody to ask.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[cfg(any(windows, target_os = "macos", all(target_os = "linux", target_arch = "x86_64")))]
use eileen_contracts::speech::{EXIT_LIBRARY_MISSING, EXIT_MODELS_MISSING};
use eileen_supervisor::{ChildSpec, spawn};
use tokio::io::AsyncReadExt as _;
use tokio::time::timeout;

/// A guard against a hang, never a measurement.
const HANG: Duration = Duration::from_secs(20);

/// What the binary says on stderr when started with `args` and `envs`; it must fail.
async fn refused(args: &[&str], envs: &[(&str, &str)]) -> String {
    let spec = ChildSpec::new("eileen-speech", env!("CARGO_BIN_EXE_eileen-speech"))
        .args(args)
        .envs(envs.iter().copied());
    let mut child = spawn(&ChildSpec { raw_stderr: true, ..spec }).unwrap();
    let mut said = String::new();
    let mut stderr = child.take_stderr().unwrap();
    timeout(HANG, stderr.read_to_string(&mut said)).await.expect("a hang").unwrap();
    let status = timeout(HANG, child.wait()).await.expect("a hang").unwrap();
    assert!(!status.success(), "{status:?}");
    said
}

#[tokio::test]
async fn started_by_hand_it_says_what_is_missing() {
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
    let run = ["--pipe", "any", "--stub", file];
    for (args, envs, expected) in [
        (&run[..0], &[][..], "--pipe"),
        (&run[..2], &[], "EILEEN_SPEECH_TOKEN"),
        (&run, &[], "EILEEN_SPEECH_TOKEN"),
        (&run, &[("EILEEN_SPEECH_TOKEN", "a-secret")], "EILEEN_CORE_PID"),
        (&run, &[("EILEEN_SPEECH_TOKEN", "a-secret"), ("EILEEN_CORE_PID", "x")], "EILEEN_CORE_PID"),
    ] {
        let said = refused(args, envs).await;
        assert!(said.contains(expected), "{args:?}: {said}");
        assert!(!said.contains("a-secret"), "{said}");
    }
}

#[tokio::test]
async fn without_the_stub_it_names_every_missing_model_and_the_command_that_fetches_them() {
    let data =
        std::env::temp_dir().join(format!("eileen-no-models-process-{}", std::process::id()));
    let pid = std::process::id().to_string();
    let envs = [
        ("EILEEN_SPEECH_TOKEN", "a-secret"),
        ("EILEEN_CORE_PID", pid.as_str()),
        ("EILEEN_DATA_DIR", data.to_str().unwrap()),
    ];
    let said = refused(&["--pipe", "any"], &envs).await;
    let missing = |file: &str| data.join("models").join(file).display().to_string();
    for file in ["vad/silero_vad.onnx", "tts/phonon-31m-en/config.json"] {
        assert!(said.contains(&missing(file)), "{file}: {said}");
    }
    assert!(said.contains("`eileen-speech setup`"), "{said}");
    assert!(!said.contains("a-secret"), "{said}");
    assert!(!data.exists(), "nothing was made");
}

/// A folder of a test's own, removed with all in it when the test ends, by a panic too.
struct Root(PathBuf);

impl Drop for Root {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.0));
    }
}

/// The core reads these codes to say what the person can do. With every model file in place, here
/// empty ones, what is missed next is the library beside the program, which is why the program
/// stands in a folder of its own. A library that a debug build's variable names is another matter:
/// what the core's reason has the person do would not help, so its absence is an end like others.
#[cfg(any(windows, target_os = "macos", all(target_os = "linux", target_arch = "x86_64")))]
#[tokio::test]
async fn without_a_model_or_without_onnx_runtime_it_ends_with_a_code_of_its_own() {
    let root = std::env::temp_dir().join(format!("eileen-no-start-{}", std::process::id()));
    let root = Root(root);
    drop(fs::remove_dir_all(&root.0));
    fs::create_dir_all(&root.0).unwrap();
    let built = Path::new(env!("CARGO_BIN_EXE_eileen-speech"));
    let program = root.0.join(built.file_name().unwrap());
    if fs::hard_link(built, &program).is_err() {
        fs::copy(built, &program).unwrap();
    }
    let data = root.0.join("data");
    let start = |library: &Path| {
        ended(ChildSpec::new("eileen-speech", &program).args(["--pipe", "any"]).envs([
            ("EILEEN_SPEECH_TOKEN", "a-secret".into()),
            ("EILEEN_CORE_PID", std::process::id().to_string().into()),
            ("EILEEN_DATA_DIR", data.clone().into_os_string()),
            ("ORT_DYLIB_PATH", library.as_os_str().to_owned()),
        ]))
    };
    let unnamed = Path::new("");
    let (code, _, said) = start(unnamed).await;
    assert_eq!(code, Some(i32::from(EXIT_MODELS_MISSING)), "{said}");
    let (_, files) = said.trim_end().split_once("fetches: ").expect("the missing files");
    for file in files.split(", ").map(Path::new) {
        assert!(file.starts_with(&data), "{file:?}");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, "").unwrap();
    }
    let (code, _, said) = start(unnamed).await;
    assert_eq!(code, Some(i32::from(EXIT_LIBRARY_MISSING)), "{said}");
    assert!(said.contains("onnxruntime"), "it names the file: {said}");
    let (code, _, said) = start(&root.0.join("gone")).await;
    assert_eq!(code, Some(1), "{said}");
}

/// The binary's `setup`, started with nobody to ask and with none of the user's folders.
fn asking_nobody() -> ChildSpec {
    // The binary knows the real addresses. Should it ever go on without a yes, this proxy, a port
    // nobody serves, keeps it from fetching a real model.
    let nobody = "http://127.0.0.1:1";
    ChildSpec::new("eileen-speech", env!("CARGO_BIN_EXE_eileen-speech"))
        .args(["setup"])
        .envs(["EILEEN_DATA_DIR", "LOCALAPPDATA", "XDG_DATA_HOME", "HOME"].map(|name| (name, "")))
        .envs([("HTTPS_PROXY", nobody), ("https_proxy", nobody)])
        .envs([("NO_PROXY", ""), ("no_proxy", "")])
}

/// Runs a program to its end. Returns its exit code and what it printed.
async fn ended(spec: ChildSpec) -> (Option<i32>, String, String) {
    let mut child = spawn(&ChildSpec { raw_stderr: true, ..spec }).unwrap();
    let (mut out, mut err) = (String::new(), String::new());
    let (mut stdout, mut stderr) = (child.take_stdout().unwrap(), child.take_stderr().unwrap());
    timeout(HANG, stdout.read_to_string(&mut out)).await.expect("a hang").unwrap();
    timeout(HANG, stderr.read_to_string(&mut err)).await.expect("a hang").unwrap();
    let status = timeout(HANG, child.wait()).await.expect("a hang").unwrap();
    (status.code(), out, err)
}

#[tokio::test]
async fn setup_with_nobody_to_ask_says_what_it_would_fetch_and_makes_nothing() {
    let data = std::env::temp_dir().join(format!("eileen-setup-process-{}", std::process::id()));
    let spec = asking_nobody().envs([("EILEEN_DATA_DIR", &data)]);
    let (code, out, err) = ended(spec).await;
    assert_eq!(code, Some(3), "{out}{err}");
    assert!(out.contains("silero-vad: 2.3 MB, MIT"), "{out}");
    assert!(out.contains("from https://github.com/snakers4/silero-vad/"), "{out}");
    assert!(out.contains("by way of raw.githubusercontent.com"), "{out}");
    assert!(err.contains("--yes"), "{err}");
    assert!(!data.exists(), "a folder was made before the yes");
}

#[tokio::test]
async fn setup_that_cannot_work_exits_with_1() {
    let (code, out, err) = ended(asking_nobody()).await;
    assert_eq!(code, Some(1), "{out}{err}");
    assert!(err.contains("EILEEN_DATA_DIR"), "{err}");
}

#[tokio::test]
async fn a_text_cannot_be_rendered_without_the_voice_and_nothing_is_made() {
    let data = std::env::temp_dir().join(format!("eileen-render-process-{}", std::process::id()));
    let out = data.with_extension("wav");
    let render = |args: &[&str]| {
        let line = [&["voice", "render", "private words"][..], args].concat();
        let spec = ChildSpec::new("eileen-speech", env!("CARGO_BIN_EXE_eileen-speech")).args(line);
        ended(spec.envs([("EILEEN_DATA_DIR", &data)]))
    };
    let to = ["--out", out.to_str().unwrap()];
    let nobody = [&to[..], &["--voice", "nobody"]].concat();
    for (args, exit, expected) in
        [(&[][..], 2, "--play"), (&nobody[..], 1, "hadley"), (&to[..], 1, "`eileen-speech setup`")]
    {
        let (code, said, err) = render(args).await;
        assert_eq!(code, Some(exit), "{args:?}: {said}{err}");
        assert!(err.contains(expected), "{args:?}: {err}");
        assert!(!err.contains("private words"), "{err}");
    }
    assert!(!data.exists() && !out.exists(), "something was made");
}

/// The rule for `eileen run`'s data folder is in `eileen-runtime`, which this crate may not use
/// (BUILD.md 3.1), so both programs are asked in the same environments. Setup prints where the
/// models go and makes nothing. The run makes its folder, with its logs, and then stops, since
/// its recording is not there.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn setup_and_eileen_run_take_the_same_data_folder() {
    /// The environment, and the data folder it gives under the root.
    type Case = (&'static [(&'static str, &'static str)], Option<&'static str>);

    // `eileen` stands beside this binary once its own crate's tests are built, as CI builds all.
    // Building this crate alone leaves an older `eileen` as it is, so only a run over the whole
    // workspace holds the two rules together, and a failure below names that cause.
    const STALE: &str = "`eileen` may be older than its source: `cargo xtask test -p eileen-cli` \
                         builds it again";
    let eileen = Path::new(env!("CARGO_BIN_EXE_eileen-speech")).with_file_name("eileen");
    if !eileen.is_file() {
        assert!(std::env::var_os("CI").is_none(), "not built: {}", eileen.display());
        eprintln!("skipped: build the tests of eileen-cli first");
        return;
    }
    let root = std::env::temp_dir().join(format!("eileen-setup-folder-{}", std::process::id()));
    let root = Root(root);
    // `@` stands for the root, where both programs start.
    let cases: [Case; 9] = [
        (&[("EILEEN_DATA_DIR", "@/own"), ("XDG_DATA_HOME", "@/x"), ("HOME", "@/h")], Some("own")),
        (&[("EILEEN_DATA_DIR", "own"), ("HOME", "@/h")], Some("own")),
        (&[("EILEEN_DATA_DIR", ""), ("XDG_DATA_HOME", "@/x"), ("HOME", "@/h")], Some("x/eileen")),
        (&[("LOCALAPPDATA", "@/l"), ("XDG_DATA_HOME", "@/x")], Some("x/eileen")),
        (&[("XDG_DATA_HOME", "x"), ("HOME", "@/h")], Some("h/.local/share/eileen")),
        (&[("XDG_DATA_HOME", ""), ("HOME", "@/h")], Some("h/.local/share/eileen")),
        (&[("XDG_STATE_HOME", "@/s"), ("HOME", "@/h")], Some("h/.local/share/eileen")),
        (&[("XDG_STATE_HOME", "@/s"), ("LOCALAPPDATA", "@/l"), ("HOME", "h")], None),
        (&[], None),
    ];
    for (vars, expected) in cases {
        drop(fs::remove_dir_all(&root.0));
        fs::create_dir_all(&root.0).unwrap();
        let expected = expected.map(|folder| root.0.join(folder));
        let at = root.0.to_str().unwrap();
        let asked = |spec: ChildSpec| {
            let vars = vars.iter().map(|(name, value)| (name, value.replace('@', at)));
            ended(ChildSpec { env_clear: true, cwd: Some(root.0.clone()), ..spec.envs(vars) })
        };

        let (_, out, err) = asked(asking_nobody()).await;
        let to = |line: &str| line.strip_prefix("Eileen's speech models go to ").map(PathBuf::from);
        let models = out.lines().next().and_then(to).map(|models| root.0.join(models));
        assert_eq!(models, expected.as_ref().map(|data| data.join("models")), "{vars:?}: {err}");
        assert!(fs::read_dir(&root.0).unwrap().next().is_none(), "{vars:?}: setup made something");

        // A capture in place of the speakers, as every test's run of `eileen` gives.
        let run = ["run", "--audio-source", "wav:not-there.wav", "--audio-sink", "capture:never"];
        let (_, _, err) = asked(ChildSpec::new("eileen", &eileen).args(run)).await;
        let why = if expected.is_some() { "its file cannot be read" } else { "EILEEN_DATA_DIR" };
        assert!(err.contains(why), "{vars:?}: {err} ({STALE})");
        let mut made = root.0.clone();
        while !made.join("logs").is_dir() {
            let Some(entry) = fs::read_dir(&made).unwrap().next() else { break };
            made = entry.unwrap().path();
        }
        let made = (made != root.0).then_some(made);
        assert_eq!(made, expected, "{vars:?}: the folder of the run ({STALE})");
    }
}
