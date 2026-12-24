//! Futures that run side by side in one task.

use std::future::{Future, poll_fn};
use std::pin::Pin;
use std::task::Poll;

/// Futures that run side by side, each under a name. Whenever one of them wakes all are looked at,
/// so it is for dozens. Dropping it ends what they do, where tasks of their own would go on.
pub(super) struct Several<'a, N, T>(Vec<(N, Running<'a, T>)>);

type Running<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

impl<'a, N, T> Several<'a, N, T> {
    pub(super) const fn new() -> Self {
        Self(Vec::new())
    }

    pub(super) fn push(&mut self, name: N, one: impl Future<Output = T> + Send + 'a) {
        self.0.push((name, Box::pin(one)));
    }

    /// The names of those that still run, the oldest first.
    pub(super) fn names(&self) -> impl ExactSizeIterator<Item = &N> + Clone {
        self.0.iter().map(|(name, _)| name)
    }

    /// Ends the one at `place` in [`Several::names`].
    pub(super) fn end(&mut self, place: usize) {
        if place < self.0.len() {
            drop(self.0.remove(place));
        }
    }

    /// What the next one to finish gives; `None` when none is left. Dropping the future loses
    /// nothing.
    pub(super) async fn next(&mut self) -> Option<T> {
        poll_fn(|context| {
            if self.0.is_empty() {
                return Poll::Ready(None);
            }
            let finished = self.0.iter_mut().enumerate().find_map(|(place, (_, one))| {
                match one.as_mut().poll(context) {
                    Poll::Ready(gives) => Some((place, gives)),
                    Poll::Pending => None,
                }
            });
            let Some((place, gives)) = finished else { return Poll::Pending };
            self.end(place);
            Poll::Ready(Some(gives))
        })
        .await
    }
}
