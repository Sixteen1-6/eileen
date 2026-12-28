//! What comes of a text that is put into a field, while the user has begun something of their own in that
//! app, and is at another one if nothing else is said.

use std::sync::Arc;
use std::time::Duration;

use eileen_desktop_mac::MacInput;
use eileen_platform::{Automation as _, Deadline, ElementTree, Input as _, PlatformError};
use eileen_stdx::thread::spawn_named;

use super::app::{App, Held, until};
use super::pressing::{Behind, HANG};

const FIELDS: &str = "fields:80,60,420,460";

/// What the app hears of the user's own field whenever the cursor leaves it.
const LEFT: &str = "Mine holds what the user has begun";

/// Where the user has the cursor from the start, with four letters marked.
const CURSOR: &str = "cursor in Mine at 5, 4";

/// What else is told of a field that the user had something in.
const GONE: &[&str] = &["replaced"];

/// What was looked at after a text was put into a field, what that held then, and what else has changed.
type Came = (String, String, Vec<String>);

impl Behind {
    /// What came of a text in a field. An app has as long for it as it takes.
    fn fill(&self, tree: &ElementTree, name: &str, text: &str) -> Result<Came, PlatformError> {
        self.fill_within(HANG, tree, name, text)
    }

    fn fill_within(
        &self,
        deadline: Deadline,
        tree: &ElementTree,
        name: &str,
        text: &str,
    ) -> Result<Came, PlatformError> {
        let field = tree.nodes.iter().find(|node| node.info.name.get() == name).unwrap();
        let checked = self.mac.set_value(&field.handle, text, deadline)?;
        let observed = checked.observed.get();
        let now = observed.get("now").unwrap_or(observed);
        let now = now.as_str().map_or_else(|| now.to_string(), str::to_owned);
        let also = observed.get("also").and_then(|also| also.as_array()).into_iter().flatten();
        let also = also.filter_map(|also| also.as_str()).map(str::to_owned).collect();
        Ok((checked.kind, now, also))
    }

    /// Has the user type, in whichever app is in front, until they are let go.
    async fn types(&self) -> Held {
        let hand = self.app.hold("type");
        let is_typing = || MacInput::system().user_idle_ms().is_ok_and(|idle| idle < 100);
        until(|| is_typing().then_some(())).await;
        hand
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

fn holds(text: &str, also: &[&str]) -> Came {
    ("holds".to_owned(), text.to_owned(), also.iter().copied().map(str::to_owned).collect())
}

#[tokio::test]
async fn a_text_goes_in_as_if_it_was_typed_and_the_user_can_write_on() {
    let mut behind = Behind::open_with("Fills In", &[FIELDS]).await;
    let tree = behind.read();
    // They write something in the other app all the while.
    let hand = behind.types().await;
    assert_eq!(behind.fill(&tree, "Town", "Rome"), Ok(holds("Rome", GONE)));
    // This one writes a number in its own way, and lets nobody go on with anything else in it.
    assert_eq!(behind.fill(&tree, "Number", "1934"), Ok(holds("1,934", GONE)));
    behind.refuses(&tree, "Number", "a lot");
    assert_eq!(behind.fill(&tree, "Town", ""), Ok(holds("", &[])));
    hand.let_go().await;
    behind.app.have("cursor 0").await;
    let (town, number) = ("Town holds Rome", "Number holds 1,934");
    let first = [LEFT, town, LEFT, number, LEFT, number];
    let heard = [&first[..], &[LEFT, "Town holds ", CURSOR]].concat();
    assert_eq!(behind.app.heard(), heard);
    behind.quit().await;
}

#[tokio::test]
async fn a_slider_goes_where_it_is_put_and_its_app_hears_of_it() {
    let mut behind = Behind::open_with("Slides", &[FIELDS]).await;
    let tree = behind.read();
    assert_eq!(behind.fill(&tree, "Loudness", "45"), Ok(holds("45.0", &[])));
    assert_eq!(behind.fill(&tree, "Loudness", "120"), Ok(holds("100.0", &[])));
    let text = behind.fill(&tree, "Loudness", "loud");
    assert!(matches!(text, Err(PlatformError::Invalid { .. })), "{text:?}");
    // The cursor stays where the user has it.
    behind.app.have("cursor 0").await;
    assert_eq!(behind.app.heard(), ["Loudness is at 45", "Loudness is at 100", CURSOR]);
    behind.quit().await;
}

/// The letters that they type would go where the text goes.
#[tokio::test]
async fn in_the_app_that_the_user_is_at_a_text_waits_for_a_pause() {
    let mut behind = Behind::in_front("Is Used", &[FIELDS]).await;
    let tree = behind.read();
    let hand = behind.types().await;
    // It waits half of this for one.
    let short = Deadline::after(Duration::from_secs(4));
    let answer = behind.fill_within(short, &tree, "Town", "Rome");
    let used = "filling it in was refused: the user is typing or clicking in its app, so nothing was \
                done";
    assert_eq!(answer.map_err(|error| error.to_string()), Err(used.to_owned()));
    hand.let_go().await;
    assert_eq!(behind.fill(&tree, "Town", "Rome"), Ok(holds("Rome", GONE)));
    behind.app.have("cursor 0").await;
    assert_eq!(behind.app.heard(), [LEFT, "Town holds Rome", CURSOR]);
    // Where nobody has the cursor, it stays with the text.
    behind.app.have("leave 0").await;
    assert_eq!(behind.fill(&tree, "Town", "Oslo"), Ok(holds("Oslo", &["here"])));
    behind.app.have("cursor 0").await;
    let heard = behind.app.heard();
    assert!(heard.last().unwrap().starts_with("cursor in Town at "), "{heard:?}");
    behind.quit().await;
}

/// Two that take the cursor from each other would put it back in the wrong field, or not at all.
#[tokio::test]
async fn of_two_texts_at_once_one_waits_for_the_other() {
    let behind = Arc::new(Behind::open_with("Has Two Texts", &[FIELDS]).await);
    let tree = Arc::new(behind.read());
    // Its app lets nobody go on anywhere else for a while.
    let first = {
        let (behind, tree) = (Arc::clone(&behind), Arc::clone(&tree));
        spawn_named("number", move || behind.refuses(&tree, "Number", "a lot")).unwrap()
    };
    until(|| (behind.app.heard() == [LEFT]).then_some(())).await;
    assert_eq!(behind.fill(&tree, "Town", "Rome"), Ok(holds("Rome", GONE)));
    first.join().unwrap();
    let mut behind = Arc::into_inner(behind).unwrap();
    behind.app.have("cursor 0").await;
    let heard = [LEFT, "Number holds 7", LEFT, "Town holds Rome", CURSOR];
    assert_eq!(behind.app.heard(), heard);
    behind.quit().await;
}

/// The letters of a password would go where the text goes, and be seen there.
#[tokio::test]
async fn nothing_goes_in_while_the_user_enters_a_password_in_that_app() {
    let mut behind = Behind::open_with("Signs In", &[FIELDS, "signs:520,60,420,300"]).await;
    let (before, page) = until(|| behind.says(1, "cursor in secret")).await;
    behind.refuses(&page, "Town", "Rome");
    let tree = behind.read();
    behind.app.have("secret 0").await;
    behind.refuses(&tree, "Town", "Rome");
    behind.app.have("cursor 0").await;
    assert_eq!(behind.app.heard(), [LEFT, "cursor in Secret at 0, 7"]);
    let (after, _) = until(|| behind.says(1, "heard")).await;
    assert_eq!(after, before);
    behind.quit().await;
}

/// The same where the field for it is in a page, and the text is for another window.
#[tokio::test]
async fn nothing_goes_in_while_the_user_enters_a_password_in_a_page_of_that_app() {
    let mut behind = Behind::in_front("Signs In There", &[FIELDS, "signs:520,60,420,300"]).await;
    until(|| behind.says(1, "cursor in secret")).await;
    let tree = behind.read();
    behind.app.have("front 1").await;
    behind.refuses(&tree, "Town", "Rome");
    behind.app.have("front 0").await;
    assert_eq!(behind.fill(&tree, "Town", "Rome"), Ok(holds("Rome", GONE)));
    behind.app.have("cursor 0").await;
    assert_eq!(behind.app.heard(), [LEFT, "Town holds Rome", CURSOR]);
    behind.quit().await;
}

#[tokio::test]
async fn what_the_user_has_written_stays() {
    let mut behind = Behind::open_with("Keeps It", &[FIELDS]).await;
    let tree = behind.read();
    behind.refuses(&tree, "Letter", "Dear Ana");
    // Nobody can see what they have in there.
    behind.refuses(&tree, "Secret", "hunter3");
    assert_eq!(behind.fill(&tree, "Note", "Buy paper"), Ok(holds("Buy paper", &[])));
    assert_eq!(behind.fill(&tree, "Note", "Buy pens"), Ok(holds("Buy pens", &[])));
    behind.app.have("write 0").await;
    behind.refuses(&tree, "Note", "Buy ink");
    // The app has a sign for each name here, and nobody can tell which one that is.
    assert_eq!(behind.fill(&tree, "To", "Kim"), Ok(("answered".into(), "null".into(), vec![])));
    behind.refuses(&tree, "To", "Ana");
    behind.app.have("cursor 0").await;
    assert_eq!(behind.app.heard(), [LEFT, LEFT, LEFT, "To holds Kim", CURSOR]);
    behind.quit().await;
}

/// `TextEdit` closes a new document without a question when a program has put its text there.
#[tokio::test]
async fn a_text_that_can_be_a_document_is_left_to_the_user() {
    let app = App::open_editor("Has Documents", &[FIELDS, "form:520,60,420,300"]).await;
    let behind = Behind::beside(app).await;
    let tree = behind.read();
    behind.refuses(&tree, "Note", "Buy paper");
    assert_eq!(behind.fill(&tree, "Town", "Rome"), Ok(holds("Rome", GONE)));
    // A page hears of a text whatever its app edits.
    let (_, page) = until(|| behind.says(1, "heard nothing")).await;
    assert_eq!(behind.fill(&page, "Story", "Once"), Ok(holds("Once", &[])));
    behind.quit().await;
}

/// Each window has a cursor of its own, though `AppKit` does not say so of the fields in this one.
#[tokio::test]
async fn the_app_s_other_window_can_be_filled_in_too() {
    let mut behind = Behind::open_with("Has Two", &[FIELDS, "fields:520,60,420,460"]).await;
    let other = behind.read_in(behind.app.windows[1]);
    assert_eq!(behind.fill(&other, "Town", "Rome"), Ok(holds("Rome", GONE)));
    for order in ["cursor 1", "cursor 0"] {
        behind.app.have(order).await;
    }
    assert_eq!(behind.app.heard(), [LEFT, "Town holds Rome", CURSOR, CURSOR]);
    behind.quit().await;
}

/// `WebKit` puts a text into the field with the cursor, whichever it is meant for.
#[tokio::test]
async fn a_page_is_filled_in_and_the_user_s_own_field_stays() {
    let windows = ["writes:80,60,560,300"];
    for is_in_front in [false, true] {
        let behind = if is_in_front {
            Behind::in_front("Has A Form In Front", &windows).await
        } else {
            Behind::open_with("Has A Form", &windows).await
        };
        let says = |what: &str| behind.says(0, what);
        let has_it_back = |(now, _): &(String, ElementTree)| now.ends_with("cursor in mine, 5, 9");
        let (before, tree) = until(|| says("heard nothing")).await;
        let all = "what the user has begun, Boston, 3, heard nothing, cursor in mine, 5, 9";
        assert_eq!(before, all);
        assert_eq!(behind.fill(&tree, "Town", "Rome"), Ok(holds("Rome", GONE)));
        let (after, _) = until(|| says("heard Rome").filter(has_it_back)).await;
        let all = all.replace("Boston", "Rome");
        assert_eq!(after, all.replace("nothing", "Rome"));
        // The page lets nobody go on with anything but a number in this one.
        behind.refuses(&tree, "Count", "a lot");
        let (after, _) = until(|| says("heard 3").filter(has_it_back)).await;
        assert_eq!(after, all.replace("nothing", "3"));
        // On macOS 27 a text for an empty field goes where the cursor is.
        assert_eq!(behind.fill(&tree, "Story", "Once"), Ok(holds("Once", &[])));
        assert_eq!(behind.fill(&tree, "Town", ""), Ok(holds("", &[])));
        let (after, _) = until(|| says("begun, , 3").filter(has_it_back)).await;
        assert_eq!(after, all.replace("Rome", "").replace("nothing", ""));
        behind.quit().await;
    }
}

/// Its page has the cursor back before a text can go in, or right after that. Whichever it is, nothing
/// goes where the user writes.
#[tokio::test]
async fn a_page_that_fetches_its_cursor_keeps_what_the_user_has_begun() {
    let behind = Behind::open_with("Clings", &["clings:80,60,560,300"]).await;
    let (_, tree) = until(|| behind.says(0, "heard nothing")).await;
    let mut town = "Boston";
    for (name, text) in [("Town", "Rome"), ("Story", "Once"), ("Town", "Oslo"), ("Story", "Twice")]
    {
        let answer = behind.fill(&tree, name, text);
        match &answer {
            Ok((kind, now, _)) if kind == "holds" && now == text => {
                town = if name == "Town" { text } else { town };
            }
            Err(PlatformError::Refused { .. }) => {}
            _ => panic!("{name}: {answer:?}"),
        }
        let stays = format!("what the user has begun, {town}, 3, ");
        let is_as_before = |now: &str| now.starts_with(&stays) && now.contains("cursor in mine, ");
        until(|| behind.says(0, "heard").filter(|(now, _)| is_as_before(now))).await;
    }
    behind.quit().await;
}

/// All of such a page can be written in, and it has no field for that.
#[tokio::test]
async fn above_a_letter_the_user_can_write_on_in_it() {
    let mut behind = Behind::in_front("Writes A Letter", &["letter:80,60,560,400"]).await;
    let (_, tree) = until(|| behind.says(0, "Dear Kim")).await;
    behind.app.have("letter 0").await;
    assert_eq!(behind.fill(&tree, "Subject", "Lunch"), Ok(holds("Lunch", &[])));
    behind.app.have("letter 0").await;
    assert_eq!(behind.app.heard(), ["cursor in the letter: true, Kim"; 2]);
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
    assert_eq!(behind.fill(&tree, "Town", "Rome"), Ok(holds("Rome", GONE)));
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
    let mut behind = Behind::in_front("Has An Address", &["address:80,60,560,400"]).await;
    let (_, tree) = until(|| behind.says(0, "heard nothing")).await;
    assert_eq!(behind.fill(&tree, "Town", "Rome"), Ok(holds("Rome", GONE)));
    let (after, _) = until(|| behind.says(0, "heard Rome")).await;
    assert!(after.ends_with("cursor in nobody, 0, 0"), "{after}");
    behind.app.have("cursor 0").await;
    assert_eq!(behind.app.heard(), [CURSOR]);
    behind.quit().await;
}
