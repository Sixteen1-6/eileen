//! Every order of a short script of mutes, drawings, pauses and presses, against the one rule
//! that keeps the microphone off: a press reaches the core as a toggle only at a mute that a
//! drawing made for that very mute showed, and a full pause lapsed since, both when the user
//! pressed and when the core takes the press, which a full queue can put off.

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
    /// The core's input queue fills up.
    Full,
    /// It has room again.
    Room,
}

const STEPS: [Step; 8] = [
    Step::Muted,
    Step::Listening,
    Step::Drew,
    Step::Refused,
    Step::Press,
    Step::Lapse,
    Step::Full,
    Step::Room,
];
/// Enough for a late answer that comes after an unmute and a new mute, with the pause and the
/// press after it, and, from a mute the user knows, for a press the full queue holds while the
/// core unmutes and mutes again.
const LONGEST: u32 = 6;
/// Where a script starts: from nothing, and from a mute the tray showed for a pause.
const STARTS: [&[Step]; 2] = [&[], &[Step::Muted, Step::Drew, Step::Lapse]];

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
    full: bool,
    /// Presses the core has not taken, and whether the first came at a mute the user had seen.
    waiting: (u32, bool),
}

impl Rule {
    fn says(&mut self, muted: bool) {
        if self.muted != Some(muted) {
            (self.muted, self.mute, self.shown, self.seen) =
                (Some(muted), self.mute + 1, false, false);
        }
    }

    /// What the core should take now for the presses that wait. Only one press, made at a mute
    /// the user had seen and still at it, may toggle: two the user made without an answer in
    /// between only mute.
    fn answer(&mut self) -> UserInput {
        let (presses, seen_then) = std::mem::take(&mut self.waiting);
        if presses == 1 && seen_then && self.muted == Some(true) && self.seen {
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
    let mut told = 0;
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
                if rule.waiting.0 == 0 {
                    rule.waiting.1 = rule.muted == Some(true) && rule.seen;
                }
                rule.waiting.0 += 1;
                desk.ask(UserInput::ToggleMute);
            }
            Step::Lapse => {
                desk.lapse(&mut desk.lock());
                // A pause with a press waiting is a short one, so it shows the user nothing.
                rule.seen |= rule.shown && rule.waiting.0 == 0;
            }
            Step::Full | Step::Room => {
                rule.full = matches!(step, Step::Full);
                core.make_room(if rule.full { 0 } else { usize::MAX });
            }
        }
        let wanted =
            (matches!(step, Step::Press | Step::Lapse) && rule.waiting.0 > 0 && !rule.full)
                .then(|| rule.answer());
        let heard = core.heard();
        let got = heard.get(told..).unwrap_or_default();
        told = heard.len();
        if got != wanted.as_slice() {
            return Err(format!("step {at} reached the core as {got:?}, not {wanted:?}"));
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
            for start in STARTS {
                if let Err(broke) = play(&[start, &script].concat()) {
                    panic!("{start:?} then {script:?}: {broke}");
                }
                played += 1;
            }
        }
    }
    let orders = (1..=LONGEST).map(|len| STEPS.len().pow(len)).sum::<usize>();
    assert_eq!(played, orders * STARTS.len(), "every order");
}
