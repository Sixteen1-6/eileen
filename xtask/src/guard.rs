//! The build guard as xtask uses it (BUILD.md section 6.1 rule 1): one build slot from
//! `eileen-buildguard` for a whole command, the re-check before each cargo invocation, the
//! reason and holders printed every 30 s while a slot is refused, exit code 75 after
//! `--wait-max`, and the guard's log. A command's cargo invocations run one after another, or
//! side by side when each keeps one processor busy, as fuzz runs and simulator seeds do.
//!
//! The log is one JSON object per line in `<machine root>/buildguard-log.jsonl`: one line per
//! admission (with how long the command waited), per report while it waits (every 30 s, with the
//! reason) and per refusal. Each line has the time, the event, the command, the slots, the job
//! count, the reason, and the last 30 s of shared samples (the paging average, the lowest
//! headroom and the newest available memory). Acceptance 4's owner's-PC half is read from it:
//! the admissions within two minutes, and the waits during a minute of high paging.

mod side_by_side;

use std::fmt::Write as _;
use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::Path;
use std::time::Duration;

use eileen_buildguard::clock::{Clock, RealClock};
use eileen_buildguard::guard::RECHECK_EVERY;
use eileen_buildguard::slots::Holder;
use eileen_buildguard::{
    CargoChild, CargoInvocation, Env, Reason, Refusal, Request, SLOT_HELD_ENV, Slots, Store,
    SystemMemory, Ticket, acquire, acquire_desktop, admission, disk, spawn_cargo,
};

pub(crate) use side_by_side::Source;

use crate::cli::GuardOptions;

/// The guard's log, beside the machine-wide samples.
pub(crate) const LOG_FILE: &str = "buildguard-log.jsonl";

/// One cargo invocation of a guarded command.
#[derive(Debug, Clone)]
pub(crate) struct Step {
    /// What the summary calls it (`clippy`, `nextest`).
    pub(crate) label: String,
    /// The invocation, before the ticket's variables are added.
    pub(crate) invocation: CargoInvocation,
    /// Whether it runs tests on this computer's desktop, and so under `desktop.lock`.
    pub(crate) desktop: bool,
}

impl Step {
    /// A step that runs `cargo` with `args`.
    pub(crate) fn cargo<I, S>(label: &str, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<std::ffi::OsString>,
    {
        Self { label: label.to_owned(), invocation: CargoInvocation::cargo(args), desktop: false }
    }
}

/// How a guarded command ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Ran {
    /// No slot, or nothing had run when `desktop.lock` could not be taken: exit 75.
    NoSlot,
    /// The steps that ran, in order, each with whether it passed.
    Steps(Vec<(String, bool)>),
    /// The steps that ran, in order, before `desktop.lock` could not be taken for the next, or
    /// memory ran out for the rest of those that [`run_side_by_side`] had: exit 75, or 1 when one
    /// of these failed.
    CutShort(Vec<(String, bool)>),
}

impl Ran {
    /// Whether every step passed (a refused slot is not a pass).
    pub(crate) fn passed(&self) -> bool {
        match self {
            Self::NoSlot | Self::CutShort(_) => false,
            Self::Steps(steps) => steps.iter().all(|(_, passed)| *passed),
        }
    }
}

#[cfg(all(test, unix))]
pub(crate) use side_by_side::tests::{NONE, RoomForTwo, run_from};

/// How a command's steps run.
enum Order<'a> {
    /// One after another, until one fails.
    UntilOneFails,
    /// One after another, all of them.
    All,
    /// One after another until one fails, and if none does, then those of the source: side by
    /// side, as many at once as the ticket has compile jobs, each for at most this long.
    ThenSideBySide(&'a mut dyn Source, Duration),
}

/// Runs `steps` one after another under one slot of this machine: its samples, its memory and
/// its clock. With `keep_going`, every step runs and a failed one does not stop the rest.
pub(crate) fn run(
    command: &str,
    options: GuardOptions,
    steps: Vec<Step>,
    keep_going: bool,
    out: &mut dyn Write,
) -> io::Result<Ran> {
    let order = if keep_going { Order::All } else { Order::UntilOneFails };
    run_here(command, options, steps, order, out)
}

/// Runs the steps of `source` side by side under one slot of this machine, as many at once as
/// the memory it was admitted with gives compile jobs, and all of them whatever fails. One that
/// still runs after `limit` is stopped and has failed. For steps that keep one processor busy
/// each and write to a log of their own ([`CargoInvocation::logged_to`]), such as fuzz runs.
/// `first` runs before them under the same slot, one after another, and if one of those fails
/// nothing else runs.
pub(crate) fn run_side_by_side(
    command: &str,
    options: GuardOptions,
    first: Vec<Step>,
    source: &mut dyn Source,
    limit: Duration,
    out: &mut dyn Write,
) -> io::Result<Ran> {
    run_here(command, options, first, Order::ThenSideBySide(source, limit), out)
}

/// Runs `steps` in `order` under one slot of this machine.
fn run_here(
    command: &str,
    options: GuardOptions,
    steps: Vec<Step>,
    order: Order<'_>,
    out: &mut dyn Write,
) -> io::Result<Ran> {
    let store = Store::machine()?;
    std::fs::create_dir_all(store.root())?;
    let clock = RealClock;
    let mut memory = SystemMemory::new(&clock)?;
    let worktree = crate::repo_root();
    let mut report = report_wait;
    let mut env = Env {
        store: &store,
        memory: &mut memory,
        clock: &clock,
        free_disk_gb: disk::free_disk_gb(&worktree),
        logical_cores: admission::logical_cores(),
        slot_held: std::env::var(SLOT_HELD_ENV).ok(),
        pid: std::process::id(),
        report: &mut report,
    };
    run_in(&request(command, &worktree, options), &mut env, steps, order, out)
}

/// The request for `command` with the guard's options.
fn request(command: &str, worktree: &Path, options: GuardOptions) -> Request {
    let request = Request::new(command, worktree.display().to_string())
        .wait_max(options.wait_max)
        .recheck_wait_max(options.recheck_wait_max);
    if options.exclusive { request.exclusive() } else { request }
}

/// Runs `steps` in `order` under one slot of `env`.
fn run_in(
    request: &Request,
    env: &mut Env<'_>,
    steps: Vec<Step>,
    order: Order<'_>,
    out: &mut dyn Write,
) -> io::Result<Ran> {
    let started_ms = env.clock.now_ms();
    let acquired = {
        let (store, clock) = (env.store, env.clock);
        let report = &mut *env.report;
        // Every report while waiting is also a log line, so a refusal that ends in an admission
        // still shows in the log.
        let mut logged = |reason: &Reason, holders: &[Holder]| {
            let waited_ms = Some(clock.now_ms().saturating_sub(started_ms));
            let entry =
                Entry { event: "waiting", reason: Some(reason), waited_ms, ..Entry::new("") };
            log_to(store, clock, &Entry { command: &request.command, ..entry });
            report(reason, holders);
        };
        let mut waiting = Env {
            store,
            memory: &mut *env.memory,
            clock,
            free_disk_gb: env.free_disk_gb,
            logical_cores: env.logical_cores,
            slot_held: env.slot_held.clone(),
            pid: env.pid,
            report: &mut logged,
        };
        acquire(request, &mut waiting)
    };
    let waited_ms = Some(env.clock.now_ms().saturating_sub(started_ms));
    let mut ticket = match acquired {
        Ok(ticket) => ticket,
        Err(refusal) => {
            let reason = Some(&refusal.reason);
            let entry =
                Entry { event: "refused", reason, waited_ms, ..Entry::new(&request.command) };
            log_to(env.store, env.clock, &entry);
            writeln!(out, "xtask: {}", refusal_text(&refusal))?;
            return Ok(Ran::NoSlot);
        }
    };
    let ticket_field = Some((ticket.slots(), ticket.jobs()));
    let entry = Entry {
        event: "admitted",
        ticket: ticket_field,
        waited_ms,
        ..Entry::new(&request.command)
    };
    log_to(env.store, env.clock, &entry);
    writeln!(out, "xtask: {} with {} compile jobs", slots_text(ticket.slots()), ticket.jobs())?;
    let mut ran = Vec::new();
    for step in steps {
        if !still_admitted(request, &mut ticket, env, out)? {
            return Ok(Ran::NoSlot);
        }
        let Some(passed) = run_step(&step, &mut ticket, env, request.wait_max, out)? else {
            return Ok(if ran.is_empty() { Ran::NoSlot } else { Ran::CutShort(ran) });
        };
        ran.push((step.label, passed));
        if !passed && !matches!(order, Order::All) {
            return Ok(Ran::Steps(ran));
        }
    }
    match order {
        Order::ThenSideBySide(source, limit) => {
            side_by_side::run(request, source, limit, &mut ticket, env, out)
        }
        Order::UntilOneFails | Order::All => Ok(Ran::Steps(ran)),
    }
}

/// The re-check before a cargo invocation: waits while memory is too tight, then says whether
/// the command goes on. A refusal is logged and printed.
fn still_admitted(
    request: &Request,
    ticket: &mut Ticket,
    env: &mut Env<'_>,
    out: &mut dyn Write,
) -> io::Result<bool> {
    let Err(refusal) = ticket.recheck(env) else {
        return Ok(true);
    };
    let entry = Entry {
        event: "recheck_refused",
        ticket: Some((ticket.slots(), ticket.jobs())),
        reason: Some(&refusal.reason),
        ..Entry::new(&request.command)
    };
    log_to(env.store, env.clock, &entry);
    writeln!(out, "xtask: {}", refusal_text(&refusal))?;
    Ok(false)
}

/// Runs one step and says whether it passed, or nothing for a desktop step that did not run,
/// because `desktop.lock` could not be taken within `wait_max`.
fn run_step(
    step: &Step,
    ticket: &mut Ticket,
    env: &mut Env<'_>,
    wait_max: Duration,
    out: &mut dyn Write,
) -> io::Result<Option<bool>> {
    let _desktop = if step.desktop {
        let holder = Holder {
            pid: env.pid,
            worktree: crate::repo_root().display().to_string(),
            command: step.label.clone(),
            started_ms: env.clock.now_ms(),
        };
        let mut report = report_wait;
        match acquire_desktop(env.store, &holder, wait_max, env.clock, &mut report) {
            Ok(held) => Some(held),
            Err(refusal) => {
                writeln!(out, "xtask: {}", refusal_text(&refusal))?;
                return Ok(None);
            }
        }
    } else {
        None
    };
    let mut child = start(step, ticket, out)?;
    let clock = env.clock;
    let status = child.wait_ticking(RECHECK_EVERY, clock, &mut || ticket.sample(env))?;
    if !status.success() {
        writeln!(out, "xtask: {} failed ({status})", step.label)?;
    }
    Ok(Some(status.success()))
}

/// Starts one step with the ticket's variables, saying what it runs and where its output goes.
fn start(step: &Step, ticket: &Ticket, out: &mut dyn Write) -> io::Result<CargoChild> {
    let invocation =
        step.invocation.clone().with_env(ticket.env()).with_env(crate::machine::native_env());
    write!(out, "xtask: {}: {}", step.label, command_text(&invocation))?;
    if let Some(log) = &invocation.log {
        write!(out, " > {}", log.display())?;
    }
    writeln!(out)?;
    out.flush()?;
    spawn_cargo(&invocation)
}

/// What a waiting command says every 30 s: the reason and who holds the slots.
fn report_wait(reason: &Reason, holders: &[Holder]) {
    let mut text = format!("xtask: waiting for a build slot: {reason}");
    push_holders(&mut text, holders);
    // Nobody is left to tell if standard error is closed; the wait goes on either way.
    let _reported: io::Result<()> = writeln!(io::stderr().lock(), "{text}");
}

/// The refusal as one line, with the exit code it leads to.
fn refusal_text(refusal: &Refusal) -> String {
    let mut text = format!("{refusal}; exit code {}", refusal.exit_code());
    push_holders(&mut text, &refusal.holders);
    text
}

fn push_holders(text: &mut String, holders: &[Holder]) {
    for holder in holders {
        // Writing to a String cannot fail.
        let _written: std::fmt::Result = write!(
            text,
            "; held by pid {} running `{}` in {}",
            holder.pid, holder.command, holder.worktree
        );
    }
}

/// "slot 0", "every slot" or "the outer command's slot".
fn slots_text(slots: Slots) -> String {
    match slots {
        Slots::Single(slot) => format!("slot {}", slot.index()),
        Slots::Exclusive => "every slot".to_owned(),
        Slots::Nested => "the outer command's slot".to_owned(),
    }
}

/// The slots field of a log line. Exclusive work is `0+1` however many slots it holds, so
/// older lines and newer ones read the same.
fn slots_field(slots: Slots) -> String {
    match slots {
        Slots::Single(slot) => slot.index().to_string(),
        Slots::Exclusive => "0+1".to_owned(),
        Slots::Nested => "nested".to_owned(),
    }
}

/// The command line, for the report.
fn command_text(invocation: &CargoInvocation) -> String {
    let mut text = invocation.program.display().to_string();
    for arg in &invocation.args {
        text.push(' ');
        text.push_str(&arg.to_string_lossy());
    }
    text
}

/// The last 30 s of shared samples: the paging average, the lowest headroom and the newest
/// available memory, each `None` when there are none.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Window {
    /// The average paging rate, KB/s.
    pub(crate) paging_kb_s: Option<u32>,
    /// The lowest commit headroom, MB.
    pub(crate) headroom_min_mb: Option<u32>,
    /// The newest available memory, MB.
    pub(crate) avail_mb: Option<u32>,
}

/// What one line of the guard's log records, besides its time and window.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Entry<'a> {
    /// `admitted`, `waiting`, `refused` or `recheck_refused`.
    pub(crate) event: &'a str,
    /// The command as its holder record names it.
    pub(crate) command: &'a str,
    /// The slots and the job count, once admitted.
    pub(crate) ticket: Option<(Slots, u32)>,
    /// Why the slot was refused.
    pub(crate) reason: Option<&'a Reason>,
    /// How long the command had waited for its slot.
    pub(crate) waited_ms: Option<u64>,
}

impl<'a> Entry<'a> {
    /// An `admitted` entry for `command` with nothing else known yet.
    pub(crate) const fn new(command: &'a str) -> Self {
        Self { event: "admitted", command, ticket: None, reason: None, waited_ms: None }
    }
}

/// One line of the guard's log.
pub(crate) fn log_line(at_ms: u64, entry: &Entry<'_>, window: Window) -> String {
    serde_json::json!({
        "at_ms": at_ms,
        "event": entry.event,
        "command": entry.command,
        "slots": entry.ticket.map(|(slots, _)| slots_field(slots)),
        "jobs": entry.ticket.map(|(_, jobs)| jobs),
        "reason": entry.reason.map(ToString::to_string),
        "waited_ms": entry.waited_ms,
        "paging_kb_s_30s": window.paging_kb_s,
        "headroom_min_mb_30s": window.headroom_min_mb,
        "avail_mb": window.avail_mb,
    })
    .to_string()
}

/// The last 30 s of `store`'s samples at `now_ms`.
fn window(store: &Store, now_ms: u64) -> Window {
    let samples = store.recent_at(now_ms, Duration::from_secs(30)).unwrap_or_default();
    let count = u64::try_from(samples.len()).unwrap_or(u64::MAX);
    let paging_sum: u64 = samples.iter().map(|s| u64::from(s.paging_kb_s)).sum();
    Window {
        paging_kb_s: paging_sum.checked_div(count).and_then(|avg| u32::try_from(avg).ok()),
        headroom_min_mb: samples.iter().map(|s| s.headroom_mb).min(),
        avail_mb: samples.iter().max_by_key(|s| s.at_ms).map(|s| s.avail_mb),
    }
}

/// Appends one line to the guard's log. A log that cannot be written never stops a build.
fn log_to(store: &Store, clock: &dyn Clock, entry: &Entry<'_>) {
    let now = clock.now_ms();
    let line = log_line(now, entry, window(store, now));
    let appended = OpenOptions::new()
        .create(true)
        .append(true)
        .open(store.root().join(LOG_FILE))
        .and_then(|mut file| file.write_all(format!("{line}\n").as_bytes()));
    if let Err(error) = appended {
        let _reported: io::Result<()> =
            writeln!(io::stderr().lock(), "xtask: cannot write the guard's log: {error}");
    }
}

#[cfg(test)]
mod tests {
    use eileen_buildguard::clock::ManualClock;
    use eileen_buildguard::slots::{self, Slot};
    use eileen_buildguard::{FakeMemory, MemorySample, MemorySource};

    use super::*;
    use crate::repo::mem::ScratchGit;

    const fn quiet(_reason: &Reason, _holders: &[Holder]) {}

    /// Runs `steps` against a scratch machine root with `memory`.
    pub(super) fn run_scratch(
        label: &str,
        memory: &mut dyn MemorySource,
        request: &Request,
        steps: Vec<Step>,
        order: Order<'_>,
    ) -> (Ran, String, String) {
        let scratch = ScratchGit::new(label);
        run_at(&machine(&scratch), memory, request, steps, order)
    }

    /// A scratch machine root.
    fn machine(scratch: &ScratchGit) -> Store {
        let store = Store::at(scratch.path().join("machine"));
        std::fs::create_dir_all(store.root()).unwrap();
        store
    }

    /// Runs `steps` against `store`'s machine root with `memory`.
    fn run_at(
        store: &Store,
        memory: &mut dyn MemorySource,
        request: &Request,
        steps: Vec<Step>,
        order: Order<'_>,
    ) -> (Ran, String, String) {
        let clock = ManualClock::new(1_000_000);
        let mut report = quiet;
        let mut env = Env {
            store,
            memory,
            clock: &clock,
            free_disk_gb: Some(100),
            logical_cores: None,
            slot_held: None,
            pid: std::process::id(),
            report: &mut report,
        };
        let mut out = Vec::new();
        let ran = run_in(request, &mut env, steps, order, &mut out).unwrap();
        let log = std::fs::read_to_string(store.root().join(LOG_FILE)).unwrap_or_default();
        assert!(!slots::any_slot_held(store.root()), "every slot is released afterwards");
        (ran, String::from_utf8(out).unwrap(), log)
    }

    #[test]
    fn a_log_line_names_the_event_the_slots_and_the_window() {
        let window = Window {
            paging_kb_s: Some(1_200),
            headroom_min_mb: Some(4_000),
            avail_mb: Some(1_300),
        };
        let entry = Entry {
            ticket: Some((Slots::Single(Slot::Zero), 2)),
            waited_ms: Some(1_500),
            ..Entry::new("cargo xtask test")
        };
        let line = log_line(1_000, &entry, window);
        let value: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(value["event"], "admitted", "the event");
        assert_eq!(value["slots"], "0", "slot 0");
        assert_eq!(value["jobs"], 2, "two compile jobs");
        assert_eq!(value["paging_kb_s_30s"], 1_200, "the window's paging average");
        assert_eq!(value["headroom_min_mb_30s"], 4_000, "the window's lowest headroom");
        assert_eq!(value["avail_mb"], 1_300, "the newest available memory");
        assert_eq!(value["waited_ms"], 1_500, "how long it waited");
        assert!(value["reason"].is_null(), "an admission has no reason");
        assert!(!line.contains('\n'), "one line");
    }

    #[test]
    fn an_admitted_command_runs_its_steps_and_logs_the_admission() {
        let mut memory = FakeMemory::steady(8_000, 16_000, 100);
        let request = Request::new("cargo xtask check", "worktree");
        let steps = vec![Step::cargo("version", ["--version"])];
        let order = Order::UntilOneFails;
        let (ran, out, log) = run_scratch("guard-admit", &mut memory, &request, steps, order);
        assert_eq!(ran, Ran::Steps(vec![("version".to_owned(), true)]), "cargo --version passed");
        assert!(ran.passed(), "every step passed");
        assert!(out.contains("compile jobs"), "it says what it was admitted with: {out}");
        assert!(log.contains("\"event\":\"admitted\""), "the admission is logged: {log}");
        assert!(
            log.contains("\"waited_ms\":") && !log.contains("\"waited_ms\":null"),
            "with how long it waited: {log}"
        );
    }

    #[test]
    fn a_refused_command_exits_75_and_logs_the_refusal() {
        // Paging far over the default slot-0 limit for longer than the wait, so slot 0 is never
        // admitted.
        let busy = MemorySample { avail_mb: 8_000, headroom_mb: 16_000, paging_kb_s: 90_000 };
        let mut memory = FakeMemory::new(std::iter::repeat_n(busy, 2_000));
        let request =
            Request::new("cargo xtask check", "worktree").wait_max(Duration::from_secs(60));
        let steps = vec![Step::cargo("never", ["--version"])];
        let order = Order::UntilOneFails;
        let (ran, out, log) = run_scratch("guard-refuse", &mut memory, &request, steps, order);
        assert_eq!(ran, Ran::NoSlot, "no slot within a minute");
        assert!(!ran.passed(), "a refusal is not a pass");
        assert!(out.contains("exit code 75"), "it says why it stops: {out}");
        assert!(log.contains("\"event\":\"refused\""), "the refusal is logged: {log}");
        assert!(log.contains("\"event\":\"waiting\""), "and the waits before it: {log}");
    }

    #[test]
    fn a_desktop_step_runs_only_while_nobody_else_holds_the_desktop() {
        let scratch = ScratchGit::new("guard-desktop");
        let store = machine(&scratch);
        let holder = Holder {
            pid: std::process::id(),
            worktree: "worktree".to_owned(),
            command: "cargo xtask desktop-lock --hold".to_owned(),
            started_ms: 0,
        };
        let run = |labels: &[&str]| {
            let mut memory = FakeMemory::steady(8_000, 16_000, 100);
            let request =
                Request::new("cargo xtask test", "worktree").wait_max(Duration::from_secs(60));
            let step = |label: &&str| Step {
                desktop: *label == "desktop",
                ..Step::cargo(label, ["--version"])
            };
            let steps = labels.iter().map(step).collect();
            let (ran, out, _) = run_at(&store, &mut memory, &request, steps, Order::UntilOneFails);
            (ran, out)
        };
        let passed = |label: &str| (label.to_owned(), true);
        let held = slots::try_take(store.root(), slots::DESKTOP, &holder).unwrap().unwrap();
        for (labels, expected) in [
            (&["desktop"][..], Ran::NoSlot),
            (&["rest", "desktop", "after"], Ran::CutShort(vec![passed("rest")])),
        ] {
            let (ran, out) = run(labels);
            assert_eq!(ran, expected, "{out}");
            assert!(out.contains("running `cargo xtask desktop-lock --hold`"), "{out}");
            assert!(out.contains("exit code 75"), "it says why it stops: {out}");
        }
        drop(held);
        let (ran, out) = run(&["rest", "desktop"]);
        assert_eq!(ran, Ran::Steps(vec![passed("rest"), passed("desktop")]), "{out}");
        assert!(!slots::is_held(store.root(), slots::DESKTOP).unwrap(), "it is free again");
    }

    #[test]
    fn a_failed_step_stops_the_rest_unless_asked_to_keep_going() {
        let steps = || {
            vec![
                Step::cargo("bad", ["no-such-cargo-command-for-xtask"]),
                Step::cargo("good", ["--version"]),
            ]
        };
        let mut beside = vec![Step::cargo("beside", ["--version"])].into_iter();
        let bad = ("bad".to_owned(), false);
        for (name, order, expected) in [
            ("one fails", Order::UntilOneFails, vec![bad.clone()]),
            ("all", Order::All, vec![bad.clone(), ("good".to_owned(), true)]),
            ("side by side", Order::ThenSideBySide(&mut beside, Duration::MAX), vec![bad]),
        ] {
            let mut memory = FakeMemory::steady(8_000, 16_000, 100);
            let request = Request::new("cargo xtask ci", "worktree");
            let (ran, _, _) = run_scratch("guard-steps", &mut memory, &request, steps(), order);
            assert_eq!(ran, Ran::Steps(expected), "{name}");
        }
        assert_eq!(beside.len(), 1, "what runs side by side waits for the steps before it");
    }
}
