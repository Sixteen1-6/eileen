//! Several requests at once, in the task that asks: whatever it gives up is dropped with it.

use std::future::{Future, poll_fn};
use std::pin::Pin;
use std::task::Poll;

/// Something that is asked for.
pub(super) type Asked<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// What each of `asked` came to, in their order.
pub(super) async fn all<T: Send>(asked: Vec<Asked<'_, T>>) -> Vec<T> {
    let mut asked: Vec<_> = asked.into_iter().map(|one| (one, None)).collect();
    poll_fn(|cx| {
        for (one, answer) in &mut asked {
            if answer.is_none()
                && let Poll::Ready(value) = one.as_mut().poll(cx)
            {
                *answer = Some(value);
            }
        }
        let done = asked.iter().all(|(_, answer)| answer.is_some());
        if done { Poll::Ready(()) } else { Poll::Pending }
    })
    .await;
    asked.into_iter().filter_map(|(_, answer)| answer).collect()
}

/// What the first of `asked` come to: all of them that come to something in the same moment. While
/// none does, and so of none at all, this does not end.
pub(super) async fn first<T: Send>(mut asked: Vec<Asked<'_, T>>) -> Vec<T> {
    poll_fn(|cx| {
        let mut came = Vec::new();
        for one in &mut asked {
            if let Poll::Ready(value) = one.as_mut().poll(cx) {
                came.push(value);
            }
        }
        if came.is_empty() { Poll::Pending } else { Poll::Ready(came) }
    })
    .await
}
