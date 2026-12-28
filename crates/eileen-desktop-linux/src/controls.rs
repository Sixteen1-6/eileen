//! The names that UI Automation has for what AT-SPI2 tells of an element, which are the ones the
//! desktop server's rules look for (`eileen-desktop`'s `tiers`, `tree`, `refind` and `recheck`).
//!
//! - The control types are of
//!   <https://learn.microsoft.com/windows/win32/winauto/uiauto-controltype-ids>, the patterns of
//!   <https://learn.microsoft.com/windows/win32/winauto/uiauto-controlpattern-ids>, and the roles of
//!   `AtspiRole` in at-spi2-core 2.60's `atspi/atspi-constants.h`.
//! - **A wrong name weakens a rule.** Where the server takes an element for a field that is typed
//!   in, it does not ask whether a key or a press there sends something. It goes by `Edit` and
//!   `Document`, so only a text that can be changed is an `Edit`, and only what the app itself says
//!   is a document is a `Document`.
//! - An app chooses its elements' roles, but never the words that are told of them.

use crate::atspi::{Accessible, Interfaces, State};

/// The control type of `element`. `Custom` is UI Automation's for what has no other, and so it is
/// here for every role that has no equal there or that this table does not know.
pub(crate) fn control_type(element: &Accessible) -> &'static str {
    match element.role.0 {
        // Text, entry, and the password field.
        61 | 79 | 40 => {
            if is_editable(element) {
                "Edit"
            } else {
                "Text"
            }
        }
        // A spreadsheet, a presentation, a text, a page and a mail. Not `document frame` (82): that
        // is what a page's own `role="document"` becomes in Chromium and WebKit, on any element.
        92..=96 => "Document",
        // Button, toggle button, and the button that opens a menu.
        43 | 62 | 129 => "Button",
        // Check box and switch.
        7 | 130 => "CheckBox",
        44 => "RadioButton",
        11 => "ComboBox",
        88 => "Hyperlink",
        // Slider and dial.
        51 | 15 => "Slider",
        52 => "Spinner",
        5 => "Calendar",
        // Menu and popup menu.
        33 | 41 => "Menu",
        34 => "MenuBar",
        // Menu item, and those that tick, choose and tear off.
        35 | 8 | 45 | 59 => "MenuItem",
        // List and list box.
        31 | 98 => "List",
        32 => "ListItem",
        65 => "Tree",
        91 => "TreeItem",
        55 => "Table",
        // Tree table.
        66 => "DataGrid",
        // Table cell and row.
        56 | 90 => "DataItem",
        // Column header and row header, each by two names.
        10 | 47 | 57 | 58 => "HeaderItem",
        38 => "Tab",
        37 => "TabItem",
        // Label, paragraph, caption, heading and static text.
        29 | 73 | 81 | 83 | 116 => "Text",
        // Icon, image and image map.
        26 | 27 | 100 => "Image",
        // Progress bar and level bar.
        42 | 103 => "ProgressBar",
        48 => "ScrollBar",
        50 => "Separator",
        54 => "StatusBar",
        63 => "ToolBar",
        64 => "ToolTip",
        104 => "TitleBar",
        // Dialog, frame, window, and the choosers of a colour, a file and a font.
        16 | 23 | 69 | 9 | 19 | 22 => "Window",
        // Internal frame, layered, root, scroll and split pane, and viewport.
        28 | 30 | 46 | 49 | 53 | 68 => "Pane",
        // Filler, panel, header, footer, section, form, grouping, block quote, article, landmark.
        20 | 39 | 71 | 72 | 85 | 87 | 99 | 105 | 109 | 110 => "Group",
        _ => "Custom",
    }
}

/// The patterns of `element` that its interfaces alone show. Those by which one is pressed need the
/// names of its actions, since a GTK 4 row has an `Action` that only scrolls to it.
pub(crate) fn patterns(element: &Accessible) -> Vec<&'static str> {
    let has = |interface| element.interfaces.contains(interface);
    let patterns = [
        ("Text", has(Interfaces::TEXT)),
        ("Value", has(Interfaces::EDITABLE_TEXT) && is_editable(element)),
        ("RangeValue", has(Interfaces::VALUE)),
    ];
    patterns.into_iter().filter(|(_, has)| *has).map(|(name, _)| name).collect()
}

/// Whether the text in `element` can be changed.
const fn is_editable(element: &Accessible) -> bool {
    element.states.contains(State::EDITABLE) && !element.states.contains(State::READ_ONLY)
}

#[cfg(test)]
mod tests {
    use eileen_contracts::ids::Untrusted;
    use zbus::OwnedObjectPath;
    use zbus::names::OwnedUniqueName;

    use super::{control_type, patterns};
    use crate::atspi::{Accessible, Interfaces, ObjectRef, Role, StateSet};

    /// `ATSPI_STATE_EDITABLE`, and with it `ATSPI_STATE_READ_ONLY`.
    const EDITABLE: [u32; 2] = [1 << 7, 0];
    const READ_ONLY: [u32; 2] = [1 << 7, 1 << (43 - 32)];
    /// Every control type of UI Automation, from Microsoft's page.
    const CONTROL_TYPES: [&str; 41] = [
        "AppBar",
        "Button",
        "Calendar",
        "CheckBox",
        "ComboBox",
        "Custom",
        "DataGrid",
        "DataItem",
        "Document",
        "Edit",
        "Group",
        "Header",
        "HeaderItem",
        "Hyperlink",
        "Image",
        "List",
        "ListItem",
        "MenuBar",
        "Menu",
        "MenuItem",
        "Pane",
        "ProgressBar",
        "RadioButton",
        "ScrollBar",
        "SemanticZoom",
        "Separator",
        "Slider",
        "Spinner",
        "SplitButton",
        "StatusBar",
        "Tab",
        "TabItem",
        "Table",
        "Text",
        "Thumb",
        "TitleBar",
        "ToolBar",
        "ToolTip",
        "Tree",
        "TreeItem",
        "Window",
    ];

    fn element(role: u32, states: [u32; 2], interfaces: Interfaces) -> Accessible {
        let object = ObjectRef {
            bus: OwnedUniqueName::try_from(":1.1").unwrap(),
            path: OwnedObjectPath::try_from("/1").unwrap(),
        };
        Accessible {
            object,
            name: Untrusted::new(String::new()),
            role: Role(role),
            states: StateSet::from_words(&states),
            interfaces,
            child_count: 0,
        }
    }

    fn name(role: u32, states: [u32; 2]) -> &'static str {
        control_type(&element(role, states, Interfaces::default()))
    }

    /// The roles `states` gives the control type `named`, of all there are and some there are not.
    fn roles(named: &str, states: [u32; 2]) -> Vec<u32> {
        (0..200).filter(|role| name(*role, states) == named).collect()
    }

    #[test]
    fn every_control_type_is_one_of_ui_automations() {
        for role in (0..200).chain([u32::MAX]) {
            for states in [[0, 0], EDITABLE, READ_ONLY] {
                let name = name(role, states);
                assert!(CONTROL_TYPES.contains(&name), "role {role}: {name}");
            }
        }
    }

    #[test]
    fn only_a_text_that_can_be_changed_is_an_edit() {
        assert_eq!(roles("Edit", EDITABLE), [40, 61, 79], "password text, text and entry");
        assert_eq!(roles("Edit", READ_ONLY), [0; 0]);
        assert_eq!(roles("Edit", [0, 0]), [0; 0]);
        assert_eq!([40, 61, 79].map(|role| name(role, READ_ONLY)), ["Text"; 3]);
    }

    #[test]
    fn only_what_an_app_says_is_a_document_is_one() {
        let documents = [92, 93, 94, 95, 96];
        assert_eq!(roles("Document", [0, 0]), documents);
        assert_eq!(roles("Document", EDITABLE), documents);
        assert_eq!(name(82, EDITABLE), "Custom", "a page can call any of its elements that");
    }

    /// Each by its number in at-spi2-core's header.
    #[test]
    fn a_role_has_the_name_that_the_shared_rules_look_for() {
        for (role, named) in [
            (43, "Button"),
            (7, "CheckBox"),
            (130, "CheckBox"),
            (88, "Hyperlink"),
            (32, "ListItem"),
            (56, "DataItem"),
            (91, "TreeItem"),
            (37, "TabItem"),
            (35, "MenuItem"),
            (57, "HeaderItem"),
            (11, "ComboBox"),
            (29, "Text"),
            (23, "Window"),
            (95, "Document"),
        ] {
            assert_eq!(name(role, [0, 0]), named, "role {role}");
        }
        for unknown in [0, 60, 67, 75, 131, u32::MAX] {
            assert_eq!(name(unknown, EDITABLE), "Custom", "role {unknown}");
        }
    }

    #[test]
    fn a_pattern_is_what_the_interfaces_show_and_never_a_press() {
        let field = Interfaces::TEXT | Interfaces::EDITABLE_TEXT | Interfaces::ACTION;
        assert_eq!(patterns(&element(61, EDITABLE, field)), ["Text", "Value"]);
        assert_eq!(patterns(&element(61, READ_ONLY, field)), ["Text"], "it takes no other value");
        assert_eq!(patterns(&element(51, [0, 0], Interfaces::VALUE)), ["RangeValue"]);
        assert_eq!(patterns(&element(43, [0, 0], Interfaces::ACTION)), [""; 0]);
    }
}
