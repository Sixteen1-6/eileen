//! `AudioThreads`: the threads of a run's streams, on the fake audio server, raised through the
//! fake rtkit on the private bus while they play, and what a child of that process keeps of the
//! `RLIMIT_RTTIME` a registration bounds.

use std::collections::BTreeSet;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eileen_audio_linux::{AudioThreads, CaptureStream, LinuxAudioEndpoints, Lost, RenderStream};
use eileen_audioserver_linux::packet::{RECORD_STREAM_KILLED, REQUEST};
use eileen_audioserver_linux::tagstruct::Value;
use eileen_dbus_linux::testing::PrivateBus;
use eileen_dbus_linux::{Bridge, DEFAULT_DEADLINE};
use eileen_platform::{PlatformError, ThreadTicket};
use eileen_supervisor::watch::with_deadline;
use eileen_supervisor::{ChildClass, ChildSpec, spawn};
use tokio::io::AsyncReadExt as _;
use tokio::sync::mpsc::error::TryRecvError;
use tokio::sync::{Notify, mpsc};
use tokio::time::Instant;

use crate::audio_server::{Client, FakeAudioServer, HEADSET};
use crate::endpoints::{Fakes, OtherThread, SHORT, as_the_fake_schedules, endpoints_on, register};
use crate::rtkit::{Call, DEFAULTS, FakeRtkit, Gate};
use crate::streams::{Capture, DEADLINE, FIRST, Heard, WAIT, capture, serving, speakers};

/// The microphone and the speakers of a run, started, each on a fake server that gives it more
/// sound when the test asks.
struct Playing {
    microphone: (CaptureStream, Heard),
    speakers: (RenderStream, Heard),
    more: [SyncSender<()>; 2],
    _servers: [FakeAudioServer; 2],
}

impl Playing {
    fn start() -> Self {
        let (recorder, player) = (more_on_request(), more_on_request());
        let (stream, heard) = capture(&recorder.0, Capture::Microphone, DEADLINE);
        let microphone = (stream.unwrap(), heard);
        let (stream, heard) = speakers(&player.0);
        let speakers = (stream.unwrap(), heard);
        microphone.0.start(DEADLINE).unwrap();
        speakers.0.start(DEADLINE).unwrap();
        assert_eq!(speakers.1.audio.recv_timeout(WAIT).unwrap().len(), FIRST, "the prebuffer");
        let more = [recorder.1, player.1];
        Self { microphone, speakers, more, _servers: [recorder.0, player.0] }
    }

    /// The kernel ids of its two audio threads.
    fn threads(&self) -> BTreeSet<u64> {
        BTreeSet::from([self.microphone.0.thread_id(), self.speakers.0.thread_id()])
    }

    /// Has the servers give more sound, and waits for both callbacks to take it.
    fn plays_on(&self, when: &str) {
        for more in &self.more {
            more.send(()).unwrap();
        }
        let heard = self.microphone.1.audio.recv_timeout(WAIT);
        assert_eq!(heard, Ok(vec![0.25]), "the microphone hears {when}");
        let filled = self.speakers.1.audio.recv_timeout(WAIT).map(|filled| filled.len());
        assert_eq!(filled, Ok(FIRST), "the speakers play {when}");
    }
}

/// A server whose client gets 10 ms of sound, in or out, each time the sender says so.
fn more_on_request() -> (FakeAudioServer, SyncSender<()>) {
    let (more, asked) = sync_channel::<()>(1);
    let asked = Mutex::new(asked);
    let (server, _sent) = serving(HEADSET, move |client: &mut Client| {
        for () in asked.lock().unwrap().iter() {
            client.audio(&[0.25]);
            client.event(REQUEST, &[Value::U32(u32::try_from(4 * FIRST).unwrap())]);
        }
    });
    (server, more)
}

/// Audio threads raised through `endpoints`, and what each registration answers, as its ticket's
/// task or its error.
fn telling(
    endpoints: LinuxAudioEndpoints,
) -> (AudioThreads, Receiver<Result<&'static str, PlatformError>>) {
    let (tell, told) = sync_channel(4);
    let threads = AudioThreads::raised_by(move |id| {
        let answer = register(&endpoints, id);
        tell.send(answer.as_ref().map(ThreadTicket::task).map_err(Clone::clone)).unwrap();
        answer
    });
    (threads, told)
}

/// The next `count` calls the fake reports.
#[track_caller]
fn next(fakes: &Fakes, calls: &mut mpsc::Receiver<Call>, count: usize) -> Vec<Call> {
    let next = |at| match fakes.next(calls) {
        Ok(Some(call)) => call,
        Ok(None) | Err(_) => panic!("rtkit got {at} calls more, not {count}"),
    };
    (0..count).map(next).collect()
}

#[test]
fn a_runs_microphone_and_speakers_threads_are_registered_once_each_while_they_play() {
    let bus = PrivateBus::start();
    let (fake, mut calls) = FakeRtkit::new(DEFAULTS, None);
    let fakes = Fakes::serve(&bus, fake.clone());
    let endpoints = as_the_fake_schedules(endpoints_on(&bus, DEFAULT_DEADLINE), &fake);
    let (threads, told) = telling(endpoints);
    let playing = Playing::start();
    let ids = playing.threads();
    let raised = ids.iter().map(|id| threads.raise(*id)).collect::<Vec<_>>();
    let asked: BTreeSet<_> = next(&fakes, &mut calls, 2).into_iter().map(realtime).collect();
    assert_eq!(asked, ids, "each stream's own thread, at real-time priority 10");
    playing.plays_on("while its thread is registered");
    assert_eq!(calls.try_recv(), Err(TryRecvError::Empty), "and no other thread");
    // As a host closes: what keeps each thread's priority, and then its stream.
    drop(raised);
    let reverted: BTreeSet<_> = next(&fakes, &mut calls, 2).into_iter().map(reverted).collect();
    assert_eq!(reverted, ids, "each let go of, while its stream is still there");
    let answers = told.try_iter().collect::<Vec<_>>();
    assert_eq!(answers, [Ok("RealtimeKit real-time"), Ok("RealtimeKit real-time")], "once each");
    drop(playing);
}

/// The thread of a request for real time at the priority Eileen asks for.
#[track_caller]
fn realtime(call: Call) -> u64 {
    let Call::Realtime(thread, 10) = call else { panic!("not for real time at 10: {call:?}") };
    thread
}

/// The thread of a call that puts one back.
#[track_caller]
fn reverted(call: Call) -> u64 {
    let Call::HighPriority(thread, 0..) = call else { panic!("not a revert: {call:?}") };
    thread
}

#[test]
fn sound_goes_on_at_normal_priority_whatever_keeps_the_threads_from_more() {
    for lack in ["a refusal", "no rtkit", "no answer in time", "no system bus"] {
        let mut bus = Some(PrivateBus::start());
        let gate = (lack == "no answer in time").then(|| Gate::Realtime(Arc::new(Notify::new())));
        let deadline = if gate.is_some() { SHORT } else { DEFAULT_DEADLINE };
        let (fake, _calls) = FakeRtkit::new(DEFAULTS, gate);
        fake.refuse_realtime.store(true, Ordering::SeqCst);
        fake.refuse_high_priority.store(true, Ordering::SeqCst);
        let served = !matches!(lack, "no rtkit" | "no system bus");
        let _fakes = served.then(|| Fakes::serve(bus.as_ref().unwrap(), fake));
        let (threads, told) = telling(endpoints_on(bus.as_ref().unwrap(), deadline));
        if lack == "no system bus" {
            bus = None;
        }
        let playing = Playing::start();
        let _raised = playing.threads().into_iter().map(|id| threads.raise(id)).collect::<Vec<_>>();
        for _ in 0..2 {
            let answer = told.recv_timeout(2 * WAIT).unwrap();
            assert!(answer.is_err(), "{lack}: {answer:?}");
        }
        playing.plays_on(lack);
        drop(bus);
    }
}

#[test]
fn a_call_that_rtkit_holds_keeps_neither_the_sound_nor_a_close_waiting() {
    let bus = PrivateBus::start();
    let gate = Arc::new(Notify::new());
    let (fake, mut calls) = FakeRtkit::new(DEFAULTS, Some(Gate::Realtime(Arc::clone(&gate))));
    let fakes = Fakes::serve(&bus, fake);
    let threads = AudioThreads::on(Bridge::on_private_bus(&bus).unwrap());
    let playing = Playing::start();
    let started = Instant::now();
    let raised = threads.raise(playing.microphone.0.thread_id());
    let thread = realtime(next(&fakes, &mut calls, 1)[0]);
    playing.plays_on("while rtkit holds its answer");
    drop(raised);
    drop(playing);
    let took = started.elapsed();
    assert!(took < DEFAULT_DEADLINE.budget() / 2, "nothing here waited for rtkit: {took:?}");
    assert_eq!(calls.try_recv(), Err(TryRecvError::Empty), "which still holds it");
    gate.notify_one();
    let late = reverted(next(&fakes, &mut calls, 1)[0]);
    assert_eq!(late, thread, "a priority that comes after the close is let go of");
}

#[test]
fn a_stream_opened_again_after_its_device_went_is_registered_again_and_the_old_thread_is_not() {
    let bus = PrivateBus::start();
    let (fake, mut calls) = FakeRtkit::new(DEFAULTS, None);
    let fakes = Fakes::serve(&bus, fake.clone());
    let endpoints = as_the_fake_schedules(endpoints_on(&bus, DEFAULT_DEADLINE), &fake);
    let (threads, told) = telling(endpoints);
    let (server, _sent) = serving(HEADSET, |client| client.event(RECORD_STREAM_KILLED, &[]));
    let open = || {
        let (stream, heard) = capture(&server, Capture::Microphone, DEADLINE);
        let stream = stream.unwrap();
        let raised = threads.raise(stream.thread_id());
        assert_eq!(told.recv_timeout(2 * WAIT), Ok(Ok("RealtimeKit real-time")));
        stream.start(DEADLINE).unwrap();
        assert_eq!(heard.lost.recv_timeout(WAIT), Ok(Lost::Gone), "its device goes");
        (stream.thread_id(), raised, stream)
    };
    let (first, raised, stream) = open();
    assert_eq!(realtime(next(&fakes, &mut calls, 1)[0]), first, "the first stream's thread");
    drop(raised);
    assert_eq!(reverted(next(&fakes, &mut calls, 1)[0]), first, "let go of");
    drop(stream);

    let (second, _raised, _stream) = open();
    assert_eq!(realtime(next(&fakes, &mut calls, 1)[0]), second, "the next stream's, in its turn");

    let _raised = threads.raise(first);
    let gone = PlatformError::NotFound { what: "a thread of this process" };
    assert_eq!(told.recv_timeout(2 * WAIT), Ok(Err(gone)), "a thread that has ended is no thread");
    assert_eq!(calls.try_recv(), Err(TryRecvError::Empty), "which rtkit is not asked for");
}

/// Prints the shell's own limit on real-time CPU time, then, once it has used more CPU time than
/// that without a call that blocks, how much, in hundredths of a second, and its scheduling policy:
/// fields 14 and 15, user and system time, and 41 of `proc_pid_stat(5)`.
const BUSY: &str = r#"
while read -r line; do
    case $line in "Max realtime timeout"*) echo "$line" ;; esac
done < /proc/self/limits
used=0
while [ "$used" -lt 25 ]; do
    read -r stat < /proc/self/stat
    set -- $stat
    used=$((${14} + ${15}))
done
echo "used $used policy ${41}"
"#;

/// The bound a registration sets is the process's and its children's, `claude` among them. It counts
/// a thread under a real-time policy alone, which a child does not get: rtkit grants it with
/// `SCHED_RESET_ON_FORK`, and no child starts from an audio thread.
#[test]
fn a_child_started_after_a_registration_keeps_its_limit_and_is_not_harmed_by_it() {
    let bus = PrivateBus::start();
    let (fake, mut calls) = FakeRtkit::new(DEFAULTS, None);
    let fakes = Fakes::serve(&bus, fake);
    let (threads, told) = telling(endpoints_on(&bus, DEFAULT_DEADLINE));
    let audio = OtherThread::start();
    let _raised = threads.raise(audio.id);
    assert_eq!(told.recv_timeout(2 * WAIT), Ok(Ok("RealtimeKit real-time")));
    assert_eq!(realtime(next(&fakes, &mut calls, 1)[0]), audio.id);

    let mut spec = ChildSpec::new("test.sh", "/bin/sh").args(["-c", BUSY]);
    spec.class = ChildClass::Tool;
    let run = async {
        let mut child = spawn(&spec).unwrap();
        let mut said = String::new();
        child.take_stdout().unwrap().read_to_string(&mut said).await.unwrap();
        (said, child.wait().await.unwrap())
    };
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let ran = runtime.block_on(async { with_deadline("sh", Duration::from_secs(20), run).await });
    let (said, status) = ran.unwrap();
    assert!(status.success(), "more CPU time than the bound ends no child: {status}, {said}");
    let lines: Vec<Vec<&str>> =
        said.lines().map(|line| line.split_whitespace().collect()).collect();
    assert_eq!(
        lines[0],
        ["Max", "realtime", "timeout", "200000", "200000", "us"],
        "the bound rtkit asked for, 200 ms, in the child too"
    );
    assert_eq!(lines[1][2..], ["policy", "0"], "SCHED_OTHER, which the bound does not count");
}
