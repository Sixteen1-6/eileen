//! The Linux zone reader's answer as the core's `LocalTime`, the reader called on the root's
//! `etc/localtime`, and the platform's path probe in the servers' parts.

#![cfg(target_os = "linux")]

use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use eileen_contracts::ids::{SessionId, WallTime};
use eileen_core::{LocalOffset, LocalTime};
use eileen_runtime::cli::Root as RunRoot;
use eileen_runtime::paths::wide::AT_START;
use eileen_shell_linux::SysRoot;
use eileen_shell_linux::zone::{ZoneError, ZoneOffsets};
use eileen_stdx::clock::{Clock, SystemClock};
use eileen_supervisor::ipc::Jobs;
use eileen_trace::{Redactor, names, test_support};

use super::{local_time_of, local_time_under, platform, server_parts};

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

/// The servers' path probe on Linux is the platform's `LinuxPathProbe`, where it was `NoProbe`,
/// which answers `Unavailable` for every path: it reads the final path of a folder that exists.
#[test]
fn the_servers_probe_reads_a_final_path_on_linux() {
    let data = Root::new("final-path");
    let platform = platform(&data.0).unwrap();
    let redactor = Arc::new(Redactor::new());
    let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
    let jobs = Jobs::new();
    let root = RunRoot {
        data_dir: &data.0,
        session: SessionId::from_parts(0, 1),
        redactor: &redactor,
        clock: &clock,
        jobs: &jobs,
    };
    let etc = data.0.join("etc");

    let (parts, _doing) = server_parts(&root, &platform);
    let answer = parts.probe.final_path(etc.to_str().unwrap(), AT_START);

    let expected = fs::canonicalize(&etc).unwrap();
    match answer {
        Ok(read) => {
            assert_eq!(read.existing, expected.to_str().unwrap(), "the folder's final path");
            assert!(read.missing.is_empty(), "every part exists: {:?}", read.missing);
        }
        Err(error) => panic!("the platform's probe reads the folder, not NoProbe: {error}"),
    }
}
