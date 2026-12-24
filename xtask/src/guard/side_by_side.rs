//! Steps side by side under one slot, for steps that keep one processor busy each, such as fuzz
//! runs.

use std::collections::{BTreeMap, VecDeque};
use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::PathBuf;
use std::time::Duration;

use eileen_buildguard::guard::RECHECK_EVERY;
use eileen_buildguard::{CargoChild, Env, Request, Ticket};

use super::{Ran, Step, start, still_admitted};

/// How often [`run`] looks for steps that ended.
const POLL: Duration = Duration::from_millis(100);

/// A step that was started, or that should have been.
struct Started {
    /// Its place in the order the steps were given.
    at: usize,
    label: String,
    log: Option<PathBuf>,
}

impl Started {
    /// Says that the step failed for a reason its log does not give, there too.
    fn failed(&self, why: &str, out: &mut dyn Write) -> io::Result<()> {
        let text = format!("xtask: {} failed ({why})", self.label);
        writeln!(out, "{text}")?;
        if let Some(log) = &self.log
            && let Ok(mut log) = OpenOptions::new().create(true).append(true).open(log)
        {
            // A log that cannot be written stops no other step, and `out` has the line.
            let _written: io::Result<()> = writeln!(log, "{text}");
        }
        Ok(())
    }
}

/// Runs `steps` at most `ticket.jobs()` at a time, each for at most `limit`, and all of them
/// whatever fails. Memory is checked before each start. While others run, too little of it only
/// puts the next start off, so that nothing that runs is stopped for it; with none running, the
/// re-check waits and may refuse, which releases the slot and leaves the rest of the steps out.
pub(super) fn run(
    request: &Request,
    steps: Vec<Step>,
    limit: Duration,
    ticket: &mut Ticket,
    env: &mut Env<'_>,
    out: &mut dyn Write,
) -> io::Result<Ran> {
    let clock = env.clock;
    let since = |ms: u64| Duration::from_millis(clock.mono_ms().saturating_sub(ms));
    let at_once = usize::try_from(ticket.jobs()).unwrap_or(usize::MAX).max(1);
    let mut waiting: VecDeque<(usize, Step)> = steps.into_iter().enumerate().collect();
    let mut running: Vec<(Started, CargoChild, u64)> = Vec::new();
    let mut ended: BTreeMap<usize, (String, bool)> = BTreeMap::new();
    let mut sampled_ms = clock.mono_ms();
    let mut tight_ms = None;
    loop {
        while running.len() < at_once
            && (running.is_empty() || tight_ms.is_none_or(|ms| since(ms) >= RECHECK_EVERY))
            && let Some((at, step)) = waiting.pop_front()
        {
            if running.is_empty() {
                if !still_admitted(request, ticket, env, out)? {
                    return Ok(Ran::CutShort(ended.into_values().collect()));
                }
            } else if ticket.tight(env).is_some() {
                tight_ms = Some(clock.mono_ms());
                waiting.push_front((at, step));
                continue;
            }
            tight_ms = None;
            let child = start(&step, ticket, out);
            let step = Started { at, label: step.label, log: step.invocation.log };
            match child {
                Ok(child) => running.push((step, child, clock.mono_ms())),
                Err(error) => {
                    step.failed(&format!("it could not start: {error}"), out)?;
                    ended.insert(at, (step.label, false));
                }
            }
        }
        if running.is_empty() && waiting.is_empty() {
            return Ok(Ran::Steps(ended.into_values().collect()));
        }
        let mut still = Vec::new();
        for (step, mut child, started_ms) in running {
            let passed = match child.try_wait()? {
                Some(status) if status.success() => {
                    writeln!(out, "xtask: {} passed", step.label)?;
                    true
                }
                Some(status) => {
                    writeln!(out, "xtask: {} failed ({status})", step.label)?;
                    false
                }
                None if since(started_ms) < limit => {
                    still.push((step, child, started_ms));
                    continue;
                }
                None => {
                    child.kill()?;
                    let why = format!("stopped after {} minutes", limit.as_secs() / 60);
                    step.failed(&why, out)?;
                    false
                }
            };
            ended.insert(step.at, (step.label, passed));
        }
        running = still;
        out.flush()?;
        if since(sampled_ms) >= RECHECK_EVERY {
            ticket.sample(env);
            sampled_ms = clock.mono_ms();
        }
        clock.sleep(POLL);
    }
}

#[cfg(unix)]
#[cfg(test)]
mod tests {
    use std::path::Path;

    use eileen_buildguard::clock::Clock;
    use eileen_buildguard::{CargoInvocation, MemorySample, MemorySource};

    use super::*;
    use crate::guard::Order;
    use crate::guard::tests::run_scratch;
    use crate::repo::mem::ScratchGit;

    /// A shell step in `folder`, for steps that wait for each other.
    fn shell(folder: &Path, label: &str, text: &str) -> Step {
        Step {
            label: label.to_owned(),
            invocation: CargoInvocation {
                cwd: Some(folder.to_path_buf()),
                ..CargoInvocation::program("sh", ["-ec", text]).quiet()
            },
            desktop: false,
        }
    }

    /// Named pipes in a folder: opening one for reading waits until another opens it to write.
    fn pipes(folder: &Path, names: &[&str]) {
        let made = std::process::Command::new("mkfifo").args(names).current_dir(folder).status();
        assert!(made.unwrap().success(), "the pipes {names:?}");
    }

    fn labels(steps: &[(&str, bool)]) -> Vec<(String, bool)> {
        steps.iter().map(|(label, passed)| ((*label).to_owned(), *passed)).collect()
    }

    /// Memory for a build with two compile jobs. There is none while `full` says so, and it
    /// counts how often it is asked.
    struct RoomForTwo<F> {
        full: F,
        asked: usize,
    }

    impl<F: FnMut() -> bool> MemorySource for RoomForTwo<F> {
        fn sample(&mut self, _clock: &dyn Clock) -> io::Result<MemorySample> {
            self.asked += 1;
            let headroom_mb = if (self.full)() { 0 } else { 16_000 };
            Ok(MemorySample { avail_mb: 2_000, headroom_mb, paging_kb_s: 100 })
        }
    }

    /// A limit no step reaches. The clock runs far ahead of the steps' own processes, so a real
    /// one could stop any of them.
    const NONE: Duration = Duration::MAX;

    /// Runs `steps` with the given memory and limit; gives how they ended, what was printed and
    /// the guard's log.
    fn run(
        label: &str,
        memory: &mut dyn MemorySource,
        limit: Duration,
        steps: Vec<Step>,
    ) -> (Ran, String, String) {
        let request = Request::new("cargo xtask fuzz", "worktree");
        run_scratch(label, memory, &request, steps, Order::SideBySide(limit))
    }

    /// Three steps with two compile jobs. `one` and `two` can go on only once both run, since
    /// each opens a pipe the other has to open too, and `one` can end only once `three` runs.
    #[test]
    fn as_many_run_at_once_as_the_compile_jobs_and_all_of_them_run() {
        let scratch = ScratchGit::new("side-pipes");
        let folder = scratch.path();
        pipes(folder, &["there", "back", "again"]);
        let steps = vec![
            shell(folder, "one", "echo hello > there; read line < back; read line < again"),
            shell(folder, "two", "read line < there; echo hello > back; exit 3"),
            shell(folder, "three", "echo hello > again"),
        ];
        let mut memory = RoomForTwo { full: || false, asked: 0 };
        let (ran, out, _) = run("side-all", &mut memory, NONE, steps);
        let expected = labels(&[("one", true), ("two", false), ("three", true)]);
        assert_eq!(ran, Ran::Steps(expected), "all of them, in the order given: {out}");
        assert!(out.contains("with 2 compile jobs"), "{out}");
        let place = |text: &str| out.find(text).unwrap_or_else(|| panic!("no `{text}` in {out}"));
        assert!(
            place("two failed (exit status: 3)") < place("xtask: three: "),
            "the third starts only once one has ended: {out}"
        );
    }

    /// `lost` cannot start, since its folder does not exist. The others start all the same and
    /// never end by themselves: they wait to read a pipe that nobody opens.
    #[test]
    fn a_step_that_cannot_start_or_hangs_fails_alone() {
        let scratch = ScratchGit::new("side-limit");
        let folder = scratch.path();
        pipes(folder, &["never"]);
        let log = |name: &str| folder.join(name).with_extension("log");
        let mut lost = shell(&folder.join("no-such-folder"), "lost", "true");
        lost.invocation = lost.invocation.logged_to(log("lost"));
        let mut stuck = shell(folder, "stuck", "read line < never");
        stuck.invocation = stuck.invocation.logged_to(log("stuck"));
        let mut memory = RoomForTwo { full: || false, asked: 0 };
        let limit = Duration::from_secs(600);
        let hung = |label: &str| shell(folder, label, "read line < never");
        let steps = vec![lost, stuck, hung("too"), hung("late")];
        let (ran, out, _) = run("side-stuck", &mut memory, limit, steps);
        let expected = [("lost", false), ("stuck", false), ("too", false), ("late", false)];
        assert_eq!(ran, Ran::Steps(labels(&expected)), "{out}");
        let said = [
            ("lost", "xtask: lost failed (it could not start: "),
            ("stuck", "xtask: stuck failed (stopped after 10 minutes)\n"),
        ];
        for (name, why) in said {
            let log = std::fs::read_to_string(log(name)).unwrap();
            assert!(out.contains(why) && log.contains(why), "{name} says why: {out}{log}");
        }
        // The machine's other builds count on a sample every 10 s of one that runs. `late` starts
        // once the first two are stopped and has ten minutes of its own.
        assert!((110..140).contains(&memory.asked), "twice ten minutes: {}", memory.asked);
    }

    /// Memory is short when `three` could take the place `two` left, and fine a little later.
    /// `three` has to start then, although nothing else ends: `one` waits for it.
    #[test]
    fn a_start_put_off_for_memory_comes_while_the_others_still_run() {
        let scratch = ScratchGit::new("side-later");
        let folder = scratch.path();
        pipes(folder, &["again"]);
        let steps = vec![
            shell(folder, "one", "read line < again"),
            shell(folder, "two", "echo $$ > id; mv id two"),
            shell(folder, "three", "echo hello > again"),
        ];
        // The process `two` was is there until the runner has seen it end. The look before the
        // next start is the first or, after a sample, the second time it asks from then on.
        let mut asked_since = 0;
        let full = || {
            let Ok(id) = std::fs::read_to_string(folder.join("two")) else {
                return false;
            };
            let there = std::process::Command::new("kill").args(["-0", id.trim()]).output();
            asked_since += usize::from(!there.is_ok_and(|output| output.status.success()));
            asked_since <= 2
        };
        let mut memory = RoomForTwo { full, asked: 0 };
        let (ran, out, _) = run("side-again", &mut memory, NONE, steps);
        let expected = labels(&[("one", true), ("two", true), ("three", true)]);
        assert_eq!(ran, Ran::Steps(expected), "{out}");
        assert!(asked_since > 2, "the memory was short first: {asked_since}");
    }

    /// Memory runs out while two steps run. Both go on to their end, the third never starts,
    /// and what ran is still told.
    #[test]
    fn too_little_memory_stops_no_running_step_and_keeps_what_ran() {
        let scratch = ScratchGit::new("side-tight");
        let folder = scratch.path();
        pipes(folder, &["there", "back"]);
        let steps = vec![
            shell(folder, "one", "echo hello > there; read line < back"),
            shell(folder, "two", "touch full; read line < there; echo hello > back; exit 3"),
            shell(folder, "three", "true"),
        ];
        let full = folder.join("full");
        let mut memory = RoomForTwo { full: || full.exists(), asked: 0 };
        let (ran, out, log) = run("side-short", &mut memory, NONE, steps);
        assert_eq!(ran, Ran::CutShort(labels(&[("one", true), ("two", false)])), "{out}");
        assert!(!ran.passed(), "the third never ran");
        assert!(!out.contains("xtask: three: "), "{out}");
        assert!(out.contains("exit code 75"), "it says why it stops: {out}");
        assert!(log.contains("\"event\":\"recheck_refused\""), "and logs it: {log}");
    }
}
