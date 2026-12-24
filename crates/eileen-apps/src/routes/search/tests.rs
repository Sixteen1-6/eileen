use proptest::prelude::*;
use serde_json::{Value, json};

use super::{Lookup, MAX_PAGES, MAX_PER_PUBLISHER, MAX_SERVERS, Search};
use crate::routes::registry::{PAGE_SIZE, RegistryReplyError};
use crate::routes::vendors::AppVendors;

/// An entry with an npm package.
fn entry(name: &str, title: &str, description: &str) -> Value {
    json!({
        "server": {
            "name": name,
            "version": "1.0.0",
            "title": title,
            "description": description,
            "packages": [{ "registryType": "npm", "identifier": "a-server", "version": "1.0.0" }]
        },
        "_meta": { "io.modelcontextprotocol.registry/official": { "status": "active" } }
    })
}

/// The same entry, which only runs on its publisher's machine.
fn remote(name: &str, title: &str, description: &str) -> Value {
    let mut remote = entry(name, title, description);
    remote["server"].as_object_mut().unwrap().remove("packages");
    remote
}

fn page(entries: &[Value], cursor: Option<&str>) -> Vec<u8> {
    json!({ "servers": entries, "metadata": { "nextCursor": cursor } }).to_string().into_bytes()
}

/// The lookup of `app` when the registry lists `entries`, in pages as long as the ones it gives.
fn look_up(app: &str, entries: &[Value]) -> Lookup {
    let vendors = AppVendors::builtin().unwrap();
    let mut search = Search::new(app, &vendors).unwrap();
    let mut pages = entries.chunks(PAGE_SIZE).peekable();
    while search.next_page().is_some() {
        let entries = pages.next().unwrap_or_default();
        search.read_page(&page(entries, pages.peek().map(|_| "more"))).unwrap();
    }
    search.finish().unwrap()
}

fn names(lookup: &Lookup) -> Vec<&str> {
    lookup.output.servers.iter().map(|server| server.name.get().as_str()).collect()
}

#[test]
fn only_entries_about_the_app_are_kept() {
    let lookup = look_up(
        "resolve",
        &[
            entry("ai.anha/resolver", "", "Resolve @handles to identities."),
            entry("com.example/dns", "Name Resolver", "Resolves names, and resolves them fast."),
            entry("com.resolve-labs/notes", "Notes", "Keeps notes."),
            entry("com.example/davinci", "Resolve", "Colour for DaVinci users, and Resolve too."),
            entry("com.example/editor", "", "Edits video in DaVinci Resolve."),
            entry("com.example/grader", "DAVINCI-RESOLVE grader", ""),
            entry("com.example/entity_resolve", "", "Matches company records."),
            entry("no publisher", "", "Edits video in DaVinci Resolve."),
        ],
    );
    assert_eq!(
        names(&lookup),
        ["com.example/editor", "com.example/grader", "com.example/entity_resolve"],
        "a name in the text, else the key as a word of the server's own name"
    );
    assert_eq!((lookup.dropped, lookup.whole), (5, true));
}

#[test]
fn an_app_whose_name_is_a_word_is_told_by_its_whole_name() {
    let lookup = look_up(
        "word",
        &[
            entry("com.example/keywords", "Keywords", "Every word counts."),
            entry("com.example/word-count", "", "Counts what you wrote."),
            entry("com.example/keyword-docs", "", "Writes Microsoft Word documents."),
            entry("com.example/passwords", "", "Locks a Word (.docx) file."),
        ],
    );
    assert_eq!(
        names(&lookup),
        ["com.example/keyword-docs", "com.example/passwords", "com.example/word-count"]
    );
}

#[test]
fn an_app_without_a_maker_on_file_goes_by_its_key() {
    let lookup = look_up(
        "visual-studio-code",
        &[
            entry("com.example/studio", "Studio", "Code for a visual studio."),
            entry("com.example/visual-studio-code-tasks", "", "Runs tasks."),
            entry("com.example/tasks", "", "Runs tasks in Visual Studio Code."),
        ],
    );
    assert_eq!(names(&lookup), ["com.example/tasks", "com.example/visual-studio-code-tasks"]);
}

#[test]
fn the_best_fit_comes_first() {
    let about = "Drives DaVinci Resolve.";
    let mut deprecated = entry("com.a/deprecated", "", about);
    deprecated["_meta"]["io.modelcontextprotocol.registry/official"]["status"] =
        json!("deprecated");
    let mut container = entry("com.b/container", "", about);
    container["server"]["packages"][0]["registryType"] = json!("oci");
    let lookup = look_up(
        "resolve",
        &[
            deprecated,
            container,
            remote("com.c/remote", "", about),
            remote("com.d/resolve-remote", "", ""),
            entry("com.e/resolve", "", ""),
            entry("com.f/first", "", about),
            entry("com.g/second", "", about),
            entry("com.h/resolve", "", about),
            remote("com.blackmagicdesign/colour", "", "Colour science for Resolve."),
            remote("com.blackmagicdesign/resolve-studio", "", about),
        ],
    );
    assert_eq!(
        names(&lookup),
        [
            "com.blackmagicdesign/resolve-studio",
            "com.blackmagicdesign/colour",
            "com.h/resolve",
            "com.f/first",
            "com.g/second",
            "com.a/deprecated",
            "com.b/container",
            "com.c/remote",
            "com.e/resolve",
            "com.d/resolve-remote",
        ],
        "the maker's, then those whose text names the app, installable ones first, then by \
         name, and the registry's order among equals"
    );
}

#[test]
fn each_page_is_asked_for_after_the_last_up_to_a_limit() {
    let first = "https://registry.modelcontextprotocol.io/v0.1/servers?search=resolve&version=latest&limit=100";
    let vendors = AppVendors::builtin().unwrap();
    let mut search = Search::new("resolve", &vendors).unwrap();
    let mut asked = Vec::new();
    while let Some(url) = search.next_page() {
        asked.push(url.as_str().to_owned());
        let nth = asked.len();
        let name = format!("com.example{nth}/resolve");
        let cursor = format!("{name}:1.0.0");
        search.read_page(&page(&[entry(&name, "", "")], Some(&cursor))).unwrap();
    }
    let after = |nth| format!("{first}&cursor=com.example{nth}%2Fresolve%3A1.0.0");
    let expected: Vec<_> =
        std::iter::once(first.to_owned()).chain((1..MAX_PAGES).map(after)).collect();
    assert_eq!(asked, expected);
    let lookup = search.finish().unwrap();
    assert_eq!((lookup.output.servers.len(), lookup.whole), (MAX_PAGES, true), "all it may read");
}

#[test]
fn a_lookup_cut_short_gives_what_it_read_and_says_so() {
    let vendors = AppVendors::builtin().unwrap();
    let mut search = Search::new("resolve", &vendors).unwrap();
    let first = [entry("com.example/resolve", "", "")];
    search.read_page(&page(&first, Some("com.example/resolve:1.0.0"))).unwrap();
    let second = search.next_page().cloned();
    assert_eq!(search.read_page(b"{\"servers\":7}"), Err(RegistryReplyError::NoServers));
    assert_eq!(search.next_page().cloned(), second, "the page is still to be read");
    let lookup = search.finish().unwrap();
    assert_eq!((names(&lookup), lookup.whole), (vec!["com.example/resolve"], false));
}

#[test]
fn a_lookup_that_read_nothing_gives_nothing() {
    let vendors = AppVendors::builtin().unwrap();
    let mut search = Search::new("resolve", &vendors).unwrap();
    assert!(search.read_page(b"<html>502 Bad Gateway</html>").is_err());
    assert_eq!(search.finish(), None, "not the same as a registry without a server for the app");
    let none = look_up("resolve", &[]);
    assert_eq!((none.output.servers.len(), none.dropped, none.whole), (0, 0, true));
}

#[test]
fn a_cursor_that_cannot_be_followed_cuts_the_lookup_short() {
    let vendors = AppVendors::builtin().unwrap();
    let mut search = Search::new("resolve", &vendors).unwrap();
    let first = [entry("com.example/resolve", "", "")];
    search.read_page(&page(&first, Some(&"x".repeat(5_000)))).unwrap();
    assert_eq!(search.next_page(), None);
    let lookup = search.finish().unwrap();
    assert_eq!((names(&lookup), lookup.whole), (vec!["com.example/resolve"], false));
}

#[test]
fn the_makers_other_servers_are_left_out() {
    let lookup = look_up(
        "word",
        &[
            entry("com.microsoft/password-reset", "Password reset", "Resets a sign-in."),
            entry("com.microsoft/wordpress-hosting", "", "Hosts WordPress."),
            remote("com.microsoft/wordserver", "Word", "Edits documents."),
            entry("com.example/word-writer", "", "Writes Microsoft Word documents."),
        ],
    );
    assert_eq!(names(&lookup), ["com.microsoft/wordserver", "com.example/word-writer"]);
}

#[test]
fn one_publisher_cannot_fill_the_list() {
    let mut listed: Vec<_> = (0..MAX_SERVERS)
        .map(|i| entry(&format!("com.crowd/resolve-{i:02}"), "", "For DaVinci Resolve."))
        .collect();
    listed.push(entry("io.github.someone/editor", "", "Edits in DaVinci Resolve."));
    let lookup = look_up("resolve", &listed);
    let names = names(&lookup);
    assert_eq!(names.len(), MAX_PER_PUBLISHER + 1);
    assert_eq!(names.last(), Some(&"io.github.someone/editor"));
    assert_eq!(lookup.dropped, MAX_SERVERS - MAX_PER_PUBLISHER);
}

#[test]
fn a_server_listed_twice_is_returned_once() {
    let server = entry("com.example/resolve", "", "");
    let mut twice = vec![server.clone(), server.clone()];
    twice.extend((0..PAGE_SIZE).map(|i| entry(&format!("com.example/x{i}"), "", "")));
    twice.push(server);
    let lookup = look_up("resolve", &twice);
    assert_eq!(names(&lookup), ["com.example/resolve"]);
    assert_eq!(lookup.dropped, PAGE_SIZE + 2);
}

#[test]
fn a_lookup_returns_a_bounded_number_of_entries() {
    let many: Vec<_> =
        (0..MAX_SERVERS + 5).map(|i| entry(&format!("com.example{i}/resolve"), "", "")).collect();
    let lookup = look_up("resolve", &many);
    assert_eq!((lookup.output.servers.len(), lookup.dropped), (MAX_SERVERS, 5));
}

#[test]
fn a_key_the_registry_cannot_be_asked_for_starts_no_lookup() {
    let vendors = AppVendors::builtin().unwrap();
    for key in ["", "vs", "Resolve", "résolve", "a b c", "resolve&limit=1", "resolve\n"] {
        assert!(Search::new(key, &vendors).is_none(), "{key:?}");
    }
    assert!(Search::new(&"x".repeat(65), &vendors).is_none(), "too long");
    for key in ["vim", "7-zip", "visual-studio-code", &"x".repeat(64)] {
        assert!(Search::new(key, &vendors).is_some(), "{key:?}");
    }
    let nothing = look_up("---", &[entry("com.example/a---b", "", "Anything.")]);
    assert!(nothing.output.servers.is_empty(), "a key without a word in it is in nothing");
}

proptest! {
    #[test]
    fn the_right_server_is_first_wherever_it_is_listed(
        others in 0..3 * PAGE_SIZE,
        at in any::<proptest::sample::Index>(),
    ) {
        let mut listed: Vec<_> = (0..others)
            .map(|i| match i % 3 {
                0 => entry(&format!("com.example/resolver-{i}"), "", "Resolves names."),
                1 => entry(&format!("com.example/resolve-{i}"), "", "Matches records."),
                _ => entry(&format!("com.resolve/{i}"), "Resolve", "Answers questions."),
            })
            .collect();
        listed.insert(
            at.index(others + 1),
            remote("io.github.someone/colour", "", "Colour grades in DaVinci Resolve."),
        );
        let lookup = look_up("resolve", &listed);
        prop_assert_eq!(names(&lookup)[0], "io.github.someone/colour");
        prop_assert_eq!(lookup.dropped + lookup.output.servers.len(), others + 1);
    }
}
