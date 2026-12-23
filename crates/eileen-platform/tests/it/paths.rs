//! The two rules of form every path probe applies before it reads anything (BUILD.md section
//! 2.12, decision D86): which paths `PathProbe::full_path` takes, and which paths a probe opens,
//! each table in Windows' form beside one in Linux's, all on every OS, and `FakePathProbe` in
//! Linux's form.

use std::time::Duration;

use eileen_platform::{
    Deadline, FakePathProbe, FinalPath, PathForm, PathProbe, PlatformError, path_allow_listed,
    path_fully_qualified,
};

const NOT_QUALIFIED: PlatformError =
    PlatformError::Refused { what: "path", reason: "not fully qualified" };

const OFF_ALLOW_LIST: PlatformError =
    PlatformError::Refused { what: "path", reason: "not a drive or volume path" };

const OFF_LINUX_ALLOW_LIST: PlatformError = PlatformError::Refused {
    what: "path",
    reason: "not absolute, holds a NUL, or in /proc, /sys or /dev",
};

const VOLUME: &str = r"\\?\Volume{4c1b02c1-d990-11dc-99ae-806e6f6e6963}";

#[test]
fn the_native_form_is_linuxs_on_linux_and_windows_elsewhere() {
    let expected = if cfg!(target_os = "linux") { PathForm::Linux } else { PathForm::Windows };
    assert_eq!(PathForm::NATIVE, expected, "the target OS picks the form a probe applies");
}

#[test]
fn the_two_free_functions_keep_windows_form_on_every_os() {
    for path in ["/", "/home/u/job/src/main.rs", "/proc/self/environ"] {
        assert_eq!(path_fully_qualified(path), Err(NOT_QUALIFIED), "{path}");
        assert_eq!(path_allow_listed(path), Err(OFF_ALLOW_LIST), "{path}");
        assert_eq!(PathForm::Linux.fully_qualified(path), Ok(()), "{path} in Linux's form");
        assert_eq!(PathForm::Linux.allow_listed(path), Ok(()), "{path} in Linux's form");
    }
}

#[test]
fn a_drive_and_root_a_unc_share_and_a_prefixed_path_are_fully_qualified() {
    let qualified = [
        r"C:\",
        r"C:\job\src\main.rs",
        "c:/job/src",
        r"z:\..\x",
        r"\\fileserver\team",
        r"\\fileserver\team\plan.docx",
        r"\\fileserver/team",
        "//fileserver/team/plan.docx",
        r"\\localhost\c$\x",
        r"\\?\C:\job",
        r"\\?\UNC\fileserver\team",
        r"\\.\unc\fileserver\team",
        r"\\.\UNC\fileserver/team",
        r"\??\UnC\fileserver\team",
        "//?/UNC/fileserver/team",
        r"\\?\Volume{4c1b02c1-d990-11dc-99ae-806e6f6e6963}\x",
        r"\??\C:\job",
        r"\??\pipe\x",
        r"\\.\pipe\x",
        r"\\.\NUL",
        "//./C:/job",
    ];
    for path in qualified {
        assert_eq!(path_fully_qualified(path), Ok(()), "{path}");
        assert_eq!(PathForm::Windows.fully_qualified(path), Ok(()), "{path} in Windows' form");
    }
}

#[test]
fn an_absolute_path_is_fully_qualified_in_linuxs_form() {
    let qualified = [
        "/",
        "/home/u/job/src/main.rs",
        // `full_path` applies empty and `.` components and keeps `..` for `final_path`.
        "//home/u",
        "/home/u//job/./src",
        "/home/u/../other",
        "/..",
        // Fully qualified, though off the allow-list.
        "/dev/sda",
        "/proc/sysrq-trigger",
        // A backslash and a colon are part of a name.
        r"/home/u/C:\job",
        "//?/UNC/fileserver/team",
    ];
    for path in qualified {
        assert_eq!(PathForm::Linux.fully_qualified(path), Ok(()), "{path}");
    }
}

#[test]
fn a_path_that_needs_a_current_directory_is_not_fully_qualified() {
    let refused = [
        "",
        "main.rs",
        r"src\main.rs",
        r".\src",
        r"..\other",
        r"\rooted\with\no\drive",
        "/rooted/with/no/drive",
        "C:",
        "C:drive-relative",
        r"C:drive\relative",
        r"1:\not\a\letter",
        r"\\",
        r"\\host",
        r"\\host\",
        r"\\\share",
        // A namespace prefix cannot supply a missing UNC host or share.
        r"\\?\UNC",
        r"\\?\UNC\host",
        // Only a backslash separates the host from the share under these exact prefixes.
        r"\\?\UNC\host/share",
        r"\??\UNC\host/share",
        r"\\.\unc\host\",
        r"\??\UnC\\share",
        "//?/UNC/host",
        "\\\\host\\\0share",
        "C:\\job\\a\0.txt",
        r"\??\",
        r"\\?\",
        r"\\.\",
        r"\?\C:\x",
        "CONIN$",
        "NUL",
    ];
    for path in refused {
        assert_eq!(path_fully_qualified(path), Err(NOT_QUALIFIED), "{path}");
        let windows = PathForm::Windows.fully_qualified(path);
        assert_eq!(windows, Err(NOT_QUALIFIED), "{path} in Windows' form");
    }
}

#[test]
fn a_path_that_needs_a_current_directory_is_not_fully_qualified_in_linuxs_form() {
    let refused = [
        "",
        "main.rs",
        "src/main.rs",
        "./src",
        "../other",
        "~/job",
        // Windows' fully qualified forms are relative names on Linux.
        r"C:\job\src\main.rs",
        "C:/job",
        r"\\fileserver\team",
        r"\\?\C:\job",
        r"\??\pipe\x",
        r"\rooted\with\no\drive",
        // The kernel would see only the part before the first NUL.
        "/home/u\0/x",
        "/\0",
    ];
    for path in refused {
        assert_eq!(PathForm::Linux.fully_qualified(path), Err(NOT_QUALIFIED), "{path}");
    }
}

#[test]
fn each_drive_and_volume_spelling_is_on_the_allow_list() {
    let volume_root = format!(r"{VOLUME}\");
    let volume_file = format!(r"{VOLUME}\job\a.txt");
    let upper = r"\\?\VOLUME{4C1B02C1-D990-11DC-99AE-806E6F6E6963}\x";
    let allowed = [
        r"C:\",
        r"C:\job\a.txt",
        r"z:\job",
        r"\\?\C:\job\a.txt",
        r"\??\C:\job\a.txt",
        r"\\.\C:\job\a.txt",
        r"\\?\d:\",
        // Only `\\.\` applies `..`; elsewhere it is a name or stays on the drive.
        r"\\?\C:\job\..\x",
        r"C:\job\..x\a.txt",
        r"\\.\C:\job\..x\a.txt",
        // A stream of a file on a drive is still that drive's file.
        r"C:\job\a.txt:stream",
        volume_root.as_str(),
        volume_file.as_str(),
        upper,
    ];
    for path in allowed {
        assert_eq!(path_allow_listed(path), Ok(()), "{path}");
        assert_eq!(PathForm::Windows.allow_listed(path), Ok(()), "{path} in Windows' form");
    }
}

#[test]
fn an_absolute_path_outside_the_kernel_folders_is_on_linuxs_allow_list() {
    let allowed = [
        "/",
        "/home/u/job/a.txt",
        "//home/u",
        "/home/u//job/./a.txt",
        // `..` is applied by name, and the root is its own parent.
        "/home/u/../other/a.txt",
        "/../home/u",
        // A kernel folder's name is one only at the root.
        "/home/u/dev/a.txt",
        "/home/u/job/proc/1",
        "/devices",
        "/procfs",
        "/system",
        // A process's folder, which the Linux probe answers unopened for the classifier.
        "/proc/self",
        "/proc/self/environ",
        "/proc/thread-self/fd/3",
        "/proc/1234/root/home/u/.ssh/id_ed25519",
        "/./proc/1/cwd",
        "/home/../proc/self/root",
        // A backslash and a colon are part of a name.
        r"/home/u/C:\job",
    ];
    for path in allowed {
        assert_eq!(PathForm::Linux.allow_listed(path), Ok(()), "{path}");
    }
}

#[test]
fn a_pipe_a_device_and_every_unc_spelling_are_off_the_allow_list() {
    let bare_volume = VOLUME;
    let short_guid = r"\\?\Volume{4c1b02c1-d990-11dc-99ae}\x";
    let not_hex = r"\\?\Volume{4c1b02c1-d990-11dc-99ae-806e6f6e696g}\x";
    let refused = [
        // A pipe under each of the three prefixes, and the other devices.
        r"\\.\pipe\eileen-dispatch",
        r"\\?\pipe\eileen-dispatch",
        r"\??\pipe\eileen-dispatch",
        r"\\?\GLOBALROOT\Device\NamedPipe\x",
        r"\\.\GLOBALROOT\Device\HarddiskVolume3\x",
        r"\\.\CONIN$",
        "CONIN$",
        r"\\.\NUL",
        r"\\.\PhysicalDrive0",
        // Under `\\.\` Windows still applies `..`, which climbs over the drive.
        r"\\.\C:\..\pipe\eileen-dispatch",
        r"\\.\C:\job\..\..\GLOBALROOT\Device",
        r"\\.\C:\job/../../UNC/fileserver/team",
        // Win32 would see only the part before the first NUL.
        "C:\\job\\a\0.txt",
        "\\\\?\\C:\\job\0\\x",
        // Every UNC spelling.
        r"\\fileserver\team\plan.docx",
        "//fileserver/team/plan.docx",
        r"\\localhost\c$\x",
        r"\\?\UNC\fileserver\team\x",
        r"\\.\UNC\fileserver\team\x",
        r"\??\UNC\fileserver\team\x",
        // A drive or volume with no root is the raw volume, not a folder.
        r"\\.\C:",
        r"\\?\C:",
        "C:",
        bare_volume,
        // A volume is spelled only under `\\?\`, with a whole GUID.
        r"\\.\Volume{4c1b02c1-d990-11dc-99ae-806e6f6e6963}\x",
        r"\??\Volume{4c1b02c1-d990-11dc-99ae-806e6f6e6963}\x",
        short_guid,
        not_hex,
        // Forms `full_path` has not yet made into one of the above.
        "C:/job/a.txt",
        "//?/C:/job",
        r"C:drive-relative",
        r"\rooted",
        r"src\main.rs",
        r"1:\x",
        r"\\?\\C:\x",
        "",
    ];
    for path in refused {
        assert_eq!(path_allow_listed(path), Err(OFF_ALLOW_LIST), "{path}");
        let windows = PathForm::Windows.allow_listed(path);
        assert_eq!(windows, Err(OFF_ALLOW_LIST), "{path} in Windows' form");
    }
}

#[test]
fn linux_kernel_folders_are_off_linuxs_allow_list() {
    let refused = [
        // Devices, consoles and kernel objects, Linux's `\\.\` and `GLOBALROOT`.
        "/dev",
        "/dev/sda",
        "/dev/tty",
        "/dev/null",
        "/sys",
        "/sys/kernel/debug",
        // Every part of `/proc` but a process's folder.
        "/proc",
        "/proc/sysrq-trigger",
        "/proc/net/tcp",
        "/proc/0/environ",
        "/proc/01/environ",
        "/proc/12a/environ",
        "/proc/selfish",
        // After a process's folder, `..` is refused, as Linux's probe refuses it.
        "/proc/self/..",
        "/proc/self/../1/environ",
        "/proc/1/fd/../../../dev/sda",
        // Empty and `.` components count for nothing, and `..` cannot climb past a kernel folder.
        "//dev/sda",
        "/./dev/sda",
        "/home/../dev/sda",
        "/home/u/../../sys/kernel",
        "/../dev/sda",
        "/dev/../home/u",
        "/proc/../home/u",
        // Not absolute, or holding a NUL.
        "",
        "home/u",
        "~/job",
        r"C:\job\a.txt",
        r"\\?\C:\job\a.txt",
        "/home/u\0/x",
    ];
    for path in refused {
        assert_eq!(PathForm::Linux.allow_listed(path), Err(OFF_LINUX_ALLOW_LIST), "{path}");
    }
}

#[test]
fn a_linux_fake_applies_linuxs_form_whatever_is_set() {
    let soon = Deadline::after(Duration::from_secs(5));
    let probe = FakePathProbe::new(PathForm::Linux);
    let path = "/home/u/job/src/main.rs";
    assert_eq!(probe.full_path(path), Ok(path.to_owned()), "its own full path");
    let found = FinalPath { existing: path.to_owned(), missing: vec![] };
    assert_eq!(probe.final_path(path, soon), Ok(found), "its own final path");
    for relative in [r"C:\job\src\main.rs", r"\\fileserver\team\x", "src/main.rs"] {
        probe.set_full_path(relative, Ok(path.to_owned()));
        assert_eq!(probe.full_path(relative), Err(NOT_QUALIFIED), "{relative}");
    }

    // A kernel folder, also as a link's final path or a full path that climbs into one.
    let climbs = "/home/u/job/../../../dev/sda";
    probe.set_full_path(climbs, Ok(climbs.to_owned()));
    for target in ["/dev/sda", "/sys/kernel/debug", "/proc/sysrq-trigger", climbs, r"C:\a"] {
        for path in [target, "/home/u/job/link"] {
            let found = FinalPath { existing: target.to_owned(), missing: vec![] };
            probe.set_final_path(path, Ok(found));
            probe.set_link_names(path, Ok(vec![path.to_owned()]));
            probe.set_short_path(path, Ok(None));
            probe.set_shortcut_target(path, Ok(None));
            let case = format!("{path} to {target}");
            let off = Some(OFF_LINUX_ALLOW_LIST);
            assert_eq!(probe.final_path(path, soon).err(), off, "final_path {case}");
            assert_eq!(probe.link_names(path, soon).err(), off, "link_names {case}");
            assert_eq!(probe.short_path(path, soon).err(), off, "short_path {case}");
            assert_eq!(probe.shortcut_target(path, soon).err(), off, "shortcut_target {case}");
        }
    }

    // A process's folder of /proc, which the Linux probe answers unopened, as the root with its
    // components missing.
    let process = "/proc/self/root/home/u/.ssh/id_ed25519";
    let names = ["proc", "self", "root", "home", "u", ".ssh", "id_ed25519"];
    let unopened = FinalPath {
        existing: "/".to_owned(),
        missing: names.iter().map(|name| (*name).to_owned()).collect(),
    };
    probe.set_final_path(process, Ok(unopened.clone()));
    assert_eq!(probe.final_path(process, soon), Ok(unopened), "a process's folder");
}
