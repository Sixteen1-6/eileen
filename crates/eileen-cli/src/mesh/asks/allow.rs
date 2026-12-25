//! What the person types to have everything allowed for a while ([`Wish`]): for whom, and for how
//! long (BUILD.md section 2.20). It allows nothing yet. The question that follows ([`question`], and
//! [`sentence`] in the system's window) names all that it is for, and only the system's check
//! answers that one.
//!
//! - **The time comes last.** So it is read first, and what stands before it is a name, whatever
//!   words are in it.
//! - **A name is somebody who is there now**, as this terminal shows it or as the person gave it.
//!   One that fits nobody allows nothing, and the person reads which names there are.
//! - **Those that nothing tells apart are meant together**: agents of one name on one computer, and
//!   computers of one name. The question says how many they are. For agents of one name on several
//!   computers the person names the computer too.
//!
//! # Prior art
//!
//! Read on 2026-12-25: SAP's Privileges (SAP/macOS-enterprise-privileges cbac78c232,
//! `PrivilegesAgent/AppDelegate.m`), which makes the user an administrator for some minutes, and
//! sudo (3d19f16a6b, `plugins/sudoers/timestamp.c`), whose yes lasts for some. Both take the time
//! from a setting, and neither says beforehand what follows from it. Here the person says for whom
//! and how long each time, and reads both before they answer.

use std::time::Duration;

use eileen_contracts::ids::{AgentId, Untrusted};
use eileen_contracts::jobs::Route;
use eileen_mesh::node::MachineId;
use eileen_platform::{CheckWords, PlatformError};

use super::visible::name;
use super::words::{first_word, own, who_is};
use crate::mesh::mode::left;

/// How long it is for where the person does not say.
const USUAL: Duration = Duration::from_hours(1);
/// The most names in a line that says which there are.
const LISTED: usize = 8;

const FORMS: &str = "Type `allow everything`, or that with `on` and a computer or `for` and an \
                     agent behind it. A time comes last: `for 30 minutes`, `for 2 hours` or \
                     `until I turn it off`. Without one it is for an hour.";

/// A computer that takes orders from here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Computer {
    pub(super) machine: MachineId,
    /// What the person calls it.
    pub(super) label: String,
}

/// An agent that this computer started on another one, where it runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Started {
    pub(super) machine: MachineId,
    pub(super) computer: String,
    pub(super) agent: AgentId,
    pub(super) label: Untrusted<String>,
    pub(super) route: Route,
}

impl Started {
    /// What the person can call it. One without a name goes by its AI's.
    fn called(&self) -> &str {
        let label = self.label.get();
        if label.is_empty() { self.route.display_name() } else { label }
    }
}

/// Whoever everything can be allowed for.
#[derive(Debug, Clone, Default)]
pub(super) struct There {
    pub(super) computers: Vec<Computer>,
    pub(super) agents: Vec<Started>,
}

/// The agents that this computer started on another one, later ones too, or one of them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Target {
    pub(super) machine: MachineId,
    pub(super) agent: Option<AgentId>,
    /// `desk`, or `Claude on desk (fix-login)`.
    pub(super) name: String,
}

/// A line that begins with `allow everything`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Wish<'a> {
    /// `on desk`, `for fix-login` or nothing, as it was typed.
    whom: &'a str,
    /// How long, or until the person turns it off.
    pub(super) time: Option<Duration>,
}

impl<'a> Wish<'a> {
    /// What `line` wishes, if it is such a line.
    pub(super) fn of(line: &'a str) -> Option<Self> {
        let (allow, rest) = first_word(line);
        let (everything, rest) = first_word(rest);
        if !is(allow, "allow") || !is(everything, "everything") {
            return None;
        }
        let (whom, time) = time_of(rest).unwrap_or((rest, Some(USUAL)));
        Some(Self { whom: whom.trim_end_matches([' ', ',', '.']), time })
    }

    /// Whom of those who are `there` it means, or what the person can type instead.
    pub(super) fn whom(self, there: &There) -> Result<Vec<Target>, String> {
        let (word, called) = first_word(self.whom);
        if word.is_empty() {
            return there.everybody();
        }
        if is(word, "on") {
            return there.on(called);
        }
        if is(word, "for") {
            return there.agents_called(called);
        }
        Err(format!("Eileen does not know what {} says there. {FORMS}", name(self.whom)))
    }
}

/// Whether `word` is this one, in any case and before a comma or a full stop.
fn is(word: &str, this: &str) -> bool {
    word.trim_end_matches([',', '.']).eq_ignore_ascii_case(this)
}

/// The time that `text` ends with, and what stands before it.
fn time_of(text: &str) -> Option<(&str, Option<Duration>)> {
    // The last of these words begins it, since a name before it may have them too.
    let begins = |word: &str| {
        let at = text.to_ascii_lowercase().rfind(word)?;
        let (before, rest) = (text.get(..at)?, text.get(at + word.len()..)?);
        // Not the end of a longer word.
        let is_word = before.is_empty() || before.ends_with(char::is_whitespace);
        is_word.then(|| (before, rest.trim_end_matches(['.', ' ']).to_ascii_lowercase()))
    };
    if let Some((before, rest)) = begins("until ") {
        let ends = ["i turn it off", "i turn that off", "i type off", "turned off", "off"];
        return ends.contains(&rest.as_str()).then_some((before, None));
    }
    let (before, rest) = begins("for ")?;
    Some((before, Some(how_long(&rest)?)))
}

/// `30 minutes`, `2 hours`, `1 hour 30 minutes`, `an hour`, `half an hour`.
fn how_long(text: &str) -> Option<Duration> {
    if text == "half an hour" {
        return Some(USUAL / 2);
    }
    let mut seconds = 0_u32;
    let mut words = text.split_whitespace().filter(|word| *word != "and");
    while let Some(word) = words.next() {
        let digits = word.find(|c: char| !c.is_ascii_digit()).unwrap_or(word.len());
        let (number, unit) = match word.split_at(digits) {
            ("", "a" | "an" | "one") => (1, words.next()?),
            (number, "") => (number.parse().ok()?, words.next()?),
            // `30min`. Before one with no number the parse fails.
            (number, unit) => (number.parse().ok()?, unit),
        };
        let unit: u32 = match unit {
            "m" | "min" | "mins" | "minute" | "minutes" => 60,
            "h" | "hr" | "hrs" | "hour" | "hours" => 60 * 60,
            "day" | "days" => 24 * 60 * 60,
            _ => return None,
        };
        seconds = unit.checked_mul(number)?.checked_add(seconds)?;
    }
    (seconds > 0).then(|| Duration::from_secs(seconds.into()))
}

impl There {
    fn everybody(&self) -> Result<Vec<Target>, String> {
        if self.computers.is_empty() {
            return Err("No computer that takes orders from here was connected yet.".to_owned());
        }
        Ok(self.computers.iter().map(on).collect())
    }

    fn on(&self, called: &str) -> Result<Vec<Target>, String> {
        let everybody = self.everybody()?;
        let computers = self.computers_called(called);
        if computers.is_empty() {
            let known = listed(everybody.iter().map(|one| one.name.clone()));
            let called = name(bare(called));
            return Err(format!("No computer here is called {called}. There is {known}. {FORMS}"));
        }
        Ok(computers.into_iter().map(on).collect())
    }

    fn agents_called(&self, called: &str) -> Result<Vec<Target>, String> {
        let mut agents = those(&self.agents, Started::called, called);
        let mut parts = parted(called, " on ");
        while agents.is_empty()
            && let Some((agent, computer)) = parts.next()
        {
            let on = self.computers_called(computer);
            agents = those(&self.agents, Started::called, agent);
            agents.retain(|agent| on.iter().any(|on| on.machine == agent.machine));
        }
        let mut on: Vec<_> = agents.iter().map(|one| name(&one.computer)).collect();
        on.sort_unstable();
        on.dedup();
        let called = name(bare(called));
        match on.as_slice() {
            [] => {
                let known = listed(self.agents.iter().map(|one| name(one.called())));
                let known =
                    if known.is_empty() { "None runs now" } else { &format!("There is {known}") };
                Err(format!("No agent here is called {called}. {known}. {FORMS}"))
            }
            [_] => Ok(agents.into_iter().map(one_agent).collect()),
            [first, ..] => {
                let line = format!("allow everything for {called} on {first}");
                let on = listed(on.iter().cloned());
                Err(format!("Agents of that name run on {on}. Type `{line}`, for example."))
            }
        }
    }

    fn computers_called(&self, called: &str) -> Vec<&Computer> {
        those(&self.computers, |one| &one.label, called)
    }
}

fn on(computer: &Computer) -> Target {
    let machine = computer.machine.clone();
    Target { machine, agent: None, name: name(&computer.label) }
}

fn one_agent(one: &Started) -> Target {
    let name = who_is(&one.route, &one.computer, one.label.get());
    Target { machine: one.machine.clone(), agent: Some(one.agent), name }
}

/// Those of `all` that are called so. Its case is passed over where it fits nobody as it is typed.
fn those<'a, T>(all: &'a [T], label: impl Fn(&T) -> &str, called: &str) -> Vec<&'a T> {
    let called = bare(called);
    let reads = |one: &&T| label(one) == called || bare(&name(label(one))) == called;
    let exact: Vec<_> = all.iter().filter(reads).collect();
    if exact.is_empty() {
        let called = called.to_lowercase();
        return all.iter().filter(|one| label(one).to_lowercase() == called).collect();
    }
    exact
}

/// `text` without the quotes around it.
fn bare(text: &str) -> &str {
    let text = text.trim();
    let quotes = [('“', '”'), ('"', '"'), ('\'', '\''), ('`', '`')];
    let within = |(begins, ends)| text.strip_prefix(begins)?.strip_suffix(ends);
    quotes.into_iter().find_map(within).unwrap_or(text)
}

/// What stands before and after `between` in `text`, for each time that it is there, the last one
/// first.
fn parted<'a>(text: &'a str, between: &'a str) -> impl Iterator<Item = (&'a str, &'a str)> {
    let places = text.rmatch_indices(between);
    places.filter_map(move |(at, _)| Some((text.get(..at)?, text.get(at + between.len()..)?)))
}

/// Each of these names once, the first of them where they are many.
fn listed(names: impl Iterator<Item = String>) -> String {
    let mut names: Vec<_> = names.collect();
    names.sort_unstable();
    names.dedup();
    let more = names.len().saturating_sub(LISTED);
    if more > 0 {
        names.truncate(LISTED);
        names.push(format!("{more} more"));
    }
    joined(&names)
}

/// `a, b and c`.
fn joined(names: &[String]) -> String {
    match names {
        [first @ .., last] if !first.is_empty() => format!("{} and {last}", first.join(", ")),
        names => names.concat(),
    }
}

/// Whom this is for, as a part of a sentence: `on desk and laptop`, `for Claude on desk (tests)`.
pub(super) fn whom(targets: &[&Target]) -> String {
    let named = |word: &str, are_agents: bool| {
        let these = targets.iter().filter(|one| one.agent.is_some() == are_agents);
        let mut names: Vec<_> = these.map(|one| one.name.as_str()).collect();
        names.sort_unstable();
        let what = if are_agents { "agents" } else { "computers" };
        let each = names.chunk_by(PartialEq::eq).map(|same| match same {
            [one] => (*one).to_owned(),
            [one, ..] => format!("{} {what} called {one}", same.len()),
            [] => String::new(),
        });
        let each: Vec<_> = each.collect();
        (!each.is_empty()).then(|| format!("{word} {}", joined(&each)))
    };
    let parts: Vec<_> = [named("on", false), named("for", true)].into_iter().flatten().collect();
    parts.join(" and ")
}

/// `for 1 hour 30 minutes`, `until you turn it off`.
pub(super) fn lasts(time: Option<Duration>) -> String {
    time.map_or_else(|| "until you turn it off".to_owned(), |time| format!("for {}", left(time)))
}

/// What the person reads before the system asks them, in rows of `width`.
pub(super) fn question(targets: &[&Target], time: Option<Duration>, width: usize) -> String {
    let (whom, lasts) = (whom(targets), lasts(time));
    let who = match targets {
        [Target { agent: Some(_), .. }] => "It",
        [Target { agent: Some(_), .. }, ..] => "Each of them",
        _ => "Every agent that you started there, and each that you start later,",
    };
    let lines = format!(
        "\nAllow everything {whom}, {lasts}?\n\
         {who} then does whatever it decides to, and nobody asks you: it sends, pays, deletes, \
         installs, types passwords and opens sign-in files. Only its own judgment then stands \
         between a page that misleads it and your files, accounts and money.\n\
         To delete a home folder or a whole disk it still needs your finger each time, and it \
         cannot change this switch or its record.\n\
         This computer now asks whether it is you. Type `no` to leave everything as it is. Once it \
         is on, `off` ends it at any time."
    );
    own(&lines, width)
}

/// The same for the system's window, which puts `"Eileen" is trying to` before it.
pub(super) fn sentence(
    targets: &[&Target],
    time: Option<Duration>,
) -> Result<CheckWords, PlatformError> {
    let lasts = lasts(time);
    let says = |who: &str, its: &str| {
        CheckWords::new(&format!(
            "let {who} do everything without asking you, {lasts}. Then only {its} own judgment \
             stands between a misleading page and your files, accounts and money"
        ))
    };
    let whole = match targets {
        [Target { agent: Some(_), name, .. }] => says(name, "its"),
        [Target { agent: Some(_), .. }, ..] => {
            let whom = whom(targets);
            says(whom.strip_prefix("for ").unwrap_or(&whom), "their")
        }
        _ => says(&format!("your agents {}", whom(targets)), "their"),
    };
    whole.or_else(|_| says("the agents that Eileen's window names", "their"))
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::super::visible::columns;
    use super::super::words::{LEAST_COLUMNS, MOST_COLUMNS};
    use super::*;

    const MINUTE: Duration = Duration::from_mins(1);

    fn computer(number: u8, label: &str) -> Computer {
        Computer { machine: MachineId::from_random([number; 16]), label: label.to_owned() }
    }

    fn agent(number: u8, on: &Computer, label: &str) -> Started {
        Started {
            machine: on.machine.clone(),
            computer: on.label.clone(),
            agent: AgentId::from_parts(1, number.into()),
            label: Untrusted::new(label.to_owned()),
            route: Route::CLAUDE,
        }
    }

    /// Some computers and agents, two of which have the same name in several ways.
    fn there() -> There {
        let desk = computer(1, "desk");
        let kims = computer(2, "Kim's laptop");
        let agents = vec![
            agent(1, &desk, "fix-login"),
            agent(2, &desk, "tests"),
            agent(3, &desk, "tests"),
            agent(4, &kims, "tests"),
            agent(5, &kims, "work on the docs for 2 days"),
            agent(6, &desk, ""),
            agent(7, &kims, "desk"),
        ];
        There { computers: vec![desk, kims], agents }
    }

    /// Whom `line` means, and for how long, or what the person reads instead.
    fn meant(line: &str) -> Result<(String, Option<Duration>), String> {
        let wish = Wish::of(line).expect("it is such a line");
        let targets = wish.whom(&there())?;
        Ok((whom(&targets.iter().collect::<Vec<_>>()), wish.time))
    }

    #[test]
    fn a_line_says_for_whom_and_for_how_long() {
        let all = "on desk and “Kim's laptop”";
        let docs = "for Claude on “Kim's laptop” (“work on the docs for 2 days”)";
        for (line, who, minutes) in [
            ("allow everything", all, Some(60)),
            (" Allow  EVERYTHING. ", all, Some(60)),
            ("allow everything for 30 minutes", all, Some(30)),
            ("allow everything for an hour.", all, Some(60)),
            ("allow everything for half an hour", all, Some(30)),
            ("allow everything for 1 hour and 30 minutes", all, Some(90)),
            ("allow everything for 2h", all, Some(120)),
            ("allow everything for 5 min", all, Some(5)),
            ("allow everything for 2 days", all, Some(2 * 24 * 60)),
            ("allow everything until I turn it off", all, None),
            ("allow everything until off", all, None),
            ("allow everything on desk", "on desk", Some(60)),
            ("allow everything, on Desk, for 2 hours", "on desk", Some(120)),
            ("allow everything on Kim's laptop until I turn it off.", "on “Kim's laptop”", None),
            ("allow everything on “Kim's laptop”", "on “Kim's laptop”", Some(60)),
            ("allow everything on \"kim's laptop\"", "on “Kim's laptop”", Some(60)),
            ("allow everything for fix-login", "for Claude on desk (fix-login)", Some(60)),
            (
                "allow everything for fix-login on desk for 5 minutes",
                "for Claude on desk (fix-login)",
                Some(5),
            ),
            (
                "allow everything for tests on desk",
                "for 2 agents called Claude on desk (tests)",
                Some(60),
            ),
            (
                "allow everything for tests on Kim's laptop",
                "for Claude on “Kim's laptop” (tests)",
                Some(60),
            ),
            // The words in a name count for nothing where the whole of it is somebody's.
            ("allow everything for “work on the docs for 2 days”", docs, Some(60)),
            ("allow everything for work on the docs for 2 days for 1 hour", docs, Some(60)),
            ("allow everything for Claude", "for Claude on desk", Some(60)),
            ("allow everything for desk", "for Claude on “Kim's laptop” (desk)", Some(60)),
        ] {
            let time = minutes.map(|minutes| minutes * MINUTE);
            assert_eq!(meant(line), Ok((who.to_owned(), time)), "{line}");
        }
        for line in ["", "allow", "allow it", "allow everythings", "everything", "yes", "off"] {
            assert_eq!(Wish::of(line), None, "{line}");
        }
    }

    #[test]
    fn a_line_that_fits_nobody_says_what_can_be_typed() {
        let computers = "There is desk and “Kim's laptop”";
        let agents = "There is Claude, desk, fix-login, tests and “work on the docs for 2 days”";
        for (line, says) in [
            ("on tower", format!("No computer here is called tower. {computers}. {FORMS}")),
            ("on", format!("No computer here is called “”. {computers}. {FORMS}")),
            // A time that nothing knows is a part of the name.
            (
                "on desk until 5 pm",
                format!("No computer here is called “desk until 5 pm”. {computers}. {FORMS}"),
            ),
            ("for tower", format!("No agent here is called tower. {agents}. {FORMS}")),
            (
                "for fix-login on tower",
                format!("No agent here is called “fix-login on tower”. {agents}. {FORMS}"),
            ),
            ("for 0 minutes", format!("No agent here is called “0 minutes”. {agents}. {FORMS}")),
            (
                "for 99999999 hours",
                format!("No agent here is called “99999999 hours”. {agents}. {FORMS}"),
            ),
            ("desk", format!("Eileen does not know what desk says there. {FORMS}")),
            (
                "for tests",
                "Agents of that name run on desk and “Kim's laptop”. Type `allow everything for \
                 tests on desk`, for example."
                    .to_owned(),
            ),
        ] {
            assert_eq!(meant(&format!("allow everything {line}")), Err(says), "{line}");
        }
        let nobody = There::default();
        let says = |line: &str| Wish::of(line).unwrap().whom(&nobody).unwrap_err();
        let none = "No computer that takes orders from here was connected yet.";
        assert_eq!(says("allow everything"), none);
        assert_eq!(says("allow everything on desk"), none);
        let none = format!("No agent here is called desk. None runs now. {FORMS}");
        assert_eq!(says("allow everything for desk"), none);
        // Many names are not all told.
        let many = There {
            computers: (1..=20).map(|number| computer(number, &format!("box-{number}"))).collect(),
            agents: Vec::new(),
        };
        let says = Wish::of("allow everything on desk").unwrap().whom(&many).unwrap_err();
        assert!(
            says.contains(" There is box-1, box-10, ") && says.contains(" and 12 more. "),
            "{says}"
        );
    }

    /// What the terminal and the system's window ask after `line`.
    fn asked(line: &str) -> (String, String) {
        let wish = Wish::of(line).unwrap();
        let targets = wish.whom(&there()).unwrap();
        let targets: Vec<_> = targets.iter().collect();
        let sentence = sentence(&targets, wish.time).unwrap().as_str().to_owned();
        (question(&targets, wish.time, MOST_COLUMNS), sentence)
    }

    #[test]
    fn a_person_reads_what_follows_before_they_answer() {
        let (question, sentence) = asked("allow everything on desk");
        let read = "
Allow everything on desk, for 1 hour?
Every agent that you started there, and each that you start later, then does
whatever it decides to, and nobody asks you: it sends, pays, deletes,
installs, types passwords and opens sign-in files. Only its own judgment
then stands between a page that misleads it and your files, accounts and
money.
To delete a home folder or a whole disk it still needs your finger each
time, and it cannot change this switch or its record.
This computer now asks whether it is you. Type `no` to leave everything as
it is. Once it is on, `off` ends it at any time.";
        assert_eq!(question, read);
        let read = "let your agents on desk do everything without asking you, for 1 hour. Then \
                    only their own judgment stands between a misleading page and your files, \
                    accounts and money";
        assert_eq!(sentence, read);

        let (question, sentence) = asked("allow everything for fix-login until I turn it off");
        let begins = "
Allow everything for Claude on desk (fix-login), until you turn it off?
It then does whatever it decides to, and nobody asks you: it sends, pays,
deletes, installs, types passwords and opens sign-in files. Only its own
judgment then stands";
        assert!(question.starts_with(begins), "{question}");
        let read = "let Claude on desk (fix-login) do everything without asking you, until you \
                    turn it off. Then only its own judgment stands between a misleading page and \
                    your files, accounts and money";
        assert_eq!(sentence, read);

        let (question, sentence) = asked("allow everything for tests on desk for 5 minutes");
        let begins = "
Allow everything for 2 agents called Claude on desk (tests), for 5 minutes?
Each of them then does whatever it decides to";
        assert!(question.starts_with(begins), "{question}");
        let read = "let 2 agents called Claude on desk (tests) do everything without asking you, \
                    for 5 minutes. Then only their own judgment stands between a misleading page \
                    and your files, accounts and money";
        assert_eq!(sentence, read);

        // A sentence that says it all would be too long for the system's window.
        let there = There { computers: vec![computer(1, &"b".repeat(30)); 5], agents: Vec::new() };
        let targets = Wish::of("allow everything").unwrap().whom(&there).unwrap();
        let sentence = super::sentence(&targets.iter().collect::<Vec<_>>(), None).unwrap();
        let begins = "let the agents that Eileen's window names do everything without asking you, ";
        assert!(sentence.as_str().starts_with(begins), "{}", sentence.as_str());
    }

    proptest! {
        #[test]
        fn any_line_and_any_names_make_a_question_that_can_be_read(
            line in any::<String>(),
            names in any::<[String; 3]>(),
            count in 1_u8..20,
            minutes in proptest::option::of(1_u32..200_000),
            width in LEAST_COLUMNS..=MOST_COLUMNS,
        ) {
            let [desk, tower, label] = names;
            let computers = vec![computer(1, &desk), computer(2, &tower)];
            let agents = (1..=count).map(|number| agent(number, &computers[0], &label)).collect();
            let there = There { computers, agents };
            for words in [line.clone(), format!("on {line}"), format!("for {line}")] {
                let whole = format!("allow everything {words}");
                let targets = Wish::of(&whole).unwrap().whom(&there);
                prop_assert!(targets.map_or(true, |targets| !targets.is_empty()), "it is for nobody");
            }
            let time = minutes.map(|minutes| minutes * MINUTE);
            let all: Vec<_> = there.everybody().unwrap();
            let agents: Vec<_> = there.agents.iter().map(one_agent).collect();
            for targets in [&all, &agents] {
                let targets: Vec<_> = targets.iter().collect();
                prop_assert!(sentence(&targets, time).is_ok());
                for row in question(&targets, time, width).lines() {
                    prop_assert!(columns(row) <= width, "{row}");
                }
            }
        }
    }
}
