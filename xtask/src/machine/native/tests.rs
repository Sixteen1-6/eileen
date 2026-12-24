//! The Linux arm on small archives made here with the system's own tar, and a download that only
//! writes a file: nothing in these tests reaches the network.

use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use super::{LOCK, Library, ONNX_RUNTIME};
use crate::cli::FetchNativeOptions;
use crate::machine::{LINUX_X64, NativeArchive, native_env_in};
use crate::repo::mem::ScratchGit;
use crate::sha256;

/// The folder a made-up archive unpacks to, and the library in it.
const FOLDER: &str = "onnxruntime-t-9";
const LIBRARY: &str = "onnxruntime-t-9/lib/libort.so.9";
const BYTES: &str = "the library";

/// A made-up archive with its pin, and a native folder to fetch it into.
struct Machine {
    scratch: ScratchGit,
    library: Library,
    archive: Vec<u8>,
}

impl Machine {
    /// `fill` puts files in the folder the archive is made of; tar takes `onnxruntime-t-9` from
    /// it, with the options and other names of `more`.
    fn new(fill: impl FnOnce(&Path), more: &[&str]) -> Self {
        let scratch = ScratchGit::new("native-library");
        let made = scratch.path().join("made");
        fs::create_dir_all(made.join(FOLDER)).unwrap();
        fill(&made);
        let packed = scratch.path().join("made.tgz");
        let mut tar = Command::new("tar");
        tar.args(["--create", "--gzip", "--absolute-names", "--sort=name", "--file"]).arg(&packed);
        tar.arg("--directory").arg(&made).args(more).arg(FOLDER);
        assert!(tar.status().unwrap().success(), "tar made no archive");
        let archive = fs::read(&packed).unwrap();
        let sha256 = sha256::hex(&sha256::digest_reader(archive.as_slice()).unwrap());
        let library = Library {
            archive: NativeArchive {
                file: "onnxruntime-t-9.tgz",
                url: "https://example.invalid/onnxruntime-t-9.tgz",
                size: archive.len().try_into().unwrap(),
                sha256: sha256.leak(),
                folder: FOLDER,
            },
            prefix: "onnxruntime-t-",
            unzip: "--gzip",
            file: "libort.so.9",
            size: BYTES.len().try_into().unwrap(),
        };
        Self { scratch, library, archive }
    }

    fn root(&self) -> PathBuf {
        self.scratch.path().join("native")
    }

    /// `fetch-native` when the network gives `download`: how it ended, and what it said.
    fn fetch(&self, download: Option<&[u8]>, print_env: bool) -> (ExitCode, String) {
        let mut out = Vec::new();
        let mut network = |url: &str, to: &Path| {
            assert_eq!(url, self.library.archive.url);
            fs::write(to, download.expect("it downloads again")).is_ok()
        };
        let options = FetchNativeOptions { print_env };
        let ended = self.library.fetch(&self.root(), &mut network, options, &mut out).unwrap();
        (ended, String::from_utf8(out).unwrap())
    }

    /// Every file and folder of the native folder, by its path there, but the fetches' lock.
    fn kept(&self) -> Vec<String> {
        let mut kept = Vec::new();
        let mut folders = vec![self.root()];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder).unwrap().map(Result::unwrap) {
                let name = entry.path().strip_prefix(self.root()).unwrap().display().to_string();
                if entry.file_type().unwrap().is_dir() {
                    folders.push(entry.path());
                }
                if name != LOCK {
                    kept.push(name);
                }
            }
        }
        kept.sort();
        kept
    }
}

/// Puts the library, and what Microsoft's archive has beside it, in the folder `made`.
fn fill(made: &Path) {
    let lib = made.join(FOLDER).join("lib");
    fs::create_dir_all(&lib).unwrap();
    fs::create_dir_all(made.join(FOLDER).join("include")).unwrap();
    fs::write(made.join(FOLDER).join("include/ort.h"), "a header").unwrap();
    fs::write(lib.join("libort.so.9"), BYTES).unwrap();
    symlink("libort.so.9", lib.join("libort.so")).unwrap();
    fs::write(lib.join("libort_providers_shared.so"), "another library").unwrap();
}

const WHOLE: [&str; 5] = [
    "onnxruntime-t-9",
    "onnxruntime-t-9.tgz",
    "onnxruntime-t-9.tgz.verified",
    "onnxruntime-t-9/lib",
    LIBRARY,
];

#[test]
fn the_library_alone_is_kept_and_named_to_cargo() {
    let machine = Machine::new(fill, &[]);
    assert_eq!(machine.library.env(&machine.root()), None, "nothing is there yet");
    let (ended, said) = machine.fetch(Some(&machine.archive), false);
    assert_eq!(ended, ExitCode::SUCCESS, "{said}");
    assert_eq!(machine.kept(), WHOLE);
    let path = machine.root().join(LIBRARY);
    assert_eq!(fs::read_to_string(&path).unwrap(), BYTES);
    let env = [("ORT_DYLIB_PATH".to_owned(), path.display().to_string())];
    assert_eq!(machine.library.env(&machine.root()).unwrap(), env);

    // Again: nothing is downloaded, and `--print-env` prints the variable alone.
    let (ended, printed) = machine.fetch(None, true);
    assert_eq!((ended, printed), (ExitCode::SUCCESS, format!("ORT_DYLIB_PATH={}\n", env[0].1)));
}

/// `native_env` hands every cargo run what this gives for the machine's own native folder.
#[test]
fn cargo_is_given_the_pinned_library_on_linux_x64() {
    let scratch = ScratchGit::new("native-env");
    let Library { archive, file, size, .. } = ONNX_RUNTIME;
    let marker = format!("{}.verified", archive.file);
    let library = format!("{}/lib/{file}", archive.folder);
    scratch.write(&library, "");
    assert_eq!(native_env_in(scratch.path()), None);
    scratch.write(&marker, archive.sha256);
    let path = scratch.path().join(library);
    // Of the right size, and empty of bytes on the disk.
    fs::File::options().write(true).open(&path).unwrap().set_len(size).unwrap();
    let env = vec![("ORT_DYLIB_PATH".to_owned(), path.display().to_string())];
    assert_eq!(native_env_in(scratch.path()), LINUX_X64.then_some(env));
}

#[test]
fn a_download_of_another_size_or_hash_is_never_unpacked() {
    let machine = Machine::new(fill, &[]);
    let longer = [machine.archive.as_slice(), b"\0"].concat();
    let mut other = machine.archive.clone();
    // The time in gzip's header, which tar does not look at: this archive would unpack.
    other[4] ^= 1;
    for download in [&longer, &other] {
        let (ended, said) = machine.fetch(Some(download), false);
        assert_eq!(ended, ExitCode::from(crate::EXIT_FINDINGS), "{said}");
        assert!(said.contains("does not match the pinned size and hash"), "{said}");
        assert_eq!(machine.kept(), <[&str; 0]>::default());
        assert_eq!(machine.library.env(&machine.root()), None);
    }
}

/// Puts something in the library's place, whose path it is given.
type Shape<'a> = &'a dyn Fn(&Path);

#[test]
fn an_archive_whose_library_is_missing_or_a_link_is_refused() {
    let outside = ScratchGit::new("native-outside");
    outside.write("library", BYTES);
    let elsewhere = outside.path().join("library");
    let shapes: [(&str, Shape<'_>); 5] = [
        ("nothing", &|_| {}),
        ("a link", &|place| symlink(&elsewhere, place).unwrap()),
        ("a second name of another file", &|place| {
            let first = place.with_file_name("a.so");
            fs::write(&first, BYTES).unwrap();
            fs::hard_link(first, place).unwrap();
        }),
        ("a folder", &|place| fs::create_dir_all(place).unwrap()),
        ("a longer file", &|place| fs::write(place, "the library, and more").unwrap()),
    ];
    for (what, shape) in shapes {
        let machine = Machine::new(
            |made| {
                fs::create_dir_all(made.join(FOLDER).join("lib")).unwrap();
                shape(&made.join(LIBRARY));
            },
            &[],
        );
        let (ended, said) = machine.fetch(Some(&machine.archive), false);
        assert_eq!(ended, ExitCode::from(crate::EXIT_ERROR), "{what}: {said}");
        assert!(said.contains(&format!("does not hold {LIBRARY}, a plain file")), "{what}: {said}");
        assert_eq!(machine.kept(), ["onnxruntime-t-9.tgz"], "{what}");
    }
}

#[test]
fn no_name_or_link_in_an_archive_leads_out_of_the_native_folder() {
    let outside = ScratchGit::new("native-outside");
    // `escaped` under a name that climbs out of the native folder, and one that starts at the
    // root; and the library behind a `lib` that is a link to another folder.
    let full = outside.path().join("full");
    let rename = format!("--transform=flags=r;s,^full$,{},", full.display());
    let machine = Machine::new(
        |made| {
            fs::write(made.join("escaped"), "climbed").unwrap();
            fs::write(made.join("full"), "climbed").unwrap();
            fs::write(made.join("library"), BYTES).unwrap();
            symlink(outside.path(), made.join(FOLDER).join("lib")).unwrap();
        },
        &[
            "--transform=flags=r;s,^escaped$,../../escaped,",
            &rename,
            &format!("--transform=flags=r;s,^library$,{LIBRARY},"),
            "escaped",
            "full",
            "onnxruntime-t-9/lib",
            "library",
        ],
    );
    let (ended, said) = machine.fetch(Some(&machine.archive), false);
    assert_eq!(ended, ExitCode::SUCCESS, "{said}");
    assert_eq!(machine.kept(), WHOLE);
    assert!(fs::symlink_metadata(machine.root().join(FOLDER).join("lib")).unwrap().is_dir());
    let names = |folder: &Path| -> Vec<String> {
        let entries = fs::read_dir(folder).unwrap().map(Result::unwrap);
        let mut names: Vec<_> =
            entries.map(|entry| entry.file_name().into_string().unwrap()).collect();
        names.sort();
        names
    };
    assert_eq!(names(outside.path()), [".git"]);
    assert_eq!(names(machine.scratch.path()), [".git", "made", "made.tgz", "native"]);
}

#[test]
fn a_library_cut_short_or_replaced_by_a_link_is_unpacked_again_without_a_download() {
    let machine = Machine::new(fill, &[]);
    assert_eq!(machine.fetch(Some(&machine.archive), false).0, ExitCode::SUCCESS);
    let path = machine.root().join(LIBRARY);
    machine.scratch.write("elsewhere", BYTES);
    let elsewhere = machine.scratch.path().join("elsewhere");
    let cut = || fs::write(&path, "the lib").unwrap();
    let link = || {
        fs::remove_file(&path).unwrap();
        symlink(&elsewhere, &path).unwrap();
    };
    let damages: [&dyn Fn(); 2] = [&cut, &link];
    for damage in damages {
        damage();
        assert_eq!(machine.library.env(&machine.root()), None);
        let (ended, said) = machine.fetch(None, false);
        assert_eq!(ended, ExitCode::SUCCESS, "{said}");
        assert!(fs::symlink_metadata(&path).unwrap().is_file());
        assert_eq!(fs::read_to_string(&path).unwrap(), BYTES);
    }
}

#[test]
fn what_an_older_pin_left_goes_and_nothing_else_does() {
    let machine = Machine::new(fill, &[]);
    machine.scratch.write("native/onnxruntime-t-8/lib/libort.so.8", "old");
    machine.scratch.write("native/onnxruntime-t-8.tgz", "old");
    machine.scratch.write("native/another-library", "not ours");
    let (ended, said) = machine.fetch(Some(&machine.archive), false);
    assert_eq!(ended, ExitCode::SUCCESS, "{said}");
    let mut kept = WHOLE.to_vec();
    kept.insert(0, "another-library");
    assert_eq!(machine.kept(), kept);
}

#[test]
fn the_pinned_library_is_section_4_1s() {
    let build = fs::read_to_string(crate::repo_root().join("docs/BUILD.md")).unwrap();
    let row = build.lines().find(|line| line.starts_with("| Linux x64 | ")).unwrap();
    let grouped = |bytes: u64| {
        let digits = bytes.to_string();
        let groups: Vec<&str> =
            digits.as_bytes().rchunks(3).rev().map(|g| str::from_utf8(g).unwrap()).collect();
        format!("{} bytes", groups.join(","))
    };
    let Library { archive, prefix, file, size, .. } = ONNX_RUNTIME;
    for pinned in [archive.file, archive.sha256, file, &grouped(archive.size), &grouped(size)] {
        assert!(row.contains(pinned), "{pinned}: {row}");
    }
    assert!(archive.url.ends_with(&format!("/v1.28.2/{}", archive.file)), "{}", archive.url);
    assert_eq!(archive.file, format!("{}.tgz", archive.folder));
    assert!(archive.file.starts_with(prefix), "{prefix}");
}
