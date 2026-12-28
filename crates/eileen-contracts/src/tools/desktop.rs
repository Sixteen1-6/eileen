//! The desktop toolset's arguments and operation results. The brain toolset owns the
//! arguments of `desktop_state` and `desktop_look`. Coordinates are physical virtual-screen
//! pixels. Window handles travel as `i64` because `HWND` is not `Send`.
//!
//! Recipes read these results from [`ToolResult::output`](crate::core_io::ToolResult::output).
//! Verification hints travel separately. UI Automation text enters through
//! [`sanitize`](crate::desktop::sanitize). Capture results describe the image mapping here.
//! The model receives just text and image content (BUILD.md section 2.6).
//! Result serialization clears private windows' hosts, which the cache keeps for the URL rule.
//! The caps on typed text, waits and conditions are bounds in the input schemas, so a caller
//! learns them before a call. Deserializing does not check a schema bound: the handler that
//! serves a tool must refuse a call past one (`eileen_desktop::wait` does for `desktop_wait_for`).
//!
//! Provisional: WP5 pins this module (BUILD.md section 3.3).

use std::collections::BTreeMap;
use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{ToolInput, input};
use crate::desktop::{FieldCategory, Point, Rect, Selector};
use crate::schema::Registry;

mod outputs;

pub use outputs::{
    ClickElementOutput, ClickOutput, DragOutput, ImageMapping, IndexedElement, InsertTextOutput,
    LaunchAppOutput, LaunchCandidate, LookOutput, PressKeysOutput, ScreenshotOutput, ScrollOutput,
    SelectionOutput, SetValueOutput, StateOutput, TreeOutput, TypeTextOutput, UnverifiedLaunch,
    VolumeGetOutput, VolumeMuteOutput, VolumeSetOutput, VolumeStepOutput, WaitForOutput, WaitMatch,
    WindowCloseOutput, WindowFocusOutput, WindowMaximizeOutput, WindowMinimizeOutput,
    WindowMoveOutput, WindowRestoreOutput, WindowShowOutput, WindowSnapOutput, WindowState,
    WindowUnknown, WindowsOutput, output_schemas,
};

const MODULE: &str = "tools/desktop";

/// The most characters `desktop_type_text` types and `desktop_insert_text` inserts in one call,
/// counted as the schema's `maxLength` counts them, in Unicode scalar values.
pub const TEXT_MAX_CHARS: usize = 2_000;
/// The longest `desktop_launch_app` waits for the main window, in ms.
pub const LAUNCH_WAIT_MAX_MS: u32 = 60_000;
/// The most conditions one `desktop_wait_for` has; it has at least one.
pub const WAIT_FOR_MAX_CONDITIONS: usize = 4;
/// The longest one `desktop_wait_for` waits, in ms.
pub const WAIT_FOR_MAX_MS: u32 = 30_000;

/// `desktop_windows`. Tier 0.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DesktopWindows {
    /// Include minimized windows.
    #[serde(default)]
    pub include_minimized: bool,
}

/// `desktop_tree`: an outline of a window's UI Automation tree, or with `snapshot_id` more of one
/// that was read before. An element without a name that does nothing is not listed, but a `query`
/// for its control type finds it. Tier 0.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DesktopTree {
    /// The window.
    pub hwnd: i64,
    /// Only elements whose name, automation id or control type holds this text.
    pub query: Option<String>,
    /// How many levels below the window or `subtree`, 12 by default.
    pub max_depth: Option<u8>,
    /// How many elements, 250 by default.
    pub max_elements: Option<u16>,
    /// Answer from this earlier read of the window, not from a new one.
    pub snapshot_id: Option<SnapshotId>,
    /// Only the element with this index in the snapshot, and what is under it.
    pub subtree: Option<u32>,
    /// Which part of a long answer from the snapshot, 1 by default.
    pub page: Option<u16>,
}

/// One read of a window, which element indexes belong to. Only the session it was given to can use
/// it, until its job ends or it has read four more windows.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(transparent)]
pub struct SnapshotId(pub u32);

impl fmt::Display for SnapshotId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// An element that `desktop_tree` or `desktop_wait_for` listed. An index means nothing without the
/// read it is from: in the next one it can be another element's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct ElementRef {
    /// The `snapshot_id` of that answer.
    pub snapshot_id: SnapshotId,
    /// The element's index in it.
    pub index: u32,
}

/// `desktop_screenshot`. Tier 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DesktopScreenshot {
    /// What to capture.
    pub target: ShotTarget,
    /// Draw numbered marks on the elements.
    #[serde(default)]
    pub marks: bool,
    /// The longest edge, pixels.
    pub max_edge_px: Option<u32>,
}

/// What a screenshot captures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ShotTarget {
    /// Every monitor.
    Screen,
    /// One monitor.
    Monitor {
        /// Its ordinal.
        ordinal: u8,
    },
    /// One window.
    Window {
        /// The window.
        hwnd: i64,
    },
    /// A region.
    Region {
        /// The region.
        rect: Rect,
    },
}

/// `desktop_click_element`: invoke an element through UI Automation. Tier 1, or 2 for
/// send-like names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DesktopClickElement {
    /// The window.
    pub hwnd: i64,
    /// The element, which only a replay may leave out. When it no longer reads as it did, the call
    /// is refused.
    pub element: Option<ElementRef>,
    /// The element as a recorded step knows it, in place of `element`. Only a replay may give one.
    pub selector: Option<Selector>,
}

/// `desktop_set_value`. Tier 1; refuses password fields.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DesktopSetValue {
    /// The window.
    pub hwnd: i64,
    /// The element, which only a replay may leave out. When it no longer reads as it did, the call
    /// is refused.
    pub element: Option<ElementRef>,
    /// The element as a recorded step knows it, in place of `element`. Only a replay may give one.
    pub selector: Option<Selector>,
    /// The value.
    pub value: String,
}

/// `desktop_type_text`. Tier 1 (2 in terminals and unknown targets); takes the foreground.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DesktopTypeText {
    /// The window.
    pub hwnd: i64,
    /// The element to focus first. When it no longer reads as it did, the call is refused.
    pub element: Option<ElementRef>,
    /// The same as a recorded step knows it, in place of `element`. Only a replay may give one.
    pub selector: Option<Selector>,
    /// The text, at most 2,000 characters.
    #[schemars(length(max = TEXT_MAX_CHARS))]
    pub text: String,
}

/// `desktop_press_keys`, for example `ctrl+s`. Tier 1, by arguments (Enter in mail or chat 2,
/// blocked combinations 3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DesktopPressKeys {
    /// The window.
    pub hwnd: i64,
    /// The keys.
    pub keys: String,
}

/// `desktop_click`. Tier 1, by arguments; takes the foreground.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DesktopClick {
    /// The window.
    pub hwnd: i64,
    /// Horizontal position.
    pub x: i32,
    /// Vertical position.
    pub y: i32,
    /// The button.
    pub button: MouseButton,
    /// How many clicks.
    pub count: u8,
}

/// A mouse button.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MouseButton {
    /// The left button.
    #[default]
    Left,
    /// The right button.
    Right,
    /// The middle button.
    Middle,
}

/// `desktop_scroll`. Tier 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DesktopScroll {
    /// The window.
    pub hwnd: i64,
    /// Horizontal position.
    pub x: i32,
    /// Vertical position.
    pub y: i32,
    /// Horizontal amount.
    pub dx: i32,
    /// Vertical amount.
    pub dy: i32,
}

/// `desktop_drag`. Tier 1; takes the foreground.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DesktopDrag {
    /// The window.
    pub hwnd: i64,
    /// Where it starts.
    pub from: Point,
    /// Where it ends.
    pub to: Point,
    /// The button.
    pub button: MouseButton,
}

/// `desktop_window`. Tier 1; `Close` is tier 1 when the app reports nothing unsaved, else 2.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DesktopWindow {
    /// The window.
    pub hwnd: i64,
    /// What to do.
    pub action: WindowAction,
}

/// What `desktop_window` does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WindowAction {
    /// Bring it to the front.
    Focus,
    /// Minimize it.
    Minimize,
    /// Maximize it.
    Maximize,
    /// Restore it.
    Restore,
    /// Move and size it.
    Move {
        /// Its new frame.
        rect: Rect,
    },
    /// Snap it to part of a monitor.
    Snap {
        /// The monitor's ordinal; the window's own when left out.
        monitor: Option<u8>,
        /// The zone.
        zone: SnapZone,
        /// How much of the monitor, percent.
        fraction_pct: Option<u8>,
    },
    /// Close it.
    Close,
    /// Bring it forward because the user should look.
    Show {
        /// Why.
        reason: ShowReason,
    },
}

/// Where a window snaps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SnapZone {
    /// The left part.
    Left,
    /// The right part.
    Right,
    /// The top part.
    Top,
    /// The bottom part.
    Bottom,
    /// The top-left quarter.
    TopLeft,
    /// The top-right quarter.
    TopRight,
    /// The bottom-left quarter.
    BottomLeft,
    /// The bottom-right quarter.
    BottomRight,
    /// Centred.
    Center,
}

/// Why a window is brought forward.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ShowReason {
    /// The user must approve something in it.
    Approval,
    /// It shows a job's result.
    Result,
    /// It asks the user something only the app can ask.
    Question,
}

/// `desktop_launch_app`. Tier 1; an ambiguous name returns candidates.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DesktopLaunchApp {
    /// The app, as the user said it, or the id of a candidate.
    pub name: String,
    /// Only resolve the name.
    #[serde(default)]
    pub dry_run: bool,
    /// Wait for its main window, ms, 60,000 at most. 10,000 when not given.
    // One schema serves the desktop and act toolsets. BUILD.md section 2.3 gives the brain a
    // shorter wait, 10 s, which its path is to clamp, so a turn cannot hang on a slow app.
    #[schemars(range(max = LAUNCH_WAIT_MAX_MS))]
    pub wait_main_window_ms: Option<u32>,
}

/// `desktop_wait_for`: until the first of its conditions holds, at most 30,000 ms. Tier 0.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DesktopWaitFor {
    /// What to wait for: 1 to 4 conditions. The first that holds ends the wait, so name what may
    /// go wrong too, such as the window of an error. Those about elements name one window.
    #[schemars(length(min = 1, max = WAIT_FOR_MAX_CONDITIONS))]
    pub conditions: Vec<WaitCondition>,
    /// How long, ms, 30,000 at most.
    #[schemars(range(max = WAIT_FOR_MAX_MS))]
    pub timeout_ms: u32,
}

/// What `desktop_wait_for` waits for. One that holds already ends the wait at once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WaitCondition {
    /// A window of this process is open.
    WindowOpen {
        /// The process name.
        process: String,
        /// Text its title contains.
        #[schemars(extend("x-eileen-match" = true))]
        title_contains: Option<String>,
    },
    /// A window has closed.
    WindowClosed {
        /// The window.
        hwnd: i64,
    },
    /// An element is in a window.
    Element(ElementQuery),
    /// An element is not in a window, or not any more.
    ElementGone(ElementQuery),
    /// A window is the foreground window.
    Foreground {
        /// The window.
        hwnd: i64,
    },
}

/// An element of a window by `query`, by `selector`, or by both when both are given.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ElementQuery {
    /// The window.
    pub hwnd: i64,
    /// Text that its name, automation id or control type holds.
    #[schemars(extend("x-eileen-match" = true))]
    pub query: Option<String>,
    /// The element as a step recorded it.
    pub selector: Option<Selector>,
}

/// `desktop_selection`. Tier 0.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DesktopSelection {
    /// The window; the foreground one when left out.
    pub hwnd: Option<i64>,
    /// Fall back to the clipboard.
    #[serde(default)]
    pub allow_clipboard: bool,
}

/// `desktop_insert_text`: the insertion ladder. Tier 1.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DesktopInsertText {
    /// The text, at most 2,000 characters.
    #[schemars(length(max = TEXT_MAX_CHARS))]
    pub text: String,
    /// Where it goes.
    pub target: InsertTarget,
    /// What kind of field it is.
    pub category: Option<FieldCategory>,
}

/// Where inserted text goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum InsertTarget {
    /// The focused element.
    Focused,
    /// An element of a window.
    Element {
        /// The window.
        hwnd: i64,
        /// The element. When it no longer reads as it did, the call is refused.
        element: ElementRef,
    },
    /// A window's focused element.
    Window {
        /// The window.
        hwnd: i64,
    },
}

/// `desktop_volume`, served through the `SystemVolume` platform trait. Tier 1 (`Get` 0); the
/// inverse is journaled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DesktopVolume {
    /// What to do.
    pub action: VolumeAction,
}

/// What `desktop_volume` does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum VolumeAction {
    /// Set the volume.
    Set {
        /// Percent.
        pct: u8,
    },
    /// Change the volume.
    Step {
        /// Percentage points, up or down.
        delta_pct: i8,
    },
    /// Mute or unmute.
    Mute(bool),
    /// Read the volume.
    Get,
}

pub(super) fn inputs(out: &mut BTreeMap<&'static str, ToolInput>) {
    input::<DesktopWindows>(out, MODULE, "desktop_windows");
    input::<DesktopTree>(out, MODULE, "desktop_tree");
    input::<DesktopScreenshot>(out, MODULE, "desktop_screenshot");
    input::<DesktopClickElement>(out, MODULE, "desktop_click_element");
    input::<DesktopSetValue>(out, MODULE, "desktop_set_value");
    input::<DesktopTypeText>(out, MODULE, "desktop_type_text");
    input::<DesktopPressKeys>(out, MODULE, "desktop_press_keys");
    input::<DesktopClick>(out, MODULE, "desktop_click");
    input::<DesktopScroll>(out, MODULE, "desktop_scroll");
    input::<DesktopDrag>(out, MODULE, "desktop_drag");
    input::<DesktopWindow>(out, MODULE, "desktop_window");
    input::<DesktopLaunchApp>(out, MODULE, "desktop_launch_app");
    input::<DesktopWaitFor>(out, MODULE, "desktop_wait_for");
    input::<DesktopSelection>(out, MODULE, "desktop_selection");
    input::<DesktopInsertText>(out, MODULE, "desktop_insert_text");
    input::<DesktopVolume>(out, MODULE, "desktop_volume");
}

pub(crate) fn register(r: &mut Registry) {
    r.add::<DesktopWindows>();
    r.add::<DesktopTree>();
    r.add::<SnapshotId>();
    r.add::<ElementRef>();
    r.add::<DesktopScreenshot>();
    r.add::<ShotTarget>();
    r.add::<DesktopClickElement>();
    r.add::<DesktopSetValue>();
    r.add::<DesktopTypeText>();
    r.add::<DesktopPressKeys>();
    r.add::<DesktopClick>();
    r.add::<MouseButton>();
    r.add::<DesktopScroll>();
    r.add::<DesktopDrag>();
    r.add::<DesktopWindow>();
    r.add::<WindowAction>();
    r.add::<SnapZone>();
    r.add::<ShowReason>();
    r.add::<DesktopLaunchApp>();
    r.add::<DesktopWaitFor>();
    r.add::<WaitCondition>();
    r.add::<ElementQuery>();
    r.add::<DesktopSelection>();
    r.add::<DesktopInsertText>();
    r.add::<InsertTarget>();
    r.add::<DesktopVolume>();
    r.add::<VolumeAction>();
    outputs::register(r);
}
