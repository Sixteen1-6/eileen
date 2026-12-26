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

/// An app with things to press, behind another one that the user is at.
struct Behind {
    app: App,
    used: App,
    mac: MacAutomation,
}

impl Behind {
    async fn open(name: &str) -> Self {
        let app = App::open(name, &["presses:80,60,420,620"]).await;
        let used = App::open("Used", &["window:300,200,500,400"]).await;
        Self { app, used, mac: MacAutomation::system() }
    }

    fn read(&self) -> ElementTree {
        self.read_in(self.app.windows[0])
    }

    fn read_in(&self, hwnd: i64) -> ElementTree {
        self.mac.tree(hwnd, WHOLE, Deadline::UIA).unwrap()
    }

    /// What is in a window that it has opened since.
    async fn read_new(&self, title: &str) -> ElementTree {
        let is_it = |window: &WindowInfo| window.title.get() == title;
        let hwnd = until(|| of(&self.app).into_iter().find(is_it).map(|window| window.hwnd)).await;
        self.read_in(hwnd)
    }

    /// What a press shows, and whether the element is on then.
    fn press(&self, element: &ElementHandle) -> Result<(String, Option<bool>), PlatformError> {
        let checked = self.mac.invoke(element, PRESS)?;
        Ok((checked.kind, checked.observed.get().as_bool()))
    }

    async fn quit(self) {
        assert_eq!(front(), Some(WindowRef { hwnd: self.used.windows[0], pid: self.used.pid }));
        self.used.quit().await;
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
    // A row of a list answers no click, and is chosen by one.
    let text = find(&tree, "Text", "Row 1").unwrap();
    let text = tree.nodes.iter().find(|node| node.handle == text).unwrap();
    let around = |parent: Option<u32>| &tree.nodes[usize::try_from(parent.unwrap()).unwrap()];
    let mut row = around(text.parent);
    while row.info.control_type != "DataItem" {
        row = around(row.parent);
    }
    assert_eq!(behind.press(&row.handle), Ok(saw("is_on", Some(true))));
    let grey = press("Button", "Delete");
    assert!(matches!(grey, Err(PlatformError::Refused { .. })), "{grey:?}");
    assert_eq!(behind.app.heard(), ["Save", "Remember me", "Remember me", "Row 1"]);
    behind.quit().await;
}

/// It says of itself all that it said before, and would do what it did.
#[tokio::test]
async fn what_an_app_has_taken_out_of_its_window_is_gone() {
    let mut behind = Behind::open("Takes It Out").await;
    let tree = behind.read();
    let save = find(&tree, "Button", "Save").unwrap();
    let elements = [save.clone(), find(&tree, "CheckBox", "Remember me").unwrap()];
    let names = |behind: &Behind| {
        let now = behind.mac.refresh(&elements, PRESS).unwrap().into_iter();
        now.map(|info| info.map(|info| info.name.into_inner())).collect::<Vec<_>>()
    };
    assert_eq!(names(&behind), [Some("Save".to_owned()), Some("Remember me".to_owned())]);
    behind.app.have("take 0").await;
    assert_eq!(names(&behind), [None, Some("Remember me".to_owned())]);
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
    let from = system().mono();
    assert_eq!(press("Wait"), Ok(saw("begun", None)));
    let took = Duration::from_nanos(system().mono().0 - from.0);
    assert!(took < Duration::from_millis(1_900), "{took:?}");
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
    let unknown = behind.press(&sleep);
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
