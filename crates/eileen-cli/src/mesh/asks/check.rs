//! The system's check of the person: when its window opens and goes, and what its end means for the
//! request that it was for. That of the bypass mode opens and ends in `bypass`.
//!
//! - **One is open at most**, and it is for what stands here. Whatever ends that takes it back.
//! - **One that was taken back means nothing any more**, however it ends. Until its window has gone
//!   no other opens.
//! - **None opens for a terminal that is gone**: the line that says so comes first, and has to get
//!   out.

use std::time::Duration;

use eileen_contracts::mesh::WantNeed;
use eileen_platform::{CheckAnswer, CheckBy, CheckWords};

use super::answer::{Answer, Yes};
use super::marks::Cover;
use super::words::{came_to_nothing, sentence, unasked};
use super::{Ask, Asks, Key, Out};
use crate::wiring::person::Unasked;

pub(super) const OPENS: &str = "This computer now asks whether it is you. Until you answer it, you can still \
                     type `no` here.";
pub(super) const IS_OPEN: &str = "This computer asks you already. Answer it, or type `no` here.";

/// The system's check that is open.
#[derive(Debug)]
pub(super) struct Check {
    pub(super) of: CheckOf,
    /// Whether it was taken back, and only its window has to go.
    pub(super) back: bool,
}

/// What its window says that a yes is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum CheckOf {
    /// So much of one request.
    Request(Key, Yes),
    /// The bypass mode.
    Mode,
}

impl Asks {
    /// Opens the system's check for the request that stands, or gives the line why it does not.
    pub(super) fn opens_check(&mut self, key: Key, yes: Yes, out: &mut impl Out) -> Option<String> {
        if let Some(check) = &self.check {
            return Some(if check.back { closing(yes) } else { IS_OPEN.to_owned() });
        }
        let ask = self.open.iter().find(|ask| ask.key == key)?;
        let words = match sentence(&ask.who, &ask.request, yes) {
            Ok(words) => words,
            Err(error) => return Some(still_waits(&unasked(&Unasked::System(error)), ask, yes)),
        };
        let finger = ask.request.want.needs.contains(&WantNeed::Finger);
        let by = if finger { CheckBy::Finger } else { CheckBy::Person };
        self.opens(CheckOf::Request(key, yes), words, by, out);
        None
    }

    /// Opens the system's window with these words. None is there.
    pub(super) fn opens(
        &mut self,
        of: CheckOf,
        words: CheckWords,
        by: CheckBy,
        out: &mut impl Out,
    ) {
        // First, since no window is to open for a terminal that is gone by now.
        self.say(OPENS, out);
        if !self.nobody {
            out.check(words, by);
            self.check = Some(Check { of, back: false });
        }
    }

    /// The system's check has `ended`, and its window has gone.
    pub(super) fn checked(
        &mut self,
        ended: Result<CheckAnswer, Unasked>,
        now: Duration,
        out: &mut impl Out,
    ) {
        // The mode may be over since. Whatever else is due comes after what the person did, or the
        // mode could let through what they have just said no to.
        self.watches(now, out);
        match self.check.take() {
            Some(Check { of: CheckOf::Mode, back: false }) => self.mode_is_checked(ended, now, out),
            Some(Check { of: CheckOf::Request(key, yes), back: false }) => {
                self.request_is_checked(&key, yes, ended, now, out);
            }
            Some(Check { back: true, .. }) | None => {}
        }
        self.goes_on(now, out);
    }

    /// The check of the request that stands has `ended`.
    fn request_is_checked(
        &mut self,
        key: &Key,
        yes: Yes,
        ended: Result<CheckAnswer, Unasked>,
        now: Duration,
        out: &mut impl Out,
    ) {
        match ended {
            Ok(CheckAnswer::Allowed) => {
                self.forgets_noes(&key.agent);
                if self.has_what_else_it_needs(key, now, out) {
                    self.sends(key, Answer::Yes(yes), now, out);
                }
            }
            Ok(CheckAnswer::Denied) => self.sends(key, Answer::No(None), now, out),
            ended => {
                let ask = self.open.iter().find(|ask| ask.key == *key);
                if let (Some(why), Some(ask)) = (came_to_nothing(ended), ask) {
                    let line = still_waits(&why, ask, yes);
                    self.say(&line, out);
                }
            }
        }
    }

    /// Whether the person's yes is all that the request of `key` needs yet. One that the bypass mode
    /// has to let through as well is put on record here.
    fn has_what_else_it_needs(&mut self, key: &Key, now: Duration, out: &mut impl Out) -> bool {
        let Some(at) = self.open.iter().position(|ask| ask.key == *key) else { return false };
        let Some(ask) = self.open.get(at) else { return false };
        if !ask.request.want.needs.contains(&WantNeed::Bypass) {
            return true;
        }
        match self.mode.covers(ask, now, out) {
            Cover::Yes(id) => self.is_on_record(at, id, now, out),
            Cover::NotYet { .. } | Cover::No => false,
        }
    }

    /// Takes the open check back.
    pub(super) fn take_back(&mut self, out: &mut impl Out) {
        if let Some(check) = self.check.as_mut().filter(|check| !check.back) {
            check.back = true;
            out.take_back();
        }
    }
}

/// The system's check of this yes came to nothing, for this reason.
fn still_waits(why: &str, ask: &Ask, yes: Yes) -> String {
    format!("{why} {} still waits: type `{}` to try again, or `no`.", ask.who, yes.word())
}

/// The window of a check that was taken back has not gone yet, so this yes opens none.
pub(super) fn closing(yes: Yes) -> String {
    let word = yes.word();
    format!("The last question of this computer is still closing. Type `{word}` again in a moment.")
}
