//! What the shell asks of the core, from the bridge's thread to the core's input queue
//! ([`super`]'s doc, "The inputs").

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use eileen_contracts::core_io::{Input, UserInput};
use eileen_contracts::ids::{Envelope, MonoTime, TraceCtx, WallTime};
use eileen_contracts::ports::InputSink;
use tokio::sync::Notify;

/// How long a mute the core's input queue refused waits before it is offered again.
const RETRY: Duration = Duration::from_millis(20);

/// The input the shell last asked of the core, until the core's queue is offered it: a mute, or
/// the `MutePress` of a press that may unmute. One that finds another waiting makes it a mute, so
/// that no mute is lost to an unmute beside it.
#[derive(Default)]
pub(super) struct Asked {
    waiting: Mutex<Option<UserInput>>,
    come: Notify,
}

impl Asked {
    /// Leaves `input` waiting, or a mute when one was already, and wakes the component's task.
    fn ask(&self, input: UserInput) {
        let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        *waiting = Some(if waiting.is_none() { input } else { UserInput::SetMute(true) });
        drop(waiting);
        self.come.notify_one();
    }

    /// Takes what waits, if anything.
    fn take(&self) -> Option<UserInput> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

/// Sends `inputs` what `asked` brings, for the driver to stamp. One the queue refuses waits
/// [`RETRY`] and is offered again as a mute, whatever it was, as every doubt leaves the microphone
/// off. It never ends: once the thread has, nothing more is asked.
pub(super) async fn send_asked(inputs: &dyn InputSink, asked: &Asked) -> ! {
    loop {
        asked.come.notified().await;
        while let Some(input) = asked.take() {
            let (at, body) = (WallTime(0), Input::User(input));
            let input = Envelope { seq: 0, at, mono: MonoTime(0), ctx: TraceCtx::default(), body };
            if inputs.send(input).is_err() {
                asked.ask(UserInput::SetMute(true));
                tokio::time::sleep(RETRY).await;
            }
        }
    }
}

/// The shell's sink for its inputs, on the bridge's thread, so it never blocks: it leaves each in
/// `asked`. `host/mute.rs` makes no input but these two, and another would not be sent.
pub(super) fn input_sink(asked: Arc<Asked>) -> Arc<dyn Fn(UserInput) + Send + Sync> {
    Arc::new(move |input| {
        if matches!(input, UserInput::SetMute(true) | UserInput::MutePress { .. }) {
            asked.ask(input);
        }
    })
}

#[cfg(test)]
mod tests {
    use eileen_contracts::hud::MuteSeen;
    use eileen_contracts::ids::PressId;
    use eileen_contracts::ports::Backpressure;

    use super::*;

    /// A press that may unmute the core's first mute.
    fn press() -> UserInput {
        let seen = Some(MuteSeen { muted: true, epoch: 1 });
        UserInput::MutePress { press: PressId(0), seen }
    }

    #[test]
    fn an_input_that_finds_another_waiting_makes_it_a_mute() {
        let (press, mute) = (press(), UserInput::SetMute(true));
        for (asks, sent) in [
            (vec![press.clone()], press.clone()),
            (vec![mute.clone()], mute.clone()),
            (vec![press.clone(), mute.clone()], mute.clone()),
            (vec![mute.clone(), press.clone()], mute.clone()),
            (vec![press.clone(), press], mute),
        ] {
            let asked = Asked::default();
            for input in asks.clone() {
                asked.ask(input);
            }
            assert_eq!(asked.take(), Some(sent), "{asks:?}, none taken between");
            assert_eq!(asked.take(), None, "{asks:?} sent one input");
        }
    }

    /// The core's queue, refusing the first input it is offered, and all it was offered.
    #[derive(Default)]
    struct Refusing(Mutex<Vec<Input>>);

    impl InputSink for Refusing {
        fn send(&self, input: Envelope<Input>) -> Result<(), Backpressure> {
            let mut offered = self.0.lock().unwrap();
            offered.push(input.body);
            if offered.len() == 1 { Err(Backpressure { capacity: 1 }) } else { Ok(()) }
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_press_the_core_refuses_is_offered_again_as_a_mute() {
        let (inputs, asked) = (Refusing::default(), Asked::default());
        asked.ask(press());
        tokio::select! {
            biased;
            never = send_asked(&inputs, &asked) => never,
            () = tokio::time::sleep(RETRY * 5) => {}
        }
        let offered = inputs.0.into_inner().unwrap();
        let user = |input| Input::User(input);
        assert_eq!(
            offered,
            [user(press()), user(UserInput::SetMute(true))],
            "refused once, then a mute"
        );
    }
}
