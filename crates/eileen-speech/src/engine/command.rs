//! The shared adapter for engines that run as a local command, speaking the protocol in the
//! parent module's doc. The command starts through the supervisor on the first utterance, and
//! any failure drops it, which kills its process tree.

use std::ffi::OsString;
use std::ops::ControlFlow;
use std::time::Duration;

use eileen_contracts::ids::{SpeakId, TraceCtx};
use eileen_contracts::speech::{
    EngineManifest, Frame, FrameBody, FrameReader, LanguageSupport, PcmHeader, SpeechCmd,
    SpeechCommandFrame, SpeechEventFrame, VoiceEvent,
};
use eileen_supervisor::watch::{RestartDecision, RestartPolicy, Restarts};
use eileen_supervisor::{Child, ChildSpec};
use eileen_trace::names;
use tokio::io::{AsyncBufReadExt as _, AsyncRead, AsyncWrite, AsyncWriteExt as _, BufReader};
use tokio::time::{Instant, timeout_at};

use super::{Cancel, Chunk, EngineError, Sink, Synth, SynthFuture, Synthesis, Utterance};

#[cfg(test)]
mod tests;

/// The sample rate of every PCM frame, Hz.
const RATE: u32 = 24_000;

/// How long one clause may take, from the request or the previous clause's end.
const CLAUSE_LIMIT: Duration = Duration::from_secs(60);

/// How long `SpeakDone` may take after the last clause or a `Cancel`.
const ACK_LIMIT: Duration = Duration::from_millis(500);

/// The extra time a freshly started command has for its first clause, to load its model.
const LOAD_LIMIT: Duration = Duration::from_secs(120);

/// The speech process's variables a command may see. Runtimes such as Python need some of them
/// to start, and none carries Eileen's pipe token.
const PASSED_ON: [&str; 8] =
    ["PATH", "HOME", "USERPROFILE", "SYSTEMROOT", "TEMP", "TMP", "TMPDIR", "LANG"];

/// Restart at once for the next utterance, at most three times in ten minutes.
const RESTARTS: RestartPolicy = RestartPolicy {
    initial: Duration::ZERO,
    max: Duration::ZERO,
    max_restarts: 3,
    window: Duration::from_mins(10),
    stable_after: Duration::from_mins(2),
};

/// The [`super::Factory`] of every command engine. Nothing starts until the first utterance.
pub(super) fn build(manifest: &EngineManifest) -> Result<Box<dyn Synth>, EngineError> {
    let command = manifest.command.as_ref().ok_or(EngineError::Invalid("command"))?;
    let spec = spec(command.get(), manifest.model.get(), |name| std::env::var_os(name))?;
    Ok(Box::new(CommandSynth::new(manifest.languages.clone(), Supervised(spec))))
}

/// How the command starts: its executable and arguments as the manifest gives them, in an empty
/// environment given only the model's path and those of `PASSED_ON` that `inherited` holds.
fn spec(
    command: &[String],
    model: &str,
    inherited: impl Fn(&str) -> Option<OsString>,
) -> Result<ChildSpec, EngineError> {
    let (program, args) = command.split_first().ok_or(EngineError::Invalid("command"))?;
    let passed_on = PASSED_ON.iter().filter_map(|name| inherited(name).map(|value| (*name, value)));
    let mut spec = ChildSpec::new("voice.engine", program)
        .args(args)
        .envs(passed_on)
        .envs([("EILEEN_VOICE_MODEL", model)]);
    spec.env_clear = true;
    Ok(spec)
}

/// Opens a fresh connection to the engine.
trait Launch: Send {
    fn launch(&mut self) -> Result<Pipe, EngineError>;
}

/// Starts the configured command under the supervisor.
struct Supervised(ChildSpec);

impl Launch for Supervised {
    fn launch(&mut self) -> Result<Pipe, EngineError> {
        let mut child = eileen_supervisor::spawn(&self.0).map_err(|_| EngineError::Start)?;
        let read = child.take_stdout().ok_or(EngineError::Start)?;
        let write = child.take_stdin().ok_or(EngineError::Start)?;
        Ok(Pipe::new(read, write, Some(child)))
    }
}

/// A command engine: one connection at a time, opened on demand and reused while it behaves.
struct CommandSynth<L> {
    languages: LanguageSupport,
    launcher: L,
    pipe: Option<Pipe>,
    restarts: Restarts,
    /// Restarts granted since the engine was built.
    restarted: u32,
    gave_up: bool,
}

impl<L: Launch> CommandSynth<L> {
    fn new(languages: LanguageSupport, launcher: L) -> Self {
        Self {
            languages,
            launcher,
            pipe: None,
            restarts: Restarts::new(RESTARTS),
            restarted: 0,
            gave_up: false,
        }
    }

    /// Counts a connection, opened at `started`, that failed with `error`, and logs it.
    fn lost(&mut self, started: Instant, error: EngineError) {
        match self.restarts.on_exit(started, Instant::now()) {
            RestartDecision::After(_) => self.restarted = self.restarted.saturating_add(1),
            RestartDecision::GiveUp { .. } => self.gave_up = true,
        }
        tracing::warn!(
            ?error,
            restarts = self.restarted,
            gave_up = self.gave_up,
            "voice engine connection lost"
        );
    }
}

impl<L: Launch> Synth for CommandSynth<L> {
    fn languages(&self) -> &LanguageSupport {
        &self.languages
    }

    fn speak<'a>(
        &'a mut self,
        utterance: Utterance<'a>,
        mut cancel: Cancel,
        sink: &'a mut Sink<'a>,
    ) -> SynthFuture<'a> {
        Box::pin(async move {
            let request = speak_request(&utterance)?;
            // A kept command that died while idle gets one fresh start within this utterance.
            let mut retry = true;
            loop {
                if self.gave_up {
                    return Err(EngineError::GaveUp);
                }
                // An utterance the core has already cancelled starts nothing.
                let cancelled = *cancel.borrow();
                if cancelled {
                    return Ok(Synthesis::Cancelled);
                }
                let (mut pipe, kept) = match self.pipe.take() {
                    Some(pipe) => (pipe, true),
                    None => (
                        self.launcher
                            .launch()
                            .inspect_err(|&error| self.lost(Instant::now(), error))?,
                        false,
                    ),
                };
                // The pipe stays out of `self` across the await, so a dropped future, a partial
                // write or a bad reply kills the command and never leaves stale PCM behind.
                match pipe.exchange(&utterance, &request, &mut cancel, sink).await {
                    Ok(Ended::Reply(done)) => {
                        self.pipe = Some(pipe);
                        return Ok(done);
                    }
                    // The audio already stopped. A command that cannot stop in time is replaced
                    // on the next utterance, but it has not failed.
                    Ok(Ended::Unacknowledged) => {
                        tracing::warn!("voice engine did not acknowledge a cancel and was stopped");
                        return Ok(Synthesis::Cancelled);
                    }
                    Err(error) => {
                        self.lost(pipe.started, error);
                        let died_idle = kept && error == EngineError::Exited && !pipe.heard;
                        if !(retry && died_idle) {
                            return Err(error);
                        }
                        retry = false;
                    }
                }
            }
        })
    }
}

/// The `Speak` frame for an utterance whose clauses can be numbered and framed.
fn speak_request(utterance: &Utterance<'_>) -> Result<Vec<u8>, EngineError> {
    let numbered = utterance.clauses.len() <= usize::from(u16::MAX) + 1;
    if !numbered
        || utterance.clauses.is_empty()
        || !super::valid(utterance.voice)
        || !super::valid(utterance.whole_line)
        || !utterance.clauses.iter().all(|clause| super::valid(clause))
    {
        return Err(EngineError::Utterance);
    }
    encode(
        utterance.ctx,
        SpeechCmd::Speak {
            speak: utterance.speak,
            voice: utterance.voice.to_owned(),
            clauses: utterance.clauses.to_vec(),
            whole_line: utterance.whole_line.to_owned(),
        },
    )
}

fn encode(ctx: TraceCtx, cmd: SpeechCmd) -> Result<Vec<u8>, EngineError> {
    Frame::new(FrameBody::Command(SpeechCommandFrame { ctx, span: 0, cmd }))
        .encode()
        .map_err(|_| EngineError::Utterance)
}

/// One deadline on the engine: when its limit began, and when it ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Wait {
    from: Instant,
    until: Instant,
}

impl Wait {
    fn new(from: Instant, limit: Duration) -> Self {
        Self { from, until: from + limit }
    }
}

/// A wait on the engine that passed its deadline.
struct Missed;

/// Waits for `future` until the deadline. Past it, logs `deadline.passed` with the whole limit,
/// as `eileen_supervisor::watch::with_deadline` does. Tokio polls the future before the timer, so
/// a future that is ready only at the deadline misses it too.
async fn until<F: Future>(call: &'static str, wait: Wait, future: F) -> Result<F::Output, Missed> {
    match timeout_at(wait.until, future).await {
        Ok(output) if Instant::now() < wait.until => Ok(output),
        _ => {
            let limit = wait.until.saturating_duration_since(wait.from);
            let deadline_ms = u64::try_from(limit.as_millis()).unwrap_or(u64::MAX);
            tracing::warn!(name: names::DEADLINE_PASSED, call, deadline_ms);
            Err(Missed)
        }
    }
}

/// Resolves once the core cancels the utterance, and never once nobody can.
async fn cancelled(cancel: &mut Cancel) {
    let unreachable = cancel.wait_for(|&cancelled| cancelled).await.is_err();
    if unreachable {
        std::future::pending::<()>().await;
    }
}

/// Synthesis time over audio duration, per mille, saturating.
fn factor(elapsed: Duration, samples: u64) -> u16 {
    let per_mille = elapsed.as_nanos() * u128::from(RATE) / u128::from(samples.max(1)) / 1_000_000;
    u16::try_from(per_mille).unwrap_or(u16::MAX)
}

/// Where the reply to one utterance stands: which clause is open and how much audio came.
struct Reply<'u> {
    speak: SpeakId,
    clauses: &'u [String],
    start: Instant,
    /// No audio had come on the connection, so its first clause includes loading the model.
    cold: bool,
    clause: usize,
    clause_start: Instant,
    clause_samples: u32,
    total: u64,
}

impl<'u> Reply<'u> {
    const fn new(utterance: &Utterance<'u>, start: Instant, cold: bool) -> Self {
        Self {
            speak: utterance.speak,
            clauses: utterance.clauses,
            start,
            cold,
            clause: 0,
            clause_start: start,
            clause_samples: 0,
            total: 0,
        }
    }

    /// Accepts samples for the open clause, at the agreed rate.
    fn pcm(&mut self, header: &PcmHeader, samples: &[i16]) -> Result<(), EngineError> {
        let count = u32::try_from(samples.len()).map_err(|_| EngineError::Malformed)?;
        if header.speak != self.speak
            || header.sample_rate != RATE
            || usize::from(header.clause) != self.clause
            || self.finished()
            || count == 0
        {
            return Err(EngineError::Malformed);
        }
        self.clause_samples =
            self.clause_samples.checked_add(count).ok_or(EngineError::Malformed)?;
        self.total += u64::from(count);
        Ok(())
    }

    /// Closes the open clause when the engine's counts match what arrived.
    fn clause_ready(
        &mut self,
        speak: SpeakId,
        clause: u16,
        chars: u32,
        samples: u32,
        now: Instant,
    ) -> Result<Chunk<'static>, EngineError> {
        let text = self.clauses.get(self.clause).ok_or(EngineError::Malformed)?;
        if speak != self.speak
            || usize::from(clause) != self.clause
            || samples == 0
            || samples != self.clause_samples
            || u32::try_from(text.chars().count()) != Ok(chars)
        {
            return Err(EngineError::Malformed);
        }
        let rtf_per_mille =
            factor(now.saturating_duration_since(self.clause_start), u64::from(samples));
        let cold = self.cold && self.clause == 0;
        self.clause += 1;
        self.clause_start = now;
        self.clause_samples = 0;
        Ok(Chunk::ClauseEnd { clause, samples, rtf_per_mille, cold })
    }

    const fn finished(&self) -> bool {
        self.clause >= self.clauses.len()
    }

    /// Ends the utterance. Only a cancelled one may end before its last clause.
    fn done(&self, speak: SpeakId, cancelled: bool, now: Instant) -> Result<Ended, EngineError> {
        if speak != self.speak || !(cancelled || self.finished()) {
            return Err(EngineError::Malformed);
        }
        if cancelled {
            return Ok(Ended::Reply(Synthesis::Cancelled));
        }
        let rtf_per_mille = factor(now.saturating_duration_since(self.start), self.total);
        Ok(Ended::Reply(Synthesis::Complete { rtf_per_mille, cold: self.cold }))
    }
}

/// How an exchange ended without a failure.
enum Ended {
    /// The engine finished or acknowledged the cancel; the connection stays usable.
    Reply(Synthesis),
    /// The engine missed the cancel's deadline or closed its pipes after the cancel.
    Unacknowledged,
}

/// One connection to a running engine.
struct Pipe {
    read: BufReader<Box<dyn AsyncRead + Send + Unpin>>,
    write: Box<dyn AsyncWrite + Send + Unpin>,
    /// Kept across reads, so a read given up for a cancel loses no part of a frame.
    reader: FrameReader,
    /// The reader holds part of a frame.
    partial: bool,
    started: Instant,
    /// No audio has come on this connection yet, so its model may still be loading. A
    /// `SpeakDone` that acknowledges a cancel does not count: an engine can send one mid-load.
    cold: bool,
    /// The current exchange has read a frame.
    heard: bool,
    // The supervisor kills the process tree when this drops. The tests' in-memory engine has none.
    _child: Option<Child>,
}

impl Pipe {
    fn new(
        read: impl AsyncRead + Send + Unpin + 'static,
        write: impl AsyncWrite + Send + Unpin + 'static,
        child: Option<Child>,
    ) -> Self {
        Self {
            read: BufReader::new(Box::new(read)),
            write: Box::new(write),
            reader: FrameReader::for_core_after_hello(),
            partial: false,
            started: Instant::now(),
            cold: true,
            heard: false,
            _child: child,
        }
    }

    /// Reads one frame. The codec checks each length before it reserves a body. Only the read
    /// itself awaits, so dropping this future loses nothing.
    async fn receive(&mut self) -> Result<FrameBody, EngineError> {
        loop {
            let bytes = self.read.fill_buf().await.map_err(|_| EngineError::Exited)?;
            if bytes.is_empty() {
                return Err(if self.partial {
                    EngineError::Malformed
                } else {
                    EngineError::Exited
                });
            }
            let (used, frame) = self.reader.feed(bytes).map_err(|_| EngineError::Malformed)?;
            self.read.consume(used);
            self.partial = frame.is_none();
            if let Some(frame) = frame {
                self.heard = true;
                if frame.seq != 0 || frame.turn != [0; 16] || frame.source != 0 {
                    return Err(EngineError::Malformed);
                }
                return Ok(frame.body);
            }
        }
    }

    async fn send(&mut self, wait: Wait, bytes: &[u8]) -> Result<(), EngineError> {
        until("voice.engine.write", wait, async {
            self.write.write_all(bytes).await?;
            self.write.flush().await
        })
        .await
        .map_err(|Missed| EngineError::Timeout)?
        .map_err(|_| EngineError::Exited)
    }

    /// Sends `Cancel` for the utterance; `false` when the engine is gone or cannot take it in
    /// time.
    async fn cancel(&mut self, utterance: &Utterance<'_>, wait: Wait) -> Result<bool, EngineError> {
        let cancel = encode(utterance.ctx, SpeechCmd::Cancel { speak: utterance.speak })?;
        match self.send(wait, &cancel).await {
            Ok(()) => Ok(true),
            Err(EngineError::Exited | EngineError::Timeout) => Ok(false),
            Err(error) => Err(error),
        }
    }

    /// Takes one frame of the reply and hands its audio or clause end to `sink` unless the
    /// utterance is cancelling: `Continue` with whether it still plays, or `Break` at its end.
    fn on_frame(
        &mut self,
        reply: &mut Reply<'_>,
        body: FrameBody,
        cancelling: bool,
        wait: &mut Wait,
        sink: &mut Sink<'_>,
    ) -> Result<ControlFlow<Ended, bool>, EngineError> {
        let now = Instant::now();
        let keep = match body {
            FrameBody::Pcm { header, samples } => {
                reply.pcm(&header, &samples)?;
                self.cold = false;
                cancelling || sink(Chunk::Pcm { clause: header.clause, samples: &samples })
            }
            FrameBody::Event(SpeechEventFrame {
                event: VoiceEvent::ClauseReady { speak, clause, chars, samples },
                ..
            }) => {
                let end = reply.clause_ready(speak, clause, chars, samples, now)?;
                if !cancelling {
                    *wait = Wait::new(now, if reply.finished() { ACK_LIMIT } else { CLAUSE_LIMIT });
                }
                cancelling || sink(end)
            }
            FrameBody::Event(SpeechEventFrame {
                event: VoiceEvent::SpeakDone { speak }, ..
            }) => {
                return reply.done(speak, cancelling, now).map(ControlFlow::Break);
            }
            FrameBody::Audio(_)
            | FrameBody::Command(_)
            | FrameBody::Event(_)
            | FrameBody::Ping
            | FrameBody::Pong
            | FrameBody::Hello(_) => return Err(EngineError::Malformed),
        };
        Ok(ControlFlow::Continue(keep))
    }

    /// Sends the utterance and hands its PCM to `sink` clause by clause until `SpeakDone`. A
    /// cancel, from `cancel` or the sink, sends `Cancel` at once and drops what follows.
    async fn exchange(
        &mut self,
        utterance: &Utterance<'_>,
        request: &[u8],
        cancel: &mut Cancel,
        sink: &mut Sink<'_>,
    ) -> Result<Ended, EngineError> {
        let start = Instant::now();
        let cold = self.cold;
        let mut wait =
            Wait::new(start, if cold { CLAUSE_LIMIT + LOAD_LIMIT } else { CLAUSE_LIMIT });
        self.heard = false;
        self.send(wait, request).await?;
        let mut reply = Reply::new(utterance, start, cold);
        let mut cancelling = false;
        loop {
            let call = match (cancelling, reply.finished()) {
                (true, _) => "voice.engine.cancel",
                (false, true) => "voice.engine.done",
                (false, false) => "voice.engine.clause",
            };
            // A cancel goes out before a frame that is ready with it can reach playback, but it
            // cannot excuse an engine that has already missed its deadline.
            let live = !cancelling && Instant::now() < wait.until;
            let received = tokio::select! {
                biased;
                () = cancelled(cancel), if live => None,
                received = until(call, wait, self.receive()) => Some(received),
            };
            let keep = match received {
                None => false,
                Some(Ok(Ok(body))) => {
                    match self.on_frame(&mut reply, body, cancelling, &mut wait, sink)? {
                        ControlFlow::Continue(keep) => keep,
                        ControlFlow::Break(ended) => return Ok(ended),
                    }
                }
                Some(Ok(Err(EngineError::Exited)) | Err(Missed)) if cancelling => {
                    return Ok(Ended::Unacknowledged);
                }
                Some(Ok(Err(error))) => return Err(error),
                Some(Err(Missed)) => return Err(EngineError::Timeout),
            };
            if !keep && !cancelling {
                cancelling = true;
                // A command that has sent no audio yet may read the cancel only once its model
                // has loaded. Stopping it then would throw the load away, so it keeps the load's
                // deadline; once it has spoken, it has 500 ms.
                let now = Instant::now();
                if !self.cold && now + ACK_LIMIT < wait.until {
                    wait = Wait::new(now, ACK_LIMIT);
                }
                if !self.cancel(utterance, wait).await? {
                    return Ok(Ended::Unacknowledged);
                }
            }
        }
    }
}
