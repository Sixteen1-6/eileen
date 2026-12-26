//! What the demo shows: a step at a time, each for as long as it says, and what a click changes.

use std::time::Duration;

use eileen_contracts::bus::VoiceApproval;
use eileen_contracts::hud::{
    Corner, HeardLine, HudApproval, HudBypass, HudBypassCover, HudBypassedCall, HudInput, HudJob,
    HudLayout, HudPanel, HudState, Indicators, MicState, MuteMark,
};
use eileen_contracts::ids::{ApprovalId, JobId, Personal, TurnId, Untrusted, WallTime};
use eileen_contracts::jobs::{JobStatus, Tier};
use serde_json::Value;

/// The story, somewhere in the middle.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Story {
    /// What the HUD shows now.
    pub(crate) state: HudState,
    /// When this step began.
    began: WallTime,
    /// When the next one comes.
    ends: WallTime,
    /// Which one that is.
    next: usize,
}

/// What a step changes, given the time, and for how many seconds it shows.
type Step = (fn(&mut HudState, WallTime), i64);

pub(crate) const STEPS: [Step; 13] = [
    (
        |hud, _| says(hud, "Hello. This is only a demo: a short story plays and nobody hears you."),
        12,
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
            hud.panel = Some(HudPanel::Markdown(Untrusted::new(tests_of_the_night())));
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
            hud.jobs.push(job(2, RENDER, JobStatus::Queued));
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
            hud.jobs = vec![job(2, RENDER, JobStatus::Running)];
            works(hud, "Clears out old files", 35);
            says(
                hud,
                "While you let me do everything without asking, this bar stays. A click ends it.",
            );
            let cover = HudBypassCover { what: RENDER.to_owned(), seconds_left: None };
            hud.indicators.bypass = Some(HudBypass { covers: vec![cover], let_through: 2 });
        },
        16,
    ),
    (
        |hud, _| {
            (hud.indicators.bypass, hud.jobs) = (None, Vec::new());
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

/// For how many seconds what a click changed shows at least, so that it can be read.
const READS: i64 = 8;
/// For how many seconds the approval is open.
const ASKS: i64 = 30;
/// For how many seconds a panel waits for the next click.
const CHOOSES: i64 = 90;
/// The name of the second job.
const RENDER: &str = "Render the trailer";
/// The id of the question at the end.
pub(crate) const ONCE_MORE: u64 = 1;
/// The words after a click that turned the microphone off.
pub(crate) const WAITS: &str =
    "My microphone is off, so the story waits until you click on it again.";
/// The last words after a click that Eileen takes only from the user's own hand, when it was that.
pub(crate) const YOURS: &str = "I could tell that this click was your own hand's.";
/// The words after such a click when nothing says that it was.
pub(crate) const ANYONES: &str = "In this story any click will do. For real it has to be your own \
    hand's, and I can't tell that this one was.";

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
            v: 3,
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
            hint: None,
            suggestions: Vec::new(),
            first_run: None,
            indicators: Indicators::default(),
        };
        let mut story = Self { state, began: now, ends: now, next: 0 };
        story.goes_on(now);
        story
    }

    /// For how long this still shows when nobody clicks. While the microphone is off the story
    /// waits, but an open approval keeps its deadline.
    pub(crate) fn lasts(&self, now: WallTime) -> Duration {
        if self.state.mic == MicState::Muted && self.state.approvals.is_empty() {
            return Duration::MAX;
        }
        let left = self.ends.0.saturating_sub(now.0);
        Duration::from_micros(u64::try_from(left).unwrap_or_default())
    }

    /// Takes the next step, or answers false when there is none.
    pub(crate) fn goes_on(&mut self, now: WallTime) -> bool {
        let Some((step, seconds)) = STEPS.get(self.next) else { return false };
        step(&mut self.state, now);
        (self.began, self.ends, self.next) = (now, after(now, *seconds), self.next + 1);
        true
    }

    /// Does what a click asks for, as far as it shows, and answers whether the story goes on.
    #[expect(
        clippy::wildcard_enum_match_arm,
        reason = "the story shows few of the controls that a click can come from"
    )]
    pub(crate) fn takes(&mut self, click: &HudInput, physical: bool, now: WallTime) -> bool {
        let hud = &mut self.state;
        let muted = hud.mic == MicState::Muted;
        let asks = |id| hud.approvals.iter().any(|approval| approval.id == id);
        match click {
            HudInput::Mute if !muted => {
                (hud.mic, hud.mute.epoch) = (MicState::Muted, hud.mute.epoch + 1);
                says(hud, WAITS);
            }
            HudInput::Unmute { epoch } if muted && *epoch == hud.mute.epoch => {
                (hud.mic, hud.mute.epoch) = (MicState::Listening, epoch + 1);
                self.answers("The story goes on.", physical, now);
            }
            HudInput::StartAnyway(id) => {
                let queued = hud.jobs.iter_mut().filter(|job| job.id == *id);
                queued.for_each(|job| job.status = JobStatus::Running);
                self.answers("Then it starts right away.", physical, now);
            }
            HudInput::Approve(id) if asks(*id) => {
                ends(hud, JobStatus::Completed, "Nothing was really pushed");
                self.skips(now);
                self.answers("Then I would push it now.", physical, now);
            }
            HudInput::Deny(id) if asks(*id) => {
                says(hud, "Then I leave it as it is.");
                ends(hud, JobStatus::Cancelled, "Nothing was pushed");
                self.skips(now);
                self.stays(READS, now);
            }
            HudInput::EndBypass if hud.indicators.bypass.is_some() => {
                hud.indicators.bypass = None;
                says(hud, "From now on I ask you again.");
                self.stays(READS, now);
            }
            HudInput::ShowBypassed => {
                hud.panel = Some(let_through(self.began));
                self.stays(CHOOSES, now);
            }
            // Somebody reads on, so the text stays.
            HudInput::Pages { back: true, .. } => self.stays(CHOOSES, now),
            HudInput::SetSetting { key, value } => {
                sets(&mut hud.layout, key, value.get());
                self.stays(CHOOSES, now);
            }
            HudInput::Answer { id: ONCE_MORE, option: 0 } => {
                let HudState { layout, mic, mute, .. } = hud.clone();
                *self = Self::new(now);
                (self.state.layout, self.state.mic, self.state.mute) = (layout, mic, mute);
            }
            HudInput::Answer { .. } => return false,
            HudInput::DismissPanel if self.next == STEPS.len() => return false,
            HudInput::DismissPanel if muted => hud.panel = None,
            HudInput::DismissPanel if hud.indicators.bypass.is_some() => {
                (hud.panel, self.ends) = (None, after(now, READS));
            }
            HudInput::DismissPanel => return self.goes_on(now),
            _ => {}
        }
        true
    }

    /// Says these words after a click that Eileen takes only from the user's own hand, and that it
    /// was one. Without that the click would not do for real, which is all that it says then.
    fn answers(&mut self, words: &str, physical: bool, now: WallTime) {
        let yours = format!("{words} {YOURS}");
        says(&mut self.state, if physical { &yours } else { ANYONES });
        self.stays(READS, now);
    }

    /// Ends this step now, and leaves out the next one, in which nobody has answered.
    const fn skips(&mut self, now: WallTime) {
        (self.ends, self.next) = (now, self.next + 1);
    }

    /// Shows this for so many seconds more at least. An open approval keeps its deadline.
    fn stays(&mut self, seconds: i64, now: WallTime) {
        if self.state.approvals.is_empty() {
            self.ends = self.ends.max(after(now, seconds));
        }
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

/// The two tests that failed and the many that did not, which need several pages on any screen.
fn tests_of_the_night() -> String {
    let parts = ["editor", "export", "player", "search"];
    let passed = (1..=53).flat_map(|nth| parts.map(|part| format!("\n- {part}, test {nth}")));
    let failed =
        "Failed last night:\n- login keeps the session\n- login ends an old one\n\nPassed:";
    failed.to_owned() + &passed.collect::<String>()
}

/// What the second job did as soon as it was not asked.
fn let_through(at: WallTime) -> HudPanel {
    let call = |summary: &str| HudBypassedCall {
        at,
        summary: summary.to_owned(),
        tier: Tier::Consequential,
        by: RENDER.to_owned(),
    };
    let calls =
        vec![call("Empty the folder with the old previews"), call("Delete trailer-draft.mov")];
    HudPanel::Bypassed { calls, older: 0 }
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
