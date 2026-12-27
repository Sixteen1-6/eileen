use proptest::prelude::*;

use eileen_contracts::ids::WallTime;
use eileen_contracts::tools::apps::{AppsOpenUrl, FileKind, MediaStatus};

use super::{
    EXPECTED_WITHIN_US, MAX_ENTRIES, MAX_TITLE_CHARS, MAX_URL_BYTES, MediaHistory, Timeline,
    session_to_reuse, shows_expected, titles_match, url_at, youtube_video_id, youtube_watch_url,
};
use crate::recent;

const URL: &str = "https://www.youtube.com/watch?v=abcdefghijk";
const OTHER_URL: &str = "https://www.youtube.com/watch?v=ABCDEFGHIJK";
const TITLE: &str = "Mount Rainier Timelapse";
const DAY_S: i64 = 86_400;

fn t(seconds: i64) -> WallTime {
    WallTime(seconds * 1_000_000)
}

fn session(title: &str, playing: bool) -> MediaStatus {
    MediaStatus {
        title: title.to_owned(),
        position_s: Some(12.0),
        playing,
        session: format!("{title}, playing: {playing}"),
    }
}

/// Each entry's title, URL and app, newest first.
fn listed(history: &MediaHistory) -> Vec<(&str, Option<&str>, &str)> {
    history
        .entries()
        .iter()
        .map(|entry| (entry.title.as_str(), entry.url.as_deref(), entry.app.as_str()))
        .collect()
}

#[test]
fn play_that_timelapse_finds_the_link_and_opens_it_at_another_start() {
    let mut history = MediaHistory::new();
    history.seen(TITLE, "chrome", Some(5.0), t(0));
    history.opened("https://youtu.be/abcdefghijk?t=930", "chrome", Some(TITLE), &[], t(DAY_S));
    history.seen("mount  rainier timelapse - YouTube", "chrome", Some(930.0), t(DAY_S + 20));
    history.seen(TITLE, "chrome", Some(931.0), t(DAY_S + 21));
    history.seen("Song", "spotify", Some(30.0), t(2 * DAY_S));

    let candidates = history.candidates();
    let timelapse = &candidates[1];
    assert_eq!(
        (timelapse.kind, timelapse.path.as_deref(), timelapse.last_used),
        (FileKind::Media, None, t(DAY_S + 21))
    );
    let found =
        recent::rank("play that timelapse", &[FileKind::Media], None, &candidates, t(3 * DAY_S));
    assert!(found.confident, "seen before it was opened, it is still one video: {found:?}");
    let best = found.best.expect("a match");
    assert_eq!(best.title, TITLE);
    let url = best.url.expect("the link it was opened by");
    assert_eq!(url_at(&url, Some(70)), "https://www.youtube.com/watch?v=abcdefghijk&t=70s");
    assert_eq!(url_at(&url, None), URL, "the start asked for before does not come back");

    let refs = history.refs(2);
    assert_eq!((refs[0].title.as_str(), refs[0].url.as_deref()), ("Song", None));
    assert_eq!(
        (refs[1].title.as_str(), refs[1].url.as_deref(), refs[1].app.as_str(), refs[1].at),
        (TITLE, Some(URL), "chrome", t(DAY_S + 21))
    );
    assert_eq!(history.refs(1).len(), 1);
}

#[test]
fn a_title_no_session_showed_names_nothing() {
    let mut history = MediaHistory::new();
    history.opened("https://example.com/v", "chrome", Some(TITLE), &[], t(1));
    assert_eq!(listed(&history), [("", Some("https://example.com/v"), "")], "the URL is kept");
    assert!(history.refs(10).is_empty() && history.candidates().is_empty(), "but not offered");
    history.seen("Another Video", "chrome", None, t(2));
    history.seen(TITLE, "chrome", None, t(EXPECTED_WITHIN_US / 1_000_000 + 2));
    assert_eq!(
        listed(&history),
        [
            (TITLE, None, "chrome"),
            ("Another Video", None, "chrome"),
            ("", Some("https://example.com/v"), ""),
        ],
        "neither another title nor the same one long after is its own"
    );
}

#[test]
fn a_title_already_on_show_does_not_name_a_link() {
    let mut history = MediaHistory::new();
    history.seen(TITLE, "chrome", None, t(1));
    let on_show = [session("Song", true), session(TITLE, false)];
    history.opened(URL, "chrome", Some(TITLE), &on_show, t(2));
    history.seen(TITLE, "chrome", None, t(3));
    assert_eq!(
        listed(&history),
        [(TITLE, None, "chrome"), ("", Some(URL), "")],
        "the tab that was open before reported again"
    );
}

#[test]
fn only_the_link_opened_last_waits_for_its_title() {
    let results = "https://www.youtube.com/results?search_query=rainier";
    let long = "x".repeat(MAX_URL_BYTES + 1);
    for (next, expected) in [(results, None), (long.as_str(), None), (OTHER_URL, Some("Intro"))] {
        let mut history = MediaHistory::new();
        history.opened(URL, "chrome", Some(TITLE), &[], t(1));
        history.opened(next, "chrome", expected, &[], t(2));
        history.seen(TITLE, "chrome", None, t(3));
        assert!(
            history.refs(10).iter().all(|item| item.url.is_none()),
            "the first never played, and the user may have found another upload: {next:.40}"
        );
    }
    let mut history = MediaHistory::new();
    history.opened(URL, "chrome", Some(TITLE), &[], t(1));
    history.opened(OTHER_URL, "chrome", Some(TITLE), &[], t(2));
    for at in 3..6 {
        history.seen(TITLE, "chrome", None, t(at));
        assert_eq!(
            listed(&history),
            [(TITLE, Some(OTHER_URL), "chrome"), ("", Some(URL), "")],
            "a second report stays with the link that took the first"
        );
    }
}

#[test]
fn a_page_that_lists_videos_takes_none_of_their_titles() {
    for page in [
        "https://www.youtube.com/results?search_query=mount+rainier+timelapse",
        "https://www.youtube.com/@somebody/videos",
        "https://m.youtube.com/playlist?list=PL123",
        "https://www.youtube.com/embed/videoseries?list=PL123",
        "https://music.youtube.com/search?q=intro",
        "https://youtube.com",
    ] {
        let mut history = MediaHistory::new();
        history.opened(page, "chrome", Some(TITLE), &[], t(1));
        history.seen(TITLE, "chrome", None, t(2));
        assert_eq!(listed(&history), [(TITLE, None, "chrome"), ("", Some(page), "")]);
    }
    for page in ["https://music.youtube.com/watch?v=abcdefghijk", "https://example.com/rainier"] {
        let mut history = MediaHistory::new();
        history.opened(page, "chrome", Some(TITLE), &[], t(1));
        history.seen(TITLE, "chrome", None, t(2));
        assert_eq!(listed(&history), [(TITLE, Some(page), "chrome")], "kept as it was given");
    }
}

#[test]
fn a_shown_title_outlives_what_is_expected_later() {
    let mut history = MediaHistory::new();
    history.opened(URL, "chrome", Some(TITLE), &[], t(1));
    history.seen(TITLE, "chrome", Some(9.0), t(2));
    history.opened(URL, "chrome", Some("Rainier video"), &[], t(DAY_S));
    assert_eq!(listed(&history), [(TITLE, Some(URL), "chrome")]);
    assert_eq!(history.entries()[0].at, t(DAY_S));
    history.seen(TITLE, "chrome", None, t(DAY_S + 5));
    assert_eq!(listed(&history), [(TITLE, Some(URL), "chrome")]);
    assert_eq!(history.entries()[0].position_s, Some(9.0), "a report without one changes nothing");
    history.seen("Rainier video", "chrome", None, t(DAY_S + 6));
    assert_eq!(
        listed(&history),
        [("Rainier video", None, "chrome"), (TITLE, Some(URL), "chrome")],
        "the link has shown what it is, so this is another video"
    );
}

#[test]
fn a_video_whose_title_changed_takes_the_new_one() {
    let mut history = MediaHistory::new();
    history.opened(URL, "chrome", Some("Rainier, First Cut"), &[], t(1));
    history.seen("Rainier, First Cut", "chrome", None, t(2));
    history.opened(URL, "chrome", Some(TITLE), &[], t(DAY_S));
    assert_eq!(history.refs(1)[0].title, "Rainier, First Cut", "nothing has shown the new one yet");
    history.seen(TITLE, "chrome", None, t(DAY_S + 1));
    assert_eq!(listed(&history), [(TITLE, Some(URL), "chrome")]);
}

#[test]
fn a_title_cut_short_ends_a_wait_but_names_no_link() {
    let whole = "Mount Rainier Timelapse in 4K with the Milky Way";
    for cut in ["Mount Rainier Timelapse in ...", "Mount Rainier Timelapse in\u{2026}"] {
        assert!(shows_expected(cut, whole) && !titles_match(cut, whole), "{cut}");
        let mut history = MediaHistory::new();
        history.opened(URL, "chrome", Some(cut), &[], t(1));
        history.seen("Mount Rainier Timelapse in 8K", "chrome", None, t(2));
        assert_eq!(history.refs(1)[0].url, None, "other videos begin the same way");
    }
    let page = format!("(2) {whole} - YouTube");
    assert!(shows_expected("Mount Rainier Timel ...", &page), "cut inside a word");
    for (expected, seen) in [
        ("Mount Rainier Timelapse in ...", "Mount Rainier Timelapse by Night"),
        ("Mount Rainier Timelapse in", whole),
        ("Mount Rainier ...", whole),
        ("...", whole),
        ("", whole),
    ] {
        assert!(!shows_expected(expected, seen), "{expected:?} and {seen:?}");
    }
    assert!(shows_expected("Wait for It...", "wait for it..."), "a title may end like a cut one");
}

#[test]
fn the_same_title_in_another_app_is_another_entry() {
    let song = ("Intro", None, "spotify");
    let video = ("Intro", Some(URL), "chrome");
    let mut history = MediaHistory::new();
    history.opened(URL, "chrome", Some("Intro"), &[], t(1));
    history.seen("Intro", "spotify", Some(5.0), t(2));
    assert_eq!(listed(&history), [song, ("", Some(URL), "")], "a music app shows no link");
    history.seen("Intro", "chrome", Some(200.0), t(3));
    history.seen("Intro", "spotify", Some(6.0), t(4));
    assert_eq!(listed(&history), [song, video]);
    assert_eq!(history.entries()[0].position_s, Some(6.0));
    assert_eq!(history.entries()[1].position_s, Some(200.0));
    history.opened(OTHER_URL, "chrome", Some("Intro"), &[], t(DAY_S));
    history.seen("Intro", "chrome", None, t(DAY_S + 1));
    assert_eq!(
        listed(&history),
        [("Intro", Some(OTHER_URL), "chrome"), song, video],
        "another upload drops neither the first one nor the song"
    );
}

#[test]
fn a_link_moves_to_the_browser_that_opens_it_now() {
    let mut history = MediaHistory::new();
    history.opened(URL, "chrome", Some(TITLE), &[], t(1));
    history.seen(TITLE, "chrome", None, t(2));
    for expected in [None, Some("Rainier video")] {
        history.opened(URL, "edge", expected, &[], t(DAY_S));
        history.seen(TITLE, "edge", None, t(DAY_S + 1));
        assert_eq!(
            listed(&history),
            [(TITLE, Some(URL), "edge")],
            "told {expected:?}, its own title counts too"
        );
    }
}

#[test]
fn one_video_is_one_entry_whatever_link_opened_it() {
    let mut history = MediaHistory::new();
    for (at, link) in (1..).zip([
        "https://youtu.be/abcdefghijk?t=930",
        OTHER_URL,
        "https://www.youtube.com/watch?v=abcdefghijk&t=70s",
        "https://example.com/a",
        "https://example.com/a",
    ]) {
        history.opened(link, "chrome", None, &[], t(at));
    }
    assert_eq!(
        listed(&history),
        [("", Some("https://example.com/a"), ""), ("", Some(URL), ""), ("", Some(OTHER_URL), "")]
    );
    assert_eq!(history.entries()[0].at, t(5));
}

#[test]
fn a_full_history_drops_what_play_that_cannot_open_first() {
    let mut history = MediaHistory::new();
    history.opened(URL, "chrome", Some(TITLE), &[], t(1));
    history.seen(TITLE, "chrome", None, t(2));
    let kept = |history: &MediaHistory| {
        let (first, last) = (&history.entries()[0], &history.entries()[MAX_ENTRIES - 1]);
        (first.title.clone(), last.url.clone(), history.entries().len())
    };
    let link = Some(URL.to_owned());
    for i in 0..MAX_ENTRIES {
        history.seen(&format!("Track {i}"), "spotify", None, t(3));
    }
    assert_eq!(kept(&history), ("Track 199".to_owned(), link.clone(), 200), "a song went");
    history.opened("https://example.com/page", "chrome", None, &[], t(4));
    assert_eq!(kept(&history), (String::new(), link.clone(), 200), "and one more for the page");
    history.seen("One more", "spotify", None, t(5));
    assert_eq!(kept(&history), ("One more".to_owned(), link, 200), "then the page");
    let titles: Vec<_> = history.refs(MAX_ENTRIES).into_iter().map(|item| item.title).collect();
    assert_eq!(titles.len(), MAX_ENTRIES, "nothing here is still without a title");
    assert_eq!(titles[1..3], ["Track 199", "Track 198"], "the newest songs stayed");
    history.opened(OTHER_URL, "chrome", Some("Next"), &[], t(6));
    history.seen("Another", "spotify", None, t(7));
    history.seen("Next", "chrome", None, t(8));
    assert_eq!(history.entries()[0].url.as_deref(), Some(OTHER_URL), "a link still gets its title");
    for i in 0..=MAX_ENTRIES {
        history.opened(&format!("https://example.com/{i}"), "chrome", Some("Page"), &[], t(9));
        history.seen("Page", "chrome", None, t(9));
    }
    assert_eq!(kept(&history), ("Page".to_owned(), Some("https://example.com/1".to_owned()), 200));
}

#[test]
fn what_cannot_be_used_is_not_kept() {
    let mut history = MediaHistory::new();
    history.opened("", "chrome", Some(TITLE), &[], t(1));
    history.opened(&format!("https://{}", "x".repeat(MAX_URL_BYTES)), "chrome", None, &[], t(1));
    history.seen("  \u{200b} ", "chrome", None, t(1));
    assert!(history.entries().is_empty(), "no URL, one too long and a title nobody can see");
    let longest = format!("https://{}", "x".repeat(MAX_URL_BYTES - 8));
    history.opened(&longest, "chrome", None, &[], t(1));
    assert_eq!(history.entries().len(), 1);
    history.seen("Song", "spotify", Some(3.0), t(2));
    for position in [None, Some(-1.0), Some(f64::NAN), Some(f64::INFINITY)] {
        history.seen("Song", "spotify", position, t(3));
        assert_eq!(history.entries()[0].position_s, Some(3.0), "{position:?}");
    }
}

#[test]
fn titles_and_apps_are_kept_clean_and_short() {
    let mut history = MediaHistory::new();
    let kept = "x".repeat(MAX_TITLE_CHARS);
    let long = format!("{kept}, and more");
    history.seen("A\u{202e} title\r\nover\u{7} lines ", "chrome", None, t(1));
    history.seen(&long, "chrome", None, t(2));
    history.seen(&long, "chrome", None, t(3));
    history.seen("(3) Mount Rainier Timelapse - YouTube", "chrome", None, t(4));
    assert_eq!(
        history.entries()[0].title,
        "(3) Mount Rainier Timelapse - YouTube",
        "as the site gives it"
    );
    history.seen(TITLE, "chrome", None, t(5));
    history.seen("(4) Mount Rainier Timelapse - YouTube", "chrome", None, t(6));
    let titles: Vec<_> = history.entries().iter().map(|entry| entry.title.as_str()).collect();
    assert_eq!(titles, [TITLE, kept.as_str(), "A title over lines"]);
    history.opened(URL, &long, Some(TITLE), &[], t(7));
    history.seen(TITLE, &long, None, t(8));
    assert_eq!(listed(&history)[0], (TITLE, Some(URL), kept.as_str()));
}

#[test]
fn titles_match_apart_from_how_they_are_written_and_what_the_page_adds() {
    for same in [
        "mount rainier  timelapse - YouTube",
        "(3) Mount Rainier Timelapse - YouTube",
        "(99+) Mount Rainier Timelapse - YouTube",
        "Mount Rainier Timelapse - YouTube - YouTube",
        "Mount\u{a0}Rainier Time\u{200b}lapse\u{200e}\u{fe0f}",
    ] {
        assert!(titles_match(TITLE, same), "{same:?}");
        assert!(titles_match(same, TITLE), "{same:?} the other way round");
    }
    assert!(titles_match("Don't Stop - Live", "Don\u{2019}t Stop \u{2013} Live"));
    for quoted in ["\u{201c}Heimat\u{201d}", "\u{201e}Heimat\u{201c}"] {
        assert!(titles_match("\"Heimat\"", quoted), "{quoted}");
    }
    for other in [
        "Mount Rainier Timelapse 2",
        "Mount Rainier",
        "(3) Mount Rainier Timelapse",
        "(2019) Mount Rainier Timelapse - YouTube",
        "(three) Mount Rainier Timelapse - YouTube",
        "(+) Mount Rainier Timelapse - YouTube",
        "",
    ] {
        assert!(!titles_match(TITLE, other), "{other:?}");
        assert!(!titles_match(other, TITLE), "{other:?} the other way round");
    }
    assert!(
        !titles_match("(1) Intro - YouTube", "(2) Intro - YouTube"),
        "two parts of a series, not one page with another count"
    );
    assert!(titles_match("(1) Intro", "(1) Intro - YouTube"), "a title may start like a count");
    assert!(!titles_match("", "") && !titles_match("\u{200b}", " "), "nothing matches nothing");
}

#[test]
fn reuse_seeks_only_a_session_showing_the_expected_title() {
    let mut sessions = vec![
        session("Song", true),
        session("Mount Rainier Timelapse - YouTube", false),
        session(TITLE, true),
    ];
    let mut args = AppsOpenUrl {
        url: URL.to_owned(),
        start_s: Some(70),
        wait_for_media_title: Some(TITLE.to_owned()),
        reuse_playing: true,
    };
    assert_eq!(session_to_reuse(&args, &sessions), Some(&sessions[2]), "the playing one");
    sessions.pop();
    assert_eq!(session_to_reuse(&args, &sessions), Some(&sessions[1]), "else a paused one");
    args.wait_for_media_title = Some("Mount Rainier Time...".to_owned());
    assert_eq!(session_to_reuse(&args, &sessions), None, "a cut title may be another video's");
    args.wait_for_media_title = Some(TITLE.to_owned());
    args.reuse_playing = false;
    assert_eq!(session_to_reuse(&args, &sessions), None, "reuse off");
    args.reuse_playing = true;
    args.wait_for_media_title = None;
    assert_eq!(session_to_reuse(&args, &sessions), None, "no title to match");
}

/// Position 60 s reported at 100 s, playing at the normal rate, length unknown.
const PLAYING: Timeline = Timeline {
    position_s: 60.0,
    updated: WallTime(100_000_000),
    rate: Some(1.0),
    playing: true,
    end_s: None,
};

/// Asserts where `timeline` is 10 s after its report.
fn assert_after_10_s(timeline: Timeline, expected: f64, why: &str) {
    let position = timeline.position_at(t(110)).expect(why);
    assert!((position - expected).abs() < 1e-9, "{why}: {position}");
}

#[test]
fn a_position_moves_by_its_rate_only_while_playing() {
    assert_after_10_s(PLAYING, 70.0, "the normal rate");
    assert_after_10_s(Timeline { rate: Some(2.0), ..PLAYING }, 80.0, "twice as fast");
    assert_after_10_s(Timeline { rate: Some(0.0), ..PLAYING }, 60.0, "playing, standing still");
    assert_after_10_s(Timeline { rate: Some(-2.0), ..PLAYING }, 40.0, "backwards");
    assert_after_10_s(Timeline { rate: Some(-9.0), ..PLAYING }, 0.0, "never before the start");
    assert_after_10_s(Timeline { rate: None, ..PLAYING }, 70.0, "no rate reported");
    assert_after_10_s(Timeline { rate: Some(f64::NAN), ..PLAYING }, 70.0, "no usable rate");
    assert_after_10_s(Timeline { playing: false, ..PLAYING }, 60.0, "paused");
    let behind = PLAYING.position_at(t(90)).expect("a position");
    assert!((behind - 60.0).abs() < 1e-9, "a clock behind the report: {behind}");
}

#[test]
fn a_position_stays_within_the_length() {
    assert_after_10_s(Timeline { end_s: Some(65.0), ..PLAYING }, 65.0, "at the end");
    assert_after_10_s(Timeline { end_s: Some(50.0), ..PLAYING }, 70.0, "an outdated length");
    assert_after_10_s(Timeline { end_s: Some(f64::NAN), ..PLAYING }, 70.0, "no usable length");
    let from_the_start = Timeline { position_s: 0.0, end_s: Some(0.0), ..PLAYING };
    assert_after_10_s(from_the_start, 10.0, "0 is no length");
}

#[test]
fn a_session_that_never_reported_has_no_position() {
    // Windows' zero time, 1601, and 1970, in microseconds since 1970.
    for updated in [WallTime(-11_644_473_600_000_000), WallTime(0)] {
        let never = Timeline { position_s: 0.0, updated, end_s: Some(0.0), ..PLAYING };
        assert_eq!(never.position_at(t(110)), None, "{updated:?}");
    }
    for position_s in [-5.0, f64::NAN, f64::INFINITY] {
        assert_eq!(Timeline { position_s, ..PLAYING }.position_at(t(110)), None, "{position_s}");
    }
}

#[test]
fn youtube_links_name_their_video() {
    for link in [
        URL,
        "https://www.youtube.com/watch?list=PL0&index=2&v=abcdefghijk&t=930s",
        "https://youtube.com/watch?v=abcdefghijk#comments",
        "https://m.youtube.com/watch?v=abcdefghijk",
        "https://WWW.YouTube.com/watch?v=abcdefghijk",
        "https://youtu.be/abcdefghijk",
        "https://youtu.be/abcdefghijk?si=xyz&t=70",
        "https://www.youtube.com/shorts/abcdefghijk",
        "https://www.youtube.com/live/abcdefghijk?feature=share",
        "https://www.youtube.com/embed/abcdefghijk",
        "https://www.youtube.com/v/abcdefghijk",
        "https://www.youtube-nocookie.com/embed/abcdefghijk?start=5",
    ] {
        assert_eq!(youtube_video_id(link), Some("abcdefghijk"), "{link}");
    }
    for other in [
        "",
        "abcdefghijk",
        "https://",
        "https://youtu.be",
        "http://www.youtube.com/watch?v=abcdefghijk",
        "https://www.youtube.com/",
        "https://www.youtube.com/@channel",
        "https://www.youtube.com/watch",
        "https://www.youtube.com/watch?v=abcdefghij",
        "https://www.youtube.com/watch?v=abcdefghijkl",
        "https://www.youtube.com/watch?video=abcdefghijk",
        "https://www.youtube.com/playlist?list=PL0123456789",
        "https://www.youtube.com/embed/videoseries?list=PL0",
        "https://www.youtube.com/embed/live_stream?channel=UC0",
        "https://music.youtube.com/watch?v=abcdefghijk",
        "https://www.youtube.com.example.com/watch?v=abcdefghijk",
        "https://www.youtube.com@example.com/watch?v=abcdefghijk",
        "https://example.com/watch?v=abcdefghijk",
        "https://example.com/?u=https://youtu.be/abcdefghijk",
    ] {
        assert_eq!(youtube_video_id(other), None, "{other}");
    }
}

#[test]
fn youtube_urls_carry_the_start() {
    assert_eq!(
        youtube_watch_url("abcdefghijk", Some(200)).as_deref(),
        Some("https://www.youtube.com/watch?v=abcdefghijk&t=200s")
    );
    assert_eq!(
        youtube_watch_url("a-b_c-d_e-f", None).as_deref(),
        Some("https://www.youtube.com/watch?v=a-b_c-d_e-f")
    );
    assert_eq!(
        youtube_watch_url("abcdefghijk", Some(0)).as_deref(),
        Some("https://www.youtube.com/watch?v=abcdefghijk&t=0s"),
        "from the beginning is said, not left to where the viewer stopped"
    );
    for bad in ["", "short", "abcdefghijkl", "abcdefghij&", "abc/efghijk"] {
        assert_eq!(youtube_watch_url(bad, Some(5)), None, "{bad:?}");
    }
}

#[test]
fn a_link_opens_at_the_start_asked_for() {
    let short = "https://youtu.be/abcdefghijk?t=930";
    assert_eq!(url_at(short, Some(70)), "https://www.youtube.com/watch?v=abcdefghijk&t=70s");
    assert_eq!(url_at(short, None), short, "no start asked for: as it was given");
    let elsewhere = "https://example.com/video";
    assert_eq!(url_at(elsewhere, Some(70)), elsewhere, "no start another site would read");
}

/// The videos of [`a_link_is_offered_only_under_its_own_title`]: two uploads of one title, two
/// titles that begin like it, and one that songs have too.
const VIDEOS: [(&str, &str); 5] = [
    ("aaaaaaaaaaa", "Mount Rainier Timelapse in 4K"),
    ("bbbbbbbbbbb", "Mount Rainier Timelapse in 4K"),
    ("ccccccccccc", "Mount Rainier Timelapse in 8K"),
    ("ddddddddddd", "Mount Rainier Timelapse in"),
    ("eeeeeeeeeee", "Intro"),
];

/// The app that opens links, another browser and a music app.
const APPS: [&str; 3] = ["chrome", "edge", "spotify"];

/// What Eileen is told of a video's title when it opens the link.
#[derive(Debug, Clone, Copy)]
enum Told {
    Whole,
    CutShort,
    Nothing,
}

#[derive(Debug, Clone, Copy)]
enum Step {
    /// Eileen opens the video's link.
    Open(usize, Told),
    /// Eileen opens a page of search results.
    Search,
    /// An app starts to show the video or a song of that title, by the link opened or by the
    /// user's own hand.
    Show(usize, usize),
    /// An app reports again what it shows.
    Again(usize),
    Seconds(i64),
}

fn a_step() -> impl Strategy<Value = Step> {
    let told = proptest::sample::select(vec![Told::Whole, Told::CutShort, Told::Nothing]);
    prop_oneof![
        4 => (0..VIDEOS.len(), told).prop_map(|(video, told)| Step::Open(video, told)),
        1 => Just(Step::Search),
        6 => (0..VIDEOS.len(), 0..APPS.len()).prop_map(|(video, app)| Step::Show(video, app)),
        3 => (0..APPS.len()).prop_map(Step::Again),
        1 => (1_i64..180).prop_map(Step::Seconds),
    ]
}

proptest! {
    #[test]
    fn every_link_to_a_video_names_it_and_takes_a_start(
        id in "[A-Za-z0-9_-]{11}",
        start in any::<u32>(),
        host in proptest::sample::select(vec!["www.youtube.com", "youtube.com", "m.youtube.com"]),
        path in proptest::sample::select(vec!["shorts", "live", "embed", "v"]),
        extra in "[a-z]{1,8}=[A-Za-z0-9%]{0,8}",
    ) {
        prop_assume!(!extra.starts_with("v="));
        for link in [
            format!("https://{host}/watch?v={id}&{extra}"),
            format!("https://{host}/watch?{extra}&x=1&v={id}#t"),
            format!("https://{host}/{path}/{id}?{extra}"),
            format!("https://youtu.be/{id}?{extra}"),
        ] {
            prop_assert_eq!(youtube_video_id(&link), Some(id.as_str()), "{}", link);
            let opened = url_at(&link, Some(start));
            prop_assert_eq!(opened, format!("https://www.youtube.com/watch?v={id}&t={start}s"));
        }
    }

    #[test]
    fn a_title_matches_itself_and_its_page_or_nothing(title in "\\PC{0,40}") {
        prop_assume!(!title.to_lowercase().contains("youtube"));
        let itself = titles_match(&title, &title);
        for page in [format!("{title} - YouTube"), format!("(12) {title} - YouTube")] {
            prop_assert_eq!(titles_match(&title, &page), itself, "{}", page);
            prop_assert_eq!(titles_match(&page, &title), itself, "{}", page);
        }
        let longer = format!("{title} x");
        prop_assert!(!titles_match(&title, &longer), "{}", longer);
    }

    #[test]
    fn a_position_is_always_finite_and_within_the_length(
        position_s in any::<f64>(),
        updated in any::<i64>(),
        rate in proptest::option::of(any::<f64>()),
        playing in any::<bool>(),
        end_s in proptest::option::of(any::<f64>()),
        now in any::<i64>(),
    ) {
        let timeline = Timeline { position_s, updated: WallTime(updated), rate, playing, end_s };
        if let Some(position) = timeline.position_at(WallTime(now)) {
            prop_assert!(position.is_finite() && position >= 0.0);
            if let Some(end) = end_s.filter(|end| *end > 0.0 && *end >= position_s) {
                prop_assert!(position <= end);
            }
        }
    }

    /// Told nothing wrong, the history never offers a link under another video's title, gives
    /// the link opened last its title once its app starts to show it, and keeps one entry for
    /// each thing an app shows.
    #[test]
    fn a_link_is_offered_only_under_its_own_title(
        steps in proptest::collection::vec(a_step(), 1..60),
    ) {
        let link = |video: usize| {
            youtube_watch_url(VIDEOS[video].0, None).expect("a video id")
        };
        let mut history = MediaHistory::new();
        // The title each app shows, the link that waits for its own, and those that had it once.
        let mut shows: [Option<&str>; APPS.len()] = [None; APPS.len()];
        let mut waiting: Option<(usize, i64)> = None;
        let mut named = [false; VIDEOS.len()];
        let mut now = 1;
        for step in steps {
            now += 1;
            let app = match step {
                Step::Seconds(seconds) => {
                    now += seconds;
                    continue;
                }
                Step::Search => {
                    history.opened("https://www.youtube.com/results?q=x", APPS[0], None, &[], t(now));
                    waiting = None;
                    continue;
                }
                Step::Open(video, told) => {
                    let title = VIDEOS[video].1;
                    let start: String = title.chars().take(title.len() - 2).collect();
                    let expected = match told {
                        Told::Whole => Some(title.to_owned()),
                        Told::CutShort => Some(format!("{start}...")),
                        Told::Nothing => None,
                    };
                    let on_show: Vec<_> =
                        shows[0].iter().map(|shown| session(shown, true)).collect();
                    history.opened(&link(video), APPS[0], expected.as_deref(), &on_show, t(now));
                    let known = matches!(told, Told::Whole) || named[video];
                    waiting = (known && shows[0] != Some(title)).then_some((video, now));
                    continue;
                }
                Step::Show(video, app) => {
                    shows[app] = Some(VIDEOS[video].1);
                    app
                }
                Step::Again(app) => app,
            };
            let Some(title) = shows[app] else { continue };
            history.seen(title, APPS[app], None, t(now));
            let front = &history.entries()[0];
            prop_assert_eq!((front.title.as_str(), front.app.as_str()), (title, APPS[app]));
            let shown = waiting.filter(|(video, since)| {
                app == 0
                    && VIDEOS[*video].1 == title
                    && (now - since) * 1_000_000 <= EXPECTED_WITHIN_US
            });
            if let Some((video, _)) = shown {
                prop_assert_eq!(front.url.clone(), Some(link(video)));
                named[video] = true;
                waiting = None;
            }
            for entry in history.refs(usize::MAX) {
                let Some(url) = entry.url else { continue };
                let own = (0..VIDEOS.len()).find(|video| link(*video) == url);
                prop_assert_eq!(own.map(|video| VIDEOS[video].1), Some(entry.title.as_str()));
                prop_assert_eq!(entry.app.as_str(), APPS[0]);
            }
            let same = history.entries().iter().filter(|entry| {
                entry.title == title && entry.app == APPS[app] && entry.url.is_none()
            });
            prop_assert_eq!(same.count(), usize::from(front.url.is_none()));
        }
    }
}
