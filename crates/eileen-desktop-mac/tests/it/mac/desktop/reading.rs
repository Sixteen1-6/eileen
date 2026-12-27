//! What is in a window, against one that has a control of each kind and a long list.

use eileen_contracts::desktop::Rect;
use eileen_desktop_mac::MacAutomation;
use eileen_platform::{Automation as _, Deadline, ElementTree, PlatformError, TreeLimits};

use super::app::{App, until};

const WHOLE: TreeLimits = TreeLimits { max_depth: 64, max_nodes: 2_000 };

fn read(mac: &MacAutomation, app: &App) -> Result<ElementTree, PlatformError> {
    mac.tree(app.windows[0], WHOLE, Deadline::UIA)
}

/// The names of the elements of a type, each with what can be done with it.
fn those<'a>(tree: &'a ElementTree, control_type: &str) -> Vec<(&'a str, Vec<&'a str>)> {
    let infos = tree.nodes.iter().map(|node| &node.info);
    infos
        .filter(|info| info.control_type == control_type)
        .map(|info| {
            let patterns = info.patterns.iter().map(String::as_str).collect();
            (info.name.get().as_str(), patterns)
        })
        .collect()
}

/// The types of the lists that say that they have some.
fn with_rows_out_of_sight(tree: &ElementTree) -> Vec<&str> {
    let infos = tree.nodes.iter().map(|node| &node.info);
    let hides = |pattern: &String| pattern == "ItemContainer";
    let infos = infos.filter(|info| info.patterns.iter().any(hides));
    infos.map(|info| info.control_type.as_str()).collect()
}

/// The rows that a read has, by their numbers.
fn rows(tree: &ElementTree) -> Vec<u32> {
    let texts = those(tree, "Text").into_iter();
    texts.filter_map(|(name, _)| name.strip_prefix("Row ")?.parse().ok()).collect()
}

/// What is in a field can be a letter, or a password that its app forgot to hide.
#[tokio::test]
async fn a_window_s_controls_are_read_and_not_what_is_in_them() {
    let app = App::open("Filled In", &["controls:100,80,500,560"]).await;
    let mac = MacAutomation::system();
    let tree = read(&mac, &app).unwrap();
    assert_eq!(those(&tree, "Window"), [("controls", vec![])]);
    assert_eq!(those(&tree, "Button"), [("Save", vec!["Invoke"]), ("Delete", vec![])]);
    assert_eq!(those(&tree, "CheckBox"), [("Remember me", vec!["Toggle"])]);
    for text in ["Total: 5", "notes.txt"] {
        assert!(those(&tree, "Text").contains(&(text, vec![])), "{text}");
    }
    let fields = [("Town", vec!["Value"]), ("Street", vec!["Value"]), ("Password", vec![])];
    assert_eq!(those(&tree, "Edit"), [&fields[..], &[("Terms", vec![])]].concat());
    assert_eq!(those(&tree, "ComboBox"), [("Red", vec!["ExpandCollapse"])]);
    assert_eq!(those(&tree, "Slider"), [("Loudness", vec!["RangeValue"])]);
    let infos = || tree.nodes.iter().map(|node| &node.info);
    let unread = ["Boston", "Elm", "hunter2", "reserved", "Green"];
    assert!(!infos().any(|info| unread.iter().any(|text| info.name.get().contains(text))));
    let passwords = infos().filter(|info| info.is_password).map(|info| info.name.get().as_str());
    assert_eq!(passwords.collect::<Vec<_>>(), ["Password"]);
    let ids = infos().filter_map(|info| info.automation_id.as_ref());
    assert!(ids.map(|id| id.get().as_str()).any(|id| id == "save-button"));
    assert_eq!(tree.nodes[0].info.rect, Rect { x: 100, y: 80, w: 500, h: 560 });
    let save = infos().find(|info| info.name.get() == "Save").unwrap().rect;
    assert!(save.x > 100 && save.y > 80 && (20..200).contains(&save.w), "{save:?}");
    // The same elements have the same handles, by which a later call names them.
    let handles =
        |tree: &ElementTree| tree.nodes.iter().map(|node| node.handle.clone()).collect::<Vec<_>>();
    assert_eq!(handles(&read(&mac, &app).unwrap()), handles(&tree));
    app.quit().await;
}

#[tokio::test]
async fn of_a_long_list_the_rows_in_sight_are_read() {
    let mut app = App::open("Long List", &["controls:100,80,500,560"]).await;
    let mac = MacAutomation::system();
    let tree = read(&mac, &app).unwrap();
    assert_eq!(those(&tree, "HeaderItem").first().map(|(name, _)| *name), Some("Name"));
    let first = rows(&tree);
    assert!((2..20).contains(&first.len()) && !tree.truncated, "{first:?}");
    assert_eq!(with_rows_out_of_sight(&tree), ["Table"]);
    assert_eq!(first, (0..20).take(first.len()).collect::<Vec<_>>());
    assert!(those(&tree, "DataItem").iter().all(|(_, patterns)| patterns == &["SelectionItem"]));
    let few = TreeLimits { max_nodes: 5, ..WHOLE };
    let few = mac.tree(app.windows[0], few, Deadline::UIA).unwrap();
    assert_eq!((few.nodes.len(), few.truncated), (5, true));
    assert_eq!(few.nodes.iter().filter(|node| node.parent.is_none()).count(), 1);
    app.have("scroll 500").await;
    let later =
        until(|| Some(rows(&read(&mac, &app).unwrap())).filter(|rows| rows != &first)).await;
    assert!(later.contains(&500) && !later.contains(&0) && later.len() < 20, "{later:?}");
    app.quit().await;
}

/// Such a list has no rows, and says which of all that it holds is in sight.
#[tokio::test]
async fn of_many_tiles_those_in_sight_are_read() {
    let app = App::open("Many Tiles", &["tiles:100,80,500,400"]).await;
    let tree = read(&MacAutomation::system(), &app).unwrap();
    let names = tree.nodes.iter().map(|node| node.info.name.get());
    let tiles: Vec<_> = names.filter(|name| name.starts_with("Tile")).collect();
    assert!((4..200).contains(&tiles.len()) && !tree.truncated, "{tiles:?}");
    assert_eq!(with_rows_out_of_sight(&tree), ["List"]);
    app.quit().await;
}

/// `WebKit` puts a page into its window only once somebody has asked for it, which can take longer than
/// anybody waits. A read without the page has to say that there is more.
#[tokio::test]
async fn a_page_is_waited_for() {
    let app = App::open("A Page", &["page:100,120,500,400"]).await;
    let mac = MacAutomation::system();
    let tree = until(|| {
        let tree = read(&mac, &app).unwrap();
        let has_page = !those(&tree, "Document").is_empty();
        assert!(has_page != tree.truncated, "{tree:?}");
        has_page.then_some(tree)
    })
    .await;
    assert_eq!(those(&tree, "Document"), [("Order", vec![])]);
    assert_eq!(those(&tree, "Button"), [("Order", vec!["Invoke"])]);
    let texts = those(&tree, "Text");
    assert!(
        ["Order something", "Pens"].iter().all(|text| texts.contains(&(text, vec![]))),
        "{texts:?}"
    );
    // The dot in front of an item is a part of its text on macOS 27.
    assert_eq!(those(&tree, "ListItem"), [("Paper", vec![])]);
    // Of its rows one does something on a click, and none can be chosen.
    let rows = those(&tree, "DataItem").into_iter().map(|(_, patterns)| patterns);
    assert_eq!(rows.collect::<Vec<_>>(), [vec![], vec!["Invoke"]]);
    app.quit().await;
}

#[tokio::test]
async fn a_window_that_cannot_be_read_is_an_error() {
    let mut app =
        App::open("Not Read", &["window:100,120,500,400", "window:160,180,500,400"]).await;
    let mac = MacAutomation::system();
    assert_eq!(read(&mac, &app).unwrap().nodes.first().map(|node| node.parent), Some(None));
    app.have("close 0").await;
    let is_gone = |read| matches!(read, Err(PlatformError::NotFound { .. }));
    until(|| is_gone(read(&mac, &app)).then_some(())).await;
    app.hang(4).await;
    let hangs = mac.tree(app.windows[1], WHOLE, Deadline::UIA);
    assert!(matches!(hangs, Err(PlatformError::DeadlineExceeded { .. })), "{hangs:?}");
    app.quit().await;
}
