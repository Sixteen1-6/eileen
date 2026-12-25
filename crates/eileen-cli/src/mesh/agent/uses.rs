//! Which uses of a tool Eileen let run, so that one that ran all the same is seen.
//!
//! The CLI asks Eileen about each use before it, by the hook in the settings of its session. A
//! policy on the computer can switch that hook off (`disableAllHooks`, `allowManagedHooksOnly` and
//! `allowedHttpHookUrls` in its managed settings), and then nothing asks: the CLI runs the tools of
//! a coding job by itself.
//!
//! - **What ran has to be what was let run**, by the answer to the hook or by a yes to the CLI's own
//!   question. So a use that was refused, or that still waits for a yes, must not have run either.
//! - **Only a result without an error says that a tool ran.** What was refused has one with an
//!   error. So has a tool that does not exist or gets a wrong input, and the CLI sees that before
//!   it asks a hook.
//! - **The oldest is forgotten** when too many have no result, whose results must have been lost: the
//!   CLI runs ten at once.
//!
//! # Prior art
//!
//! Rashomon (390731ad80) compares the ids of all results in the CLI's transcript with those that its
//! hook recorded, once somebody asks for a report. Here each result is compared as it comes, and
//! with what was let run. Others read the CLI's settings instead, which come from many places: a
//! healthy file does not say that a session uses it, as Kontext (3d790bf144) says itself.

use std::collections::VecDeque;

use super::permits::logged;

/// The most uses that have no result, of those that were let run and of those that were told of.
pub(super) const MAX_USES: usize = 256;

/// The uses of an agent that have no result yet, by the vendor's ids, the oldest first.
#[derive(Debug, Default)]
pub(super) struct Uses {
    let_run: VecDeque<String>,
    /// What the session told of, each with its tool's name for the log.
    told: VecDeque<(String, String)>,
}

/// A tool ran that Eileen had not let run.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Unasked {
    /// Its name for the log, if the session told of the use.
    pub(super) tool: Option<String>,
}

impl Uses {
    /// The session tells that it uses `tool`, which may come before the hook asks or after.
    pub(super) fn told(&mut self, id: &str, tool: &str) {
        remember(&mut self.told, (id.to_owned(), logged(tool).to_owned()));
    }

    /// Eileen lets a use run. It says so twice of one that the CLI asks for by itself as well, in its
    /// own bypass.
    pub(super) fn may_run(&mut self, id: String) {
        if !self.let_run.contains(&id) {
            remember(&mut self.let_run, id);
        }
    }

    /// A use has its result, without an error if it is `ok`. Gives what ran, if that was not let
    /// run.
    pub(super) fn done(&mut self, id: &str, ok: bool) -> Option<Unasked> {
        let told = self.told.iter().position(|(told, _)| told == id);
        let tool = told.and_then(|at| self.told.remove(at)).map(|(_, tool)| tool);
        let let_run = self.let_run.iter().position(|let_run| let_run == id);
        let let_run = let_run.and_then(|at| self.let_run.remove(at)).is_some();
        (ok && !let_run).then_some(Unasked { tool })
    }
}

fn remember<T>(all: &mut VecDeque<T>, one: T) {
    if all.len() >= MAX_USES {
        all.pop_front();
    }
    all.push_back(one);
}
