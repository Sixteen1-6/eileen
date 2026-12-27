//! Desktop operation results and the schemas recipes use to check references.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::desktop::{
    DesktopDelta, DesktopState, ElementInfo, FieldCategory, Point, Rect, Selection, Selector,
    WindowInfo, WindowRef,
};
use crate::ids::{Personal, Untrusted};
use crate::schema::Registry;
use crate::tools::desktop::{ElementRef, SnapshotId};
use crate::tools::tool_schema;

mod result_windows;

/// What `desktop_state` returns.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct StateOutput {
    /// What the user is looking at, or `None` when nothing has changed since `since_seq`.
    #[serde(serialize_with = "result_windows::snapshot")]
    pub state: Option<DesktopState>,
    /// The number of this state, for `since_seq` in a later call. It lists no changes: when there
    /// are some, `state` has all that is so now.
    #[serde(serialize_with = "result_windows::delta")]
    pub delta: DesktopDelta,
}

/// How to map a pixel in a capture to the virtual screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ImageMapping {
    /// The physical rectangle covered by the image, including its origin.
    pub screen_rect: Rect,
    /// Width of the returned image in pixels.
    pub width: u32,
    /// Height of the returned image in pixels.
    pub height: u32,
}

/// What `desktop_look` records for its one image.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LookOutput {
    /// The mapping stated in the text beside the image.
    pub mapping: ImageMapping,
}

/// What `desktop_windows` returns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WindowsOutput {
    /// Matching top-level windows, front to back.
    #[serde(serialize_with = "result_windows::list")]
    pub windows: Vec<WindowInfo>,
}

/// An element that a later action can name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct IndexedElement {
    /// Its index in the read, which names it together with the read's `snapshot_id`.
    pub index: u32,
    /// The index of the nearest element above it in the same result.
    pub parent: Option<u32>,
    /// The element and the window it belongs to.
    pub info: ElementInfo,
    /// The value read back when available. Password fields never supply a value.
    pub value: Option<Untrusted<String>>,
}

/// What `desktop_tree` returns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TreeOutput {
    /// The read the indexes belong to.
    pub snapshot_id: SnapshotId,
    /// The elements the outline lists, parents before children: with a query the matching ones and
    /// those they are under.
    pub elements: Vec<IndexedElement>,
    /// How many more elements the outline would list for this call.
    pub left_out: u32,
    /// Whether anything is missing: some are left out, or the read itself was cut short.
    pub truncated: bool,
}

/// What `desktop_screenshot` records for its image.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ScreenshotOutput {
    /// The mapping stated in the text beside the image.
    pub mapping: ImageMapping,
    /// Number of element marks drawn on the image.
    pub marks: u32,
}

/// What `desktop_click_element` returns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ClickElementOutput {
    /// What the element is known by, for a step that is recorded. `None` when nothing but its place
    /// tells it from another one.
    pub selector: Option<Selector>,
    /// Whether the invocation changed the foreground window.
    pub foreground_changed: bool,
}

/// What `desktop_set_value` returns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SetValueOutput {
    /// What the element is known by, as in [`ClickElementOutput::selector`].
    pub selector: Option<Selector>,
    /// Whether the read-back matched the requested value.
    pub verified: bool,
}

/// What `desktop_type_text` returns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TypeTextOutput {
    /// What the element that was focused first is known by, as in
    /// [`ClickElementOutput::selector`]. `None` when the call named none.
    pub selector: Option<Selector>,
    /// Characters typed.
    pub chars: u32,
    /// Whether the read-back matched the text.
    pub verified: bool,
}

/// What `desktop_press_keys` returns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PressKeysOutput {
    /// Key events sent before completion or interruption.
    pub events_sent: u32,
}

/// What `desktop_click` returns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ClickOutput {
    /// Complete button presses and releases delivered to the target.
    pub clicks: u8,
}

/// What `desktop_scroll` returns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ScrollOutput {
    /// Horizontal wheel delta sent.
    pub dx: i32,
    /// Vertical wheel delta sent.
    pub dy: i32,
}

/// What `desktop_drag` returns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DragOutput {
    /// The last point reached before completion or interruption.
    pub end: Point,
}

/// What `desktop_window` `focus` returns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WindowFocusOutput {
    /// The window that took the foreground.
    pub window: WindowRef,
    /// The previous foreground window, if any.
    pub previous_foreground: Option<WindowRef>,
}

/// The state before a window action. The restored frame alone cannot identify that state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WindowState {
    /// The window was in its normal frame.
    Normal,
    /// The window was minimized.
    Minimized,
    /// The window was maximized.
    Maximized,
}

/// What `desktop_window` `minimize` returns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WindowMinimizeOutput {
    /// The minimized window.
    pub window: WindowRef,
    /// Its state before the call, so undo leaves an already minimized window alone.
    pub previous_state: WindowState,
    /// Whether restoring it should maximize it again.
    pub was_maximized: bool,
}

/// What `desktop_window` `maximize` returns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WindowMaximizeOutput {
    /// The maximized window.
    pub window: WindowRef,
    /// The frame after maximizing.
    pub rect: Rect,
    /// The state to restore after putting back the previous frame.
    pub previous_state: WindowState,
    /// The frame to restore on undo.
    pub previous_rect: Rect,
}

/// What `desktop_window` `restore` returns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WindowRestoreOutput {
    /// The restored window.
    pub window: WindowRef,
    /// The restored frame.
    pub rect: Rect,
    /// Whether undo should minimize, maximize or leave the window as it is.
    pub previous_state: WindowState,
}

/// What `desktop_window` `move` returns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WindowMoveOutput {
    /// The moved window.
    pub window: WindowRef,
    /// The frame the window actually took.
    pub rect: Rect,
    /// The state to restore after putting back the previous frame.
    pub previous_state: WindowState,
    /// The frame to restore on undo.
    pub previous_rect: Rect,
}

/// What `desktop_window` `snap` returns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WindowSnapOutput {
    /// The snapped window.
    pub window: WindowRef,
    /// The frame the window actually took.
    pub rect: Rect,
    /// The state to restore after putting back the previous frame.
    pub previous_state: WindowState,
    /// The frame to restore on undo.
    pub previous_rect: Rect,
}

/// What `desktop_window` `close` returns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WindowCloseOutput {
    /// The window asked to close.
    pub window: WindowRef,
    /// Whether it closed. An unsaved document may still have a prompt open.
    pub closed: bool,
}

/// What `desktop_window` `show` returns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WindowShowOutput {
    /// The window brought forward.
    pub window: WindowRef,
    /// The foreground window that Back restores, if any.
    pub previous_foreground: Option<WindowRef>,
}

/// One match in the app index.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LaunchCandidate {
    /// The app id, which can be a path inside the user's profile.
    pub id: Personal<String>,
    /// The name the app supplied to the launcher.
    pub name: Untrusted<String>,
    /// How well the app matched, higher first.
    pub score: u16,
}

/// Why nobody can say which window is the main one of an app that was started.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WindowUnknown {
    /// It showed none while the call waited. One can still come, and some apps have none.
    NotInTime,
    /// The system does not let Eileen look, as macOS does not without the user's permission.
    NotReadable,
    /// Nobody found a process of it after that. It may have handed over to another app and ended.
    Ended,
}

/// An app that was started, and whose main window is not known. It is not to be started again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct UnverifiedLaunch {
    /// Its process.
    pub pid: u32,
    /// Why its window is not known.
    pub reason: WindowUnknown,
}

/// What `desktop_launch_app` returns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LaunchAppOutput {
    /// The app that was opened, or that a launch would open. `None` when the name means no single
    /// one, and then nothing was opened.
    #[serde(default)]
    pub app: Option<LaunchCandidate>,
    /// The main window once ready, or `None` for a dry run, an ambiguous match or an app that was
    /// started and is `unverified`.
    pub window: Option<WindowRef>,
    /// True only if this call opened the window. Undo must never close a reused window.
    pub newly_opened: bool,
    /// The foreground to restore after activation, if any.
    pub previous_foreground: Option<WindowRef>,
    /// Ranked choices when resolving a name without launching.
    pub candidates: Vec<LaunchCandidate>,
    /// That the app was started, when its main window is not known.
    #[serde(default)]
    pub unverified: Option<UnverifiedLaunch>,
}

/// What ended a wait.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WaitMatch {
    /// A window is open or in the foreground.
    Window(#[serde(serialize_with = "result_windows::window")] WindowInfo),
    /// An element is in the window.
    Element(IndexedElement),
    /// An element is not in the window.
    ElementGone {
        /// The window.
        hwnd: i64,
        /// Whether it was there earlier in the wait. If not, it may be yet to appear.
        was_there: bool,
    },
    /// The window closed, so there is no live window to return.
    WindowClosed {
        /// The handle that disappeared.
        hwnd: i64,
    },
}

/// What `desktop_wait_for` returns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WaitForOutput {
    /// The match, or `None` if the deadline passed.
    pub matched: Option<WaitMatch>,
    /// Which of the call's conditions it is, counted from 0.
    pub condition: Option<u8>,
    /// The last read of the window whose elements the call named, for `desktop_tree`. A matched
    /// element's index is one of it. `None` when the call named none or no read of it succeeded.
    pub snapshot_id: Option<SnapshotId>,
    /// Whether the window holds more than that read took, so that an element nobody found can be
    /// there.
    pub truncated: bool,
}

/// What `desktop_selection` returns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SelectionOutput {
    /// The text and its source, if anything was selected.
    pub selection: Option<Selection>,
    /// Whether the selection may hold more than this text: what comes after it, a secret that is
    /// covered, or something that is no text, such as a picture or a table. To put a new text in its
    /// place would delete that.
    #[serde(default)]
    pub partial: bool,
}

/// What `desktop_insert_text` returns. Dictation records the length and category only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct InsertTextOutput {
    /// The window that received the insertion, even for a focused target.
    pub window: WindowRef,
    /// The element, when the call named one.
    pub element: Option<ElementRef>,
    /// Characters inserted.
    pub chars: u32,
    /// The kind of field, when known.
    pub category: Option<FieldCategory>,
    /// Whether a read-back confirmed the insertion.
    pub verified: bool,
}

/// What `desktop_volume` `get` returns. The two fields of `eileen_platform::VolumeState`
/// travel together so undo can restore a muted output without losing its volume.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct VolumeGetOutput {
    /// Master volume, 0 to 100.
    #[serde(with = "volume_percent")]
    #[schemars(with = "u8", range(max = volume_percent::MAX))]
    pub percent: u8,
    /// Whether the output is muted.
    pub muted: bool,
}

/// Use the same limit for the schema, the device reading and the journal's undo input.
mod volume_percent {
    use serde::{Deserialize, Deserializer, Serializer};

    pub(super) const MAX: u8 = 100;
    const OUT_OF_RANGE: &str = "volume percent must be between 0 and 100";

    #[expect(clippy::trivially_copy_pass_by_ref, reason = "serde passes the field by reference")]
    pub(super) fn serialize<S: Serializer>(value: &u8, serializer: S) -> Result<S::Ok, S::Error> {
        if *value > MAX {
            return Err(serde::ser::Error::custom(OUT_OF_RANGE));
        }
        serializer.serialize_u8(*value)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u8, D::Error> {
        let value = u8::deserialize(deserializer)?;
        if value > MAX {
            return Err(serde::de::Error::custom(OUT_OF_RANGE));
        }
        Ok(value)
    }
}

/// What `desktop_volume` `set` returns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct VolumeSetOutput {
    /// The state read back after setting the volume.
    pub current: VolumeGetOutput,
    /// The state to restore on undo.
    pub previous: VolumeGetOutput,
}

/// What `desktop_volume` `step` returns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct VolumeStepOutput {
    /// The state read back after the step.
    pub current: VolumeGetOutput,
    /// The state to restore even if the step reached 0 or 100.
    pub previous: VolumeGetOutput,
}

/// What `desktop_volume` `mute` returns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct VolumeMuteOutput {
    /// The state read back after muting or unmuting.
    pub current: VolumeGetOutput,
    /// The state to restore on undo.
    pub previous: VolumeGetOutput,
}

/// Self-contained output schemas by tool name and op tag, as used by `OpSpec`.
/// The empty tag names the sole operation of a tool without an action selector.
#[must_use]
pub fn output_schemas() -> BTreeMap<&'static str, BTreeMap<&'static str, Value>> {
    fn single<T: JsonSchema>() -> BTreeMap<&'static str, Value> {
        BTreeMap::from([("", tool_schema::<T>())])
    }

    BTreeMap::from([
        ("desktop_state", single::<StateOutput>()),
        ("desktop_look", single::<LookOutput>()),
        ("desktop_windows", single::<WindowsOutput>()),
        ("desktop_tree", single::<TreeOutput>()),
        ("desktop_screenshot", single::<ScreenshotOutput>()),
        ("desktop_click_element", single::<ClickElementOutput>()),
        ("desktop_set_value", single::<SetValueOutput>()),
        ("desktop_type_text", single::<TypeTextOutput>()),
        ("desktop_press_keys", single::<PressKeysOutput>()),
        ("desktop_click", single::<ClickOutput>()),
        ("desktop_scroll", single::<ScrollOutput>()),
        ("desktop_drag", single::<DragOutput>()),
        (
            "desktop_window",
            BTreeMap::from([
                ("focus", tool_schema::<WindowFocusOutput>()),
                ("minimize", tool_schema::<WindowMinimizeOutput>()),
                ("maximize", tool_schema::<WindowMaximizeOutput>()),
                ("restore", tool_schema::<WindowRestoreOutput>()),
                ("move", tool_schema::<WindowMoveOutput>()),
                ("snap", tool_schema::<WindowSnapOutput>()),
                ("close", tool_schema::<WindowCloseOutput>()),
                ("show", tool_schema::<WindowShowOutput>()),
            ]),
        ),
        ("desktop_launch_app", single::<LaunchAppOutput>()),
        ("desktop_wait_for", single::<WaitForOutput>()),
        ("desktop_selection", single::<SelectionOutput>()),
        ("desktop_insert_text", single::<InsertTextOutput>()),
        (
            "desktop_volume",
            BTreeMap::from([
                ("set", tool_schema::<VolumeSetOutput>()),
                ("step", tool_schema::<VolumeStepOutput>()),
                ("mute", tool_schema::<VolumeMuteOutput>()),
                ("get", tool_schema::<VolumeGetOutput>()),
            ]),
        ),
    ])
}

pub(super) fn register(r: &mut Registry) {
    r.add::<StateOutput>();
    r.add::<LookOutput>();
    r.add::<ImageMapping>();
    r.add::<WindowsOutput>();
    r.add::<TreeOutput>();
    r.add::<IndexedElement>();
    r.add::<ScreenshotOutput>();
    r.add::<ClickElementOutput>();
    r.add::<SetValueOutput>();
    r.add::<TypeTextOutput>();
    r.add::<PressKeysOutput>();
    r.add::<ClickOutput>();
    r.add::<ScrollOutput>();
    r.add::<DragOutput>();
    r.add::<WindowState>();
    r.add::<WindowFocusOutput>();
    r.add::<WindowMinimizeOutput>();
    r.add::<WindowMaximizeOutput>();
    r.add::<WindowRestoreOutput>();
    r.add::<WindowMoveOutput>();
    r.add::<WindowSnapOutput>();
    r.add::<WindowCloseOutput>();
    r.add::<WindowShowOutput>();
    r.add::<LaunchAppOutput>();
    r.add::<LaunchCandidate>();
    r.add::<UnverifiedLaunch>();
    r.add::<WindowUnknown>();
    r.add::<WaitForOutput>();
    r.add::<WaitMatch>();
    r.add::<SelectionOutput>();
    r.add::<InsertTextOutput>();
    r.add::<VolumeGetOutput>();
    r.add::<VolumeSetOutput>();
    r.add::<VolumeStepOutput>();
    r.add::<VolumeMuteOutput>();
}
