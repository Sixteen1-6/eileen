//! Which file is opened and which build is taken, and the pinned library itself where
//! `cargo xtask fetch-native` has put it.

use std::io::ErrorKind;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;

use sha2::{Digest as _, Sha256};

use super::*;
use crate::models::{Model, SILERO_VAD, hex, listed};

/// A folder of its own under the system's one for temporary files, gone with the value.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let folder = env::temp_dir().join(format!("eileen-onnx-{}-{name}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.0));
    }
}

fn beside(folder: &str) -> PathBuf {
    Path::new(folder).join(LIBRARY)
}

#[test]
fn choose_for_a_release_build_never_reads_the_variable() {
    let set = || panic!("a release build asked for ORT_DYLIB_PATH");
    let path = choose(false, set, || Ok(PathBuf::from("app/eileen-speech"))).unwrap();
    assert_eq!(path, beside("app"));
}

/// Every test binary is a debug build, so no test sees what [`library`] does in a release. This
/// holds the one line that decides it: a release build asks [`choose`] as a release build.
#[test]
fn library_asks_choose_as_the_build_it_is() {
    let source = include_str!("../onnx.rs");
    let body = source
        .split_once("pub(crate) fn library() -> Result<PathBuf, StartError> {")
        .and_then(|(_, rest)| rest.split_once("\n}\n"))
        .map(|(body, _)| body.trim());
    assert_eq!(
        body,
        Some(
            r#"choose(cfg!(debug_assertions), || env::var_os("ORT_DYLIB_PATH"), env::current_exe)"#
        ),
        "library() passes whether this is a debug build, and nothing else decides it"
    );
}

#[test]
fn a_debug_build_takes_the_variable_and_else_the_file_beside_it() {
    let program = || Ok(PathBuf::from("app/eileen-speech"));
    let path = choose(true, || Some("cache/other.lib".into()), program).unwrap();
    assert_eq!(path, Path::new("cache/other.lib"));
    for set in [None, Some(OsString::new())] {
        assert_eq!(choose(true, || set, program).unwrap(), beside("app"));
    }
    let lost = choose(true, || None, || Err(ErrorKind::NotFound.into()));
    assert!(matches!(lost, Err(StartError::NoProgram(_))), "{lost:?}");
}

/// The text of a library built from the v1.28.2 tag names its commit, in as many digits as git
/// took in the clone it was built from.
#[test]
fn only_a_build_of_the_pinned_commit_is_taken() {
    let text = |commit: &str| {
        format!("ORT Build Info: git-branch=HEAD, git-commit-id={commit}, build type=Release")
    };
    for commit in ["33ca962", "33ca962823", COMMIT] {
        assert!(is_pinned(&text(commit)), "{commit}");
    }
    // 1.27.0's, one that only starts the same, too few digits to tell, and none.
    for commit in ["8f0278c", "33ca962f", "33ca96", "", "-33ca962"] {
        assert!(!is_pinned(&text(commit)), "{commit}");
    }
    assert!(!is_pinned("ORT Build Info: build type=Release"));
    assert!(!is_pinned("33ca962"));
    assert!(!is_pinned(""));
    // The commit may end the text.
    assert!(is_pinned("git-commit-id=33ca962"));
}

/// Everything that can be wrong with the file before any of its code has run, each said with its
/// full path. A missing file can come later. A file that did not open stays refused: `ort` would
/// take the next try for a success, and then crash.
///
/// `ort` has one library in a process, so this test and those below each need a process of their
/// own, which nextest gives them.
#[test]
fn a_file_that_is_no_library_is_refused_by_its_full_path() {
    let folder = Folder::new("refused");
    let path = folder.0.join(LIBRARY);
    let named = path.display().to_string();

    let missing = start(&path).unwrap_err();
    assert!(matches!(&missing, StartError::Missing { .. }), "{missing:?}");
    assert!(missing.to_string().contains(&named), "{missing}");

    fs::write(&path, b"no library").unwrap();
    let refused = start(&path).unwrap_err();
    let StartError::Unloadable { why, .. } = &refused else { panic!("{refused:?}") };
    assert!(refused.to_string().contains(&named), "{refused}");
    // libloading says "dlopen failed" or "LoadLibraryExW failed", and then comes the system's own
    // reason, which `ort` leaves out.
    let (_, system) = why.split_once(" failed: ").unwrap_or_else(|| panic!("no reason: {why}"));
    assert!(!system.trim().is_empty(), "{why}");

    let again = start(&path).unwrap_err();
    assert_eq!(again.to_string(), refused.to_string());
    let elsewhere = start(&folder.0.join("elsewhere").join(LIBRARY)).unwrap_err();
    assert!(matches!(&elsewhere, StartError::Another { first, .. } if *first == path));
}

/// `ort` would hand a bare name to the system's loader, which searches for it.
#[test]
fn a_path_that_is_not_full_is_never_searched_for() {
    for path in [LIBRARY, "./libonnxruntime.dylib", ""] {
        let refused = start(Path::new(path)).unwrap_err();
        assert!(matches!(refused, StartError::NotFull { .. }), "{refused:?}");
    }
}

/// The pinned library, or `None` where nobody fetched it. CI fetches it before the tests, so there
/// a missing one fails.
fn pinned() -> Option<PathBuf> {
    let path = library().unwrap();
    if path.is_file() {
        return Some(path);
    }
    let missing = format!("no ONNX Runtime at {}: run `cargo xtask fetch-native`", path.display());
    assert!(env::var_os("CI").is_none(), "{missing}");
    eprintln!("skipped: {missing}");
    None
}

/// No model is needed for this, so CI runs it on Windows and on macOS: there a machine reads the
/// build text of both pinned files.
#[test]
fn the_pinned_library_starts_for_every_thread_that_asks() {
    let Some(path) = pinned() else { return };
    let started = AtomicU32::new(0);
    thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| start(&path).map(|_| started.fetch_add(1, Ordering::Relaxed)));
        }
    });
    // Here, and once, the reason: which file it was, and what its build text says.
    start(&path).unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(started.into_inner(), 8);
    println!("{}: {}", path.display(), ort::info());

    // `ort` would say yes to any path now and go on with the first library.
    let folder = Folder::new("another");
    for other in [folder.0.join(LIBRARY), PathBuf::from(LIBRARY)] {
        let refused = start(&other).unwrap_err();
        assert!(matches!(&refused, StartError::Another { first, .. } if *first == path));
    }
}

/// A graph small enough to write by hand, so both ways to a session are run without a model.
#[test]
fn a_graph_runs_from_its_bytes_and_from_its_file() {
    let Some(path) = pinned() else { return };
    let runtime = start(&path).unwrap_or_else(|error| panic!("{error}"));
    let folder = Folder::new("graph");
    let graph = identity();
    let model = Model {
        file: "identity.onnx".to_owned(),
        size: u64::try_from(graph.len()).unwrap(),
        sha256: hex(&Sha256::digest(&graph)),
        ..listed(SILERO_VAD).unwrap()
    };
    fs::write(folder.0.join(&model.file), &graph).unwrap();
    let bytes = model.read(&folder.0).unwrap();
    let file = model.check(&folder.0).unwrap();

    let (x, y) = (&["x"][..], &["y"][..]);
    for loaded in [session(runtime, &bytes, 1, x, y), open_file(runtime, &file, 1, x, y)] {
        let mut session = loaded.unwrap();
        let input = ort::value::TensorRef::from_array_view(([2_usize], [0.5_f32, -3.0].as_slice()));
        let outputs = session.run(ort::inputs!["x" => input.unwrap()]).unwrap();
        assert_eq!(values(&outputs, "y").unwrap(), [0.5, -3.0]);
        assert!(values(&outputs, "z").is_err());
    }
    for refused in [session(runtime, &bytes, 1, y, x), open_file(runtime, &file, 1, x, x)] {
        let refused = refused.unwrap_err().to_string();
        assert!(refused.contains(r#"it takes ["x"] and gives ["y"]"#), "{refused}");
    }
}

/// An ONNX model whose one node copies two numbers from `x` to `y`, in the format of
/// [onnx.proto](https://github.com/onnx/onnx/blob/v1.18.0/onnx/onnx.proto).
fn identity() -> Vec<u8> {
    /// A field that holds bytes, text or a message, each under 128 bytes long here.
    fn field(number: u8, content: &[u8]) -> Vec<u8> {
        let mut field = vec![number << 3 | 2, u8::try_from(content.len()).unwrap()];
        assert!(content.len() < 128, "a longer field has a longer length");
        field.extend_from_slice(content);
        field
    }
    /// A field that holds a number, under 128 here.
    fn number(number: u8, value: u8) -> Vec<u8> {
        vec![number << 3, value]
    }
    // TypeProto.Tensor: elem_type FLOAT, and a shape of one dimension of 2.
    let shape = field(1, &number(1, 2));
    let tensor = [number(1, 1), field(2, &shape)].concat();
    let value = |name: &[u8]| [field(1, name), field(2, &field(1, &tensor))].concat();
    let node = [field(1, b"x"), field(2, b"y"), field(4, b"Identity")].concat();
    let graph = [field(1, &node), field(2, b"g"), field(11, &value(b"x")), field(12, &value(b"y"))];
    // ModelProto: ir_version 8, the graph, and version 13 of ONNX's own operators.
    [number(1, 8), field(7, &graph.concat()), field(8, &number(2, 13))].concat()
}
