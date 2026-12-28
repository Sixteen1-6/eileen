//! What a press does to what is in a window, while the user is at another app.

use std::time::Duration;

use eileen_contracts::desktop::{WindowInfo, WindowRef};
use eileen_desktop_mac::MacAutomation;
use eileen_platform::{
    Automation as _, Deadline, ElementHandle, ElementTree, PlatformError, TreeLimits,
};
use eileen_stdx::clock::{Clock as _, system};

use super::app::{App, until};
use super::{front, of};

const WHOLE: TreeLimits = TreeLimits { max_depth: 64, max_nodes: 2_000 };

/// As long as the server has for one.
const PRESS: Deadline = Deadline::after(Duration::from_secs(2));

/// A guard against a hang, never a measurement.
pub(super) const HANG: Deadline = Deadline::after(Duration::from_secs(20));

/// An app with things to press or to fill in, and another one. The user is at the other one, if nothing
/// else is said.
pub(super) struct Behind {
    pub(super) app: App,
    other: App,
    is_in_front: bool,
    pub(super) mac: MacAutomation,
}

impl Behind {
    async fn open(name: &str) -> Self {
        Self::open_with(name, &["presses:80,60,420,620"]).await
    }

    /// The same with other windows.
    pub(super) async fn open_with(name: &str, windows: &[&str]) -> Self {
        Self::beside(App::open(name, windows).await).await
    }

    /// The same for an app that is open.
    pub(super) async fn beside(app: App) -> Self {
        let other = App::open("Used", &["window:300,200,500,400"]).await;
        Self { app, other, is_in_front: false, mac: MacAutomation::system() }
    }

    /// The same for an app that the user is at themselves.
    pub(super) async fn in_front(name: &str, windows: &[&str]) -> Self {
        let other = App::open("Behind It", &["window:300,200,500,400"]).await;
        let app = App::open(name, windows).await;
        Self { app, other, is_in_front: true, mac: MacAutomation::system() }
    }

    pub(super) fn read(&self) -> ElementTree {
        self.read_in(self.app.windows[0])
    }

    pub(super) fn read_in(&self, hwnd: i64) -> ElementTree {
        self.mac.tree(hwnd, WHOLE, Deadline::UIA).unwrap()
    }

    /// What is in a window that it has opened since.
    async fn read_new(&self, title: &str) -> ElementTree {
        let is_it = |window: &WindowInfo| window.title.get() == title;
        let hwnd = until(|| of(&self.app).into_iter().find(is_it).map(|window| window.hwnd)).await;
        self.read_in(hwnd)
    }

    /// What these are called now, those that are still there.
    fn names<const N: usize>(&self, elements: [&ElementHandle; N]) -> [Option<String>; N] {
        let now = self.mac.refresh(&elements.map(Clone::clone), HANG).unwrap().into_iter();
        let names = now.map(|info| info.map(|info| info.name.into_inner()));
        names.collect::<Vec<_>>().try_into().unwrap()
    }

    /// What a press shows, and whether the element is on then. An app has as long for it as it takes.
    fn press(&self, element: &ElementHandle) -> Result<(String, Option<bool>), PlatformError> {
        let checked = self.mac.invoke(element, HANG)?;
        Ok((checked.kind, checked.observed.get().as_bool()))
    }

    pub(super) async fn quit(self) {
        let there = if self.is_in_front { &self.app } else { &self.other };
        assert_eq!(front(), Some(WindowRef { hwnd: there.windows[0], pid: there.pid }));
        self.other.quit().await;
        self.app.quit().await;
    }
}

fn find(tree: &ElementTree, control_type: &str, name: &str) -> Option<ElementHandle> {
    let is_it = |node: &&eileen_platform::ElementNode| {
        node.info.control_type == control_type && node.info.name.get() == name
    };
    tree.nodes.iter().find(is_it).map(|node| node.handle.clone())
}

/// The names of the buttons that answer a click.
fn can_be_pressed(tree: &ElementTree) -> Vec<&str> {
    let infos = tree.nodes.iter().map(|node| &node.info);
    let buttons = infos.filter(|info| info.patterns.iter().any(|pattern| pattern == "Invoke"));
    buttons.map(|info| info.name.get().as_str()).collect()
}

/// A row of the list, and the text in it that says which one it is.
fn row(tree: &ElementTree, name: &str) -> [ElementHandle; 2] {
    let text = find(tree, "Text", name).unwrap();
    let mut at = tree.nodes.iter().position(|node| node.handle == text).unwrap();
    while tree.nodes[at].info.control_type != "DataItem" {
        at = usize::try_from(tree.nodes[at].parent.unwrap()).unwrap();
    }
    [tree.nodes[at].handle.clone(), text]
}

fn saw(kind: &str, is_on: Option<bool>) -> (String, Option<bool>) {
    (kind.to_owned(), is_on)
}

#[tokio::test]
async fn a_press_does_what_a_click_does_and_leaves_the_user_where_they_are() {
    let behind = Behind::open("Pressed").await;
    let tree = behind.read();
    let press = |control_type, name| behind.press(&find(&tree, control_type, name).unwrap());
    assert_eq!(press("Button", "Save"), Ok(saw("answered", None)));
    assert_eq!(press("CheckBox", "Remember me"), Ok(saw("is_on", Some(true))));
    assert_eq!(press("CheckBox", "Remember me"), Ok(saw("is_on", Some(false))));
    let grey = press("Button", "Delete");
    assert!(matches!(grey, Err(PlatformError::Refused { .. })), "{grey:?}");
    assert_eq!(behind.app.heard(), ["Save", "Remember me", "Remember me"]);
    behind.quit().await;
}

/// It answers no click, and is chosen by one, and those that were chosen before are not any more.
#[tokio::test]
async fn a_row_of_a_list_is_chosen() {
    let behind = Behind::open("Chosen").await;
    let tree = behind.read();
    // No more than these may be in sight, by which macOS it is.
    for name in ["Row 0", "Row 1"] {
        let [row, _] = row(&tree, name);
        assert_eq!(behind.press(&row), Ok(saw("is_on", Some(true))));
    }
    assert_eq!(behind.app.heard(), ["Row 0", "Row 1"]);
    behind.quit().await;
}

/// `AppKit` gives the rows that come into sight what those had that have gone out of it.
#[tokio::test]
async fn what_is_in_a_row_says_which_one_a_press_chooses() {
    let mut behind = Behind::open("Scrolls").await;
    let tree = behind.read();
    let [first, text] = row(&tree, "Row 1");
    behind.app.have("scroll 500").await;
    if let [Some(_), Some(name)] = behind.names([&first, &text]) {
        behind.press(&first).unwrap();
        assert_eq!(behind.app.heard(), [name]);
    }
    behind.quit().await;
}

/// A page answers from a process of its own.
#[tokio::test]
async fn what_is_on_a_page_is_pressed_too() {
    let behind = Behind::open_with("Has A Page", &["page:80,60,420,420"]).await;
    let order = until(|| find(&behind.read(), "Button", "Order")).await;
    assert_eq!(behind.names([&order]), [Some("Order".to_owned())]);
    assert_eq!(behind.press(&order), Ok(saw("answered", None)));
    until(|| find(&behind.read(), "Button", "Ordered")).await;
    behind.quit().await;
}

/// An app can give a button something else to do between the last look at it and the press.
#[tokio::test]
async fn what_is_called_something_else_by_now_is_not_pressed() {
    let mut behind = Behind::open("Renames It").await;
    let save = find(&behind.read(), "Button", "Save").unwrap();
    behind.app.have("rename 0").await;
    let refused = behind.press(&save);
    assert!(matches!(refused, Err(PlatformError::Refused { .. })), "{refused:?}");
    assert_eq!(behind.app.heard(), [""; 0]);
    // Whoever has been told so can press it.
    assert_eq!(behind.names([&save]), [Some("Send".to_owned())]);
    behind.press(&save).unwrap();
    assert_eq!(behind.app.heard(), ["Send"]);
    behind.quit().await;
}

/// It says of itself all that it said before, and would do what it did.
#[tokio::test]
async fn what_an_app_has_taken_out_of_its_window_is_gone() {
    let mut behind = Behind::open("Takes It Out").await;
    let tree = behind.read();
    let save = find(&tree, "Button", "Save").unwrap();
    let elements = [&save, &find(&tree, "CheckBox", "Remember me").unwrap()];
    let [first, second] = ["Save", "Remember me"].map(|name| Some(name.to_owned()));
    assert_eq!(behind.names(elements), [first, second.clone()]);
    behind.app.have("take 0").await;
    assert_eq!(behind.names(elements), [None, second]);
    let gone = behind.press(&save);
    assert!(matches!(gone, Err(PlatformError::NotFound { .. })), "{gone:?}");
    assert_eq!(behind.app.heard(), [""; 0]);
    behind.quit().await;
}

#[tokio::test]
async fn an_app_that_asks_something_first_is_not_waited_for() {
    let behind = Behind::open("Asks First").await;
    let tree = behind.read();
    let press = |name| behind.press(&find(&tree, "Button", name).unwrap());
    assert_eq!(press("Ask"), Ok(saw("answered", None)));
    let done = until(|| find(&behind.read(), "Button", "Done")).await;
    // The user has to answer first, and so has everybody else.
    let covered = press("Save");
    assert!(matches!(covered, Err(PlatformError::Refused { .. })), "{covered:?}");
    assert_eq!(can_be_pressed(&behind.read()), ["Done"]);
    // The button goes with its sheet.
    assert_eq!(behind.press(&done), Ok(saw("gone", None)));
    until(|| can_be_pressed(&behind.read()).contains(&"Wait").then_some(())).await;
    // It is done with this one only when it ends.
    let from = system().mono();
    assert_eq!(press("Wait"), Ok(saw("begun", None)));
    let took = Duration::from_nanos(system().mono().0 - from.0);
    assert!(took < HANG.budget() / 2, "{took:?}");
    assert_eq!(behind.app.heard(), ["Ask", "Done", "Wait"]);
    behind.quit().await;
}

/// The app says of a press behind it that it did what it never does.
#[tokio::test]
async fn behind_an_alert_nothing_is_pressed() {
    let behind = Behind::open("Has An Alert").await;
    let tree = behind.read();
    let is_refused = |element: &ElementHandle| {
        let pressed = behind.press(element);
        assert!(matches!(pressed, Err(PlatformError::Refused { .. })), "{pressed:?}");
    };
    let button = |tree: &ElementTree, name| find(tree, "Button", name).unwrap();
    assert_eq!(behind.press(&button(&tree, "Alert")), Ok(saw("begun", None)));
    let alert = behind.read_new("alert").await;
    is_refused(&button(&tree, "Save"));
    assert_eq!(behind.press(&button(&alert, "Again")), Ok(saw("begun", None)));
    let again = behind.read_new("again").await;
    is_refused(&button(&tree, "Save"));
    is_refused(&button(&alert, "Fine"));
    behind.press(&button(&again, "Fine")).unwrap();
    let is_pressed = |element: ElementHandle| {
        let behind = &behind;
        until(move || behind.press(&element).ok())
    };
    is_pressed(button(&alert, "Fine")).await;
    is_pressed(button(&tree, "Save")).await;
    assert_eq!(behind.app.heard(), ["Alert", "Again", "Fine", "Fine", "Save"]);
    behind.quit().await;
}

/// Whoever hears that nothing was pressed can try again, and whoever hears that nobody knows cannot.
#[tokio::test]
async fn an_app_that_hangs_was_pressed_or_not() {
    let mut behind = Behind::open("Hangs There").await;
    let tree = behind.read();
    let [save, sleep] = ["Save", "Sleep"].map(|name| find(&tree, "Button", name).unwrap());
    behind.app.hang(4).await;
    let busy = behind.press(&save);
    assert!(matches!(busy, Err(PlatformError::Refused { .. })), "{busy:?}");
    behind.app.is_idle().await;
    assert_eq!(behind.app.heard(), [""; 0]);
    let unknown = behind.mac.invoke(&sleep, PRESS);
    assert!(matches!(unknown, Err(PlatformError::DeadlineExceeded { .. })), "{unknown:?}");
    until(|| (behind.app.heard() == ["Sleep"]).then_some(())).await;
    behind.quit().await;
}

/// Its app waits for the user until the menu is gone.
#[tokio::test]
async fn an_item_of_a_menu_is_chosen_once_it_is_open() {
    let behind = Behind::open("Has A Menu").await;
    let red = find(&behind.read(), "ComboBox", "Red").unwrap();
    behind.press(&red).unwrap();
    let green = until(|| find(&behind.read(), "MenuItem", "Green")).await;
    behind.press(&green).unwrap();
    until(|| (behind.app.heard() == ["Green"]).then_some(())).await;
    until(|| find(&behind.read(), "ComboBox", "Green")).await;
    behind.quit().await;
}
