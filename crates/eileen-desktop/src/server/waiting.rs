//! `desktop_wait_for`. [`Wait`] says what it needs next, and this gets it: the list of the windows,
//! a read of the one whose elements are waited for, or time.
//!
//! - **A read runs beside the lists,** so an app that is slow to answer does not hide the window of
//!   an error that opens meanwhile. It is searched on its own thread and before its long texts are
//!   cut.
//! - **A look that fails is no end.** The app may come back, and so may a window from another
//!   desktop. What failed last is told when the time is up. But a refusal ends the wait, and so does
//!   a platform that hangs, since every further question would cost another thread.
//! - **Only the last read is kept for the caller,** because a wait can take dozens of them and a
//!   caller has room for four.

use std::sync::Arc;
use std::time::Duration;

use eileen_contracts::core_io::Rung;
use eileen_contracts::ids::MonoTime;
use eileen_contracts::jobs::{CallOrigin, ObservedSource};
use eileen_contracts::tools::desktop::{DesktopWaitFor, WaitForOutput, WaitMatch};
use eileen_platform::{Deadline, PlatformError};
use eileen_rt::task;
use tokio::task::JoinHandle;
use tokio::time::sleep;

use super::inside::seen_in;
use super::{Failure, Reply, Shared, lock, words};
use crate::snapshots::Read;
use crate::tree::{self, WHOLE_WINDOW};
use crate::wait::{Check, Doubt, Sight, Wait};

/// How many elements an answer shows of the one that was waited for, itself among them.
const SHOWN: u16 = 20;

/// What a read brought.
struct Look {
    hwnd: i64,
    /// What is kept of it.
    read: Read,
    sight: Sight,
}

/// The looks of a wait.
#[derive(Default)]
struct Looks {
    /// The read under way, with its beginning.
    under_way: Option<(MonoTime, JoinHandle<Result<Look, Failure>>)>,
    /// The last read that succeeded, of this window.
    last: Option<(i64, Read)>,
    /// Why the last read failed, if it did.
    no_read: Option<Failure>,
    /// Why the last list failed, if it did.
    no_list: Option<Failure>,
    /// Whether one ever succeeded.
    is_listed: bool,
}

/// How a wait ended.
enum End {
    Matched { condition: u8, found: WaitMatch, at_first: bool },
    TimedOut { after_ms: u32, doubts: Vec<(u8, Doubt)> },
}

impl Shared {
    pub(super) async fn wait_for(
        self: &Arc<Self>,
        caller: CallOrigin,
        call: DesktopWaitFor,
    ) -> Result<Reply, Failure> {
        let after_ms = call.timeout_ms;
        let mut wait = Wait::start(call, self.now())?;
        let mut looks = Looks::default();
        let end = loop {
            let now = self.now();
            match wait.check(now) {
                Check::Matched { condition, found, at_first } => {
                    break End::Matched { condition, found, at_first };
                }
                Check::TimedOut => match looks.no_list.take_if(|_| !looks.is_listed) {
                    Some(failure) => return Err(failure),
                    None => break End::TimedOut { after_ms, doubts: wait.doubts() },
                },
                Check::Cannot(cannot) => return Err(cannot.into()),
                Check::List => {
                    let windows = self.apart(|shared| Ok(shared.desk.windows()?)).await;
                    let windows = may_come_back(windows)?;
                    wait.list(now, self.now(), windows.as_deref().ok());
                    looks.is_listed |= windows.is_ok();
                    looks.no_list = windows.err();
                }
                Check::Read { hwnd } => {
                    let (shared, search) = (Arc::clone(self), wait.search());
                    let read = async move {
                        let look = move |shared: &Self| {
                            let at = shared.now();
                            let (window, tree) = shared.read(hwnd, WHOLE_WINDOW, Deadline::UIA)?;
                            let sight = search.look(&window, &tree);
                            Ok(Look { hwnd, read: shared.to_keep(&window, tree, at), sight })
                        };
                        shared.apart(look).await
                    };
                    looks.under_way = Some((now, task::spawn("desktop.wait_read", read)));
                }
                Check::Reading => looks.next(&mut wait, || self.now()).await?,
                Check::Until(time) => {
                    let pause = Duration::from_nanos(time.0.saturating_sub(now.0));
                    tokio::select! {
                        next = looks.next(&mut wait, || self.now()) => next?,
                        () = sleep(pause) => {}
                    }
                }
            }
        };
        self.apart(move |shared| shared.waited(&caller, end, looks)).await
    }

    /// The answer to a wait that ended.
    fn waited(&self, caller: &CallOrigin, mut end: End, looks: Looks) -> Result<Reply, Failure> {
        let Looks { last, no_read, no_list, .. } = looks;
        let last = last.map(|(hwnd, read)| {
            (hwnd, lock(&self.snapshots).keep(caller, hwnd, read.clone()), read)
        });
        let seen = if let End::Matched { found: WaitMatch::Window(window), .. } = &mut end {
            let window = std::slice::from_mut(window);
            let _screens = self.desk.note_screens(window);
            self.seen(window, false)
        } else {
            let read = last.as_ref().map(|(_, _, read)| read);
            read.map_or((Some(ObservedSource::Tree), Rung::Uia), seen_in)
        };
        let mut text = match &end {
            End::Matched { condition, found, at_first } => {
                let mut read = last.iter().flat_map(|(_, _, read)| &read.tree.nodes);
                let can_be_hidden = read.any(|node| tree::can_hide_rows(&node.info));
                words::happened(*condition, found, *at_first, can_be_hidden)
            }
            End::TimedOut { after_ms, doubts } => {
                let failed =
                    [("look into the window", &no_read), ("list of the windows", &no_list)];
                let failed =
                    failed.into_iter().filter_map(|(look, why)| Some((look, why.as_ref()?)));
                words::nothing_happened(*after_ms, doubts, &failed.collect::<Vec<_>>())
            }
        };
        if let Some((hwnd, id, read)) = &last {
            text += &match &end {
                End::Matched { found: WaitMatch::Element(element), .. } => {
                    tree::excerpt((*hwnd, *id), &read.tree, element.index, SHOWN)?
                }
                End::Matched { .. } | End::TimedOut { .. } => words::kept(*hwnd, *id),
            };
        }
        let (condition, matched) = match end {
            End::Matched { condition, found, .. } => (Some(condition), Some(found)),
            End::TimedOut { .. } => (None, None),
        };
        let output = WaitForOutput {
            matched,
            condition,
            snapshot_id: last.as_ref().map(|(_, id, _)| *id),
            truncated: last.is_some_and(|(_, _, read)| read.tree.truncated),
        };
        Reply::new(text, &output, seen)
    }
}

impl Looks {
    /// Waits for the end of the read under way, and tells the wait what came of it. It never ends
    /// when there is none.
    async fn next(&mut self, wait: &mut Wait, now: impl Fn() -> MonoTime) -> Result<(), Failure> {
        let Some((began, look)) = &mut self.under_way else { return std::future::pending().await };
        let (began, look) = (*began, look.await.unwrap_or(Err(Failure::Broken)));
        self.under_way = None;
        let (last, sight, no_read) = match may_come_back(look)? {
            Ok(Look { hwnd, read, sight }) => (Some((hwnd, read)), Some(sight), None),
            Err(failure) => (self.last.take(), None, Some(failure)),
        };
        (self.last, self.no_read) = (last, no_read);
        wait.read(began, now(), sight);
        Ok(())
    }
}

/// What a look brought, if another one can bring more than its failure.
pub(super) fn may_come_back<T>(look: Result<T, Failure>) -> Result<Result<T, Failure>, Failure> {
    let failure = match look {
        Ok(look) => return Ok(Ok(look)),
        Err(failure) => failure,
    };
    let is_final = matches!(
        failure,
        Failure::Refused(_)
            | Failure::Slow
            | Failure::Broken
            | Failure::Platform(PlatformError::Refused { .. } | PlatformError::Unavailable { .. })
    );
    if is_final { Err(failure) } else { Ok(Err(failure)) }
}
