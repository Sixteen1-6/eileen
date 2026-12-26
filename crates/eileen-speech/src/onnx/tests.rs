//! The pinned library itself, where `cargo xtask fetch-native` has put it and `cargo xtask` names
//! it in `ORT_DYLIB_PATH`. Without it each test here says it was skipped, and fails under CI,
//! which fetches it first. A process opens one library at most: nextest gives each test its own.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::{env, fs, thread};

use sha2::{Digest as _, Sha256};

use super::*;
use crate::models::{Model, SILERO_VAD, hex, listed};

/// The pinned library, or `None` where nobody fetched it. CI's test jobs fetch it first on every
/// system, so there a missing one fails.
fn pinned() -> Option<PathBuf> {
    let named = env::var_os("ORT_DYLIB_PATH").filter(|path| !path.is_empty()).map(PathBuf::from);
    if let Some(path) = named.filter(|path| path.is_file()) {
        return Some(path);
    }
    let missing = "no ONNX Runtime in ORT_DYLIB_PATH: run `cargo xtask fetch-native`";
    assert!(env::var_os("CI").is_none(), "{missing}");
    eprintln!("skipped: {missing}");
    None
}

/// No model is needed for this, so CI runs it where it fetches the library: there a machine
/// reads the build text of the pinned file.
#[test]
fn the_pinned_library_opens_for_every_thread_that_asks() {
    let Some(path) = pinned() else { return };
    let opened = AtomicU32::new(0);
    thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| library::open().map(|()| opened.fetch_add(1, Ordering::Relaxed)));
        }
    });
    // Here, and once, the reason: which file it was, and what its build text says.
    library::open().unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(opened.into_inner(), 8);
    println!("{}: {}", path.display(), ort::info());
}

/// A model ONNX Runtime refuses is the model's fault, once the library is open.
#[test]
fn a_model_that_is_no_graph_is_refused_by_the_open_library() {
    if pinned().is_none() {
        return;
    }
    let no_model = crate::models::tests::read(Some(b"abc")).unwrap();
    let refused = session(&no_model, 1, &["input"], &["output"]).unwrap_err();
    assert!(matches!(refused, LoadError::Model(_)), "{refused}");
}

#[test]
fn a_large_model_s_weights_are_packed_once_on_linux_and_never_kept_twice_elsewhere() {
    let linux = Large::on(true).entries;
    assert!(linux.contains(&("session.use_device_allocator_for_initializers", "1")), "{linux:?}");
    assert!(linux.iter().all(|(key, _)| *key != "session.disable_prepacking"), "{linux:?}");
    let elsewhere = Large { entries: &[("session.disable_prepacking", "1")], spins: false };
    assert_eq!(Large::on(false), elsewhere);
}

#[test]
fn a_large_model_s_threads_spin_only_for_a_time_and_where_they_stop_with_the_run() {
    let bounds =
        [("session.force_spinning_stop", "1"), ("session.intra_op.spin_duration_us", "1000")];
    for (linux, spins) in [(true, true), (false, false)] {
        let large = Large::on(linux);
        let bounded = bounds.map(|bound| large.entries.contains(&bound));
        assert_eq!((large.spins, bounded), (spins, [spins; 2]), "{linux}");
    }
}

/// A folder of its own under the system's one for temporary files, gone with the value.
struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.0));
    }
}

/// A graph small enough to write by hand, so both ways to a session are run without a model.
#[test]
fn a_graph_runs_from_its_bytes_and_from_its_file() {
    if pinned().is_none() {
        return;
    }
    let folder = Folder(env::temp_dir().join(format!("eileen-onnx-{}-graph", std::process::id())));
    fs::create_dir_all(&folder.0).unwrap();
    let graph = identity();
    let model = Model {
        file: "identity.onnx".to_owned(),
        size: u64::try_from(graph.len()).unwrap(),
        sha256: hex(&Sha256::digest(&graph)),
        ..listed(SILERO_VAD).unwrap()
    };
    fs::write(Path::new(&folder.0).join(&model.file), &graph).unwrap();
    let bytes = model.read(&folder.0).unwrap();
    let file = model.check(&folder.0).unwrap();

    let (x, y) = (&["x"][..], &["y"][..]);
    for loaded in [session(&bytes, 1, x, y), open_file(&file, 1, x, y)] {
        let mut session = loaded.unwrap();
        let input = ort::value::TensorRef::from_array_view(([2_usize], [0.5_f32, -3.0].as_slice()));
        let outputs = session.run(ort::inputs!["x" => input.unwrap()]).unwrap();
        assert_eq!(values(&outputs, "y").unwrap(), [0.5, -3.0]);
        assert!(values(&outputs, "z").is_err());
    }
    for refused in [session(&bytes, 1, y, x), open_file(&file, 1, x, x)] {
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
