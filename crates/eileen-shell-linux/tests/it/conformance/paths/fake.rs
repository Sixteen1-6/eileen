//! The suite on `FakePathProbe`, with paths as Windows writes them under `C:\conformance`. The fake
//! reads no OS, so the stage stands in for one: it keeps the folders, files and links it makes and
//! sets what the fake answers for each path it hands a case (`set_final_path` and the rest), as
//! Windows would answer it, `..` applied by name as `GetFullPathNameW` applies it. What a case here
//! checks is what the fake does itself: the two rules of form, which it applies to every path
//! whatever is set for it, its simulated time, and giving back what was set. The rules' own
//! substance on a real file system is the backend's run (`linux`). A mount it cannot have, since
//! it answers by the path alone. Windows reaches another host's files by a UNC path, which the
//! allow-list case covers, or by a drive letter mapped to a share, which `WinPathProbe` refuses as
//! "the drive is not a local volume": the rule the stage declares for another host's mount.

use std::collections::BTreeMap;
use std::time::Duration;

use eileen_platform::{
    FakePathProbe, FileHandler, FinalPath, PathProbe, PlatformError, ShareKind, path_allow_listed,
    path_fully_qualified,
};

use super::suite::{self, Mount, MountRule, PathStage};
use super::verdict::{Lacks, Verdict};

/// The stage's folder.
const ROOT: &str = r"C:\conformance";

/// This machine's own name.
const OWN_NAME: &str = "DESKTOP-EILEEN";

/// How long a held call takes: past any deadline.
const HELD: Duration = Duration::from_secs(3_600);

/// What the fake lacks for the mount cases.
const NO_MOUNTS: &str = "a mount table: FakePathProbe answers by the path alone, so no drive \
                         letter of its is mapped to a share or names a file system a program \
                         serves";

/// What the stage made at a path.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Made {
    Folder,
    File,
    /// A symbolic link, by its target's final path.
    Link(String),
}

/// `FakePathProbe`, and what the stage made.
#[derive(Debug, Default)]
struct OnTheFake {
    probe: FakePathProbe,
    made: BTreeMap<String, Made>,
    /// The names of each file with hard links.
    linked: Vec<Vec<String>>,
}

/// `rel` under the stage's folder, its names joined with backslashes.
fn under(rel: &str) -> String {
    format!(r"{ROOT}\{}", rel.replace('/', r"\"))
}

/// `path` as `GetFullPathNameW` reads it here: `.` dropped and `..` applied by name.
fn by_name(path: &str) -> String {
    let mut kept: Vec<&str> = Vec::new();
    for name in path.split('\\') {
        match name {
            "." | "" => {}
            ".." => {
                kept.pop();
            }
            name => kept.push(name),
        }
    }
    kept.join(r"\")
}

impl OnTheFake {
    /// The deepest part of `full`, a full path under the stage's folder, that the stage made, as
    /// its final path, and the names after it, links followed.
    fn resolve(&self, full: &str) -> (String, Vec<String>) {
        let names: Vec<&str> = full.strip_prefix(ROOT).unwrap_or(full).split('\\').collect();
        let mut reached = ROOT.to_owned();
        for (at, name) in names.iter().enumerate().filter(|(_, name)| !name.is_empty()) {
            let next = format!(r"{reached}\{name}");
            match self.made.get(&next) {
                Some(Made::Folder | Made::File) => reached = next,
                Some(Made::Link(target)) => reached.clone_from(target),
                None => {
                    let missing = names[at..].iter().map(|name| (*name).to_owned()).collect();
                    return (reached, missing);
                }
            }
        }
        (reached, Vec::new())
    }

    /// Records the folders above `path`, a full path under the stage's folder.
    fn folders_above(&mut self, path: &str) {
        let mut above = path;
        while let Some((parent, _)) = above.rsplit_once('\\') {
            if parent.len() <= ROOT.len() {
                break;
            }
            self.made.insert(parent.to_owned(), Made::Folder);
            above = parent;
        }
    }

    /// Makes `path` what `made` says, and the folders above it.
    fn make(&mut self, path: &str, made: Made) -> String {
        self.folders_above(path);
        self.made.insert(path.to_owned(), made);
        path.to_owned()
    }
}

impl PathStage for OnTheFake {
    type Probe = FakePathProbe;

    fn probe(&self) -> &FakePathProbe {
        &self.probe
    }

    fn path(&mut self, rel: &str) -> String {
        let written = under(rel);
        let full = by_name(&written);
        if full != written {
            self.probe.set_full_path(&written, Ok(full.clone()));
        }
        let (existing, missing) = self.resolve(&full);
        if !missing.is_empty() {
            let gone = PlatformError::NotFound { what: "path" };
            self.probe.set_link_names(&full, Err(gone.clone()));
            self.probe.set_short_path(&full, Err(gone.clone()));
            self.probe.set_shortcut_target(&full, Err(gone));
        }
        if existing != full {
            self.probe.set_final_path(&full, Ok(FinalPath { existing, missing }));
        }
        written
    }

    fn folder(&mut self, rel: &str) -> Result<String, Lacks> {
        Ok(self.make(&under(rel), Made::Folder))
    }

    fn file(&mut self, rel: &str) -> Result<String, Lacks> {
        Ok(self.make(&under(rel), Made::File))
    }

    fn link(&mut self, rel: &str, target: &str) -> Result<String, Lacks> {
        let link = under(rel);
        // Its target as Windows reads it, which names a device for a DOS device name.
        let target = self.probe.full_path(target).unwrap_or_else(|_| target.to_owned());
        let (existing, missing) =
            if target.starts_with(ROOT) { self.resolve(&target) } else { (target, Vec::new()) };
        self.probe.set_final_path(&link, Ok(FinalPath { existing: existing.clone(), missing }));
        Ok(self.make(&link, Made::Link(existing)))
    }

    fn hard_link(&mut self, rel: &str, file: &str) -> Result<String, Lacks> {
        let link = self.make(&under(rel), Made::File);
        let names = vec![file.to_owned(), link.clone()];
        for name in &names {
            self.probe.set_link_names(name, Ok(names.clone()));
        }
        self.linked.push(names);
        Ok(link)
    }

    fn same_file(&mut self, a: &str, b: &str) -> Result<bool, Lacks> {
        let both =
            |names: &[String]| [a, b].iter().all(|path| names.iter().any(|name| name == path));
        Ok(a == b || self.linked.iter().any(|names| both(names)))
    }

    fn reached_by(&mut self, path: &str) -> Result<Vec<String>, Lacks> {
        Ok(vec![self.resolve(&by_name(path)).0])
    }

    fn short_name(&mut self, rel: &str) -> Result<(String, Option<String>), Lacks> {
        let file = self.make(&under(rel), Made::File);
        let short = format!(r"{ROOT}\short\ALONGN~1.TXT");
        self.probe.set_short_path(&file, Ok(Some(short.clone())));
        Ok((file, Some(short)))
    }

    fn on_a_mount(&mut self, _rel: &str, _mount: Mount) -> Result<String, Lacks> {
        Err(Lacks(NO_MOUNTS))
    }

    fn another_hosts_network_mount(&self) -> MountRule {
        // Windows enters a drive only when it names a local volume.
        MountRule::Refused
    }

    fn shortcut(&mut self, rel: &str, target: &str) -> Result<String, Lacks> {
        let shortcut = self.make(&under(&format!("{rel}.lnk")), Made::File);
        self.probe.set_shortcut_target(&shortcut, Ok(Some(target.to_owned())));
        Ok(shortcut)
    }

    fn shortcut_to_nothing(&mut self, rel: &str) -> Result<String, Lacks> {
        // A shortcut to a shell folder, such as Control Panel, names no file.
        let shortcut = self.make(&under(&format!("{rel}.lnk")), Made::File);
        self.probe.set_shortcut_target(&shortcut, Ok(None));
        Ok(shortcut)
    }

    fn not_a_shortcut(&mut self, rel: &str) -> Result<String, Lacks> {
        // A file no answer is set for: the fake takes it as a shortcut that names no file.
        Ok(self.make(&under(&format!("{rel}.lnk")), Made::File))
    }

    fn not_fully_qualified(&self) -> Vec<String> {
        ["notes.txt", r"src\main.rs", r"\job\notes.txt", "C:notes.txt", "C:\\job\\no\0tes.txt"]
            .into_iter()
            .map(str::to_owned)
            .collect()
    }

    fn off_the_allow_list(&mut self) -> Vec<String> {
        // `GetFullPathNameW` turns a DOS device name into the device namespace.
        let device = under("NUL");
        self.probe.set_full_path(&device, Ok(r"\\.\NUL".to_owned()));
        let mut paths = vec![device];
        paths.extend(
            [
                r"\\.\pipe\eileen-conformance",
                r"\\?\pipe\eileen-conformance",
                r"\??\pipe\eileen-conformance",
                r"\\fileserver\team\plan.docx",
                "//fileserver/team/plan.docx",
                r"\\?\UNC\fileserver\team\plan.docx",
                r"\\?\GLOBALROOT\Device\HarddiskVolume1\x",
                r"\\.\CONIN$",
                r"\\.\C:",
                r"\\.\C:\..\pipe\eileen-conformance",
            ]
            .map(str::to_owned),
        );
        paths
    }

    fn spelled(&mut self) -> Vec<(String, String)> {
        let read = under("spelled/notes.txt");
        let written = [
            under("spelled/./notes.txt"),
            "C:/conformance//spelled/notes.txt".to_owned(),
            under("spelled/notes.txt. "),
            under("spelled/other/../notes.txt"),
        ];
        written
            .into_iter()
            .map(|path| {
                self.probe.set_full_path(&path, Ok(read.clone()));
                (path, read.clone())
            })
            .collect()
    }

    fn this_machine(&mut self, share: &str) -> Result<Vec<String>, Lacks> {
        let names = [OWN_NAME, "localhost", "127.0.0.1", "::1"].map(str::to_owned);
        for name in &names {
            self.probe.set_share(name, share, Ok(ShareKind::OtherShare));
        }
        Ok(names.into())
    }

    fn other_host(&self) -> String {
        "fileserver".to_owned()
    }

    fn admin_drive_share(&mut self) -> Result<(String, String, char), Lacks> {
        self.probe.set_share(OWN_NAME, "C$", Ok(ShareKind::AdminDrive('C')));
        Ok((OWN_NAME.to_owned(), "C$".to_owned(), 'C'))
    }

    fn register(&mut self, extension: &str) -> Result<FileHandler, Lacks> {
        let program = r"C:\Program Files\Conformance\notes.exe".to_owned();
        let handler = FileHandler { command: format!(r#""{program}" "%1""#), program };
        self.probe.set_handler(extension, Ok(Some(handler.clone())));
        Ok(handler)
    }

    fn hold_the_file_system(&mut self) -> Result<(), Lacks> {
        self.probe.set_file_time(HELD);
        Ok(())
    }

    fn release_the_file_system(&mut self) -> Result<(), Lacks> {
        self.probe.set_file_time(Duration::ZERO);
        Ok(())
    }

    fn unserved(&self, _method: &str) -> Option<Lacks> {
        None
    }
}

#[test]
fn the_stages_paths_are_the_two_rules_own_forms() {
    let mut stage = OnTheFake::default();
    for path in stage.not_fully_qualified() {
        assert!(path_fully_qualified(&path).is_err(), "{path:?} is fully qualified");
    }
    for path in stage.off_the_allow_list() {
        assert!(path_fully_qualified(&path).is_ok(), "{path:?} is not fully qualified");
        let full = stage.probe.full_path(&path).unwrap();
        assert!(path_allow_listed(&full).is_err(), "{path:?} is on the allow-list as {full:?}");
    }
}

#[test]
fn a_path_that_is_not_fully_qualified_is_refused_before_any_file_system_call() {
    let mut stage = OnTheFake::default();
    let verdict = suite::a_path_that_is_not_fully_qualified_is_refused_before_any_file_system_call(
        &mut stage,
    );
    assert_eq!(verdict, Verdict::Kept, "by form, before the hour each call would take");
}

#[test]
fn full_path_touches_no_disk() {
    let verdict = suite::full_path_touches_no_disk(&mut OnTheFake::default());
    assert_eq!(verdict, Verdict::Kept, "full_path takes no file time");
}

#[test]
fn full_path_reads_a_path_as_the_os_reads_it() {
    let verdict = suite::full_path_reads_a_path_as_the_os_reads_it(&mut OnTheFake::default());
    assert_eq!(verdict, Verdict::Kept, "the full paths the stage set");
}

#[test]
fn a_path_off_the_allow_list_is_refused_by_every_method_that_opens_a_file() {
    let mut stage = OnTheFake::default();
    let verdict =
        suite::a_path_off_the_allow_list_is_refused_by_every_method_that_opens_a_file(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "pipes, devices and UNC paths, and links to them");
}

#[test]
fn a_file_on_a_mount_that_renames_this_machines_files_is_refused() {
    let mut stage = OnTheFake::default();
    let verdict = suite::a_file_on_a_mount_that_renames_this_machines_files_is_refused(&mut stage);
    assert_eq!(verdict, Verdict::Unchecked(NO_MOUNTS), "no mount table");
}

#[test]
fn a_file_on_another_hosts_network_mount_is_walked_or_refused_by_os() {
    let mut stage = OnTheFake::default();
    let verdict =
        suite::a_file_on_another_hosts_network_mount_is_walked_or_refused_by_os(&mut stage);
    assert_eq!(verdict, Verdict::Unchecked(NO_MOUNTS), "no mount table");
}

#[test]
fn final_path_follows_a_chain_of_links_to_the_file() {
    let verdict = suite::final_path_follows_a_chain_of_links_to_the_file(&mut OnTheFake::default());
    assert_eq!(verdict, Verdict::Kept, "the final paths the stage set");
}

#[test]
fn final_path_after_dot_dot_names_the_file_every_program_reaches() {
    let mut stage = OnTheFake::default();
    let verdict = suite::final_path_after_dot_dot_names_the_file_every_program_reaches(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "`..` by name, as every program reads it on Windows");
}

#[test]
fn final_path_of_a_missing_file_names_its_deepest_existing_part_and_the_rest() {
    let mut stage = OnTheFake::default();
    let verdict = suite::final_path_of_a_missing_file_names_its_deepest_existing_part_and_the_rest(
        &mut stage,
    );
    assert_eq!(verdict, Verdict::Kept, "the answers the stage set for a missing file");
}

#[test]
fn link_names_names_a_file_by_its_own_names_alone() {
    let verdict = suite::link_names_names_a_file_by_its_own_names_alone(&mut OnTheFake::default());
    assert_eq!(verdict, Verdict::Kept, "an unset path's one name");
}

#[test]
fn link_names_names_every_hard_link_of_a_file() {
    let verdict = suite::link_names_names_every_hard_link_of_a_file(&mut OnTheFake::default());
    assert_eq!(verdict, Verdict::Kept, "the names the stage set");
}

#[test]
fn short_path_gives_the_short_name_the_volume_keeps() {
    let verdict =
        suite::short_path_gives_the_short_name_the_volume_keeps(&mut OnTheFake::default());
    assert_eq!(verdict, Verdict::Kept, "the short name the stage set");
}

#[test]
fn share_of_this_machine_by_any_of_its_names_is_this_machines() {
    let mut stage = OnTheFake::default();
    let verdict = suite::share_of_this_machine_by_any_of_its_names_is_this_machines(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "the shares the stage set");
}

#[test]
fn share_of_another_host_is_not_this_machine() {
    let verdict = suite::share_of_another_host_is_not_this_machine(&mut OnTheFake::default());
    assert_eq!(verdict, Verdict::Kept, "a host and share with no answer set");
}

#[test]
fn share_of_an_administrative_drive_share_names_its_drive() {
    let mut stage = OnTheFake::default();
    let verdict = suite::share_of_an_administrative_drive_share_names_its_drive(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "the share the stage set");
}

#[test]
fn shortcut_target_is_the_target_as_stored_never_resolved() {
    let mut stage = OnTheFake::default();
    let verdict = suite::shortcut_target_is_the_target_as_stored_never_resolved(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "the target the stage set");
}

#[test]
fn shortcut_target_of_a_shortcut_that_names_no_file_is_none() {
    let mut stage = OnTheFake::default();
    let verdict = suite::shortcut_target_of_a_shortcut_that_names_no_file_is_none(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "the None the stage set");
}

#[test]
fn shortcut_target_of_a_file_that_is_not_a_shortcut_names_no_target() {
    let mut stage = OnTheFake::default();
    let verdict =
        suite::shortcut_target_of_a_file_that_is_not_a_shortcut_names_no_target(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "None, as for a shortcut that names no file (CS11)");
}

#[test]
fn handler_of_an_extension_nothing_handles_is_none() {
    let verdict = suite::handler_of_an_extension_nothing_handles_is_none(&mut OnTheFake::default());
    assert_eq!(verdict, Verdict::Kept, "an extension with no answer set");
}

#[test]
fn handler_names_the_program_registered_for_an_extension() {
    let mut stage = OnTheFake::default();
    let verdict = suite::handler_names_the_program_registered_for_an_extension(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "the handler the stage set");
}

#[test]
fn every_call_answers_within_its_deadline() {
    let verdict = suite::every_call_answers_within_its_deadline(&mut OnTheFake::default());
    assert_eq!(verdict, Verdict::Kept, "no file time, within 30 s");
}

#[test]
fn every_call_held_past_its_deadline_answers_deadline_exceeded() {
    let mut stage = OnTheFake::default();
    let verdict = suite::every_call_held_past_its_deadline_answers_deadline_exceeded(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "an hour of file time, past 100 ms");
}
