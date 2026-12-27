//! The two pipes to the core, and the threads that read and write them.

use std::io::{self, BufRead as _, BufReader, Read, Write as _};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TryRecvError, sync_channel};
use std::time::Duration;

use eileen_contracts::hud::HudInput;
use eileen_platform::PlatformError;
use eileen_platform::hud::{FakeHudSurface, HudEvent, HudSurface, HudWaker, Screen, TextMeasure};
use eileen_stdx::clock::ManualClock;
use eileen_stdx::thread::spawn_named;
use eileen_trace::names;
use eileen_trace::test_support::capture;

use super::{click_on, long, numbered, reasons, says, surface};
use crate::draw::Frame;
use crate::process::{
    RunError, STATES, read_lines, read_states, run, run_and_leave_within, write_lines,
};
use crate::protocol::{LineError, MAX_LINE_BYTES, decode_input, decode_state, encode_state};
use crate::session::tests::{at, muted, state};

/// A surface that another thread looks at: it hands over every frame so far before each wait, and
/// what that thread has happen comes in the next one.
struct Watched {
    fake: FakeHudSurface,
    waits: SyncSender<Vec<Frame>>,
    happens: Receiver<HudEvent>,
}

impl HudSurface for Watched {
    fn text(&self) -> Rc<dyn TextMeasure> {
        self.fake.text()
    }

    fn screen(&self) -> Screen {
        self.fake.screen()
    }

    fn full_screen(&self) -> bool {
        self.fake.full_screen()
    }

    fn double_click(&self) -> Duration {
        self.fake.double_click()
    }

    fn draw(&mut self, frame: &Frame) -> Result<(), PlatformError> {
        self.fake.draw(frame)
    }

    fn hide(&mut self) -> Result<(), PlatformError> {
        self.fake.hide()
    }

    fn wait(&mut self, timeout: Option<Duration>) -> Result<HudEvent, PlatformError> {
        self.fake.events.extend(self.happens.try_iter());
        self.waits.try_send(self.fake.frames.clone()).unwrap();
        self.fake.wait(timeout)
    }

    fn waker(&self) -> HudWaker {
        self.fake.waker()
    }
}

/// A guard against a hang, never a measurement.
const HANG: Duration = Duration::from_secs(20);

#[test]
fn the_hud_runs_on_two_pipes_until_the_core_closes_its_own() {
    let (from_core, mut core_says) = io::pipe().unwrap();
    let (core_hears, to_core) = io::pipe().unwrap();
    let (waits, waited) = sync_channel(16);
    let (user, happens) = sync_channel(1);
    let surface = Watched { fake: surface(), waits, happens };
    let wake = surface.waker();
    let core = spawn_named("test-core", move || {
        // What it has drawn once it waits with this many frames.
        let drawn = |count: usize| loop {
            let frames: Vec<Frame> = waited.recv_timeout(HANG).unwrap();
            if frames.len() == count {
                return frames;
            }
        };
        let _nothing = drawn(0);
        core_says.write_all(&numbered(7, &state())).unwrap();
        let mute = click_on(&drawn(1)[0], &HudInput::Mute);
        let mut core_hears = BufReader::new(core_hears);
        let mut heard = Vec::new();
        core_hears.read_until(b'\n', &mut heard).unwrap();
        assert_eq!(heard, b"{\"v\":1,\"took\":7}\n");
        user.try_send(mute).unwrap();
        wake();
        heard.clear();
        core_hears.read_until(b'\n', &mut heard).unwrap();
        let line = decode_input(&heard).unwrap();
        assert_eq!((line.input, line.physical), (HudInput::Mute, true));
        core_says.write_all(&encode_state(&muted()).unwrap()).unwrap();
        assert!(says(&drawn(2)[1], "Muted"));
        drop(core_says);
        heard.clear();
        core_hears.read_to_end(&mut heard).unwrap();
        assert_eq!(heard, b"", "the HUD closed its end, and nobody clicked again");
    });
    // Each click arrives as it is made, even when what writes them keeps some back.
    let to_core = io::BufWriter::new(to_core);
    let (ended, ends) = sync_channel(1);
    let hung = move || ended.try_send(()).unwrap();
    let clock = ManualClock::new(at(0));
    run_and_leave_within(HANG, || Ok(surface), from_core, to_core, &clock, hung).unwrap();
    core.unwrap().join().unwrap();
    // It is dropped and was never called.
    assert_eq!(ends.recv_timeout(HANG), Err(RecvTimeoutError::Disconnected));
}

/// When Eileen crashes, nobody is left to end a HUD that hangs with its last picture on the screen.
#[test]
fn a_hud_whose_windows_hang_ends_once_the_core_is_gone() {
    let (from_core, mut core_says) = io::pipe().unwrap();
    let (tell, draws) = sync_channel(1);
    let (go_on, until) = sync_channel::<()>(0);
    let mut surface = surface();
    surface.on_draw = Box::new(move || {
        tell.try_send(()).unwrap();
        assert_eq!(until.recv_timeout(HANG), Err(RecvTimeoutError::Disconnected));
    });
    let (ended, ends) = sync_channel(1);
    let core = spawn_named("test-core", move || {
        core_says.write_all(&numbered(1, &state())).unwrap();
        draws.recv_timeout(HANG).unwrap();
        // More than the core says to it until it would end the HUD, which can take 30 seconds.
        for seq in 2..60 {
            core_says.write_all(&numbered(seq, &state())).unwrap();
        }
        assert_eq!(ends.try_recv(), Err(TryRecvError::Empty), "the core would end it");
        drop(core_says);
        ends.recv_timeout(HANG).unwrap();
        drop(go_on);
    });
    let (now, hung) = (Duration::ZERO, move || ended.try_send(()).unwrap());
    let clock = ManualClock::new(at(0));
    run_and_leave_within(now, || Ok(surface), from_core, io::sink(), &clock, hung).unwrap();
    core.unwrap().join().unwrap();
}

/// The system may not answer while they are made, and then nothing else in the process goes on.
#[test]
fn a_hud_that_hangs_as_it_makes_its_windows_ends_once_the_core_is_gone() {
    let from_core = io::Cursor::new(numbered(1, &state()));
    let (ended, ends) = sync_channel(1);
    let (now, hung) = (Duration::ZERO, move || ended.try_send(()).unwrap());
    let nothing = PlatformError::Unavailable { what: "the screen" };
    let make = || {
        ends.recv_timeout(HANG).unwrap();
        Err::<FakeHudSurface, _>(nothing.clone())
    };
    let clock = ManualClock::new(at(0));
    let error = run_and_leave_within(now, make, from_core, io::sink(), &clock, hung).unwrap_err();
    assert!(matches!(&error, RunError::Surface(why) if *why == nothing), "{error}");
}

/// Hands over `bytes`, and at the next read tells of that and waits for what is to come first.
struct ThenWaits {
    bytes: io::Cursor<Vec<u8>>,
    read: SyncSender<()>,
    until: Receiver<()>,
}

impl Read for ThenWaits {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let count = self.bytes.read(buf)?;
        if count == 0 {
            self.read.try_send(()).unwrap();
            self.until.recv_timeout(HANG).unwrap();
        }
        Ok(count)
    }
}

/// Nobody could be woken for it when it came.
#[test]
fn what_the_core_said_while_the_windows_were_made_shows_as_soon_as_they_are_there() {
    let ((read, is_read), (drawn, until)) = (sync_channel(1), sync_channel(1));
    let bytes = io::Cursor::new(encode_state(&state()).unwrap());
    let from_core = ThenWaits { bytes, read, until };
    let make = || {
        is_read.recv_timeout(HANG).unwrap();
        let mut surface = surface();
        surface.on_draw = Box::new(move || drawn.try_send(()).unwrap());
        Ok(surface)
    };
    run(make, from_core, io::sink(), &ManualClock::new(at(0)), || ()).unwrap();
}

/// The lines that reach the HUD from a core that writes `bytes`, and how often it is woken.
fn lines_of(bytes: Vec<u8>) -> (Vec<Vec<u8>>, usize) {
    let (states, lines) = sync_channel(STATES);
    let (woken, wakes) = sync_channel(STATES);
    let from = Interrupted { from: io::Cursor::new(bytes), next: true };
    read_lines(from, &states, &|| woken.try_send(()).unwrap()).unwrap();
    drop(states);
    (lines.iter().collect(), wakes.try_iter().count())
}

/// A pipe on which a signal interrupts every second read, which then has to be made again.
struct Interrupted<R> {
    from: R,
    next: bool,
}

impl<R: Read> Read for Interrupted<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.next = !self.next;
        if self.next { self.from.read(buf) } else { Err(io::ErrorKind::Interrupted.into()) }
    }
}

#[test]
fn each_line_wakes_the_hud_whatever_ends_it() {
    let (lines, wakes) = lines_of(b"one\ntwo\r\n\nlast".to_vec());
    assert_eq!(lines, [&b"one\n"[..], b"two\r\n", b"\n", b"last"]);
    assert_eq!(wakes, 4);
    assert_eq!(lines_of(Vec::new()), (Vec::new(), 0));
}

#[test]
fn a_line_too_long_is_cut_and_the_next_one_is_whole() {
    let longest = [b"a".repeat(MAX_LINE_BYTES), b"\r\n".to_vec()].concat();
    let over = [b"b".repeat(3 * MAX_LINE_BYTES), b"\n".to_vec()].concat();
    let (lines, wakes) = lines_of([longest.clone(), over, b"next\n".to_vec()].concat());
    assert_eq!(wakes, 3);
    assert_eq!(lines[0], longest);
    assert_eq!(decode_state(&lines[1]), Err(LineError::TooLong { len: MAX_LINE_BYTES + 2 }));
    assert_eq!(lines[2], b"next\n");
    let unended = lines_of(b"c".repeat(MAX_LINE_BYTES + 3)).0;
    assert_eq!(unended.len(), 1, "nothing comes after a line that the pipe's end cut");
}

#[test]
fn nobody_is_woken_for_a_hud_that_is_gone() {
    let (states, lines) = sync_channel(1);
    drop(lines);
    read_lines(&b"one\ntwo\n"[..], &states, &|| panic!("the first line ends it")).unwrap();
}

/// A pipe that its other end broke.
struct Broken;

impl Read for Broken {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        Err(io::ErrorKind::BrokenPipe.into())
    }
}

impl io::Write for Broken {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        Err(io::ErrorKind::BrokenPipe.into())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_pipe_that_breaks_ends_the_states_and_is_logged() {
    let (states, lines) = sync_channel(STATES);
    let (woken, wakes) = sync_channel(STATES);
    let from = b"one\n".chain(Broken);
    // What the HUD finds when it wakes, which it is not again.
    let wake = || woken.try_send(lines.try_recv()).unwrap();
    let ((), log) = capture(|| read_states(from, states, &wake));
    let found: Vec<_> = wakes.try_iter().collect();
    assert_eq!(found, [Ok(b"one\n".to_vec()), Err(TryRecvError::Disconnected)]);
    assert_eq!(reasons(&log, names::HUD_PIPE_BROKEN), ["broken pipe"]);
}

/// As when the core has gone but something else still holds its end of the other pipe. No click
/// would reach the core again.
#[test]
fn the_hud_ends_once_the_core_reads_no_more_clicks() {
    let (silence, core) = io::pipe().unwrap();
    // The HUD tells the core that its pages turn, though nobody clicks. A pipe on Windows holds less
    // than this state, so nothing could write it there before the HUD reads.
    let from_core = io::Cursor::new(encode_state(&long()).unwrap()).chain(silence);
    run(|| Ok(surface()), from_core, Broken, &ManualClock::new(at(0)), || ()).unwrap();
    drop(core);
}

#[test]
fn a_pipe_that_the_core_closed_takes_no_more_clicks() {
    let (click, clicks) = sync_channel(2);
    click.try_send(b"one\n".to_vec()).unwrap();
    click.try_send(b"two\n".to_vec()).unwrap();
    let ((), log) = capture(|| write_lines(Broken, &clicks));
    assert_eq!(clicks.try_iter().count(), 1, "the writer ended with the first");
    assert_eq!(reasons(&log, names::HUD_CLICK_LOST), ["broken pipe"]);
    drop(click);
    let mut written = Vec::new();
    write_lines(&mut written, &clicks);
    assert_eq!(written, b"");
}
