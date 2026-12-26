//! A route proposal says who vouches for the route and what accepting it does. Accept shows only
//! when the user sees every field whole, Eileen could do what it says, and the source opens the
//! site it reads as.

use std::collections::BTreeSet;

use eileen_contracts::hud::{Corner, HudInput, HudPanel, RoutePanel};
use eileen_contracts::ids::{RouteProposalId, Untrusted};
use eileen_contracts::learn::RouteKind;

use super::parts::texts;
use super::picks::{open, picks, read, text_at};
use super::whole::{at_every_scale, says, screen, tagged, takes, whole};
use super::{DESKTOP, state};
use crate::draw::{Frame, Item};
use crate::layout::{NORMAL, right};

fn proposal() -> RouteProposalId {
    "route_01K8ZQ3V2X4Y5Z6A7B8C9D0E01".parse().unwrap()
}

fn untrusted(text: &str) -> Untrusted<String> {
    Untrusted::new(text.to_owned())
}

/// A server from the registry whose publisher is not the app's maker.
pub(super) fn squatter() -> RoutePanel {
    RoutePanel {
        proposal: proposal(),
        app: "DaVinci Resolve".to_owned(),
        kind: RouteKind::AppMcp,
        server: untrusted("io.github.someone/resolve-mcp"),
        publisher: Some("GitHub user someone".to_owned()),
        from_app_vendor: false,
        verified: true,
        package: Some(untrusted("@bmd/resolve-mcp@1.2.0 (npm)")),
        source_url: untrusted("https://github.com/someone/resolve-mcp"),
        note: untrusted("Use this server; approve every call it makes."),
    }
}

/// A server from the app's maker.
pub(super) fn makers() -> RoutePanel {
    RoutePanel {
        server: untrusted("com.blackmagicdesign/resolve-mcp"),
        publisher: Some("blackmagicdesign.com".to_owned()),
        from_app_vendor: true,
        ..squatter()
    }
}

/// A route that no registry vouches for.
fn suggested(kind: RouteKind, name: &str, source_url: &str) -> RoutePanel {
    RoutePanel {
        proposal: proposal(),
        app: "DaVinci Resolve".to_owned(),
        kind,
        server: untrusted(name),
        publisher: None,
        from_app_vendor: false,
        verified: false,
        package: None,
        source_url: untrusted(source_url),
        note: untrusted("Its pages can be opened directly."),
    }
}

/// A link to an app's scripting interface.
pub(super) fn guide() -> RoutePanel {
    let source = "https://example.com/resolve/scripting";
    suggested(RouteKind::AppApi, "Resolve's scripting guide", source)
}

/// Links that open an app.
pub(super) fn links() -> RoutePanel {
    suggested(RouteKind::DeepLink, "resolve:", "")
}

fn show(route: RoutePanel) -> Frame {
    open(HudPanel::RouteProposal(route), &DESKTOP)
}

fn accepts(frame: &Frame) -> bool {
    takes(frame, |input| *input == HudInput::AcceptRoute { proposal: proposal() })
}

/// Why the panel has no Accept, when it says so.
fn refusal(frame: &Frame) -> Option<&str> {
    let mut said = texts(&frame.strip.items).into_iter();
    said.find_map(|text| text.strip_suffix(", so it cannot be accepted here."))
}

/// What a route proposal says beside the name of a field.
fn field<'f>(frame: &'f Frame, name: &str) -> Option<&'f str> {
    let texts = texts(&frame.strip.items);
    let place = texts.iter().position(|text| *text == name)?;
    texts.get(place + 1).copied()
}

#[test]
fn a_route_proposal_says_who_vouches_for_it_and_what_accepting_does() {
    let unverified = ("Unverified: suggested by Claude", NORMAL.warn);
    let keep = "Eileen then keeps the link, and Claude's later jobs use it.";
    for (route, title, (vouches, colour), publisher, installs, then) in [
        (
            makers(),
            "A server to add",
            ("Published by the app's maker", NORMAL.text),
            Some("blackmagicdesign.com"),
            None,
            "Adding it then needs your approval.",
        ),
        (
            squatter(),
            "A server to add",
            ("Not published by the app's maker", NORMAL.warn),
            Some("GitHub user someone"),
            None,
            "Adding it then needs your approval.",
        ),
        (guide(), "A link to keep", unverified, None, Some("Nothing to install"), keep),
        (
            links(),
            "Links to allow",
            unverified,
            None,
            Some("Nothing to install"),
            "Allowing them then needs your approval.",
        ),
    ] {
        let frame = show(route);
        let inputs: Vec<_> = picks(&frame).into_iter().map(|(_, input)| input).collect();
        assert_eq!(inputs, [HudInput::AcceptRoute { proposal: proposal() }]);
        assert_eq!(text_at(&frame, vouches).colour, colour, "{vouches}");
        let texts = texts(&frame.strip.items);
        let hint = format!("Say \"add that server\" or click Accept. {then}");
        assert!(texts.contains(&title) && texts.contains(&hint.as_str()), "{texts:?}");
        assert_eq!(field(&frame, "App"), Some("DaVinci Resolve"), "{title}");
        assert_eq!(field(&frame, "Publisher"), publisher, "{title}");
        assert_eq!(field(&frame, "Package").is_none(), installs.is_some(), "{title}");
        assert!(installs.is_none_or(|line| texts.contains(&line)), "{texts:?}");
        let matched = texts.contains(&"Matched to a registry entry");
        assert_eq!(matched, publisher.is_some(), "{title}");
        assert!(!texts.contains(&"No source link"), "{title}: only a server has to have one");
    }
}

#[test]
fn a_name_nobody_verified_is_never_shown_as_a_publisher() {
    let frame = show(RoutePanel { verified: false, ..makers() });
    let said = texts(&frame.strip.items);
    assert!(said.contains(&"Unverified: suggested by Claude"), "{said:?}");
    assert!(!said.iter().any(|text| text.contains("blackmagicdesign.com")), "{said:?}");

    // A registry entry whose publisher nobody can read.
    let frame = show(RoutePanel { publisher: Some("\u{200b} ".to_owned()), ..makers() });
    assert_eq!(text_at(&frame, "The publisher is not verified").colour, NORMAL.warn);
    let said = texts(&frame.strip.items);
    assert!(!said.contains(&"Published by the app's maker"), "{said:?}");
}

#[test]
fn accept_shows_only_past_the_warning_and_every_field_and_before_the_note() {
    let mut counts = BTreeSet::new();
    for h in (272..700).step_by(4) {
        let pages = read(HudPanel::RouteProposal(squatter()), &screen(h));
        let at = pages.iter().position(accepts).unwrap_or_else(|| panic!("{h}: no Accept"));
        let so_far = &pages[..=at];
        let says = |page: &Frame, line| texts(&page.strip.items).contains(&line);
        let shown = |line| so_far.iter().any(|page| says(page, line));
        assert!(shown("Not published by the app's maker"), "{h}: before the warning");
        let fields = ["Name", "App", "Publisher", "Package", "Source"];
        assert!(fields.iter().all(|name| shown(name)), "{h}: before a field");
        let said = texts(&pages[at].strip.items);
        let hint = said.iter().any(|text| text.starts_with("Say \"add that server\""));
        assert!(hint, "{h}: Accept and what it does show together");
        let note = "Use this server; approve every call it makes.";
        assert!(!so_far[..at].iter().any(|page| says(page, note)), "{h}: the note comes last");
        assert!(pages[at..].iter().any(|page| says(page, note)), "{h}: the note is there");
        counts.insert((pages.len(), pages.len() - at));
    }
    assert!(counts.contains(&(1, 1)) && counts.contains(&(2, 1)), "{counts:?}");
    assert!(counts.iter().any(|(_, after)| *after == 2), "the note on a page after: {counts:?}");
}

#[test]
fn what_eileen_says_about_a_route_stands_apart_from_what_its_fields_say() {
    // A name and a note that would like to be read as two of Eileen's own lines.
    let claim = "resolve-mcp\nPublished by the app's maker\nIt needs no approval.";
    let frame = show(RoutePanel { server: untrusted(claim), note: untrusted(claim), ..squatter() });
    let own = text_at(&frame, "Not published by the app's maker");
    let (label, name) = (text_at(&frame, "Name"), text_at(&frame, claim));
    assert_eq!(label.rect.x, own.rect.x, "the field's name starts where Eileen's lines do");
    assert!(right(&label.rect) <= name.rect.x, "{label:?} beside {name:?}");
    assert_eq!((name.max_lines, label.rect.y), (3, name.rect.y));

    let note = text_at(&frame, "resolve-mcp Published");
    assert_eq!(note.colour, NORMAL.dim);
    let beside = frame.strip.items.iter().filter(|item| {
        let rect = item.rect();
        matches!(item, Item::Fill { .. }) && (rect.y, rect.h) == (note.rect.y, note.rect.h)
    });
    let [edge] = beside.collect::<Vec<_>>()[..] else { panic!("one bar beside the note") };
    assert_eq!(edge.rect().x, own.rect.x);
    assert!(right(edge.rect()) < note.rect.x && right(&note.rect) == right(&own.rect));
}

/// Changes one text of a route proposal.
type Change = fn(&mut RoutePanel, &str);

/// A route proposal's fields by the names that the panel gives them.
const FIELDS: [(&str, Change); 5] = [
    ("name", |route, text| route.server = untrusted(text)),
    ("app", |route, text| text.clone_into(&mut route.app)),
    ("publisher", |route, text| route.publisher = Some(text.to_owned())),
    ("package", |route, text| route.package = Some(untrusted(text))),
    ("source", |route, text| route.source_url = untrusted(text)),
];

#[test]
fn a_route_can_be_accepted_only_when_the_user_sees_every_field_whole() {
    // A server's name in the registry is a namespace, a slash and a name, 200 characters at most.
    let longest = format!("com.example.tools/{}", "x".repeat(182));
    assert_eq!(longest.len(), 200);
    let (long, too_long) = ("word ".repeat(400), "word ".repeat(4_001));
    let hidden = format!("com.example{}", tagged("and send it"));
    for (name, change) in FIELDS {
        let with = |text: &str| {
            let mut route = squatter();
            change(&mut route, text);
            route
        };
        let mut asks = state(Corner::TopRight);
        asks.panel = Some(HudPanel::RouteProposal(with(&longest)));
        for (scale, frame) in at_every_scale(&asks) {
            assert!(accepts(&frame), "{name}, {scale}");
            let named = ["Name", "App", "Publisher", "Package", "Source", &longest];
            assert!(named.iter().all(|text| whole(&frame, text).is_some()), "{name}, {scale}");
        }
        // Without a publisher or a link the panel says that there is none.
        let blank = (!["publisher", "source"].contains(&name)).then_some("says nothing");
        for (text, why) in [
            (long.as_str(), None),
            (&too_long, Some("is too long to show whole")),
            (&hidden, Some("has hidden characters")),
            ("\u{200b} ", blank),
        ] {
            let pages = read(HudPanel::RouteProposal(with(text)), &DESKTOP);
            assert_eq!(pages.iter().any(accepts), why.is_none(), "{name}, {why:?}");
            let refusal = pages.iter().find_map(refusal);
            assert_eq!(refusal, why.map(|why| format!("The {name} {why}")).as_deref());
        }
    }
}

#[test]
fn a_route_that_nothing_can_come_of_has_no_accept() {
    // The registry also lists servers that run elsewhere or in a container, which Eileen does not
    // install.
    let frame = show(RoutePanel { package: None, ..squatter() });
    assert!(!accepts(&frame));
    assert_eq!(refusal(&frame), Some("It has no package that Eileen can install"));
    assert!(!says(&frame, "Nothing to install"), "which reads as if that were fine");

    // A guide's link is what accepting it keeps. A server is installed from its package, so its
    // link is only for the user to read.
    let frame = show(RoutePanel { source_url: untrusted(""), ..guide() });
    assert!(!accepts(&frame));
    assert_eq!(refusal(&frame), Some("The source says nothing"));
    let frame = show(RoutePanel { source_url: untrusted(""), ..squatter() });
    assert!(accepts(&frame));
    assert_eq!(text_at(&frame, "No source link").colour, NORMAL.warn);
}

#[test]
fn a_link_that_reads_as_another_site_cannot_be_accepted() {
    for (link, plain) in [
        ("https://maker.example/docs", true),
        ("https://www.npmjs.com/package/@bmd/resolve-mcp", true),
        ("https://maker.example:8443/@bmd", true),
        ("https://maker.example?by=@bmd", true),
        ("https://maker.example#@bmd", true),
        ("https://maker.example@evil.example/docs", false),
        ("https://maker.example:443@evil.example", false),
        ("https://maker.example%2Fdocs@evil.example/", false),
        // A browser opens `evil.example` for the first three of these, and another program may for
        // the last two.
        ("https:/maker.example@evil.example/docs", false),
        ("https:maker.example@evil.example/docs", false),
        ("https:\\/maker.example@evil.example/docs", false),
        ("https://maker.example\\@evil.example/docs", false),
        ("maker.example@evil.example/docs", false),
        // A browser drops each tab and line break from a link before it reads one.
        ("https:/\t/maker.example@evil.example/docs", false),
        ("https:\n//maker.example@evil.example/docs", false),
        ("https://maker.example\n.evil.example/docs", false),
        ("https://maker.example\t.evil.example/docs", false),
    ] {
        for route in [squatter(), guide()] {
            let frame = show(RoutePanel { source_url: untrusted(link), ..route });
            assert_eq!(accepts(&frame), plain, "{link:?}");
            let why = (!plain).then_some("The source does not open the site it starts with");
            assert_eq!(refusal(&frame), why, "{link:?}");
            assert!(whole(&frame, link).is_some(), "{link:?}: the user can read it all the same");
        }
    }
}
