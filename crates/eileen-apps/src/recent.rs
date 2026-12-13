//! Recent-work ranking for `apps_recent` (BUILD.md section 2.7, "Recent work", and example B3):
//! candidates from the recent-work index and the media history, ranked by how well their names
//! match the request, how recently they were used, and how long the user had them in focus
//! (from the ledger, supplied by the caller). When names say nothing (`IMG_4412.psd`) or two
//! candidates stay close, the result is not confident, and the HUD shows a contact sheet.
//!
//! The caller passes the time in, so ranking is pure: the same index, request and time always
//! give the same order.

use std::cmp::Ordering;

use eileen_contracts::ids::WallTime;
use eileen_contracts::tools::apps::{FileKind, RecentHit, RecentOutput};

/// How many items a result holds when the request names no limit: a full contact sheet.
pub const DEFAULT_LIMIT: u8 = 9;
/// The most items a result holds.
pub const MAX_LIMIT: u8 = 50;
/// The least confidence of a best match that is confident.
pub const CONFIDENT_FLOOR: f64 = 0.35;
/// The least lead of the best match over the next for it to be confident.
pub const CONFIDENT_LEAD: f64 = 0.15;

/// Recency halves every three days.
const RECENCY_HALF_LIFE_US: f64 = 3.0 * 86_400_000_000.0;
/// Ten minutes in focus gives half the focus score.
const FOCUS_HALF_S: f64 = 600.0;
/// Words that say nothing about which item the user means.
const STOP_WORDS: &[&str] = &[
    "a", "an", "and", "at", "file", "for", "from", "i", "image", "in", "it", "last", "me", "my",
    "of", "on", "one", "open", "photo", "picture", "play", "that", "the", "this", "to", "video",
    "was", "were", "where", "which", "with", "working", "editing",
];
/// The prefixes cameras, phones and screen tools give file names.
const CAMERA_PREFIXES: &[&str] = &[
    "img",
    "dsc",
    "dscn",
    "dscf",
    "pxl",
    "vid",
    "mvi",
    "gopr",
    "gh01",
    "dji",
    "screenshot",
    "screen shot",
    "photo",
    "image",
    "untitled",
];

/// One item of the recent-work index or the media history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    /// Its title: a file name or a media title.
    pub title: String,
    /// Its URL, for web media.
    pub url: Option<String>,
    /// Its path, for a file.
    pub path: Option<String>,
    /// Its kind.
    pub kind: FileKind,
    /// When it was last used.
    pub last_used: WallTime,
    /// How long the user had it in focus, from the ledger, seconds.
    pub focus_s: u32,
}

/// Ranks `candidates` for `query`, keeping only `kinds` (every kind when empty), at most
/// `limit` items ([`DEFAULT_LIMIT`] when `None`, never more than [`MAX_LIMIT`]).
#[must_use]
pub fn rank(
    query: &str,
    kinds: &[FileKind],
    limit: Option<u8>,
    candidates: &[Candidate],
    now: WallTime,
) -> RecentOutput {
    let words = content_words(query);
    let mut scored: Vec<(f64, &Candidate)> = candidates
        .iter()
        .filter(|candidate| kinds.is_empty() || kinds.contains(&candidate.kind))
        .map(|candidate| (score(&words, candidate, now), candidate))
        .filter(|(score, _)| *score > 0.0)
        .collect();
    scored.sort_by(|(a, x), (b, y)| {
        b.partial_cmp(a)
            .unwrap_or(Ordering::Equal)
            .then(y.last_used.cmp(&x.last_used))
            .then_with(|| x.title.cmp(&y.title))
    });
    let confident = match scored.as_slice() {
        [(best, top), rest @ ..] => {
            let lead = rest.first().map_or(*best, |(next, _)| best - next);
            *best >= CONFIDENT_FLOOR && lead >= CONFIDENT_LEAD && !says_nothing(&top.title)
        }
        [] => false,
    };
    let limit = usize::from(limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT));
    let items: Vec<RecentHit> =
        scored.iter().take(limit).map(|(score, c)| hit(*score, c)).collect();
    RecentOutput { best: items.first().cloned(), confident, items }
}

/// Whether a title says nothing about its content: a camera, phone or screenshot name such as
/// `IMG_4412.psd`, or a name with no letters at all.
#[must_use]
pub fn says_nothing(title: &str) -> bool {
    let stem = file_stem(title).to_ascii_lowercase();
    let camera = CAMERA_PREFIXES.iter().any(|prefix| {
        stem.strip_prefix(prefix).is_some_and(|rest| !rest.chars().any(char::is_alphabetic))
    });
    camera || !stem.chars().any(char::is_alphabetic)
}

/// A candidate's score, 0 to 1: name match, then use (recency and focus time). When the
/// request has no content words ("the file I was working on") only use counts; a title that
/// says nothing keeps half its use score, since its name can neither match nor rule it out; a
/// telling title that matches no word is dropped.
fn score(words: &[String], candidate: &Candidate, now: WallTime) -> f64 {
    let age = now.0.saturating_sub(candidate.last_used.0).max(0);
    #[expect(clippy::cast_precision_loss, reason = "microseconds of age; a ratio is enough")]
    let recency = 0.5_f64.powf(age as f64 / RECENCY_HALF_LIFE_US);
    let focus = f64::from(candidate.focus_s) / (f64::from(candidate.focus_s) + FOCUS_HALF_S);
    let used = 0.6 * recency + 0.4 * focus;
    if words.is_empty() {
        return used;
    }
    if says_nothing(&candidate.title) {
        return 0.5 * used;
    }
    let name = name_match(words, &candidate.title);
    if name == 0.0 { 0.0 } else { 0.6 * name + 0.4 * used }
}

/// How much of the request's content words a title holds, 0 to 1: a whole word counts 1, a
/// word the title's word starts with (three letters or more) counts 0.6.
fn name_match(words: &[String], title: &str) -> f64 {
    let title_words = content_words(file_stem(title));
    let found: f64 = words
        .iter()
        .map(|word| {
            if title_words.iter().any(|t| t == word) {
                1.0
            } else if word.len() >= 3 && title_words.iter().any(|t| t.starts_with(word.as_str())) {
                0.6
            } else {
                0.0
            }
        })
        .sum();
    #[expect(clippy::cast_precision_loss, reason = "a handful of words")]
    let total = words.len() as f64;
    found / total
}

/// The lowercase words of a text, split at anything but letters and digits, without the stop
/// words.
fn content_words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .filter(|word| !STOP_WORDS.contains(&word.as_str()))
        .collect()
}

/// A title without a short file extension (`beach girl.psd` reads as `beach girl`).
fn file_stem(title: &str) -> &str {
    match title.rsplit_once('.') {
        Some((stem, ext))
            if !stem.is_empty()
                && (1..=5).contains(&ext.len())
                && ext.chars().all(char::is_alphanumeric) =>
        {
            stem
        }
        _ => title,
    }
}

/// The result entry for a scored candidate.
fn hit(score: f64, candidate: &Candidate) -> RecentHit {
    RecentHit {
        title: candidate.title.clone(),
        url: candidate.url.clone(),
        path: candidate.path.clone(),
        kind: candidate.kind,
        confidence: score.clamp(0.0, 1.0),
    }
}

#[cfg(test)]
mod tests {
    use eileen_contracts::ids::WallTime;
    use eileen_contracts::tools::apps::FileKind;

    use super::{Candidate, DEFAULT_LIMIT, rank, says_nothing};

    const DAY_US: i64 = 86_400_000_000;
    const NOW: WallTime = WallTime(1_800_000_000_000_000);

    fn item(title: &str, kind: FileKind, days_ago: i64, focus_s: u32) -> Candidate {
        Candidate {
            title: title.to_owned(),
            url: None,
            path: Some(format!(r"C:\Users\me\Pictures\{title}")),
            kind,
            last_used: WallTime(NOW.0 - days_ago * DAY_US),
            focus_s,
        }
    }

    fn titles(query: &str, items: &[Candidate]) -> (Vec<String>, bool) {
        let out = rank(query, &[], None, items, NOW);
        (out.items.iter().map(|hit| hit.title.clone()).collect(), out.confident)
    }

    #[test]
    fn a_named_file_wins_confidently() {
        let items = [
            item("budget 2027.xlsx", FileKind::Spreadsheet, 0, 3000),
            item("girl at the beach.psd", FileKind::Image, 6, 1200),
            item("beach house plans.pdf", FileKind::Document, 1, 30),
        ];
        let (order, confident) =
            titles("the image where I was editing the girl at the beach", &items);
        assert_eq!(order, ["girl at the beach.psd", "beach house plans.pdf"]);
        assert!(confident);
    }

    #[test]
    fn camera_names_ask_for_a_contact_sheet() {
        let items = [
            item("IMG_4412.psd", FileKind::Image, 0, 900),
            item("DSC01234.jpg", FileKind::Image, 2, 60),
        ];
        for query in ["the girl at the beach", "the image I was editing"] {
            let out = rank(query, &[], None, &items, NOW);
            assert_eq!(out.items.len(), 2, "{query}: names that say nothing stay candidates");
            assert_eq!(out.best.as_ref().map(|hit| hit.title.as_str()), Some("IMG_4412.psd"));
            assert!(!out.confident, "{query}: far ahead, but its name says nothing");
        }
        let mut named = items.to_vec();
        named.push(item("girl at the beach.psd", FileKind::Image, 1, 300));
        let (order, confident) = titles("the girl at the beach", &named);
        assert_eq!(order.first().map(String::as_str), Some("girl at the beach.psd"));
        assert!(confident, "a telling name beats camera names");
        for nothing in [
            "IMG_4412.psd",
            "PXL_20261201_101112.jpg",
            "Screenshot 2026-12-01 101112.png",
            "0001.tif",
            "untitled.psd",
        ] {
            assert!(says_nothing(nothing), "{nothing}");
        }
        for something in ["beach.psd", "IMG of the beach.psd", "imagine.txt"] {
            assert!(!says_nothing(something), "{something}");
        }
    }

    #[test]
    fn close_candidates_are_not_confident() {
        let items = [
            item("beach day one.psd", FileKind::Image, 1, 600),
            item("beach day two.psd", FileKind::Image, 1, 600),
        ];
        let (order, confident) = titles("beach day", &items);
        assert_eq!(order.len(), 2);
        assert!(!confident, "two stay close");
    }

    #[test]
    fn recency_and_focus_break_name_ties() {
        let items = [
            item("timelapse.mp4", FileKind::Video, 30, 10),
            item("timelapse.mov", FileKind::Video, 0, 10),
            item("timelapse.mkv", FileKind::Video, 30, 4000),
        ];
        let (order, _) = titles("play that timelapse", &items);
        assert_eq!(order, ["timelapse.mov", "timelapse.mkv", "timelapse.mp4"]);
    }

    #[test]
    fn kinds_limits_and_prefixes_apply() {
        let mut media = item("Mount Rainier Timelapse 4K", FileKind::Media, 2, 0);
        media.url = Some("https://www.youtube.com/watch?v=abcdefghijk".to_owned());
        media.path = None;
        let items = [media, item("rainier notes.docx", FileKind::Document, 0, 0)];
        let out = rank("rainier time", &[FileKind::Media], None, &items, NOW);
        assert_eq!(out.items.len(), 1, "only media");
        let best = out.best.unwrap();
        assert_eq!(best.url.as_deref(), Some("https://www.youtube.com/watch?v=abcdefghijk"));
        assert!(best.confidence > 0.0 && best.confidence <= 1.0);

        let many: Vec<_> =
            (0..20).map(|i| item(&format!("cut {i}.mp4"), FileKind::Video, i, 0)).collect();
        assert_eq!(rank("cut", &[], None, &many, NOW).items.len(), usize::from(DEFAULT_LIMIT));
        assert_eq!(rank("cut", &[], Some(3), &many, NOW).items.len(), 3);
        assert_eq!(rank("cut", &[], Some(0), &many, NOW).items.len(), 1, "at least one");
        assert!(rank("anything", &[], None, &[], NOW).best.is_none());
    }

    #[test]
    fn future_times_and_equal_scores_stay_deterministic() {
        let items = [item("b.psd", FileKind::Image, -3, 0), item("a.psd", FileKind::Image, -3, 0)];
        let (order, confident) = titles("my last file", &items);
        assert_eq!(
            order,
            ["a.psd", "b.psd"],
            "a clock behind the index counts as now; ties by title"
        );
        assert!(!confident);
    }

    #[test]
    fn times_at_the_limits_of_the_type_do_not_overflow() {
        let mut old = item("report.docx", FileKind::Document, 0, 0);
        old.last_used = WallTime(i64::MIN);
        let output = rank("the report", &[], None, &[old], WallTime(i64::MAX));
        assert_eq!(output.items.len(), 1);
    }
}
