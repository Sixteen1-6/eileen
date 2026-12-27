//! The user does what the note says after a refused click on her question, in random histories. On a
//! Mac no click passes for the user's own yet, so the note has to lead to the answer, and a yes costs
//! money.

use std::mem;

use eileen_contracts::core_io::{ActivityEvent, Effect, Input, PlaybackEvent, UserInput};
use eileen_contracts::ids::{TurnId, WallTime, WorkerSessionId};
use proptest::collection::vec;
use proptest::prelude::*;
use proptest::sample::select;

use super::super::calls::microphone;
use super::super::job_credits::{interrupted, paid_in, report};
use super::super::no_speaker::lose;
use super::super::{Harness, brain_turn, delta, done, spoken, typed};
use super::answers::{instead, plays};
use super::{NEXT_RESET, RESET, click, paid, resolved, row};

/// What can happen while the question is open, but for an answer to it.
#[derive(Debug, Clone, Copy)]
enum Event {
    /// So many milliseconds go by.
    Time(u64),
    /// Nobody talks for a second.
    Pause,
    Says(&'static str),
    Types(&'static str),
    Mutes(bool),
    /// A call begins or ends.
    Call(bool),
    /// A video begins or ends.
    Plays(bool),
    /// The speaker goes, or is back.
    Speaker(bool),
    /// The brain answers all that it was asked.
    Answer,
    /// Credits pay for the brain's answers until then.
    Paid(Option<WallTime>),
    /// Credits pay for the job's work, in the place of a limit of all models or of its own.
    JobPaid(bool),
    /// The job's turn ends, since it was interrupted.
    Interrupted,
}

const QUESTION: Event = Event::Says("Eileen, how deep is it?");

/// What brings the question up.
const FIRST: [&[Event]; 3] = [
    &[QUESTION, Event::Paid(RESET), Event::Answer],
    &[Event::JobPaid(false)],
    &[Event::JobPaid(true)],
];

const EVENTS: [Event; 22] = [
    Event::Time(500),
    Event::Time(5_000),
    Event::Time(21_000),
    Event::Pause,
    Event::Pause,
    QUESTION,
    Event::Says("the weather is nice"),
    Event::Types("How far is the sea?"),
    Event::Mutes(true),
    Event::Mutes(false),
    Event::Call(true),
    Event::Call(false),
    Event::Plays(true),
    Event::Plays(false),
    Event::Speaker(false),
    Event::Speaker(true),
    Event::Answer,
    Event::Paid(RESET),
    Event::Paid(NEXT_RESET),
    Event::JobPaid(false),
    Event::JobPaid(true),
    Event::Interrupted,
];

struct History {
    h: Harness,
    job: WorkerSessionId,
    speaker: bool,
    /// What the brain has yet to answer.
    asked: Vec<TurnId>,
}

impl History {
    fn happens(&mut self, event: Event) {
        let h = &mut self.h;
        let effects = match event {
            Event::Time(ms) => {
                h.wait(ms);
                Vec::new()
            }
            Event::Pause => {
                h.wait(1_000);
                h.step(Input::Activity(ActivityEvent::PhysicalInput))
            }
            Event::Says(text) => h.say(text),
            Event::Types(text) => h.step(typed(text)),
            Event::Mutes(muted) => h.step(Input::User(UserInput::SetMute(muted))),
            Event::Call(begins) => h.step(microphone(begins)),
            Event::Plays(begins) => h.step(plays(begins)),
            Event::Speaker(there) => {
                self.speaker = there;
                if there { h.step(Input::Playback(PlaybackEvent::DeviceChanged)) } else { lose(h) }
            }
            Event::Answer => {
                let mut effects = Vec::new();
                for turn in mem::take(&mut self.asked) {
                    effects.extend(h.step(delta(turn, "Two miles.")));
                    effects.extend(h.step(done(turn)));
                }
                effects
            }
            Event::Paid(resets_at) => h.step(paid(resets_at)),
            Event::JobPaid(model_only) => h.step(paid_in(self.job, model_only)),
            Event::Interrupted => h.step(Input::Worker(self.job, interrupted())),
        };
        self.hears(&effects);
    }

    /// The user hears what she says to its end, or has it on the HUD without a speaker.
    fn hears(&mut self, effects: &[Effect]) {
        self.asked.extend(brain_turn(effects).map(|(turn, _)| turn));
        if self.speaker {
            self.h.hear(effects);
        } else if !spoken(effects).is_empty() {
            let effects = lose(&mut self.h);
            self.asked.extend(brain_turn(&effects).map(|(turn, _)| turn));
        }
    }

    /// The user does what the note says to answer with this word.
    fn follows(&mut self, note: &str, word: &str) -> Vec<Effect> {
        let named = format!("Eileen, {word}");
        match note {
            "Say yes or no." => {
                self.h.wait(1_000);
                self.h.say(word)
            }
            "Say yes or no with my name." => self.h.say(&named),
            "Say \"go on\" with my name, and I'll ask again." => self.h.say("Eileen, go on"),
            "Say yes or no once I have asked." => {
                self.happens(Event::Pause);
                Vec::new()
            }
            "No spoken answer counts either while another app uses the microphone." => {
                self.happens(Event::Call(true));
                let effects = self.h.say(&named);
                assert_eq!(resolved(&effects), None);
                self.hears(&effects);
                self.h.step(microphone(false))
            }
            "No spoken answer counts either while something else plays, so pause it first." => {
                self.happens(Event::Plays(true));
                let effects = self.h.say(word);
                assert_eq!(resolved(&effects), None);
                self.hears(&effects);
                self.h.step(plays(false))
            }
            _ => {
                assert!(note.ends_with(" to turn it on."), "{note:?}");
                self.h.step(Input::User(UserInput::SetMute(false)))
            }
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1_000))]
    /// Whatever has happened, and whatever still happens between a look at the note and the first
    /// few things that the user does.
    #[test]
    fn whoever_does_what_the_note_says_gives_the_answer_that_they_clicked(
        first in select(&FIRST[..]),
        then in vec(select(&EVENTS[..]), 0..10),
        meanwhile in vec(select(&EVENTS[..]), 0..3),
        yes in any::<bool>(),
    ) {
        let mut h = Harness::new();
        let (_, job) = report(&mut h);
        let mut history = History { h, job, speaker: true, asked: Vec::new() };
        for &event in first.iter().chain(&then) {
            history.happens(event);
        }
        let Some(id) = row(&history.h).map(|row| row.id) else { return Ok(()) };
        let mut effects = history.h.step(click(id, yes, false));
        let mut meanwhile = meanwhile.into_iter();
        let mut answer = None;
        for _ in 0..12 {
            answer = resolved(&effects).map(|(allowed, _)| allowed);
            if answer.is_some() {
                break;
            }
            let note = instead(&history.h).to_owned();
            history.hears(&effects);
            history.happens(meanwhile.next().unwrap_or(Event::Answer));
            // It can end by itself, or give way to another.
            if row(&history.h).is_none_or(|row| row.id != id) {
                return Ok(());
            }
            effects = history.follows(&note, if yes { "yes" } else { "no" });
        }
        prop_assert_eq!(answer, Some(yes));
    }
}
