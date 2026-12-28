//! What the desktop's apps say of their windows: each app's root on the accessibility bus lists
//! them as its children. The apps are asked side by side, so a listing takes as long as the
//! slowest of them, however many are silent.

use std::collections::HashSet;
use std::future::poll_fn;
use std::pin::pin;
use std::task::Poll;
use std::time::Duration;

use eileen_dbus_linux::DbusError;
use tokio::time::{Instant, timeout_at};

use crate::atspi::{Accessible, Atspi, ObjectRef, State};
use crate::known::Place;

/// The most windows of one app that a listing reads.
const WINDOWS_PER_APP: u32 = 64;
/// How many objects of an app are asked at once, each with five calls. The bus refuses a connection
/// that waits for too many answers, so this keeps one app's share of them small, however many
/// windows it says it has. The apps are asked side by side, so their number has no such bound: a
/// desktop full of apps relies on the 50,000 answers that at-spi2-core sets up its bus for, where a
/// bus that nobody set up allows 128.
pub(crate) const AT_ONCE: usize = 8;

/// What one app said: plain data, which a bridge job can answer.
#[derive(Debug, Clone)]
pub(crate) struct AppRead {
    /// Its root, which names the app for as long as it runs.
    pub(crate) root: ObjectRef,
    /// Its process, as the bus's daemon gives it; `None` when the daemon did not say.
    pub(crate) pid: Option<u32>,
    /// Its windows, in its own order; `None` when it did not answer, or not in a way that can be
    /// read, which says nothing of what is on screen.
    pub(crate) windows: Option<Vec<Accessible>>,
}

/// What every app the registry lists says of its windows within `patience`, which begins once the
/// registry has answered, and until `last`: in the registry's order, without the apps that have
/// gone. No registry is [`DbusError::Unavailable`].
pub(crate) async fn read_apps(
    atspi: &Atspi,
    patience: Duration,
    last: Instant,
) -> Result<Vec<AppRead>, DbusError> {
    let mut seen = HashSet::new();
    let roots = atspi.applications().await?.into_iter().filter(|root| seen.insert(root.clone()));
    let until = last.min(Instant::now() + patience);
    Ok(side_by_side(roots.map(|root| read_app(atspi, root, until)))
        .await
        .into_iter()
        .flatten()
        .collect())
}

/// What the app at `root` says until `until`, or `None` for one that has gone. Only the bus says
/// that it has: an app can answer that it has no such object, and still be there.
async fn read_app(atspi: &Atspi, root: ObjectRef, until: Instant) -> Option<AppRead> {
    let process = async || match timeout_at(until, atspi.pid(&root.bus)).await {
        Ok(Err(DbusError::NotFound { .. })) => None,
        said => Some(said.ok().and_then(Result::ok)),
    };
    let pid = process().await?;
    let windows = async {
        let mut windows = windows(atspi, &root).await?;
        atspi.hide_titles(&root, &mut windows, until).await?;
        Ok::<_, DbusError>(windows)
    };
    let windows = timeout_at(until, windows).await.ok().and_then(Result::ok);
    if windows.is_none() {
        process().await?;
    }
    Some(AppRead { root, pid, windows })
}

/// The windows of the app at `root`, at most [`WINDOWS_PER_APP`], without the defunct ones and
/// those that closed since the app listed them. Any other window that cannot be read fails the
/// whole app: a list without it would say that it has closed. An object of another connection is
/// no window of this app, whose process is not that object's.
pub(crate) async fn windows(atspi: &Atspi, root: &ObjectRef) -> Result<Vec<Accessible>, DbusError> {
    let app = atspi.accessible(root).await?;
    let mut seen = HashSet::new();
    let mut objects = atspi.all_children(&app, WINDOWS_PER_APP).await?;
    objects.retain(|object| object.bus == root.bus && seen.insert(object.clone()));
    let mut windows = Vec::with_capacity(objects.len());
    for some in objects.chunks(AT_ONCE) {
        for window in side_by_side(some.iter().map(|object| atspi.accessible(object))).await {
            match window {
                Ok(window) if !window.states.contains(State::DEFUNCT) => windows.push(window),
                Ok(_) | Err(DbusError::NotFound { .. }) => {}
                Err(error) => return Err(error),
            }
        }
    }
    Ok(windows)
}

/// Whether the window at `place` is still among its app's, which is the error when it is not.
pub(crate) async fn still_there(atspi: &Atspi, place: &Place) -> Result<(), DbusError> {
    let gone = DbusError::NotFound { what: "window" };
    match windows(atspi, &place.app).await {
        Ok(windows) if windows.iter().any(|window| window.object == place.object) => Ok(()),
        Ok(_) | Err(DbusError::NotFound { .. }) => Err(gone),
        Err(error) => Err(error),
    }
}

/// What each of `questions` answers, in their order, all asked at once. They end with this
/// future, as tasks of their own would not.
pub(crate) async fn side_by_side<F: Future>(questions: impl Iterator<Item = F>) -> Vec<F::Output> {
    let mut asked: Vec<_> = questions.map(|question| (Box::pin(question), None)).collect();
    let all = poll_fn(|cx| {
        let mut is_waiting = false;
        for (question, answer) in asked.iter_mut().filter(|(_, answer)| answer.is_none()) {
            match question.as_mut().poll(cx) {
                Poll::Ready(said) => *answer = Some(said),
                Poll::Pending => is_waiting = true,
            }
        }
        if is_waiting { Poll::Pending } else { Poll::Ready(()) }
    });
    pin!(all).await;
    asked.into_iter().filter_map(|(_, answer)| answer).collect()
}
