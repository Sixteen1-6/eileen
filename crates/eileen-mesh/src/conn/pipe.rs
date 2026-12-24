//! The bytes of one connection each way, and its clock.

use std::collections::VecDeque;
use std::fmt;
use std::time::Duration;

use eileen_contracts::ids::WallTime;
use eileen_stdx::clock::{self, Clock as _};
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};
use tokio::io::{ReadHalf, WriteHalf};
use tokio::time::{Instant, sleep_until, timeout, timeout_at};

use super::{CLOSE_DEADLINE, End};
use crate::link::{Event, HANDSHAKE_DEADLINE, Hello, Line, LinkError, MAGIC, MAX_BODY_BYTES};
use crate::node::GREETING_DEADLINE;

/// What is read at once.
const READ_BYTES: usize = 16 * 1024;
/// How far the time of day may run ahead of the clock before this computer has slept: more than a
/// clock is ever set right by while it runs.
const SLEPT: Duration = Duration::from_secs(5);

pub(super) struct Pipe<S> {
    read: ReadHalf<S>,
    write: WriteHalf<S>,
    buffer: Vec<u8>,
    /// Bytes that were read but belong to the line, which was not there yet.
    early: Vec<u8>,
    out: Vec<u8>,
    /// How many bytes were sent.
    sent: u64,
    /// Where each answer that has not left whole ends, counted in bytes since the start.
    answers: VecDeque<u64>,
    /// Nothing more can be sent. What the other end sent before it left is still read.
    deaf: bool,
    /// Whether the line was given anything.
    answered: bool,
    start: Instant,
    /// The clock and the time of day when they were last read.
    read_at: (Instant, WallTime),
    /// How long this computer slept since the start.
    asleep: Duration,
}

impl<S> fmt::Debug for Pipe<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pipe").field("unsent", &self.out.len()).finish_non_exhaustive()
    }
}

impl<S: AsyncRead + AsyncWrite> Pipe<S> {
    pub(super) fn new(stream: S) -> Self {
        let (read, write) = tokio::io::split(stream);
        let start = Instant::now();
        Self {
            read,
            write,
            buffer: vec![0; READ_BYTES],
            early: Vec::new(),
            out: Vec::new(),
            sent: 0,
            answers: VecDeque::new(),
            deaf: false,
            answered: false,
            start,
            read_at: (start, clock::system().wall()),
            asleep: Duration::ZERO,
        }
    }

    /// The time since the connection opened, which is all a line and a talk need.
    ///
    /// Time asleep counts too, though the clock of macOS and Linux stands still meanwhile: the
    /// other end gave up long ago, and an order that arrives only now is one from before.
    pub(super) fn now(&mut self) -> Duration {
        let (clock, day) = (Instant::now(), clock::system().wall());
        let (before, day_before) = std::mem::replace(&mut self.read_at, (clock, day));
        let passed = u64::try_from(day.0.saturating_sub(day_before.0)).unwrap_or(0);
        let ahead = Duration::from_micros(passed).saturating_sub(clock - before);
        if ahead > SLEPT {
            self.asleep = self.asleep.saturating_add(ahead);
        }
        (clock - self.start).saturating_add(self.asleep)
    }

    /// What [`Pipe::now`] was `at`, for others who read the same clock.
    pub(super) fn instant(&self, at: Duration) -> Instant {
        self.start + at.saturating_sub(self.asleep)
    }

    pub(super) const fn unsent(&self) -> usize {
        self.out.len()
    }

    /// What was queued last answers a request of the other end's.
    pub(super) fn answers(&mut self) {
        self.answers.push_back(self.sent.saturating_add(self.out.len() as u64));
    }

    /// How many answers have not left whole.
    pub(super) fn owed(&self) -> usize {
        self.answers.len()
    }

    /// Where to append what is to be sent.
    pub(super) const fn out(&mut self) -> &mut Vec<u8> {
        &mut self.out
    }

    pub(super) fn queue(&mut self, bytes: &[u8]) {
        self.out.extend_from_slice(bytes);
    }

    /// Reads the dialer's hello, before there is a line.
    pub(super) async fn hello(&mut self) -> Result<Hello, End> {
        let until = self.start + HANDSHAKE_DEADLINE;
        let mut received = Vec::new();
        loop {
            if let Some((hello, length)) = Hello::read(&received)? {
                self.early = received.split_off(length);
                return Ok(hello);
            }
            // A whole hello of any length was read above, so there is always more to come.
            debug_assert!(received.len() <= MAGIC.len() + 1 + MAX_BODY_BYTES, "a hello is short");
            let read = timeout_at(until, self.read.read(&mut self.buffer)).await;
            match read.map_err(|_| LinkError::Late)? {
                Ok(length) if length > 0 => {
                    received.extend_from_slice(self.buffer.get(..length).unwrap_or_default());
                }
                Ok(_) | Err(_) => return Err(End::Cut),
            }
        }
    }

    /// Waits until bytes arrive, bytes leave or `until` passes, whichever is first, and gives
    /// `events` what `line` made of them. Dropping the future loses nothing.
    pub(super) async fn step(
        &mut self,
        line: &mut Line,
        until: Option<Duration>,
        events: &mut VecDeque<Event>,
    ) -> Result<(), End> {
        let now = self.now();
        line.tick(now)?;
        if !self.early.is_empty() {
            let early = std::mem::take(&mut self.early);
            return self.received(line, &early, events);
        }
        let wake = [until, line.deadline()].into_iter().flatten().min();
        let wake = self.instant(wake.unwrap_or_else(|| HANDSHAKE_DEADLINE.saturating_add(now)));
        tokio::select! {
            read = self.read.read(&mut self.buffer) => {
                let length = read.map_err(|_| End::Cut)?;
                if length == 0 {
                    return Err(End::Cut);
                }
                let bytes = self.buffer.get(..length).unwrap_or_default().to_vec();
                return self.received(line, &bytes, events);
            }
            written = self.write.write(&self.out), if !self.out.is_empty() && !self.deaf => {
                self.wrote(written);
                return Ok(());
            }
            () = sleep_until(wake) => {}
        }
        let now = self.now();
        Ok(line.tick(now)?)
    }

    /// [`Pipe::step`] before the line is up, when the other end hangs up on whom it refuses.
    pub(super) async fn first(
        &mut self,
        line: &mut Line,
        events: &mut VecDeque<Event>,
    ) -> Result<(), End> {
        let answered = self.answered;
        let stepped = self.step(line, None, events).await;
        if answered && stepped == Err(End::Cut) { Err(End::TurnedAway) } else { stepped }
    }

    fn received(
        &mut self,
        line: &mut Line,
        bytes: &[u8],
        events: &mut VecDeque<Event>,
    ) -> Result<(), End> {
        self.answered = true;
        let now = self.now();
        events.extend(line.receive(bytes, now, &mut self.out)?);
        Ok(())
    }

    /// Takes what one write came to.
    fn wrote(&mut self, written: std::io::Result<usize>) {
        let length = written.unwrap_or(0);
        self.deaf |= length == 0;
        self.out.drain(..length.min(self.out.len()));
        self.sent = self.sent.saturating_add(length as u64);
        while self.answers.front().is_some_and(|end| *end <= self.sent) {
            self.answers.pop_front();
        }
    }

    /// Sends what waits, for at most [`GREETING_DEADLINE`]. Dropping the future loses nothing.
    pub(super) async fn flush(&mut self) -> Result<(), End> {
        let sends = async {
            while !self.out.is_empty() && !self.deaf {
                let written = self.write.write(&self.out).await;
                self.wrote(written);
            }
        };
        timeout(GREETING_DEADLINE, sends).await.map_err(|_| End::Silent)?;
        if self.deaf { Err(End::Cut) } else { Ok(()) }
    }

    /// Sends what waits, closes this end's half and waits for the other end to close its own.
    ///
    /// What it says meanwhile counts for nothing and still has to be read. A TCP connection that
    /// is dropped with something unread, or that gets more later, is reset, and a reset takes back
    /// whatever has not reached the other end yet.
    pub(super) async fn leave(&mut self) {
        let Self { read, write, buffer, out, .. } = self;
        let sends = async {
            while !out.is_empty() {
                match write.write(out).await {
                    Ok(length @ 1..) => drop(out.drain(..length)),
                    // The other end is gone, which is what this end wants too.
                    Ok(_) | Err(_) => return,
                }
            }
            drop(write.shutdown().await);
        };
        let reads = async { while matches!(read.read(buffer).await, Ok(1..)) {} };
        tokio::join!(sends, reads);
    }

    /// [`Pipe::leave`], for at most [`CLOSE_DEADLINE`].
    pub(super) async fn finish(&mut self) {
        drop(timeout(CLOSE_DEADLINE, self.leave()).await);
    }

    /// This computer sleeps for `time`, and its clock stands still.
    #[cfg(test)]
    pub(super) fn sleep(&mut self, time: Duration) {
        self.read_at.1.0 -= i64::try_from(time.as_micros()).unwrap();
    }

    /// Sends bytes past everything else, as a node that keeps no rules would.
    #[cfg(test)]
    pub(super) async fn write_raw(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        self.write.write_all(bytes).await
    }
}
