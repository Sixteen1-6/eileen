//! `DiskRead` against files in a temporary folder, on a clock that moves a set step each time
//! it is read, and the benchmarks file's trimming, lock and retries.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use eileen_contracts::ids::{MonoTime, WallTime};
use eileen_contracts::machine::{BenchConditions, BenchKind, BenchResult, MachineBench};
use eileen_stdx::clock::Clock;

use super::{BENCH_LOCK, DISK_READ_BYTES, KEEP_PER_KIND, Pending, disk_read, with_results};
use crate::machine::BENCH_FILE;

/// A clock whose monotonic time moves `step` each time it is read: `disk_read` reads it at the
/// start and end of the read, and `read_up_to` at its start and after each 1 MB chunk.
struct Ticking {
    now_ns: AtomicU64,
    step: Duration,
}

impl Ticking {
    const fn new(step: Duration) -> Self {
        Self { now_ns: AtomicU64::new(0), step }
    }
}

impl Clock for Ticking {
    fn mono(&self) -> MonoTime {
        let step = u64::try_from(self.step.as_nanos()).unwrap();
        MonoTime(self.now_ns.fetch_add(step, Ordering::SeqCst))
    }

    fn wall(&self) -> WallTime {
        WallTime(0)
    }
}

fn scratch(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("eileen-bench-{}-{name}", std::process::id()))
}

fn file(name: &str, len: u64) -> PathBuf {
    let path = scratch(name);
    // Sparse where the file system allows, so a large file costs no disk.
    File::create(&path).unwrap().set_len(len).unwrap();
    path
}

/// Never set: the runtime is not stopping.
static RUNNING: AtomicBool = AtomicBool::new(false);

fn reason(result: BenchResult) -> String {
    let BenchResult::Failed { reason } = result else { panic!("not a failure: {result:?}") };
    reason
}

#[test]
fn disk_read_reads_at_most_64_mb_and_reports_mb_per_second() {
    let large = file("large", DISK_READ_BYTES + 1024 * 1024);
    let small = file("small", 3 * 1024 * 1024);
    let ms = Duration::from_millis(1);
    // 64 chunks and four clock readings: 66 ms.
    let (took_ms, result) = disk_read(Some(&large), &Ticking::new(ms), &RUNNING);
    assert_eq!((took_ms, result), (66, BenchResult::Read { mb_s: 969 }), "64 MB in 66 ms");
    let (took_ms, result) = disk_read(Some(&small), &Ticking::new(ms), &RUNNING);
    assert_eq!((took_ms, result), (5, BenchResult::Read { mb_s: 600 }), "all 3 MB in 5 ms");
    // At 200 ms a chunk the read stops after 50 MB at 10 s, rather than 64 MB at 13.2 s.
    let (took_ms, _) = disk_read(Some(&large), &Ticking::new(Duration::from_millis(200)), &RUNNING);
    assert_eq!(took_ms, 10_400, "stopped at the time limit");
    let (_, result) = disk_read(Some(&small), &Ticking::new(Duration::ZERO), &RUNNING);
    assert_eq!(reason(result), "the read was too quick to time", "no made-up speed");
    let stopping = AtomicBool::new(true);
    let (took_ms, result) = disk_read(Some(&large), &Ticking::new(ms), &stopping);
    assert_eq!(took_ms, 3, "one chunk, then the read stops");
    assert_eq!(reason(result), "Eileen stopped during the read", "no speed from a cut read");
    for path in [large, small] {
        drop(std::fs::remove_file(path));
    }
}

#[test]
fn disk_read_fails_in_its_own_words() {
    let empty = file("empty", 0);
    let clock = Ticking::new(Duration::from_millis(1));
    assert_eq!(reason(disk_read(Some(&empty), &clock, &RUNNING).1), "the model file is empty");
    assert_eq!(reason(disk_read(None, &clock, &RUNNING).1), "no model file is installed yet");
    assert_eq!(
        reason(disk_read(Some(&scratch("missing")), &clock, &RUNNING).1),
        "the model file could not be opened",
        "without the path",
    );
    drop(std::fs::remove_file(empty));
}

fn result(kind: BenchKind, n: u32) -> MachineBench {
    MachineBench {
        at: WallTime(i64::from(n)),
        kind,
        took_ms: 100,
        conditions: BenchConditions {
            available_mb: 2_000,
            cpu_busy_pct: 5,
            on_battery: false,
            eileen_version: "0.1.0".to_owned(),
        },
        result: BenchResult::Read { mb_s: n },
    }
}

/// The `at` of each result in `text` of `kind`.
fn ats(text: &[u8], kind: &BenchKind) -> Vec<i64> {
    let text = String::from_utf8_lossy(text);
    let benches = text.lines().map(|line| serde_json::from_str::<MachineBench>(line).unwrap());
    benches.filter(|bench| &bench.kind == kind).map(|bench| bench.at.0).collect()
}

#[test]
fn the_benchmarks_file_keeps_the_last_20_of_each_kind() {
    let mut text: Vec<u8> = b"not json\n\xff\xfe not text either\n".to_vec();
    for n in 1..=25 {
        let mut new = vec![result(BenchKind::DiskRead, n)];
        if n <= 3 {
            new.push(result(BenchKind::Vad, n));
        }
        text = with_results(&text, &new).unwrap().into_bytes();
    }
    let disk = ats(&text, &BenchKind::DiskRead);
    assert_eq!(disk, (6..=25).collect::<Vec<_>>(), "the last {KEEP_PER_KIND}, oldest first");
    assert_eq!(ats(&text, &BenchKind::Vad), [1, 2, 3], "another kind keeps its own");
}

fn root(name: &str) -> PathBuf {
    let dir = scratch(name);
    drop(std::fs::remove_dir_all(&dir));
    std::fs::create_dir_all(dir.join("machine")).unwrap();
    dir
}

fn read(root: &Path) -> Vec<u8> {
    std::fs::read(root.join(BENCH_FILE)).unwrap_or_default()
}

#[test]
fn results_wait_while_another_runtime_holds_the_file_and_keep_its_lines() {
    let root = root("lock");
    let mut pending = Pending::new();
    let held = File::create(root.join(BENCH_LOCK)).unwrap();
    held.try_lock().unwrap();
    pending.add(&root, result(BenchKind::DiskRead, 1));
    pending.add(&root, result(BenchKind::DiskRead, 2));
    assert!(read(&root).is_empty(), "nothing written while the lock is held");
    // The other runtime writes its own result meanwhile.
    let theirs = with_results(b"", &[result(BenchKind::DiskRead, 9)]).unwrap();
    std::fs::write(root.join(BENCH_FILE), theirs).unwrap();
    held.unlock().unwrap();
    pending.flush(&root);
    assert_eq!(ats(&read(&root), &BenchKind::DiskRead), [1, 2, 9], "all three, ordered by time");
    pending.flush(&root);
    assert_eq!(ats(&read(&root), &BenchKind::DiskRead), [1, 2, 9], "written once");
    drop(std::fs::remove_dir_all(&root));
}

#[test]
fn a_result_that_could_not_be_written_goes_with_the_next_attempt() {
    let root = root("retry");
    let file = root.join(BENCH_FILE);
    let partial = root.join(format!("{BENCH_FILE}.{}.partial", std::process::id()));
    let mut pending = Pending::new();
    // A folder where the file is: reading it fails.
    std::fs::create_dir_all(&file).unwrap();
    pending.add(&root, result(BenchKind::DiskRead, 1));
    std::fs::remove_dir(&file).unwrap();
    // A folder where the new text goes before its rename: writing it fails.
    std::fs::create_dir_all(&partial).unwrap();
    pending.add(&root, result(BenchKind::DiskRead, 2));
    assert!(read(&root).is_empty(), "nothing written yet");
    std::fs::remove_dir(&partial).unwrap();
    pending.add(&root, result(BenchKind::DiskRead, 3));
    assert_eq!(ats(&read(&root), &BenchKind::DiskRead), [1, 2, 3], "none lost");
    drop(std::fs::remove_dir_all(&root));
}
