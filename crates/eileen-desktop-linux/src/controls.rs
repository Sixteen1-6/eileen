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
//! - **Only what a toolkit is known to call a press is one** ([`PRESSES`]). An action by any other
//!   name can do anything, so it is told as nothing.
//! - An app chooses its elements' roles, but never the words that are told of them.

use crate::atspi::{Accessible, Interfaces, Role, State};

/// What an element has that can hold more than its app makes elements for.
pub(crate) const ITEM_CONTAINER: &str = "ItemContainer";

/// The control type of `element`. `Custom` is UI Automation's for what has no other, and so it is
/// here for every role that has no equal there or that this table does not know.
pub(crate) const fn control_type(element: &Accessible) -> &'static str {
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
        role if is_document_role(role) => "Document",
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

/// The names by which toolkits call the actions that press something, and the pattern of each. They
/// are the names that `GetName` gives, which no toolkit translates. Their sources, read on 2026-12-28:
///
/// - GTK 4 (4.14.5 and 4.22.2, `gtk/a11y/gtkatspiaction.c`): `click`, `toggle`, `activate`, `select`.
/// - GTK 3 on the ATK bridge (3.24.49, `gtk/a11y/gtk*accessible.c`): the same, and `press` for a
///   combo box. Not `expand or contract`, which every cell of a tree has, one that cannot too.
/// - Qt (6.10, `src/gui/accessible/qaccessible.cpp`): `Press`, `Toggle`, `ShowMenu`.
/// - Chromium (140, `ui/accessibility/ax_enum_util.cc`): `activate`, `check`, `click`, `jump`, `open`,
///   `press`, `select`, `uncheck` for the first action, and `expand` and `collapse`.
/// - Firefox (`accessible/generic/LocalAccessible.cpp`, `ActionNameAt`): the same, and `cycle`,
///   `switch` and `sort`. Not `close`, its name for an open list's press, which another app can give
///   to what closes a document.
///
/// Left out on purpose too: `clickAncestor`, which presses something else; `listitem.scroll-to` and
/// all else that GTK 4 calls by a widget's own actions, `window.close` among them, which take a
/// parameter or do more than a press; `SetFocus` and `showContextMenu`.
const PRESSES: [(&str, &str); 17] = [
    ("click", "Invoke"),
    ("press", "Invoke"),
    ("Press", "Invoke"),
    ("activate", "Invoke"),
    ("jump", "Invoke"),
    ("sort", "Invoke"),
    ("toggle", "Toggle"),
    ("Toggle", "Toggle"),
    ("check", "Toggle"),
    ("uncheck", "Toggle"),
    ("cycle", "Toggle"),
    ("switch", "Toggle"),
    ("select", "SelectionItem"),
    ("open", "ExpandCollapse"),
    ("expand", "ExpandCollapse"),
    ("collapse", "ExpandCollapse"),
    ("ShowMenu", "ExpandCollapse"),
];

/// The pattern by which the action `name` presses its element, or `None` for a name that this does
/// not know.
pub(crate) fn press(name: &str) -> Option<&'static str> {
    PRESSES.iter().find(|(known, _)| *known == name).map(|(_, pattern)| *pattern)
}

/// Whether `element` can be pressed if one of its actions is a press.
///
/// - It is on the screen and can be used: `SHOWING` and `SENSITIVE`. `ENABLED` is not asked for,
///   because GTK 4 never says it (`collect_states` in `gtk/a11y/gtkatspicontext.c`). Qt, Chromium and
///   Firefox say both or neither. GTK 3 leaves it out for a half ticked button, which can be pressed,
///   and for an entry's icon that cannot be activated, whose action then has no name.
/// - It is no text field, no document and no window. The `activate` of a field is what Enter does in
///   it, which can send a message or a form, and the server asks for no yes before a press on an
///   `Edit`. A window's actions are its title bar's.
pub(crate) fn may_be_pressed(element: &Accessible) -> bool {
    let is = |state| element.states.contains(state);
    element.interfaces.contains(Interfaces::ACTION)
        && is(State::SHOWING)
        && is(State::SENSITIVE)
        && element.role != Role::PASSWORD_TEXT
        && !["Edit", "Document", "Window"].contains(&control_type(element))
}

/// Whether `element` is a page or another document, or what a page calls one.
pub(crate) const fn is_document(element: &Accessible) -> bool {
    is_document_role(element.role.0) || element.role.0 == 82
}

const fn is_document_role(role: u32) -> bool {
    matches!(role, 92..=96)
}

/// The patterns of `element` that its interfaces and its kind show. Those by which one is pressed
/// need the names of its actions ([`press`]).
///
/// `ItemContainer` says that a list can have rows that its app makes no elements for, as GTK 4 does
/// with all but some two hundred of a `GtkListView`. Which of them do, no app says, so every list,
/// tree and table has it.
pub(crate) fn patterns(element: &Accessible) -> Vec<&'static str> {
    let has = |interface| element.interfaces.contains(interface);
    let patterns = [
        ("Text", has(Interfaces::TEXT)),
        ("Value", has(Interfaces::EDITABLE_TEXT) && is_editable(element)),
        ("RangeValue", has(Interfaces::VALUE)),
        (
            ITEM_CONTAINER,
            element.states.contains(State::MANAGES_DESCENDANTS)
                || ["List", "Tree", "Table", "DataGrid"].contains(&control_type(element)),
        ),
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

    use super::{control_type, patterns, press};
    use crate::atspi::{Accessible, Interfaces, ObjectRef, Role, StateSet};

    /// `ATSPI_STATE_EDITABLE`, and with it `ATSPI_STATE_READ_ONLY`.
    const EDITABLE: [u32; 2] = [1 << 7, 0];
    const READ_ONLY: [u32; 2] = [1 << 7, 1 << (43 - 32)];
    /// Every control type of UI Automation, from Microsoft's page.
    const CONTROL_TYPES: &str = "AppBar Button Calendar CheckBox ComboBox Custom DataGrid DataItem Document Edit \
        Group Header HeaderItem Hyperlink Image List ListItem MenuBar Menu MenuItem Pane \
        ProgressBar RadioButton ScrollBar SemanticZoom Separator Slider Spinner SplitButton \
        StatusBar Tab TabItem Table Text Thumb TitleBar ToolBar ToolTip Tree TreeItem Window";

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
                assert!(CONTROL_TYPES.split(' ').any(|known| known == name), "role {role}: {name}");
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

    /// Every role that is not `Custom`, each by its number in at-spi2-core's header, as an element
    /// has it whose text cannot be changed.
    #[test]
    fn a_role_has_the_name_that_the_shared_rules_look_for() {
        let named: [(&str, &[u32]); 34] = [
            ("Button", &[43, 62, 129]),
            ("Calendar", &[5]),
            ("CheckBox", &[7, 130]),
            ("ComboBox", &[11]),
            ("DataGrid", &[66]),
            ("DataItem", &[56, 90]),
            ("Document", &[92, 93, 94, 95, 96]),
            ("Group", &[20, 39, 71, 72, 85, 87, 99, 105, 109, 110]),
            ("HeaderItem", &[10, 47, 57, 58]),
            ("Hyperlink", &[88]),
            ("Image", &[26, 27, 100]),
            ("List", &[31, 98]),
            ("ListItem", &[32]),
            ("Menu", &[33, 41]),
            ("MenuBar", &[34]),
            ("MenuItem", &[8, 35, 45, 59]),
            ("Pane", &[28, 30, 46, 49, 53, 68]),
            ("ProgressBar", &[42, 103]),
            ("RadioButton", &[44]),
            ("ScrollBar", &[48]),
            ("Separator", &[50]),
            ("Slider", &[15, 51]),
            ("Spinner", &[52]),
            ("StatusBar", &[54]),
            ("Tab", &[38]),
            ("TabItem", &[37]),
            ("Table", &[55]),
            ("Text", &[29, 40, 61, 73, 79, 81, 83, 116]),
            ("TitleBar", &[104]),
            ("ToolBar", &[63]),
            ("ToolTip", &[64]),
            ("Tree", &[65]),
            ("TreeItem", &[91]),
            ("Window", &[9, 16, 19, 22, 23, 69]),
        ];
        for (named, with) in named {
            assert_eq!(roles(named, [0, 0]), with, "{named}");
        }
        let known: usize = named.iter().map(|(_, roles)| roles.len()).sum();
        assert_eq!(roles("Custom", [0, 0]).len(), 200 - known, "no other role has a name");
        assert_eq!(name(u32::MAX, EDITABLE), "Custom");
    }

    #[test]
    fn a_pattern_is_what_the_interfaces_show_and_never_a_press() {
        let field = Interfaces::TEXT | Interfaces::EDITABLE_TEXT | Interfaces::ACTION;
        assert_eq!(patterns(&element(61, EDITABLE, field)), ["Text", "Value"]);
        assert_eq!(patterns(&element(61, READ_ONLY, field)), ["Text"], "it takes no other value");
        assert_eq!(patterns(&element(51, [0, 0], Interfaces::VALUE)), ["RangeValue"]);
        assert_eq!(patterns(&element(43, [0, 0], Interfaces::ACTION)), [""; 0]);
        let managing = [1 << 31, 0];
        assert_eq!(patterns(&element(39, managing, Interfaces::default())), ["ItemContainer"]);
        let lists = (0..200).filter(|role| {
            patterns(&element(*role, [0, 0], Interfaces::default())) == ["ItemContainer"]
        });
        assert_eq!(lists.collect::<Vec<_>>(), [31, 55, 65, 66, 98], "lists, trees and tables");
    }

    #[test]
    fn only_a_name_that_a_toolkit_gives_a_press_is_one() {
        for (pattern, names) in [
            ("Invoke", "click press Press activate jump sort"),
            ("Toggle", "toggle Toggle check uncheck cycle switch"),
            ("SelectionItem", "select"),
            ("ExpandCollapse", "open expand collapse ShowMenu"),
        ] {
            for name in names.split(' ') {
                assert_eq!(press(name), Some(pattern), "{name}");
            }
        }
        let unknown = "Click CLICK clickAncestor close delete edit customize peek clear SetFocus \
            showContextMenu listitem.select listitem.scroll-to window.close clipboard.copy";
        for name in unknown.split(' ').chain(["", "click ancestor", "expand or contract"]) {
            assert_eq!(press(name), None, "{name}");
        }
    }
}
