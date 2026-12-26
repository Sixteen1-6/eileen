//! What comes of a text that is put into a field, while the user is at another app and has begun something
//! of their own in this one.

use eileen_platform::{Automation as _, ElementTree, PlatformError};

use super::app::until;
use super::pressing::{Behind, PRESS};

const FIELDS: &str = "fields:80,60,420,460";

/// What the app hears of the user's own field whenever the cursor leaves it.
const LEFT: &str = "Mine holds what the user has begun";

/// Where the user has the cursor from the start, with four letters marked.
const CURSOR: &str = "cursor in Mine at 5, 4";

impl Behind {
    /// What is said of a field after a text was put there.
    fn fill(
        &self,
        tree: &ElementTree,
        name: &str,
        text: &str,
    ) -> Result<(String, String), PlatformError> {
        let field = tree.nodes.iter().find(|node| node.info.name.get() == name).unwrap();
        let checked = self.mac.set_value(&field.handle, text, PRESS)?;
        let now = checked.observed.get();
        Ok((checked.kind, now.as_str().map_or_else(|| now.to_string(), str::to_owned)))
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
    // This one writes a number in its own way, and takes nothing else.
    assert_eq!(behind.fill(&tree, "Number", "1934"), Ok(holds("1,934")));
    assert_eq!(behind.fill(&tree, "Number", "a lot"), Ok(holds("")));
    assert_eq!(behind.fill(&tree, "Loudness", "45"), Ok(holds("45.0")));
    behind.app.have("cursor 0").await;
    let heard = [LEFT, "Town holds Rome", LEFT, "Number holds 1,934", LEFT, "Number holds "];
    let heard = [&heard[..], &["Loudness is at 45", CURSOR]].concat();
    assert_eq!(behind.app.heard(), heard);
    behind.quit().await;
}

#[tokio::test]
async fn what_the_user_has_written_stays() {
    let mut behind = Behind::open_with("Keeps It", &[FIELDS]).await;
    let tree = behind.read();
    let refuses = |behind: &Behind, name, text| {
        let answer = behind.fill(&tree, name, text);
        assert!(matches!(answer, Err(PlatformError::Refused { .. })), "{name}: {answer:?}");
    };
    refuses(&behind, "Letter", "Dear Ana");
    // Nobody can see what they have in there.
    refuses(&behind, "Secret", "hunter3");
    assert_eq!(behind.fill(&tree, "Note", "Buy paper"), Ok(holds("Buy paper")));
    assert_eq!(behind.fill(&tree, "Note", "Buy pens"), Ok(holds("Buy pens")));
    behind.app.have("write 0").await;
    refuses(&behind, "Note", "Buy ink");
    behind.app.have("cursor 0").await;
    assert_eq!(behind.app.heard(), [LEFT, LEFT, CURSOR]);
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
    let says = |what: &str| {
        let tree = behind.read();
        let mut names = tree.nodes.iter().map(|node| node.info.name.get());
        let now = names.find(|name| name.contains(what)).cloned();
        now.map(|now| (now, tree))
    };
    let (before, tree) = until(|| says("heard nothing")).await;
    let all = "what the user has begun, Boston, heard nothing, cursor in mine, 5, 9";
    assert_eq!(before, all);
    assert_eq!(behind.fill(&tree, "Town", "Rome"), Ok(holds("Rome")));
    let (after, _) = until(|| says("heard Rome")).await;
    assert_eq!(after, all.replace("Boston", "Rome").replace("nothing", "Rome"));
    behind.quit().await;
}
