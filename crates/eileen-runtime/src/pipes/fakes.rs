//! The ends a pipe server's test holds in place of the OS and the driver.

use std::future::Future;
use std::pin::Pin;

use eileen_contracts::core_io::{Effect, Input};
use eileen_contracts::ids::Envelope;
use eileen_contracts::ports::{Backpressure, EffectSource, InputSink};
use eileen_rt::channel::{Receiver, Sender};
use eileen_supervisor::ipc::IpcError;

use super::{Incoming, Listener};

/// A pipe whose connections the test makes.
pub(crate) struct Door(pub(crate) Receiver<Result<Incoming, IpcError>>);

impl Listener for Door {
    fn accept(&mut self) -> Pin<Box<dyn Future<Output = Result<Incoming, IpcError>> + Send + '_>> {
        Box::pin(async {
            match self.0.recv().await {
                Some(incoming) => incoming,
                None => std::future::pending().await,
            }
        })
    }
}

/// The core's input queue.
pub(crate) struct Inputs(pub(crate) Sender<Envelope<Input>>);

impl InputSink for Inputs {
    fn send(&self, input: Envelope<Input>) -> Result<(), Backpressure> {
        self.0.try_send(input).map_err(|_| Backpressure { capacity: self.0.capacity() })
    }
}

/// The effects the driver routes to the component.
pub(crate) struct Queue(pub(crate) Receiver<Envelope<Effect>>);

impl EffectSource for Queue {
    fn recv(&mut self) -> Pin<Box<dyn Future<Output = Option<Envelope<Effect>>> + Send + '_>> {
        Box::pin(self.0.recv())
    }
}
