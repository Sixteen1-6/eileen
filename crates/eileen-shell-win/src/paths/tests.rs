//! `WinPathProbe` over real files, folders and junctions in a scratch folder. Junctions need
//! no privilege, so these run on any Windows machine; a symbolic link would need Developer
//! Mode or an administrator, so symbolic link reparse data is tested as bytes.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use eileen_platform::{Deadline, FinalPath, PathProbe, PlatformError};

use super::{
    Device, TAG_JUNCTION, TAG_SYMLINK, Target, WinPathProbe, address, device, drive_share,
    link_target, relative, split, verbatim,
};
use crate::ffi;

const PATIENT: Deadline = Deadline::after(Duration::from_secs(30));

/// A scratch folder, removed with what is in it on drop. Junctions in it are removed as links,
/// never followed.
struct Scratch {
    root: PathBuf,
}

impl Scratch {
    fn new(name: &str) -> Self {
        let base = std::env::temp_dir().join(format!("eileen-probe-{}-{name}", std::process::id()));
        let _gone = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        // The temporary folder can be spelled with a short name; the final path never is.
        let real = fs::canonicalize(&base).unwrap();
        let real = real.to_str().unwrap().strip_prefix(r"\\?\").unwrap().to_owned();
        Self { root: PathBuf::from(real) }
    }

    /// The full path of `rest` under the scratch folder, as Windows writes it.
    fn at(&self, rest: &str) -> String {
        let root = self.root.to_str().unwrap();
        if rest.is_empty() { root.to_owned() } else { format!(r"{root}\{rest}") }
    }

    /// What `final_path` answers for an existing `rest`.
    fn final_of(&self, rest: &str) -> String {
        format!(r"\\?\{}", self.at(rest))
    }

    fn folder(&self, rest: &str) {
        fs::create_dir_all(self.at(rest)).unwrap();
    }

    fn file(&self, rest: &str) {
        fs::write(self.at(rest), b"x").unwrap();
    }

    /// Makes `rest` a junction whose reparse data names `substitute`.
    fn junction(&self, rest: &str, substitute: &str) {
        fs::create_dir_all(self.at(rest)).unwrap();
        ffi::junction::set(&self.at(rest), &mount_point(substitute)).unwrap();
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _gone = fs::remove_dir_all(&self.root);
    }
}

/// A junction's reparse data with substitute name `substitute` and no print name.
fn mount_point(substitute: &str) -> Vec<u8> {
    let name: Vec<u16> = substitute.encode_utf16().collect();
    let name_bytes = u16::try_from(name.len() * 2).unwrap();
    let mut names: Vec<u8> = name.iter().flat_map(|unit| unit.to_le_bytes()).collect();
    names.extend([0, 0, 0, 0]);
    let mut data = Vec::new();
    data.extend(TAG_JUNCTION.to_le_bytes());
    data.extend(u16::try_from(8 + names.len()).unwrap().to_le_bytes());
    data.extend(0_u16.to_le_bytes());
    data.extend(0_u16.to_le_bytes());
    data.extend(name_bytes.to_le_bytes());
    data.extend((name_bytes + 2).to_le_bytes());
    data.extend(0_u16.to_le_bytes());
    data.extend(names);
    data
}

/// A symbolic link's reparse data with substitute name `substitute` and `flags`.
fn symlink(substitute: &str, flags: u32) -> Vec<u8> {
    let name: Vec<u16> = substitute.encode_utf16().collect();
    let name_bytes = u16::try_from(name.len() * 2).unwrap();
    let mut data = Vec::new();
    data.extend(TAG_SYMLINK.to_le_bytes());
    data.extend(u16::try_from(12 + name.len() * 2).unwrap().to_le_bytes());
    data.extend(0_u16.to_le_bytes());
    data.extend(0_u16.to_le_bytes());
    data.extend(name_bytes.to_le_bytes());
    data.extend(name_bytes.to_le_bytes());
    data.extend(0_u16.to_le_bytes());
    data.extend(flags.to_le_bytes());
    data.extend(name.iter().flat_map(|unit| unit.to_le_bytes()));
    data
}

fn refused(result: &Result<FinalPath, PlatformError>) -> bool {
    matches!(result, Err(PlatformError::Refused { .. }))
}

/// Whether `result` was refused for `why`.
fn refused_for<T>(result: &Result<T, PlatformError>, why: &str) -> bool {
    matches!(result, Err(PlatformError::Refused { reason, .. }) if *reason == why)
}

/// What a path off section 2.12's allow-list answers.
const OFF_LIST: &str = "not a drive or volume path";

/// A drive letter nothing in this session's device map uses.
fn free_letter() -> String {
    ('M'..='Z')
        .rev()
        .map(|letter| format!("{letter}:"))
        .find(|name| ffi::dos_device(name).is_err())
        .unwrap()
}

#[test]
fn the_parts_past_the_deepest_existing_folder_are_answered_as_written() {
    let scratch = Scratch::new("missing");
    scratch.folder(r"a\b");
    let found = WinPathProbe::default().final_path(&scratch.at(r"a\b\c\d.txt"), PATIENT).unwrap();
    assert_eq!(found.existing, scratch.final_of(r"a\b"));
    assert_eq!(found.missing, ["c", "d.txt"]);
}

#[test]
fn a_junction_is_walked_to_its_target() {
    let scratch = Scratch::new("junction");
    scratch.folder(r"real\inner");
    scratch.junction("link", &format!(r"\??\{}", scratch.at("real")));
    let found =
        WinPathProbe::default().final_path(&scratch.at(r"link\inner\new.txt"), PATIENT).unwrap();
    assert_eq!(found.existing, scratch.final_of(r"real\inner"));
    assert_eq!(found.missing, ["new.txt"]);
}

#[test]
fn a_junction_to_a_missing_folder_answers_its_target_as_missing() {
    let scratch = Scratch::new("dangling");
    scratch.junction("gone", &format!(r"\??\{}", scratch.at("never")));
    let found = WinPathProbe::default().final_path(&scratch.at(r"gone\x"), PATIENT).unwrap();
    assert_eq!(found.existing, scratch.final_of(""));
    assert_eq!(found.missing, ["never", "x"]);
}

#[test]
fn a_junction_to_a_share_or_a_pipe_is_refused_unopened() {
    let scratch = Scratch::new("offlist");
    scratch.junction("share", r"\??\UNC\eileen-nowhere.invalid\share");
    scratch.junction("pipe", r"\??\pipe\eileen-probe-test");
    let probe = WinPathProbe::default();
    // An open would have answered an OS error: no host or pipe of that name exists.
    let share = probe.final_path(&scratch.at(r"share\x"), PATIENT);
    assert!(refused_for(&share, OFF_LIST), "the share: {share:?}");
    let pipe = probe.final_path(&scratch.at(r"pipe\x"), PATIENT);
    assert!(refused_for(&pipe, OFF_LIST), "the pipe: {pipe:?}");
}

#[test]
fn a_drive_letter_is_entered_only_when_it_names_a_local_volume() {
    let scratch = Scratch::new("drive");
    scratch.folder(r"real\inner");
    let probe = WinPathProbe::default();
    let name = free_letter();
    // Any process of the user can point a drive letter at the pipe file system.
    let pipe = ffi::drive::Defined::new(&name, r"\Device\NamedPipe").unwrap();
    let found = probe.final_path(&format!(r"{name}\eileen-probe-test"), PATIENT);
    assert!(refused_for(&found, "the drive is not a local volume"), "{found:?}");
    drop(pipe);
    let _substituted =
        ffi::drive::Defined::new(&name, &format!(r"\??\{}", scratch.at("real"))).unwrap();
    let found = probe.final_path(&format!(r"{name}\inner\x"), PATIENT).unwrap();
    assert_eq!(found.existing, scratch.final_of(r"real\inner"), "a substituted drive is followed");
    assert_eq!(found.missing, ["x"]);
    let names = probe.link_names(&format!(r"{name}\inner"), PATIENT);
    assert!(refused_for(&names, "not a final path"), "{names:?}");
}

#[test]
fn a_call_that_opens_a_named_file_takes_only_a_final_path() {
    let scratch = Scratch::new("exact");
    scratch.folder("real");
    scratch.file(r"real\a.txt");
    scratch.junction("link", &format!(r"\??\{}", scratch.at("real")));
    let probe = WinPathProbe::default();
    let names = probe.link_names(&scratch.at(r"link\a.txt"), PATIENT);
    assert!(refused_for(&names, "not a final path"), "through a junction: {names:?}");
    let short = probe.short_path(&scratch.at(r"real\gone.txt"), PATIENT);
    assert!(refused_for(&short, "not a final path"), "a missing file: {short:?}");
    assert!(probe.short_path(&scratch.at(r"real\a.txt"), PATIENT).is_ok());
}

#[test]
fn a_junction_that_leads_to_itself_is_refused() {
    let scratch = Scratch::new("loop");
    scratch.junction("round", &format!(r"\??\{}", scratch.at("round")));
    assert!(refused(&WinPathProbe::default().final_path(&scratch.at(r"round\x"), PATIENT)));
}

#[test]
fn a_path_off_the_allow_list_is_refused_by_every_method_that_opens() {
    let probe = WinPathProbe::default();
    assert!(refused(&probe.final_path(r"\\eileen-nowhere.invalid\share\x", PATIENT)));
    assert!(matches!(probe.link_names(r"\\.\pipe\x", PATIENT), Err(PlatformError::Refused { .. })));
    assert!(matches!(
        probe.short_path(r"\\?\GLOBALROOT\x", PATIENT),
        Err(PlatformError::Refused { .. })
    ));
}

#[test]
fn a_passed_deadline_opens_nothing() {
    let scratch = Scratch::new("deadline");
    let late = Deadline::after(Duration::ZERO);
    let probe = WinPathProbe::default();
    let passed = |result: Result<FinalPath, PlatformError>| {
        matches!(result, Err(PlatformError::DeadlineExceeded { .. }))
    };
    assert!(passed(probe.final_path(&scratch.at("x"), late)));
    assert!(matches!(
        probe.link_names(&scratch.at(""), late),
        Err(PlatformError::DeadlineExceeded { .. })
    ));
}

#[test]
fn a_file_with_two_names_answers_both() {
    let scratch = Scratch::new("hardlink");
    scratch.folder("other");
    scratch.file("first.txt");
    fs::hard_link(scratch.at("first.txt"), scratch.at(r"other\second.txt")).unwrap();
    let probe = WinPathProbe::default();
    let mut names = probe.link_names(&scratch.at("first.txt"), PATIENT).unwrap();
    names.sort();
    assert_eq!(names, [scratch.at("first.txt"), scratch.at(r"other\second.txt")]);
    scratch.file("alone.txt");
    let alone = probe.link_names(&scratch.at("alone.txt"), PATIENT).unwrap();
    assert_eq!(alone, [scratch.at("alone.txt")]);
    let folder = probe.link_names(&scratch.at("other"), PATIENT).unwrap();
    assert_eq!(folder, [scratch.at("other")], "a folder has its one name");
}

#[test]
fn full_path_applies_windows_rules_and_refuses_what_needs_a_current_folder() {
    let probe = WinPathProbe::default();
    assert_eq!(probe.full_path(r"C:\a\..\b\c. ").unwrap(), r"C:\b\c");
    assert_eq!(probe.full_path("C:/a/b").unwrap(), r"C:\a\b");
    for path in [r"a\b", r"\a", "C:a"] {
        assert!(matches!(probe.full_path(path), Err(PlatformError::Refused { .. })), "{path}");
    }
}

#[test]
fn reparse_data_gives_a_link_s_target() {
    let absolute = link_target(TAG_JUNCTION, &mount_point(r"\??\D:\work")).unwrap();
    assert_eq!(absolute, Target::Absolute(r"\\?\D:\work".to_owned()));
    let unc = link_target(TAG_SYMLINK, &symlink(r"\??\UNC\host\share", 0)).unwrap();
    assert_eq!(unc, Target::Absolute(r"\\?\UNC\host\share".to_owned()));
    let near = link_target(TAG_SYMLINK, &symlink(r"..\sibling", 1)).unwrap();
    assert_eq!(near, Target::Relative(r"..\sibling".to_owned()));
    let win32 = link_target(TAG_JUNCTION, &mount_point(r"C:\x\COM1"));
    assert!(win32.is_err(), "a target in Win32's spelling");
    let cut = mount_point(r"\??\D:\work");
    assert!(link_target(TAG_JUNCTION, &cut[..20]).is_err(), "a short buffer");
}

#[test]
fn a_relative_target_starts_from_the_link_s_folder() {
    let mut done = vec!["a".to_owned(), "b".to_owned()];
    assert_eq!(relative(r"..\c\.\d", &mut done).unwrap(), ["c", "d"]);
    assert_eq!(done, ["a"]);
    let mut done = vec!["a".to_owned()];
    assert_eq!(relative(r"\top", &mut done).unwrap(), ["top"]);
    assert_eq!(done, Vec::<String>::new());
    let mut done = vec!["a".to_owned()];
    assert_eq!(relative(r"..\..\..\x", &mut done).unwrap(), ["x"], "never above the root");
    assert!(relative("a/b", &mut Vec::new()).is_err());
}

#[test]
fn a_path_splits_at_its_root_in_every_allowed_spelling() {
    let parts = |list: &[&str]| list.iter().map(|part| (*part).to_owned()).collect::<Vec<_>>();
    assert_eq!(split(r"C:\a\b\").unwrap(), (r"C:\".to_owned(), parts(&["a", "b"])));
    assert_eq!(split(r"\??\C:\a").unwrap(), (r"\\?\C:\".to_owned(), parts(&["a"])));
    assert_eq!(split(r"\\.\D:\").unwrap(), (r"\\.\D:\".to_owned(), parts(&[])));
    let volume = r"\\?\Volume{01234567-89ab-cdef-0123-456789abcdef}\";
    assert_eq!(split(&format!(r"{volume}x")).unwrap(), (volume.to_owned(), parts(&["x"])));
    assert!(split(r"\\?\C:\a\..\b").is_err(), "a dot-dot Windows would not apply");
    assert_eq!(verbatim(r"C:\"), r"\\?\C:\", "opened without Win32's rules");
    assert_eq!(verbatim(r"\\.\D:\"), r"\\?\D:\");
    assert!(split(r"\\?\C:\a\\b").is_err(), "an empty component");
}

#[test]
fn a_host_is_this_machine_only_by_loopback_or_its_own_names() {
    let probe = WinPathProbe::default();
    for host in [
        "localhost",
        "LOCALHOST.",
        "127.0.0.1",
        "127.1",
        "0x7f.1",
        "2130706433",
        "[::1]",
        "0--1.ipv6-literal.net",
    ] {
        assert!(probe.this_machine(host), "{host}");
    }
    for host in ["10.0.0.1", "eileen-nowhere.invalid", "128.0.0.1", "127.0.0.256"] {
        assert!(!probe.this_machine(host), "{host}");
    }
    let own = ffi::computer_names();
    let first = own.first().unwrap();
    assert!(probe.this_machine(&first.to_lowercase()), "its own name, in any case");
    assert_eq!(address("0177.0.0.1").map(|ip| ip.is_loopback()), Some(true), "octal");
}

#[test]
fn only_a_disk_volume_is_a_local_device() {
    assert_eq!(device(r"\Device\HarddiskVolume3"), Device::Volume);
    assert_eq!(device(r"\??\C:\work"), Device::Substituted(r"\\?\C:\work".to_owned()));
    for other in [
        r"\Device\NamedPipe",
        r"\Device\Mup\host\share",
        r"\Device\LanmanRedirector\;Z:0\h\s",
        r"\Device\HarddiskVolume3\x",
    ] {
        assert_eq!(device(other), Device::Other, "{other}");
    }
}

#[test]
fn only_a_letter_and_a_dollar_name_a_drive_share() {
    assert_eq!(drive_share("c$"), Some('C'));
    for share in ["C", "ADMIN$", "C$$", "1$", ""] {
        assert_eq!(drive_share(share), None, "{share}");
    }
}

#[test]
fn shortcut_targets_wait_for_the_com_thread() {
    let probe = WinPathProbe::new(Arc::new(*eileen_stdx::clock::system()));
    assert!(matches!(
        probe.shortcut_target(r"C:\a.lnk", PATIENT),
        Err(PlatformError::Unavailable { .. })
    ));
}
