//! What an element of a window is called and what can be done with it, by what it says of itself.

use eileen_contracts::desktop::{ElementInfo, WindowRef};
use eileen_contracts::ids::Untrusted;

use crate::ffi::Frame;
use crate::listing::rect;
use crate::pages::Lacks;
use crate::roles::{Can, Holder, Kind};

/// What an element says of itself. `E` is what stands for another one.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Said<E> {
    pub(crate) role: String,
    pub(crate) subrole: String,
    pub(crate) title: String,
    pub(crate) description: String,
    /// What it shows, for a text and for a list that opens. A field is not asked for what is in it.
    pub(crate) shows: String,
    /// What the text beside it says that is there for it.
    pub(crate) label: String,
    /// What a field says while nothing is in it.
    pub(crate) hint: String,
    /// What it says when the pointer rests on it.
    pub(crate) help: String,
    /// What its app calls it for programs.
    pub(crate) identifier: String,
    /// The `id` that its page gives it.
    pub(crate) page_identifier: String,
    pub(crate) frame: Frame,
    /// Whether it is greyed out.
    pub(crate) is_grey: bool,
    pub(crate) is_selected: bool,
    pub(crate) can: Can,
    /// What it holds, if it was asked for that.
    pub(crate) holds: Vec<E>,
    /// The header and the rows in sight, or what a list has there, if it was asked and says which those
    /// are.
    pub(crate) rows: Option<Vec<E>>,
    /// Whether it can have rows out of sight, which nobody reads.
    pub(crate) hides_rows: bool,
    /// What it is there for, if it was asked what it holds and that is nothing.
    pub(crate) lacks: Option<Lacks>,
}

impl<E> Default for Said<E> {
    fn default() -> Self {
        Self {
            role: String::new(),
            subrole: String::new(),
            title: String::new(),
            description: String::new(),
            shows: String::new(),
            label: String::new(),
            hint: String::new(),
            help: String::new(),
            identifier: String::new(),
            page_identifier: String::new(),
            frame: Frame::default(),
            is_grey: false,
            is_selected: false,
            can: Can::default(),
            holds: Vec::new(),
            rows: None,
            hides_rows: false,
            lacks: None,
        }
    }
}

impl<E> Said<E> {
    pub(crate) fn kind(&self, holder: Holder) -> Kind<'_> {
        Kind { role: &self.role, subrole: &self.subrole, holder }
    }

    /// The element for whoever reads its window.
    pub(crate) fn info(&self, holder: Holder, window: WindowRef) -> ElementInfo {
        let kind = self.kind(holder);
        let control_type = kind.control_type();
        ElementInfo {
            control_type: control_type.to_owned(),
            name: Untrusted::new(self.name(control_type)),
            automation_id: self.automation_id().map(|id| Untrusted::new(id.to_owned())),
            rect: rect(self.frame),
            patterns: self.patterns(control_type).into_iter().map(str::to_owned).collect(),
            is_password: kind.is_password(),
            window,
        }
    }

    /// Whether it is a menu that is on the screen, or an item of one that shows what is in it.
    pub(crate) fn is_open_menu(&self) -> bool {
        match self.role.as_str() {
            "AXMenu" => self.frame.w > 0.0 && self.frame.h > 0.0,
            "AXMenuItem" => self.is_selected,
            _ => false,
        }
    }

    /// What the user or its app calls it. Where those are two names it has both, because a button that
    /// says `OK` can be the one that sends. What is there for it, and last what it shows, name one that
    /// has none itself.
    fn name(&self, control_type: &str) -> String {
        let shown = if matches!(control_type, "Text" | "ListItem") { &self.shows } else { "" };
        let own = joined(&joined(shown, &self.title), &self.description);
        let others = [&self.label, &self.hint, &self.help, &self.shows].map(|name| name.trim());
        let mut names = std::iter::once(own.as_str()).chain(others);
        names.find(|name| !name.is_empty()).unwrap_or_default().to_owned()
    }

    /// What tells it from the others in every language. `AppKit` numbers what has no name of its own,
    /// in another order with each version of an app.
    fn automation_id(&self) -> Option<&str> {
        let is_made_up = self.identifier.starts_with("_NS:");
        let own = if is_made_up { "" } else { &self.identifier };
        [&self.page_identifier, own].into_iter().find(|id| !id.is_empty())
    }

    /// What can be done with it, in the words of UI Automation. Nothing, while it is greyed out. A list
    /// that makes an item only once somebody looks for it is an `ItemContainer` there, by which a reader
    /// knows that rows can be missing.
    fn patterns(&self, control_type: &str) -> Vec<&'static str> {
        let press = match (control_type, self.role.as_str(), self.subrole.as_str()) {
            ("CheckBox", ..) | (.., "AXSwitch" | "AXToggle") => "Toggle",
            ("RadioButton" | "TabItem", ..) => "SelectionItem",
            ("ComboBox", ..) | (_, "AXMenuButton" | "AXDisclosureTriangle", _) => "ExpandCollapse",
            _ => "Invoke",
        };
        let set = if matches!(control_type, "Slider" | "Spinner") { "RangeValue" } else { "Value" };
        let Can { press: presses, select, set: sets } = self.can;
        let can = [(presses, press), (select, "SelectionItem"), (sets, set)];
        let can = can.into_iter().filter(|(can, _)| *can && !self.is_grey);
        let hides = self.hides_rows.then_some("ItemContainer");
        can.map(|(_, pattern)| pattern).chain(hides).collect()
    }
}

/// Two names in one, or the longer one where it begins with the other.
fn joined(one: &str, other: &str) -> String {
    let (one, other) = (one.trim(), other.trim());
    let begins = |long: &str, short: &str| {
        let (long, short) = (long.to_lowercase(), short.to_lowercase());
        let rest = long.strip_prefix(&short);
        rest.is_some_and(|rest| !rest.starts_with(char::is_alphanumeric))
    };
    if one.is_empty() || begins(other, one) {
        other.to_owned()
    } else if other.is_empty() || begins(one, other) {
        one.to_owned()
    } else {
        format!("{one}, {other}")
    }
}

#[cfg(test)]
mod tests {
    use eileen_contracts::desktop::{ElementInfo, WindowRef};

    use super::{Said, joined};
    use crate::roles::{Can, Holder};

    fn said(role: &str, change: fn(&mut Said<()>)) -> Said<()> {
        let mut said = Said { role: role.to_owned(), ..Said::default() };
        change(&mut said);
        said
    }

    fn info(role: &str, change: fn(&mut Said<()>)) -> ElementInfo {
        said(role, change).info(Holder::Other, WindowRef { hwnd: 7, pid: 9 })
    }

    fn name(role: &str, change: fn(&mut Said<()>)) -> String {
        info(role, change).name.get().clone()
    }

    #[test]
    fn a_name_is_what_an_element_says_or_what_is_there_for_it() {
        assert_eq!(name("AXButton", |button| button.title = "Save".to_owned()), "Save");
        let icon = |button: &mut Said<()>| button.description = "Share".to_owned();
        assert_eq!(name("AXButton", icon), "Share");
        assert_eq!(name("AXStaticText", |text| text.shows = "Total: 5".to_owned()), "Total: 5");
        let field = |field: &mut Said<()>| {
            (field.label, field.hint) = ("Town".to_owned(), "Where you live".to_owned());
        };
        assert_eq!(name("AXTextField", field), "Town");
        let hinted = |field: &mut Said<()>| {
            (field.hint, field.help) = ("Search".to_owned(), "Searches everywhere".to_owned());
        };
        assert_eq!(name("AXTextField", hinted), "Search");
        assert_eq!(name("AXButton", |button| button.help = "Mute it".to_owned()), "Mute it");
        let popup = |popup: &mut Said<()>| popup.shows = "Helvetica".to_owned();
        assert_eq!(name("AXPopUpButton", popup), "Helvetica");
        let labelled = |popup: &mut Said<()>| {
            (popup.shows, popup.label) = ("Helvetica".to_owned(), "Font".to_owned());
        };
        assert_eq!(name("AXPopUpButton", labelled), "Font");
        assert_eq!(name("AXGroup", |_| {}), "");
    }

    /// The rule for buttons that send reads the name.
    #[test]
    fn an_element_with_two_names_has_both() {
        for (one, other, both) in [
            ("OK", "Send message", "OK, Send message"),
            ("Send", "Resend", "Send, Resend"),
            ("Share", "Share document\u{2026}", "Share document\u{2026}"),
            ("Share document", "share", "Share document"),
            ("Post", "Postpone", "Post, Postpone"),
            ("save", "Save", "Save"),
            (" ", " Save ", "Save"),
            ("Save", "", "Save"),
            ("", "", ""),
        ] {
            assert_eq!(joined(one, other), both);
        }
        let button = |button: &mut Said<()>| {
            (button.title, button.description) = ("OK".to_owned(), "Send message".to_owned());
        };
        assert_eq!(name("AXButton", button), "OK, Send message");
        let text = |text: &mut Said<()>| {
            (text.shows, text.description) = ("5".to_owned(), "5 messages".to_owned());
        };
        assert_eq!(name("AXStaticText", text), "5 messages");
    }

    #[test]
    fn an_identifier_is_one_that_its_app_or_page_gives() {
        let id = |change| info("AXButton", change).automation_id.map(|id| id.get().clone());
        assert_eq!(id(|_| {}), None);
        assert_eq!(id(|button| button.identifier = "_NS:42".to_owned()), None);
        let own = |button: &mut Said<()>| button.identifier = "save-button".to_owned();
        assert_eq!(id(own).as_deref(), Some("save-button"));
        let page = |button: &mut Said<()>| {
            (button.page_identifier, button.identifier) = ("save".to_owned(), "_NS:7".to_owned());
        };
        assert_eq!(id(page).as_deref(), Some("save"));
        let both = |button: &mut Said<()>| {
            (button.page_identifier, button.identifier) = ("save".to_owned(), "button".to_owned());
        };
        assert_eq!(id(both).as_deref(), Some("save"));
    }

    #[test]
    fn a_list_says_that_rows_can_be_missing() {
        assert_eq!(info("AXTable", |_| {}).patterns, [""; 0]);
        assert_eq!(info("AXTable", |table| table.hides_rows = true).patterns, ["ItemContainer"]);
        let grey = |table: &mut Said<()>| (table.hides_rows, table.is_grey) = (true, true);
        assert_eq!(info("AXTable", grey).patterns, ["ItemContainer"]);
    }

    #[test]
    fn what_can_be_done_is_said_as_windows_says_it() {
        let presses = |said: &mut Said<()>| said.can.press = true;
        let patterns = |role, change| info(role, change).patterns;
        for (role, pattern) in [
            ("AXButton", "Invoke"),
            ("AXLink", "Invoke"),
            ("AXMenuItem", "Invoke"),
            ("AXCheckBox", "Toggle"),
            ("AXRadioButton", "SelectionItem"),
            ("AXPopUpButton", "ExpandCollapse"),
            ("AXMenuButton", "ExpandCollapse"),
            ("AXDisclosureTriangle", "ExpandCollapse"),
        ] {
            assert_eq!(patterns(role, presses), [pattern], "{role}");
        }
        let push = |said: &mut Said<()>| {
            (said.can.press, said.subrole) = (true, "AXToggle".to_owned());
        };
        assert_eq!(patterns("AXButton", push), ["Toggle"]);
        let sets = |said: &mut Said<()>| said.can.set = true;
        assert_eq!(patterns("AXTextField", sets), ["Value"]);
        assert_eq!(patterns("AXSlider", sets), ["RangeValue"]);
        assert_eq!(patterns("AXRow", |row| row.can.select = true), ["SelectionItem"]);
        let combo = |said: &mut Said<()>| said.can = Can { press: true, select: false, set: true };
        assert_eq!(patterns("AXComboBox", combo), ["ExpandCollapse", "Value"]);
        let grey = |said: &mut Said<()>| (said.can.press, said.is_grey) = (true, true);
        assert_eq!(patterns("AXButton", grey), [""; 0]);
    }

    /// Finder has the name of each file in a field, which nobody sees as one.
    #[test]
    fn a_name_in_a_row_is_a_text_that_can_be_changed() {
        let field = |field: &mut Said<()>| {
            (field.shows, field.can.set) = ("notes.txt".to_owned(), true);
        };
        let window = WindowRef { hwnd: 7, pid: 9 };
        let info = said("AXTextField", field).info(Holder::Row, window);
        assert_eq!((info.control_type.as_str(), info.name.get().as_str()), ("Text", "notes.txt"));
        assert_eq!((info.patterns, info.window), (vec!["Value".to_owned()], window));
    }

    #[test]
    fn a_password_field_is_known_and_says_nothing() {
        let field = |field: &mut Said<()>| {
            (field.subrole, field.hint) = ("AXSecureTextField".to_owned(), "Password".to_owned());
        };
        let said = said("AXTextField", field);
        for holder in [Holder::Other, Holder::Row] {
            let info = said.info(holder, WindowRef { hwnd: 7, pid: 9 });
            assert_eq!((info.control_type.as_str(), info.is_password), ("Edit", true));
        }
    }
}
