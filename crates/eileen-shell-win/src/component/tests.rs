//! The component on a real desktop: what another process posts reaches the core's queue, and
//! nothing of the shell is left when the component has ended.

use std::future::{Future, pending, poll_fn};
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::task::{Context, Poll, Wake, Waker};
use std::time::Duration;

use eileen_contracts::core_io::{Effect, Input, UserInput};
use eileen_contracts::ids::{Envelope, SessionId};
use eileen_contracts::ports::{
    Backpressure, ComponentCtx, EffectSource, InputSink, ShutdownSignal,
};

use super::component;
use crate::WinShell;
use crate::ffi::window::outsider;

/// Longer than the shell takes to start or stop, so a test that waits this long has failed.
const SOON: Duration = Duration::from_secs(10);

struct Queue(SyncSender<Input>);

impl InputSink for Queue {
    fn send(&self, input: Envelope<Input>) -> Result<(), Backpressure> {
        self.0.try_send(input.body).map_err(|_| Backpressure { capacity: 1 })
    }
}

/// A core that sends nothing.
struct Silent;

impl EffectSource for Silent {
    fn recv(&mut self) -> Pin<Box<dyn Future<Output = Option<Envelope<Effect>>> + Send + '_>> {
        Box::pin(pending())
    }
}

/// Read whenever the component is polled, which the test does by hand.
struct Stop(Arc<AtomicBool>);

impl ShutdownSignal for Stop {
    fn wait(&self) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        Box::pin(poll_fn(|_cx| {
            if self.0.load(Ordering::SeqCst) { Poll::Ready(()) } else { Poll::Pending }
        }))
    }
}

struct Bell(SyncSender<()>);

impl Wake for Bell {
    fn wake(self: Arc<Self>) {
        // A bell nobody has answered yet need not ring again.
        let _rung = self.0.try_send(());
    }
}

#[test]
fn the_component_runs_the_shell_and_leaves_nothing_of_it() {
    let (queue, heard) = sync_channel(1);
    let stop = Arc::new(AtomicBool::new(false));
    let mut run = component().start(ComponentCtx {
        inputs: Box::new(Queue(queue)),
        effects: Box::new(Silent),
        data_dir: "data".into(),
        session: SessionId::from_parts(1, 1),
        shutdown: Box::new(Stop(Arc::clone(&stop))),
    });
    let (bell, rung) = sync_channel(1);
    let waker = Waker::from(Arc::new(Bell(bell)));
    let mut cx = Context::from_waker(&waker);
    assert!(run.as_mut().poll(&mut cx).is_pending(), "it runs until shutdown");
    // Posted until one arrives: there is no tray window to post to before the first drawing.
    let muted = (0..100).find_map(|_| {
        outsider::post_menu_commands();
        heard.recv_timeout(SOON / 100).ok()
    });
    assert_eq!(muted, Some(Input::User(UserInput::SetMute(true))), "nothing vouches for it");
    stop.store(true, Ordering::SeqCst);
    while run.as_mut().poll(&mut cx).is_pending() {
        rung.recv_timeout(SOON).expect("the component's thread ends");
    }
    assert!(!outsider::post_menu_commands(), "the icon's window is gone");
    WinShell::start(|_input| {}).expect("no other shell thread runs in this process");
}
