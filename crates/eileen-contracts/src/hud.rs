//! HUD state (BUILD.md section 3.3.6) and the HUD's line protocol.
//!
//! Provisional: WP8 pins this module (BUILD.md section 3.3).
//!
//! Wire: core to HUD `{"v":1,"state":{...}}` per line ([`HudStateLine`]); HUD to core
//! `{"v":1,"input":{...},"physical":true}` per line ([`HudInputLine`]); at most
//! [`MAX_LINE_BYTES`] per line. `physical` is false unless the click passed the check of
//! BUILD.md section 2.9, and always false on Linux and, for now, on macOS; the core ignores
//! non-physical approvals, unmutes, heard lines (`RunHeardLine`), draft and line approvals,
//! accepted route proposals (`AcceptRoute`), "start it anyway" and first-run consent. A click that
//! mutes always counts. Emptying the consent box and ending the bypass mode only take something
//! back, so they always count too.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::bus::VoiceApproval;
use crate::config::DiffLine;
use crate::desktop::Rect;
use crate::ids::{
    ApprovalId, CallId, JobId, Personal, PressId, ProposalId, RouteProposalId, SkillId, TurnId,
    Untrusted, WallTime,
};
use crate::jobs::{JobStatus, Tier};
use crate::learn::RouteKind;
use crate::machine::{FitChoice, FitPause, MachineBench, MachineClass, StagedFeature};
use crate::record::BlobRef;
use crate::schema::Registry;

/// The protocol version both line kinds carry.
pub const PROTOCOL_VERSION: u16 = 1;

/// The longest line either side may send, 64 KiB.
pub const MAX_LINE_BYTES: usize = 64 * 1024;

/// One core-to-HUD line.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HudStateLine {
    /// The protocol version, [`PROTOCOL_VERSION`].
    pub v: u16,
    /// The full state.
    pub state: HudState,
}

/// One HUD-to-core line.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HudInputLine {
    /// The protocol version, [`PROTOCOL_VERSION`].
    pub v: u16,
    /// What was clicked or typed, or which ways the pages turn.
    pub input: HudInput,
    /// Whether the click passed the check of BUILD.md section 2.9 for the user's own hand;
    /// always false on Linux.
    pub physical: bool,
}

/// Everything the HUD shows, as one snapshot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HudState {
    /// The state's own version, bumped when its shape changes.
    pub v: u16,
    /// Where and how the HUD is drawn.
    pub layout: HudLayout,
    /// The microphone.
    pub mic: MicState,
    /// The mute's number and the last press taken.
    #[serde(default)]
    pub mute: MuteMark,
    /// Seconds left in the conversation window.
    pub conversation: Option<u16>,
    /// What was heard.
    pub heard: Option<HeardLine>,
    /// What Eileen says.
    pub speaking: Option<String>,
    /// The live jobs, at most 8.
    pub jobs: Vec<HudJob>,
    /// The open approval questions.
    pub approvals: Vec<HudApproval>,
    /// Where the next click will land.
    pub intent: Option<HudIntent>,
    /// The name of the job holding the mouse and keyboard.
    pub input_lock: Option<String>,
    /// A foreground lease.
    pub lease: Option<HudLease>,
    /// The live thumbnail of a window a job works in.
    pub watch: Option<HudWatch>,
    /// The open panel.
    pub panel: Option<HudPanel>,
    /// Suggestions, at most 3.
    pub suggestions: Vec<String>,
    /// The first run's view, while it runs.
    pub first_run: Option<FirstRunView>,
    /// The small indicators, what the strip's Back and "Save a test" act on, and the bypass mode.
    pub indicators: Indicators,
}

/// The core's mute as a press can name it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MuteMark {
    /// How many times the core's mute has changed. Unique within one life of the core; it is
    /// kept in the snapshot's counters (`mute_epoch`), but a core resumed from a snapshot older
    /// than its last change gives that change's number again, so the shell forgets what it saw
    /// when the core starts again. At `u64::MAX` it stays there and no press unmutes.
    pub epoch: u64,
    /// The last `UserInput::MutePress` the core has taken from the shell, whether or not it
    /// changed the mute. Only the shell's presses: a HUD press, when there is one, gets its own
    /// field, since the HUD is another process with its own numbering.
    pub answers: Option<PressId>,
}

/// What a press saw: the mute the tray had shown for `REACTION` and the number of that mute.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MuteSeen {
    /// Whether the tray showed the core as muted.
    pub muted: bool,
    /// The `MuteMark::epoch` of that mute.
    pub epoch: u64,
}

/// Where and how the HUD is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HudLayout {
    /// The screen corner.
    pub corner: Corner,
    /// Scale, percent.
    pub scale_pct: u16,
    /// Opacity, percent.
    pub opacity_pct: u8,
    /// Whether the transcript line shows.
    pub show_transcript: bool,
    /// High contrast.
    pub high_contrast: bool,
}

/// A screen corner.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Corner {
    /// Top left.
    TopLeft,
    /// Top right.
    TopRight,
    /// Bottom left.
    BottomLeft,
    /// Bottom right.
    #[default]
    BottomRight,
}

/// The microphone, as the HUD shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MicState {
    /// The speech models are loading.
    LoadingSpeech,
    /// Listening, nothing heard.
    Listening,
    /// Hearing speech.
    Hearing {
        /// The input level, percent.
        level_pct: u8,
    },
    /// Muted.
    Muted,
    /// Dictating into a field.
    Dictating {
        /// The field's app.
        target: String,
    },
    /// The speech process is restarting.
    SpeechRestarting,
}

/// What was heard.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HeardLine {
    /// The transcript.
    pub text: Personal<String>,
    /// Whether it is final.
    pub is_final: bool,
    /// Whether it was addressed to Eileen, once decided.
    pub addressed: Option<bool>,
    /// Its turn, for "that was for you".
    pub turn: TurnId,
}

/// A job on the HUD.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HudJob {
    /// The job.
    pub id: JobId,
    /// Its spoken name.
    pub name: String,
    /// Its ordinal.
    pub ordinal: Option<u8>,
    /// Its route's display name.
    pub route: String,
    /// Where it is.
    pub status: JobStatus,
    /// Its last line.
    pub line: Option<Untrusted<String>>,
    /// Progress, percent.
    pub pct: Option<u8>,
    /// Whether the user is focused on it.
    pub focus: bool,
    /// Whether it is paused.
    pub paused: bool,
}

/// An approval question on the HUD.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HudApproval {
    /// The question.
    pub id: ApprovalId,
    /// What the user is shown.
    pub summary: String,
    /// The tier of the call.
    pub tier: Tier,
    /// Seconds left to answer by voice.
    pub seconds_left_voice: Option<u16>,
    /// When it is declined by default.
    pub deadline: WallTime,
    /// Whether and how it can be answered by voice.
    pub voice: VoiceApproval,
}

/// Where the next click will land.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HudIntent {
    /// The target.
    pub rect: Rect,
    /// What it is.
    pub label: String,
}

/// A foreground lease.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HudLease {
    /// A job holds the foreground.
    Active {
        /// The job.
        job: JobId,
        /// Seconds left.
        seconds_left: u16,
    },
    /// The user took over.
    TookOver {
        /// The job that stopped.
        job: JobId,
    },
}

/// The live thumbnail of a window a job works in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HudWatch {
    /// The window.
    pub hwnd: i64,
    /// What to call it.
    pub label: String,
}

/// The HUD's open panel.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HudPanel {
    /// The brain's `---hud---` part.
    Markdown(Untrusted<String>),
    /// What Eileen has learned.
    Learned {
        /// One line per skill.
        lines: Vec<String>,
    },
    /// What Eileen knows about the user.
    Facts {
        /// One line per fact.
        lines: Vec<Personal<String>>,
    },
    /// The files a scenario share would send, with redactions highlighted.
    ScenarioPreview {
        /// The files.
        files: Vec<String>,
        /// How many values were redacted.
        redactions: u32,
    },
    /// A question with options and an optional image.
    Confirm {
        /// The image.
        image: Option<BlobRef>,
        /// The question.
        question: String,
        /// The options.
        options: Vec<String>,
        /// The question's id, for the answer.
        id: u64,
    },
    /// Images to pick from.
    ContactSheet {
        /// The images.
        items: Vec<ContactItem>,
        /// The sheet's id, for the answer.
        id: u64,
    },
    /// A job's changes.
    Diff {
        /// The job.
        job: JobId,
        /// The diff stat.
        stat: String,
        /// The test summary.
        tests: String,
    },
    /// A settings proposal.
    Settings(SettingsPanel),
    /// The common settings as clickable controls (BUILD.md section 1, E14): where the HUD sits,
    /// its size and opacity, and whether it shows what was heard, read from `HudState.layout`.
    /// Each control sends `HudInput::SetSetting` through the normal settings flow.
    CommonSettings,
    /// A drafted skill held for review.
    DraftReview {
        /// The skill.
        skill: SkillId,
        /// Its text.
        text: Untrusted<String>,
        /// The lines held for approval.
        held_lines: Vec<u32>,
    },
    /// A route proposal.
    RouteProposal(RoutePanel),
    /// Voices to pick from.
    VoicePicker {
        /// The picker's id, for the answer.
        id: u64,
        /// The voices.
        voices: Vec<String>,
        /// A sample of each.
        samples: Vec<BlobRef>,
    },
    /// A user error.
    Error {
        /// The error's id, which the Fix button sends back as `HudInput::Fix`.
        id: u64,
        /// The sentence.
        sentence: String,
        /// The fix's button label.
        fix_label: Option<String>,
    },
    /// The version and the credits.
    About {
        /// The version.
        version: String,
        /// The release channel.
        channel: String,
        /// Each component and model with its licence and attribution line.
        credits: Vec<Credit>,
    },
    /// A question from the owner's own Claude session.
    SessionQuestion {
        /// The question's id.
        id: u64,
        /// The session's repository.
        repo: Option<Personal<String>>,
        /// The question.
        question: Untrusted<String>,
    },
    /// The machine panel, for "Eileen, about this PC" (section 2.16).
    Machine(MachineView),
    /// What the bypass mode let through since it was last off for everything, for "what did you let
    /// through" and `HudInput::ShowBypassed` (section 2.20). Once it has ended, what it let through
    /// until then.
    Bypassed {
        /// The calls, the newest first, as many as the line has room for.
        calls: Vec<HudBypassedCall>,
        /// How many older ones are left out.
        older: u32,
    },
}

/// The machine panel (section 2.16). A choice's "Back to automatic" control sends
/// `HudInput::SetSetting` with the key and the value `"auto"`, through the normal settings flow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MachineView {
    /// The plan's summary sentence.
    pub summary: String,
    /// How much room the PC has.
    pub class: MachineClass,
    /// Every row of the plan with its value, reason sentence, source and whether it fits.
    pub choices: Vec<FitChoice>,
    /// The staged features, the speaker check's state and its measured numbers among them.
    pub staged: Vec<StagedFeature>,
    /// What the live re-check let go, and why.
    pub paused: Vec<FitPause>,
    /// The facts in plain lines, from Eileen's own templates.
    pub facts: Vec<String>,
    /// One line per audio endpoint, apart from `facts` because an endpoint's name can name a
    /// person.
    pub endpoints: Vec<Personal<String>>,
    /// The last benchmarks.
    pub benches: Vec<MachineBench>,
}

/// One image on a contact sheet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ContactItem {
    /// The image.
    pub image: BlobRef,
    /// Its label.
    pub label: String,
}

/// A settings proposal on the HUD.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SettingsPanel {
    /// The proposal.
    pub proposal: ProposalId,
    /// What would change.
    pub diff: Vec<DiffLine>,
    /// The sentence Eileen confirms with.
    pub confirm_sentence: String,
    /// Whether it needs a yes.
    pub needs_yes: bool,
}

/// A route proposal on the HUD. A server's fields come from its registry entry alone. No registry
/// vouches for the other kinds, so `verified` is false and Claude suggested them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RoutePanel {
    /// The proposal.
    pub proposal: RouteProposalId,
    /// The app.
    pub app: String,
    /// The kind of route, which decides what accepting it does ([`HudInput::AcceptRoute`]).
    pub kind: RouteKind,
    /// The server's name; for links to the app the scheme they start with, with its colon
    /// (`obsidian:`); for its scripting interface what the guide is called.
    pub server: Untrusted<String>,
    /// The verified namespace's display.
    pub publisher: Option<String>,
    /// The namespace is a domain listed for this app.
    pub from_app_vendor: bool,
    /// Matched to a registry entry.
    pub verified: bool,
    /// What accepting a server installs: the package's name, its exact version and where it comes
    /// from, as in `@bmd/resolve-mcp@1.2.0 (npm)`. A server without one cannot be accepted.
    pub package: Option<Untrusted<String>>,
    /// The server's source repository, or the guide's link. The core sends none with a user name
    /// before its site, as in `https://example.com@other.example`, which reads as the wrong site.
    pub source_url: Untrusted<String>,
    /// The worker's note, fenced.
    pub note: Untrusted<String>,
}

/// One credits line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Credit {
    /// The component or model.
    pub component: String,
    /// Its licence.
    pub licence: String,
    /// Its attribution line.
    pub attribution: String,
}

/// The first run's view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FirstRunView {
    /// The choices on offer.
    pub choices: Vec<FirstRunChoice>,
    /// Whether the own-voice consent box is ticked. The core holds the one tick, set by
    /// [`HudInput::ConsentOwnVoice`] or by "yes, use my voice".
    pub consent_own_voice: bool,
    /// Progress, percent.
    pub progress_pct: Option<u8>,
    /// Whether the reveal is showing.
    pub reveal: bool,
}

/// The small indicators, what the strip's Back and "Save a test" act on, the bypass mode, and the
/// page that was turned by voice.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[expect(clippy::struct_excessive_bools, reason = "one flag per indicator")]
pub struct Indicators {
    /// The learning loop is working.
    pub learning: bool,
    /// Recording is on.
    pub recording: bool,
    /// Off the record.
    pub off_the_record: bool,
    /// Plan usage, percent.
    pub plan_usage_pct: Option<u8>,
    /// The brain is warming up.
    pub brain_warming: bool,
    /// A voice is rendering.
    pub rendering_voice: bool,
    /// Desktop jobs are paused.
    pub desktop_jobs_paused: bool,
    /// The machine chip, which replaces the low-memory flag (section 2.16).
    pub machine: Option<MachineChip>,
    /// The last `Show`, by its call, while the window it brought forward is still in front and the
    /// one that had the front before is still open, so the strip offers Back (section 2.6, "Showing
    /// the user something"). Once the user has moved to another window the offer ends, because going
    /// back would take them away from it.
    pub go_back: Option<CallId>,
    /// The last request, while "save that as a test" can save it, so the strip offers "Save a
    /// test" for it (section 1, E15). The offer ends once it is saved.
    pub save_test: Option<TurnId>,
    /// Why what is said without the name is not judged now, so that the name is needed, while
    /// `conversation.unnamed` asks for the judge (section 2.8).
    pub name_needed: Option<JudgeGap>,
    /// The bypass mode while it is on, so the strip shows its bar, which stays when the rest of the
    /// HUD hides (section 2.20).
    pub bypass: Option<HudBypass>,
    /// The last "next page" or "previous page" that was for the HUD (section 2.4). The HUD turns
    /// one page for it, however many states carry it, as at the user's own click. So the core sends
    /// it only for words that it takes for the user's: a click can agree to what the pages say.
    pub turned: Option<HudTurned>,
}

/// Why the judge of unnamed speech is not asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum JudgeGap {
    /// Files of its model are missing.
    FilesMissing,
    /// Its model did not load.
    NotLoaded,
    /// The computer has no memory to spare for its model.
    NoRoom,
    /// It answered too late too often, and gets a minute's rest.
    Late,
}

/// A page that the user turned by voice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HudTurned {
    /// What they said.
    pub turn: TurnId,
    /// Whether that was "next page", and not "previous page".
    pub next: bool,
    /// When they began to say it. The HUD turns only the text that the words were for then, and to
    /// the next page only when they could have read this one by then, so words for one text never
    /// turn another.
    pub said: WallTime,
}

/// The machine chip (section 2.16): the plan's class, what the live re-check let go and why,
/// and battery saver, with the chip's words from Eileen's own templates ("tight memory", "spare
/// paused: Resolve, 6 GB", "battery saver: idle work waits").
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MachineChip {
    /// How much room the PC has.
    pub class: MachineClass,
    /// What the live re-check let go, and why.
    pub paused: Vec<FitPause>,
    /// Battery saver is on, so idle work waits.
    pub battery_saver: bool,
    /// The chip's words; `Personal`, because they can name the biggest process.
    pub line: Personal<String>,
}

/// The bypass mode while it is on (section 2.20): for what, for how long yet, and how many calls it
/// let through.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HudBypass {
    /// Each thing that it is on for.
    pub covers: Vec<HudBypassCover>,
    /// How many calls it let through that would have asked or been refused, since it was last off
    /// for everything.
    pub let_through: u32,
}

/// One thing that the bypass mode is on for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HudBypassCover {
    /// What, as it is said after "for": a task's name, "everything on this computer", or the name of
    /// another computer or of an outside agent.
    pub what: String,
    /// Seconds left, or `None` when it lasts until the user turns it off. It is no time of day,
    /// because the mode's clock counts sleep and no program can set it. The core sends the state
    /// again as the time runs down.
    pub seconds_left: Option<u32>,
}

/// A call that the bypass mode let through, which without it would have asked or been refused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HudBypassedCall {
    /// When it went through.
    pub at: WallTime,
    /// What it did, as `HudApproval::summary` would have said it.
    pub summary: String,
    /// Its tier: the mode lets even one through that Eileen refuses without asking.
    pub tier: Tier,
    /// Whose call it was: a job's name, or that of an outside agent.
    pub by: String,
}

/// What a HUD click or text box sends. Every variant a click can send has a grammar entry or a
/// hotkey, or still waits for one (`Reach::Gap` in `eileen_hud::access`); spoken first-run choices
/// and consent are recognised by the core from the microphone, never accepted from a HUD line.
/// Unknown fields are refused.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum HudInput {
    /// Mute the microphone. It is what the user asked for, not a flip: a click made to mute can
    /// reach the core after another mute, a spoken one say, and a flip would then open the
    /// microphone.
    Mute,
    /// End the mute the user saw and let the microphone listen again. The core ignores it once
    /// that mute has ended, so it never ends one that came after the user aimed.
    Unmute {
        /// The `MuteMark::epoch` of the mute the HUD showed.
        epoch: u64,
    },
    /// Approve a question.
    Approve(ApprovalId),
    /// Deny a question.
    Deny(ApprovalId),
    /// Cancel a job.
    CancelJob(JobId),
    /// Pause every desktop job.
    PauseDesktopJobs,
    /// Continue desktop jobs.
    ContinueDesktopJobs,
    /// Save a request as a scenario. It names the turn that the strip offered, so a click cannot
    /// save a request that came in after the user aimed. The core ignores a turn that it has saved
    /// already or can no longer save.
    SaveScenario {
        /// The turn.
        turn: TurnId,
    },
    /// Close the panel.
    DismissPanel,
    /// Approve one held line of a draft.
    ApproveSkillLine {
        /// The skill.
        skill: SkillId,
        /// The line.
        line: u32,
    },
    /// Approve a whole draft.
    ApproveDraft {
        /// The skill.
        skill: SkillId,
    },
    /// Answer a confirm panel, a contact sheet, the voice picker or a clarifying question.
    Answer {
        /// The question's id. The panels it answers take their ids from one counter, so an answer
        /// that arrives after another of them opened is not taken for that one.
        id: u64,
        /// The chosen option.
        option: u8,
    },
    /// Accept a route proposal (BUILD.md section 2.5). A server and a link scheme become a Safety
    /// settings change that asks for the user's approval; a link to an app's scripting interface
    /// is stored as an approved fact with no further question, so this click is the approval.
    AcceptRoute {
        /// The proposal.
        proposal: RouteProposalId,
    },
    /// "That was for you", by tap.
    RunHeardLine {
        /// The turn.
        turn: TurnId,
    },
    /// Change a setting, through the normal settings flow.
    SetSetting {
        /// The key.
        key: String,
        /// The value the user chose or typed, which may name a person or a path.
        value: Personal<Value>,
    },
    /// Tick the first run's own-voice consent box, or empty it. Only a tick needs the `physical`
    /// flag: taking consent back is no harder than giving it, also where no click has the flag.
    ConsentOwnVoice {
        /// The value the user asked for, not a flip, so a line sent twice changes nothing more.
        ticked: bool,
    },
    /// A first-run choice.
    FirstRun {
        /// The choice.
        choice: FirstRunChoice,
        /// The own-voice consent box as the user saw it when choosing, false when none showed. It
        /// is consent only when the core's own tick agrees, so a choice that crosses a change of
        /// the box records nobody.
        consent_own_voice: bool,
    },
    /// Admit a queued job.
    StartAnyway(JobId),
    /// Run an error's fix.
    Fix {
        /// The error's id.
        error: u64,
    },
    /// Return the foreground to the window that had it before a `Show`. It names the `Show` that
    /// the strip offered to go back from, so a click cannot take back a later one. The core ignores
    /// it once the window that call brought forward is no longer in front, so sent twice it changes
    /// nothing more.
    Back {
        /// The call.
        show: CallId,
    },
    /// Turn the bypass mode off, for everything that it is on for (section 2.20). Eileen then asks
    /// again as it does without the mode, so this needs no physical click, and sent twice it changes
    /// nothing more.
    EndBypass,
    /// Open the list of what the bypass mode let through, `HudPanel::Bypassed`.
    ShowBypassed,
    /// Which ways the pages of a long text on the HUD turn now, both false while nothing shows in
    /// pages. No click sends it: the HUD does when it changes. While a page turns either way, "next
    /// page" and "previous page" are for the HUD, and Eileen says so when it is the last page or the
    /// first; else they are for the app in front (section 2.4). The core takes both as false when
    /// the HUD starts.
    Pages {
        /// Whether one turns to the page before.
        back: bool,
        /// Whether one turns to the next page.
        next: bool,
    },
    /// An audio clip dropped on the strip: starts voice enrollment.
    DropFile {
        /// The file.
        path: Personal<String>,
    },
}

/// The first run's choices.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FirstRunChoice {
    /// The guided tour.
    Tour,
    /// Skip it.
    Skip,
    /// The surprise path.
    Surprise,
}

pub(crate) fn register(r: &mut Registry) {
    r.add::<HudStateLine>();
    r.add::<HudInputLine>();
    r.add::<HudState>();
    r.add::<HudLayout>();
    r.add::<Corner>();
    r.add::<MicState>();
    r.add::<MuteMark>();
    r.add::<MuteSeen>();
    r.add::<HeardLine>();
    r.add::<HudJob>();
    r.add::<HudApproval>();
    r.add::<HudIntent>();
    r.add::<HudLease>();
    r.add::<HudWatch>();
    r.add::<HudPanel>();
    r.add::<ContactItem>();
    r.add::<SettingsPanel>();
    r.add::<RoutePanel>();
    r.add::<Credit>();
    r.add::<FirstRunView>();
    r.add::<Indicators>();
    r.add::<HudTurned>();
    r.add::<JudgeGap>();
    r.add::<MachineView>();
    r.add::<MachineChip>();
    r.add::<HudBypass>();
    r.add::<HudBypassCover>();
    r.add::<HudBypassedCall>();
    r.add::<HudInput>();
    r.add::<FirstRunChoice>();
}
