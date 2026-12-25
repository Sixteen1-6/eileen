//! What the demo shows: a step at a time, each for as long as it says, and what a click changes.

use std::time::Duration;

use eileen_contracts::bus::VoiceApproval;
use eileen_contracts::hud::{
    Corner, HeardLine, HudApproval, HudInput, HudJob, HudLayout, HudPanel, HudState, Indicators,
    MicState, MuteMark,
};
use eileen_contracts::ids::{ApprovalId, JobId, Personal, TurnId, Untrusted, WallTime};
use eileen_contracts::jobs::{JobStatus, Tier};
use serde_json::Value;

/// The story, somewhere in the middle.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Story {
    /// What the HUD shows now.
    pub(crate) state: HudState,
    /// When the next step comes.
    ends: WallTime,
    /// Which one that is.
    next: usize,
}

/// What a step changes, given the time, and for how many seconds it shows.
type Step = (fn(&mut HudState, WallTime), i64);

const STEPS: [Step; 12] = [
    (
        |hud, _| says(hud, "Hello. This is only a demo: a short story plays and nobody hears you."),
        8,
    ),
    (
        |hud, _| {
            (hud.speaking, hud.mic) = (None, MicState::Hearing { level_pct: 55 });
            hears(hud, "How did the tests", false);
        },
        2,
    ),
    (|hud, _| hears(hud, "How did the tests do last night?", true), 2),
    (
        |hud, _| {
            (hud.mic, hud.conversation) = (MicState::Listening, Some(20));
            says(hud, "Two of 214 failed, both in the login. Shall I look into them?");
            let failed = "Failed last night:\n- login keeps the session\n- login ends an old one";
            hud.panel = Some(HudPanel::Markdown(Untrusted::new(failed.to_owned())));
        },
        10,
    ),
    (
        |hud, _| {
            (hud.speaking, hud.panel) = (None, None);
            hears(hud, "Yes, please.", true);
        },
        2,
    ),
    (
        |hud, _| {
            (hud.heard, hud.conversation) = (None, None);
            hud.suggestions = ["pause the job", "show me the changes"].map(str::to_owned).into();
            hud.jobs = vec![job(1, "Fix the login tests", JobStatus::Running)];
            works(hud, "Reads the two tests", 15);
        },
        4,
    ),
    (
        |hud, _| {
            hud.jobs.push(job(2, "Render the trailer", JobStatus::Queued));
            works(hud, "Found it: a slow clock", 45);
        },
        8,
    ),
    (|hud, _| works(hud, "Runs all the tests again", 80), 4),
    (
        |hud, now| {
            works(hud, "Has a fix ready", 95);
            hud.jobs.iter_mut().take(1).for_each(|job| job.status = JobStatus::AwaitingApproval);
            hud.approvals = vec![HudApproval {
                id: ApprovalId::from_parts(0, 1),
                summary: "Push the fix to the branch login-clock".to_owned(),
                tier: Tier::Consequential,
                seconds_left_voice: None,
                deadline: after(now, ASKS),
                voice: VoiceApproval::ActionWord {
                    word: "push".to_owned(),
                    speaker_match_required: false,
                },
            }];
        },
        ASKS,
    ),
    (
        |hud, _| {
            ends(hud, JobStatus::Completed, "The fix is on this Mac");
            says(hud, "Nobody said yes, so nothing was pushed.");
        },
        6,
    ),
    (
        |hud, _| {
            hud.jobs.clear();
            says(hud, "Here you choose where I sit, how large I am and how much shows through.");
            hud.panel = Some(HudPanel::CommonSettings);
        },
        CHOOSES,
    ),
    (
        |hud, _| {
            hud.speaking = None;
            hud.panel = Some(HudPanel::Confirm {
                image: None,
                question: "That was all of it. Once more?".to_owned(),
                options: ["Once more", "Enough"].map(str::to_owned).into(),
                id: ONCE_MORE,
            });
        },
        CHOOSES,
    ),
];

/// For how many seconds the approval is open.
const ASKS: i64 = 30;
/// For how many seconds a panel waits for the next click.
const CHOOSES: i64 = 90;
/// The id of the question at the end.
const ONCE_MORE: u64 = 1;

impl Story {
    /// The story at its first step.
    pub(crate) fn new(now: WallTime) -> Self {
        let layout = HudLayout {
            corner: Corner::BottomRight,
            scale_pct: 100,
            opacity_pct: 90,
            show_transcript: true,
            high_contrast: false,
        };
        let state = HudState {
            v: 1,
            layout,
            mic: MicState::Listening,
            mute: MuteMark::default(),
            conversation: None,
            heard: None,
            speaking: None,
            jobs: Vec::new(),
            approvals: Vec::new(),
            intent: None,
            input_lock: None,
            lease: None,
            watch: None,
            panel: None,
            suggestions: Vec::new(),
            first_run: None,
            indicators: Indicators::default(),
        };
        let mut story = Self { state, ends: now, next: 0 };
        story.goes_on(now);
        story
    }

    /// For how long this still shows when nobody clicks. While the microphone is off the story
    /// waits.
    pub(crate) fn lasts(&self, now: WallTime) -> Duration {
        let left = u64::try_from(self.ends.0.saturating_sub(now.0)).unwrap_or_default();
        if self.state.mic == MicState::Muted { Duration::MAX } else { Duration::from_micros(left) }
    }

    /// Takes the next step, or answers false when there is none.
    pub(crate) fn goes_on(&mut self, now: WallTime) -> bool {
        let Some((step, seconds)) = STEPS.get(self.next) else { return false };
        step(&mut self.state, now);
        (self.ends, self.next) = (after(now, *seconds), self.next + 1);
        true
    }

    /// Does what a click asks for, as far as it shows, and answers whether the story goes on.
    #[expect(
        clippy::wildcard_enum_match_arm,
        reason = "the story shows few of the controls that a click can come from"
    )]
    pub(crate) fn takes(&mut self, click: &HudInput, physical: bool, now: WallTime) -> bool {
        let hud = &mut self.state;
        match click {
            HudInput::Mute => (hud.mic, hud.mute.epoch) = (MicState::Muted, hud.mute.epoch + 1),
            HudInput::Unmute { epoch } if *epoch == hud.mute.epoch => {
                (hud.mic, hud.mute.epoch) = (MicState::Listening, epoch + 1);
            }
            HudInput::StartAnyway(id) => {
                let queued = hud.jobs.iter_mut().filter(|job| job.id == *id);
                queued.for_each(|job| job.status = JobStatus::Running);
            }
            HudInput::Approve(_) => {
                ends(hud, JobStatus::Completed, "Pushed to login-clock");
                let not_yet = "In this story your click is enough. For real it isn't yet: I can't \
                    tell your hand from a program on a Mac.";
                says(hud, if physical { "Pushed, as far as this story goes." } else { not_yet });
                self.skips(now);
            }
            HudInput::Deny(_) => {
                ends(hud, JobStatus::Cancelled, "Nothing was pushed");
                says(hud, "Then I leave it as it is.");
                self.skips(now);
            }
            HudInput::SetSetting { key, value } => {
                sets(&mut hud.layout, key, value.get());
                self.ends = after(now, CHOOSES);
            }
            HudInput::Answer { id: ONCE_MORE, option: 0 } => {
                let (layout, mute) = (hud.layout, hud.mute);
                *self = Self::new(now);
                (self.state.layout, self.state.mute) = (layout, mute);
            }
            HudInput::Answer { .. } => return false,
            HudInput::DismissPanel => return self.goes_on(now),
            _ => {}
        }
        true
    }

    /// Leaves out the next step, in which nobody answers, and shows this for as long.
    const fn skips(&mut self, now: WallTime) {
        (self.ends, self.next) = (after(now, 8), self.next + 1);
    }
}

/// So many seconds from now.
const fn after(now: WallTime, seconds: i64) -> WallTime {
    WallTime(now.0 + seconds * 1_000_000)
}

fn says(hud: &mut HudState, words: &str) {
    (hud.heard, hud.speaking) = (None, Some(words.to_owned()));
}

fn hears(hud: &mut HudState, words: &str, is_final: bool) {
    let text = Personal::new(words.to_owned());
    let turn = TurnId::from_parts(0, 1);
    hud.heard = Some(HeardLine { text, is_final, addressed: Some(true), turn });
}

fn job(n: u8, name: &str, status: JobStatus) -> HudJob {
    HudJob {
        id: JobId::from_parts(0, n.into()),
        name: name.to_owned(),
        ordinal: Some(n),
        route: "Claude".to_owned(),
        status,
        line: None,
        pct: None,
        focus: false,
        paused: false,
    }
}

/// The first job says where it is.
fn works(hud: &mut HudState, line: &str, pct: u8) {
    if let Some(job) = hud.jobs.first_mut() {
        (job.line, job.pct) = (Some(Untrusted::new(line.to_owned())), Some(pct));
    }
}

/// The approval is over, and with it the first job.
fn ends(hud: &mut HudState, status: JobStatus, line: &str) {
    (hud.approvals, hud.suggestions) = (Vec::new(), Vec::new());
    if let Some(job) = hud.jobs.first_mut() {
        (job.status, job.line, job.pct) = (status, Some(Untrusted::new(line.to_owned())), None);
    }
}

/// Sets what a choice of the settings panel names: `hud.corner` is the layout's `corner`.
fn sets(layout: &mut HudLayout, key: &str, value: &Value) {
    let fields = serde_json::to_value(*layout).ok();
    if let Some((Value::Object(mut fields), name)) = fields.zip(key.strip_prefix("hud.")) {
        fields.insert(name.to_owned(), value.clone());
        *layout = serde_json::from_value(Value::Object(fields)).unwrap_or(*layout);
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use eileen_contracts::hud::{Corner, HudInput};
    use eileen_contracts::ids::{Personal, WallTime};
    use eileen_hud::draw::{Rect, Weight};
    use eileen_hud::layout::{Screen, Standing, layout};
    use eileen_hud::protocol::{decode_state, encode_state};
    use eileen_hud::text::{Extent, TextMeasure};
    use serde_json::{Value, json};

    use super::{ONCE_MORE, STEPS, Story};

    const NOW: WallTime = WallTime(0);

    /// An engine whose characters are three fifths as wide as they are high.
    #[derive(Debug)]
    struct Typewriter;

    impl TextMeasure for Typewriter {
        fn measure(&self, content: &str, width: u32, size: u32, _: Weight) -> Option<Extent> {
            let fits = usize::try_from(width * 5 / (size * 3)).unwrap().max(1);
            let lines = content.lines().map(|line| line.chars().count().div_ceil(fits).max(1));
            Some(Extent { lines: u32::try_from(lines.sum::<usize>()).unwrap(), width })
        }
    }

    /// What the clicks on the strip ask for at this step.
    fn controls(story: &Story) -> Vec<HudInput> {
        let work_area = Rect { x: 0, y: 33, w: 1512, h: 880 };
        let screen = Screen { work_area, dpi_pct: 100 };
        let frame = layout(&story.state, Standing::Latest, &screen, NOW, &Typewriter);
        frame.strip.hits().map(|(_, input)| input.clone()).collect()
    }

    fn setting(key: &str, value: Value) -> HudInput {
        HudInput::SetSetting { key: key.to_owned(), value: Personal::new(value) }
    }

    #[test]
    fn the_hud_shows_every_step_and_no_control_is_dead() {
        let mut story = Story::new(NOW);
        let mut steps = 1;
        loop {
            let line = encode_state(&story.state).unwrap();
            assert_eq!(decode_state(&line).unwrap(), story.state, "step {steps}");
            for control in controls(&story) {
                let mut then = story.clone();
                let ended = !then.takes(&control, false, NOW);
                assert!(ended || then != story, "step {steps}: nothing comes of {control:?}");
            }
            if !story.goes_on(NOW) {
                break;
            }
            steps += 1;
        }
        assert_eq!(steps, STEPS.len());
    }

    #[test]
    fn it_starts_again_as_the_user_has_set_it_or_ends() {
        let mut story = Story::new(NOW);
        while story.goes_on(NOW) {}
        assert!(story.takes(&setting("hud.corner", json!("top_left")), false, NOW));
        let mut ended = story.clone();
        assert!(!ended.takes(&HudInput::Answer { id: ONCE_MORE, option: 1 }, false, NOW));
        assert!(story.takes(&HudInput::Answer { id: ONCE_MORE, option: 0 }, false, NOW));
        assert_eq!(story.state.speaking, Story::new(NOW).state.speaking);
        assert_eq!(story.state.layout.corner, Corner::TopLeft);
    }

    #[test]
    fn it_waits_while_the_microphone_is_off() {
        let mut story = Story::new(NOW);
        let first = story.lasts(NOW);
        assert!(first > Duration::ZERO);
        assert!(story.takes(&HudInput::Mute, false, NOW));
        assert_eq!(story.lasts(NOW), Duration::MAX);
        let epoch = story.state.mute.epoch;
        assert!(story.takes(&HudInput::Unmute { epoch: epoch + 1 }, false, NOW));
        assert_eq!(story.lasts(NOW), Duration::MAX, "that names another mute");
        assert!(story.takes(&HudInput::Unmute { epoch }, false, NOW));
        assert_eq!(story.lasts(NOW), first);
    }
}
