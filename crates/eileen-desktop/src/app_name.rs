//! Resolve a spoken name against an existing app index. The caller handles clarification,
//! dry runs and launch. Query characters are literal, including punctuation.

use std::cmp::Reverse;

use eileen_platform::AppEntry;

/// Keep the proof's five suggestions for a dry run or a clarifying question.
const CANDIDATES: usize = 5;
/// A whole match class or two extra word starts separate a winner from a near miss.
const MIN_LEAD: u32 = 4;

/// Why there are no candidates to present.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum MatchError {
    /// The request supplied no app name.
    #[error("the app name is blank")]
    EmptyQuery,
    /// No display name contained the query letters in order.
    #[error("no installed app matches the name")]
    NoMatch,
}

/// Candidates in display order. Only [`Self::winner`] checks the lead over the runner-up.
#[derive(Debug, PartialEq, Eq)]
pub struct Matches<'a> {
    ranked: Vec<(&'a AppEntry, u32)>,
}

impl<'a> Matches<'a> {
    /// The sole match or a clear winner. Ask for clarification on `None`.
    #[must_use]
    pub fn winner(&self) -> Option<&'a AppEntry> {
        let (&(best, score), rest) = self.ranked.split_first()?;
        rest.first().is_none_or(|&(_, next)| score - next >= MIN_LEAD).then_some(best)
    }

    /// Up to five matches, best score first. Name and ID break ties for display only.
    #[must_use]
    pub fn candidates(&self) -> &[(&'a AppEntry, u32)] {
        &self.ranked
    }
}

/// Score display names only. Keep each original entry with its score so two apps with the
/// same name remain distinct even if the platform returns them in a different order.
pub fn find<'a>(apps: &'a [AppEntry], query: &str) -> Result<Matches<'a>, MatchError> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return Err(MatchError::EmptyQuery);
    }
    let mut ranked: Vec<_> = apps
        .iter()
        .filter_map(|app| score(&app.name, &query).map(|points| (app, points)))
        .collect();
    if ranked.is_empty() {
        return Err(MatchError::NoMatch);
    }
    ranked.sort_unstable_by_key(|&(app, points)| (Reverse(points), &app.name, &app.id));
    ranked.truncate(CANDIDATES);
    Ok(Matches { ranked })
}

/// A contiguous match outranks scattered letters. Check every occurrence so the first
/// `c` in "Company Code" cannot hide the stronger match at the start of "Code".
fn score(name: &str, query: &str) -> Option<u32> {
    let name = name.trim().to_lowercase();
    if name == query {
        return Some(24);
    }
    if name.starts_with(query) {
        return Some(20);
    }
    let mut contiguous = None;
    for (offset, _) in name.match_indices(query) {
        if name.get(..offset)?.ends_with(|c: char| !c.is_alphanumeric()) {
            return Some(16);
        }
        contiguous = Some(12);
    }
    if contiguous.is_some() {
        return contiguous;
    }

    // Try initials first. For "vsc", taking the 's' inside "Visual" would miss "Studio".
    let mut start = true;
    let letters = name.chars().map(move |ch| {
        let at_start = start;
        start = !ch.is_alphanumeric();
        (ch, at_start)
    });
    subsequence(query, letters.clone().filter(|&(_, initial)| initial))
        .or_else(|| subsequence(query, letters))
}

fn subsequence(query: &str, mut letters: impl Iterator<Item = (char, bool)>) -> Option<u32> {
    let mut points = 1;
    for wanted in query.chars() {
        let (_, initial) = letters.find(|&(ch, _)| ch == wanted)?;
        if initial {
            points = (points + 2).min(7);
        }
    }
    Some(points)
}

#[cfg(test)]
mod tests {
    use eileen_platform::{AppEntry, AppKind};

    use super::{MatchError, find};

    fn app(id: &str, name: &str) -> AppEntry {
        AppEntry { id: id.to_owned(), name: name.to_owned(), kind: AppKind::Desktop, path: None }
    }

    #[test]
    fn ranks_names_by_match_quality() {
        let apps = [
            app("a", "Corded"),
            app("b", "Transcode"),
            app("c", "Company Code"),
            app("d", "Code Studio"),
            app("e", "Code"),
        ];
        let matches = find(&apps, "  cODe  ").unwrap();
        assert_eq!(matches.winner(), Some(&apps[4]));
        let ids: Vec<_> = matches.candidates().iter().map(|(a, _)| a.id.as_str()).collect();
        assert_eq!(ids, ["e", "d", "c", "b", "a"]);
        assert_eq!(find(&apps[..4], "code").unwrap().winner(), Some(&apps[3]));
        assert_eq!(find(&apps[..3], "code").unwrap().winner(), Some(&apps[2]));
    }

    #[test]
    fn matches_ordered_letters_and_word_starts() {
        let apps = [app("1", "Visual Studio Code"), app("2", "Vascular")];
        assert_eq!(find(&apps, "vsc").unwrap().winner(), Some(&apps[0]));
        assert_eq!(find(&apps, "vs code").unwrap().winner(), Some(&apps[0]));
        assert_eq!(find(&apps, "vcs"), Err(MatchError::NoMatch));
        let unicode = [app("3", "Éditeur")];
        assert_eq!(find(&unicode, "édtr").unwrap().winner(), Some(&unicode[0]));
    }

    #[test]
    fn asks_on_ties_in_either_index_order() {
        let mut apps = [app("r", "DaVinci Resolve"), app("c", "DaVinci Control Panels")];
        for _ in 0..2 {
            let matches = find(&apps, "davinci").unwrap();
            assert_eq!(matches.winner(), None);
            let ids: Vec<_> = matches.candidates().iter().map(|(a, _)| a.id.as_str()).collect();
            assert_eq!(ids, ["c", "r"]);
            apps.reverse();
        }
    }

    #[test]
    fn a_small_lead_still_needs_a_choice() {
        let apps = [app("one", "Alpha Beta"), app("two", "Airbrush")];
        let matches = find(&apps, "ab").unwrap();
        let [(first, high), (_, low)] = matches.candidates() else {
            panic!("both names contain the requested letters");
        };
        assert_eq!(*first, &apps[0]);
        assert!(high > low, "a word start earns a bonus");
        assert_eq!(matches.winner(), None);
    }

    #[test]
    fn breaks_display_ties_by_id_without_choosing_a_winner() {
        let apps = ["6", "5", "4", "3", "2", "1"].map(|id| app(id, "Editor"));
        let matches = find(&apps, "editor").unwrap();
        assert_eq!(matches.winner(), None);
        let ids: Vec<_> = matches.candidates().iter().map(|(a, _)| a.id.as_str()).collect();
        assert_eq!(ids, ["1", "2", "3", "4", "5"]);
    }

    #[test]
    fn distinguishes_blank_queries_from_misses() {
        let apps = [app("calc", "Calculator")];
        assert_eq!(find(&apps, " \t "), Err(MatchError::EmptyQuery));
        assert_eq!(find(&apps, "calc!"), Err(MatchError::NoMatch));
        assert_eq!(find(&[], "calc"), Err(MatchError::NoMatch));
    }
}
