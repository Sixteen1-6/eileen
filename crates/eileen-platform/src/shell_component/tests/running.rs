//! The component on a thread of its own: it draws, hears, is opened again and ends with the
//! run.

use super::*;

/// A component running on a thread of the test's own, and the ends the test holds.
struct Running {
    core: Arc<Core>,
    effects: Arc<Mutex<(VecDeque<Effect>, Option<Waker>)>>,
    stop: Stop,
    drawn: Receiver<TrayState>,
    presses: Arc<Mutex<Option<AskSink>>>,
    dropped: Arc<AtomicUsize>,
    reports: Reports,
    outcome: Receiver<Result<(), ComponentError>>,
}

/// The component over a shell that opens as `opening` says, its future, and the test's ends.
fn made(
    mut opening: impl FnMut(Shell) -> Result<Shell, PlatformError> + Send + 'static,
    spawn: SpawnThread,
) -> (Running, impl Future<Output = Done>) {
    let core = Core::with_room(9);
    let (draw, drawn) = sync_channel(64);
    let (dropped, presses) = (Arc::new(AtomicUsize::new(0)), Arc::new(Mutex::new(None)));
    let (reports, stop) = (Reports::default(), Stop::default());
    let (hold, drops) = (Arc::clone(&presses), Arc::clone(&dropped));
    let shell = component(ShellParts {
        open: Box::new(move |ask| {
            *hold.lock().unwrap() = Some(ask);
            let mut shell = Shell::new(&Arc::default());
            (shell.drawn, shell.dropped) = (Some(draw.clone()), Arc::clone(&drops));
            opening(shell)
        }),
        spawn,
        report: reporter(&reports),
        mute: controls(),
    });
    assert_eq!(shell.name(), "shell");
    assert_eq!(shell.accepts(), [EffectFamily::Notify, EffectFamily::Hud]);
    let effects = Arc::default();
    let ctx = ComponentCtx {
        inputs: Box::new(Queue(Arc::clone(&core))),
        effects: Box::new(Effects { queue: Arc::clone(&effects) }),
        data_dir: "data".into(),
        session: SessionId::from_parts(1, 1),
        shutdown: Box::new(stop.clone()),
    };
    let (_never, outcome) = sync_channel(1);
    let running = Running { core, effects, stop, drawn, presses, dropped, reports, outcome };
    (running, shell.start(ctx))
}

type Done = Result<(), ComponentError>;

fn running(opening: impl FnMut(Shell) -> Result<Shell, PlatformError> + Send + 'static) -> Running {
    let (mut running, future) = made(opening, spawn);
    let mut future = Box::pin(future);
    let (done, outcome) = sync_channel(1);
    running.outcome = outcome;
    let _runs = eileen_stdx::thread::spawn_named("test-executor", move || {
        let (bell, rung) = sync_channel(1);
        let waker = Waker::from(Arc::new(Bell(bell)));
        loop {
            if let Poll::Ready(result) = future.as_mut().poll(&mut Context::from_waker(&waker)) {
                return done.send(result).unwrap();
            }
            rung.recv_timeout(SOON).unwrap();
        }
    })
    .unwrap();
    running
}

impl Running {
    fn core_says(&self, mic: MicState) {
        let mut held = self.effects.lock().unwrap();
        held.0.push_back(hud(mic).body);
        if let Some(waker) = held.1.take() {
            waker.wake();
        }
    }

    fn ends(&self) {
        self.stop.trigger();
        assert_eq!(self.outcome.recv_timeout(SOON), Ok(Ok(())), "it ends cleanly");
    }
}

#[test]
fn a_started_shell_draws_hears_and_is_gone_when_the_component_ends() {
    let run = running(Ok);
    assert_eq!(run.drawn.recv_timeout(SOON).unwrap().tooltip, "Eileen is starting");
    run.core_says(MicState::Muted);
    assert!(run.drawn.recv_timeout(SOON).unwrap().muted, "the core's mute");
    for _press in 0..2 {
        run.presses.lock().unwrap().as_ref().unwrap()(UserInput::ToggleMute);
    }
    // Which of them may unmute hangs on the real second since the drawing: the desk's tests say.
    assert_eq!(run.core.heard().len(), 2, "both reach the core at once");
    assert_eq!(run.dropped.load(Ordering::SeqCst), 0, "still there");
    run.ends();
    assert_eq!(run.dropped.load(Ordering::SeqCst), 1, "icon and hotkey went before it ended");
}

#[test]
fn a_press_the_full_queue_refused_arrives_by_itself() {
    let run = running(Ok);
    assert!(run.drawn.recv_timeout(SOON).is_ok(), "the shell is up");
    run.core.make_room(0);
    run.presses.lock().unwrap().as_ref().unwrap()(UserInput::SetMute(true));
    assert_eq!(run.core.heard(), [], "refused");
    run.core.make_room(1);
    assert_eq!(run.core.hears(), [UserInput::SetMute(true)], "with no other press or snapshot");
    run.ends();
}

#[test]
fn a_run_whose_shell_does_not_start_goes_on() {
    let (opened, openings) = sync_channel(1);
    let run = running(move |_shell| {
        opened.send(()).unwrap();
        Err(NO_TASKBAR)
    });
    openings.recv_timeout(SOON).unwrap();
    run.core_says(MicState::Muted);
    assert!(run.outcome.try_recv().is_err(), "the component takes its effects until shutdown");
    run.ends();
    assert!(run.drawn.try_recv().is_err(), "nothing is drawn");
    assert_eq!(*run.reports.lock().unwrap(), [ShellReport::NotStarted(NO_TASKBAR)]);
}

#[test]
fn a_thread_that_does_not_start_is_told_and_the_run_goes_on() {
    let (run, future) = made(Ok, |_name, _work| Err(io::Error::from(io::ErrorKind::OutOfMemory)));
    let mut future = Box::pin(future);
    let mut cx = Context::from_waker(Waker::noop());
    run.core_says(MicState::Muted);
    assert!(future.as_mut().poll(&mut cx).is_pending(), "the component outlives its thread");
    assert!(run.effects.lock().unwrap().0.is_empty(), "and still takes its effects");
    run.stop.trigger();
    assert_eq!(future.as_mut().poll(&mut cx), Poll::Ready(Ok(())), "until shutdown");
    let reports = run.reports.lock().unwrap().clone();
    let why = PlatformError::io(THREAD, &io::Error::from(io::ErrorKind::OutOfMemory));
    assert_eq!(reports, [ShellReport::NotStarted(why)]);
}

#[test]
fn a_shell_that_panics_leaves_the_run_going() {
    let run = running(|_shell| panic!("the shell's thread"));
    assert!(run.drawn.recv_timeout(SOON).is_err(), "it is gone");
    assert!(run.outcome.try_recv().is_err(), "the component is not");
    run.ends();
}

#[test]
fn a_component_dropped_before_its_end_takes_the_shell_with_it() {
    let (run, future) = made(Ok, spawn);
    let mut future = Box::pin(future);
    let first = future.as_mut().poll(&mut Context::from_waker(Waker::noop()));
    assert!(first.is_pending(), "it runs");
    assert!(run.drawn.recv_timeout(SOON).is_ok(), "with its tray");
    drop(future);
    while run.drawn.recv_timeout(SOON).is_ok() {}
    assert_eq!(run.dropped.load(Ordering::SeqCst), 1, "an aborted run leaves no icon behind");
}

#[test]
fn a_shell_slow_to_go_holds_no_worker_of_the_runtime() {
    let (release, held) = sync_channel(1);
    let mut held = Some(Mutex::new(held));
    let slow = move |mut shell: Shell| {
        shell.held = held.take();
        Ok(shell)
    };
    let (run, future) = made(slow, spawn);
    let mut future = Box::pin(future);
    let (bell, rung) = sync_channel(1);
    let waker = Waker::from(Arc::new(Bell(bell)));
    let mut cx = Context::from_waker(&waker);
    assert!(future.as_mut().poll(&mut cx).is_pending(), "it runs");
    assert!(run.drawn.recv_timeout(SOON).is_ok(), "with its tray");
    run.stop.trigger();
    rung.recv_timeout(SOON).unwrap();
    assert!(future.as_mut().poll(&mut cx).is_pending(), "it waits, and gives the worker back");
    release.send(()).unwrap();
    rung.recv_timeout(SOON).unwrap();
    assert_eq!(future.as_mut().poll(&mut cx), Poll::Ready(Ok(())), "woken once the shell is gone");
    assert_eq!(run.dropped.load(Ordering::SeqCst), 1, "gone");
}

#[test]
fn the_component_ends_after_its_thread() {
    static OVER: AtomicUsize = AtomicUsize::new(0);
    let (run, future) = made(Ok, |name, work| {
        eileen_stdx::thread::spawn_named(name, move || {
            work();
            // Time enough for a component that did not join it to end first.
            (0..1_000).for_each(|_| std::thread::yield_now());
            OVER.store(1, Ordering::SeqCst);
        })
    });
    let mut future = Box::pin(future);
    let mut cx = Context::from_waker(Waker::noop());
    run.stop.trigger();
    while future.as_mut().poll(&mut cx).is_pending() {
        std::thread::yield_now();
    }
    assert_eq!(OVER.load(Ordering::SeqCst), 1, "the thread it started has ended");
}
