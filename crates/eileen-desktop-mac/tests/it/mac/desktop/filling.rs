//! What comes of a text that is put into a field, while the user is at another app and has begun something
//! of their own in this one.

use eileen_platform::{Automation as _, ElementTree, PlatformError};

use super::app::{App, until};
use super::pressing::{Behind, HANG};

const FIELDS: &str = "fields:80,60,420,460";

/// What the app hears of the user's own field whenever the cursor leaves it.
const LEFT: &str = "Mine holds what the user has begun";

/// Where the user has the cursor from the start, with four letters marked.
const CURSOR: &str = "cursor in Mine at 5, 4";

impl Behind {
    /// What is said of a field after a text was put there. An app has as long for it as it takes.
    fn fill(
        &self,
        tree: &ElementTree,
        name: &str,
        text: &str,
    ) -> Result<(String, String), PlatformError> {
        let field = tree.nodes.iter().find(|node| node.info.name.get() == name).unwrap();
        let checked = self.mac.set_value(&field.handle, text, HANG)?;
        let now = checked.observed.get();
        Ok((checked.kind, now.as_str().map_or_else(|| now.to_string(), str::to_owned)))
    }

    /// What the page in one of the windows says of its fields, once this is in it.
    fn says(&self, window: usize, what: &str) -> Option<(String, ElementTree)> {
        let tree = self.read_in(self.app.windows[window]);
        let mut names = tree.nodes.iter().map(|node| node.info.name.get());
        let now = names.find(|name| name.contains(what)).cloned();
        now.map(|now| (now, tree))
    }

    fn refuses(&self, tree: &ElementTree, name: &str, text: &str) {
        let answer = self.fill(tree, name, text);
        assert!(matches!(answer, Err(PlatformError::Refused { .. })), "{name}: {answer:?}");
    }
}

fn holds(text: &str) -> (String, String) {
    ("holds".to_owned(), text.to_owned())
}

#[tokio::test]
async fn a_text_goes_in_as_if_it_was_typed_and_the_user_can_write_on() {
    let mut behind = Behind::open_with("Fills In", &[FIELDS]).await;
    let tree = behind.read();
    assert_eq!(behind.fill(&tree, "Town", "Rome"), Ok(holds("Rome")));
    // This one writes a number in its own way, and lets nobody go on with anything else in it.
    assert_eq!(behind.fill(&tree, "Number", "1934"), Ok(holds("1,934")));
    behind.refuses(&tree, "Number", "a lot");
    assert_eq!(behind.fill(&tree, "Loudness", "45"), Ok(holds("45.0")));
    behind.app.have("cursor 0").await;
    let number = "Number holds 1,934";
    let heard = [LEFT, "Town holds Rome", LEFT, number, LEFT, number, "Loudness is at 45", CURSOR];
    assert_eq!(behind.app.heard(), heard);
    behind.quit().await;
}

#[tokio::test]
async fn what_the_user_has_written_stays() {
    let mut behind = Behind::open_with("Keeps It", &[FIELDS]).await;
    let tree = behind.read();
    behind.refuses(&tree, "Letter", "Dear Ana");
    // Nobody can see what they have in there.
    behind.refuses(&tree, "Secret", "hunter3");
    assert_eq!(behind.fill(&tree, "Note", "Buy paper"), Ok(holds("Buy paper")));
    assert_eq!(behind.fill(&tree, "Note", "Buy pens"), Ok(holds("Buy pens")));
    behind.app.have("write 0").await;
    behind.refuses(&tree, "Note", "Buy ink");
    behind.app.have("cursor 0").await;
    assert_eq!(behind.app.heard(), [LEFT, LEFT, CURSOR]);
    behind.quit().await;
}

/// `TextEdit` closes a new document without a question when a program has put its text there.
#[tokio::test]
async fn a_text_that_can_be_a_document_is_left_to_the_user() {
    let app = App::open_editor("Has Documents", &[FIELDS, "form:520,60,420,300"]).await;
    let behind = Behind::beside(app).await;
    let tree = behind.read();
    behind.refuses(&tree, "Note", "Buy paper");
    assert_eq!(behind.fill(&tree, "Town", "Rome"), Ok(holds("Rome")));
    // A page hears of a text whatever its app edits.
    let (_, page) = until(|| behind.says(1, "heard nothing")).await;
    assert_eq!(behind.fill(&page, "Story", "Once"), Ok(holds("Once")));
    behind.quit().await;
}

/// `AppKit` does not say of a field there whether it has the cursor.
#[tokio::test]
async fn the_app_s_other_window_can_be_filled_in_too() {
    let mut behind = Behind::open_with("Has Two", &[FIELDS, "fields:520,60,420,460"]).await;
    let other = behind.read_in(behind.app.windows[1]);
    assert_eq!(behind.fill(&other, "Town", "Rome"), Ok(holds("Rome")));
    behind.app.have("cursor 0").await;
    assert_eq!(behind.app.heard().last().unwrap(), CURSOR);
    behind.quit().await;
}

/// `WebKit` puts a text into the field with the cursor, whichever it is meant for.
#[tokio::test]
async fn a_page_is_filled_in_and_the_user_s_own_field_stays() {
    let behind = Behind::open_with("Has A Form", &["writes:80,60,560,300"]).await;
    let says = |what: &str| behind.says(0, what);
    let (before, tree) = until(|| says("heard nothing")).await;
    let all = "what the user has begun, Boston, 3, heard nothing, cursor in mine, 5, 9";
    assert_eq!(before, all);
    assert_eq!(behind.fill(&tree, "Town", "Rome"), Ok(holds("Rome")));
    let (after, _) = until(|| says("heard Rome")).await;
    let all = all.replace("Boston", "Rome");
    assert_eq!(after, all.replace("nothing", "Rome"));
    // The page lets nobody go on with anything but a number in this one.
    behind.refuses(&tree, "Count", "a lot");
    let has_it_back = |(now, _): &(String, ElementTree)| now.ends_with("cursor in mine, 5, 9");
    let (after, _) = until(|| says("heard 3").filter(has_it_back)).await;
    assert_eq!(after, all.replace("nothing", "3"));
    behind.quit().await;
}

/// Each page has a cursor of its own, and hears of a text once that has left the field.
#[tokio::test]
async fn a_page_where_nobody_has_begun_hears_of_the_text_too() {
    let windows = ["writes:80,60,560,300", "form:80,400,560,300"];
    let behind = Behind::open_with("Has Two Forms", &windows).await;
    let (before, tree) = until(|| behind.says(1, "heard nothing")).await;
    let all = ", Boston, 3, heard nothing, cursor in nobody, 0, 0";
    assert_eq!(before, all);
    assert_eq!(behind.fill(&tree, "Town", "Rome"), Ok(holds("Rome")));
    let (after, _) = until(|| behind.says(1, "heard Rome")).await;
    assert_eq!(after, all.replace("Boston", "Rome").replace("nothing", "Rome"));
    let (other, _) = until(|| behind.says(0, "heard")).await;
    let all = "what the user has begun, Boston, 3, heard nothing, cursor in mine, 5, 9";
    assert_eq!(other, all);
    behind.quit().await;
}

/// As in a browser while the user writes an address.
#[tokio::test]
async fn a_page_is_filled_in_under_the_field_that_the_user_is_in() {
    let mut behind = Behind::open_with("Has An Address", &["address:80,60,560,400"]).await;
    let (_, tree) = until(|| behind.says(0, "heard nothing")).await;
    assert_eq!(behind.fill(&tree, "Town", "Rome"), Ok(holds("Rome")));
    let (after, _) = until(|| behind.says(0, "heard Rome")).await;
    assert!(after.ends_with("cursor in nobody, 0, 0"), "{after}");
    behind.app.have("cursor 0").await;
    assert_eq!(behind.app.heard(), [CURSOR]);
    behind.quit().await;
}
