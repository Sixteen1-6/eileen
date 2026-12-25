//! `apps_resolve`: the ops on Resolve, and what they give (BUILD.md section 2.7).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::FrameBox;
use crate::desktop::Rect;
use crate::schema::Registry;

/// `apps_resolve`: the Resolve adapter.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AppsResolve {
    /// The op.
    pub op: ResolveOp,
}

/// The Resolve ops. Each one about a clip takes the id that `CurrentItem` reads: the playhead may
/// be on another clip by the time that it runs, and surely is when an edit is undone.
///
/// A time is in seconds of the timeline's timecode, from its start: 930 is where Resolve shows
/// 15:30. When the timeline starts less than ten minutes before a whole hour that it reaches, times
/// count from that hour, and those in the leader before it are negative. One that is not on the
/// timeline is refused.
///
/// Tier 0: `Hello` to `IsRendering`. Tier 1: `OpenPage` to `AddVersion`, and `MarkerAdd`. The
/// others go by their arguments, and by what the same job has read or done before:
///
/// - `LoadVersion`: 1 when it has read with `Versions` which one is current, else 2.
/// - `LoadFusionComp`: 2, since Resolve cannot say which one was in use before.
/// - `DeleteFusionComp`: 1 for one that it imported, else 2, and only names starting `eileen-`.
/// - `LoadProject`: 1 when it has read with `ProjectsRecent` that none of the user's is open, else
///   2.
/// - `RenderStart`: 1, and 2 with `overwrite`.
/// - `ImportFusionComp`: 1 when it has read with `FusionComps` that the clip has one composition
///   at most, and has imported none since; else 2. Preview first.
/// - `ApplyDrx`: 1 when it added the version to that clip, else 2. Preview first.
///
/// The `act` toolset exposes only the tier-0 ops and `OpenPage`, `Goto`, `GotoTimecode`,
/// `SetTimeline`, `LoadProject`, `RenderStart` and `MarkerAdd`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ResolveOp {
    /// Check the bridge and Resolve's version.
    Hello,
    /// The current timeline and playhead.
    TimelineInfo,
    /// The projects that can be opened. Resolve does not say which of them are recent.
    ProjectsRecent,
    /// The project's timelines.
    Timelines,
    /// The clip under the playhead.
    CurrentItem,
    /// A clip's versions.
    Versions {
        /// The clip's id.
        item: String,
    },
    /// A clip's Fusion compositions.
    FusionComps {
        /// The clip's id.
        item: String,
    },
    /// The timeline's markers.
    Markers,
    /// How far a render is.
    RenderStatus {
        /// The render job, or none for the one that Resolve is at.
        render_job: Option<String>,
    },
    /// Whether a render runs.
    IsRendering,
    /// Open a page.
    OpenPage {
        /// The page.
        page: ResolvePage,
    },
    /// Move the playhead to a time.
    Goto {
        /// The time, such as 930 for "15:30".
        offset_s: f64,
        /// Whether it is said as Resolve's window shows it, such as "1:15:30". One of an hour or
        /// more is then the timecode itself, when the timeline has it: 01:15:30:00, also on two
        /// hours that start at one hour. "An hour in" counts from the start, and so does a time
        /// that another op gave.
        as_shown: bool,
    },
    /// Move the playhead to a whole timecode, as Resolve shows it.
    GotoTimecode {
        /// The timecode. One that is not on the timeline is taken for a time from the start.
        tc: String,
    },
    /// Switch timeline.
    SetTimeline {
        /// The timeline.
        name: String,
    },
    /// Export a frame into the job's temp folder. The playhead goes back to where it was.
    ExportStill {
        /// The time, or none for the frame under the playhead. For one that the user said, `Goto`
        /// comes first and gives it.
        offset_s: Option<f64>,
    },
    /// Export frames over a range. The playhead goes back to where it was.
    ExportStills {
        /// The time to begin at.
        from_offset_s: f64,
        /// The time to end at. The frame there is the first that is left out.
        to_offset_s: f64,
        /// Every n-th frame.
        every_n_frames: Option<u16>,
    },
    /// Add a version to a clip and make it current.
    AddVersion {
        /// The clip's id.
        item: String,
        /// Its name, or none for `eileen-<job>`, with a number after it when the clip has that.
        name: Option<String>,
    },
    /// Load one of a clip's versions.
    LoadVersion {
        /// The clip's id.
        item: String,
        /// The version.
        name: String,
    },
    /// Load one of a clip's Fusion compositions.
    LoadFusionComp {
        /// The clip's id.
        item: String,
        /// The composition.
        name: String,
    },
    /// Delete a Fusion composition Eileen made.
    DeleteFusionComp {
        /// The clip's id.
        item: String,
        /// The composition, `eileen-...`.
        name: String,
    },
    /// Add a marker.
    MarkerAdd {
        /// The time that it marks.
        offset_s: f64,
        /// Whether it is said as Resolve's window shows it, as in `Goto`.
        as_shown: bool,
        /// Its name.
        name: String,
        /// Its colour, as Resolve names it.
        color: String,
    },
    /// Open a project.
    LoadProject {
        /// The project.
        name: String,
    },
    /// Start a render.
    RenderStart {
        /// The render preset.
        preset: String,
        /// The output file name.
        file_name: String,
        /// Replace a file of that name. Without it nothing is rendered when there is one.
        #[serde(default)]
        overwrite: bool,
    },
    /// Import a Fusion template over tracked boxes.
    ImportFusionComp {
        /// The clip's id.
        item: String,
        /// The template.
        template: FusionTemplate,
        /// The boxes, per frame.
        boxes: Vec<FrameBox>,
        /// How strong.
        amount: Choice,
    },
    /// Apply a grade from a DRX template. It takes the place of the whole grade in its version, so
    /// it is only for a clip that the user has said has no color look of its own. Undoing the
    /// `AddVersion` before it takes both back.
    ApplyDrx {
        /// The clip's id.
        item: String,
        /// The version: one that `AddVersion` added under a name starting `eileen-`, and that is
        /// still current.
        version: String,
        /// The template.
        template: DrxTemplate,
        /// A window to limit it to.
        window: Option<Rect>,
        /// Apply to every layer.
        all_layers: bool,
    },
}

/// A Resolve page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ResolvePage {
    /// Media.
    Media,
    /// Cut.
    Cut,
    /// Edit.
    Edit,
    /// Fusion.
    Fusion,
    /// Color.
    Color,
    /// Fairlight.
    Fairlight,
    /// Deliver.
    Deliver,
}

/// Eileen's Fusion templates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FusionTemplate {
    /// Sharpen inside the boxes.
    Sharpen,
    /// Blur inside the boxes.
    Blur,
}

/// Eileen's DRX grade templates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DrxTemplate {
    /// Sharpen.
    Sharpen,
    /// Soften.
    Soften,
}

/// How strong an effect is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Choice {
    /// A little.
    Subtle,
    /// Clearly.
    Medium,
    /// A lot.
    Strong,
}

/// What `hello` returns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HelloOutput {
    /// Resolve's version.
    pub version: String,
}

/// What `projects_recent` returns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProjectsOutput {
    /// The projects that can be opened.
    pub projects: Vec<String>,
    /// The one of the user's that is open. None while only the empty one is, which Resolve keeps
    /// behind its Project Manager.
    pub open: Option<String>,
}

/// What `load_project` returns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LoadProjectOutput {
    /// The project that is open now.
    pub open: String,
}

/// What `open_page` returns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct OpenPageOutput {
    /// The page that is open now.
    pub page: ResolvePage,
}

/// What `goto`, `goto_timecode` and `marker_add` return.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PlaceOutput {
    /// The timecode of the place.
    pub target_tc: String,
    /// Its frame.
    pub target_frame: u64,
    /// Its time, which other ops take.
    pub offset_s: f64,
    /// The other place that the user may have meant, when the timeline has both.
    pub other_tc: Option<String>,
}

/// What `timeline_info` returns.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TimelineInfoOutput {
    /// The timeline.
    pub timeline: String,
    /// Its start timecode.
    pub start_tc: String,
    /// The time of its first frame: 0, or less when it has a leader.
    pub start_offset_s: f64,
    /// The time of its end. The frame there is the first after the last clip.
    pub end_offset_s: f64,
    /// Frames per second.
    pub fps: f64,
    /// Whether it uses drop-frame timecode.
    pub drop_frame: bool,
    /// The open page, if it is one that Eileen knows.
    pub page: Option<ResolvePage>,
    /// The playhead's frame. The Media and Fusion pages show no playhead.
    pub playhead_frame: Option<u64>,
    /// The playhead's timecode.
    pub playhead_tc: Option<String>,
}

/// What `export_still` returns, and one entry of `export_stills`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ExportStillOutput {
    /// The file, in the job's temp folder.
    pub path: String,
    /// The timecode of its frame.
    pub tc: String,
    /// The time of its frame.
    pub offset_s: f64,
    /// The frame.
    pub frame: u64,
}

/// What `export_stills` returns.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ExportStillsOutput {
    /// The stills.
    pub stills: Vec<ExportStillOutput>,
}

/// What `current_item` returns.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CurrentItemOutput {
    /// The clip's id, which every op about it takes.
    pub item: String,
    /// Its name.
    pub name: String,
    /// The time of its start.
    pub start_offset_s: f64,
    /// The time of its end. The frame there is the first after the clip.
    pub end_offset_s: f64,
}

/// What `import_fusion_comp` returns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ImportFusionCompOutput {
    /// The clip's id.
    pub item: String,
    /// The new composition.
    pub name: String,
    /// The compositions that the clip had before. The undo puts one of them back in use only when
    /// there was just one, since Resolve cannot say which of several is.
    pub before: Vec<String>,
}

/// What `timelines`, `versions`, `fusion_comps` and `delete_fusion_comp` return, the last with
/// those that are left.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NamesOutput {
    /// The names.
    pub names: Vec<String>,
    /// The current one, unless that is a remote version, or one of several compositions, of which
    /// Resolve cannot say which is in use.
    pub current: Option<String>,
}

/// What `add_version` returns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AddVersionOutput {
    /// The clip's id.
    pub item: String,
    /// The new version.
    pub name: String,
    /// The version that was current before, which the undo loads.
    pub previous: String,
}

/// What `load_version` returns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LoadVersionOutput {
    /// The clip's id.
    pub item: String,
    /// The version that is current now.
    pub name: String,
    /// The one that was current before, which the undo loads. None when that was a remote one.
    pub previous: Option<String>,
}

/// What `apply_drx` returns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ApplyDrxOutput {
    /// Whether the grade was applied.
    pub applied: bool,
}

/// What `render_start` returns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RenderStartOutput {
    /// The render job.
    pub render_job: String,
}

pub(super) fn register(r: &mut Registry) {
    r.add::<AppsResolve>();
    r.add::<ResolveOp>();
    r.add::<ResolvePage>();
    r.add::<FusionTemplate>();
    r.add::<DrxTemplate>();
    r.add::<Choice>();
    r.add::<HelloOutput>();
    r.add::<ProjectsOutput>();
    r.add::<LoadProjectOutput>();
    r.add::<OpenPageOutput>();
    r.add::<PlaceOutput>();
    r.add::<TimelineInfoOutput>();
    r.add::<ExportStillOutput>();
    r.add::<ExportStillsOutput>();
    r.add::<CurrentItemOutput>();
    r.add::<ImportFusionCompOutput>();
    r.add::<NamesOutput>();
    r.add::<AddVersionOutput>();
    r.add::<LoadVersionOutput>();
    r.add::<ApplyDrxOutput>();
    r.add::<RenderStartOutput>();
}
