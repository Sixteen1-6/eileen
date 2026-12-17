//! The runtime's own short benchmark, `DiskRead`, and the benchmarks file (BUILD.md section
//! 2.16): a sequential read of up to 64 MB of an installed model file, timed on the component's
//! clock, and `machine/bench.jsonl`, one `MachineBench` per line, the last 20 of each kind.
//!
//! The read goes through the OS cache, so a model file read moments before reports the cache's
//! speed rather than the disk's. An uncached read needs a platform call (unbuffered I/O on
//! Windows, direct I/O on Linux), which waits for a platform trait.
//!
//! Results wait in a bounded list until they are in the file. Each attempt takes the file's
//! lock without waiting, reads the file again, adds them, orders the whole by time and writes it
//! whole, so two runtimes of one version never drop each other's lines; a busy lock or a failed
//! read or write leaves them for the next attempt. A line that does not parse, from a damaged
//! file or a newer Eileen, is dropped, and its benchmark runs again when asked.

use std::fs::{File, OpenOptions};
use std::io::{self, Read as _};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use eileen_contracts::machine::{BenchResult, MachineBench};
use eileen_stdx::clock::Clock;

use super::write_whole;
use crate::trouble::Trouble;

/// How much of the model file `DiskRead` reads.
pub(super) const DISK_READ_BYTES: u64 = 64 * 1024 * 1024;
/// How long `DiskRead` reads before it stops and reports what it read.
pub(super) const DISK_READ_MOST: Duration = Duration::from_secs(10);
/// How many results of each kind the benchmarks file keeps.
pub(super) const KEEP_PER_KIND: usize = 20;
/// The benchmarks file's lock, relative to the machine root.
pub(super) const BENCH_LOCK: &str = "machine/bench.lock";
/// The most results that wait for the file; past it the oldest goes.
const PENDING_MOST: usize = 64;
/// The most of the benchmarks file that is read; 20 results of each kind fit many times over.
const FILE_MOST: u64 = 1024 * 1024;
/// The size of each read.
const CHUNK: usize = 1024 * 1024;

/// Reads up to [`DISK_READ_BYTES`] of `file` from its start, stopping after [`DISK_READ_MOST`]
/// or once `stop` is set: how long the read took, ms, and the speed it measured, or why it
/// failed in Eileen's own words (never the path, which can name the user).
pub(super) fn disk_read(
    file: Option<&Path>,
    clock: &dyn Clock,
    stop: &AtomicBool,
) -> (u32, BenchResult) {
    let Some(path) = file else { return (0, failed("no model file is installed yet")) };
    let mut opened = match File::open(path) {
        Ok(opened) => opened,
        Err(error) => {
            tracing::debug!(%error, "the model file for DiskRead did not open");
            return (0, failed("the model file could not be opened"));
        }
    };
    let started = clock.mono();
    let read = read_up_to(&mut opened, clock, stop);
    let elapsed_ns = clock.mono().0.saturating_sub(started.0);
    let took_ms = u32::try_from(elapsed_ns / 1_000_000).unwrap_or(u32::MAX);
    if stop.load(Ordering::Acquire) {
        return (took_ms, failed("Eileen stopped during the read"));
    }
    match read {
        Ok(0) => (took_ms, failed("the model file is empty")),
        Ok(_) if elapsed_ns == 0 => (took_ms, failed("the read was too quick to time")),
        Ok(bytes) => {
            let per_s = u128::from(bytes).saturating_mul(1_000_000_000);
            let mb_s = per_s / (u128::from(elapsed_ns) * 1024 * 1024);
            (took_ms, BenchResult::Read { mb_s: u32::try_from(mb_s).unwrap_or(u32::MAX) })
        }
        Err(error) => {
            tracing::debug!(%error, "the model file for DiskRead could not be read");
            (took_ms, failed("the model file could not be read"))
        }
    }
}

/// Reads from `file` in chunks until [`DISK_READ_BYTES`], its end, [`DISK_READ_MOST`] on
/// `clock` or `stop`; the number of bytes read.
fn read_up_to(file: &mut File, clock: &dyn Clock, stop: &AtomicBool) -> io::Result<u64> {
    let started = clock.mono();
    let most_ns = u64::try_from(DISK_READ_MOST.as_nanos()).unwrap_or(u64::MAX);
    let mut chunk = vec![0_u8; CHUNK];
    let mut limited = file.take(DISK_READ_BYTES);
    let mut total: u64 = 0;
    loop {
        let got = match limited.read(&mut chunk) {
            Ok(0) => return Ok(total),
            Ok(got) => got,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        total = total.saturating_add(u64::try_from(got).unwrap_or(u64::MAX));
        if clock.mono().0.saturating_sub(started.0) >= most_ns {
            tracing::debug!(total, "DiskRead stopped at its time limit");
            return Ok(total);
        }
        if stop.load(Ordering::Acquire) {
            return Ok(total);
        }
    }
}

/// A benchmark that failed, `reason` in Eileen's own words.
pub(super) fn failed(reason: &str) -> BenchResult {
    BenchResult::Failed { reason: reason.to_owned() }
}

/// The text of a benchmarks file holding `existing` (the lines that parse) and `new`, ordered
/// by time, keeping the last [`KEEP_PER_KIND`] of each kind, oldest first, so the last line of
/// a kind is its newest result even when one waited behind the lock.
pub(super) fn with_results(existing: &[u8], new: &[MachineBench]) -> serde_json::Result<String> {
    let mut benches: Vec<MachineBench> = existing
        .split(|&byte| byte == b'\n')
        .filter_map(|line| serde_json::from_slice(line).ok())
        .collect();
    benches.extend_from_slice(new);
    benches.sort_by_key(|bench| bench.at);
    let mut text = String::new();
    for (index, item) in benches.iter().enumerate() {
        let later = benches.iter().skip(index + 1).filter(|other| other.kind == item.kind).count();
        if later < KEEP_PER_KIND {
            text.push_str(&serde_json::to_string(item)?);
            text.push('\n');
        }
    }
    Ok(text)
}

/// The results waiting for the benchmarks file.
pub(super) struct Pending {
    results: Vec<MachineBench>,
    trouble: Trouble,
}

impl Pending {
    pub(super) const fn new() -> Self {
        Self {
            results: Vec::new(),
            trouble: Trouble::new("machine/bench.jsonl", "with the next load"),
        }
    }

    /// Adds `result` and tries to write it at once.
    pub(super) fn add(&mut self, root: &Path, result: MachineBench) {
        if self.results.len() >= PENDING_MOST {
            tracing::debug!("the oldest benchmark result waiting for the file is dropped");
            self.results.remove(0);
        }
        self.results.push(result);
        self.flush(root);
    }

    /// Writes the waiting results into the file under `root`, if its lock is free.
    pub(super) fn flush(&mut self, root: &Path) {
        if self.results.is_empty() {
            return;
        }
        match self.trouble.check(add_to_file(root, &self.results)) {
            Some(true) => self.results.clear(),
            Some(false) => tracing::debug!("the benchmarks file is busy; tried again later"),
            None => {}
        }
    }
}

/// Adds `results` to the benchmarks file under its lock; `false` when another process holds
/// the lock.
fn add_to_file(root: &Path, results: &[MachineBench]) -> io::Result<bool> {
    let lock_path = root.join(BENCH_LOCK);
    if let Some(folder) = lock_path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let lock = OpenOptions::new().create(true).truncate(false).write(true).open(&lock_path)?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(std::fs::TryLockError::WouldBlock) => return Ok(false),
        Err(std::fs::TryLockError::Error(error)) => return Err(error),
    }
    let added = merge_into(root, results);
    // Unlocked before the handle closes, which Windows may finish late.
    let unlocked = lock.unlock();
    added?;
    unlocked?;
    Ok(true)
}

/// Reads the benchmarks file again, adds `results` and writes it whole; the caller holds the
/// lock.
fn merge_into(root: &Path, results: &[MachineBench]) -> io::Result<()> {
    let path = root.join(super::BENCH_FILE);
    let mut existing = Vec::new();
    match File::open(&path) {
        Ok(file) => drop(file.take(FILE_MOST).read_to_end(&mut existing)?),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let text = with_results(&existing, results).map_err(io::Error::other)?;
    write_whole(&path, &text)
}

#[cfg(test)]
mod tests;
