use serde_json::{Value, json};

use super::{
    BadArgument, Current, Hello, LoadProject, Method, Names, ProjectsRecent, SetTimeline,
    Timelines, Version, line,
};
use crate::resolve::bridge::{Failure, MAX_ARG_CHARS, MAX_MESSAGE_CHARS};

/// What a request reads from a result.
pub(super) fn read<M: Method>(request: &M, result: Value) -> Result<M::Reply, Failure> {
    request.read(Ok(result))
}

/// A request's line, and how many seconds it has.
type Sent = (String, u64);

pub(super) fn sent<M: Method>(request: &M) -> Sent {
    (line(request).unwrap(), M::TIME_NS / 1_000_000_000)
}

/// Checks that each request is the line and has the seconds beside it.
pub(super) fn assert_sent(requests: &[(Sent, (&str, u64))]) {
    for ((line, seconds), expected) in requests {
        assert_eq!((line.as_str(), *seconds), *expected);
    }
}

pub(super) fn names(names: &[&str], current: Option<&str>) -> Names {
    Names {
        names: names.iter().map(|name| (*name).to_owned()).collect(),
        current: current.map(str::to_owned),
    }
}

fn load(name: &str) -> LoadProject {
    LoadProject { name: name.to_owned() }
}

fn switch(name: &str) -> SetTimeline {
    SetTimeline { name: name.to_owned() }
}

#[test]
fn each_request_is_one_line_with_a_time_limit() {
    assert_sent(&[
        (sent(&Hello), ("hello", 5)),
        (sent(&ProjectsRecent), ("projects_recent", 10)),
        (sent(&load("Jo\u{e3}o's 30th")), ("load_project\tJo\u{e3}o's 30th", 60)),
        (sent(&Timelines), ("timelines", 10)),
        (sent(&switch("Cut 1")), ("set_timeline\tCut 1", 10)),
    ]);
}

#[test]
fn an_argument_that_would_break_the_line_is_not_sent() {
    for name in ["", "a\tb", "a\nb", "a\rb", "a\u{0}b", "a\u{85}b"] {
        assert_eq!(line(&load(name)), Err(BadArgument::Text), "{name:?}");
    }
    let longest = "\u{e9}".repeat(MAX_ARG_CHARS);
    assert!(line(&load(&longest)).is_ok());
    assert_eq!(line(&load(&format!("{longest}e"))), Err(BadArgument::Text));
}

#[test]
fn each_result_is_read() {
    let version = Version { version: "21.0.1.11".to_owned() };
    assert_eq!(read(&Hello, json!({ "version": "21.0.1.11" })), Ok(version));
    let two = json!({ "names": ["Cut 1", "Cut 2"], "current": "Cut 2", "new": "ignored" });
    assert_eq!(read(&Timelines, two), Ok(names(&["Cut 1", "Cut 2"], Some("Cut 2"))));
    let none_current = json!({ "names": ["Cut 1"], "current": null });
    assert_eq!(read(&Timelines, none_current), Ok(names(&["Cut 1"], None)));
    // The project behind the Project Manager was never saved, so it is not among the others.
    let unsaved = json!({ "names": ["Holiday"], "current": "Untitled Project" });
    assert_eq!(read(&ProjectsRecent, unsaved), Ok(names(&["Holiday"], Some("Untitled Project"))));
}

#[test]
fn a_change_counts_only_when_resolve_shows_it() {
    let current = |name: &str| json!({ "current": name });
    let shown = |name: &str| Ok(Current { current: name.to_owned() });
    assert_eq!(read(&load("Holiday"), current("Holiday")), shown("Holiday"));
    assert_eq!(read(&load("Holiday"), current("Untitled Project")), Err(Failure::Unconfirmed));
    assert_eq!(read(&switch("Cut 2"), current("Cut 2")), shown("Cut 2"));
    assert_eq!(read(&switch("Cut 2"), current("Cut 1")), Err(Failure::Unconfirmed));
}

#[test]
fn an_empty_list_may_come_as_an_empty_map() {
    for empty in [json!([]), json!({})] {
        assert_eq!(read(&Timelines, json!({ "names": empty })), Ok(names(&[], None)));
    }
    // A list that is missing is not taken for one with nothing in it.
    for broken in [json!({}), json!({ "names": null }), json!({ "names": { "1": "Cut 1" } })] {
        let read = read(&Timelines, broken);
        assert!(matches!(read, Err(Failure::Unreadable(_))), "{read:?}");
    }
}

#[test]
fn a_result_of_another_shape_is_unreadable() {
    let results = [
        read(&Hello, json!({})).map(drop),
        read(&Hello, json!({ "version": 21 })).map(drop),
        read(&Hello, json!("21.0.1")).map(drop),
        // The reason repeats what stands there, of which only so much is kept.
        read(&Timelines, json!({ "names": "x".repeat(2_000) })).map(drop),
    ];
    for result in results {
        let Err(Failure::Unreadable(why)) = result else { panic!("{result:?}") };
        assert!((1..=MAX_MESSAGE_CHARS).contains(&why.chars().count()), "{why}");
    }
    // What failed before it was read stays what it was.
    assert_eq!(Hello.read(Err(Failure::TimedOut)), Err(Failure::TimedOut));
}
