//! The Linux zone reader's answer as the core's `LocalTime`, and the reader called on the root's
//! `etc/localtime`.

#![cfg(target_os = "linux")]

use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use eileen_contracts::ids::WallTime;
use eileen_core::{LocalOffset, LocalTime};
use eileen_shell_linux::SysRoot;
use eileen_shell_linux::zone::{ZoneError, ZoneOffsets};
use eileen_trace::{names, test_support};

use super::{local_time_of, local_time_under};

/// A root of one test's own under the temporary folder, removed when the guard drops, a failing
/// test included.
struct Root(PathBuf);

impl Root {
    fn new(test: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("eileen-cli-{test}-{}", std::process::id()));
        let _ignored = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("etc")).unwrap();
        Self(dir)
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        // Best effort: a leftover folder under the temporary folder is harmless.
        let _ignored = fs::remove_dir_all(&self.0);
    }
}

/// India keeps UTC+05:30 all year, so a reader that is not called, or a UTC answer, fails here on
/// any host, a UTC one such as CI's included.
#[test]
fn local_time_reads_the_roots_localtime() {
    let root = Root::new("localtime");
    let kolkata = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../eileen-shell-linux/tests/fixtures/zoneinfo/Asia/Kolkata");
    symlink(kolkata, root.0.join("etc/localtime")).unwrap();

    let local = local_time_under(&SysRoot::at(&root.0), 2026);

    assert_eq!(local, LocalTime { initial_offset_min: 330, changes: Vec::new() });
}

/// Berlin's 2026: CET, CEST from 01:00 UTC on March 29, CET again from 01:00 UTC on October 25.
#[test]
fn the_zones_offsets_become_the_cores_local_time() {
    let summer = WallTime(1_774_746_000_000_000);
    let winter = WallTime(1_792_890_000_000_000);
    let zone = ZoneOffsets { initial_min: 60, changes: vec![(summer, 120), (winter, 60)] };

    let (local, captured) = test_support::capture(|| local_time_of(Ok(zone)));

    let changes = vec![
        LocalOffset { from: summer, offset_min: 120 },
        LocalOffset { from: winter, offset_min: 60 },
    ];
    assert_eq!(local, LocalTime { initial_offset_min: 60, changes });
    assert!(captured.events_named(names::LOCAL_TIME_UNREAD).is_empty(), "a zone was read");
}

#[test]
fn an_unread_zone_gives_utc_and_says_why() {
    let (local, captured) = test_support::capture(|| local_time_of(Err(ZoneError::Missing)));

    assert_eq!(local, LocalTime::default(), "UTC, as glibc keeps with no /etc/localtime");
    let warnings = captured.events_named(names::LOCAL_TIME_UNREAD);
    assert_eq!(warnings.len(), 1, "one warning: {:?}", captured.events);
    assert_eq!(warnings[0].level, "WARN");
    assert_eq!(warnings[0].fields["error"].as_str(), Some("/etc/localtime does not exist"));
}
