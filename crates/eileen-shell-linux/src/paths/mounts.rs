//! What a component's mount says about the walk, from its line in `/proc/self/mountinfo`: a
//! user's FUSE mount, an automounter's, a kernel file system mounted anywhere and a network
//! mount of this machine are refused; every other mount is walked. And a file's names across
//! the mounts of its file system, for `link_names`.
//!
//! # Traps
//!
//! - A btrfs subvolume's root (`/@home`) and a bind mount's (`/srv/home`) are no sign of a
//!   second name, and the shortest mount point is no better name than another: every mount of
//!   the same device whose root holds the file gives it a name (docs/LINUX.md section 5).
//! - A network mount's source is the user's text: a host is compared as text with no lookup,
//!   and the address the kernel resolved (`addr=` in the super options) is compared too.

use std::net::IpAddr;

use crate::disk::Mount;

/// File systems whose names reach processes, kernel objects and devices, wherever mounted.
const KERNEL: [&str; 4] = ["proc", "sysfs", "devtmpfs", "devpts"];

/// Network file systems, as the kernel names them: each access reaches the host the source
/// names, except Gluster's, whose source names only the first server it may fetch its volume
/// file from, while files reach the hosts of the volume's bricks, which no mount line names: a
/// volume with a brick on this machine, mounted by another server's name, is walked. Gluster's
/// client mounts as `fuse.glusterfs`, and davfs2 as plain `fuse` ([`network_authority`]):
/// `glusterfs` and `davfs`, the names `mount -t` takes, never appear.
const NETWORK: [&str; 8] =
    ["nfs", "nfs4", "cifs", "smb3", "smbfs", "ceph", "fuse.glusterfs", "fuse.sshfs"];

/// The names of the loopback address in Ubuntu's `/etc/hosts`, besides `localhost`.
const LOOPBACK_NAMES: [&str; 3] = ["localhost", "ip6-localhost", "ip6-loopback"];

pub(super) const KERNEL_FILE_SYSTEM: &str = "on a kernel file system";
pub(super) const AUTOMOUNT: &str = "an automount point";
pub(super) const USER_FUSE: &str = "on a FUSE mount a user made";
pub(super) const THIS_MACHINE: &str = "a network mount of this machine";
pub(super) const NO_OWN_NAME: &str = "this machine's name is unreadable";

/// Why a component on `mount` is refused, or `None` when the walk goes on through it.
/// `own_name` gives this machine's name, read only for a network mount.
pub(super) fn refusal(
    mount: &Mount,
    own_name: impl FnOnce() -> Option<String>,
) -> Option<&'static str> {
    let fstype = mount.fstype.as_str();
    if KERNEL.contains(&fstype) {
        return Some(KERNEL_FILE_SYSTEM);
    }
    if fstype == "autofs" {
        return Some(AUTOMOUNT);
    }
    let fuse = fstype == "fuse" || fstype == "fuseblk" || fstype.starts_with("fuse.");
    // `fusermount3` sets `user_id` to its caller's id, so only 0 says the system made it.
    if fuse && option(&mount.options, "user_id").next() != Some("0") {
        return Some(USER_FUSE);
    }
    if let Some(authority) = network_authority(fstype, &mount.source) {
        let Some(own) = own_name() else { return Some(NO_OWN_NAME) };
        let mut hosts = hosts(authority).chain(option(&mount.options, "addr"));
        if hosts.any(|host| names_this_machine(host, &own)) {
            return Some(THIS_MACHINE);
        }
    }
    None
}

/// The part of a network mount's source that names its hosts, or `None` for a mount that is
/// not one: the source of a file system of `NETWORK`; a FUSE mount's source that holds a URL,
/// as curlftpfs's `curlftpfs#ftp://host/` does; and a plain `fuse` mount's, which is davfs2's
/// URL with its scheme optional (mount.davfs(8)), unless it is a path, as `/dev/fuse` is. So a
/// plain `fuse` mount root made whose source is a name, not a path, counts as davfs2's, and is
/// refused when the part before its first `/` names this machine, even where it reaches no
/// network.
fn network_authority<'s>(fstype: &str, source: &'s str) -> Option<&'s str> {
    if NETWORK.contains(&fstype) {
        return Some(source_authority(source));
    }
    let url = match source.split_once("://") {
        Some((_, rest)) if fstype == "fuse" || fstype.starts_with("fuse.") => rest,
        None if fstype == "fuse" && !source.starts_with('/') => source,
        _ => return None,
    };
    url.split('/').next()
}

/// Whether `host` names this machine, whose name is `own`, compared as text with no lookup:
/// a loopback or unspecified address, `localhost` and its kin, a first label equal to `own`'s
/// (`myhost.lan` for `myhost`), or a number `IpAddr` does not read (`127.1`, `0x7f000001`),
/// which `inet_aton` can still read as a loopback address.
pub(super) fn names_this_machine(host: &str, own: &str) -> bool {
    let host = host.strip_prefix('[').and_then(|bare| bare.strip_suffix(']')).unwrap_or(host);
    if let Ok(address) = host.parse::<IpAddr>() {
        return address.to_canonical().is_loopback() || address.is_unspecified();
    }
    let first = |name: &str| name.split('.').next().unwrap_or_default().to_ascii_lowercase();
    let label = first(host);
    let numeric = host.starts_with(|c: char| c.is_ascii_digit())
        && host.chars().all(|c| c.is_ascii_hexdigit() || matches!(c, 'x' | 'X' | '.'));
    numeric
        || LOOPBACK_NAMES.contains(&label.as_str())
        || (!label.is_empty() && label == first(own))
}

/// The values of `key` in comma-separated super options.
fn option<'o>(options: &'o str, key: &'o str) -> impl Iterator<Item = &'o str> {
    options.split(',').filter_map(move |option| option.strip_prefix(key)?.strip_prefix('='))
}

/// The part of a network mount's source that names its hosts: `//host/share` (cifs),
/// `https://host/dav`, `host:/export` and `[::1]:/export` (nfs), `user@host:path` (sshfs),
/// `host:volume` (Gluster) and `h1:6789,h2:/` (ceph).
fn source_authority(source: &str) -> &str {
    let authority = if let Some(rest) = source.strip_prefix("//") {
        rest.split('/').next()
    } else if let Some((_, rest)) = source.split_once("://") {
        rest.split('/').next()
    } else if let Some((hosts, _)) = source.rsplit_once(":/") {
        Some(hosts)
    } else {
        source.split_once(':').map(|(host, _)| host)
    };
    authority.unwrap_or_default()
}

/// The hosts `authority` names, each without its user or port: `h1:6789,h2`, `user@host`,
/// `[::1]:8080`.
fn hosts(authority: &str) -> impl Iterator<Item = &str> {
    authority.split(',').filter_map(|host| {
        let host = host.rsplit_once('@').map_or(host, |(_, host)| host);
        let host = match host.strip_prefix('[') {
            Some(bracketed) => bracketed.split(']').next().unwrap_or_default(),
            None => match host.split_once(':') {
                Some((name, port)) if !port.contains(':') => name,
                _ => host,
            },
        };
        (!host.is_empty()).then_some(host)
    })
}

/// Every name of the file whose final path is `path`, on `mount`, across `mounts`: under each
/// mount of the same device whose root holds it, sorted. `None` when `path` is not under its
/// own mount's point, which a final path always is.
pub(super) fn names(mounts: &[Mount], mount: &Mount, path: &str) -> Option<Vec<String>> {
    let in_file_system = join(&mount.root, below(path, &mount.point)?);
    let mut names: Vec<String> = mounts
        .iter()
        .filter(|other| other.device == mount.device)
        .filter_map(|other| Some(join(&other.point, below(&in_file_system, &other.root)?)))
        .collect();
    names.sort();
    names.dedup();
    Some(names)
}

/// What is left of `path` below the folder `folder`, without a leading slash; `None` when
/// `path` is not `folder` or under it, compared by components.
fn below<'p>(path: &'p str, folder: &str) -> Option<&'p str> {
    let rest = path.strip_prefix(folder.trim_end_matches('/'))?;
    if rest.is_empty() { Some(rest) } else { rest.strip_prefix('/') }
}

/// `rest` under the folder `folder`.
fn join(folder: &str, rest: &str) -> String {
    let folder = folder.trim_end_matches('/');
    match (folder, rest) {
        ("", "") => "/".to_owned(),
        (_, "") => folder.to_owned(),
        _ => format!("{folder}/{rest}"),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        AUTOMOUNT, KERNEL_FILE_SYSTEM, NO_OWN_NAME, THIS_MACHINE, USER_FUSE, names,
        names_this_machine, refusal,
    };
    use crate::disk::{Mount, parse_mountinfo};

    /// A recorded `mountinfo`, an Ubuntu desktop on btrfs with a read-only second mount of a
    /// home folder added: the mounts of each kind the walk meets.
    const MOUNTINFO: &str = "\
24 1 0:26 /@ / rw,relatime shared:1 - btrfs /dev/nvme0n1p3 rw,ssd,space_cache=v2,subvol=/@
25 24 0:26 /@home /home rw,relatime shared:2 - btrfs /dev/nvme0n1p3 rw,ssd,subvol=/@home
26 24 0:26 / /mnt/top rw,relatime shared:3 - btrfs /dev/nvme0n1p3 rw,ssd,subvolid=5
27 24 0:22 / /proc rw,nosuid shared:12 - proc proc rw
28 24 0:21 / /sys rw,nosuid shared:7 - sysfs sysfs rw
29 24 0:5 / /dev rw,nosuid shared:8 - devtmpfs udev rw,size=8040000k,mode=755
30 25 0:22 / /home/u/job/p rw,relatime shared:12 - proc proc rw
41 25 0:51 / /home/u/job/m rw,nosuid,nodev - fuse.bindfs /home/u/.ssh rw,user_id=1000,group_id=1000
42 25 0:52 / /run/user/1000/doc rw,nosuid,nodev - fuse.portal portal rw,user_id=1000,group_id=1000
43 24 8:33 / /media/u/WIN rw,nosuid,nodev - fuseblk /dev/sdc1 rw,user_id=0,group_id=0,allow_other
44 24 0:53 / /mnt/legacy rw - fuse sshfs#u@nas: rw,group_id=1000
45 24 0:54 / /mnt/data rw,relatime - autofs systemd-1 rw,fd=54,pgrp=1,timeout=0,direct
46 24 0:55 / /mnt/nas rw,relatime - nfs4 nas.lan:/export rw,vers=4.2,addr=192.168.1.10
47 24 0:56 / /mnt/self rw,relatime - nfs4 myhost:/home rw,vers=4.2,addr=127.0.1.1
48 24 0:57 / /mnt/share rw,relatime - cifs //127.0.0.1/share rw,vers=3.1.1,addr=127.0.0.1
49 24 0:58 / /mnt/alias rw,relatime - nfs4 files:/home rw,vers=4.2,addr=127.0.0.1
50 24 0:59 / /mnt/ceph rw - ceph 10.0.0.1:6789,10.0.0.2:6789:/ rw,name=u
51 24 0:26 /@home/u /mnt/wslg/u ro,relatime - btrfs /dev/nvme0n1p3 ro,ssd,subvol=/@home
52 24 0:60 / /home/u/remote rw - fuse.sshfs u@localhost:/srv rw,user_id=0,group_id=0
53 24 0:61 / /mnt/gv0 rw,relatime - fuse.glusterfs localhost:/gv0 rw,user_id=0,group_id=0
54 24 0:62 / /mnt/gv1 rw,relatime - fuse.glusterfs gluster1.lan:gv1 rw,user_id=0,group_id=0
55 24 0:63 / /mnt/dav rw,nosuid,nodev - fuse http://localhost/dav rw,user_id=0,group_id=0
56 24 0:64 / /mnt/dav2 rw,nosuid,nodev - fuse myhost/dav rw,user_id=0,group_id=0
57 24 0:65 / /mnt/cloud rw,nosuid,nodev - fuse https://files.lan:8443/dav rw,user_id=0,group_id=0
58 24 0:66 / /mnt/ftp rw - fuse.curlftpfs curlftpfs#ftp://127.0.0.1/ rw,user_id=0,group_id=0
59 24 0:67 / /mnt/plain rw,nosuid,nodev - fuse /dev/fuse rw,user_id=0,group_id=0
";

    fn mount(id: u64) -> Mount {
        parse_mountinfo(MOUNTINFO).into_iter().find(|mount| mount.id == id).unwrap()
    }

    fn refused(id: u64) -> Option<&'static str> {
        refusal(&mount(id), || Some("myhost".to_owned()))
    }

    #[test]
    fn local_mounts_and_btrfs_subvolumes_are_walked() {
        assert_eq!(refused(24), None, "the root, a subvolume whose root is /@");
        assert_eq!(refused(25), None, "/home, another subvolume");
        assert_eq!(refused(26), None, "the top-level subvolume");
        assert_eq!(refused(51), None, "a read-only second mount of a subvolume's folder");
    }

    #[test]
    fn kernel_file_systems_are_refused_wherever_they_are_mounted() {
        for id in [27, 28, 29] {
            assert_eq!(refused(id), Some(KERNEL_FILE_SYSTEM), "mount {id}");
        }
        assert_eq!(refused(30), Some(KERNEL_FILE_SYSTEM), "a proc mount in a job folder");
    }

    #[test]
    fn a_fuse_mount_a_user_made_is_refused_and_one_the_system_made_is_walked() {
        assert_eq!(refused(41), Some(USER_FUSE), "bindfs of another folder, user_id=1000");
        assert_eq!(refused(42), Some(USER_FUSE), "the document portal");
        assert_eq!(refused(44), Some(USER_FUSE), "plain fuse with no user_id at all");
        assert_eq!(refused(43), None, "fuseblk that udisks mounted, user_id=0");
    }

    #[test]
    fn an_automounter_is_refused() {
        assert_eq!(refused(45), Some(AUTOMOUNT), "a systemd automount point");
    }

    #[test]
    fn a_network_mount_is_refused_only_where_it_names_this_machine() {
        assert_eq!(refused(46), None, "another host, read within the deadline");
        assert_eq!(refused(50), None, "ceph monitors on other hosts");
        assert_eq!(refused(47), Some(THIS_MACHINE), "this machine by its name");
        assert_eq!(refused(48), Some(THIS_MACHINE), "cifs at a loopback address");
        assert_eq!(refused(49), Some(THIS_MACHINE), "a name the kernel resolved to loopback");
        assert_eq!(refused(52), Some(THIS_MACHINE), "sshfs the system mounted, of localhost");
        let unknown = refusal(&mount(46), || None);
        assert_eq!(unknown, Some(NO_OWN_NAME), "fails closed without this machine's name");
    }

    #[test]
    fn a_fuse_network_mount_the_system_made_is_refused_where_it_names_this_machine() {
        assert_eq!(refused(53), Some(THIS_MACHINE), "GlusterFS of localhost, as fuse.glusterfs");
        assert_eq!(refused(55), Some(THIS_MACHINE), "davfs2, plain fuse with its URL as source");
        assert_eq!(refused(56), Some(THIS_MACHINE), "davfs2 with no scheme, as it allows");
        assert_eq!(refused(58), Some(THIS_MACHINE), "another FUSE source that is a URL");
        assert_eq!(refused(54), None, "GlusterFS of another host");
        assert_eq!(refused(57), None, "davfs2 of another host, with a port");
        assert_eq!(refused(59), None, "plain fuse whose source is a path names no host");
        let unknown = refusal(&mount(55), || None);
        assert_eq!(unknown, Some(NO_OWN_NAME), "fails closed without this machine's name");
        assert_eq!(refusal(&mount(59), || None), None, "and reads no name where none is due");
    }

    #[test]
    fn hosts_name_this_machine_by_text_alone() {
        for host in [
            "localhost",
            "LOCALHOST.localdomain",
            "ip6-localhost",
            "127.0.0.1",
            "127.0.1.1",
            "::1",
            "[::1]",
            "::ffff:127.0.0.1",
            "0.0.0.0",
            "127.1",
            "0x7f000001",
            "myhost",
            "MyHost.lan",
        ] {
            assert!(names_this_machine(host, "myhost"), "{host}");
        }
        for host in ["nas", "192.168.1.10", "fe80::1", "myhost-2", "files", ""] {
            assert!(!names_this_machine(host, "myhost"), "{host}");
        }
        assert!(names_this_machine("myhost", "MYHOST.example.com"), "a fully qualified own name");
    }

    #[test]
    fn a_file_has_a_name_under_every_mount_of_its_device_that_holds_it() {
        let mounts = parse_mountinfo(MOUNTINFO);
        let key = "/home/u/.ssh/id_ed25519";
        assert_eq!(
            names(&mounts, &mount(25), key),
            Some(vec![
                "/home/u/.ssh/id_ed25519".to_owned(),
                "/mnt/top/@home/u/.ssh/id_ed25519".to_owned(),
                "/mnt/wslg/u/.ssh/id_ed25519".to_owned(),
            ]),
            "its subvolume, the top-level subvolume and a mount of a folder above it"
        );
        let etc = names(&mounts, &mount(24), "/etc/passwd");
        assert_eq!(
            etc,
            Some(vec!["/etc/passwd".to_owned(), "/mnt/top/@/etc/passwd".to_owned()]),
            "subvolumes whose roots do not nest give no name to each other"
        );
        let folder = names(&mounts, &mount(51), "/mnt/wslg/u");
        assert_eq!(
            folder,
            Some(vec![
                "/home/u".to_owned(),
                "/mnt/top/@home/u".to_owned(),
                "/mnt/wslg/u".to_owned()
            ]),
            "a folder, reached through the second mount"
        );
        assert_eq!(names(&mounts, &mount(46), "/mnt/nas/x"), Some(vec!["/mnt/nas/x".to_owned()]));
        assert_eq!(names(&mounts, &mount(25), "/srv/x"), None, "a path not under its mount");
        let mount_point = names(&mounts, &mount(24), "/");
        assert_eq!(mount_point, Some(vec!["/".to_owned(), "/mnt/top/@".to_owned()]), "the root");
    }

    #[test]
    fn a_bind_mount_of_a_folder_names_files_under_it_and_not_beside_it() {
        let text = "\
1 0 8:1 / / rw - ext4 /dev/sda1 rw
2 1 8:1 /srv/home /home rw - ext4 /dev/sda1 rw
3 1 8:1 /srv/home2 /home2 rw - ext4 /dev/sda1 rw
";
        let mounts = parse_mountinfo(text);
        let home = mounts.iter().find(|mount| mount.id == 2).unwrap();
        let found = names(&mounts, home, "/home/u/.ssh/id_ed25519");
        let expected = ["/home/u/.ssh/id_ed25519", "/srv/home/u/.ssh/id_ed25519"];
        assert_eq!(found, Some(expected.map(str::to_owned).to_vec()), "under /home's root");
        let home2 = mounts.iter().find(|mount| mount.id == 3).unwrap();
        let found = names(&mounts, home2, "/home2/u/x");
        let expected = ["/home2/u/x", "/srv/home2/u/x"];
        assert_eq!(found, Some(expected.map(str::to_owned).to_vec()), "not under /srv/home");
    }
}
