//! A computer with room for more builds at once beside one with 16 GB, with fake memory and a
//! manual clock against a temporary root: the third slot, who goes first, exclusive work, and
//! guards from before there were more than two slots, which know only slots 0 and 1.

use std::cell::{Cell, RefCell};
use std::time::Duration;

use eileen_buildguard::admission::Reason;
use eileen_buildguard::clock::{Clock, ManualClock};
use eileen_buildguard::guard::NEXT_MAX;
use eileen_buildguard::samples::{Sample, Store};
use eileen_buildguard::slots::{self, Held, Holder, NEXT, Slot};
use eileen_buildguard::{Env, FakeMemory, Refusal, Request, Slots, Ticket, acquire};

use crate::support::{TempRoot, prefill};

/// 2026-10-22T12:00:00Z.
const NOW: u64 = 1_761_134_400_000;

/// One computer: its machine folder, its time, its memory and its processors.
struct Computer {
    root: TempRoot,
    store: Store,
    clock: ManualClock,
    physical_mb: u32,
    cores: u32,
    avail_mb: u32,
    /// The last process id given out: every command that asks is a process of its own.
    last_pid: Cell<u32>,
}

impl Computer {
    /// With 30 s of samples that show `avail_mb` available.
    fn new(name: &str, sold_with_gb: u32, cores: u32, avail_mb: u32) -> Self {
        let root = TempRoot::new(name);
        let store = Store::at(root.path());
        prefill(&store, NOW, avail_mb, avail_mb + 4_096, 100);
        let physical_mb = sold_with_gb * 1_024;
        let (clock, last_pid) = (ManualClock::new(NOW), Cell::new(1_000));
        Self { root, store, clock, physical_mb, cores, avail_mb, last_pid }
    }

    /// 64 GB and 18 logical processors, with 40 GB available.
    fn roomy(name: &str) -> Self {
        Self::new(name, 64, 18, 40_960)
    }

    /// Asks for a slot; `waiting` is called with each reason it reports.
    fn ask(
        &self,
        request: &Request,
        slot_held: Option<String>,
        waiting: &mut dyn FnMut(&Reason),
    ) -> Result<Ticket, Refusal> {
        let mut memory = self.memory();
        let mut report = |reason: &Reason, _: &[Holder]| waiting(reason);
        let mut env = self.env(&mut memory, slot_held, &mut report);
        acquire(request, &mut env)
    }

    /// Asks for a slot for up to `wait_secs`; `meanwhile` is what the rest of the computer does
    /// each time this command sleeps, called with the seconds since the test began.
    fn ask_while(
        &self,
        request: Request,
        wait_secs: u64,
        meanwhile: &mut dyn FnMut(u64),
    ) -> Result<Ticket, Refusal> {
        let clock = Meanwhile { clock: &self.clock, meanwhile: RefCell::new(meanwhile) };
        let mut memory = self.memory();
        let mut report = |_: &Reason, _: &[Holder]| {};
        let env = &mut Env { clock: &clock, ..self.env(&mut memory, None, &mut report) };
        acquire(&request.wait_max(Duration::from_secs(wait_secs)), env)
    }

    fn memory(&self) -> FakeMemory {
        FakeMemory::steady(self.avail_mb, self.avail_mb + 4_096, 100)
            .on_computer_with(self.physical_mb)
    }

    fn env<'a>(
        &'a self,
        memory: &'a mut FakeMemory,
        slot_held: Option<String>,
        report: &'a mut dyn FnMut(&Reason, &[Holder]),
    ) -> Env<'a> {
        self.last_pid.set(self.last_pid.get() + 1);
        Env {
            store: &self.store,
            memory,
            clock: &self.clock,
            free_disk_gb: Some(300),
            logical_cores: Some(self.cores),
            slot_held,
            pid: self.last_pid.get(),
            report,
        }
    }

    /// Asks once, without waiting.
    fn ask_once(&self, request: Request) -> Result<Ticket, Reason> {
        let request = request.wait_max(Duration::ZERO);
        self.ask(&request, None, &mut |_| {}).map_err(|refusal| refusal.reason)
    }

    fn build(&self) -> Result<Ticket, Reason> {
        self.ask_once(Request::new("cargo xtask test", "wt"))
    }

    /// Every slot of a computer with three, held by builds of other processes.
    fn three_builds(&self) -> Vec<Held> {
        let builds = [("build-slot-0", 4_242), ("build-slot-1", 4_243), ("build-slot-2", 4_244)];
        builds.map(|(name, pid)| self.held_by(name, pid)).into()
    }

    fn exclusive(&self) -> Result<Ticket, Reason> {
        self.ask_once(Request::new("cargo xtask test", "wt").exclusive())
    }

    /// The oldest of the samples it began with.
    fn first_sample(&self) -> Sample {
        self.store.samples().unwrap()[0]
    }

    /// Takes `name` as another process would, as `pid`, now.
    fn held_by(&self, name: &str, pid: u32) -> Held {
        self.held_since(name, pid, NOW)
    }

    /// [`Computer::held_by`] for a build that started at `started_ms`.
    fn held_since(&self, name: &str, pid: u32, started_ms: u64) -> Held {
        let (worktree, command) = ("other".to_owned(), "cargo xtask test".to_owned());
        let holder = Holder { pid, worktree, command, started_ms };
        slots::try_take(self.root.path(), name, &holder).unwrap().unwrap()
    }
}

/// A computer's clock on which others act while one command sleeps ([`Computer::ask_while`]).
struct Meanwhile<'a> {
    clock: &'a ManualClock,
    meanwhile: RefCell<&'a mut dyn FnMut(u64)>,
}

impl Clock for Meanwhile<'_> {
    fn now_ms(&self) -> u64 {
        self.clock.now_ms()
    }

    fn mono_ms(&self) -> u64 {
        self.clock.mono_ms()
    }

    fn sleep(&self, duration: Duration) {
        self.clock.sleep(duration);
        (self.meanwhile.borrow_mut())(self.clock.mono_ms() / 1_000);
    }
}

#[test]
fn three_builds_start_at_once_on_64_gb_and_18_cores_and_a_fourth_waits() {
    let mac = Computer::roomy("three");
    let running: Vec<Ticket> = (0..3).map(|_| mac.build().unwrap()).collect();
    let taken: Vec<(Slots, u32)> = running.iter().map(|t| (t.slots(), t.jobs())).collect();
    assert_eq!(
        taken,
        [Slot::Zero, Slot::One, Slot::Two].map(|slot| (Slots::Single(slot), 6)),
        "18 jobs on 18 logical processors, none of them waiting for a peak"
    );
    assert_eq!(mac.build().unwrap_err(), Reason::SlotsTaken, "three slots");
}

#[test]
fn a_third_build_without_room_for_all_three_waits_for_the_peak() {
    // 12 GB covers two whole estimates and the floor, and not a third.
    let mac = Computer::new("no-room", 64, 18, 12_288);
    let _first = mac.build().unwrap();
    let _second = mac.build().unwrap();
    assert_eq!(mac.build().unwrap_err(), Reason::SecondBuildBeforePeak, "as on a small PC");
}

#[test]
fn the_peak_waited_for_is_the_newest_builds() {
    let mac = Computer::new("newest", 64, 18, 12_288);
    mac.clock.advance(Duration::from_secs(5));
    let again = Sample { at_ms: NOW + 5_000, ..mac.first_sample() };
    mac.store.append(&again, &mac.clock).unwrap();
    // Flat memory for 35 s: past the peak for a build that old, and not for one that is new.
    let _old = mac.held_since("build-slot-0", 4_242, NOW - 30_000);
    let new = mac.held_since("build-slot-1", 4_243, NOW);
    assert_eq!(mac.build().unwrap_err(), Reason::SecondBuildBeforePeak, "one is new");
    drop(new);
    let _old_too = mac.held_since("build-slot-1", 4_244, NOW - 30_000);
    assert_eq!(mac.build().unwrap().slots(), Slots::Single(Slot::Two), "both are past it");
}

#[test]
fn a_16_gb_pc_keeps_two_slots_the_peak_and_its_waiting() {
    let pc = Computer::new("small", 16, 22, 12_288);
    let _first = pc.build().unwrap();
    assert_eq!(pc.build().unwrap_err(), Reason::SecondBuildBeforePeak, "even with 12 GB free");
    let _second = pc.held_by("build-slot-1", 4_242);
    let seven = Request::new("cargo xtask test", "wt").wait_max(Duration::from_secs(7));
    let mut in_line = false;
    let refusal = pc
        .ask(&seven, None, &mut |_| in_line |= slots::is_held(pc.root.path(), NEXT).unwrap())
        .unwrap_err();
    assert_eq!(refusal.reason, Reason::SlotsTaken, "no third slot");
    assert_eq!(refusal.waited, Duration::from_secs(10), "it looks every 5 s");
    assert!(!in_line, "and nobody is next in line");
}

#[test]
fn exclusive_work_waits_for_a_build_in_the_third_slot_and_then_holds_every_slot() {
    let mac = Computer::roomy("exclusive");
    let third = mac.held_by("build-slot-2", 4_242);
    assert_eq!(mac.exclusive().unwrap_err(), Reason::SlotsTaken, "slots 0 and 1 are free");
    drop(third);
    // A process that sees more processors may have taken the slot this one does not use.
    let fourth = mac.held_by("build-slot-3", 4_243);
    assert_eq!(mac.exclusive().unwrap_err(), Reason::SlotsTaken, "slots 0 to 2 are free");
    drop(fourth);
    let work = mac.exclusive().unwrap();
    assert_eq!((work.slots(), work.jobs()), (Slots::Exclusive, 8), "alone, with up to 8 jobs");
    for slot in [Slot::Zero, Slot::One, Slot::Two] {
        assert!(slots::is_slot_held(mac.root.path(), slot).unwrap(), "{slot:?} is held");
    }
    assert_eq!(mac.build().unwrap_err(), Reason::SlotsTaken, "no build starts beside it");
    drop(work);
    assert!(!mac.store.slot_held(), "every slot is let go");
}

#[test]
fn an_older_guards_exclusive_work_keeps_the_computer() {
    let mac = Computer::roomy("older-exclusive");
    // It takes slots 0 and 1 under one record and does not know that there is a slot 2.
    let zero = mac.held_by("build-slot-0", 4_242);
    let one = mac.held_by("build-slot-1", 4_242);
    assert_eq!(mac.build().unwrap_err(), Reason::SlotsTaken, "slot 2 is free, and left alone");
    assert!(!mac.root.path().join("build-slot-2.lock").exists(), "nothing was taken, even briefly");
    drop(one);
    let _another = mac.held_by("build-slot-1", 4_243);
    let third = mac.build().unwrap();
    assert_eq!(third.slots(), Slots::Single(Slot::Two), "two builds of its own leave room");
    drop(zero);
}

/// A clock on which two ordinary builds end and an older guard's exclusive work takes their
/// slots at the `at`th look at the time: between any two steps of an admission.
struct ExclusiveStartsAt<'a> {
    mac: &'a Computer,
    looks: Cell<u32>,
    at: u32,
    held: RefCell<Vec<Held>>,
}

impl Clock for ExclusiveStartsAt<'_> {
    fn now_ms(&self) -> u64 {
        self.looks.set(self.looks.get() + 1);
        if self.looks.get() == self.at {
            self.held.borrow_mut().clear();
            let slots = ["build-slot-0", "build-slot-1"];
            *self.held.borrow_mut() = slots.map(|name| self.mac.held_by(name, 9_000)).into();
        }
        self.mac.clock.now_ms()
    }

    fn mono_ms(&self) -> u64 {
        self.mac.clock.mono_ms()
    }

    fn sleep(&self, duration: Duration) {
        self.mac.clock.sleep(duration);
    }
}

#[test]
fn an_older_guards_exclusive_work_that_starts_during_an_admission_keeps_the_computer() {
    let mac = Computer::roomy("older-exclusive-race");
    let request = Request::new("cargo xtask test", "wt").wait_max(Duration::ZERO);
    let mut refused = 0;
    for at in 1..=20 {
        let builds = [("build-slot-0", 4_242), ("build-slot-1", 4_243)];
        let held = RefCell::new(builds.map(|(name, pid)| mac.held_by(name, pid)).into());
        let clock = ExclusiveStartsAt { mac: &mac, looks: Cell::new(0), at, held };
        let mut memory = FakeMemory::steady(40_960, 45_056, 100).on_computer_with(65_536);
        let mut report = |_: &Reason, _: &[Holder]| {};
        let env = &mut Env { clock: &clock, ..mac.env(&mut memory, None, &mut report) };
        let outcome = acquire(&request, env);
        let started = clock.looks.get() >= at;
        assert_eq!(outcome.is_err(), started, "at look {at}, a third build beside it");
        refused += u32::from(started);
    }
    assert!((1..20).contains(&refused), "it started in some of the runs only: {refused}");
}

#[test]
fn a_build_in_the_third_slot_moves_down_when_a_lower_one_is_free() {
    let mac = Computer::roomy("move-down");
    let root = mac.root.path();
    let zero = mac.held_by("build-slot-0", 4_242);
    let _one = mac.held_by("build-slot-1", 4_243);
    let mut third = mac.build().unwrap();
    let pid = mac.last_pid.get();
    let started_with = third.env().into_iter().find(|(k, _)| k == "EILEEN_BUILD_SLOT_HELD");
    let mut memory = FakeMemory::steady(40_960, 45_056, 100);
    let mut report = |_: &Reason, _: &[Holder]| {};
    let mut env = mac.env(&mut memory, None, &mut report);
    third.sample(&mut env);
    assert_eq!(third.slots(), Slots::Single(Slot::Two), "both lower slots are held");
    drop(zero);
    third.sample(&mut env);
    assert_eq!(third.slots(), Slots::Single(Slot::Zero), "at the build's next tick");
    assert_eq!(slots::slot_holder(root, Slot::Zero).unwrap().pid, pid, "its record");
    assert!(!slots::is_slot_held(root, Slot::Two).unwrap(), "slot 2 is let go");
    // The cargo it started before the move still names slot 2 to what runs inside it.
    let inner = Request::new("cargo xtask test", "wt").wait_max(Duration::ZERO);
    let nested = mac.ask(&inner, started_with.map(|(_, held)| held), &mut |_| {}).unwrap();
    assert_eq!(nested.slots(), Slots::Nested, "a nested command reuses the slot after the move");
}

#[test]
fn a_build_that_waits_between_two_cargos_moves_down_too() {
    let mac = Computer::new("move-down-recheck", 64, 24, 40_960);
    let mut lower = mac.three_builds();
    let mut fourth = mac.build().unwrap();
    assert_eq!(fourth.slots(), Slots::Single(Slot::Three), "24 processors have a fourth slot");
    drop(lower.remove(1));
    let mut memory = FakeMemory::steady(40_960, 45_056, 100);
    let mut report = |_: &Reason, _: &[Holder]| {};
    fourth.recheck(&mut mac.env(&mut memory, None, &mut report)).unwrap();
    assert_eq!(fourth.slots(), Slots::Single(Slot::One), "before its next cargo starts");
}

#[test]
fn a_command_refused_for_want_of_a_slot_is_next_in_line_until_it_stops_waiting() {
    let mac = Computer::roomy("next");
    let root = mac.root.path();
    let running: Vec<Ticket> = (0..3).map(|_| mac.build().unwrap()).collect();
    let seven = Request::new("cargo xtask bench", "wt").wait_max(Duration::from_secs(7));
    let mut next = None;
    let refusal = mac.ask(&seven, None, &mut |_| next = slots::holder(root, NEXT)).unwrap_err();
    assert_eq!(next.unwrap().command, "cargo xtask bench", "its place is recorded");
    assert_eq!(refusal.waited, Duration::from_secs(7), "it looks every second");
    assert!(!slots::is_held(root, NEXT).unwrap(), "and gives the place up at the end");
    drop(running);
}

#[test]
fn a_later_command_waits_behind_the_one_next_in_line_for_two_minutes_at_most() {
    let mac = Computer::roomy("behind");
    let first = mac.held_by(NEXT, 4_242);
    let seven = Request::new("cargo xtask test", "wt").wait_max(Duration::from_secs(7));
    let behind = mac.ask(&seven, None, &mut |_| {}).unwrap_err();
    assert_eq!(behind.reason, Reason::InLine, "a slot is free, and not for this one");
    assert_eq!(behind.waited, Duration::from_secs(7), "it looks every second too");
    mac.clock.advance(NEXT_MAX);
    let later = Request::new("cargo xtask test", "wt").wait_max(Duration::from_secs(40));
    let late = mac.ask(&later, None, &mut |_| {}).unwrap();
    assert_eq!(late.slots(), Slots::Single(Slot::Zero), "nobody is held up for longer");
    drop(first);
}

#[test]
fn the_command_next_in_line_keeps_the_samples_from_lapsing() {
    let mac = Computer::roomy("lapse");
    let _running = mac.three_builds();
    let minute = Request::new("cargo xtask test", "wt").wait_max(Duration::from_mins(1));
    let refusal = mac.ask(&minute, None, &mut |_| {}).unwrap_err();
    assert_eq!(refusal.reason, Reason::SlotsTaken, "it waits for a slot and not for samples");
    let taken: Vec<u64> = mac.store.samples().unwrap().iter().map(|s| s.at_ms).collect();
    let widest = taken.windows(2).map(|pair| pair[1] - pair[0]).max().unwrap();
    assert!(widest <= 6_000, "one every 5 s, looked at each second: {widest} ms apart");
}

#[test]
fn a_command_that_memory_refuses_is_not_next_in_line() {
    let mac = Computer::new("memory-refuses", 64, 18, 1_024);
    let _running = mac.held_by("build-slot-0", 4_242);
    let mut in_line = false;
    let request = Request::new("cargo xtask test", "wt").wait_max(Duration::from_secs(40));
    let refusal = mac
        .ask(&request, None, &mut |_| in_line |= slots::is_held(mac.root.path(), NEXT).unwrap())
        .unwrap_err();
    assert!(matches!(refusal.reason, Reason::SecondBuildMemory { .. }), "{refusal}");
    assert!(!in_line, "others may fit where it does not");
}

#[test]
fn a_slot_that_frees_goes_to_the_command_that_waited_first() {
    let mac = Computer::roomy("first-come");
    let mut running = mac.three_builds();
    let mut later = Vec::new();
    let first = mac.ask_while(Request::new("cargo xtask test", "wt"), 10, &mut |second| {
        if second == 3 {
            running.pop();
        }
        later.push(mac.build().unwrap_err());
    });
    assert_eq!(first.unwrap().slots(), Slots::Single(Slot::Two), "the one that waited");
    assert_eq!(later, [Reason::InLine, Reason::InLine, Reason::InLine], "and not a new one");
}

#[test]
fn a_command_whose_two_minutes_are_over_lets_another_be_next() {
    let mac = Computer::roomy("turn-over");
    let mut running = mac.three_builds();
    let mut second = None;
    // The first one goes on waiting, and looks no more once the second one asks.
    let first = mac.ask_while(Request::new("cargo xtask test", "wt"), 121, &mut |at| {
        if at == 121 {
            second = Some(mac.ask_while(Request::new("cargo xtask test", "wt"), 40, &mut |at| {
                if at == 141 {
                    running.pop();
                    assert_eq!(mac.build().unwrap_err(), Reason::InLine, "a new one waits");
                }
            }));
        }
    });
    let second = second.unwrap().unwrap();
    assert_eq!(second.slots(), Slots::Single(Slot::Two), "the slot that freed after 20 s");
    assert_eq!(first.unwrap_err().reason, Reason::SlotsTaken, "every slot is held again");
}

#[test]
fn exclusive_work_that_waits_longer_than_its_turn_is_next_again() {
    let mac = Computer::roomy("next-again");
    let mut long = Some(mac.held_by("build-slot-0", 4_242));
    let mut short: Vec<(u64, Ticket)> = Vec::new();
    let mut started = Vec::new();
    // One build of 150 s, and every second somebody asks for one of 20 s.
    let bench = Request::new("cargo xtask bench", "wt").exclusive();
    let work = mac.ask_while(bench, 600, &mut |at| {
        long.take_if(|_| at >= 150);
        short.retain(|(end, _)| at < *end);
        if let Ok(ticket) = mac.build() {
            short.push((at + 20, ticket));
            started.push(at);
        }
    });
    assert_eq!(work.unwrap().slots(), Slots::Exclusive, "it is not overtaken without end");
    assert_eq!(started, [120, 121], "others start only between its two turns");
    assert_eq!(mac.clock.mono_ms(), 150_000, "it starts when the long build ends");
}

#[test]
fn the_command_next_in_line_gives_its_place_up_when_memory_refuses_it() {
    let mac = Computer::roomy("place-lost");
    let mut running = mac.three_builds();
    let mut in_line = Vec::new();
    let refusal = mac.ask_while(Request::new("cargo xtask test", "wt"), 8, &mut |second| {
        in_line.push((second, slots::is_held(mac.root.path(), NEXT).unwrap()));
        if second == 3 {
            running.pop();
            let tight = Sample { at_ms: NOW + 3_000, avail_mb: 1_024, ..mac.first_sample() };
            mac.store.append(&tight, &mac.clock).unwrap();
        }
    });
    let refusal = refusal.unwrap_err();
    assert!(matches!(refusal.reason, Reason::SecondBuildMemory { .. }), "{refusal}");
    assert_eq!(in_line, [(1, true), (2, true), (3, true), (8, false)], "it looks 5 s later");
}

#[test]
fn the_command_next_in_line_keeps_its_place_while_a_holder_record_is_missing() {
    let mac = Computer::roomy("no-record-yet");
    let mut running = mac.three_builds();
    let mut later = Vec::new();
    let refusal = mac.ask_while(Request::new("cargo xtask test", "wt"), 4, &mut |second| {
        if second == 2 {
            running.pop();
            std::fs::remove_file(mac.root.path().join("build-slot-0.holder")).unwrap();
        }
        later.push(mac.build().unwrap_err());
    });
    assert_eq!(refusal.unwrap_err().reason, Reason::HolderUnknown, "a take in progress");
    assert!(later.iter().all(|reason| *reason == Reason::InLine), "{later:?}");
}

#[test]
fn a_record_left_by_a_killed_command_holds_nobody_back() {
    let mac = Computer::roomy("place-left");
    let record = mac.root.path().join("build-next.holder");
    let place = mac.held_by(NEXT, 4_242);
    let text = std::fs::read(&record).unwrap();
    drop(place);
    std::fs::write(&record, text).unwrap();
    assert!(slots::holder(mac.root.path(), NEXT).is_some(), "as a kill leaves it");
    assert_eq!(mac.build().unwrap().slots(), Slots::Single(Slot::Zero), "its lock is free");
}

#[test]
fn a_command_refused_for_want_of_processors_is_next_in_line_too() {
    let pc = Computer::new("processors", 32, 6, 20_480);
    let _running = pc.build().unwrap();
    let seven = Request::new("cargo xtask test", "wt").wait_max(Duration::from_secs(7));
    let mut in_line = false;
    let refusal = pc
        .ask(&seven, None, &mut |_| in_line = slots::is_held(pc.root.path(), NEXT).unwrap())
        .unwrap_err();
    assert_eq!(refusal.reason, Reason::CoresTaken { cores: 6 }, "it too waits for a build to end");
    assert_eq!(refusal.waited, Duration::from_secs(7), "it looks every second");
    assert!(in_line, "and later ones wait behind it");
}

#[test]
fn a_command_behind_another_leaves_the_samples_to_that_one() {
    let mac = Computer::roomy("behind-unread");
    std::fs::remove_file(mac.root.path().join("machine/memory-samples.jsonl")).unwrap();
    let _first = mac.held_by(NEXT, 4_242);
    assert_eq!(mac.build().unwrap_err(), Reason::InLine, "not refused for want of samples");
    assert!(mac.store.samples().unwrap().is_empty(), "and it takes none");
}
