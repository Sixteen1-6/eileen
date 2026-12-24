//! Tests of the page's host and address on the texts browsers show, the ones a user types and the
//! ones built to mislead.

use proptest::prelude::*;

use super::{MAX_URL, bar_host, loaded_page};
use crate::categories::{AppCategories, Category, WindowFacts};
use crate::fuzz_entry;

fn bar(text: &str) -> Option<String> {
    bar_host(text, false).map(eileen_contracts::ids::Personal::into_inner)
}

/// A loaded page's host and whole address.
fn loaded(value: &str) -> Option<(String, Option<String>)> {
    let page = loaded_page(value)?;
    Some((page.host.into_inner(), page.url.map(eileen_contracts::ids::Personal::into_inner)))
}

#[test]
fn a_shortened_address_gives_its_host() {
    for (text, host) in [
        ("mail.google.com/mail/u/0/#inbox", "mail.google.com"),
        ("github.com", "github.com"),
        ("example.com?q=1", "example.com"),
        ("example.com#top", "example.com"),
        ("example.com:8080/a", "example.com"),
        ("example.com./a", "example.com"),
        ("my_host-1.example/", "my_host-1.example"),
        ("xn--bcher-kva.example/", "xn--bcher-kva.example"),
        ("localhost", "localhost"),
        ("localhost:3000/app", "localhost"),
        ("192.168.1.1/admin", "192.168.1.1"),
        ("[2001:db8::1]/", "[2001:db8::1]"),
        ("[::1]:8080/", "[::1]"),
        ("https://github.com", "github.com"),
        ("http://neverssl.example/", "neverssl.example"),
        ("http://intranet/wiki", "intranet"),
    ] {
        assert_eq!(bar(text).as_deref(), Some(host), "{text}");
    }
}

#[test]
fn a_loaded_page_gives_its_host_and_its_whole_address() {
    for (value, host) in [
        ("https://mail.google.com/mail/u/0/#inbox", "mail.google.com"),
        ("http://neverssl.example/", "neverssl.example"),
        ("http://intranet:5000/wiki", "intranet"),
        ("https://www.example.com:8443/K%C3%A4se?q=a%20b#c", "www.example.com"),
        ("https://example.com./a", "example.com"),
        ("https://xn--bcher-kva.example/", "xn--bcher-kva.example"),
        ("https://[::1]:8080/", "[::1]"),
    ] {
        assert_eq!(loaded(value), Some((host.to_owned(), Some(value.to_owned()))));
    }
    let long = |more: usize| {
        let start = "https://example.com/";
        format!("{start}{}", "a".repeat(MAX_URL - start.len() + more))
    };
    assert_eq!(loaded(&long(0)), Some(("example.com".to_owned(), Some(long(0)))), "at the limit");
    for value in [&long(1), "https://example.com/\u{e4}", "https://example.com/a b"] {
        assert_eq!(loaded(value), Some(("example.com".to_owned(), None)), "{value:.40}");
    }
    for value in ["", "github.com/a", "about:blank", "chrome://settings/", "file:///C:/a.pdf"] {
        assert_eq!(loaded(value), None, "{value}");
    }
}

#[test]
fn a_user_name_or_a_path_never_names_the_host() {
    for text in [
        "https://gmail.com@evil.example/inbox",
        "https://mail.google.com:443@evil.example",
        "gmail.com@evil.example",
        "evil.example\\@gmail.com",
        "https://evil.example\\.gmail.com/",
    ] {
        assert_eq!(bar(text), None, "no loaded page shows {text}");
        assert_eq!(loaded(text), None, "no loaded page has {text}");
    }
    for text in [
        "evil.example/gmail.com",
        "evil.example?gmail.com",
        "evil.example#@gmail.com",
        "evil.example/go?to=https://gmail.com/",
        "evil.example?https://gmail.com/",
    ] {
        assert_eq!(bar(text).as_deref(), Some("evil.example"), "{text}");
    }
    assert_eq!(bar("gmail.com.evil.example").as_deref(), Some("gmail.com.evil.example"));
}

#[test]
fn a_page_of_another_scheme_has_no_host() {
    for text in [
        "chrome://settings",
        "edge://newtab/",
        "about:blank",
        "file:///C:/Users/me/a.pdf",
        "C:/Users/me/a.pdf",
        "data:text/html,hi",
        "javascript:alert(1)",
        "view-source:https://gmail.com/",
        "blob:https://gmail.com/1",
        "mailto:me@example.com",
        "chrome-extension://abcdef/popup.html",
        "ftp://example.com/",
        "://example.com/",
        "http:example.com",
        "https:/mail.google.com/",
        "https:\\\\mail.google.com\\",
    ] {
        assert_eq!(bar(text), None, "{text}");
        assert_eq!(loaded(text), None, "{text}");
    }
}

#[test]
fn typing_searches_and_broken_hosts_give_none() {
    assert_eq!(bar_host("https://gmail.com/", true), None, "a focused bar");
    let long_label = format!("{}.com", "a".repeat(64));
    let long_host = format!("{}comm", "abcdefghi.".repeat(25));
    for text in [
        "",
        "weather tomorrow",
        "rust",
        "intranet/wiki",
        "is example.com down?",
        "C:\\Users\\me\\notes.txt",
        " example.com",
        "exa\u{7}mple.com",
        "b\u{fc}cher.example/a",
        "%67mail.com",
        "Example.com",
        "HTTPS://example.com/",
        "https://",
        "https:///gmail.com",
        "example..com",
        "example.com..",
        ".com",
        ".",
        "example.com:",
        "example.com:080",
        "example.com:+80",
        "example.com:65536",
        "example.com:80x",
        "3.14",
        "1.2.3",
        "1.2.3.256",
        "1.2.3.04",
        "1.2.3.4.5",
        "https://1.2.3.0x4/",
        "[::1",
        "::1]",
        "[::1]x",
        "[zz::1]",
        "[2001:DB8::1]",
        "[1.2.3.4]",
        long_label.as_str(),
        long_host.as_str(),
    ] {
        assert_eq!(bar(text), None, "{text:?}");
    }
    let longest = format!("{}.com", "a".repeat(63));
    assert_eq!(bar(&longest), Some(longest.clone()), "a label at the limit");
    let longest = format!("{}com", "abcdefghi.".repeat(25));
    assert_eq!((longest.len(), bar(&longest)), (253, Some(longest)), "a host at the limit");
}

#[test]
fn the_host_decides_the_category_of_the_page_it_is_on() {
    let categories = AppCategories::builtin().unwrap();
    let category = |text: &str, title: &str| {
        let host = bar(text);
        let window = WindowFacts {
            process: "chrome.exe",
            title,
            url_host: host.as_deref(),
            ..Default::default()
        };
        categories.classify(&window)
    };
    assert_eq!(category("mail.google.com/mail/u/0/#inbox", "Inbox"), Some(Category::Mail));
    assert_eq!(category("evil.example/mail.google.com", "Inbox"), Some(Category::Browser));
    assert_eq!(category("app.slack.com/client", "Inbox - Gmail"), Some(Category::Chat));
    let left = category("example.com", "Inbox (3) - me@gmail.com - Gmail - Google Chrome");
    assert_eq!(left, Some(Category::Mail), "an edit left in the bar keeps the title's site");
}

proptest! {
    #[test]
    fn both_readings_of_a_page_give_its_host(
        scheme in prop::sample::select(vec!["http://", "https://"]),
        name in "[a-z0-9-]{1,12}(\\.[a-z0-9_-]{1,12}){0,2}\\.[a-z]{2,6}",
        port in prop::option::of(any::<u16>()),
        place in "/([a-z0-9/:;,.@&=+$!*()~-]|%[0-9A-F]{2}){0,24}(\\?[a-z0-9/:;?,.@&=+-]{0,12})?(#[a-z0-9/?#=]{0,8})?",
    ) {
        let port = port.map(|port| format!(":{port}")).unwrap_or_default();
        let hidden = format!("{name}{port}{place}");
        let whole = format!("{scheme}{hidden}");
        prop_assert_eq!(loaded(&whole), Some((name.clone(), Some(whole.clone()))));
        let bare = hidden.strip_suffix('/').unwrap_or(&hidden);
        for shown in [whole.as_str(), hidden.as_str(), bare] {
            prop_assert_eq!(bar(shown), Some(name.clone()), "{}", shown);
        }
    }

    #[test]
    fn any_text_keeps_the_fuzz_invariants(text in any::<String>()) {
        prop_assert_eq!(fuzz_entry::address_bar(text.as_bytes()), Ok(()));
        let address = format!("https://{text}.example/{text}");
        prop_assert_eq!(fuzz_entry::address_bar(address.as_bytes()), Ok(()));
    }
}
