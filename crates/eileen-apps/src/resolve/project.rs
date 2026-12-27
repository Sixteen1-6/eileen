//! Which project and timeline a request means (BUILD.md story E7). Resolve keeps an empty,
//! never-saved project open behind its Project Manager, so a project without a timeline counts
//! as nothing to work on, whatever it is called in the user's language.
//!
//! A [`TimelineSearch`] reads what Resolve shows and gives the one thing to do before the
//! request goes on: ask which project, ask which timeline, make the only timeline current, or
//! say why the request ends here. It does each at most once, whatever comes of it, so a request
//! always ends.

use eileen_contracts::desktop::sanitize;

use super::bridge::methods::Names;
use super::bridge::{Code, Failure};

/// The most names a question offers.
pub const MAX_OFFERED: usize = 3;
/// The longest question, in characters (`ask_user`, BUILD.md section 3.3.9).
pub const MAX_QUESTION_CHARS: usize = 140;
/// The longest name a question holds, in characters.
const MAX_NAME_CHARS: usize = 40;
/// How much of that the end of a longer name gets.
const NAME_END_CHARS: usize = 15;
/// What stands for the middle of a longer name.
const GAP: &str = " \u{2026} ";
/// Resolve's name for a project that was never saved, which the user has never seen.
const NEVER_SAVED: &str = "Untitled Project";

/// Said when no project is open and there is none to offer.
pub const NO_PROJECT: &str = "No project is open in Resolve. Open or create one, then ask again.";
/// Said when a project was chosen and the same one as before is open.
pub const NOT_OPENED: &str = "Resolve did not open that project.";
/// Said when the open project has no timeline and there is no other to offer.
pub const NO_TIMELINE: &str = "The project open in Resolve has no timeline yet.";
/// Said when a timeline was chosen and none is current.
pub const NOT_SWITCHED: &str = "Resolve did not switch to that timeline.";

/// What Resolve shows, read through the bridge. It is made only from answers: a read that gave
/// nothing says no more about the project than a lost call does.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProjectView {
    /// The open project; `None` only when Resolve said that none is open.
    pub project: Option<String>,
    /// The projects that can be opened, most recent first where the bridge can tell.
    pub recent: Vec<String>,
    /// The open project's timelines, in its own order.
    pub timelines: Vec<String>,
    /// The current timeline.
    pub current_timeline: Option<String>,
}

impl ProjectView {
    /// What the bridge's `projects_recent` and `timelines` gave. When the second says that no
    /// project is open, none is, whatever the first one saw. Any other failure says nothing of
    /// the project.
    pub fn read(projects: Names, timelines: Result<Names, Failure>) -> Result<Self, Failure> {
        let recent = projects.names;
        if let Err(Failure::Refused { code: Code::NoProject, .. }) = timelines {
            return Ok(Self { recent, ..Self::default() });
        }
        let Names { names: timelines, current: current_timeline } = timelines?;
        Ok(Self { project: projects.current, recent, timelines, current_timeline })
    }
}

/// A name a question offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    /// The exact name, which loads the project or sets the timeline.
    pub name: String,
    /// The name as it is said and shown: the option the user is given.
    pub said: String,
}

/// What happens before the request can go on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NextStep {
    /// Ask which project to load, and load it. A user who wants none ends the request.
    AskProject {
        /// The projects offered. There may be more, and the question says so: an answer can be
        /// any of [`ProjectView::recent`]. With only one the question takes a yes or a no.
        offers: Vec<Offer>,
        /// The question.
        question: String,
    },
    /// Ask which timeline to make current, and do that. A user who wants none ends the request.
    AskTimeline {
        /// The timelines offered. There may be more, and the question says so: an answer can be
        /// any of [`ProjectView::timelines`].
        offers: Vec<Offer>,
        /// The question.
        question: String,
    },
    /// Make the project's only timeline current, without asking.
    UseTimeline(String),
    /// Nothing is left open: the request goes on.
    GoOn,
    /// The request ends here with this sentence.
    Say(&'static str),
}

/// One request's way to the timeline it works on.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TimelineSearch {
    project: Project,
    /// Whether it has asked for a timeline, or used the only one.
    timeline: bool,
}

/// Whether a request has asked for a project.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
enum Project {
    #[default]
    NotAsked,
    /// It has, while this one was open.
    AskedWith(Option<String>),
}

impl TimelineSearch {
    /// The next step of a request that needs a timeline, given what Resolve shows now. Call it
    /// again after each step with what Resolve shows then.
    pub fn next_step(&mut self, view: &ProjectView) -> NextStep {
        if view.current_timeline.is_some() {
            return NextStep::GoOn;
        }
        let names = view.timelines.as_slice();
        if names.is_empty() {
            return self.project_step(view);
        }
        if std::mem::replace(&mut self.timeline, true) {
            return NextStep::Say(NOT_SWITCHED);
        }
        if let [only] = names {
            return NextStep::UseTimeline(only.clone());
        }
        let offers = offers(names.iter());
        let (offers, question) = ask("", "timeline", offers, names.len());
        NextStep::AskTimeline { offers, question }
    }

    /// The next step when there is no timeline to work on.
    fn project_step(&mut self, view: &ProjectView) -> NextStep {
        // One that a user did save under that name is among the others.
        let users_own = |name: &&String| *name != NEVER_SAVED || view.recent.contains(name);
        let open = view.project.as_ref().filter(users_own);
        let nothing = if open.is_some() { NO_TIMELINE } else { NO_PROJECT };
        if let Project::AskedWith(before) = &self.project {
            let same = *before == view.project;
            return NextStep::Say(if same { NOT_OPENED } else { nothing });
        }
        let others = view.recent.iter().filter(|name| Some(*name) != view.project.as_ref());
        let offers = offers(others.clone());
        if offers.is_empty() {
            return NextStep::Say(nothing);
        }
        self.project = Project::AskedWith(view.project.clone());
        let why = if open.is_some() { "This project has no timeline. " } else { "" };
        let (offers, question) = ask(why, "project", offers, others.count());
        NextStep::AskProject { offers, question }
    }
}

/// The first [`MAX_OFFERED`] names that can be said, and of those that sound the same only the
/// first.
fn offers<'a>(names: impl Iterator<Item = &'a String>) -> Vec<Offer> {
    let mut offers: Vec<Offer> = Vec::new();
    for name in names {
        let said = said(name);
        let heard = said.to_lowercase();
        if said.is_empty() || offers.iter().any(|offer| offer.said.to_lowercase() == heard) {
            continue;
        }
        offers.push(Offer { name: name.clone(), said });
        if offers.len() == MAX_OFFERED {
            break;
        }
    }
    offers
}

/// The offers a question has room for, and the question. When it does not name them all, it says
/// how many there are.
fn ask(why: &str, kind: &str, mut offers: Vec<Offer>, all: usize) -> (Vec<Offer>, String) {
    loop {
        let said = either(&offers);
        let question = match offers.len() {
            0 => format!("{why}Which {kind}? There are {all}."),
            1 if all == 1 => format!("{why}Open the {kind} {said}?"),
            some if some == all => format!("{why}Which {kind}, {said}?"),
            _ => format!("{why}Which {kind}? There are {all}, such as {said}."),
        };
        if question.chars().count() <= MAX_QUESTION_CHARS || offers.pop().is_none() {
            return (offers, question);
        }
    }
}

/// A name as it is said: on one line, and without the characters that show nothing. Of one that
/// is too long the middle goes, because versions of a name differ at its end.
fn said(name: &str) -> String {
    let mut clean = sanitize(name, name.len()).into_inner();
    clean.retain(|c| !shows_nothing(c));
    let line = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= MAX_NAME_CHARS {
        return line;
    }
    let end: Vec<char> = whole_words(line.chars().rev(), NAME_END_CHARS);
    let room = MAX_NAME_CHARS - GAP.chars().count() - end.len();
    let start = whole_words(line.chars(), room);
    start.into_iter().chain(GAP.chars()).chain(end.into_iter().rev()).collect()
}

/// The characters that show nothing and are left in by `sanitize`: joiners, variation selectors,
/// soft hyphens and fillers. With them two names could look the same, and one could look empty.
const fn shows_nothing(c: char) -> bool {
    matches!(
        c,
        '\u{ad}'
            | '\u{34f}'
            | '\u{115f}'
            | '\u{1160}'
            | '\u{180b}'..='\u{180f}'
            | '\u{200b}'..='\u{200d}'
            | '\u{2800}'
            | '\u{3164}'
            | '\u{fe00}'..='\u{fe0f}'
            | '\u{ffa0}'
    )
}

/// The first words of `chars` that fit in `room`, or as much of the first one as does.
fn whole_words(chars: impl Iterator<Item = char>, room: usize) -> Vec<char> {
    // One more than there is room for shows whether a word ends there.
    let mut fits: Vec<char> = chars.take(room + 1).collect();
    let ends_word =
        |pair: &[char]| matches!(pair, [a, b] if a.is_alphanumeric() && !b.is_alphanumeric());
    let end = fits.windows(2).rposition(ends_word);
    fits.truncate(end.map_or(room, |last| last + 1));
    fits
}

/// "A", "A or B", "A, B or C".
fn either(offers: &[Offer]) -> String {
    let said: Vec<&str> = offers.iter().map(|offer| offer.said.as_str()).collect();
    match said.as_slice() {
        [] => String::new(),
        [only] => (*only).to_owned(),
        [rest @ .., last] => format!("{} or {last}", rest.join(", ")),
    }
}

#[cfg(test)]
mod tests;
