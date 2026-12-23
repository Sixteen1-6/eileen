//! `LinuxPathProbe` over real trees in a folder of each test's own: links absolute and relative,
//! a loop, the 40-link limit, `..` through links, the missing tail, the `/proc` answers, the
//! mount rules over recorded copies of this machine's `mountinfo` in which the tree's own mount,
//! or another mount below the root, is rewritten as a mount of another kind or an automount point
//! is added, `short_path` under the walk's rules, the desktop entries `shortcut_target` reads,
//! and the cap on the threads that reads of a hung mount table keep.

use std::ffi::OsStr;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, symlink};
use std::path::{Path, PathBuf};
use std::time::Duration;

use eileen_platform::{Deadline, FinalPath, PathProbe, PlatformError, ShareKind};
use eileen_shell_linux::{LinuxPathProbe, SysRoot};
use rustix::fs::{AtFlags, CWD, FileType, Mode, StatxFlags};

/// A deadline no walk here comes near.
const SOON: Deadline = Deadline::after(Duration::from_secs(10));

/// A folder of one test's own, by its final path, removed when the guard drops.
pub(super) struct Tree(pub(super) PathBuf);

impl Tree {
    pub(super) fn new(test: &str) -> Self {
        let base = Path::new(env!("CARGO_TARGET_TMPDIR")).join("paths");
        fs::create_dir_all(&base).unwrap();
        let dir = fs::canonicalize(base).unwrap().join(test);
        let _ignored = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    /// `rel` under the tree, as a string.
    pub(super) fn at(&self, rel: &str) -> String {
        let path = self.0.join(rel);
        path.to_str().unwrap().to_owned()
    }

    /// The tree itself, as a string.
    pub(super) fn root(&self) -> String {
        self.0.to_str().unwrap().to_owned()
    }

    pub(super) fn folder(&self, rel: &str) -> &Self {
        fs::create_dir_all(self.0.join(rel)).unwrap();
        self
    }

    pub(super) fn file(&self, rel: &str) -> &Self {
        fs::write(self.0.join(rel), b"x").unwrap();
        self
    }

    pub(super) fn link(&self, rel: &str, target: &str) -> &Self {
        symlink(target, self.0.join(rel)).unwrap();
        self
    }

    fn write(&self, rel: &str, contents: impl AsRef<[u8]>) -> &Self {
        fs::write(self.0.join(rel), contents).unwrap();
        self
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        let _ignored = fs::remove_dir_all(&self.0);
    }
}

fn found(existing: &str, missing: &[&str]) -> FinalPath {
    FinalPath {
        existing: existing.to_owned(),
        missing: missing.iter().map(|part| (*part).to_owned()).collect(),
    }
}

fn refused(reason: &'static str) -> Result<FinalPath, PlatformError> {
    Err(PlatformError::Refused { what: "path", reason })
}

fn final_path(path: &str) -> Result<FinalPath, PlatformError> {
    LinuxPathProbe::system().final_path(path, SOON)
}

#[test]
fn a_path_that_exists_is_its_own_final_path() {
    let tree = Tree::new("exists");
    tree.folder("a/b").file("a/b/f.txt");
    let path = tree.at("a/b/f.txt");
    assert_eq!(final_path(&path), Ok(found(&path, &[])), "a file");
    let written = format!("{}//a/./b/", tree.0.display());
    assert_eq!(final_path(&written), Ok(found(&tree.at("a/b"), &[])), "dots and slashes");
    assert_eq!(final_path("/"), Ok(found("/", &[])), "the root");
    assert_eq!(final_path("/.."), Ok(found("/", &[])), "the root is its own parent");
    assert_eq!(final_path("rel/x"), refused("not an absolute path"), "relative");
}

#[test]
fn absolute_and_relative_links_are_followed_after_their_targets_are_walked() {
    let tree = Tree::new("links");
    tree.folder("a/b").file("a/b/f.txt");
    tree.link("abs", &tree.at("a/b")).link("rel", "a/b").link("a/up", "../a/b/f.txt");
    let file = tree.at("a/b/f.txt");
    assert_eq!(final_path(&tree.at("abs/f.txt")), Ok(found(&file, &[])), "absolute");
    assert_eq!(final_path(&tree.at("rel/f.txt")), Ok(found(&file, &[])), "relative");
    assert_eq!(final_path(&tree.at("a/up")), Ok(found(&file, &[])), "`..` in a target");
    let through_both = tree.at("rel/../b/f.txt");
    assert_eq!(final_path(&through_both), refused("a `..` removes a symbolic link by name"));
    symlink(OsStr::from_bytes(b"caf\xe9"), tree.0.join("latin1")).unwrap();
    assert_eq!(final_path(&tree.at("latin1")), refused("not UTF-8"), "a target not UTF-8");
}

#[test]
fn a_loop_and_a_41st_link_are_refused_and_40_links_are_followed() {
    let tree = Tree::new("loops");
    tree.link("x", "y").link("y", "x").file("end");
    assert_eq!(final_path(&tree.at("x")), refused("more than 40 symbolic links"), "a loop");
    for at in 0..41 {
        let target = if at == 40 { "end".to_owned() } else { format!("l{}", at + 1) };
        tree.link(&format!("l{at}"), &target);
    }
    assert_eq!(final_path(&tree.at("l1")), Ok(found(&tree.at("end"), &[])), "40 links");
    let too_many = final_path(&tree.at("l0"));
    assert_eq!(too_many, refused("more than 40 symbolic links"), "41 links");
}

#[test]
fn dot_dot_is_read_in_the_folder_reached_and_refused_where_node_reads_it_otherwise() {
    let tree = Tree::new("dotdot");
    tree.folder("home/u/job/a/b/c/sub").folder("home/u/.ssh").folder("home/u/job/a/.ssh");
    tree.link("home/u/job/l", &tree.at("home/u/job/a/b/c"));
    // The plan's example: the kernel reads it as job/a/.ssh, Node as ~/.ssh.
    let split = tree.at("home/u/job/l/../../.ssh/id_ed25519");
    assert_eq!(final_path(&split), refused("a `..` removes a symbolic link by name"));
    let same_both_ways = tree.at("home/u/job/l/sub/..");
    let target = tree.at("home/u/job/a/b/c");
    assert_eq!(final_path(&same_both_ways), Ok(found(&target, &[])), "a folder, not a link");
    tree.link("home/u/job/deep", "a/b/c/../../.ssh");
    let inside = final_path(&tree.at("home/u/job/deep/id_ed25519"));
    assert_eq!(inside, Ok(found(&tree.at("home/u/job/a/.ssh"), &["id_ed25519"])), "the kernel's");
}

#[test]
fn the_missing_tail_is_read_as_a_tool_that_creates_folders_reads_it() {
    let tree = Tree::new("missing");
    tree.folder("home/u/job").folder("home/u/.ssh").folder("target").file("f.txt");
    tree.link("home/u/job/out", &tree.at("target")).link("dangling", &tree.at("none/f"));
    let climb = final_path(&tree.at("home/u/job/newdir/../../.ssh/authorized_keys"));
    assert_eq!(climb, Ok(found(&tree.at("home/u/.ssh"), &["authorized_keys"])), "the plan's");
    let dots = final_path(&tree.at("new/./deeper"));
    assert_eq!(dots, Ok(found(&tree.root(), &["new", "deeper"])), "`.` dropped");
    let undone = final_path(&tree.at("new/../other/x"));
    assert_eq!(undone, Ok(found(&tree.root(), &["other", "x"])), "a missing part");
    let resumed = final_path(&tree.at("home/u/job/new/../out/x"));
    assert_eq!(resumed, Ok(found(&tree.at("target"), &["x"])), "resumed through a link");
    let dangling = final_path(&tree.at("dangling"));
    assert_eq!(dangling, Ok(found(&tree.root(), &["none", "f"])), "a dangling link");
    let under_a_file = final_path(&tree.at("f.txt/x"));
    assert_eq!(under_a_file, Ok(found(&tree.at("f.txt"), &["x"])), "under a file");
}

#[test]
fn a_process_folder_of_proc_is_answered_unopened_and_any_other_kernel_path_refused() {
    let tree = Tree::new("proc");
    let depth = tree.0.components().count();
    tree.link("env", "/proc/self/environ").link("null", "/dev/null");
    tree.link("up", &format!("{}proc/thread-self/root", "../".repeat(depth)));
    let process = |parts: &[&str]| Ok(found("/", parts));
    assert_eq!(final_path("/proc/self/environ"), process(&["proc", "self", "environ"]));
    assert_eq!(final_path("/proc/1/root/etc"), process(&["proc", "1", "root", "etc"]));
    assert_eq!(final_path("/home/../proc/self/fd/"), process(&["proc", "self", "fd"]), "`..`");
    assert_eq!(final_path(&tree.at("env")), process(&["proc", "self", "environ"]), "a link");
    let relative = final_path(&tree.at("up/x"));
    assert_eq!(relative, process(&["proc", "thread-self", "root", "x"]), "a relative link");
    let up = "a `..` after a process's folder in /proc";
    assert_eq!(final_path("/proc/self/cwd/.."), refused(up), "a working folder's parent");
    for path in ["/proc", "/proc/mounts", "/proc/0123/x", "/sys/class", "/dev/null", "/dev"] {
        assert_eq!(final_path(path), refused("in /proc, /sys or /dev"), "{path}");
    }
    assert_eq!(final_path(&tree.at("null")), refused("in /proc, /sys or /dev"), "a link to one");
}

/// The id of the mount that holds `path`.
fn mount_id(path: &Path) -> u64 {
    rustix::fs::statx(CWD, path, AtFlags::empty(), StatxFlags::MNT_ID).unwrap().stx_mnt_id
}

/// A root whose `proc/self/mountinfo` is this machine's with the line of `tree`'s mount
/// replaced by what `rewrite` makes of its fields (none to leave it out), `extra` lines added,
/// and `proc/sys/kernel/hostname` holding `myhost`.
pub(super) fn recorded(
    tree: &Tree,
    rewrite: impl Fn(&[&str]) -> Option<Vec<u8>>,
    extra: &[u8],
) -> SysRoot {
    recorded_with(tree, mount_id(&tree.0), rewrite, extra)
}

/// As [`recorded`], with the line of the mount `id` rewritten in place of the tree's.
fn recorded_with(
    tree: &Tree,
    id: u64,
    rewrite: impl Fn(&[&str]) -> Option<Vec<u8>>,
    extra: &[u8],
) -> SysRoot {
    let id = id.to_string();
    let mut table = Vec::new();
    for line in fs::read_to_string("/proc/self/mountinfo").unwrap().lines() {
        let fields: Vec<&str> = line.split(' ').collect();
        let line = if fields[0] == id { rewrite(&fields) } else { Some(line.into()) };
        if let Some(line) = line {
            table.extend(line);
            table.push(b'\n');
        }
    }
    table.extend(extra);
    let root = tree.0.join("root");
    fs::create_dir_all(root.join("proc/self")).unwrap();
    fs::create_dir_all(root.join("proc/sys/kernel")).unwrap();
    fs::write(root.join("proc/self/mountinfo"), table).unwrap();
    fs::write(root.join("proc/sys/kernel/hostname"), "myhost\n").unwrap();
    SysRoot::at(root)
}

/// The tree's mount line rewritten with `fstype`, `source` and `options`, at its own point.
pub(super) fn as_mount(
    fstype: &str,
    source: &str,
    options: &str,
) -> impl Fn(&[&str]) -> Option<Vec<u8>> {
    let tail = format!("- {fstype} {source} {options}");
    move |fields| {
        Some(
            format!("{} {} 0:999 {} {} rw {tail}", fields[0], fields[1], fields[3], fields[4])
                .into(),
        )
    }
}

#[test]
fn a_path_on_a_users_fuse_mount_or_an_automounter_or_a_kernel_file_system_is_refused() {
    let tree = Tree::new("fuse");
    tree.folder("a").file("a/f").link("l", "a/f");
    let file = tree.at("a/f");
    let probe =
        |rewrite| LinuxPathProbe::new(recorded(&tree, rewrite, b"")).final_path(&file, SOON);
    let fuse = probe(as_mount("fuse.bindfs", "/home/u/.ssh", "rw,user_id=1000,group_id=1000"));
    assert_eq!(fuse, refused("on a FUSE mount a user made"), "bindfs");
    let portal = probe(as_mount("fuse.portal", "portal", "rw,group_id=1000"));
    assert_eq!(portal, refused("on a FUSE mount a user made"), "no user_id");
    let system = probe(as_mount("fuseblk", "/dev/sdc1", "rw,user_id=0,group_id=0"));
    assert_eq!(system, Ok(found(&file, &[])), "a FUSE mount the system made");
    let automount = probe(as_mount("autofs", "systemd-1", "rw,fd=54,direct"));
    assert_eq!(automount, refused("an automount point"), "an automounter");
    let proc = probe(as_mount("proc", "proc", "rw"));
    assert_eq!(proc, refused("on a kernel file system"), "proc mounted elsewhere");
    let through_a_link = LinuxPathProbe::new(recorded(
        &tree,
        as_mount("fuse.sshfs", "u@nas:/", "rw,user_id=1000"),
        b"",
    ))
    .final_path(&tree.at("l"), SOON);
    // Refused where the walk enters the tree's mount, `/` itself on most machines, before the
    // link is reached: the next test reaches a refused mount through a link.
    assert_eq!(through_a_link, refused("on a FUSE mount a user made"), "through a link");
}

#[test]
fn a_component_the_table_lists_as_an_automount_point_is_refused_before_it_is_opened() {
    let tree = Tree::new("automount-point");
    tree.folder("share/sub").link("l", "share");
    let point = tree.at("share");
    // A direct automount at `share`, mounted or not: the folder itself stays on the tree's
    // mount, so only the table can tell the walk, before its open crosses into it.
    let escaped = point.replace('\\', "\\134").replace(' ', "\\040");
    let parent = mount_id(&tree.0);
    let line = format!("9999 {parent} 0:998 / {escaped} rw - autofs systemd-1 rw,fd=54,direct\n");
    let kept = |fields: &[&str]| Some(fields.join(" ").into_bytes());
    let probe = LinuxPathProbe::new(recorded(&tree, kept, line.as_bytes()));
    for path in [point, tree.at("share/sub/x"), tree.at("l/sub")] {
        assert_eq!(probe.final_path(&path, SOON), refused("an automount point"), "{path}");
    }
    let names = probe.link_names(&tree.at("share/sub"), SOON);
    let automount = PlatformError::Refused { what: "path", reason: "an automount point" };
    assert_eq!(names, Err(automount), "link_names walks the same way");
    let beside = probe.final_path(&tree.at("shared"), SOON);
    assert_eq!(beside, Ok(found(&tree.root(), &["shared"])), "a name beside it is walked");
    let unlisted = LinuxPathProbe::new(recorded(&tree, kept, b""));
    let sub = tree.at("share/sub");
    assert_eq!(unlisted.final_path(&sub, SOON), Ok(found(&sub, &[])), "unlisted, it is walked");
}

/// The mounts of this machine other than the root's, outside `/proc`, `/sys` and `/dev`, whose
/// points are folders the system probe walks to as they are, with their ids and points, in
/// `mountinfo`'s order.
fn mounts_below_the_root() -> Vec<(u64, String)> {
    let flags = AtFlags::SYMLINK_NOFOLLOW | AtFlags::NO_AUTOMOUNT;
    let id_at = |path: &str| {
        rustix::fs::statx(CWD, path, flags, StatxFlags::MNT_ID | StatxFlags::TYPE).ok()
    };
    let Some(root) = id_at("/").map(|stat| stat.stx_mnt_id) else { return Vec::new() };
    let table = fs::read_to_string("/proc/self/mountinfo").unwrap();
    table
        .lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.split(' ').collect();
            let (id, point) = (fields[0].parse::<u64>().ok()?, *fields.get(4)?);
            let kernel = ["/proc", "/sys", "/dev"]
                .iter()
                .any(|folder| point == *folder || point.starts_with(&format!("{folder}/")));
            if id == root || point == "/" || kernel || point.contains('\\') {
                return None;
            }
            let stat = id_at(point)?;
            let folder = FileType::from_raw_mode(stat.stx_mode.into()) == FileType::Directory;
            let walked = final_path(point) == Ok(found(point, &[]));
            (stat.stx_mnt_id == id && folder && walked).then(|| (id, point.to_owned()))
        })
        .collect()
}

/// The first of [`mounts_below_the_root`], or `None` when this machine has none.
fn mount_below_the_root() -> Option<(u64, String)> {
    mounts_below_the_root().into_iter().next()
}

/// A symbolic link this test made outside its tree, removed when the guard drops.
struct Placed(PathBuf);

impl Placed {
    /// A link to `target` at the point of the first mount below the root that this user can
    /// write to (`/run/lock` on most machines), with that mount's id and point; `None` when
    /// there is none.
    fn on_a_mount_below_the_root(target: &str) -> Option<(Self, u64, String)> {
        mounts_below_the_root().into_iter().find_map(|(id, point)| {
            let link = Path::new(&point).join(format!("eileen-paths-{}", std::process::id()));
            let _ignored = fs::remove_file(&link);
            symlink(target, &link).ok()?;
            Some((Self(link), id, point))
        })
    }

    fn at(&self) -> String {
        self.0.to_str().unwrap().to_owned()
    }
}

impl Drop for Placed {
    fn drop(&mut self) {
        let _ignored = fs::remove_file(&self.0);
    }
}

#[test]
fn a_component_on_a_refused_mount_below_the_root_is_refused_as_the_walk_reaches_it() {
    let Some((id, point)) = mount_below_the_root() else {
        eprintln!("skipped: no mount below the root outside /proc, /sys and /dev");
        return;
    };
    let tree = Tree::new("below-root");
    tree.link("there", &point).link("under", &format!("{point}/none/x"));
    let probe = |rewrite, path: &str| {
        LinuxPathProbe::new(recorded_with(&tree, id, rewrite, b"")).final_path(path, SOON)
    };
    let under = format!("{point}/none/x");
    for (fstype, source, options, reason) in [
        (
            "fuse.bindfs",
            "/home/u/.ssh",
            "rw,user_id=1000,group_id=1000",
            "on a FUSE mount a user made",
        ),
        ("autofs", "systemd-1", "rw,fd=54,direct", "an automount point"),
        ("proc", "proc", "rw", "on a kernel file system"),
        ("nfs4", "myhost:/home", "rw,vers=4.2,addr=192.168.1.5", "a network mount of this machine"),
    ] {
        for path in [point.clone(), under.clone(), tree.at("there"), tree.at("under")] {
            let answer = probe(as_mount(fstype, source, options), &path);
            assert_eq!(answer, refused(reason), "{fstype} at {point}: {path}");
        }
    }
    let walked = probe(as_mount("ext4", "/dev/sdx1", "rw"), &tree.at("under"));
    assert_eq!(walked, Ok(found(&point, &["none", "x"])), "a local mount there is walked");
}

#[test]
fn a_link_on_a_refused_mount_below_the_root_is_refused_before_it_is_followed() {
    let tree = Tree::new("link-below-root");
    tree.file("f");
    let file = tree.at("f");
    let Some((link, id, point)) = Placed::on_a_mount_below_the_root(&file) else {
        eprintln!("skipped: no mount below the root that this user can write to");
        return;
    };
    let probe = |rewrite| {
        LinuxPathProbe::new(recorded_with(&tree, id, rewrite, b"")).final_path(&link.at(), SOON)
    };
    for (fstype, source, options, reason) in [
        (
            "fuse.bindfs",
            "/home/u/.ssh",
            "rw,user_id=1000,group_id=1000",
            "on a FUSE mount a user made",
        ),
        ("autofs", "systemd-1", "rw,fd=54,direct", "an automount point"),
        ("proc", "proc", "rw", "on a kernel file system"),
        ("nfs4", "myhost:/home", "rw,vers=4.2,addr=192.168.1.5", "a network mount of this machine"),
    ] {
        let answer = probe(as_mount(fstype, source, options));
        assert_eq!(answer, refused(reason), "{fstype} at {point}: a link to the tree's file");
    }
    let walked = probe(as_mount("ext4", "/dev/sdx1", "rw"));
    assert_eq!(walked, Ok(found(&file, &[])), "a local mount there: the link is followed");
}

#[test]
fn a_network_mount_is_walked_unless_its_source_names_this_machine() {
    let tree = Tree::new("network");
    tree.file("f");
    let file = tree.at("f");
    let probe =
        |rewrite| LinuxPathProbe::new(recorded(&tree, rewrite, b"")).final_path(&file, SOON);
    let nas = probe(as_mount("nfs4", "nas.lan:/export", "rw,vers=4.2,addr=192.168.1.10"));
    assert_eq!(nas, Ok(found(&file, &[])), "another host");
    let named = probe(as_mount("nfs4", "MyHost:/home", "rw,vers=4.2,addr=192.168.1.5"));
    assert_eq!(named, refused("a network mount of this machine"), "by its name");
    let resolved = probe(as_mount("cifs", "//files/share", "rw,addr=127.0.0.1"));
    assert_eq!(resolved, refused("a network mount of this machine"), "by its address");
    let root = recorded(&tree, as_mount("nfs4", "nas:/x", "rw,addr=192.168.1.10"), b"");
    fs::remove_file(root.path("proc/sys/kernel/hostname")).unwrap();
    let unnamed = LinuxPathProbe::new(root).final_path(&file, SOON);
    assert_eq!(unnamed, refused("this machine's name is unreadable"), "fails closed");
}

#[test]
fn a_mount_missing_from_mountinfo_or_written_in_other_than_utf8_is_refused() {
    let tree = Tree::new("unlisted");
    tree.file("f");
    let file = tree.at("f");
    let left_out = LinuxPathProbe::new(recorded(&tree, |_| None, b"")).final_path(&file, SOON);
    assert_eq!(left_out, refused("its mount is not in mountinfo"), "left out");
    let latin1 = |fields: &[&str]| {
        let mut line = format!("{} {} 0:999 / /mnt/caf", fields[0], fields[1]).into_bytes();
        line.extend(b"\xe9 rw - ext4 /dev/sdb1 rw");
        Some(line)
    };
    let unnamed = LinuxPathProbe::new(recorded(&tree, latin1, b"")).final_path(&file, SOON);
    assert_eq!(unnamed, refused("not UTF-8"), "a mount point that is not UTF-8");
}

/// The fields of the line of `tree`'s mount in this machine's `mountinfo`.
pub(super) fn mount_line(tree: &Tree) -> Vec<String> {
    let id = mount_id(&tree.0).to_string();
    let table = fs::read_to_string("/proc/self/mountinfo").unwrap();
    let line = table.lines().find(|line| line.split(' ').next() == Some(id.as_str())).unwrap();
    line.split(' ').map(str::to_owned).collect()
}

#[test]
fn link_names_gives_every_mount_of_the_device_that_holds_the_file() {
    let tree = Tree::new("names");
    tree.folder("d").file("d/f").file("hard");
    fs::hard_link(tree.0.join("hard"), tree.0.join("hard2")).unwrap();
    let fields = mount_line(&tree);
    let (root, point) = (&fields[3], fields[4].trim_end_matches('/'));
    let second = format!("99999 1 0:999 {root} /mnt/second rw - btrfs /dev/x rw\n");
    let probe =
        LinuxPathProbe::new(recorded(&tree, as_mount("btrfs", "/dev/x", "rw"), second.as_bytes()));
    for rel in ["d/f", "d"] {
        let path = tree.at(rel);
        let mut expected = vec![format!("/mnt/second{}", path.strip_prefix(point).unwrap()), path];
        expected.sort();
        let names = probe.link_names(&tree.at(rel), SOON);
        assert_eq!(names, Ok(expected), "{rel}: its own name and the second mount's");
    }
    let hard = probe.link_names(&tree.at("hard"), SOON);
    let reason = "a file with hard links, whose other names no call lists";
    assert_eq!(hard, Err(PlatformError::Refused { what: "path", reason }), "a hard link");
    let missing = probe.link_names(&tree.at("d/none"), SOON);
    assert_eq!(missing, Err(PlatformError::NotFound { what: "path" }), "a missing file");
    let process = probe.link_names("/proc/self/environ", SOON);
    let reason = "a process's folder in /proc";
    assert_eq!(process, Err(PlatformError::Refused { what: "path", reason }), "never opened");
    let mut unnamed = second.into_bytes();
    unnamed.extend(format!("99998 1 0:999 {root} /mnt/caf").as_bytes());
    unnamed.extend(b"\xe9 rw - btrfs /dev/x rw\n");
    let probe = LinuxPathProbe::new(recorded(&tree, as_mount("btrfs", "/dev/x", "rw"), &unnamed));
    let lost = probe.link_names(&tree.at("d/f"), SOON);
    let reason = "not UTF-8";
    assert_eq!(lost, Err(PlatformError::Refused { what: "path", reason }), "a name not told");
}

#[test]
fn every_name_link_names_gives_on_this_machine_reaches_the_same_file() {
    let tree = Tree::new("live-names");
    tree.folder("d").file("d/f");
    let probe = LinuxPathProbe::system();
    for rel in ["d/f", "d"] {
        let path = tree.at(rel);
        let names = probe.link_names(&path, SOON).unwrap();
        assert!(names.contains(&path), "{rel}: its own name among {names:?}");
        let file = fs::metadata(&path).unwrap();
        for name in &names {
            let other = fs::metadata(name).unwrap();
            let same = (other.dev(), other.ino()) == (file.dev(), file.ino());
            assert!(same, "{name} is another file than {path}");
        }
    }
}

#[test]
fn share_compares_the_host_with_this_machines_names() {
    let tree = Tree::new("share");
    let probe = LinuxPathProbe::new(recorded(&tree, |fields| Some(fields.join(" ").into()), b""));
    assert_eq!(probe.share("MYHOST", "c$", SOON), Ok(ShareKind::OtherShare), "its name");
    assert_eq!(probe.share("127.0.0.1", "x", SOON), Ok(ShareKind::OtherShare), "loopback");
    assert_eq!(probe.share("nas", "team", SOON), Ok(ShareKind::NotThisMachine), "another host");
    fs::remove_file(tree.0.join("root/proc/sys/kernel/hostname")).unwrap();
    let reason = "this machine's name is unreadable";
    let unnamed = probe.share("nas", "x", SOON);
    assert_eq!(unnamed, Err(PlatformError::Refused { what: "path", reason }), "fails closed");
}

#[test]
fn short_path_refuses_what_the_walk_refuses_and_is_none_for_the_rest() {
    let tree = Tree::new("short");
    tree.folder("a").file("a/f").link("null", "/dev/null").link("up", "/proc/mounts");
    let probe = LinuxPathProbe::system();
    let short = |path: &str| probe.short_path(path, SOON);
    assert_eq!(short(&tree.at("a/f")), Ok(None), "a file");
    assert_eq!(short(&tree.at("a")), Ok(None), "a folder");
    assert_eq!(short("/proc/self/environ"), Ok(None), "a process's folder, unopened");
    let kernel = Err(PlatformError::Refused { what: "path", reason: "in /proc, /sys or /dev" });
    assert_eq!(short("/dev/null"), kernel, "a device");
    assert_eq!(short(&tree.at("null")), kernel, "a link to a device");
    assert_eq!(short(&tree.at("up")), kernel, "a link into /proc");
    let fuse = recorded(&tree, as_mount("fuse.bindfs", "/home/u/.ssh", "rw,user_id=1000"), b"");
    let answer = LinuxPathProbe::new(fuse).short_path(&tree.at("a/f"), SOON);
    let reason = "on a FUSE mount a user made";
    assert_eq!(answer, Err(PlatformError::Refused { what: "path", reason }), "a user's mount");
    let relative = Err(PlatformError::Refused { what: "path", reason: "not an absolute path" });
    assert_eq!(short("a/f"), relative, "a relative path");
}

/// The trait's `short_path` is "The short (8.3) form of an existing path", so a path with a
/// missing part is `NotFound`, as `link_names` and `shortcut_target` answer it and as Windows'
/// `GetShortPathNameW` fails for it; through a link too.
#[test]
fn short_path_of_a_path_with_a_missing_part_is_not_found() {
    let tree = Tree::new("short_missing");
    tree.folder("a").file("a/f");
    tree.link("l", &tree.at("a"));
    let probe = LinuxPathProbe::system();
    let gone = Err(PlatformError::NotFound { what: "path" });
    for (rel, what) in [("a/none", "a missing file"), ("a/none/x", "a missing folder's file")] {
        assert_eq!(probe.short_path(&tree.at(rel), SOON), gone, "{what}");
    }
    assert_eq!(probe.short_path(&tree.at("a/f/x"), SOON), gone, "a part under a file");
    assert_eq!(probe.short_path(&tree.at("l/none"), SOON), gone, "through a link");
    assert_eq!(probe.short_path(&tree.at("l/f"), SOON), Ok(None), "and what is there, through it");
}

#[test]
fn a_mount_table_read_that_never_returns_passes_the_deadline() {
    let tree = Tree::new("hung");
    tree.file("f");
    let root = tree.0.join("root");
    fs::create_dir_all(root.join("proc/self")).unwrap();
    let fifo = root.join("proc/self/mountinfo");
    rustix::fs::mknodat(CWD, &fifo, FileType::Fifo, Mode::RUSR | Mode::WUSR, 0).unwrap();
    let probe = LinuxPathProbe::new(SysRoot::at(&root));
    let short = Deadline::after(Duration::from_millis(100));
    let held = probe.final_path(&tree.at("f"), short);
    assert_eq!(held, Err(PlatformError::DeadlineExceeded { call: "final_path" }), "left to it");
    let entry = probe.shortcut_target(&tree.at("f"), short);
    assert_eq!(entry, Err(PlatformError::DeadlineExceeded { call: "shortcut_target" }), "too");
    let name = probe.short_path(&tree.at("f"), short);
    assert_eq!(name, Err(PlatformError::DeadlineExceeded { call: "short_path" }), "and that");
    // A writer that closes at once lets the reads on the walks' threads end at the file's end.
    drop(fs::OpenOptions::new().write(true).open(&fifo).unwrap());
}

#[test]
fn hung_reads_keep_eight_threads_however_many_calls_and_the_probe_serves_again_once_they_end() {
    let tree = Tree::new("hung-many");
    tree.file("f")
        .folder("root/proc/sys/kernel")
        .write("root/proc/sys/kernel/hostname", "myhost\n");
    let root = tree.0.join("root");
    fs::create_dir_all(root.join("proc/self")).unwrap();
    let fifo = root.join("proc/self/mountinfo");
    rustix::fs::mknodat(CWD, &fifo, FileType::Fifo, Mode::RUSR | Mode::WUSR, 0).unwrap();
    let probe = LinuxPathProbe::new(SysRoot::at(&root));
    let short = Deadline::after(Duration::from_millis(20));
    // Eight walks hang on the mount table, each on a thread it keeps: the probe's cap.
    for _ in 0..8 {
        let held = probe.final_path(&tree.at("f"), short);
        assert_eq!(held, Err(PlatformError::DeadlineExceeded { call: "final_path" }), "left to it");
    }
    // `share` reads no mount table and answers at once given a thread, so each call here, whose
    // answer is its deadline's, started none.
    let past = Err(PlatformError::DeadlineExceeded { call: "share" });
    for _ in 0..24 {
        assert_eq!(probe.share("nas", "x", short), past, "past the cap");
    }
    drop(fs::OpenOptions::new().write(true).open(&fifo).unwrap());
    let served = probe.share("nas", "x", SOON);
    assert_eq!(served, Ok(ShareKind::NotThisMachine), "served once the hung reads end");
}

/// A desktop entry of `kind` with `line` after its `Type`.
fn desktop_entry(kind: &str, line: &str) -> String {
    format!("[Desktop Entry]\nType={kind}\nName=x\n{line}\n")
}

fn not_an_entry(reason: &'static str) -> Result<Option<String>, PlatformError> {
    Err(PlatformError::Refused { what: "desktop entry", reason })
}

fn shortcut_target(path: &str) -> Result<Option<String>, PlatformError> {
    LinuxPathProbe::system().shortcut_target(path, SOON)
}

#[test]
fn a_desktop_entry_names_its_link_or_program_as_stored_and_is_read_through_links() {
    let tree = Tree::new("entries");
    tree.write("notes.desktop", desktop_entry("Link", "URL=file:///home/u/job/my%20notes.txt"));
    tree.write("web.desktop", desktop_entry("Link", "URL=https://example.com/a?b"));
    tree.write("calc.desktop", desktop_entry("Application", r#"Exec="/opt/My Calc/calc" %U"#));
    tree.write("dbus.desktop", desktop_entry("Application", "DBusActivatable=true"));
    tree.write("menu.desktop", desktop_entry("Directory", "Icon=folder"));
    tree.link("l.desktop", "calc.desktop");
    let named = |path: &str| Ok(Some(path.to_owned()));
    let notes = shortcut_target(&tree.at("notes.desktop"));
    assert_eq!(notes, named("/home/u/job/my notes.txt"), "a file URL as its path");
    let web = shortcut_target(&tree.at("web.desktop"));
    assert_eq!(web, named("https://example.com/a?b"), "any other URL as stored");
    let calc = shortcut_target(&tree.at("calc.desktop"));
    assert_eq!(calc, named("/opt/My Calc/calc"), "the program");
    assert_eq!(shortcut_target(&tree.at("l.desktop")), calc, "through a link");
    assert_eq!(shortcut_target(&tree.at("dbus.desktop")), Ok(None), "started over D-Bus");
    assert_eq!(shortcut_target(&tree.at("menu.desktop")), Ok(None), "a menu folder");
    let gone = shortcut_target(&tree.at("gone.desktop"));
    assert_eq!(gone, Err(PlatformError::NotFound { what: "path" }), "missing");
    let reason = "not an absolute path";
    let relative = shortcut_target("x.desktop");
    assert_eq!(relative, Err(PlatformError::Refused { what: "path", reason }), "relative");
    let reason = "a process's folder in /proc";
    let process = shortcut_target("/proc/self/environ");
    assert_eq!(process, Err(PlatformError::Refused { what: "path", reason }), "never opened");
}

#[test]
fn a_file_that_is_not_a_desktop_entry_is_refused_and_one_that_could_wait_is_never_read() {
    let tree = Tree::new("not-entries");
    tree.folder("dir.desktop").write("notes.txt", "notes\n").write("latin1.desktop", b"\xe9\n");
    let fifo = tree.0.join("fifo.desktop");
    rustix::fs::mknodat(CWD, &fifo, FileType::Fifo, Mode::RUSR | Mode::WUSR, 0).unwrap();
    let max = 1 << 20;
    let mut long = desktop_entry("Directory", "").into_bytes();
    long.resize(max - 1, b'#');
    long.push(b'\n');
    tree.write("max.desktop", &long);
    long.push(b'#');
    tree.write("long.desktop", &long);
    let file = "not a regular file";
    assert_eq!(shortcut_target(&tree.at("dir.desktop")), not_an_entry(file), "a folder");
    // Opened, it would wait for a writer past the deadline and answer DeadlineExceeded.
    assert_eq!(shortcut_target(&tree.at("fifo.desktop")), not_an_entry(file), "a FIFO");
    let null = shortcut_target("/dev/null");
    let reason = "in /proc, /sys or /dev";
    assert_eq!(null, Err(PlatformError::Refused { what: "path", reason }), "a device, unopened");
    let text = shortcut_target(&tree.at("notes.txt"));
    assert_eq!(text, not_an_entry("not a desktop entry"), "plain text");
    assert_eq!(shortcut_target(&tree.at("latin1.desktop")), not_an_entry("not UTF-8"));
    assert_eq!(shortcut_target(&tree.at("max.desktop")), Ok(None), "1 MiB is read");
    let over = shortcut_target(&tree.at("long.desktop"));
    assert_eq!(over, not_an_entry("longer than 1 MiB"), "one byte more is not");
}

#[test]
fn a_desktop_entry_on_a_refused_mount_is_refused_unread() {
    let tree = Tree::new("entry-mount");
    tree.write("calc.desktop", desktop_entry("Application", "Exec=/usr/bin/calc"));
    let path = tree.at("calc.desktop");
    let probe =
        |rewrite| LinuxPathProbe::new(recorded(&tree, rewrite, b"")).shortcut_target(&path, SOON);
    let fuse = probe(as_mount("fuse.bindfs", "/home/u/.ssh", "rw,user_id=1000"));
    let reason = "on a FUSE mount a user made";
    assert_eq!(fuse, Err(PlatformError::Refused { what: "path", reason }), "bindfs");
    let local = probe(as_mount("ext4", "/dev/sdb1", "rw"));
    assert_eq!(local, Ok(Some("/usr/bin/calc".to_owned())), "a local mount is read");
}
