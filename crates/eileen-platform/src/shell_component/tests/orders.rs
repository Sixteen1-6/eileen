//! Every order of a short script of mutes, drawings, pauses and presses, against the one rule
//! that keeps the microphone off: a press reaches the core as a toggle only at a mute that a
//! drawing made for that very mute showed, and a full pause lapsed since.

use super::super::*;
use super::{Core, Queue, hud};

/// What can happen next. The thread starts a drawing whenever it is free and has work.
#[derive(Debug, Clone, Copy)]
enum Step {
    Muted,
    Listening,
    /// The drawing under way answers that it worked.
    Drew,
    /// The drawing under way was refused, or passed its deadline.
    Refused,
    /// The user presses, a device vouching for it.
    Press,
    /// A pause ends with nothing new, at any moment: more often than the thread allows.
    Lapse,
}

const STEPS: [Step; 6] =
    [Step::Muted, Step::Listening, Step::Drew, Step::Refused, Step::Press, Step::Lapse];
/// Enough for a late answer that comes after an unmute and a new mute, with the pause and the
/// press after it.
const LONGEST: u32 = 7;

/// The rule, kept apart from the desk: its own count of mutes, and what the user could see.
#[derive(Default)]
struct Rule {
    muted: Option<bool>,
    /// Raised at each change of `muted`.
    mute: u64,
    /// The mute the drawing under way was made for, as the rule counts.
    drawing: Option<(u64, bool)>,
    /// A drawing of the present mute worked, and since then a pause lapsed.
    shown: bool,
    seen: bool,
}

impl Rule {
    fn says(&mut self, muted: bool) {
        if self.muted != Some(muted) {
            (self.muted, self.mute, self.shown, self.seen) =
                (Some(muted), self.mute + 1, false, false);
        }
    }

    fn answer(&self) -> UserInput {
        if self.muted == Some(true) && self.seen {
            UserInput::ToggleMute
        } else {
            UserInput::SetMute(true)
        }
    }
}

/// Plays `script` on a desk, as the thread would around it, and says at which step the desk
/// broke the rule.
fn play(script: &[Step]) -> Result<(), String> {
    let core = Core::with_room(usize::MAX);
    let desk = Desk::new(Box::new(Queue(Arc::clone(&core))));
    let mut rule = Rule::default();
    // The number the drawing under way carries, from the thread's own work.
    let mut drawing: Option<u64> = None;
    for (at, step) in script.iter().enumerate() {
        match step {
            Step::Muted | Step::Listening => {
                let muted = matches!(step, Step::Muted);
                rule.says(muted);
                desk.take(hud(if muted { MicState::Muted } else { MicState::Listening }));
            }
            Step::Drew | Step::Refused => {
                if let (Some(number), Some((mute, muted))) = (drawing.take(), rule.drawing.take())
                    && matches!(step, Step::Drew)
                {
                    desk.drew(number);
                    rule.shown |= muted && mute == rule.mute;
                }
            }
            Step::Press => {
                desk.ask(UserInput::ToggleMute);
                let heard = core.heard().pop();
                if heard != Some(rule.answer()) {
                    return Err(format!("step {at} reached the core as {heard:?}"));
                }
            }
            Step::Lapse => {
                desk.lapse(&mut desk.lock());
                rule.seen |= rule.shown;
            }
        }
        if drawing.is_none()
            && let Some(work) = desk.lock().work()
        {
            drawing = Some(work.mute_seq);
            rule.drawing = Some((rule.mute, rule.muted == Some(true)));
        }
    }
    Ok(())
}

#[test]
fn no_order_of_mutes_drawings_pauses_and_presses_lets_a_press_meant_to_mute_unmute() {
    let mut script = Vec::new();
    let mut played = 0_usize;
    for len in 1..=LONGEST {
        for mut code in 0..STEPS.len().pow(len) {
            script.clear();
            for _step in 0..len {
                script.push(STEPS[code % STEPS.len()]);
                code /= STEPS.len();
            }
            if let Err(broke) = play(&script) {
                panic!("{script:?}: {broke}");
            }
            played += 1;
        }
    }
    assert_eq!(played, (1..=LONGEST).map(|len| STEPS.len().pow(len)).sum::<usize>(), "every order");
}
