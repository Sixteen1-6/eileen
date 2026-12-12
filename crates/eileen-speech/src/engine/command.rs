//! The shared adapter for engines that run as a local command, speaking the protocol in the
//! parent module's doc. The command starts through the supervisor on the first utterance, and
//! any failure drops it, which kills its process tree.

use std::time::Duration;

use eileen_contracts::ids::{SpeakId, TraceCtx};
use eileen_contracts::speech::{
    Frame, FrameBody, FrameReader, LanguageSupport, PcmHeader, SpeechCmd, SpeechCommandFrame,
    SpeechEventFrame, VoiceEvent,
};
use eileen_supervisor::watch::{RestartDecision, RestartPolicy, Restarts};
use eileen_supervisor::{Child, ChildSpec};
use tokio::io::{AsyncBufReadExt as _, AsyncRead, AsyncWrite, AsyncWriteExt as _, BufReader};
use tokio::time::{Instant, timeout_at};

use super::{Chunk, EngineError, EngineManifest, Sink, Synth, SynthFuture, Synthesis, Utterance};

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
    let command = manifest.command.as_ref().ok_or(EngineError::Invalid("command"))?.get();
    let passed_on =
        PASSED_ON.iter().filter_map(|name| std::env::var_os(name).map(|value| (*name, value)));
    let mut spec = ChildSpec::new("voice.engine", &command.program)
        .args(&command.args)
        .envs(passed_on)
        .envs([("EILEEN_VOICE_MODEL", manifest.model.get())]);
    spec.env_clear = true;
    Ok(Box::new(CommandSynth::new(manifest.languages.clone(), Supervised(spec))))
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
    gave_up: bool,
}

impl<L: Launch> CommandSynth<L> {
    fn new(languages: LanguageSupport, launcher: L) -> Self {
        Self { languages, launcher, pipe: None, restarts: Restarts::new(RESTARTS), gave_up: false }
    }

    /// Counts a connection, opened at `started`, that failed.
    fn lost(&mut self, started: Instant) {
        if let RestartDecision::GiveUp { .. } = self.restarts.on_exit(started, Instant::now()) {
            self.gave_up = true;
        }
    }
}

impl<L: Launch> Synth for CommandSynth<L> {
    fn languages(&self) -> &LanguageSupport {
        &self.languages
    }

    fn speak<'a>(
        &'a mut self,
        utterance: Utterance<'a>,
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
                let (mut pipe, kept) = match self.pipe.take() {
                    Some(pipe) => (pipe, true),
                    None => {
                        (self.launcher.launch().inspect_err(|_| self.lost(Instant::now()))?, false)
                    }
                };
                // The pipe stays out of `self` across the await, so a dropped future, a partial
                // write or a bad reply kills the command and never leaves stale PCM behind.
                match pipe.exchange(&utterance, &request, sink).await {
                    Ok(Ended::Reply(done)) => {
                        self.pipe = Some(pipe);
                        return Ok(done);
                    }
                    // The sink already stopped the audio. A command that cannot stop in time is
                    // replaced on the next utterance, but it has not failed.
                    Ok(Ended::Unacknowledged) => return Ok(Synthesis::Cancelled),
                    Err(error) => {
                        self.lost(pipe.started);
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
    clause: usize,
    clause_start: Instant,
    clause_samples: u32,
    total: u64,
}

impl<'u> Reply<'u> {
    const fn new(utterance: &Utterance<'u>, start: Instant) -> Self {
        Self {
            speak: utterance.speak,
            clauses: utterance.clauses,
            start,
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
        self.clause += 1;
        self.clause_start = now;
        self.clause_samples = 0;
        Ok(Chunk::ClauseEnd { clause, samples, rtf_per_mille })
    }

    const fn finished(&self) -> bool {
        self.clause >= self.clauses.len()
    }

    /// Ends the utterance. Only a cancelled one may end before its last clause.
    fn done(
        &self,
        speak: SpeakId,
        cancelled: bool,
        cold: bool,
        now: Instant,
    ) -> Result<Ended, EngineError> {
        if speak != self.speak || !(cancelled || self.finished()) {
            return Err(EngineError::Malformed);
        }
        if cancelled {
            return Ok(Ended::Reply(Synthesis::Cancelled));
        }
        let rtf_per_mille = factor(now.saturating_duration_since(self.start), self.total);
        Ok(Ended::Reply(Synthesis::Complete { rtf_per_mille, cold }))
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
    started: Instant,
    /// No utterance has finished on this connection yet, so its model may still be loading.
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
            started: Instant::now(),
            cold: true,
            heard: false,
            _child: child,
        }
    }

    /// Reads one frame. The codec checks each length before it reserves a body.
    async fn receive(&mut self) -> Result<FrameBody, EngineError> {
        let mut reader = FrameReader::for_core_after_hello();
        let mut partial = false;
        loop {
            let bytes = self.read.fill_buf().await.map_err(|_| EngineError::Exited)?;
            if bytes.is_empty() {
                return Err(if partial { EngineError::Malformed } else { EngineError::Exited });
            }
            let (used, frame) = reader.feed(bytes).map_err(|_| EngineError::Malformed)?;
            self.read.consume(used);
            if let Some(frame) = frame {
                self.heard = true;
                if frame.seq != 0 || frame.turn != [0; 16] || frame.source != 0 {
                    return Err(EngineError::Malformed);
                }
                return Ok(frame.body);
            }
            partial = true;
        }
    }

    async fn send(&mut self, deadline: Instant, bytes: &[u8]) -> Result<(), EngineError> {
        timeout_at(deadline, async {
            self.write.write_all(bytes).await?;
            self.write.flush().await
        })
        .await
        .map_err(|_| EngineError::Timeout)?
        .map_err(|_| EngineError::Exited)
    }

    /// Sends the utterance and hands its PCM to `sink` clause by clause until `SpeakDone`.
    async fn exchange(
        &mut self,
        utterance: &Utterance<'_>,
        request: &[u8],
        sink: &mut Sink<'_>,
    ) -> Result<Ended, EngineError> {
        let start = Instant::now();
        let cold = self.cold;
        let mut deadline = start + if cold { CLAUSE_LIMIT + LOAD_LIMIT } else { CLAUSE_LIMIT };
        self.heard = false;
        self.send(deadline, request).await?;
        let mut reply = Reply::new(utterance, start);
        let mut cancelled = false;
        loop {
            let body = match timeout_at(deadline, self.receive()).await {
                Ok(Ok(body)) => body,
                Ok(Err(EngineError::Exited)) | Err(_) if cancelled => {
                    return Ok(Ended::Unacknowledged);
                }
                Ok(Err(error)) => return Err(error),
                Err(_) => return Err(EngineError::Timeout),
            };
            // Tokio polls the read first. When a frame and the timer are both ready, the
            // deadline still wins before any audio reaches playback.
            let now = Instant::now();
            if now >= deadline {
                return if cancelled {
                    Ok(Ended::Unacknowledged)
                } else {
                    Err(EngineError::Timeout)
                };
            }
            let keep = match body {
                FrameBody::Pcm { header, samples } => {
                    reply.pcm(&header, &samples)?;
                    cancelled || sink(Chunk::Pcm { clause: header.clause, samples: &samples })
                }
                FrameBody::Event(SpeechEventFrame {
                    event: VoiceEvent::ClauseReady { speak, clause, chars, samples },
                    ..
                }) => {
                    let end = reply.clause_ready(speak, clause, chars, samples, now)?;
                    if !cancelled {
                        deadline = now + if reply.finished() { ACK_LIMIT } else { CLAUSE_LIMIT };
                    }
                    cancelled || sink(end)
                }
                FrameBody::Event(SpeechEventFrame {
                    event: VoiceEvent::SpeakDone { speak },
                    ..
                }) => {
                    let ended = reply.done(speak, cancelled, cold, now)?;
                    self.cold = false;
                    return Ok(ended);
                }
                FrameBody::Audio(_)
                | FrameBody::Command(_)
                | FrameBody::Event(_)
                | FrameBody::Ping
                | FrameBody::Pong
                | FrameBody::Hello(_) => return Err(EngineError::Malformed),
            };
            if !keep {
                cancelled = true;
                deadline = deadline.min(now + ACK_LIMIT);
                let cancel = encode(utterance.ctx, SpeechCmd::Cancel { speak: utterance.speak })?;
                match self.send(deadline, &cancel).await {
                    Ok(()) => {}
                    Err(EngineError::Exited | EngineError::Timeout) => {
                        return Ok(Ended::Unacknowledged);
                    }
                    Err(error) => return Err(error),
                }
            }
        }
    }
}
