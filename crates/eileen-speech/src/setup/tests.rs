//! The command over a scripted transport, a person who types, and one who is not there.

use std::cell::RefCell;
use std::future::ready;

use super::fetch::{Answer, NoAnswer};
use super::testing::{Folder, entry};
use super::*;

const NVIDIA: &str = "NVIDIA Open Model License";

/// Serves each file's bytes under its address, and nothing under any other.
#[derive(Default)]
struct Files {
    files: BTreeMap<String, Vec<u8>>,
    asked: RefCell<Vec<String>>,
}

impl Transport for &Files {
    fn get(&self, url: &str, _from: u64) -> impl Future<Output = Result<Answer, NoAnswer>> {
        self.asked.borrow_mut().push(url.to_owned());
        let why = || NoAnswer { why: "curl: (60) no such file".to_owned(), passes: false };
        ready(self.files.get(url).ok_or_else(why).map(|file| {
            let head = Head { status: 200, length: Some(file.len() as u64), ..Head::default() };
            Answer { head, body: Box::new(io::Cursor::new(file.clone())) }
        }))
    }
}

/// Three models: two anyone may take, and one whose license asks to be accepted.
fn three() -> (BTreeMap<String, Model>, Files) {
    let mut files = Files::default();
    let mut list = BTreeMap::new();
    for (name, size) in [("asr", 2_500_000), ("turn", 700_000), ("vad", 40)] {
        let bytes = vec![name.as_bytes()[0]; size];
        let url = format!("https://models.example/{name}.onnx");
        let mut model =
            Model { file: format!("{name}/{name}.onnx"), url: url.clone(), ..entry(&bytes) };
        if name == "asr" {
            model.license = NVIDIA.to_owned();
            model.terms = Some("https://nvidia.example/license".to_owned());
            model.redirects = vec!["cdn.example".to_owned()];
        }
        files.files.insert(url, bytes);
        list.insert(name.to_owned(), model);
    }
    (list, files)
}

/// Runs setup in `folder` with what the person types, or with no terminal. Returns all it printed
/// too.
async fn run(
    (list, files): &(BTreeMap<String, Model>, Files),
    folder: &Folder,
    args: &[&str],
    typed: Option<&str>,
) -> (Result<(), SetupError>, String) {
    let models = folder.0.join("models");
    let fetcher = Fetcher { transport: files, models, waits: Waits::default() };
    run_with(list, &fetcher, args, typed).await
}

async fn run_with(
    list: &BTreeMap<String, Model>,
    fetcher: &Fetcher<&Files>,
    args: &[&str],
    typed: Option<&str>,
) -> (Result<(), SetupError>, String) {
    use clap::Parser as _;
    let line = [&["eileen-speech", "setup"][..], args].concat();
    let Some(crate::cli::SpeechCommand::Setup(args)) =
        crate::cli::SpeechCli::try_parse_from(line).unwrap().command
    else {
        panic!("not setup")
    };
    let mut out = Vec::new();
    let mut typed = typed.map(str::as_bytes);
    let answers: Option<&mut dyn BufRead> = match &mut typed {
        Some(typed) => Some(typed),
        None => None,
    };
    let ended = setup(list, &args, fetcher, &mut Talk { out: &mut out, answers }).await;
    (ended, String::from_utf8(out).unwrap())
}

const ALL: [&str; 4] =
    ["models/.setup.lock", "models/asr/asr.onnx", "models/turn/turn.onnx", "models/vad/vad.onnx"];

#[tokio::test(start_paused = true)]
async fn everything_is_said_before_anything_is_asked_of_the_network() {
    let (world, folder) = (three(), Folder::new("said"));
    let (ended, said) = run(&world, &folder, &[], Some("y\nn\n")).await;
    assert!(matches!(ended, Err(SetupError::Declined)), "{ended:?}");
    for part in [
        folder.0.join("models").to_str().unwrap(),
        "asr: 2.5 MB, NVIDIA Open Model License",
        "from https://models.example/asr.onnx",
        "by way of cdn.example",
        "turn: 0.7 MB, MIT",
        "vad: 0.1 MB, MIT",
        "Read the NVIDIA Open Model License at https://nvidia.example/license. Do you accept it?",
        "Fetch 3 files, 3.2 MB? [y/N]",
    ] {
        assert!(said.contains(part), "{part:?} is missing from:\n{said}");
    }
    assert!(world.1.asked.borrow().is_empty(), "asked before the yes");
    assert_eq!(folder.files(), [""; 0], "and made nothing");
    assert!(!folder.0.join("models").exists(), "not even the folder");
}

#[tokio::test(start_paused = true)]
async fn only_a_yes_is_a_yes() {
    for (typed, fetched) in [
        ("y\ny\n", true),
        ("YES\n Yes \n", true),
        ("y\n\n", false),
        ("y\n", false),
        ("y\nyeah no\n", false),
    ] {
        let (world, folder) = (three(), Folder::new("yes"));
        let (ended, _) = run(&world, &folder, &[], Some(typed)).await;
        assert_eq!(ended.is_ok(), fetched, "{typed:?}: {ended:?}");
        assert_eq!(folder.files().len(), if fetched { ALL.len() } else { 0 }, "{typed:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn without_a_terminal_it_takes_the_flag() {
    let (world, folder) = (three(), Folder::new("flag"));
    let (ended, _) = run(&world, &folder, &["--accept-license", NVIDIA], None).await;
    assert!(matches!(ended, Err(SetupError::NoTerminal)), "{ended:?}");
    assert!(world.1.asked.borrow().is_empty());

    let (ended, said) = run(&world, &folder, &["--yes", "--accept-license", NVIDIA], None).await;
    ended.unwrap();
    assert_eq!(folder.files(), ALL);
    for name in ["asr", "turn", "vad"] {
        let both = format!("{name}: fetching\n{name}: fetched and checked\n");
        assert!(said.contains(&both), "{said}");
    }

    // The second time there is nothing to ask, and nobody is.
    let asked = world.1.asked.borrow().len();
    let (ended, said) = run(&world, &folder, &[], None).await;
    ended.unwrap();
    assert!(said.contains("Every model is in place."), "{said}");
    assert_eq!(world.1.asked.borrow().len(), asked);
}

#[tokio::test(start_paused = true)]
async fn yes_to_the_download_accepts_no_license() {
    // The license is asked about on a terminal, and is not accepted without one.
    for typed in [None, Some("n\n"), Some("\n")] {
        let (world, folder) = (three(), Folder::new("license"));
        let flags = ["--yes", "--accept-license", "MIT"];
        let (ended, said) = run(&world, &folder, &flags, typed).await;
        assert!(matches!(ended, Err(SetupError::NotAccepted)), "{ended:?}");
        assert!(said.contains("asr: not fetched"), "{said}");
        assert!(!world.1.asked.borrow().iter().any(|url| url.contains("asr")));
        assert_eq!(folder.files(), [ALL[0], ALL[2], ALL[3]], "the others are fetched");
    }
    let (world, folder) = (three(), Folder::new("license"));
    run(&world, &folder, &["--yes"], Some("y\n")).await.0.unwrap();
    assert_eq!(folder.files(), ALL);
}

#[tokio::test(start_paused = true)]
async fn one_model_that_fails_does_not_stop_the_others() {
    let (mut world, folder) = (three(), Folder::new("fails"));
    world.1.files.remove("https://models.example/asr.onnx");
    let flags = ["--yes", "--accept-license", NVIDIA];
    let (ended, said) = run(&world, &folder, &flags, None).await;
    assert!(matches!(ended, Err(SetupError::Failed(1))), "{ended:?}");
    // Asking again cannot help here, so nothing says it would.
    assert_eq!(ended.unwrap_err().to_string(), "1 of the models could not be fetched");
    assert!(said.contains("asr: not fetched: no answer: curl: (60) no such file"), "{said}");
    assert!(said.contains("vad: fetched and checked"), "{said}");
    // Only what is missing is fetched the next time.
    let again = three();
    let (ended, said) = run(&again, &folder, &flags, None).await;
    ended.unwrap();
    assert!(said.contains("Fetching 1 file, 2.5 MB."), "{said}");
    assert_eq!(*again.1.asked.borrow(), ["https://models.example/asr.onnx"]);
}

#[tokio::test(start_paused = true)]
async fn a_place_that_cannot_be_read_stops_only_its_own_model() {
    let (world, folder) = (three(), Folder::new("unreadable"));
    std::fs::create_dir_all(folder.0.join(ALL[1])).unwrap();
    let flags = ["--yes", "--accept-license", NVIDIA];
    let (ended, said) = run(&world, &folder, &flags, None).await;
    assert!(matches!(ended, Err(SetupError::Failed(1))), "{ended:?}");
    assert!(said.contains("asr: not fetched: ") && said.contains("asr.onnx: "), "{said}");
    assert_eq!(folder.files(), [ALL[0], ALL[2], ALL[3]], "the others are fetched");
}

#[tokio::test(start_paused = true)]
async fn a_large_file_says_how_far_it_is() {
    let bytes = vec![1; 25_000_000];
    let model = entry(&bytes);
    let files = Files { files: [(model.url.clone(), bytes)].into(), ..Files::default() };
    let world = ([("big".to_owned(), model)].into(), files);
    let (ended, said) = run(&world, &Folder::new("far"), &["--yes"], None).await;
    ended.unwrap();
    let steps: Vec<_> = said.lines().filter(|line| line.contains(" of 25.0 MB")).collect();
    let expected: Vec<_> = (1..10).map(|step| format!("  big: {step}0% of 25.0 MB")).collect();
    assert_eq!(steps, expected);
}

/// A case's label, its environment by name and value, and the data folder it gives off Windows
/// (Linux and macOS) and on Windows, `None` for [`SetupError::NoDataFolder`] (BUILD.md 2.15).
type Case = (
    &'static str,
    &'static [(&'static str, &'static str)],
    Option<&'static str>,
    Option<&'static str>,
);

/// Off Windows, the answers of `eileen run` (`cli::incident::data_dir` in `eileen-runtime`).
const CASES: &[Case] = &[
    (
        "EILEEN_DATA_DIR comes first",
        &[
            ("EILEEN_DATA_DIR", "test"),
            ("LOCALAPPDATA", "local"),
            ("XDG_DATA_HOME", "/data"),
            ("HOME", "/home/sam"),
        ],
        Some("test"),
        Some("test"),
    ),
    (
        "an empty EILEEN_DATA_DIR counts as unset",
        &[("EILEEN_DATA_DIR", ""), ("LOCALAPPDATA", "local"), ("XDG_DATA_HOME", "/data")],
        Some("/data/eileen"),
        Some("local/eileen"),
    ),
    (
        "an absolute XDG_DATA_HOME before HOME, and never the state folder",
        &[("XDG_DATA_HOME", "/data"), ("XDG_STATE_HOME", "/state"), ("HOME", "/home/sam")],
        Some("/data/eileen"),
        None,
    ),
    (
        "a relative XDG_DATA_HOME is ignored",
        &[("XDG_DATA_HOME", "data"), ("HOME", "/home/sam")],
        Some("/home/sam/.local/share/eileen"),
        None,
    ),
    (
        "an empty XDG_DATA_HOME is ignored",
        &[("XDG_DATA_HOME", ""), ("HOME", "/home/sam")],
        Some("/home/sam/.local/share/eileen"),
        None,
    ),
    (
        "LOCALAPPDATA is not read off Windows",
        &[("LOCALAPPDATA", "local"), ("HOME", "/home/sam")],
        Some("/home/sam/.local/share/eileen"),
        Some("local/eileen"),
    ),
    ("LOCALAPPDATA alone", &[("LOCALAPPDATA", "local")], None, Some("local/eileen")),
    ("no HOME", &[("XDG_DATA_HOME", "data"), ("XDG_STATE_HOME", "/state")], None, None),
    ("a relative HOME", &[("HOME", "home")], None, None),
    ("nothing set", &[], None, None),
];

#[test]
fn the_data_folder_follows_section_2_15_on_each_os() {
    let wrong: Vec<_> = CASES
        .iter()
        .filter_map(|&(case, vars, off_windows, on_windows)| {
            let expected = if cfg!(windows) { on_windows } else { off_windows };
            let expected = expected.map(PathBuf::from);
            let found = data_folder(|key| {
                vars.iter().find(|(name, _)| *name == key).map(|(_, value)| value.into())
            });
            (found != expected).then(|| format!("{case}: {found:?}, not {expected:?}"))
        })
        .collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Setup as [`super::run`] does it, but for the transport, with nothing set but `XDG_DATA_HOME`.
/// The folders are made and followed as `eileen run` makes and follows its own: with the mode the
/// umask gives, through a link, and with no change to one that is there.
#[cfg(target_os = "linux")]
#[tokio::test(start_paused = true)]
async fn on_linux_the_models_go_where_the_run_keeps_its_data() {
    use std::fs;
    use std::os::unix::fs::{PermissionsExt, symlink};

    let mode = |path: &std::path::Path| fs::metadata(path).unwrap().permissions().mode() & 0o7777;
    let flags = ["--yes", "--accept-license", NVIDIA];
    for linked in [false, true] {
        let (world, folder) = (three(), Folder::new("xdg"));
        let (base, elsewhere) = (folder.0.join("share"), folder.0.join("elsewhere"));
        let data = base.join("eileen");
        fs::create_dir_all(&elsewhere).unwrap();
        let usual = mode(&elsewhere);
        if linked {
            fs::create_dir_all(&base).unwrap();
            fs::set_permissions(&elsewhere, PermissionsExt::from_mode(0o700)).unwrap();
            symlink(&elsewhere, &data).unwrap();
        }
        let var = |name: &str| (name == "XDG_DATA_HOME").then(|| base.clone().into_os_string());
        let (ended, said) =
            run_with(&world.0, &fetcher(var, &world.1).unwrap(), &flags, None).await;
        ended.unwrap();
        let models = data.join("models");
        assert!(said.starts_with(&format!("Eileen's speech models go to {}\n", models.display())));
        // An engine is given its model by the same call.
        for (name, model) in &world.0 {
            model.read(&models).unwrap_or_else(|error| panic!("{name}, linked {linked}: {error}"));
        }
        assert_eq!(fs::symlink_metadata(&data).unwrap().is_symlink(), linked, "left as it was");
        assert_eq!(elsewhere.join("models").is_dir(), linked, "through the link alone");
        assert_eq!(mode(&data), if linked { 0o700 } else { usual }, "linked {linked}");
        assert_eq!(mode(&models), usual, "linked {linked}");
    }
}
