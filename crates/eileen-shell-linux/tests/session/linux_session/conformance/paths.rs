//! The `PathProbe` suite (`tests/conformance/path_probe.rs`) on `LinuxPathProbe` over the
//! runner's own file systems, its mount table and its name, as the core reads them: real files,
//! links and desktop entries in a folder of the test's own, which the stage removes when it drops,
//! and nothing else of the session's touched. What it lacks the runner lacks: a read it can hold
//! (the kernel serves the mount table and the name), a mount of its own making (a FUSE or network
//! mount needs a program or privilege the lane does not give a test), an administrative drive
//! share, and a file type of its own registering, since the session's MIME database and
//! `mimeapps.list` are the session's. Linux's file systems keep no short names, so the short name
//! case expects none. `handler` answers `Unavailable` until #460 (`wp10/path-probe-handler`).

use std::fs;
use std::os::unix::fs::{MetadataExt, symlink};
use std::path::{Path, PathBuf};

use eileen_platform::FileHandler;
use eileen_shell_linux::LinuxPathProbe;

use super::judged;
use super::verdict::{self, Lacks, Verdict};
use suite::{Mount, PathStage};

#[path = "../../../conformance/path_probe.rs"]
#[expect(unreachable_pub, reason = "the suites' items are public in eileen-platform, their home")]
mod suite;

/// What the stage lacks, as the cases' verdicts name it.
const NO_HOLD: &str = "a read the stage can hold: the kernel serves the mount table and the name";
const NO_MOUNT: &str = "a mount of the stage's making: FUSE and network mounts need a program or \
                        a privilege the lane gives no test";
const NO_ADMIN_SHARES: &str = "an administrative drive share: Linux shares no drive as Windows \
                               shares C$, and no Linux path names a share";
const NO_REGISTERING: &str = "a file type of the stage's registering: the session's MIME \
                              database and mimeapps.list are its own";
const UNSERVED: &str = "handler: LinuxPathProbe answers Unavailable until #460 \
                        (wp10/path-probe-handler) reads the MIME database and mimeapps.list";

/// What the hard link case finds, which the trait's doc does not allow (CS10).
const HARD_LINKS: &str = "link_names of a file with two hard links answered Refused { what: \
                          \"path\", reason: \"a file with hard links, whose other names no call \
                          lists\" }";

/// `LinuxPathProbe` on the runner, and the stage's folder.
struct ThisMachine {
    probe: LinuxPathProbe,
    /// The stage's folder, by its final path, removed when the stage drops.
    files: PathBuf,
}

impl ThisMachine {
    /// A stage in a folder for the test `test`.
    fn new(test: &str) -> Self {
        let base = Path::new(env!("CARGO_TARGET_TMPDIR")).join("conformance-paths");
        fs::create_dir_all(&base).unwrap();
        let files = fs::canonicalize(base).unwrap().join(test);
        let _ignored = fs::remove_dir_all(&files);
        fs::create_dir_all(&files).unwrap();
        Self { probe: LinuxPathProbe::system(), files }
    }

    /// Writes `text` to the file `rel`, making the folders above it; answers its path.
    fn write(&mut self, rel: &str, text: &str) -> String {
        let path = self.files.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
        self.path(rel)
    }
}

impl Drop for ThisMachine {
    fn drop(&mut self) {
        let _ignored = fs::remove_dir_all(&self.files);
    }
}

/// `path` with `..` applied by name, as Node's `path.resolve` applies it.
fn by_name(path: &str) -> String {
    let mut kept: Vec<&str> = Vec::new();
    for name in path.split('/') {
        match name {
            "" | "." => {}
            ".." => {
                kept.pop();
            }
            name => kept.push(name),
        }
    }
    format!("/{}", kept.join("/"))
}

/// `path` as a `file:` URL's path, each byte but the unreserved ones and `/` escaped.
fn escaped(path: &str) -> String {
    path.bytes()
        .map(|byte| match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' => {
                char::from(byte).to_string()
            }
            byte => format!("%{byte:02X}"),
        })
        .collect()
}

impl PathStage for ThisMachine {
    type Probe = LinuxPathProbe;

    fn probe(&self) -> &LinuxPathProbe {
        &self.probe
    }

    fn path(&mut self, rel: &str) -> String {
        format!("{}/{rel}", self.files.to_str().unwrap())
    }

    fn folder(&mut self, rel: &str) -> Result<String, Lacks> {
        fs::create_dir_all(self.files.join(rel)).unwrap();
        Ok(self.path(rel))
    }

    fn file(&mut self, rel: &str) -> Result<String, Lacks> {
        Ok(self.write(rel, "notes\n"))
    }

    fn link(&mut self, rel: &str, target: &str) -> Result<String, Lacks> {
        let link = self.files.join(rel);
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        symlink(target, link).unwrap();
        Ok(self.path(rel))
    }

    fn hard_link(&mut self, rel: &str, file: &str) -> Result<String, Lacks> {
        fs::hard_link(file, self.files.join(rel)).unwrap();
        Ok(self.path(rel))
    }

    fn same_file(&mut self, a: &str, b: &str) -> Result<bool, Lacks> {
        let file = |path: &str| fs::metadata(path).map(|meta| (meta.dev(), meta.ino())).ok();
        Ok(file(a).is_some() && file(a) == file(b))
    }

    fn reached_by(&mut self, path: &str) -> Result<Vec<String>, Lacks> {
        // The kernel applies `..` in the folder a link leads to; Node, by name.
        let mut reached: Vec<String> = [fs::canonicalize(path), fs::canonicalize(by_name(path))]
            .into_iter()
            .flatten()
            .map(|found| found.to_str().unwrap().to_owned())
            .collect();
        reached.dedup();
        Ok(reached)
    }

    fn short_name(&mut self, rel: &str) -> Result<(String, Option<String>), Lacks> {
        Ok((self.file(rel)?, None))
    }

    fn on_a_mount(&mut self, _rel: &str, _mount: Mount) -> Result<String, Lacks> {
        Err(Lacks(NO_MOUNT))
    }

    fn shortcut(&mut self, rel: &str, target: &str) -> Result<String, Lacks> {
        let entry = format!(
            "[Desktop Entry]\nType=Link\nName=Conformance\nURL=file://{}\n",
            escaped(target)
        );
        Ok(self.write(&format!("{rel}.desktop"), &entry))
    }

    fn shortcut_to_nothing(&mut self, rel: &str) -> Result<String, Lacks> {
        // A menu's folder, which names no file.
        let entry = "[Desktop Entry]\nType=Directory\nName=Conformance\n";
        Ok(self.write(&format!("{rel}.desktop"), entry))
    }

    fn not_a_shortcut(&mut self, rel: &str) -> Result<String, Lacks> {
        Ok(self.write(&format!("{rel}.desktop"), "Notes, not a desktop entry.\n"))
    }

    fn not_fully_qualified(&self) -> Vec<String> {
        let paths = ["notes.txt", "src/main.rs", "", "./notes.txt", "~/notes.txt", r"C:\notes.txt"];
        let mut paths: Vec<String> = paths.into_iter().map(str::to_owned).collect();
        paths.push("/conformance/no\0tes.txt".to_owned());
        paths
    }

    fn off_the_allow_list(&mut self) -> Vec<String> {
        ["/proc/mounts", "/proc/sys/kernel", "/sys/class", "/dev/null", "/dev"]
            .into_iter()
            .map(str::to_owned)
            .collect()
    }

    fn spelled(&mut self) -> Vec<(String, String)> {
        let files = self.files.to_str().unwrap();
        vec![
            (format!("{files}//spelled/./notes.txt"), format!("{files}/spelled/notes.txt")),
            (format!("{files}/spelled/"), format!("{files}/spelled")),
            ("//./".to_owned(), "/".to_owned()),
        ]
    }

    fn this_machine(&mut self, _share: &str) -> Result<Vec<String>, Lacks> {
        let own = fs::read_to_string("/proc/sys/kernel/hostname").unwrap().trim().to_owned();
        let names = [own.to_uppercase(), own, "localhost".to_owned(), "127.0.0.1".to_owned()];
        Ok(names.into_iter().chain(["::1".to_owned()]).collect())
    }

    fn other_host(&self) -> String {
        "eileen-conformance-nas.invalid".to_owned()
    }

    fn admin_drive_share(&mut self) -> Result<(String, String, char), Lacks> {
        Err(Lacks(NO_ADMIN_SHARES))
    }

    fn register(&mut self, _extension: &str) -> Result<FileHandler, Lacks> {
        Err(Lacks(NO_REGISTERING))
    }

    fn hold_the_file_system(&mut self) -> Result<(), Lacks> {
        Err(Lacks(NO_HOLD))
    }

    fn release_the_file_system(&mut self) -> Result<(), Lacks> {
        Err(Lacks(NO_HOLD))
    }

    fn unserved(&self, method: &str) -> Option<Lacks> {
        (method == "handler").then_some(Lacks(UNSERVED))
    }
}

#[test]
fn a_path_that_is_not_fully_qualified_is_refused_before_any_file_system_call() {
    let mut stage = ThisMachine::new("not_qualified");
    let found = suite::a_path_that_is_not_fully_qualified_is_refused_before_any_file_system_call(
        &mut stage,
    );
    judged(&found, &Verdict::Unchecked(NO_HOLD));
}

#[test]
fn full_path_touches_no_disk() {
    let found = suite::full_path_touches_no_disk(&mut ThisMachine::new("full_no_disk"));
    judged(&found, &Verdict::Unchecked(NO_HOLD));
}

#[test]
fn full_path_reads_a_path_as_the_os_reads_it() {
    let found = suite::full_path_reads_a_path_as_the_os_reads_it(&mut ThisMachine::new("spelled"));
    judged(&found, &Verdict::Kept);
}

#[test]
fn a_path_off_the_allow_list_is_refused_by_every_method_that_opens_a_file() {
    let mut stage = ThisMachine::new("off_list");
    let found =
        suite::a_path_off_the_allow_list_is_refused_by_every_method_that_opens_a_file(&mut stage);
    judged(&found, &Verdict::Kept);
}

#[test]
fn a_file_on_a_mount_that_renames_this_machines_files_is_refused() {
    let mut stage = ThisMachine::new("renaming_mounts");
    let found = suite::a_file_on_a_mount_that_renames_this_machines_files_is_refused(&mut stage);
    judged(&found, &Verdict::Unchecked(NO_MOUNT));
}

#[test]
fn a_file_on_another_hosts_network_mount_is_its_own_final_path() {
    let mut stage = ThisMachine::new("other_host_mount");
    let found = suite::a_file_on_another_hosts_network_mount_is_its_own_final_path(&mut stage);
    judged(&found, &Verdict::Unchecked(NO_MOUNT));
}

#[test]
fn final_path_follows_a_chain_of_links_to_the_file() {
    let found =
        suite::final_path_follows_a_chain_of_links_to_the_file(&mut ThisMachine::new("chain"));
    judged(&found, &Verdict::Kept);
}

#[test]
fn final_path_after_dot_dot_names_the_file_every_program_reaches() {
    let mut stage = ThisMachine::new("dot_dot");
    let found = suite::final_path_after_dot_dot_names_the_file_every_program_reaches(&mut stage);
    judged(&found, &Verdict::Kept);
}

#[test]
fn final_path_of_a_missing_file_names_its_deepest_existing_part_and_the_rest() {
    let mut stage = ThisMachine::new("missing");
    let found = suite::final_path_of_a_missing_file_names_its_deepest_existing_part_and_the_rest(
        &mut stage,
    );
    judged(&found, &Verdict::Kept);
}

#[test]
fn link_names_names_a_file_by_its_own_names_alone() {
    let mut stage = ThisMachine::new("own_names");
    let found = suite::link_names_names_a_file_by_its_own_names_alone(&mut stage);
    judged(&found, &Verdict::Kept);
}

#[test]
fn link_names_names_every_hard_link_of_a_file() {
    let mut stage = ThisMachine::new("hard_links");
    let found = suite::link_names_names_every_hard_link_of_a_file(&mut stage);
    // FIXME(CS10): no Linux call lists a file's other names, so LinuxPathProbe refuses a file
    // with hard links, which `link_names`' doc does not allow (docs/wp/WP10-linux.md, Findings for
    // other packages).
    judged(&found, &Verdict::Broken(HARD_LINKS.to_owned()));
}

#[test]
fn short_path_gives_the_short_name_the_volume_keeps() {
    let found =
        suite::short_path_gives_the_short_name_the_volume_keeps(&mut ThisMachine::new("short"));
    judged(&found, &Verdict::Kept);
}

#[test]
fn share_of_this_machine_by_any_of_its_names_is_this_machines() {
    let mut stage = ThisMachine::new("share_own");
    let found = suite::share_of_this_machine_by_any_of_its_names_is_this_machines(&mut stage);
    judged(&found, &Verdict::Kept);
}

#[test]
fn share_of_another_host_is_not_this_machine() {
    let found =
        suite::share_of_another_host_is_not_this_machine(&mut ThisMachine::new("share_other"));
    judged(&found, &Verdict::Kept);
}

#[test]
fn share_of_an_administrative_drive_share_names_its_drive() {
    let mut stage = ThisMachine::new("share_admin");
    let found = suite::share_of_an_administrative_drive_share_names_its_drive(&mut stage);
    judged(&found, &Verdict::Unchecked(NO_ADMIN_SHARES));
}

#[test]
fn shortcut_target_is_the_target_as_stored_never_resolved() {
    let mut stage = ThisMachine::new("shortcut_stored");
    let found = suite::shortcut_target_is_the_target_as_stored_never_resolved(&mut stage);
    judged(&found, &Verdict::Kept);
}

#[test]
fn shortcut_target_of_a_shortcut_that_names_no_file_is_none() {
    let mut stage = ThisMachine::new("shortcut_nothing");
    let found = suite::shortcut_target_of_a_shortcut_that_names_no_file_is_none(&mut stage);
    judged(&found, &Verdict::Kept);
}

#[test]
fn shortcut_target_of_a_file_that_is_not_a_shortcut_names_no_target() {
    let mut stage = ThisMachine::new("shortcut_plain");
    let found = suite::shortcut_target_of_a_file_that_is_not_a_shortcut_names_no_target(&mut stage);
    judged(&found, &Verdict::Kept);
}

#[test]
fn handler_of_an_extension_nothing_handles_is_none() {
    let mut stage = ThisMachine::new("handler_none");
    let found = suite::handler_of_an_extension_nothing_handles_is_none(&mut stage);
    judged(&found, &Verdict::Unchecked(UNSERVED));
}

#[test]
fn handler_names_the_program_registered_for_an_extension() {
    let mut stage = ThisMachine::new("handler_registered");
    let found = suite::handler_names_the_program_registered_for_an_extension(&mut stage);
    judged(&found, &Verdict::Unchecked(UNSERVED));
}

#[test]
fn every_call_answers_within_its_deadline() {
    let found = suite::every_call_answers_within_its_deadline(&mut ThisMachine::new("within"));
    judged(&found, &Verdict::Unchecked(UNSERVED));
}

#[test]
fn every_call_held_past_its_deadline_answers_deadline_exceeded() {
    let mut stage = ThisMachine::new("held");
    let found = suite::every_call_held_past_its_deadline_answers_deadline_exceeded(&mut stage);
    judged(&found, &Verdict::Unchecked(NO_HOLD));
}
