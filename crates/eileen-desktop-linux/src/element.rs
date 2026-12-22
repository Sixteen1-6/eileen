//! An element as `Grounding` gives it ([`ElementInfo`]), and the search for the focused one.
//!
//! An element's control type is its role's name in at-spi2-core 2.52's own table
//! (`atspi_role_get_name`, roles 0 to 129), never the name an app gives its role. Its box is
//! window-relative, the one kind of coordinate Wayland gives a meaning to (docs/LINUX.md section
//! 3), and its patterns are the short names of the AT-SPI2 interfaces it implements.

use std::time::Duration;

use eileen_contracts::desktop::{ElementInfo, Rect, WindowRef};
use eileen_dbus_linux::DbusError;
use eileen_platform::TreeLimits;
use tokio::time::{Instant, timeout_at};

use crate::atspi::{Accessible, Atspi, Interfaces, Role, State};
use crate::toplevel::{toplevels, window_id};

/// What a focus search's errors name, and `Grounding::focused_element`'s.
pub(crate) const FOCUS: &str = "focused element";
/// The longest a focus search reads, or a field is asked, whatever its deadline: a walk within its
/// limits ends long before.
const LONGEST_SEARCH: Duration = Duration::from_secs(3_600);
/// The roles of a text field, which can hide its text without the role of a password field.
const TEXT_FIELDS: [Role; 2] = [Role::TEXT, Role::ENTRY];

/// `atspi_role_get_name` of each role at-spi2-core 2.52 defines, from 0 to 129, in order.
const ROLE_NAMES: &str = "invalid,accelerator label,alert,animation,arrow,calendar,canvas,\
    check box,check menu item,color chooser,column header,combo box,date editor,desktop icon,\
    desktop frame,dial,dialog,directory pane,drawing area,file chooser,filler,focus traversable,\
    font chooser,frame,glass pane,html container,icon,image,internal frame,label,layered pane,list,\
    list item,menu,menu bar,menu item,option pane,page tab,page tab list,panel,password text,\
    popup menu,progress bar,push button,radio button,radio menu item,root pane,row header,\
    scroll bar,scroll pane,separator,slider,spin button,split pane,status bar,table,table cell,\
    table column header,table row header,tearoff menu item,terminal,text,toggle button,tool bar,\
    tool tip,tree,tree table,unknown,viewport,window,extended,header,footer,paragraph,ruler,\
    application,autocomplete,editbar,embedded,entry,chart,caption,document frame,heading,page,\
    section,redundant object,form,link,input method window,table row,tree item,\
    document spreadsheet,document presentation,document text,document web,document email,comment,\
    list box,grouping,image map,notification,info bar,level bar,title bar,block quote,audio,video,\
    definition,article,landmark,log,marquee,math,rating,timer,static,math fraction,math root,\
    subscript,superscript,description list,description term,description value,footnote,\
    content deletion,content insertion,mark,suggestion,push button menu";

/// `role`'s name in at-spi2-core 2.52's table, such as `push button`; `unknown` for a number past
/// the table, where libatspi gives `last defined` for 130, its sentinel, and nothing beyond.
pub(crate) fn role_name(role: Role) -> &'static str {
    let name = usize::try_from(role.0).ok().and_then(|index| ROLE_NAMES.split(',').nth(index));
    name.unwrap_or("unknown")
}

/// `element` as `Grounding` gives it, in `window`: its role's name, its name, its automation id,
/// its box in its window (all zero without `Component`) and its interfaces' short names. Any
/// failure to read the automation id leaves it out: an app that predates `AccessibleId` answers
/// `UnknownProperty` (libdbus) or `InvalidArgs` (`GDBus`), and the id is only a hint. Whether it
/// is a password field is [`is_password`]'s, asked first and until `until`.
pub(crate) async fn element_info(
    atspi: &Atspi,
    element: &Accessible,
    window: WindowRef,
    until: Instant,
) -> Result<ElementInfo, DbusError> {
    let is_password = is_password(atspi, element, until).await;
    let rect = if element.interfaces.contains(Interfaces::COMPONENT) {
        atspi.extents(&element.object).await?
    } else {
        Rect::default()
    };
    Ok(ElementInfo {
        control_type: role_name(element.role).to_owned(),
        name: element.name.clone(),
        automation_id: atspi.accessible_id(&element.object).await.ok().flatten(),
        rect,
        patterns: element.interfaces.short_names().map(str::to_owned).collect(),
        is_password,
        window,
    })
}

/// Whether `element` is a password field: by its role, or, for a text field ([`TEXT_FIELDS`])
/// that serves `Text`, by hiding its text ([`Atspi::hides_its_text`]). No other object is asked,
/// so reading many elements costs those questions for their text fields alone.
///
/// The questions end at `until`, which is the caller's to leave them time by. One that fails, or
/// that `until` cuts off, leaves unknown whether the text is hidden, and the element counts as
/// a password field, since what reads this keeps away from one. An empty field hides nothing, nor
/// does one whose user shows its text, so neither is known without the role.
async fn is_password(atspi: &Atspi, element: &Accessible, until: Instant) -> bool {
    if element.role == Role::PASSWORD_TEXT {
        return true;
    }
    if !TEXT_FIELDS.contains(&element.role) || !element.interfaces.contains(Interfaces::TEXT) {
        return false;
    }
    let hides = timeout_at(until, atspi.hides_its_text(&element.object)).await;
    !matches!(hides, Ok(Ok(false)))
}

/// The focused element of the foreground window, with that window: the first `FOCUSED` object of
/// the window's tree, breadth first, then its first `FOCUSED` child while it has one. The walk
/// that finds it stays within `limits`, starts no read once `until` has passed, and ends there:
/// what comes after the focus in the tree is not read.
///
/// - `None` when no window is active, or when the whole tree was read and nothing in it is
///   focused.
/// - A walk cut short, by its limits, `until` or a failed read, that found nothing focused is
///   [`DbusError::DeadlineExceeded`]: the focus is unknown, not absent. So is a listing that
///   left an app unread, since the front window may be that app's.
pub(crate) async fn focus(
    atspi: &Atspi,
    limits: TreeLimits,
    until: Instant,
) -> Result<Option<(Accessible, WindowRef)>, DbusError> {
    let found = toplevels(atspi).await?;
    let Some(front) = found.front(FOCUS)? else { return Ok(None) };
    let window = WindowRef { hwnd: window_id(&front.window.object), pid: front.pid };
    let focused = |object: &Accessible| object.states.contains(State::FOCUSED);
    let (walk, found) = atspi.walk_to(&front.window.object, limits, until, focused).await?;
    match found.and_then(|found| walk.nodes.into_iter().nth(found)) {
        Some(node) => Ok(Some((node.accessible, window))),
        None if walk.truncated => Err(DbusError::DeadlineExceeded { call: FOCUS }),
        None => Ok(None),
    }
}

/// How long a focus search within a call's `budget` reads: four fifths of it, which leaves the
/// rest for the read under way when the walk ends, at most one call timeout, and what is asked of
/// the element it found; at most [`LONGEST_SEARCH`].
pub(crate) fn search_budget(budget: Duration) -> Duration {
    (budget.saturating_mul(4) / 5).min(LONGEST_SEARCH)
}

/// How long an element found with `left` of its call's budget is asked whether it hides its text:
/// half of it, so an app that answers at once is heard however long the search took, and one that
/// does not leaves the other half for the element's other reads; at most [`LONGEST_SEARCH`].
pub(crate) fn question_budget(left: Duration) -> Duration {
    (left / 2).min(LONGEST_SEARCH)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{
        LONGEST_SEARCH, ROLE_NAMES, Role, TEXT_FIELDS, question_budget, role_name, search_budget,
    };

    #[test]
    fn a_focus_search_reads_for_four_fifths_of_its_deadline() {
        let millis = Duration::from_millis;
        assert_eq!(search_budget(millis(5_500)), millis(4_400), "the default deadline's");
        assert_eq!(search_budget(millis(100)), millis(80), "a short one's");
        assert_eq!(search_budget(Duration::MAX), LONGEST_SEARCH, "never past the longest");
    }

    #[test]
    fn a_field_is_asked_for_half_of_what_is_left() {
        let millis = Duration::from_millis;
        assert_eq!(
            question_budget(millis(1_100)),
            millis(550),
            "the default deadline's last fifth"
        );
        assert_eq!(question_budget(Duration::ZERO), Duration::ZERO, "none left");
        assert_eq!(question_budget(Duration::MAX), LONGEST_SEARCH, "never past the longest");
    }

    #[test]
    fn control_types_are_at_spi_role_names() {
        assert_eq!(ROLE_NAMES.split(',').count(), 130, "roles 0 to 129");
        assert_eq!(role_name(Role(40)), "password text", "ATSPI_ROLE_PASSWORD_TEXT");
        assert_eq!(TEXT_FIELDS.map(role_name), ["text", "entry"], "a text field's roles");
        assert_eq!(role_name(Role(23)), "frame", "ATSPI_ROLE_FRAME");
        assert_eq!(role_name(Role(0)), "invalid", "the first");
        assert_eq!(role_name(Role(129)), "push button menu", "the last");
        assert_eq!(role_name(Role(130)), "unknown", "ATSPI_ROLE_LAST_DEFINED is no role");
        assert_eq!(role_name(Role(200)), "unknown", "past the table");
    }
}
