//! The suite on `LinuxPathProbe` over real files in a folder of each test's own, with a root of
//! its own for the two files the probe reads besides them: `proc/self/mountinfo`, a recorded copy
//! of this machine's in which the line of the mount that holds the folder is rewritten, as #298's
//! tests (`paths`) rewrite it, as a local file system on a device of its own, so that no other
//! mount of this machine gives the folder's files a second name, or as a mount of the kind a case
//! asks for; and `proc/sys/kernel/hostname`, which holds `myhost`. The stage holds a read by a FIFO
//! that no one writes in place of each of the two: every call that reads the disk reads the mount
//! table first, and `share` reads the name. It releases them by holding each FIFO open for
//! writing while the file goes back in its place, then closing it, which ends every read that
//! reached the FIFO (`release_the_file_system` says what it cannot end).
//!
//! What the stage lacks, Linux lacks: an administrative drive share. Linux's file systems keep no
//! short names, so the short name case expects none. The probe's XDG folders for `handler` are
//! the stage's own, under its folder, empty until `register` writes a file type there as a desktop
//! installs one: shared-mime-info's `globs2`, the application's desktop entry, the association
//! `GLib` reads from `mimeinfo.cache`, and the default in `mimeapps.list`.

use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};

use eileen_platform::FileHandler;
use eileen_shell_linux::{LinuxPathProbe, SysRoot, XdgFolders};
use rustix::fs::{AtFlags, CWD, FileType, Mode, OFlags, StatxFlags};

use super::suite::{self, Mount, MountRule, PathStage};
use super::verdict::{Lacks, Verdict};

/// The two files under the stage's root, and this machine's name in the second.
const MOUNTINFO: &str = "proc/self/mountinfo";
const HOSTNAME: &str = "proc/sys/kernel/hostname";
const OWN_NAME: &str = "myhost";

/// What the stage lacks, as the cases' verdicts name it.
const NO_ADMIN_SHARES: &str = "an administrative drive share: Linux shares no drive as Windows \
                               shares C$, and no Linux path names a share";

/// What the hard link case finds, which the trait's doc does not allow (CS10).
const HARD_LINKS: &str = "link_names of a file with two hard links answered Refused { \
                                     what: \"path\", reason: \"a file with hard links, whose \
                                     other names no call lists\" }";

/// `LinuxPathProbe` over the stage's root, and the folders and mount table the stage keeps.
struct OnATree {
    probe: LinuxPathProbe,
    /// The test's own folder, removed when the stage drops.
    dir: PathBuf,
    /// The stage's folder, whose files a case makes, by its final path.
    files: PathBuf,
    /// The root of the two files.
    root: PathBuf,
    /// This machine's mount table, but for the line of the files' mount.
    table: Vec<String>,
    /// That line's mount id, parent id, root and mount point.
    own: [String; 4],
    /// The mount table as last written.
    written: String,
    /// Whether FIFOs hold the two files' places.
    held: bool,
    /// The rule the stage declares for another host's network mount: Linux's, unless a test
    /// declares Windows' to show that the case judges it.
    network: MountRule,
    /// The source of the mount [`Mount::OtherHostsNetwork`] puts a file on: another host's,
    /// unless a test names this machine to show what the case makes of a probe that refuses it.
    other_host_source: &'static str,
}

impl OnATree {
    /// A stage in a folder for the test `test`, its files on a local mount of their own.
    fn new(test: &str) -> Self {
        let base = Path::new(env!("CARGO_TARGET_TMPDIR")).join("conformance-paths");
        fs::create_dir_all(&base).unwrap();
        let dir = fs::canonicalize(base).unwrap().join(test);
        let _ignored = fs::remove_dir_all(&dir);
        let (files, root) = (dir.join("files"), dir.join("root"));
        fs::create_dir_all(&files).unwrap();
        fs::create_dir_all(root.join("proc/self")).unwrap();
        fs::create_dir_all(root.join("proc/sys/kernel")).unwrap();
        fs::write(root.join(HOSTNAME), format!("{OWN_NAME}\n")).unwrap();
        let id = rustix::fs::statx(CWD, &files, AtFlags::empty(), StatxFlags::MNT_ID).unwrap();
        let id = id.stx_mnt_id.to_string();
        let (mut table, mut own) = (Vec::new(), None);
        for line in fs::read_to_string("/proc/self/mountinfo").unwrap().lines() {
            let fields: Vec<&str> = line.split(' ').collect();
            if fields[0] == id {
                own = Some([fields[0], fields[1], fields[3], fields[4]].map(str::to_owned));
            } else {
                table.push(line.to_owned());
            }
        }
        let folder = |rel: &str| Some(files.join(rel).to_str().unwrap().to_owned());
        let folders = XdgFolders {
            config_home: folder("xdg/config"),
            data_home: folder("xdg/data"),
            ..XdgFolders::NONE
        };
        let probe = LinuxPathProbe::new(SysRoot::at(&root)).with_folders(folders);
        let own = own.unwrap();
        let (written, held, network) = (String::new(), false, MountRule::Walked);
        let other_host_source = "nas.lan:/export";
        let mut stage =
            Self { probe, dir, files, root, table, own, written, held, network, other_host_source };
        stage.mount("ext4", "/dev/eileen-conformance", "rw");
        stage
    }

    /// Writes the mount table with the files' mount as a file system of `fstype` from `source`,
    /// with the super options `options`, on a device no other mount has.
    fn mount(&mut self, fstype: &str, source: &str, options: &str) {
        let [id, parent, root, point] = &self.own;
        let line = format!("{id} {parent} 0:999 {root} {point} rw - {fstype} {source} {options}");
        self.written = format!("{}\n{line}\n", self.table.join("\n"));
        fs::write(self.root.join(MOUNTINFO), &self.written).unwrap();
    }

    /// `rel` under the stage's folder, on disk.
    fn on_disk(&self, rel: &str) -> PathBuf {
        self.files.join(rel)
    }

    /// Writes `text` to the file `rel`, making the folders above it; answers its path.
    fn write(&mut self, rel: &str, text: &str) -> String {
        let path = self.on_disk(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
        self.path(rel)
    }
}

impl Drop for OnATree {
    fn drop(&mut self) {
        if self.held {
            let _released = self.release_the_file_system();
        }
        let _ignored = fs::remove_dir_all(&self.dir);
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

impl PathStage for OnATree {
    type Probe = LinuxPathProbe;

    fn probe(&self) -> &LinuxPathProbe {
        &self.probe
    }

    fn path(&mut self, rel: &str) -> String {
        format!("{}/{rel}", self.files.to_str().unwrap())
    }

    fn folder(&mut self, rel: &str) -> Result<String, Lacks> {
        fs::create_dir_all(self.on_disk(rel)).unwrap();
        Ok(self.path(rel))
    }

    fn file(&mut self, rel: &str) -> Result<String, Lacks> {
        Ok(self.write(rel, "notes\n"))
    }

    fn link(&mut self, rel: &str, target: &str) -> Result<String, Lacks> {
        let link = self.on_disk(rel);
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        symlink(target, link).unwrap();
        Ok(self.path(rel))
    }

    fn hard_link(&mut self, rel: &str, file: &str) -> Result<String, Lacks> {
        fs::hard_link(file, self.on_disk(rel)).unwrap();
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

    fn on_a_mount(&mut self, rel: &str, mount: Mount) -> Result<String, Lacks> {
        let file = self.file(rel)?;
        match mount {
            Mount::OtherHostsNetwork => {
                self.mount("nfs4", self.other_host_source, "rw,vers=4.2,addr=192.168.1.10");
            }
            Mount::ThisMachinesNetwork => {
                self.mount("nfs4", "myhost:/home", "rw,vers=4.2,addr=192.168.1.5");
            }
            Mount::UsersFuse => {
                self.mount("fuse.bindfs", "/home/u/.ssh", "rw,user_id=1000,group_id=1000");
            }
        }
        Ok(file)
    }

    fn another_hosts_network_mount(&self) -> MountRule {
        self.network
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
        let names = [OWN_NAME, "MYHOST", "localhost", "127.0.0.1", "::1"];
        Ok(names.into_iter().map(str::to_owned).collect())
    }

    fn other_host(&self) -> String {
        "nas.lan".to_owned()
    }

    fn admin_drive_share(&mut self) -> Result<(String, String, char), Lacks> {
        Err(Lacks(NO_ADMIN_SHARES))
    }

    fn register(&mut self, extension: &str) -> Result<FileHandler, Lacks> {
        // shared-mime-info's globs, the MIME Applications Associations' default, and the app,
        // with the association `update-desktop-database` writes from its `MimeType` line, where
        // GLib reads it: with none, `handler` refuses the default (the `handler` module's Traps).
        let kind = "application/x-eileen-conformance";
        let program = self.write("bin/eileen-conformance", "#!/bin/sh\n");
        let executable = fs::Permissions::from_mode(0o755);
        fs::set_permissions(self.on_disk("bin/eileen-conformance"), executable).unwrap();
        self.write("xdg/data/mime/globs2", &format!("50:{kind}:*{extension}\n"));
        let cache = format!("[MIME Cache]\n{kind}=eileen-conformance.desktop;\n");
        self.write("xdg/data/applications/mimeinfo.cache", &cache);
        let default = format!("[Default Applications]\n{kind}=eileen-conformance.desktop\n");
        self.write("xdg/config/mimeapps.list", &default);
        let command = format!("{program} %f");
        let app = format!(
            "[Desktop Entry]\nType=Application\nName=Conformance\n\
             Exec={command}\nMimeType={kind};\n"
        );
        self.write("xdg/data/applications/eileen-conformance.desktop", &app);
        Ok(FileHandler { program, command })
    }

    fn hold_the_file_system(&mut self) -> Result<(), Lacks> {
        for rel in [MOUNTINFO, HOSTNAME] {
            let path = self.root.join(rel);
            fs::remove_file(&path).unwrap();
            rustix::fs::mknodat(CWD, &path, FileType::Fifo, Mode::RUSR | Mode::WUSR, 0).unwrap();
        }
        self.held = true;
        Ok(())
    }

    fn release_the_file_system(&mut self) -> Result<(), Lacks> {
        for (rel, text) in [(MOUNTINFO, self.written.clone()), (HOSTNAME, format!("{OWN_NAME}\n"))]
        {
            let path = self.root.join(rel);
            // A writer held while the file replaces the FIFO: a read waiting in its open, and one
            // whose open reaches the FIFO before it is removed, open at once, and each reads to
            // the end once the writer closes; a read that comes later opens the file. Left open
            // is only a thread that found the FIFO by name before its removal and reaches it
            // after the writer closes, held inside one `open` call for the whole swap; it waits
            // until the test's process ends (nextest runs one per test), its answer abandoned.
            let flags = OFlags::RDWR | OFlags::NONBLOCK | OFlags::CLOEXEC;
            let writer = rustix::fs::open(&path, flags, Mode::empty()).unwrap();
            fs::remove_file(&path).unwrap();
            fs::write(&path, text).unwrap();
            drop(writer);
        }
        self.held = false;
        Ok(())
    }

    fn unserved(&self, _method: &str) -> Option<Lacks> {
        None
    }
}

#[test]
fn a_path_that_is_not_fully_qualified_is_refused_before_any_file_system_call() {
    let mut stage = OnATree::new("not_qualified");
    let verdict = suite::a_path_that_is_not_fully_qualified_is_refused_before_any_file_system_call(
        &mut stage,
    );
    assert_eq!(verdict, Verdict::Kept, "refused by form, the mount table and the name held");
}

#[test]
fn full_path_touches_no_disk() {
    let verdict = suite::full_path_touches_no_disk(&mut OnATree::new("full_no_disk"));
    assert_eq!(verdict, Verdict::Kept, "the mount table and the name held");
}

#[test]
fn full_path_reads_a_path_as_the_os_reads_it() {
    let verdict = suite::full_path_reads_a_path_as_the_os_reads_it(&mut OnATree::new("spelled"));
    assert_eq!(verdict, Verdict::Kept, "`.` and repeated and trailing slashes dropped");
}

#[test]
fn a_path_off_the_allow_list_is_refused_by_every_method_that_opens_a_file() {
    let mut stage = OnATree::new("off_list");
    let verdict =
        suite::a_path_off_the_allow_list_is_refused_by_every_method_that_opens_a_file(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "/proc, /sys and /dev, and links to them");
}

#[test]
fn a_file_on_a_mount_that_renames_this_machines_files_is_refused() {
    let mut stage = OnATree::new("renaming_mounts");
    let verdict = suite::a_file_on_a_mount_that_renames_this_machines_files_is_refused(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "NFS from myhost, and bindfs with user_id=1000");
}

#[test]
fn a_file_on_another_hosts_network_mount_is_walked_or_refused_by_os() {
    let mut stage = OnATree::new("other_host_mount");
    let verdict =
        suite::a_file_on_another_hosts_network_mount_is_walked_or_refused_by_os(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "NFS from nas.lan, walked as Linux's rule has it");
}

#[test]
fn a_file_on_another_hosts_network_mount_breaks_a_rule_that_refuses_it() {
    let mut stage = OnATree::new("other_host_refused");
    stage.network = MountRule::Refused;
    let verdict =
        suite::a_file_on_another_hosts_network_mount_is_walked_or_refused_by_os(&mut stage);
    let file = stage.path("mounts/remote.txt");
    let broken = format!(
        "final_path of a file on another host's network mount answered Ok(FinalPath {{ existing: \
         {file:?}, missing: [] }}), where its OS's rule is Refused"
    );
    assert_eq!(verdict, Verdict::Broken(broken), "walked, where Windows' rule refuses it");
}

/// The case's `Refused` side on a probe that refuses, as `WinPathProbe` refuses a mapped drive:
/// the mount's source names this machine, so `LinuxPathProbe` refuses each call that opens the
/// file, and a stage that declares Windows' rule keeps it.
#[test]
fn a_file_on_another_hosts_network_mount_keeps_a_rule_that_refuses_it_on_a_probe_that_refuses() {
    let mut stage = OnATree::new("other_host_refusing");
    stage.network = MountRule::Refused;
    stage.other_host_source = "myhost:/export";
    let verdict =
        suite::a_file_on_another_hosts_network_mount_is_walked_or_refused_by_os(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "final_path, link_names and short_path refused");
}

#[test]
fn final_path_follows_a_chain_of_links_to_the_file() {
    let verdict =
        suite::final_path_follows_a_chain_of_links_to_the_file(&mut OnATree::new("chain"));
    assert_eq!(verdict, Verdict::Kept, "two absolute links");
}

#[test]
fn final_path_after_dot_dot_names_the_file_every_program_reaches() {
    let mut stage = OnATree::new("dot_dot");
    let verdict = suite::final_path_after_dot_dot_names_the_file_every_program_reaches(&mut stage);
    // Both fixtures are refused, as LINUX.md section 5 has every `..` that removes a link by
    // name refused: the one where the kernel and Node reach one file, and the one where they
    // reach two.
    assert_eq!(verdict, Verdict::Kept, "a `..` after a link: refused");
}

#[test]
fn final_path_of_a_missing_file_names_its_deepest_existing_part_and_the_rest() {
    let mut stage = OnATree::new("missing");
    let verdict = suite::final_path_of_a_missing_file_names_its_deepest_existing_part_and_the_rest(
        &mut stage,
    );
    assert_eq!(verdict, Verdict::Kept, "the folder and two names, then NotFound");
}

#[test]
fn link_names_names_a_file_by_its_own_names_alone() {
    let mut stage = OnATree::new("own_names");
    let verdict = suite::link_names_names_a_file_by_its_own_names_alone(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "one name, on a device no other mount has");
}

#[test]
fn link_names_names_every_hard_link_of_a_file() {
    let verdict =
        suite::link_names_names_every_hard_link_of_a_file(&mut OnATree::new("hard_links"));
    // FIXME(CS10): no Linux call lists a file's other names, so LinuxPathProbe refuses a file
    // with hard links, which `link_names`' doc does not allow (docs/wp/WP10-linux.md, Findings for
    // other packages).
    assert_eq!(verdict, Verdict::Broken(HARD_LINKS.to_owned()), "refused, failing closed");
}

#[test]
fn short_path_gives_the_short_name_the_volume_keeps() {
    let verdict =
        suite::short_path_gives_the_short_name_the_volume_keeps(&mut OnATree::new("short"));
    assert_eq!(verdict, Verdict::Kept, "None: Linux file systems keep no short names");
}

#[test]
fn share_of_this_machine_by_any_of_its_names_is_this_machines() {
    let mut stage = OnATree::new("share_own");
    let verdict = suite::share_of_this_machine_by_any_of_its_names_is_this_machines(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "myhost, in any case, localhost and loopback");
}

#[test]
fn share_of_another_host_is_not_this_machine() {
    let verdict =
        suite::share_of_another_host_is_not_this_machine(&mut OnATree::new("share_other"));
    assert_eq!(verdict, Verdict::Kept, "nas.lan");
}

#[test]
fn share_of_an_administrative_drive_share_names_its_drive() {
    let mut stage = OnATree::new("share_admin");
    let verdict = suite::share_of_an_administrative_drive_share_names_its_drive(&mut stage);
    assert_eq!(verdict, Verdict::Unchecked(NO_ADMIN_SHARES), "Linux has none");
}

#[test]
fn shortcut_target_is_the_target_as_stored_never_resolved() {
    let mut stage = OnATree::new("shortcut_stored");
    let verdict = suite::shortcut_target_is_the_target_as_stored_never_resolved(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "a Link entry's file URL, as its path");
}

#[test]
fn shortcut_target_of_a_shortcut_that_names_no_file_is_none() {
    let mut stage = OnATree::new("shortcut_nothing");
    let verdict = suite::shortcut_target_of_a_shortcut_that_names_no_file_is_none(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "a Directory entry");
}

#[test]
fn shortcut_target_of_a_file_that_is_not_a_shortcut_names_no_target() {
    let mut stage = OnATree::new("shortcut_plain");
    let verdict =
        suite::shortcut_target_of_a_file_that_is_not_a_shortcut_names_no_target(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "refused as no desktop entry (CS11)");
}

#[test]
fn handler_of_an_extension_nothing_handles_is_none() {
    let mut stage = OnATree::new("handler_none");
    let verdict = suite::handler_of_an_extension_nothing_handles_is_none(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "nothing in the stage's folders");
}

#[test]
fn handler_names_the_program_registered_for_an_extension() {
    let mut stage = OnATree::new("handler_registered");
    let verdict = suite::handler_names_the_program_registered_for_an_extension(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "the desktop entry's Exec program and line, as stored");
}

#[test]
fn every_call_answers_within_its_deadline() {
    let verdict = suite::every_call_answers_within_its_deadline(&mut OnATree::new("within"));
    assert_eq!(verdict, Verdict::Kept, "all five, then handler");
}

#[test]
fn every_call_held_past_its_deadline_answers_deadline_exceeded() {
    let mut stage = OnATree::new("held");
    let verdict = suite::every_call_held_past_its_deadline_answers_deadline_exceeded(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "all five and handler held on the mount table, then not");
}
