//! Supervised voice engines over standard input and output.

use std::time::Duration;

use eileen_contracts::ids::{SpeakId, TraceCtx};
use eileen_contracts::speech::{
    Frame, FrameBody, FrameReader, JSON_BODY_MAX, LanguageSupport, PcmHeader, SpeechCmd,
    SpeechCommandFrame, SpeechEventFrame, VoiceEvent,
};
use eileen_supervisor::{Child, ChildSpec};
use tokio::io::{AsyncBufReadExt as _, AsyncRead, AsyncWrite, AsyncWriteExt as _, BufReader};
use tokio::time::{Instant, timeout_at};

use super::{EngineError, EngineManifest, Synth, SynthFuture, Synthesis};

#[cfg(test)]
mod tests;

const RATE: u32 = 24_000;
const CLAUSE_LIMIT: Duration = Duration::from_secs(60);
const CANCEL_LIMIT: Duration = Duration::from_millis(500);

pub(super) fn start(manifest: &EngineManifest) -> Result<Box<dyn Synth>, EngineError> {
    let (program, args) = manifest
        .command
        .as_ref()
        .and_then(|c| c.get().split_first())
        .ok_or(EngineError::Invalid("command"))?;
    let mut spec = ChildSpec::new("voice.engine", program)
        .args(args)
        .envs([("EILEEN_VOICE_MODEL", manifest.model.get())]);
    // The speech process's own pipe credentials must never reach an engine.
    spec.env_clear = true;
    let mut child = eileen_supervisor::spawn(&spec).map_err(|_| EngineError::Start)?;
    let read = child.take_stdout().ok_or(EngineError::Start)?;
    let write = child.take_stdin().ok_or(EngineError::Start)?;
    Ok(Box::new(CommandSynth::new(manifest.languages.clone(), read, write, Some(child))))
}

struct CommandSynth {
    languages: LanguageSupport,
    serial: u64,
    pipe: Option<Pipe>,
}

struct Pipe {
    read: BufReader<Box<dyn AsyncRead + Send + Unpin>>,
    write: Box<dyn AsyncWrite + Send + Unpin>,
    // The supervisor kills the process tree on drop. Only the in-memory double has no child.
    _child: Option<Child>,
}

impl CommandSynth {
    fn new(
        languages: LanguageSupport,
        read: impl AsyncRead + Send + Unpin + 'static,
        write: impl AsyncWrite + Send + Unpin + 'static,
        child: Option<Child>,
    ) -> Self {
        let pipe =
            Pipe { read: BufReader::new(Box::new(read)), write: Box::new(write), _child: child };
        Self { languages, serial: 0, pipe: Some(pipe) }
    }
}

impl Synth for CommandSynth {
    fn languages(&self) -> &LanguageSupport {
        &self.languages
    }

    fn synthesize<'a>(
        &'a mut self,
        ctx: TraceCtx,
        voice: &'a str,
        clause: &'a str,
        emit: &'a mut (dyn FnMut(&[i16]) -> bool + Send),
    ) -> SynthFuture<'a> {
        Box::pin(async move {
            if voice.len().saturating_add(clause.len()) > JSON_BODY_MAX as usize
                || !super::valid(voice)
                || !super::valid(clause)
            {
                return Err(EngineError::Clause);
            }
            self.serial = self.serial.wrapping_add(1);
            let speak = SpeakId::from_parts(0, u128::from(self.serial));
            let request = encode(
                ctx,
                SpeechCmd::Speak {
                    speak,
                    voice: voice.to_owned(),
                    clauses: vec![clause.to_owned()],
                    whole_line: clause.to_owned(),
                },
            )?;
            // Take the pipe across the await so a dropped future, partial write or bad
            // response can never leave stale PCM for the next clause.
            let mut pipe = self.pipe.take().ok_or(EngineError::Exited)?;
            let result = pipe.exchange(ctx, speak, &request, emit).await?;
            self.pipe = Some(pipe);
            Ok(result)
        })
    }
}

fn encode(ctx: TraceCtx, cmd: SpeechCmd) -> Result<Vec<u8>, EngineError> {
    Frame::new(FrameBody::Command(SpeechCommandFrame { ctx, span: 0, cmd }))
        .encode()
        .map_err(|_| EngineError::Clause)
}

impl Pipe {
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

    async fn exchange(
        &mut self,
        ctx: TraceCtx,
        speak: SpeakId,
        request: &[u8],
        emit: &mut (dyn FnMut(&[i16]) -> bool + Send),
    ) -> Result<Synthesis, EngineError> {
        let start = Instant::now();
        let mut deadline = start + CLAUSE_LIMIT;
        self.send(deadline, request).await?;
        let mut total = 0_u64;
        let mut cancelled = false;
        loop {
            let body =
                timeout_at(deadline, self.receive()).await.map_err(|_| EngineError::Timeout)??;
            // Tokio polls the read first. Both the frame and the timer may be ready when
            // the task resumes, so check the deadline before handing samples to playback.
            if Instant::now() >= deadline {
                return Err(EngineError::Timeout);
            }
            if let FrameBody::Pcm { header, samples } = body {
                if header != (PcmHeader { speak, clause: 0, sample_rate: RATE })
                    || samples.is_empty()
                {
                    return Err(EngineError::Malformed);
                }
                total += samples.len() as u64;
                if !cancelled && !emit(&samples) {
                    cancelled = true;
                    deadline = deadline.min(Instant::now() + CANCEL_LIMIT);
                    self.send(deadline, &encode(ctx, SpeechCmd::Cancel { speak })?).await?;
                }
                continue;
            }
            let FrameBody::Event(SpeechEventFrame {
                event: VoiceEvent::SpeakDone { speak: id },
                ..
            }) = body
            else {
                return Err(EngineError::Malformed);
            };
            if id != speak || total == 0 {
                return Err(EngineError::Malformed);
            }
            if cancelled {
                return Ok(Synthesis::Cancelled);
            }
            let factor =
                start.elapsed().as_nanos() * u128::from(RATE) / u128::from(total) / 1_000_000;
            return Ok(Synthesis::Complete {
                rtf_per_mille: u16::try_from(factor).unwrap_or(u16::MAX),
            });
        }
    }
}
