//! Media for `apps_media` and `apps_open_url` (BUILD.md section 2.7, the media part): the
//! media history that "play that timelapse" resolves against, where a session is now
//! ([`Timeline`]), whether a session shows the title a load or seek waits for, `reuse_playing`'s
//! choice of a session to seek instead of opening a URL again, and `YouTube` links: the video a
//! link names and the URL that opens it at a start.
//!
//! Every URL Eileen opens and every title the media sessions report goes into the history,
//! newest first, at most [`MAX_ENTRIES`]. A session reports a title and an app but no URL, so a
//! URL gets its title when the app that opened it starts to show the one expected of it, and is
//! kept out of results until then. A model wrote the expected title, perhaps from a page's text,
//! so it must not by itself decide what "play that timelapse" opens another day. A URL that never
//! gets a title costs a search, and one with another video's title opens the wrong thing, so only
//! the URL opened last can get one, and never from a title that was cut short.
//!
//! The caller passes the time in, and names an app the same way in every call. Titles and app
//! names come from web pages and other apps, so they are sanitized and cut before they are kept.

use std::borrow::Cow;

use eileen_contracts::desktop::sanitize;
use eileen_contracts::ids::WallTime;
use eileen_contracts::intent::MediaRef;
use eileen_contracts::tools::apps::{AppsOpenUrl, FileKind, MediaStatus};

use crate::recent::Candidate;

/// The most entries the history keeps.
pub const MAX_ENTRIES: usize = 200;
/// The longest URL the history keeps, in bytes: as long as `apps_open_uri` reads.
pub const MAX_URL_BYTES: usize = 2048;
/// How long after Eileen opened a URL a session that starts to show the expected title is taken
/// for it, microseconds: time for a browser to start and an ad to pass.
pub const EXPECTED_WITHIN_US: i64 = 120 * 1_000_000;
/// The fewest characters of a title cut short that say which one it is.
const MIN_CUT_CHARS: usize = 15;
/// The most characters kept of a title or an app's name, and the most compared.
pub(crate) const MAX_TITLE_CHARS: usize = 300;
/// The suffix a `YouTube` page's own title carries. A session shows the page's title until the
/// site publishes the video's.
const YOUTUBE_SUFFIX: &str = " - youtube";
/// The most digits of the count of unread notifications a `YouTube` page's title starts with,
/// `(3) `. A year in brackets has four.
const MAX_COUNT_DIGITS: usize = 3;
/// The length of a `YouTube` video id.
const VIDEO_ID_LEN: usize = 11;
/// `YouTube` Music's host, whose links open its own player and are kept as they are.
const YOUTUBE_MUSIC: &str = "music.youtube.com";
/// The hosts of `YouTube`'s video pages.
const YOUTUBE_HOSTS: &[&str] = &[
    "www.youtube.com",
    "youtube.com",
    "m.youtube.com",
    "www.youtube-nocookie.com",
    "youtube-nocookie.com",
];
/// Words as long as a video id that stand in its place in a link to a list or a channel.
const NOT_VIDEO_IDS: &[&str] = &["videoseries", "live_stream"];

/// One item of the media history.
#[derive(Debug, Clone, PartialEq)]
pub struct MediaEntry {
    /// Its title as a session showed it, on one line; empty while none has.
    pub title: String,
    /// The URL Eileen opened it by, for a `YouTube` video its watch URL without a start.
    pub url: Option<String>,
    /// The app that showed it; empty while none has.
    pub app: String,
    /// The last position seen, seconds.
    pub position_s: Option<f64>,
    /// When it was last opened or seen.
    pub at: WallTime,
}

impl MediaEntry {
    /// An entry with nothing known but the URL and the time.
    const fn new(url: Option<String>, at: WallTime) -> Self {
        Self { title: String::new(), url, app: String::new(), position_s: None, at }
    }
}

/// The URL opened last, until its app shows a title that is its own.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Awaited {
    url: String,
    app: String,
    /// The title it had before and the one expected of it now.
    titles: Vec<String>,
    since: WallTime,
}

/// The media history, newest first.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MediaHistory {
    entries: Vec<MediaEntry>,
    awaited: Option<Awaited>,
}

impl MediaHistory {
    /// An empty history.
    #[must_use]
    pub const fn new() -> Self {
        Self { entries: Vec::new(), awaited: None }
    }

    /// Eileen opened `url` in `app`, whose sessions just before were `on_show`. The entry for
    /// the same URL, or for the same `YouTube` video by any link, moves to the front and keeps
    /// its title.
    ///
    /// The URL waits for `app` to start showing `expected_title`, or the title it had before, and
    /// the one opened before it waits no longer: this may be the page the user picks the video
    /// from instead. A title already on show is not waited for, since its next report says
    /// nothing about `url`, and nor is any for a `YouTube` page that names no single video, such
    /// as its results. An empty URL and one over [`MAX_URL_BYTES`] are not kept.
    pub fn opened(
        &mut self,
        url: &str,
        app: &str,
        expected_title: Option<&str>,
        on_show: &[MediaStatus],
        at: WallTime,
    ) {
        self.awaited = None;
        if url.is_empty() || url.len() > MAX_URL_BYTES {
            return;
        }
        let url = without_start(url);
        let mut entry = self.take(&url, at);
        entry.at = at;
        if youtube_page(&url).is_none_or(|(_, video)| video.is_some()) {
            let mut titles = vec![entry.title.clone()];
            titles.extend(expected_title.map(one_line));
            titles.retain(|title| !on_show.iter().any(|shown| titles_match(title, &shown.title)));
            self.awaited =
                Some(Awaited { url: url.into_owned(), app: one_line(app), titles, since: at });
        }
        self.push_front(entry);
    }

    /// A media session of `app` showed `title`. The first of these takes the title, the app and
    /// the position and moves to the front:
    ///
    /// 1. the URL Eileen opened last, when `app` opened it at most [`EXPECTED_WITHIN_US`] ago
    ///    and it waits for this title. An entry this app already has under the title without a
    ///    URL is taken for the same video and dropped;
    /// 2. the newest entry `app` has shown under this title. The same title in another app is
    ///    another entry, since a song and a video often share one;
    /// 3. a new entry without a URL.
    ///
    /// A title with nothing to see in it is ignored.
    pub fn seen(&mut self, title: &str, app: &str, position_s: Option<f64>, at: WallTime) {
        let (title, app) = (one_line(title), one_line(app));
        let shown = Comparable::new(&title);
        if shown.title.is_empty() {
            return;
        }
        let has_title =
            |entry: &MediaEntry| entry.app == app && Comparable::new(&entry.title).matches(&shown);
        let awaited = self.awaited.take_if(|awaited| {
            awaited.app == app
                && at.0.saturating_sub(awaited.since.0) <= EXPECTED_WITHIN_US
                && awaited.titles.iter().any(|title| Comparable::new(title).matches(&shown))
        });
        let mut entry = if let Some(awaited) = awaited {
            let entry = self.take(&awaited.url, at);
            self.entries.retain(|other| other.url.is_some() || !has_title(other));
            entry
        } else {
            let index = self.entries.iter().position(has_title);
            index.map_or_else(|| MediaEntry::new(None, at), |index| self.entries.remove(index))
        };
        // A page's title may carry a count, so it never replaces the same title without one.
        if !(shown.of_page && Comparable::new(&entry.title).matches(&shown)) {
            entry.title = title;
        }
        entry.app = app;
        entry.position_s = position_s.filter(|p| p.is_finite() && *p >= 0.0).or(entry.position_s);
        entry.at = at;
        self.push_front(entry);
    }

    /// The entries, newest first, those no session has shown included.
    #[must_use]
    pub fn entries(&self) -> &[MediaEntry] {
        &self.entries
    }

    /// The newest `limit` entries a session has shown, as the resolver's context holds them.
    #[must_use]
    pub fn refs(&self, limit: usize) -> Vec<MediaRef> {
        self.shown()
            .take(limit)
            .map(|entry| MediaRef {
                title: entry.title.clone(),
                url: entry.url.clone(),
                app: entry.app.clone(),
                at: entry.at,
            })
            .collect()
    }

    /// The entries a session has shown, as `apps_recent` candidates of kind `Media`.
    #[must_use]
    pub fn candidates(&self) -> Vec<Candidate> {
        self.shown()
            .map(|entry| Candidate {
                title: entry.title.clone(),
                url: entry.url.clone(),
                path: None,
                kind: FileKind::Media,
                last_used: entry.at,
                focus_s: 0,
            })
            .collect()
    }

    fn shown(&self) -> impl Iterator<Item = &MediaEntry> {
        self.entries.iter().filter(|entry| !entry.title.is_empty())
    }

    /// Takes out the entry for `url`, or makes one.
    fn take(&mut self, url: &str, at: WallTime) -> MediaEntry {
        let index = self.entries.iter().position(|entry| entry.url.as_deref() == Some(url));
        index.map_or_else(
            || MediaEntry::new(Some(url.to_owned()), at),
            |index| self.entries.remove(index),
        )
    }

    /// Adds the newest entry. A full history first drops the oldest URL no session has shown,
    /// else the oldest entry without a URL, which "play that" cannot open, else the oldest.
    fn push_front(&mut self, entry: MediaEntry) {
        if self.entries.len() >= MAX_ENTRIES {
            let oldest = |goes: fn(&MediaEntry) -> bool| self.entries.iter().rposition(goes);
            let gone = oldest(|entry| entry.title.is_empty())
                .or_else(|| oldest(|entry| entry.url.is_none()))
                .unwrap_or(MAX_ENTRIES - 1);
            self.entries.remove(gone);
        }
        self.entries.insert(0, entry);
    }
}

/// Whether two titles are the same: equal once case, runs of whitespace, invisible characters,
/// the shape of quotes and dashes, and what a `YouTube` page adds around the video's title are
/// set aside. A longer or shorter title is another video's. A title cannot tell apart two
/// uploads of the same name, nor a page's count of unread notifications from a number the
/// video's own title starts with.
#[must_use]
pub fn titles_match(expected: &str, seen: &str) -> bool {
    Comparable::new(expected).matches(&Comparable::new(seen))
}

/// Whether a session that started after a URL was opened shows the title a load or seek waits
/// for: the same one ([`titles_match`]), or one that goes on from an expected title that was cut
/// short (`Mount Rainier Timelapse in ...`), as a results page cuts long ones. Other videos may
/// begin the same way, so the history and `reuse_playing` go by the whole title only.
#[must_use]
pub fn shows_expected(expected: &str, seen: &str) -> bool {
    let (expected, seen) = (Comparable::new(expected), Comparable::new(seen));
    let goes_on = |start: &str| {
        start.chars().count() >= MIN_CUT_CHARS
            && (seen.title.starts_with(start)
                || seen.uncounted.as_deref().is_some_and(|title| title.starts_with(start)))
    };
    expected.matches(&seen)
        || expected
            .title
            .strip_suffix("...")
            .or_else(|| expected.title.strip_suffix('\u{2026}'))
            .is_some_and(|start| goes_on(start.trim_end()))
}

/// The session `reuse_playing` seeks instead of opening `args.url` again: one showing
/// `args.wait_for_media_title` in full, a playing one before a paused one, which the caller also
/// has to play. `sessions` are those of the app that would open the URL, since a song in another
/// app may have a video's title. `None` when reuse is off, no title is expected, or no session
/// shows it.
#[must_use]
pub fn session_to_reuse<'a>(
    args: &AppsOpenUrl,
    sessions: &'a [MediaStatus],
) -> Option<&'a MediaStatus> {
    let expected = args.wait_for_media_title.as_deref().filter(|_| args.reuse_playing)?;
    sessions
        .iter()
        .filter(|session| titles_match(expected, &session.title))
        .min_by_key(|session| !session.playing)
}

/// What a media session last reported about where it is. The system's media controls publish a
/// snapshot when something changes, not a clock: Chromium reports again only when its rate or
/// length changes, or when the position a reader would work out is more than 100 ms off.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Timeline {
    /// The position at `updated`, seconds.
    pub position_s: f64,
    /// When the app reported it.
    pub updated: WallTime,
    /// The playback rate it reported: 0 while it stands still, below 0 while it runs backwards.
    /// `None` when it reports none, which counts as 1.
    pub rate: Option<f64>,
    /// Whether the session says it is playing.
    pub playing: bool,
    /// The length, seconds, when the app reports one.
    pub end_s: Option<f64>,
}

impl Timeline {
    /// Where the session is at `now`, seconds: the reported position, moved while playing by the
    /// rate for the time since the report, and kept between the start and the end. `None` for a
    /// position below 0, and for a report dated 1970 or before: that is a time nobody set
    /// (Windows' is in 1601), and counting from there would give a position centuries long.
    #[must_use]
    pub fn position_at(&self, now: WallTime) -> Option<f64> {
        if self.updated.0 <= 0 || !self.position_s.is_finite() || self.position_s < 0.0 {
            return None;
        }
        // A length below the position is out of date, and 0 is how Windows says it knows none.
        let end = self.end_s.filter(|end| end.is_finite() && *end > 0.0 && *end >= self.position_s);
        let rate = self.rate.filter(|rate| rate.is_finite()).unwrap_or(1.0);
        #[expect(clippy::cast_precision_loss, reason = "microseconds since the last report")]
        let elapsed_s = now.0.saturating_sub(self.updated.0).max(0) as f64 / 1_000_000.0;
        let moved_s = if self.playing { elapsed_s * rate } else { 0.0 };
        Some((self.position_s + moved_s).max(0.0).min(end.unwrap_or(f64::MAX)))
    }
}

/// The video a `YouTube` link names: `watch?v=`, `/shorts/`, `/live/`, `/embed/` and `/v/` on
/// `YouTube`'s own hosts, and `youtu.be`. Links that name no single video, other hosts,
/// `YouTube` Music and anything but https give `None`.
#[must_use]
pub fn youtube_video_id(url: &str) -> Option<&str> {
    youtube_page(url).filter(|(host, _)| host != YOUTUBE_MUSIC)?.1
}

/// The host of one of `YouTube`'s pages, `YouTube` Music's included, and the one video it names.
fn youtube_page(url: &str) -> Option<(String, Option<&str>)> {
    let rest = url.strip_prefix("https://")?;
    let rest = rest.split_once('#').map_or(rest, |(page, _fragment)| page);
    let (page, query) = rest.split_once('?').unwrap_or((rest, ""));
    let (host, path) = page.split_once('/').unwrap_or((page, ""));
    let host = host.to_ascii_lowercase();
    let mut parts = path.split('/');
    let id = if host == "youtu.be" {
        parts.next()
    } else if host == YOUTUBE_MUSIC || YOUTUBE_HOSTS.contains(&host.as_str()) {
        match parts.next() {
            Some("watch") => query.split('&').find_map(|pair| pair.strip_prefix("v=")),
            Some("shorts" | "live" | "embed" | "v") => parts.next(),
            _ => None,
        }
    } else {
        return None;
    };
    Some((host, id.filter(|id| is_video_id(id) && !NOT_VIDEO_IDS.contains(id))))
}

/// The `YouTube` watch URL for a video id, starting at `start_s` seconds (`&t=<s>s`). A start of
/// 0 is written too, because `YouTube` otherwise may resume where the viewer stopped last time.
/// `None` unless the id is 11 letters, digits, `-` or `_`.
#[must_use]
pub fn youtube_watch_url(video_id: &str, start_s: Option<u32>) -> Option<String> {
    is_video_id(video_id).then(|| match start_s {
        Some(start) => format!("https://www.youtube.com/watch?v={video_id}&t={start}s"),
        None => format!("https://www.youtube.com/watch?v={video_id}"),
    })
}

/// The address that opens `url` at `start_s`: for a `YouTube` video its watch URL with that
/// start, whatever start `url` had; otherwise `url` itself, whose session is sought once it plays.
#[must_use]
pub fn url_at(url: &str, start_s: Option<u32>) -> Cow<'_, str> {
    start_s
        .and_then(|start| youtube_watch_url(youtube_video_id(url)?, Some(start)))
        .map_or(Cow::Borrowed(url), Cow::Owned)
}

/// A URL as the history keeps it: a `YouTube` video's watch URL without a start, so that every
/// link to a video finds its entry and a start asked for once does not come back. Others as given.
fn without_start(url: &str) -> Cow<'_, str> {
    youtube_video_id(url)
        .and_then(|id| youtube_watch_url(id, None))
        .map_or(Cow::Borrowed(url), Cow::Owned)
}

fn is_video_id(id: &str) -> bool {
    id.len() == VIDEO_ID_LEN
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// A title as it is kept: sanitized, on one line, at most [`MAX_TITLE_CHARS`] characters.
fn one_line(title: &str) -> String {
    let clean = sanitize(title, MAX_TITLE_CHARS).into_inner();
    clean.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A title for comparison.
struct Comparable {
    /// Lowercase, single spaces, no invisible characters, plain quotes and dashes, and without a
    /// `YouTube` page's suffix.
    title: String,
    /// Whether it had that suffix, so it is the page's title and not the site's own.
    of_page: bool,
    /// The same without the count of unread notifications, when a page's title starts with one.
    uncounted: Option<String>,
}

impl Comparable {
    fn new(title: &str) -> Self {
        let plain: String =
            sanitize(title, MAX_TITLE_CHARS).into_inner().chars().filter_map(plain).collect();
        let title = plain.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ");
        // Every copy of the suffix goes, for a video whose own title ends in one.
        let video = title.trim_end_matches(YOUTUBE_SUFFIX);
        let of_page = video.len() < title.len();
        let uncounted = if of_page { without_count(video).map(str::to_owned) } else { None };
        Self { title: video.to_owned(), of_page, uncounted }
    }

    /// Whether both name the same title; an empty one names none. Only one side may drop its
    /// count, because "(1) Intro" and "(2) Intro" may be two parts of a series.
    fn matches(&self, other: &Self) -> bool {
        !self.title.is_empty()
            && (self.title == other.title
                || self.uncounted.as_ref() == Some(&other.title)
                || other.uncounted.as_ref() == Some(&self.title))
    }
}

/// A character as it is compared: curly and low quotes and the Unicode dashes as the plain ones,
/// and the zero-width characters, soft hyphens and variation selectors that sanitizing keeps
/// left out.
const fn plain(c: char) -> Option<char> {
    match c {
        '\u{200b}'..='\u{200d}' | '\u{ad}' | '\u{fe00}'..='\u{fe0f}' => None,
        '\u{2018}'..='\u{201b}' => Some('\''),
        '\u{201c}'..='\u{201f}' => Some('"'),
        '\u{2010}'..='\u{2015}' => Some('-'),
        other => Some(other),
    }
}

/// A page's title without the `(3) ` it starts with, when it does.
fn without_count(title: &str) -> Option<&str> {
    let (count, rest) = title.strip_prefix('(')?.split_once(") ")?;
    let digits = count.strip_suffix('+').unwrap_or(count);
    let counts = (1..=MAX_COUNT_DIGITS).contains(&digits.len())
        && digits.bytes().all(|b| b.is_ascii_digit());
    counts.then_some(rest)
}

#[cfg(test)]
mod tests;
