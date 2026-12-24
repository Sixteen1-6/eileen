//! Processes as a test draws them, in place of the kernel's: [`Table`] holds them by id, and
//! forks, runs programs and exits as the kernel does.

use std::collections::BTreeMap;
use std::io;

use rustix::io::Errno;

use super::Leader;
use super::lineage::{Kernel, Place, Run, place};
use crate::ffi::Kin;

/// The core's id and number in every table, and launchd's.
pub(super) const CORE: u32 = 500;
pub(super) const LAUNCHD: u32 = 1;
/// The coalitions of the core and of another app.
pub(super) const OURS: u64 = 70;
pub(super) const THEIRS: u64 = 80;

/// One process: its pin, its parent's id now, and its coalition.
#[derive(Clone, Copy)]
pub(super) struct Process {
    pub(super) kin: Kin,
    pub(super) parent: u32,
    pub(super) coalition: u64,
}

/// Processes by id. Each fork gives the next number and version, as the kernel does.
pub(super) struct Table {
    pub(super) processes: BTreeMap<u32, Process>,
    pub(super) next: u64,
    /// How many processes each coalition has had, and how many of them have ended.
    pub(super) counts: BTreeMap<u64, (u64, u64)>,
    /// The runs whose marks are left.
    pub(super) marks: Vec<Run>,
}

impl Kernel for Table {
    fn kin(&self, pid: u32) -> io::Result<Kin> {
        self.process(pid).map(|process| process.kin)
    }

    fn parent(&self, pid: u32) -> io::Result<u32> {
        self.process(pid).map(|process| process.parent)
    }

    fn coalition(&self, pid: u32) -> io::Result<u64> {
        self.process(pid).map(|process| process.coalition)
    }

    fn pids(&self) -> io::Result<Vec<u32>> {
        Ok(self.processes.keys().copied().collect())
    }

    fn had_and_ended(&self, coalition: u64) -> io::Result<(u64, u64)> {
        Ok(self.counts.get(&coalition).copied().unwrap_or_default())
    }
}

impl Table {
    /// launchd alone, as the boot leaves it.
    pub(super) fn booted() -> Self {
        let root = Kin { unique: 1, version: 9, parent: 0, parent_version: 0 };
        let launchd = Process { kin: root, parent: 0, coalition: 1 };
        Self {
            processes: BTreeMap::from([(LAUNCHD, launchd)]),
            next: 100,
            counts: BTreeMap::from([(1, (1, 0))]),
            marks: Vec::new(),
        }
    }

    /// launchd, a terminal it started, and the core, which has left its mark.
    pub(super) fn new() -> Self {
        let mut table = Self::booted();
        table.starts(400, LAUNCHD, THEIRS);
        table.starts(CORE, LAUNCHD, OURS);
        table.marks(CORE);
        table
    }

    fn process(&self, pid: u32) -> io::Result<&Process> {
        self.processes.get(&pid).ok_or_else(|| Errno::SRCH.into())
    }

    fn version(&mut self) -> u32 {
        self.next += 1;
        u32::try_from(self.next).unwrap()
    }

    /// `parent` forks `pid`, which stays in its coalition.
    pub(super) fn forks(&mut self, parent: u32, pid: u32) -> Leader {
        let coalition = self.processes[&parent].coalition;
        self.starts(pid, parent, coalition)
    }

    pub(super) fn starts(&mut self, pid: u32, parent: u32, coalition: u64) -> Leader {
        let version = self.version();
        let forker = self.processes[&parent].kin;
        let kin = Kin {
            unique: self.next,
            version,
            parent: forker.unique,
            parent_version: forker.version,
        };
        self.processes.insert(pid, Process { kin, parent, coalition });
        self.counts.entry(coalition).or_default().0 += 1;
        Leader(kin.unique)
    }

    /// `pid` runs another program: its version changes, and its recorded parent becomes the
    /// one it has now, but not that parent's version.
    pub(super) fn execs(&mut self, pid: u32) {
        let version = self.version();
        let parent = self.processes[&pid].parent;
        let number = self.processes[&parent].kin.unique;
        let process = self.processes.get_mut(&pid).unwrap();
        process.kin.version = version;
        process.kin.parent = number;
        let count = self.counts.get_mut(&process.coalition).unwrap();
        *count = (count.0 + 1, count.1 + 1);
    }

    /// `pid` exits, and its children become launchd's.
    pub(super) fn exits(&mut self, pid: u32) {
        let process = self.processes.remove(&pid).unwrap();
        self.counts.get_mut(&process.coalition).unwrap().1 += 1;
        self.gives(pid, LAUNCHD);
    }

    /// Every child of `from` becomes `to`'s.
    pub(super) fn gives(&mut self, from: u32, to: u32) {
        for process in self.processes.values_mut().filter(|p| p.parent == from) {
            process.parent = to;
        }
    }

    /// The process `pid` leaves its mark as a run of Eileen.
    pub(super) fn marks(&mut self, pid: u32) -> Run {
        let run = Run::of(self, pid).unwrap();
        self.marks.push(run);
        run
    }

    /// Where the core finds the process `pid`, with the marks there are.
    pub(super) fn place(&self, pid: u32, leaders: &[Leader]) -> Place {
        let us = Run::of(self, CORE).unwrap();
        place(self, us, leaders, &self.marks, pid, self.processes[&pid].kin)
    }
}
