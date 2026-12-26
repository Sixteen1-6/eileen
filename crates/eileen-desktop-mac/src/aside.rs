//! A question that knows no limit, asked on a thread that can be left behind.
//!
//! Core Audio's service answers within some milliseconds, or not at all once it hangs. An app can be
//! told how long it may take ([`crate::patience`]), and that service cannot.

use std::sync::mpsc::{Receiver, TryRecvError, sync_channel};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use eileen_platform::PlatformError;
use eileen_stdx::thread::spawn_named;

/// Where one question is asked at a time. One that hangs keeps its thread for as long, and a second one
/// would only hang beside it.
#[derive(Debug)]
pub(crate) struct Aside {
    place: Mutex<Place>,
    changed: Condvar,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    Free,
    Taken,
    /// By a question whose asker has given up.
    Stuck,
}

/// The place of a question, free again when this goes.
struct Hold(&'static Aside);

impl Aside {
    pub(crate) const fn new() -> Self {
        Self { place: Mutex::new(Place::Free), changed: Condvar::new() }
    }

    /// The answer to a question, or an error that names `call` when there is none within `wait`. Whoever
    /// comes while another one is out waits as long for their turn, and not at all for one that hangs.
    pub(crate) fn ask<T: Send + 'static>(
        &'static self,
        call: &'static str,
        wait: Duration,
        question: impl FnOnce() -> T + Send + 'static,
    ) -> Result<T, PlatformError> {
        let late = PlatformError::DeadlineExceeded { call };
        let Some(hold) = self.take(wait) else { return Err(late) };
        let (tell, told) = sync_channel(1);
        let thread = spawn_named("eileen-aside", move || {
            let _left_behind = tell.send(question());
            drop(hold);
        });
        drop(thread.map_err(|error| PlatformError::io(call, &error))?);
        told.recv_timeout(wait).ok().or_else(|| self.give_up(&told)).ok_or(late)
    }

    fn take(&'static self, wait: Duration) -> Option<Hold> {
        let waits = |place: &mut Place| *place == Place::Taken;
        let waited = self.changed.wait_timeout_while(self.lock(), wait, waits);
        let mut place = waited.unwrap_or_else(PoisonError::into_inner).0;
        let is_free = *place == Place::Free;
        if is_free {
            *place = Place::Taken;
        }
        drop(place);
        is_free.then(|| Hold(self))
    }

    /// Tells the others that a question hangs, unless its answer has come by now. That comes before the
    /// place is free, so without one it is this question that has the place.
    fn give_up<T>(&self, told: &Receiver<T>) -> Option<T> {
        let mut place = self.lock();
        let answer = told.try_recv();
        if matches!(answer, Err(TryRecvError::Empty)) {
            *place = Place::Stuck;
            self.changed.notify_all();
        }
        drop(place);
        answer.ok()
    }

    fn lock(&self) -> MutexGuard<'_, Place> {
        self.place.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        *self.0.lock() = Place::Free;
        self.0.changed.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::sync_channel;
    use std::time::Duration;

    use eileen_platform::PlatformError;
    use eileen_stdx::thread::spawn_named;

    use super::{Aside, Place};

    const LATE: PlatformError = PlatformError::DeadlineExceeded { call: "say it" };
    const HOUR: Duration = Duration::from_secs(3_600);

    #[test]
    fn one_that_hangs_keeps_nobody_waiting_and_no_second_one_hangs_beside_it() {
        static SERVICE: Aside = Aside::new();
        let (comes_back, hangs) = sync_channel::<()>(1);
        let silent = SERVICE.ask("say it", Duration::from_millis(1), move || hangs.recv().is_ok());
        assert_eq!(silent, Err(LATE));
        assert_eq!(SERVICE.ask("say it", HOUR, || 7), Err(LATE));
        comes_back.send(()).unwrap();
        drop(SERVICE.changed.wait_while(SERVICE.lock(), |place| *place != Place::Free).unwrap());
        assert_eq!(SERVICE.ask("say it", HOUR, || 7), Ok(7));
    }

    #[test]
    fn whoever_comes_meanwhile_has_their_turn_or_hears_that_the_first_one_hangs() {
        static SERVICE: Aside = Aside::new();
        // Most times the other one waits by then, and not every time.
        for hangs in [false, true].repeat(20) {
            let hold = SERVICE.take(HOUR).unwrap();
            let (comes, came) = sync_channel(1);
            let other = spawn_named("other", move || {
                comes.send(()).unwrap();
                SERVICE.ask("say it", HOUR, || 7)
            });
            came.recv().unwrap();
            if hangs {
                let (_tell, told) = sync_channel::<u8>(1);
                assert_eq!(SERVICE.give_up(&told), None);
            } else {
                drop(hold);
            }
            let second = other.unwrap().join().unwrap();
            assert_eq!(second, if hangs { Err(LATE) } else { Ok(7) });
        }
    }

    #[test]
    fn an_answer_at_the_last_moment_counts() {
        static SERVICE: Aside = Aside::new();
        let _hold = SERVICE.take(HOUR).unwrap();
        let (tell, told) = sync_channel(1);
        tell.send(7).unwrap();
        assert_eq!(SERVICE.give_up(&told), Some(7));
        assert_eq!(*SERVICE.lock(), Place::Taken);
    }

    #[test]
    fn a_question_that_breaks_off_leaves_the_place_free() {
        static SERVICE: Aside = Aside::new();
        let broken = SERVICE.ask::<()>("say it", HOUR, || panic!("it breaks off"));
        assert_eq!(broken, Err(LATE));
        assert_eq!(SERVICE.ask("say it", HOUR, || 7), Ok(7));
    }
}
