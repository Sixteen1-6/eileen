//! The runtime's ends of a component, held by the test: its effects, its shutdown and its waker.

use std::sync::mpsc::SyncSender;
use std::task::Wake;

use eileen_contracts::ports::{EffectSource, ShutdownSignal};

use super::super::*;

/// Effects the test hands over one by one, until it hangs up.
pub(super) struct Effects {
    pub(super) queue: Arc<Mutex<(VecDeque<Effect>, Option<Waker>)>>,
}

impl EffectSource for Effects {
    fn recv(&mut self) -> Pin<Box<dyn Future<Output = Option<Envelope<Effect>>> + Send + '_>> {
        Box::pin(poll_fn(|cx| {
            let mut held = self.queue.lock().unwrap();
            held.1 = Some(cx.waker().clone());
            held.0.pop_front().map_or(Poll::Pending, |body| {
                Poll::Ready(Some(Envelope {
                    seq: 1,
                    at: WallTime(0),
                    mono: MonoTime(0),
                    ctx: TraceCtx::default(),
                    body,
                }))
            })
        }))
    }
}

#[derive(Clone, Default)]
pub(super) struct Stop(Arc<Mutex<(bool, Option<Waker>)>>);

impl Stop {
    pub(super) fn trigger(&self) {
        let mut held = self.0.lock().unwrap();
        held.0 = true;
        if let Some(waker) = held.1.take() {
            waker.wake();
        }
    }
}

impl ShutdownSignal for Stop {
    fn wait(&self) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        Box::pin(poll_fn(|cx| {
            let mut held = self.0.lock().unwrap();
            held.1 = Some(cx.waker().clone());
            if held.0 { Poll::Ready(()) } else { Poll::Pending }
        }))
    }
}

pub(super) struct Bell(pub(super) SyncSender<()>);

impl Wake for Bell {
    fn wake(self: Arc<Self>) {
        // A bell that has rung and was not answered yet need not ring again.
        let _rung = self.0.try_send(());
    }
}
