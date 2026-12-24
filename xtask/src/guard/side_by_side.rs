//! Steps side by side under one slot, for steps that keep one processor busy each, such as fuzz
//! runs and simulator seeds.

use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::PathBuf;
use std::time::Duration;

use eileen_buildguard::guard::RECHECK_EVERY;
use eileen_buildguard::{CargoChild, Env, Request, Ticket};

use super::{Ran, Step, start, still_admitted};

/// How often [`run`] looks for steps that ended. A simulator seed takes less than a second, so
/// a place must not stand empty for long.
const POLL: Duration = Duration::from_millis(20);

/// How often [`run`] says what a source tells of itself ([`Source::progress`]).
const SAY_EVERY: Duration = Duration::from_secs(60);

/// Where [`run`] gets its steps. It counts them from 0, in the order it gets them, and starts
/// each one as soon as it has it.
pub(crate) trait Source {
    /// The first step is about to be asked for: the run has its slot, the steps before it passed
    /// and there is memory. It is told once.
    fn begin(&mut self) -> io::Result<()> {
        Ok(())
    }

    /// Whether there is a step for a free place.
    fn more(&self, now_ms: u64) -> bool;

    /// That step.
    fn next(&mut self, now_ms: u64) -> Option<Step>;

    /// Step `at` ended, and if it failed, for the reason `failure`.
    fn ended(&mut self, _at: usize, _failure: Option<&str>, _now_ms: u64) {}

    /// How far the run is, for a source of many small steps: too many to name each one that
    /// starts or passes, or to look at the memory before each. It is said once a minute.
    fn progress(&self) -> Option<String> {
        None
    }
}

/// A list of steps, each started when a place is free.
impl Source for std::vec::IntoIter<Step> {
    fn more(&self, _now_ms: u64) -> bool {
        self.len() > 0
    }

    fn next(&mut self, _now_ms: u64) -> Option<Step> {
        Iterator::next(self)
    }
}

/// A step that was started, or that should have been.
struct Started {
    /// Its place in the order the source gave the steps.
    at: usize,
    label: String,
    log: Option<PathBuf>,
    /// The running process, or why there is none.
    child: Result<CargoChild, String>,
    since_ms: u64,
}

impl Started {
    /// How it ended, with the reason if it failed, or `None` while it runs. One that has run for
    /// `limit` is stopped.
    fn ended(&mut self, ran: Duration, limit: Duration) -> io::Result<Option<Result<(), String>>> {
        let why = match &mut self.child {
            Ok(child) => match child.try_wait()? {
                Some(status) if status.success() => return Ok(Some(Ok(()))),
                Some(status) => return Ok(Some(Err(status.to_string()))),
                None if ran < limit => return Ok(None),
                None => {
                    child.kill()?;
                    format!("stopped after {} minutes", limit.as_secs() / 60)
                }
            },
            Err(why) => format!("it could not start: {why}"),
        };
        if let Some(log) = &self.log
            && let Ok(mut log) = OpenOptions::new().create(true).append(true).open(log)
        {
            // Its own output does not say this. A log that cannot be written stops no other step,
            // and the run says it too.
            let _written: io::Result<()> = writeln!(log, "xtask: {} failed ({why})", self.label);
        }
        Ok(Some(Err(why)))
    }
}

/// Runs the steps of `source` at most `ticket.jobs()` at a time, each for at most `limit`, and
/// all of them whatever fails. Memory is looked at every 10 s, and before each start as well
/// unless there are many small steps. While others run, too little of it only puts the next
/// start off, so that nothing that runs is stopped for it; with none running, the re-check waits
/// and may refuse, which releases the slot and leaves the rest of the steps out.
pub(super) fn run(
    request: &Request,
    source: &mut dyn Source,
    limit: Duration,
    ticket: &mut Ticket,
    env: &mut Env<'_>,
    out: &mut dyn Write,
) -> io::Result<Ran> {
    let clock = env.clock;
    let since = |ms: u64| Duration::from_millis(clock.mono_ms().saturating_sub(ms));
    let at_once = usize::try_from(ticket.jobs()).unwrap_or(usize::MAX).max(1);
    let many = source.progress().is_some();
    let mut running: Vec<Started> = Vec::new();
    let mut ended: BTreeMap<usize, (String, bool)> = BTreeMap::new();
    // When memory was last looked at, and whether there was enough for another step.
    let mut looked: Option<(u64, bool)> = None;
    let mut said_ms = clock.mono_ms();
    let mut began = false;
    loop {
        while running.len() < at_once && source.more(clock.mono_ms()) {
            // What a look found stands until the next one is due, but that there was enough only
            // where the steps are small: a big one takes much of it.
            let last = looked.map(|(_, enough)| enough).filter(|enough| many || !enough);
            let enough = match last {
                Some(true) => true,
                _ if running.is_empty() => still_admitted(request, ticket, env, out)?,
                Some(false) => false,
                None => ticket.tight(env).is_none(),
            };
            if last != Some(enough) {
                looked = Some((clock.mono_ms(), enough));
            }
            if !enough {
                if running.is_empty() {
                    return Ok(Ran::CutShort(ended.into_values().collect()));
                }
                break;
            }
            if !began {
                source.begin()?;
                began = true;
            }
            let Some(step) = source.next(clock.mono_ms()) else { break };
            let mut nobody = io::sink();
            let child = start(&step, ticket, if many { &mut nobody } else { out });
            running.push(Started {
                at: ended.len() + running.len(),
                child: child.map_err(|error| error.to_string()),
                since_ms: clock.mono_ms(),
                label: step.label,
                log: step.invocation.log,
            });
        }
        if running.is_empty() {
            return Ok(Ran::Steps(ended.into_values().collect()));
        }
        clock.sleep(POLL);
        let mut still = Vec::with_capacity(running.len());
        for mut step in running {
            let Some(result) = step.ended(since(step.since_ms), limit)? else {
                still.push(step);
                continue;
            };
            match &result {
                Err(why) => writeln!(out, "xtask: {} failed ({why})", step.label)?,
                Ok(()) if many => {}
                Ok(()) => writeln!(out, "xtask: {} passed", step.label)?,
            }
            source.ended(step.at, result.as_ref().err().map(String::as_str), clock.mono_ms());
            ended.insert(step.at, (step.label, result.is_ok()));
        }
        running = still;
        out.flush()?;
        if looked.is_some_and(|(ms, _)| since(ms) >= RECHECK_EVERY) {
            looked = Some((clock.mono_ms(), ticket.tight(env).is_none()));
        }
        if since(said_ms) >= SAY_EVERY {
            if let Some(progress) = source.progress() {
                writeln!(out, "xtask: {progress}")?;
            }
            said_ms = clock.mono_ms();
        }
    }
}

#[cfg(unix)]
#[cfg(test)]
pub(super) mod tests {
    use std::collections::VecDeque;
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
    /// keeps when it was looked at.
    pub(crate) struct RoomForTwo<F> {
        pub(crate) full: F,
        pub(crate) looks: Vec<u64>,
    }

    impl<F: FnMut() -> bool> MemorySource for RoomForTwo<F> {
        fn sample(&mut self, clock: &dyn Clock) -> io::Result<MemorySample> {
            self.looks.push(clock.mono_ms());
            let headroom_mb = if (self.full)() { 0 } else { 16_000 };
            Ok(MemorySample { avail_mb: 2_000, headroom_mb, paging_kb_s: 100 })
        }
    }

    /// A limit no step reaches. The clock runs far ahead of the steps' own processes, so a real
    /// one could stop any of them.
    pub(crate) const NONE: Duration = Duration::MAX;

    /// Runs `steps` with the given memory and limit; gives how they ended, what was printed and
    /// the guard's log.
    fn run(
        label: &str,
        memory: &mut dyn MemorySource,
        limit: Duration,
        steps: Vec<Step>,
    ) -> (Ran, String, String) {
        run_from(label, memory, limit, Vec::new(), &mut steps.into_iter())
    }

    /// Many small steps, and what the runner said of each one that ended.
    struct Many {
        steps: VecDeque<Step>,
        heard: BTreeMap<usize, Option<String>>,
    }

    impl Many {
        fn of(steps: impl IntoIterator<Item = Step>) -> Self {
            Self { steps: steps.into_iter().collect(), heard: BTreeMap::new() }
        }
    }

    impl Source for Many {
        fn more(&self, _now_ms: u64) -> bool {
            !self.steps.is_empty()
        }

        fn next(&mut self, _now_ms: u64) -> Option<Step> {
            self.steps.pop_front()
        }

        fn ended(&mut self, at: usize, failure: Option<&str>, _now_ms: u64) {
            self.heard.insert(at, failure.map(str::to_owned));
        }

        fn progress(&self) -> Option<String> {
            Some("two of three".to_owned())
        }
    }

    /// [`run`] for the steps of `source`, after those of `first`.
    pub(crate) fn run_from(
        label: &str,
        memory: &mut dyn MemorySource,
        limit: Duration,
        first: Vec<Step>,
        source: &mut dyn Source,
    ) -> (Ran, String, String) {
        let request = Request::new("cargo xtask fuzz", "worktree");
        run_scratch(label, memory, &request, first, Order::ThenSideBySide(source, limit))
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
        let mut memory = RoomForTwo { full: || false, looks: Vec::new() };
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
        let mut memory = RoomForTwo { full: || false, looks: Vec::new() };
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
        let looks = memory.looks.len();
        assert!((110..140).contains(&looks), "twice ten minutes: {looks}");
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
        let mut memory = RoomForTwo { full, looks: Vec::new() };
        let (ran, out, _) = run("side-again", &mut memory, NONE, steps);
        let expected = labels(&[("one", true), ("two", true), ("three", true)]);
        assert_eq!(ran, Ran::Steps(expected), "{out}");
        assert!(asked_since > 2, "the memory was short first: {asked_since}");
    }

    /// Looking takes a second where the paging rate is read, about as long as such a step.
    #[test]
    fn many_small_steps_start_without_a_look_at_memory_for_each() {
        let scratch = ScratchGit::new("side-small");
        let folder = scratch.path();
        let mut source = Many::of((0..40).map(|at| {
            let text = if at == 7 { "exit 4" } else { "touch started" };
            shell(folder, "small", text)
        }));
        let mut before = 0;
        let full = || {
            before += usize::from(!folder.join("started").exists());
            false
        };
        let mut memory = RoomForTwo { full, looks: Vec::new() };
        let (ran, out, _) = run_from("side-look", &mut memory, NONE, Vec::new(), &mut source);
        let expected: Vec<_> = (0..40).map(|at| ("small".to_owned(), at != 7)).collect();
        assert_eq!(ran, Ran::Steps(expected), "{out}");
        assert_eq!(source.heard.len(), 40, "each by its place in the order they were given");
        assert_eq!(source.heard.get(&7), Some(&Some("exit status: 4".to_owned())));
        let RoomForTwo { looks, .. } = memory;
        let since = &looks[before..];
        assert!(since.windows(2).all(|two| two[1] - two[0] >= 10_000), "every 10 s: {since:?}");
    }

    /// The fifth of them takes all the memory. The next look finds it gone, so no more start, and
    /// the run ends once memory was short for too long.
    #[test]
    fn too_little_memory_holds_back_many_small_steps_as_well() {
        let scratch = ScratchGit::new("side-gone");
        let folder = scratch.path();
        let mut source = Many::of(
            (0..500).map(|at| shell(folder, "small", if at == 4 { "touch full" } else { "true" })),
        );
        let full = folder.join("full");
        let mut memory = RoomForTwo { full: || full.exists(), looks: Vec::new() };
        let (ran, out, _) = run_from("side-held", &mut memory, NONE, Vec::new(), &mut source);
        let Ran::CutShort(ended) = ran else { panic!("{ran:?}: {out}") };
        assert!((5..500).contains(&ended.len()), "{} of 500 ran: {out}", ended.len());
        assert!(out.contains("exit code 75"), "it says why it stops: {out}");
    }

    /// `slow` ends once the memory was looked at for the twentieth time. It is every 10 s, so
    /// more than a minute has gone by.
    #[test]
    fn a_source_of_many_steps_says_how_far_it_is_and_names_only_the_ones_that_fail() {
        let scratch = ScratchGit::new("side-many");
        let folder = scratch.path();
        pipes(folder, &["there"]);
        let mut source = Many::of([
            shell(folder, "slow", "read line < there"),
            shell(folder, "wrong", "exit 5"),
            shell(folder, "right", "true"),
        ]);
        let mut looks = 0;
        let full = || {
            looks += 1;
            if looks == 20 {
                std::fs::write(folder.join("there"), "go on\n").unwrap();
            }
            false
        };
        let mut memory = RoomForTwo { full, looks: Vec::new() };
        let (ran, out, _) = run_from("side-progress", &mut memory, NONE, Vec::new(), &mut source);
        let expected = labels(&[("slow", true), ("wrong", false), ("right", true)]);
        assert_eq!(ran, Ran::Steps(expected), "{out}");
        let (progress, rest): (Vec<&str>, Vec<&str>) =
            out.lines().skip(1).partition(|line| *line == "xtask: two of three");
        assert_eq!(rest, ["xtask: wrong failed (exit status: 5)"], "{out}");
        let most = memory.looks.len() / 6 + 1;
        assert!(
            (1..=most).contains(&progress.len()),
            "once a minute: {} of {most}",
            progress.len()
        );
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
        let mut memory = RoomForTwo { full: || full.exists(), looks: Vec::new() };
        let (ran, out, log) = run("side-short", &mut memory, NONE, steps);
        assert_eq!(ran, Ran::CutShort(labels(&[("one", true), ("two", false)])), "{out}");
        assert!(!ran.passed(), "the third never ran");
        assert!(!out.contains("xtask: three: "), "{out}");
        assert!(out.contains("exit code 75"), "it says why it stops: {out}");
        assert!(log.contains("\"event\":\"recheck_refused\""), "and logs it: {log}");
    }
}
