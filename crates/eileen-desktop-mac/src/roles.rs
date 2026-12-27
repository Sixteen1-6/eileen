//! What an element is, in the words of UI Automation, which `eileen-desktop`'s rules go by on every
//! system.
//!
//! macOS gives an element a role, and often a subrole that says more. Each pair stands for the control
//! type that toolkits and browsers give the same control on Windows, but for one: a cell is `Custom`,
//! as in many grids there. In a row of a table and of an outline alike, that is known to be a part of
//! its row and no item of its own.

/// The role of a page in a browser, and of what an app shows with one.
pub(crate) const PAGE: &str = "AXWebArea";

/// The role of a list whose items stand in any order, such as the pictures of a folder.
pub(crate) const LIST: &str = "AXList";

/// The role of a question or a form that an app puts in front of the rest of a window. The user cannot
/// go on with that until they are done with this.
pub(crate) const SHEET: &str = "AXSheet";

/// The subroles of the buttons that a window has for itself. A window is closed, minimized and
/// maximized as `WindowControl` does it, whose caller asks the user first where work could be lost.
const OF_A_WINDOW: [&str; 4] =
    ["AXCloseButton", "AXMinimizeButton", "AXZoomButton", "AXFullScreenButton"];

/// What an element is in, where that says what the element itself is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Holder {
    #[default]
    Other,
    Tabs,
    List,
    /// A row of an app's own list or table, or a cell in one. A name there that the user can change is
    /// shown as a text until they do.
    Row,
    /// Anything else in a page.
    Page,
}

impl Holder {
    /// What an element with this role is to those in it. A page has fields in the cells of its tables
    /// that look like fields.
    pub(crate) fn new(role: &str, is_in_page: bool) -> Self {
        match role {
            "AXTabGroup" => Self::Tabs,
            LIST => Self::List,
            _ if is_in_page => Self::Page,
            "AXCell" | "AXRow" => Self::Row,
            _ => Self::Other,
        }
    }
}

/// What macOS says that an element is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Kind<'a> {
    pub(crate) role: &'a str,
    pub(crate) subrole: &'a str,
    pub(crate) holder: Holder,
}

impl Kind<'_> {
    /// The control type.
    pub(crate) fn control_type(self) -> &'static str {
        match (self.role, self.subrole, self.holder) {
            ("AXButton", "AXSortButton", _) => "HeaderItem",
            ("AXRadioButton", "AXTabButton", _) | ("AXRadioButton", _, Holder::Tabs) => "TabItem",
            ("AXRow", "AXOutlineRow", _) => "TreeItem",
            ("AXCell" | "AXGroup" | "AXStaticText", _, Holder::List) => "ListItem",
            ("AXTextField", "", Holder::Row) => "Text",
            ("AXGroup", "AXApplicationStatus", _) => "StatusBar",
            ("AXGroup", "AXUserInterfaceTooltip", _) => "ToolTip",
            _ => by_role(self.role),
        }
    }

    /// Whether it is asked what it shows. For most others that is what the user has put in.
    pub(crate) fn has_words(self) -> bool {
        matches!(self.control_type(), "Text" | "ListItem") || self.role == "AXPopUpButton"
    }

    /// What others may be able to do with it. Whether they are takes a question for each.
    pub(crate) fn may(self) -> Can {
        let control_type = self.control_type();
        // A page says of the rows of any table that they can be chosen, and does nothing then. What it does
        // on a click there is an action of theirs.
        let is_row = matches!(control_type, "DataItem" | "TreeItem") && self.holder != Holder::Page;
        let is_field = matches!(control_type, "Edit" | "Slider" | "Spinner");
        let is_changed = self.role == "AXTextField" || self.role == "AXComboBox";
        Can {
            press: !is_row && !is_field && !holds(control_type),
            select: is_row || control_type == "ListItem",
            set: (is_field || is_changed) && !self.is_password(),
        }
    }

    /// Whether it is a field that hides what the user types into it.
    pub(crate) fn is_password(self) -> bool {
        self.subrole == "AXSecureTextField"
    }

    /// Whether nobody reads it: the buttons that a window has for itself, the columns of a table, which
    /// hold what its rows do, and the dots before the items of a list.
    pub(crate) fn is_left_out(self) -> bool {
        OF_A_WINDOW.contains(&self.subrole) || matches!(self.role, "AXColumn" | "AXListMarker")
    }
}

/// What others can do with an element.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Can {
    /// What a click on it does.
    pub(crate) press: bool,
    pub(crate) select: bool,
    pub(crate) set: bool,
}

/// Whether elements of a type are there for what they hold, and do nothing themselves.
fn holds(control_type: &str) -> bool {
    matches!(
        control_type,
        "Window"
            | "Document"
            | "List"
            | "Table"
            | "Tree"
            | "Tab"
            | "ToolBar"
            | "Menu"
            | "Pane"
            | "ProgressBar"
            | "ScrollBar"
            | "Separator"
            | "StatusBar"
            | "ToolTip"
    )
}

/// Whether an element with this role opens a menu, or is one or a part of one.
pub(crate) fn opens_a_menu(role: &str) -> bool {
    matches!(role, "AXPopUpButton" | "AXMenuButton" | "AXMenu" | "AXMenuItem")
}

/// Whether the user can have written what an element with this role shows, by whether it can have the
/// cursor. The cell of a field has a role that says nothing.
pub(crate) fn is_written_in(role: &str, takes_cursor: bool) -> bool {
    match role {
        "AXTextField" | "AXTextArea" | "AXComboBox" => true,
        // Its words can be marked at most.
        "AXStaticText" => false,
        _ => takes_cursor,
    }
}

/// Whether an element with this role holds nothing but what the user drags or clicks to move it.
pub(crate) fn is_a_bar(role: &str) -> bool {
    matches!(role, "AXScrollBar" | "AXSlider" | "AXIncrementor")
}

/// The control type of a role that needs no more to tell.
fn by_role(role: &str) -> &'static str {
    match role {
        "AXWindow" | SHEET => "Window",
        PAGE => "Document",
        "AXButton" | "AXMenuButton" | "AXDisclosureTriangle" | "AXColorWell" => "Button",
        "AXCheckBox" => "CheckBox",
        "AXRadioButton" => "RadioButton",
        "AXPopUpButton" | "AXComboBox" => "ComboBox",
        "AXTextField" | "AXTextArea" => "Edit",
        "AXStaticText" | "AXHeading" => "Text",
        "AXLink" => "Hyperlink",
        "AXImage" => "Image",
        "AXTabGroup" => "Tab",
        LIST => "List",
        "AXTable" => "Table",
        "AXOutline" => "Tree",
        "AXRow" => "DataItem",
        "AXSlider" => "Slider",
        "AXIncrementor" => "Spinner",
        "AXProgressIndicator" | "AXBusyIndicator" | "AXLevelIndicator" => "ProgressBar",
        "AXToolbar" => "ToolBar",
        "AXMenu" => "Menu",
        "AXMenuItem" => "MenuItem",
        "AXScrollBar" => "ScrollBar",
        "AXSplitter" => "Separator",
        "AXHelpTag" => "ToolTip",
        "AXScrollArea" | "AXSplitGroup" | "AXPopover" | "AXDrawer" | "AXBrowser" => "Pane",
        "AXGroup" | "AXRadioGroup" => "Group",
        _ => "Custom",
    }
}

#[cfg(test)]
mod tests {
    use super::Holder::{self, List, Other, Page, Row, Tabs};
    use super::{Can, Kind, is_written_in};

    /// The server's rules go by these: what is an item, what is a field, and what is a page.
    #[test]
    fn an_element_has_the_type_that_it_would_have_on_windows() {
        for (role, subrole, holder, control_type) in [
            ("AXButton", "", Other, "Button"),
            ("AXButton", "AXSortButton", Other, "HeaderItem"),
            ("AXRadioButton", "", Other, "RadioButton"),
            ("AXRadioButton", "", Tabs, "TabItem"),
            ("AXRadioButton", "AXTabButton", Other, "TabItem"),
            ("AXRow", "AXTableRow", Other, "DataItem"),
            ("AXRow", "AXOutlineRow", Other, "TreeItem"),
            ("AXCell", "", Other, "Custom"),
            ("AXStaticText", "", Row, "Text"),
            ("AXStaticText", "", List, "ListItem"),
            ("AXGroup", "", List, "ListItem"),
            ("AXCell", "", List, "ListItem"),
            ("AXTextField", "", Other, "Edit"),
            ("AXTextField", "", Page, "Edit"),
            ("AXTextField", "", Row, "Text"),
            ("AXTextField", "AXSecureTextField", Row, "Edit"),
            ("AXGroup", "AXApplicationStatus", Page, "StatusBar"),
            ("AXSheet", "", Other, "Window"),
            ("AXWebArea", "", Other, "Document"),
            ("AXSomethingNew", "", Other, "Custom"),
        ] {
            let kind = Kind { role, subrole, holder };
            assert_eq!(kind.control_type(), control_type, "{kind:?}");
        }
    }

    /// Else what the user has in one field would be the name of another.
    #[test]
    fn what_can_have_the_cursor_is_written_in_whatever_it_calls_itself() {
        for (role, takes_cursor, is_written) in [
            ("AXStaticText", false, false),
            ("AXStaticText", true, false),
            ("AXUnknown", false, false),
            ("AXUnknown", true, true),
            // One that is greyed out.
            ("AXTextField", false, true),
            ("AXTextArea", true, true),
            ("AXComboBox", false, true),
        ] {
            assert_eq!(is_written_in(role, takes_cursor), is_written, "{role}, {takes_cursor}");
        }
    }

    /// What an element is asked, which has a role and no subrole.
    fn can(role: &str, holder: Holder) -> Can {
        Kind { role, subrole: "", holder }.may()
    }

    /// Each question that is left open costs an answer of its app, for every element of a window.
    #[test]
    fn an_element_is_asked_only_what_it_may_be_able_to_do() {
        let nothing = Can::default();
        let press = Can { press: true, ..nothing };
        let set = Can { set: true, ..nothing };
        for (role, holder, asked) in [
            ("AXButton", Other, press),
            ("AXStaticText", Page, press),
            ("AXGroup", Page, press),
            ("AXGroup", List, Can { select: true, ..press }),
            ("AXPopUpButton", Other, press),
            ("AXComboBox", Other, Can { set: true, ..press }),
            ("AXTextField", Other, set),
            ("AXTextField", Row, Can { set: true, ..press }),
            ("AXTextArea", Other, set),
            ("AXSlider", Other, set),
            ("AXIncrementor", Other, set),
            ("AXWindow", Other, nothing),
            ("AXScrollArea", Other, nothing),
            ("AXTable", Other, nothing),
        ] {
            assert_eq!(can(role, holder), asked, "{role} {holder:?}");
        }
        let password = Kind { role: "AXTextField", subrole: "AXSecureTextField", holder: Row };
        assert_eq!(password.may(), nothing);
    }

    /// `WebKit` says of each row and list that somebody can choose something there, and does nothing for
    /// whoever does.
    #[test]
    fn a_row_is_chosen_in_an_app_and_pressed_in_a_page() {
        let [in_app, in_page] = [false, true].map(|is_in_page| Holder::new("AXTable", is_in_page));
        let choose = Can { press: false, select: true, set: false };
        let press = Can { press: true, select: false, set: false };
        assert_eq!([in_app, in_page].map(|holder| can("AXRow", holder)), [choose, press]);
        let items = [false, true].map(|is_in_page| Holder::new("AXList", is_in_page));
        assert_eq!(items.map(|holder| can("AXGroup", holder).press), [true, true]);
    }

    #[test]
    fn what_a_page_holds_is_known_by_its_own_holder_or_as_in_a_page() {
        let holders = ["AXTabGroup", "AXList", "AXRow", "AXCell", "AXGroup"].map(|role| {
            let [in_app, in_page] = [false, true].map(|is_in_page| Holder::new(role, is_in_page));
            (in_app, in_page)
        });
        let expected = [(Tabs, Tabs), (List, List), (Row, Page), (Row, Page), (Other, Page)];
        assert_eq!(holders, expected);
    }
}
