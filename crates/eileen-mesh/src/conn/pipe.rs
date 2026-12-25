//! The bytes of one connection each way, and its clock.

#[cfg(test)]
mod tests;

use std::collections::VecDeque;
use std::fmt;
use std::ops::Range;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};
use tokio::io::{ReadHalf, WriteHalf};
use tokio::time::{sleep_until, timeout, timeout_at};

use super::{CLOSE_DEADLINE, End};
use crate::elapsed::Elapsed;
use crate::link::{Event, HANDSHAKE_DEADLINE, Hello, Line, LinkError, MAGIC, MAX_BODY_BYTES};
use crate::node::GREETING_DEADLINE;

/// What is read at once.
const READ_BYTES: usize = 16 * 1024;

pub(super) struct Pipe<S> {
    read: ReadHalf<S>,
    write: WriteHalf<S>,
    buffer: Vec<u8>,
    /// Bytes that were read but belong to the line, which was not there yet.
    early: Vec<u8>,
    out: Vec<u8>,
    /// How many bytes were sent.
    sent: u64,
    /// Where each answer that has not left whole begins and ends, counted in bytes since the start.
    answers: VecDeque<Range<u64>>,
    /// Nothing more can be sent. What the other end sent before it left is still read.
    deaf: bool,
    /// Whether the line was given anything.
    answered: bool,
    /// Since the connection opened, which is all a line and a talk need. It counts the time asleep:
    /// the other end gave up long ago, and an order that arrives only now is one from before.
    clock: Elapsed,
}

impl<S> fmt::Debug for Pipe<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pipe").field("unsent", &self.out.len()).finish_non_exhaustive()
    }
}

impl<S: AsyncRead + AsyncWrite> Pipe<S> {
    pub(super) fn new(stream: S) -> Self {
        let (read, write) = tokio::io::split(stream);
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
            clock: Elapsed::start(),
        }
    }

    /// The time since the connection opened, awake or asleep.
    pub(super) fn now(&mut self) -> Duration {
        self.clock.now()
    }

    pub(super) const fn unsent(&self) -> usize {
        self.out.len()
    }

    /// Where what is queued next begins, counted in bytes since the start.
    pub(super) const fn end(&self) -> u64 {
        self.sent.saturating_add(self.out.len() as u64)
    }

    /// What was queued since `from` answers a request of the other end's.
    pub(super) fn answers(&mut self, from: u64) {
        self.answers.push_back(from..self.end());
    }

    /// How many bytes wait that answer nothing.
    pub(super) fn unasked(&self) -> u64 {
        let waits = self.end().saturating_sub(self.sent);
        let owed = self.answers.iter().map(|it| it.end.saturating_sub(it.start.max(self.sent)));
        owed.fold(waits, u64::saturating_sub)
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
        let until = self.clock.instant(HANDSHAKE_DEADLINE);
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
        let wake = wake.unwrap_or_else(|| HANDSHAKE_DEADLINE.saturating_add(now));
        let wake = self.clock.instant(wake);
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
        while self.answers.front().is_some_and(|answer| answer.end <= self.sent) {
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

    /// Sends what waits, closes this end's half and waits for the other end to close its own. An
    /// error if the connection broke instead, so that what was sent last may not have arrived.
    ///
    /// What it says meanwhile counts for nothing and still has to be read. A TCP connection that
    /// is dropped with something unread, or that gets more later, is reset, and a reset takes back
    /// whatever has not reached the other end yet.
    pub(super) async fn leave(&mut self) -> std::io::Result<()> {
        let Self { read, write, buffer, out, .. } = self;
        let sends = async {
            while !out.is_empty() {
                match write.write(out).await? {
                    0 => return Err(std::io::ErrorKind::WriteZero.into()),
                    length => drop(out.drain(..length)),
                }
            }
            drop(write.shutdown().await);
            Ok(())
        };
        let reads = async {
            while read.read(buffer).await? > 0 {}
            Ok(())
        };
        let (sent, heard) = tokio::join!(sends, reads);
        sent.and(heard)
    }

    /// [`Pipe::leave`], for at most [`CLOSE_DEADLINE`].
    pub(super) async fn finish(&mut self) {
        drop(timeout(CLOSE_DEADLINE, self.leave()).await);
    }

    /// This computer sleeps for `time`.
    #[cfg(test)]
    pub(super) fn sleep(&mut self, time: Duration) {
        self.clock.sleep(time);
    }

    /// Sends bytes past everything else, as a node that keeps no rules would.
    #[cfg(test)]
    pub(super) async fn write_raw(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        self.write.write_all(bytes).await
    }
}
