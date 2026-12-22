//! `LinuxRecent::watch` over a list in a scratch home folder that each test changes as GTK and
//! KIO do, with real inotify watches. Nothing waits for time to pass: each test makes a change
//! and waits for the report it causes, and shows that a change reported nothing by making a
//! later change whose report must come next, since the watch reads its events in order. The
//! waits are bounded only so that a broken watch fails rather than hangs.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::Duration;

use eileen_apps_linux::{LinuxRecent, RecentlyUsed};
use eileen_platform::{RecentItem, RecentSources, Subscription};
use tokio::time::Instant;

use crate::open::Scratch;

/// How long a test waits for a report that a working watch sends at once.
const WAIT: Duration = Duration::from_secs(20);

/// The root the tests watch.
const DOCUMENTS: &str = "/home/sam/Documents";

/// A bookmark file that holds each `(path, time)` of `files`, opened by one app, as `GLib`
/// writes it.
fn xbel(files: &[(&str, &str)]) -> String {
    let mut file = String::from(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<xbel version="1.0" xmlns:bookmark="http://www.freedesktop.org/standards/desktop-bookmarks">
"#,
    );
    for (path, at) in files {
        write!(
            file,
            r#"<bookmark href="file://{path}" added="{at}" modified="{at}" visited="{at}">
  <info><metadata owner="http://freedesktop.org"><bookmark:applications>
    <bookmark:application name="Text Editor" exec="gnome-text-editor %u" modified="{at}" count="1"/>
  </bookmark:applications></metadata></info>
</bookmark>
"#
        )
        .unwrap();
    }
    file.push_str("</xbel>\n");
    file
}

/// Replaces the list in `folder` with one that holds `files`, as `GLib` and KIO do: written to
/// a file beside it, then renamed over it.
fn replace(folder: &Path, files: &[(&str, &str)]) {
    let beside = folder.join("recently-used.xbel.7GQ4X2");
    fs::write(&beside, xbel(files)).unwrap();
    fs::rename(beside, folder.join("recently-used.xbel")).unwrap();
}

/// A scratch home folder whose list is `.local/share/recently-used.xbel`.
struct Home(Scratch);

impl Home {
    /// A home folder with an empty `.local/share`.
    fn new() -> Self {
        let home = Self(Scratch::new());
        fs::create_dir_all(home.share()).unwrap();
        home
    }

    /// A home folder with no `.local` at all.
    fn bare() -> Self {
        Self(Scratch::new())
    }

    /// The list's folder.
    fn share(&self) -> PathBuf {
        self.0.path().join(".local/share")
    }

    /// The recent files of this home's list.
    fn recent(&self) -> LinuxRecent {
        LinuxRecent::new(RecentlyUsed::at(self.share().join("recently-used.xbel")))
    }

    /// A watch of this home's list under [`DOCUMENTS`], and the paths it reports, in order.
    fn watch(&self) -> (Subscription, Receiver<String>) {
        self.watch_under(&[DOCUMENTS])
    }

    /// A watch of this home's list under `roots`, and the paths it reports, in order.
    fn watch_under(&self, roots: &[&str]) -> (Subscription, Receiver<String>) {
        let (seen, reports) = mpsc::sync_channel(64);
        let sink = Box::new(move |item: RecentItem| seen.send(item.path.get().clone()).unwrap());
        let roots: Vec<String> = roots.iter().map(|root| (*root).to_owned()).collect();
        (self.recent().watch(&roots, sink).unwrap(), reports)
    }
}

/// The next path reported.
fn next(reports: &Receiver<String>) -> String {
    reports.recv_timeout(WAIT).expect("a report")
}

#[test]
fn each_file_the_list_gains_under_the_roots_is_reported_once_from_the_list_as_it_starts() {
    let home = Home::new();
    let share = home.share();
    let old = ("/home/sam/Documents/old.txt", "2026-12-01T10:00:00Z");
    replace(&share, &[old, ("/home/sam/Downloads/x.zip", "2026-12-01T10:00:00Z")]);
    // The empty root holds nothing, though its components, none, start every path's, and a
    // relative one names no folder.
    let (_watch, reports) = home.watch_under(&[DOCUMENTS, "", "sam/Downloads"]);
    // Each file but b.txt is older, so a root that held one would report it first.
    replace(
        &share,
        &[
            old,
            ("/home/sam/Downloads/y.zip", "2026-12-02T07:00:00Z"),
            ("/home/sam/Documents2/c.txt", "2026-12-02T08:00:00Z"),
            ("/home/sam/Documents/../.ssh/id_ed25519", "2026-12-02T09:00:00Z"),
            ("/home/sam/Documents/b.txt", "2026-12-02T10:00:00Z"),
        ],
    );
    assert_eq!(
        next(&reports),
        "/home/sam/Documents/b.txt",
        "the new file under the root, not the list as the watch started, nor files beside the \
         root, nor a folder whose name only starts with the root's, nor a path whose `..` \
         leaves the root"
    );
    let b = ("/home/sam/Documents/b.txt", "2026-12-02T10:00:00Z");
    replace(&share, &[old, b, ("/home/sam/Documents/d.txt", "2026-12-03T10:00:00Z")]);
    assert_eq!(next(&reports), "/home/sam/Documents/d.txt", "b.txt, unchanged, is not again");
    replace(&share, &[("/home/sam/Documents/old.txt", "2026-12-04T10:00:00Z"), b]);
    assert_eq!(next(&reports), "/home/sam/Documents/old.txt", "opened again, at a newer time");
    // Written in place, as an editor that does not rename would.
    let in_place = xbel(&[b, ("/home/sam/Documents/e.txt", "2026-12-05T10:00:00Z")]);
    fs::write(share.join("recently-used.xbel"), in_place).unwrap();
    assert_eq!(next(&reports), "/home/sam/Documents/e.txt", "the list written in place");
    replace(
        &share,
        &[
            ("/home/sam/Documents/g.txt", "2026-12-07T10:00:00Z"),
            ("/home/sam/Documents/f.txt", "2026-12-06T10:00:00Z"),
        ],
    );
    let both = [next(&reports), next(&reports)];
    assert_eq!(both, ["/home/sam/Documents/f.txt", "/home/sam/Documents/g.txt"], "oldest first");
}

#[test]
fn a_path_through_a_symbolic_link_under_a_root_is_reported_as_written() {
    let home = Home::new();
    let share = home.share();
    let documents = home.0.path().join("Documents");
    let ssh = home.0.path().join(".ssh");
    fs::create_dir_all(&documents).unwrap();
    fs::create_dir_all(&ssh).unwrap();
    fs::write(ssh.join("id_ed25519"), "key").unwrap();
    std::os::unix::fs::symlink(&ssh, documents.join("link")).unwrap();
    let root = documents.to_str().unwrap().to_owned();
    let (_watch, reports) = home.watch_under(&[root.as_str()]);
    let through = format!("{root}/link/id_ed25519");
    replace(&share, &[(through.as_str(), "2026-12-02T10:00:00Z")]);
    assert_eq!(next(&reports), through, "the path as the list writes it, not resolved on disk");
    assert_eq!(
        documents.join("link/id_ed25519").canonicalize().unwrap(),
        ssh.join("id_ed25519"),
        "the file it names is outside the root, a limit the module doc records"
    );
}

#[test]
fn a_folder_that_vanishes_or_is_replaced_is_watched_again_and_reports_only_what_changed() {
    let home = Home::new();
    let share = home.share();
    let old = ("/home/sam/Documents/old.txt", "2026-12-01T10:00:00Z");
    replace(&share, &[old]);
    let (watch, reports) = home.watch();
    // Moved away, which a watch on it would follow, and replaced by a folder renamed into place.
    fs::rename(&share, home.0.path().join(".local/share.old")).unwrap();
    let new = home.0.path().join(".local/share.new");
    fs::create_dir_all(&new).unwrap();
    replace(&new, &[old, ("/home/sam/Documents/n1.txt", "2026-12-02T10:00:00Z")]);
    fs::rename(&new, &share).unwrap();
    assert_eq!(next(&reports), "/home/sam/Documents/n1.txt", "the replacement's list is read");
    replace(&share, &[old, ("/home/sam/Documents/n2.txt", "2026-12-03T10:00:00Z")]);
    assert_eq!(next(&reports), "/home/sam/Documents/n2.txt", "and its folder is watched");
    // Removed, then made again.
    fs::remove_dir_all(&share).unwrap();
    fs::create_dir_all(&share).unwrap();
    replace(&share, &[old, ("/home/sam/Documents/v.txt", "2026-12-04T10:00:00Z")]);
    assert_eq!(
        next(&reports),
        "/home/sam/Documents/v.txt",
        "once, and nothing that the list held before the folder vanished"
    );
    replace(&share, &[old, ("/home/sam/Documents/w.txt", "2026-12-05T10:00:00Z")]);
    assert_eq!(next(&reports), "/home/sam/Documents/w.txt", "the new folder is watched");
    until_the_watch_waits_for_events();
    drop(watch);
    assert_eq!(
        reports.recv_timeout(WAIT),
        Err(RecvTimeoutError::Disconnected),
        "the thread ended, dropping the sink, though its watches changed"
    );
}

#[test]
fn a_folder_above_that_is_moved_away_is_followed_no_further() {
    let home = Home::new();
    let share = home.share();
    let old = ("/home/sam/Documents/old.txt", "2026-12-01T10:00:00Z");
    replace(&share, &[old]);
    let (_watch, reports) = home.watch();
    // The watches on `.local` and on `share` move with them.
    fs::rename(home.0.path().join(".local"), home.0.path().join(".local.old")).unwrap();
    fs::create_dir_all(&share).unwrap();
    replace(&share, &[old, ("/home/sam/Documents/x.txt", "2026-12-02T10:00:00Z")]);
    assert_eq!(next(&reports), "/home/sam/Documents/x.txt", "the new folders are found");
    replace(&share, &[old, ("/home/sam/Documents/y.txt", "2026-12-03T10:00:00Z")]);
    assert_eq!(next(&reports), "/home/sam/Documents/y.txt", "and the new list's folder watched");
}

#[test]
fn a_list_whose_folders_are_not_made_yet_is_watched_from_the_nearest_folder_above() {
    let home = Home::bare();
    let (_watch, reports) = home.watch();
    fs::create_dir_all(home.0.path().join(".local")).unwrap();
    fs::create_dir_all(home.share()).unwrap();
    replace(&home.share(), &[("/home/sam/Documents/first.txt", "2026-12-01T10:00:00Z")]);
    assert_eq!(next(&reports), "/home/sam/Documents/first.txt", "the first list GTK writes");
}

/// Writes a list that is not a bookmark file, one cut inside an element, in `home`, and shows
/// that it cannot be read.
fn break_the_list(home: &Home) {
    let whole = xbel(&[("/home/sam/Documents/old.txt", "2026-12-01T10:00:00Z")]);
    let cut = whole.split("</info>").next().unwrap();
    fs::write(home.share().join("recently-used.xbel"), cut).unwrap();
    assert!(home.recent().recent(1).is_err(), "a list cut short is not a bookmark file");
}

#[test]
fn a_list_that_cannot_be_read_as_the_watch_starts_is_known_once_it_can_be() {
    let home = Home::new();
    let share = home.share();
    break_the_list(&home);
    let (_watch, reports) = home.watch();
    let old = [
        ("/home/sam/Documents/old.txt", "2026-12-01T10:00:00Z"),
        ("/home/sam/Documents/older.txt", "2026-11-30T10:00:00Z"),
    ];
    replace(&share, &old);
    // Until that list is read, the next one would be the first the watch can read.
    until_the_watch_waits_for_events();
    replace(&share, &[old[0], old[1], ("/home/sam/Documents/new.txt", "2026-12-02T10:00:00Z")]);
    assert_eq!(
        next(&reports),
        "/home/sam/Documents/new.txt",
        "the file added since, not the two the first list that could be read held"
    );
}

#[test]
fn an_empty_list_after_one_that_cannot_be_read_reports_the_first_file_added_to_it() {
    let home = Home::new();
    let share = home.share();
    break_the_list(&home);
    let (_watch, reports) = home.watch();
    replace(&share, &[]);
    until_the_watch_waits_for_events();
    replace(&share, &[("/home/sam/Documents/first.txt", "2026-12-01T10:00:00Z")]);
    assert_eq!(next(&reports), "/home/sam/Documents/first.txt", "the list was known to be empty");
}

#[test]
fn a_list_that_cannot_be_read_after_one_that_could_changes_nothing() {
    let home = Home::new();
    let share = home.share();
    let old = ("/home/sam/Documents/old.txt", "2026-12-01T10:00:00Z");
    replace(&share, &[old]);
    let (_watch, reports) = home.watch();
    break_the_list(&home);
    // Until the broken list is read, the next one may replace it unseen.
    until_the_watch_waits_for_events();
    replace(&share, &[old, ("/home/sam/Documents/new.txt", "2026-12-02T10:00:00Z")]);
    assert_eq!(
        next(&reports),
        "/home/sam/Documents/new.txt",
        "the file added since the last list that could be read"
    );
}

#[test]
fn a_list_missing_as_the_watch_starts_reports_its_first_file() {
    let home = Home::new();
    let (_watch, reports) = home.watch();
    replace(&home.share(), &[("/home/sam/Documents/first.txt", "2026-12-01T10:00:00Z")]);
    assert_eq!(next(&reports), "/home/sam/Documents/first.txt", "a missing list holds nothing");
}

#[test]
fn a_list_empty_as_the_watch_starts_reports_its_first_file() {
    let home = Home::new();
    let share = home.share();
    replace(&share, &[]);
    let (_watch, reports) = home.watch();
    replace(&share, &[("/home/sam/Documents/first.txt", "2026-12-01T10:00:00Z")]);
    assert_eq!(next(&reports), "/home/sam/Documents/first.txt", "an empty list holds nothing");
}

/// Waits until the watch's thread sleeps, which outside its sink it does only in its read of the
/// inotify descriptor, and fails past [`WAIT`], as a thread that has ended or never reaches its
/// read would leave it. Each test runs in a process of its own, so the thread is the only one of
/// its name.
fn until_the_watch_waits_for_events() {
    let deadline = Instant::now() + WAIT;
    loop {
        assert!(Instant::now() < deadline, "the watch's thread never waited for events");
        for task in fs::read_dir("/proc/self/task").unwrap() {
            let task = task.unwrap().path();
            let named = fs::read_to_string(task.join("comm"))
                .is_ok_and(|name| name.trim_end() == "eileen-recent");
            let stat = fs::read_to_string(task.join("stat")).unwrap_or_default();
            // The state follows the name, which is in parentheses.
            let state = stat.rsplit_once(") ").map(|(_, rest)| rest.chars().next());
            if named && state == Some(Some('S')) {
                return;
            }
        }
        std::thread::yield_now();
    }
}

#[test]
fn dropping_the_subscription_ends_the_thread_that_waits_for_events() {
    let home = Home::new();
    let (watch, reports) = home.watch();
    until_the_watch_waits_for_events();
    drop(watch);
    assert_eq!(
        reports.recv_timeout(WAIT),
        Err(RecvTimeoutError::Disconnected),
        "the thread ended, dropping the sink, with no event of the list's to wake it"
    );
}

/// The most events the kernel queues for one inotify descriptor.
fn queue_limit() -> usize {
    fs::read_to_string("/proc/sys/fs/inotify/max_queued_events").unwrap().trim().parse().unwrap()
}

#[test]
fn an_overflowed_queue_reads_the_list_again() {
    let limit = queue_limit();
    if limit > 1 << 17 {
        eprintln!("skipped: the kernel queues {limit} events, too many to fill quickly");
        return;
    }
    let home = Home::new();
    let share = home.share();
    let (seen, reports) = mpsc::sync_channel(64);
    let (release, gate) = mpsc::sync_channel::<()>(0);
    let gate = Mutex::new(gate);
    // The sink holds the watch's thread until `release` drops, so events queue meanwhile.
    let sink = Box::new(move |item: RecentItem| {
        seen.send(item.path.get().clone()).unwrap();
        let _released = gate.lock().unwrap().recv();
    });
    let _watch = home.recent().watch(&[DOCUMENTS.to_owned()], sink).unwrap();
    let a = ("/home/sam/Documents/a.txt", "2026-12-01T10:00:00Z");
    replace(&share, &[a]);
    assert_eq!(next(&reports), "/home/sam/Documents/a.txt", "the thread now waits in the sink");
    // Two names in turn, since the kernel folds an event into the same one queued before it.
    // Each close of a file opened for writing queues one IN_CLOSE_WRITE. Opening without a
    // truncation leaves ext4 no data to force to disk, which took a loaded runner past a minute.
    let flood = ["flood-a", "flood-b"].map(|name| share.join(name));
    for file in &flood {
        fs::write(file, "x").unwrap();
    }
    for n in 0..=limit + 1 {
        drop(fs::OpenOptions::new().write(true).open(&flood[n % 2]).unwrap());
    }
    // Its events come after the overflow, so the kernel drops them.
    replace(&share, &[a, ("/home/sam/Documents/lost.txt", "2026-12-02T10:00:00Z")]);
    drop(release);
    assert_eq!(
        next(&reports),
        "/home/sam/Documents/lost.txt",
        "the overflow reads the list, whose own events were lost"
    );
}
