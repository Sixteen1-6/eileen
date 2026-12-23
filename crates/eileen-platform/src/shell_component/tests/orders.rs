//! Every order of a short script of mutes, drawings, pauses and presses, against the one rule
//! that keeps the microphone off: a press reaches the core as a toggle only at a mute that a
//! drawing made for that very mute showed, and a full pause lapsed since, both when the user
//! pressed and when the core takes the press, which a full queue can put off. Beside it, the
//! core's own mute is played, which the desk learns only from snapshots: a toggle the core takes
//! while it is muted must undo the very mute the user saw. A bench test after it walks one such
//! order through the keeper: a toggle answered by snapshots that leave the mute as it was.

use super::super::*;
use super::{Bench, Core, Queue, Seen, controls, hud};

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
    /// Something besides the shell mutes the core (a program, the HUD, the CLI), and the
    /// snapshot that tells of it is held, as the driver holds and merges them for a moment. A
    /// press the core took is likewise in flight until the next `Muted` or `Listening`.
    Elsewhere,
    /// A snapshot the core made before it read the presses in flight comes now: it tells of the
    /// mute before them.
    Stale,
}

const STEPS: [Step; 10] = [
    Step::Muted,
    Step::Listening,
    Step::Drew,
    Step::Refused,
    Step::Press,
    Step::Lapse,
    Step::Full,
    Step::Room,
    Step::Elsewhere,
    Step::Stale,
];
/// Enough for a late answer that comes after an unmute and a new mute, with the pause and the
/// press after it, and, from a mute the user knows, for a press the full queue holds while the
/// core unmutes and mutes again, and for a drawing that answers after a toggle and a mute from
/// elsewhere, with the pause and the press after it.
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
    /// A drawing of the present mute worked; once a pause lapses after it, the user saw it.
    shown: bool,
    /// A toggle went to the core, and no snapshot that changed the mute came after it, nor a
    /// keep: what the tray shows may be a mute the core has left, so no drawing shows the user
    /// anything.
    asked: bool,
    full: bool,
    /// Presses the core has not taken, and whether the first came at a mute the user had seen.
    waiting: (u32, bool),
    /// The core's own mute, and a count of its changes.
    core: (bool, u64),
    /// The core's count at the last snapshot.
    snap: u64,
    /// The core's count at the snapshot of the mute the user saw, while it is the present one.
    saw: Option<u64>,
    /// The core's mute and count before the first input it took since its last snapshot.
    before: Option<(bool, u64)>,
}

impl Rule {
    /// A snapshot of the core's mute now.
    fn says(&mut self, muted: bool) {
        self.core_mutes(muted);
        self.before = None;
        self.told((muted, self.core.1));
    }

    /// A snapshot of `muted`, made at the core's count `count`. Only one that changes the mute
    /// answers a toggle: one that leaves it as it was may have been made before the core read it.
    fn told(&mut self, (muted, count): (bool, u64)) {
        self.snap = count;
        if self.muted != Some(muted) {
            (self.muted, self.mute, self.shown, self.saw, self.asked) =
                (Some(muted), self.mute + 1, false, None, false);
        }
    }

    /// The core's own mute is now `muted`.
    fn core_mutes(&mut self, muted: bool) {
        if self.core.0 != muted {
            self.core = (muted, self.core.1 + 1);
        }
    }

    /// The core takes `input`: a toggle may undo only the mute the user saw.
    fn core_takes(&mut self, input: &UserInput) -> Result<(), String> {
        self.before.get_or_insert(self.core);
        if *input == UserInput::ToggleMute {
            if self.core.0 && self.saw != Some(self.core.1) {
                return Err("a toggle undid a mute the user never saw".to_owned());
            }
            self.core_mutes(!self.core.0);
        } else if let UserInput::SetMute(muted) = input {
            self.core_mutes(*muted);
        }
        Ok(())
    }

    /// What the core should take now for the presses that wait. Only one press, made at a mute
    /// the user had seen and still at it, may toggle: two the user made without an answer in
    /// between only mute. A toggle the core takes is about to change the mute the user saw, so
    /// until a snapshot answers it and a drawing after that shows it, every press only mutes.
    fn answer(&mut self) -> UserInput {
        let (presses, seen_then) = std::mem::take(&mut self.waiting);
        if presses == 1 && seen_then && self.muted == Some(true) && self.saw.is_some() {
            (self.asked, self.shown, self.saw) = (true, false, None);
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
                if let (Some(number), Some((mute, muted))) = (drawing.take(), rule.drawing.take()) {
                    if matches!(step, Step::Drew) {
                        desk.drew(Some(number));
                        rule.shown |= muted && mute == rule.mute && !rule.asked;
                    } else {
                        // The tray may have lost the icon: what it showed is gone.
                        desk.drew(None);
                        (rule.shown, rule.saw) = (false, None);
                    }
                }
            }
            Step::Press => {
                if rule.waiting.0 == 0 {
                    rule.waiting.1 = rule.muted == Some(true) && rule.saw.is_some();
                }
                rule.waiting.0 += 1;
                desk.ask(UserInput::ToggleMute);
            }
            // The core reads its queue well within a keep, so a keep comes only after the
            // snapshot that answers what it took.
            Step::Lapse if rule.waiting.0 == 0 && rule.asked && rule.before.is_some() => {}
            Step::Lapse => {
                desk.lapse(&mut desk.lock());
                // A keep ends a toggle's wait for a snapshot that changes the mute, and draws.
                rule.asked &= rule.waiting.0 > 0;
                // A pause with a press waiting is a short one, so it shows the user nothing.
                if rule.shown && rule.waiting.0 == 0 && rule.saw.is_none() {
                    rule.saw = Some(rule.snap);
                }
            }
            Step::Elsewhere => rule.core_mutes(true),
            Step::Stale => {
                if let Some(before) = rule.before {
                    rule.told(before);
                    desk.take(hud(if before.0 { MicState::Muted } else { MicState::Listening }));
                }
            }
            Step::Full | Step::Room => {
                rule.full = matches!(step, Step::Full);
                core.make_room(if rule.full { 0 } else { usize::MAX });
            }
        }
        let heard = core.heard();
        let got = heard.get(told..).unwrap_or_default();
        told = heard.len();
        for input in got {
            rule.core_takes(input).map_err(|broke| format!("step {at}: {broke}"))?;
        }
        let wanted =
            (matches!(step, Step::Press | Step::Lapse) && rule.waiting.0 > 0 && !rule.full)
                .then(|| rule.answer());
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

#[test]
fn only_a_changed_mute_or_a_keep_answers_a_toggle() {
    let mut bench = Bench::new(controls(), Seen::default());
    let press = |bench: &Bench| {
        bench.desk.ask(UserInput::ToggleMute);
        bench.core.heard().pop().unwrap()
    };
    bench.core_says(MicState::Muted);
    bench.desk.lapse(&mut bench.desk.lock());
    assert_eq!(press(&bench), UserInput::ToggleMute, "they saw the mute for a second");
    bench.draws();
    bench.core_says(MicState::Muted);
    assert_eq!(bench.desk.lock().notice, Notice::Asked, "a snapshot from before the press");
    assert_eq!(bench.desk.lock().pause(), KEEP_EVERY, "starts no second");
    bench.core_says(MicState::Muted);
    assert_eq!(press(&bench), UserInput::SetMute(true), "nor does one merged with another mute");
    assert!(bench.draws().is_empty(), "nothing to draw yet");
    bench.a_pause_passes();
    assert_eq!(bench.draws().len(), 1, "a keep draws the merged answer");
    assert_eq!(press(&bench), UserInput::SetMute(true), "and the second starts there");
    bench.desk.lapse(&mut bench.desk.lock());
    assert_eq!(press(&bench), UserInput::ToggleMute, "they saw the answer for a second");
}
