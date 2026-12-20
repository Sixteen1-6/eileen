//! Who may hold the speech pipe (BUILD.md section 2.12): the process Eileen started last, and no
//! other.

use std::mem::discriminant;
use std::sync::Arc;

use eileen_contracts::connectors::SidecarId;
use eileen_contracts::harness::SessionToken;
use eileen_contracts::speech::{FrameBody, FrameError, FrameReader};
use eileen_supervisor::ipc::{IpcError, JobKey, PeerFacts};
use tokio::io::AsyncReadExt as _;
use tokio::time::timeout;

use super::Shared;
use crate::pipes::{Image, Incoming, Spoke, Stream};
use crate::sessions::same;

/// Why a connection was not taken, for the log.
#[derive(Debug, thiserror::Error)]
pub(super) enum Refused {
    #[error("no hello in time")]
    NoHello,
    #[error("it left before its hello")]
    Left,
    #[error(transparent)]
    Frame(#[from] FrameError),
    #[error("its token is not the one the speech process has now")]
    Token,
    #[error("too many callers are being checked")]
    TooMany,
    #[error("the caller could not be checked: {0}")]
    Unchecked(String),
    #[error("the caller does not run eileen-speech")]
    Image,
    #[error("the caller is outside the speech process's job")]
    Job,
    #[error("its process ended meanwhile")]
    Ended,
}

/// Whether the process `facts` describes is the speech process Eileen started.
pub(super) fn speech_caller(facts: &PeerFacts, image: &Image) -> Result<(), Refused> {
    if !image.runs_in(facts) {
        return Err(Refused::Image);
    }
    if !facts.jobs.contains(&JobKey::Sidecar(SidecarId::Speech)) {
        return Err(Refused::Job);
    }
    Ok(())
}

/// Reads the `Hello`, and no byte past it.
async fn hello(stream: &mut dyn Stream) -> Result<SessionToken, Refused> {
    let mut reader = FrameReader::for_core();
    let mut chunk = [0; 256];
    loop {
        let wanted = reader.needed().min(chunk.len());
        let room = chunk.get_mut(..wanted).unwrap_or_default();
        let read = match stream.read(room).await {
            Ok(0) | Err(_) => return Err(Refused::Left),
            Ok(read) => read,
        };
        let (_all, frame) = reader.feed(chunk.get(..read).unwrap_or_default())?;
        if let Some(frame) = frame {
            let FrameBody::Hello(hello) = frame.body else {
                return Err(FrameError::BeforeHello { kind: frame.body.kind() }.into());
            };
            return Ok(hello.token);
        }
    }
}

impl Shared {
    /// Keeps a connection for the audio side once its token and its process have both passed.
    pub(super) async fn admit(&self, incoming: Incoming, spoke: Spoke) {
        match self.check(incoming, &spoke).await {
            Ok(()) => tracing::info!("the speech process connected"),
            Err(why @ (Refused::NoHello | Refused::Left | Refused::Ended)) => {
                tracing::debug!(%why, "a speech connection ended");
            }
            Err(why) => {
                if let Some(untold) = self.refusals.tell(discriminant(&why)) {
                    tracing::warn!(%why, untold, "a speech connection was refused");
                }
            }
        }
    }

    async fn check(&self, incoming: Incoming, spoke: &Spoke) -> Result<(), Refused> {
        let Incoming { mut stream, facts } = incoming;
        let limits = self.setup.limits;
        let first = timeout(limits.hello_within, hello(&mut *stream)).await;
        let token = first.map_err(|_| Refused::NoHello)??;
        let spawn = match &self.state().expected {
            Some(expected) if same(expected.token.expose(), token.expose()) => expected.spawn,
            _ => return Err(Refused::Token),
        };
        spoke.set();
        let place = Arc::clone(&self.checks).try_acquire_owned().map_err(|_| Refused::TooMany)?;
        let look = eileen_rt::task::spawn_blocking("speech.caller", move || {
            let facts: Result<PeerFacts, IpcError> = facts();
            drop(place);
            facts
        });
        let facts = match timeout(limits.check_within, look).await {
            Ok(Ok(facts)) => facts.map_err(|error| Refused::Unchecked(error.to_string()))?,
            Ok(Err(_)) | Err(_) => return Err(Refused::Unchecked("not in time".to_owned())),
        };
        speech_caller(&facts, &self.setup.image)?;
        let mut state = self.state();
        if state.expected.as_ref().is_none_or(|expected| expected.spawn != spawn) {
            return Err(Refused::Ended);
        }
        state.waiting = Some(stream);
        drop(state);
        self.changed.send_replace(());
        Ok(())
    }
}
