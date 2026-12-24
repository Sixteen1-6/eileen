//! Every order of a short script of mutes, drawings, pauses and presses, against the one rule
//! that keeps the microphone off: a press opens the microphone only when it names the very mute
//! the core holds, and only a press the user made at a mute that a drawing made for that very
//! mute showed, with a full pause lapsed since, may name one. Beside the desk, the core is
//! played: its own mute and number, the compare it makes when it reads a press, mutes from
//! elsewhere whose snapshots are held, and snapshots made before it read the presses in flight.
//! The core may read its queue at any time, even after a keep: nothing rests on when. A bench
//! test after it walks a press whose answer leaves the mute as it was.

use eileen_contracts::hud::{MuteMark, MuteSeen};
use eileen_contracts::ids::PressId;

use super::super::*;
use super::{Bench, Core, Queue, Seen, controls, said, seen_of};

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
/// core unmutes and mutes again, and for two quick presses with a mute from elsewhere between.
const LONGEST: u32 = 6;
/// Where a script starts: from nothing, and from a mute the tray showed for a pause.
const STARTS: [&[Step]; 2] = [&[], &[Step::Muted, Step::Drew, Step::Lapse]];

/// The core's mute, its number, and the last press it took.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Held {
    muted: bool,
    epoch: u64,
    answers: Option<u64>,
}

/// The rule, kept apart from the desk: what the user could see, and the core.
#[derive(Default)]
struct Rule {
    /// The mute and number of the last snapshot the desk has.
    told: Option<(bool, u64)>,
    /// What the drawing under way was made for.
    drawing: Option<(bool, u64)>,
    /// A drawing of the present mute worked; once a pause lapses after it, the user saw it.
    shown: bool,
    /// The number of the mute the user saw, while it is the one the desk has.
    saw: Option<u64>,
    full: bool,
    /// Presses the core has not taken, the first one's number, and the mute it saw.
    waiting: (u32, u64, Option<u64>),
    /// The next press's number.
    next_press: u64,
    core: Held,
    /// The core before the first input it took since its last snapshot.
    before: Option<Held>,
}

impl Rule {
    /// A snapshot of the core now, which first mutes or unmutes itself.
    fn says(&mut self, muted: bool) -> Held {
        self.core_mutes(muted);
        self.before = None;
        self.told(self.core)
    }

    /// The desk gets a snapshot of `held`: a new mute or number forgets what the user saw.
    fn told(&mut self, held: Held) -> Held {
        if self.told != Some((held.muted, held.epoch)) {
            (self.told, self.shown, self.saw) = (Some((held.muted, held.epoch)), false, None);
        }
        held
    }

    /// The core's own mute is now `muted`.
    fn core_mutes(&mut self, muted: bool) {
        if self.core.muted != muted {
            (self.core.muted, self.core.epoch) = (muted, self.core.epoch + 1);
        }
    }

    /// The core takes `input`: a press unmutes only the mute it names, and only a press the
    /// user made at that very mute, seen for a pause, may name it.
    fn core_takes(&mut self, input: &UserInput) -> Result<(), String> {
        self.before.get_or_insert(self.core);
        if let UserInput::MutePress { press, seen } = input {
            let this = MuteSeen { muted: true, epoch: self.core.epoch };
            let unmutes = self.core.muted && *seen == Some(this);
            let (presses, _, saw_then) = self.waiting;
            if unmutes && (presses != 1 || saw_then != Some(self.core.epoch)) {
                return Err("a press opened the microphone at a mute the user never saw".into());
            }
            self.core_mutes(!unmutes);
            self.core.answers = Some(press.0);
        } else if *input == UserInput::SetMute(true) {
            self.core_mutes(true);
        } else {
            return Err(format!("the desk sent {input:?}"));
        }
        Ok(())
    }

    /// What the core should take now for the presses that wait: one press as it was made, with
    /// the mute the user had seen when they pressed; two the user made without an answer in
    /// between only mute.
    fn answer(&mut self) -> UserInput {
        let (presses, press, saw_then) = std::mem::take(&mut self.waiting);
        if presses == 1 {
            let seen = saw_then.map(|epoch| MuteSeen { muted: true, epoch });
            UserInput::MutePress { press: PressId(press), seen }
        } else {
            UserInput::SetMute(true)
        }
    }
}

/// A snapshot of `held`, as the core sends it.
fn snapshot(held: Held) -> Envelope<Effect> {
    let mic = if held.muted { MicState::Muted } else { MicState::Listening };
    said(mic, MuteMark { epoch: held.epoch, answers: held.answers.map(PressId) })
}

/// Plays `script` on a desk, as the thread would around it, and says at which step the desk
/// broke the rule.
fn play(script: &[Step]) -> Result<(), String> {
    let core = Core::with_room(usize::MAX);
    let mut told = 0;
    let desk = Desk::new(Box::new(Queue(Arc::clone(&core))));
    let mut rule = Rule::default();
    // What the drawing under way carries, from the thread's own work.
    let mut drawing: Option<Option<MuteSeen>> = None;
    for (at, step) in script.iter().enumerate() {
        match step {
            Step::Muted | Step::Listening => {
                let held = rule.says(matches!(step, Step::Muted));
                desk.take(snapshot(held));
            }
            Step::Drew | Step::Refused => {
                if let Some(mark) = drawing.take() {
                    let made_for = rule.drawing.take();
                    if matches!(step, Step::Drew) {
                        desk.drew(mark);
                        rule.shown |= made_for == rule.told && made_for.is_some_and(|(m, _)| m);
                    } else {
                        // The tray may have lost the icon: what it showed is gone.
                        desk.drew(None);
                        (rule.shown, rule.saw) = (false, None);
                    }
                }
            }
            Step::Press => {
                if rule.waiting.0 == 0 {
                    rule.waiting = (0, rule.next_press, rule.saw);
                    rule.next_press += 1;
                }
                rule.waiting.0 += 1;
                desk.ask(&UserInput::ToggleMute);
            }
            Step::Lapse => {
                desk.lapse(&mut desk.lock());
                // A pause with a press waiting is a short one, so it shows the user nothing.
                if rule.shown && rule.waiting.0 == 0 && rule.saw.is_none() {
                    rule.saw = rule.told.map(|(_, epoch)| epoch);
                }
            }
            Step::Elsewhere => rule.core_mutes(true),
            Step::Stale => {
                if let Some(before) = rule.before {
                    desk.take(snapshot(rule.told(before)));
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
            drawing = Some(work.mark);
            rule.drawing = rule.told;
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
fn a_press_answered_with_the_mute_as_it_was_leaves_the_next_press_free() {
    let mut bench = Bench::new(controls(), Seen::default());
    let press = |bench: &Bench| {
        bench.desk.ask(&UserInput::ToggleMute);
        seen_of(&bench.core.heard().pop().unwrap())
    };
    bench.desk.take(said(MicState::Muted, MuteMark { epoch: 4, answers: None }));
    bench.turn();
    bench.desk.lapse(&mut bench.desk.lock());
    assert_eq!(press(&bench), Some(4), "they saw mute 4 for a second");
    assert_eq!(press(&bench), Some(4), "a second quick press names it too: the core mutes it");
    // A mute from elsewhere came first, so the core muted for both and the mute did not move.
    let answered = MuteMark { epoch: 6, answers: Some(PressId(1)) };
    bench.desk.take(said(MicState::Muted, answered));
    assert_eq!(press(&bench), None, "mute 6 has not been shown");
    assert!(bench.turn(), "it is drawn");
    bench.desk.lapse(&mut bench.desk.lock());
    assert_eq!(press(&bench), Some(6), "no keep to wait for: once seen, it is named");
    let heard = bench.core.heard();
    let numbers: Vec<u64> = heard
        .iter()
        .filter_map(|input| {
            if let UserInput::MutePress { press, .. } = input { Some(press.0) } else { None }
        })
        .collect();
    assert_eq!(numbers, [0, 1, 2, 3], "numbered in the order heard");
}
