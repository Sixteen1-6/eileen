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
    history.opened("https://youtu.be/abcdefghijk?t=930", Some(TITLE), &[], t(DAY_S));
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
    history.opened("https://example.com/v", Some(TITLE), &[], t(1));
    assert_eq!(listed(&history), [("", Some("https://example.com/v"), "")], "the URL is kept");
    assert!(history.refs(10).is_empty() && history.candidates().is_empty(), "but not offered");
    history.seen("Another Video", "chrome", None, t(2));
    history.seen(TITLE, "chrome", None, t(EXPECTED_WITHIN_US / 1_000_000 + 2));
    assert!(
        history.candidates().iter().all(|candidate| candidate.url.is_none()),
        "neither another title nor the same one long after is its own"
    );
}

#[test]
fn a_title_already_on_show_does_not_name_a_link() {
    for expected in [TITLE, "Mount Rainier Timel..."] {
        let mut history = MediaHistory::new();
        history.seen(TITLE, "chrome", None, t(1));
        history.opened(URL, Some(expected), &[session("Song", true), session(TITLE, false)], t(2));
        history.seen(TITLE, "chrome", None, t(3));
        history.seen("Mount Rainier Timelapse, 10 Hours", "chrome", None, t(4));
        assert_eq!(
            listed(&history),
            [
                ("Mount Rainier Timelapse, 10 Hours", None, "chrome"),
                (TITLE, None, "chrome"),
                ("", Some(URL), ""),
            ],
            "the tab that was open reported again; what the link shows is another title"
        );
    }
}

#[test]
fn a_second_report_stays_with_the_link_that_took_the_first() {
    let mut history = MediaHistory::new();
    history.opened(URL, Some(TITLE), &[], t(1));
    history.opened(OTHER_URL, Some(TITLE), &[], t(2));
    for at in 3..6 {
        history.seen(TITLE, "chrome", None, t(at));
        assert_eq!(
            listed(&history),
            [(TITLE, Some(OTHER_URL), "chrome"), ("", Some(URL), "")],
            "the first never played, so the second was opened instead"
        );
    }
}

#[test]
fn a_shown_title_outlives_what_is_expected_later() {
    let mut history = MediaHistory::new();
    history.opened(URL, Some(TITLE), &[], t(1));
    history.seen(TITLE, "chrome", Some(9.0), t(2));
    history.opened(URL, Some("Rainier video"), &[], t(DAY_S));
    assert_eq!(listed(&history), [(TITLE, Some(URL), "chrome")]);
    assert_eq!(history.entries()[0].at, t(DAY_S));
    history.seen(TITLE, "chrome", None, t(DAY_S + 5));
    assert_eq!(listed(&history), [(TITLE, Some(URL), "chrome")]);
    assert_eq!(history.entries()[0].position_s, Some(9.0), "a report without one changes nothing");
}

#[test]
fn a_video_whose_title_changed_takes_the_new_one() {
    let mut history = MediaHistory::new();
    history.opened(URL, Some("Rainier, First Cut"), &[], t(1));
    history.seen("Rainier, First Cut", "chrome", None, t(2));
    history.opened(URL, Some(TITLE), &[], t(DAY_S));
    assert_eq!(history.refs(1)[0].title, "Rainier, First Cut", "nothing has shown the new one yet");
    history.seen(TITLE, "chrome", None, t(DAY_S + 1));
    assert_eq!(listed(&history), [(TITLE, Some(URL), "chrome")]);
}

#[test]
fn a_title_a_results_page_cut_short_still_finds_its_video() {
    let whole = "Mount Rainier Timelapse in 4K with the Milky Way";
    for cut in ["Mount Rainier Timelapse in ...", "Mount Rainier Timelapse in\u{2026}"] {
        let mut history = MediaHistory::new();
        history.seen(whole, "chrome", None, t(1));
        history.opened(URL, Some(cut), &[], t(DAY_S));
        history.seen(&format!("(2) {whole} - YouTube"), "chrome", None, t(DAY_S + 1));
        history.seen(whole, "chrome", None, t(DAY_S + 2));
        assert_eq!(listed(&history), [(whole, Some(URL), "chrome")], "{cut}");
        assert!(shows_expected(cut, whole) && !titles_match(cut, whole), "{cut}");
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
    history.opened(URL, Some("Intro"), &[], t(1));
    history.seen("Intro", "chrome", Some(200.0), t(2));
    history.seen("Intro", "spotify", Some(5.0), t(3));
    assert_eq!(listed(&history), [song, video], "the song starts once the video has shown");
    history.opened(URL, None, &[session("Intro", true)], t(4));
    history.seen("Intro", "spotify", Some(6.0), t(5));
    history.seen("Intro", "chrome", Some(201.0), t(6));
    assert_eq!(listed(&history), [video, song], "the song plays on while the video starts again");
    assert_eq!(history.entries()[0].position_s, Some(201.0));
    assert_eq!(history.entries()[1].position_s, Some(6.0));
    history.opened(OTHER_URL, Some("Intro"), &[], t(DAY_S));
    history.seen("Intro", "chrome", None, t(DAY_S + 1));
    assert_eq!(
        listed(&history),
        [("Intro", Some(OTHER_URL), "chrome"), video, song],
        "another upload drops neither the first one nor the song"
    );
}

#[test]
fn a_link_is_found_in_whichever_browser_shows_it() {
    let mut history = MediaHistory::new();
    history.opened(URL, Some(TITLE), &[], t(1));
    history.seen(TITLE, "chrome", None, t(2));
    history.opened(URL, None, &[], t(DAY_S));
    history.seen(TITLE, "edge", None, t(DAY_S + 1));
    assert_eq!(listed(&history), [(TITLE, Some(URL), "edge")], "under the title it had before");
}

#[test]
fn one_video_is_one_entry_whatever_link_opened_it() {
    let mut history = MediaHistory::new();
    history.opened("https://youtu.be/abcdefghijk?t=930", None, &[], t(1));
    history.opened(OTHER_URL, None, &[], t(2));
    history.opened("https://www.youtube.com/watch?v=abcdefghijk&t=70s", None, &[], t(3));
    history.opened("https://example.com/a", None, &[], t(4));
    history.opened("https://example.com/a", None, &[], t(5));
    assert_eq!(
        listed(&history),
        [("", Some("https://example.com/a"), ""), ("", Some(URL), ""), ("", Some(OTHER_URL), "")]
    );
    assert_eq!(history.entries()[0].at, t(5));
}

#[test]
fn a_full_history_drops_what_play_that_cannot_open_first() {
    let mut history = MediaHistory::new();
    history.opened(URL, Some(TITLE), &[], t(1));
    history.seen(TITLE, "chrome", None, t(2));
    history.opened("https://example.com/page", None, &[], t(3));
    for i in 0..MAX_ENTRIES {
        let at = t(i64::try_from(i).unwrap() + 4);
        history.seen(&format!("Track {i}"), "spotify", None, at);
    }
    let last = MAX_ENTRIES - 1;
    assert_eq!(history.entries().len(), MAX_ENTRIES);
    assert_eq!(history.entries()[last].url.as_deref(), Some(URL), "the link outlives the songs");
    assert_eq!(history.entries()[last - 1].title, "Track 1", "the page and the oldest song went");
    history.opened(OTHER_URL, Some("Next"), &[], t(1000));
    history.seen("One more", "spotify", None, t(1001));
    history.seen("Next", "chrome", None, t(1002));
    assert_eq!(history.entries()[0].url.as_deref(), Some(OTHER_URL), "a link waits for its title");
    for i in 0..=MAX_ENTRIES {
        history.opened(&format!("https://example.com/{i}"), Some("Page"), &[], t(2000));
    }
    assert_eq!(history.entries().len(), MAX_ENTRIES);
    assert!(history.entries().iter().all(|entry| entry.title.is_empty()), "then the oldest");
    history.seen("Song", "spotify", None, t(2001));
    assert_eq!(history.entries().len(), MAX_ENTRIES);
    assert_eq!(history.entries()[0].title, "Song", "what was just seen is never the one to go");
}

#[test]
fn what_cannot_be_used_is_not_kept() {
    let mut history = MediaHistory::new();
    history.opened("", Some(TITLE), &[], t(1));
    history.opened(&format!("https://{}", "x".repeat(MAX_URL_BYTES)), None, &[], t(1));
    history.seen("  \u{200b} ", "chrome", None, t(1));
    assert!(history.entries().is_empty(), "no URL, one too long and a title nobody can see");
    history.opened(&format!("https://{}", "x".repeat(MAX_URL_BYTES - 8)), None, &[], t(1));
    assert_eq!(history.entries().len(), 1);
    history.seen("Song", "spotify", Some(3.0), t(2));
    for position in [None, Some(-1.0), Some(f64::NAN), Some(f64::INFINITY)] {
        history.seen("Song", "spotify", position, t(3));
        assert_eq!(history.entries()[0].position_s, Some(3.0), "{position:?}");
    }
}

#[test]
fn titles_are_kept_clean_on_one_line_and_as_the_site_gives_them() {
    let mut history = MediaHistory::new();
    let kept = "x".repeat(MAX_TITLE_CHARS);
    let long = format!("{kept}, and more");
    history.seen("A\u{202e} title\r\nover\u{7} lines ", "chrome", None, t(1));
    history.seen(&long, "chrome", None, t(2));
    history.seen(&long, "chrome", None, t(3));
    history.seen("(3) Mount Rainier Timelapse - YouTube", "chrome", None, t(4));
    assert_eq!(history.entries()[0].title, "(3) Mount Rainier Timelapse - YouTube");
    history.seen(TITLE, "chrome", None, t(5));
    history.seen("(4) Mount Rainier Timelapse - YouTube", "chrome", None, t(6));
    let titles: Vec<_> = history.entries().iter().map(|entry| entry.title.as_str()).collect();
    assert_eq!(titles, [TITLE, kept.as_str(), "A title over lines"]);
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

/// The videos of [`a_link_is_offered_only_under_its_own_title`]: two uploads of one title, one
/// that starts like them, and one whose title is too short to be told by its start.
const VIDEOS: [(&str, &str); 4] = [
    ("aaaaaaaaaaa", "Mount Rainier Timelapse in 4K"),
    ("bbbbbbbbbbb", "Mount Rainier Timelapse in 4K"),
    ("ccccccccccc", "Mount Rainier by Night"),
    ("ddddddddddd", "Intro"),
];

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
    /// The browser starts to show the video, by that link or by the user's own hand, or the
    /// music app a song of that title.
    Show(usize, bool),
    /// The browser or the music app reports again what it shows.
    Again(bool),
    Minutes(i64),
}

fn a_step() -> impl Strategy<Value = Step> {
    let told = proptest::sample::select(vec![Told::Whole, Told::CutShort, Told::Nothing]);
    prop_oneof![
        3 => (0..VIDEOS.len(), told).prop_map(|(video, told)| Step::Open(video, told)),
        3 => (0..VIDEOS.len(), any::<bool>()).prop_map(|(video, web)| Step::Show(video, web)),
        2 => any::<bool>().prop_map(Step::Again),
        1 => (1_i64..15).prop_map(Step::Minutes),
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

    /// Told nothing wrong, the history never offers a link under another video's title, gives a
    /// link its title as soon as a session starts to show it, and keeps to that link after.
    #[test]
    fn a_link_is_offered_only_under_its_own_title(
        steps in proptest::collection::vec(a_step(), 1..60),
    ) {
        let link = |video: usize| {
            youtube_watch_url(VIDEOS[video].0, None).expect("a video id")
        };
        let mut history = MediaHistory::new();
        // The title each app shows, the links that wait for theirs, and those that had it once.
        let mut shows: [Option<&str>; 2] = [None, None];
        let mut waiting: Vec<(usize, i64)> = Vec::new();
        let mut named = [false; VIDEOS.len()];
        let mut now = 1;
        for step in steps {
            now += 1;
            let shown = match step {
                Step::Minutes(minutes) => {
                    now += minutes * 60;
                    continue;
                }
                Step::Open(video, told) => {
                    let title = VIDEOS[video].1;
                    let start: String = title.chars().take(title.len() - 3).collect();
                    let expected = match told {
                        Told::Whole => Some(title.to_owned()),
                        Told::CutShort => Some(format!("{start}...")),
                        Told::Nothing => None,
                    };
                    let on_show: Vec<_> =
                        shows.iter().flatten().map(|shown| session(shown, true)).collect();
                    history.opened(&link(video), expected.as_deref(), &on_show, t(now));
                    waiting.retain(|(waits, _)| *waits != video);
                    let told = match told {
                        Told::Whole => true,
                        Told::CutShort => title != "Intro",
                        Told::Nothing => named[video],
                    };
                    if told && !shows.contains(&Some(title)) {
                        waiting.push((video, now));
                    }
                    continue;
                }
                Step::Show(video, web) => {
                    shows[usize::from(web)] = Some(VIDEOS[video].1);
                    web
                }
                Step::Again(web) => web,
            };
            let Some(title) = shows[usize::from(shown)] else { continue };
            history.seen(title, if shown { "browser" } else { "music" }, None, t(now));
            let front = &history.entries()[0];
            prop_assert_eq!(front.title.as_str(), title);
            waiting.retain(|(_, since)| (now - since) * 1_000_000 <= EXPECTED_WITHIN_US);
            if let Some((video, _)) = waiting.iter().rfind(|(video, _)| VIDEOS[*video].1 == title) {
                prop_assert_eq!(front.url.clone(), Some(link(*video)));
                named[*video] = true;
            }
            waiting.retain(|(video, _)| VIDEOS[*video].1 != title);
            for entry in history.refs(usize::MAX) {
                let Some(url) = entry.url else { continue };
                let own = (0..VIDEOS.len()).find(|video| link(*video) == url);
                prop_assert_eq!(own.map(|video| VIDEOS[video].1), Some(entry.title.as_str()));
            }
        }
    }
}
