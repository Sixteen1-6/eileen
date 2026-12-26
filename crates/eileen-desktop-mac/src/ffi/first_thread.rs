//! The process's first thread, the only one on which `AppKit` tells of the screens. It hears that they
//! changed only while it takes the events that the system sends the process.

use std::ffi::c_void;
use std::io;
use std::panic::resume_unwind;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use eileen_platform::PlatformError;
use eileen_stdx::thread::spawn_named;

use super::cf::{Owned, Ref};
use super::objc::{Object, Pool, class, messages, method};

/// Whether the first thread takes events, or is about to.
static LISTENS: AtomicBool = AtomicBool::new(false);

/// How many questions wait for the first thread.
static WAITING: AtomicU8 = AtomicU8::new(0);

/// The most questions that wait for it. It answers one within a millisecond or so, and gets no more
/// while it hangs.
const MOST: u8 = 8;

/// `NSPoint`.
#[repr(C)]
struct Point {
    x: f64,
    y: f64,
}

messages! {
    GIVES: fn() -> Object;
    DOES: fn();
    TAKES: fn(Object);
    TAKES_AT_START: fn(Object, u8);
    IS_SET: fn(isize) -> u8;
    NEXT: fn(usize, Object, Object, u8) -> Object;
    MAKES: fn(usize, Point, usize, f64, isize, Object, i16, isize, isize) -> Object;
}

// CoreGraphics/CGSession.h.
#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGSessionCopyCurrentDictionary() -> Ref;
}

// CoreFoundation/CFRunLoop.h.
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFRunLoopDefaultMode: Object;
}

// dispatch/queue.h and pthread.h, in libSystem, which every process links.
unsafe extern "C" {
    /// What `dispatch_get_main_queue` gives the address of.
    static _dispatch_main_q: c_void;
    fn dispatch_async_f(queue: *const c_void, context: *mut c_void, work: Work);
    fn pthread_main_np() -> i32;
}

/// A `dispatch_function_t`.
type Work = unsafe extern "C" fn(*mut c_void);

/// Something for the first thread to do.
type Task = Box<dyn FnOnce() + Send>;

/// Does `work` on a thread of its own, and gives what comes of it. Meanwhile this thread, the first of
/// the process, takes the system's events, so that it can tell of the screens as they are.
///
/// The process counts as an app from then on, with neither an icon in the Dock nor menus, and never
/// comes to the front. One with no way to a screen, such as one over SSH, does `work` alone.
///
/// # Errors
///
/// When the system starts no thread, or when this is not the first one.
pub fn beside_the_screens<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> io::Result<T> {
    if !is_here() {
        return Err(io::Error::other("only the process's first thread hears of the screens"));
    }
    let Some(app) = start() else { return Ok(work()) };
    LISTENS.store(true, Ordering::Release);
    let worker = spawn_named("desktop", move || {
        let _end = End;
        work()
    });
    let worker = worker.inspect_err(|_| LISTENS.store(false, Ordering::Release))?;
    while LISTENS.load(Ordering::Acquire) {
        take_event(app);
    }
    worker.join().or_else(|panic| resume_unwind(panic))
}

/// The one `NSApplication` of the process, ready for events, or `None` when it has no way to a screen.
fn start() -> Option<Object> {
    /// `NSApplicationActivationPolicyProhibited`.
    const PROHIBITED: isize = 2;
    // AppKit ends a process that has no way to the screen.
    // SAFETY: it takes nothing. The dictionary is the caller's.
    Owned::new(unsafe { CGSessionCopyCurrentDictionary() })?;
    let _pool = Pool::new();
    let app = app()?;
    // SAFETY: the app, which answers whether it has this policy now.
    let _is_set = unsafe { IS_SET(app, method(c"setActivationPolicy:"), PROHIBITED) };
    // SAFETY: the app, on the first thread.
    unsafe { DOES(app, method(c"finishLaunching")) };
    Some(app)
}

/// The one `NSApplication` of the process, which lives as long as that.
fn app() -> Option<Object> {
    // SAFETY: `NSApplication` has this method.
    let app = unsafe { GIVES(class(c"NSApplication")?, method(c"sharedApplication")) };
    (!app.is_null()).then_some(app)
}

/// Waits for the next event and gives it to `AppKit`.
fn take_event(app: Object) {
    let _pool = Pool::new();
    let Some(date) = class(c"NSDate") else { return };
    // SAFETY: `NSDate` has this method.
    let never = unsafe { GIVES(date, method(c"distantFuture")) };
    let next = method(c"nextEventMatchingMask:untilDate:inMode:dequeue:");
    // SAFETY: a constant that the framework sets as it loads.
    let mode = unsafe { kCFRunLoopDefaultMode };
    // SAFETY: the app, on the first thread, a mask of every event, a date, a mode, and a `BOOL` that has
    // the event taken off the queue.
    let event = unsafe { NEXT(app, next, usize::MAX, never, mode, 1) };
    if !event.is_null() {
        // SAFETY: the app, and an event of its own.
        unsafe { TAKES(app, method(c"sendEvent:"), event) };
    }
}

/// Has the first thread take no more events when it goes, also when a panic has it go.
struct End;

impl Drop for End {
    fn drop(&mut self) {
        LISTENS.store(false, Ordering::Release);
        wake();
    }
}

/// Ends the first thread's wait for an event with one that means nothing.
fn wake() -> Option<()> {
    /// `NSEventTypeApplicationDefined`.
    const OURS: usize = 15;
    const NOWHERE: Point = Point { x: 0.0, y: 0.0 };
    let _pool = Pool::new();
    let make = c"otherEventWithType:location:modifierFlags:timestamp:windowNumber:context:subtype:\
        data1:data2:";
    let (events, app) = (class(c"NSEvent")?, app()?);
    // SAFETY: `NSEvent` has this method, for an event of this type and with nil for no context.
    let event =
        unsafe { MAKES(events, method(make), OURS, NOWHERE, 0, 0.0, 0, null_mut(), 0, 0, 0) };
    // SAFETY: the app, which takes an event from any thread.
    unsafe { TAKES_AT_START(app, method(c"postEvent:atStart:"), event, 1) };
    Some(())
}

/// Has the first thread answer `question`, within `patience`. A process whose first thread does not
/// listen has no answer.
pub(super) fn ask<T: Send + 'static>(
    call: &'static str,
    patience: Duration,
    question: impl FnOnce() -> T + Send + 'static,
) -> Result<T, PlatformError> {
    // One that does not listen may be in a process with no way to a screen, which `AppKit` would end.
    if !LISTENS.load(Ordering::Acquire) {
        return Err(PlatformError::Unavailable { what: "what only the first thread knows" });
    }
    if is_here() {
        return Ok(question());
    }
    let late = PlatformError::DeadlineExceeded { call };
    let more = |waiting: u8| (waiting < MOST).then_some(waiting + 1);
    if WAITING.try_update(Ordering::AcqRel, Ordering::Acquire, more).is_err() {
        return Err(late);
    }
    let (gives, answer) = mpsc::sync_channel(1);
    let task: Task = Box::new(move || {
        // Nobody may wait for it any more.
        let _sent = gives.try_send(question());
        WAITING.fetch_sub(1, Ordering::AcqRel);
    });
    let task = Box::into_raw(Box::new(task)).cast();
    // SAFETY: the first thread's queue, and a box that `run` takes back once.
    unsafe { dispatch_async_f(&raw const _dispatch_main_q, task, run) };
    answer.recv_timeout(patience).map_err(|_| late)
}

/// Does the task that `ask` has put into `task`.
///
/// # Safety
///
/// `task` is a `Box<Task>` that nobody else has.
unsafe extern "C" fn run(task: *mut c_void) {
    // SAFETY: the caller's promise.
    let task = unsafe { Box::from_raw(task.cast::<Task>()) };
    task();
}

fn is_here() -> bool {
    // SAFETY: it takes nothing.
    unsafe { pthread_main_np() == 1 }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use eileen_platform::PlatformError;

    use super::{ask, beside_the_screens};

    /// A test never runs on the first thread, which waits for all of them and takes no events.
    #[test]
    fn a_process_whose_first_thread_does_not_listen_has_no_answer() {
        let answer = ask("test", Duration::ZERO, || ());
        assert!(matches!(answer, Err(PlatformError::Unavailable { .. })), "{answer:?}");
        assert!(beside_the_screens(|| ()).is_err());
    }
}
