//! What the person types to have everything allowed for a while ([`Wish`]): for whom, and for how
//! long (BUILD.md section 2.20). It allows nothing yet. The question that follows ([`question`], and
//! [`sentence`] in the system's window) names all that it is for, and only the system's check
//! answers that one.
//!
//! - **The time comes last.** So it is read first, and what stands before it is a name, whatever
//!   words are in it.
//! - **A name is somebody who is there now**, as this terminal shows it or as the person gave it.
//!   One that fits nobody allows nothing, and the person reads which names there are.
//! - **Of agents that share a name the person picks one**, by the piece of its id that they read
//!   with that name, or by its number in a list that says where each runs and when it was started.
//!   Computers that share one are meant together, and the question says how many they are.
//!
//! # Prior art
//!
//! Read on 2026-12-25: SAP's Privileges (SAP/macOS-enterprise-privileges cbac78c232,
//! `PrivilegesAgent/AppDelegate.m`), which makes the user an administrator for some minutes, and
//! sudo (3d19f16a6b, `plugins/sudoers/timestamp.c`), whose yes lasts for some. Both take the time
//! from a setting, and neither says beforehand what follows from it. Here the person says for whom
//! and how long each time, and reads both before they answer.

use std::cmp::Reverse;
use std::time::Duration;

use eileen_contracts::ids::{AgentId, WallTime};
use eileen_mesh::node::MachineId;
use eileen_mesh::serve::{Request, Started};
use eileen_platform::{CheckWords, PlatformError};

use super::noes::{is_by_piece, piece};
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

/// Whoever everything can be allowed for.
#[derive(Debug, Clone, Default)]
pub(super) struct There {
    pub(super) computers: Vec<Computer>,
    pub(super) agents: Vec<Started>,
    /// The time now, to say how long ago each of these was started.
    pub(super) now: WallTime,
}

/// Why a line allows nothing yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Unclear {
    /// It is for nobody who is there. This says what can be typed.
    Nobody(String),
    /// It fits each of these agents, and this lists them. The person picks one by its number.
    Several(String, Vec<Target>),
}

/// The agents that this computer started on another one, later ones too, or one of them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Target {
    pub(super) machine: MachineId,
    pub(super) agent: Option<AgentId>,
    /// `desk`, or `Claude on desk (fix-login)`, with a piece of the agent's id where another one is
    /// called so.
    pub(super) name: String,
}

impl Target {
    /// Whether whatever is allowed for `other` is allowed for this one too.
    pub(super) fn holds(&self, other: &Self) -> bool {
        self.machine == other.machine && (self.agent.is_none() || self.agent == other.agent)
    }

    /// Whether `request` is of this one.
    pub(super) fn is_of(&self, request: &Request) -> bool {
        self.machine == request.machine && self.agent.is_none_or(|agent| agent == request.agent)
    }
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
    pub(super) fn whom(self, there: &There) -> Result<Vec<Target>, Unclear> {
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
        let says = format!("Eileen does not know what {} says there. {FORMS}", name(self.whom));
        Err(Unclear::Nobody(says))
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
    /// Whether `target` is among them.
    pub(super) fn has(&self, target: &Target) -> bool {
        let is_agent =
            |id| self.agents.iter().any(|one| (&one.machine, one.agent) == (&target.machine, id));
        self.computers.iter().any(|one| one.machine == target.machine)
            && target.agent.is_none_or(is_agent)
    }

    fn everybody(&self) -> Result<Vec<Target>, Unclear> {
        if self.computers.is_empty() {
            let none = "No computer that takes orders from here was connected yet.";
            return Err(Unclear::Nobody(none.to_owned()));
        }
        Ok(self.computers.iter().map(on).collect())
    }

    fn on(&self, called: &str) -> Result<Vec<Target>, Unclear> {
        let everybody = self.everybody()?;
        let computers = self.computers_called(called);
        if computers.is_empty() {
            let known = listed(everybody.iter().map(|one| one.name.clone()));
            let called = name(bare(called));
            let says = format!("No computer here is called {called}. There is {known}. {FORMS}");
            return Err(Unclear::Nobody(says));
        }
        Ok(computers.into_iter().map(on).collect())
    }

    fn agents_called(&self, words: &str) -> Result<Vec<Target>, Unclear> {
        let these = |words: &str| {
            let is_meant = |one: &&Started| is_by_piece(words, called(one), one.agent);
            let by_piece: Vec<_> = self.agents.iter().filter(is_meant).collect();
            if by_piece.is_empty() { those(&self.agents, called, words) } else { by_piece }
        };
        let mut agents = these(words);
        let mut parts = parted(words, " on ");
        while agents.is_empty()
            && let Some((agent, computer)) = parts.next()
        {
            let on = self.computers_called(computer);
            agents = these(agent);
            agents.retain(|agent| on.iter().any(|on| on.machine == agent.machine));
        }
        let called = name(bare(words));
        match agents.as_slice() {
            [] => {
                let known = listed(self.agents.iter().map(|one| name(self::called(one))));
                let known =
                    if known.is_empty() { "None runs now" } else { &format!("There is {known}") };
                let says = format!("No agent here is called {called}. {known}. {FORMS}");
                Err(Unclear::Nobody(says))
            }
            [one] => Ok(vec![self.agent(one)]),
            [..] => Err(self.several(&called, agents)),
        }
    }

    /// Lists these agents of one name, the newest first: whoever means one has most likely just
    /// started it.
    fn several(&self, called: &str, mut agents: Vec<&Started>) -> Unclear {
        let count = agents.len();
        agents.sort_unstable_by_key(|one| Reverse(one.agent));
        agents.truncate(LISTED);
        let these = if count > LISTED { ", and these are the newest" } else { "" };
        let mut lines = vec![format!(
            "{count} agents are called {called}{these}. Type the number of the one that you mean."
        )];
        let targets: Vec<_> = agents.into_iter().map(|one| self.agent(one)).collect();
        for (number, target) in (1..).zip(&targets) {
            let ago = target.agent.map(|agent| left(age(agent, self.now)));
            let ago = ago.unwrap_or_default();
            lines.push(format!("{number}: {}, started {ago} ago", target.name));
        }
        Unclear::Several(lines.join("\n"), targets)
    }

    /// This agent, by a name that no other one here has.
    fn agent(&self, one: &Started) -> Target {
        let who = |one: &Started, piece: Option<&str>| {
            who_is(&one.route, &one.computer, one.label.get(), piece)
        };
        let called = who(one, None);
        let is_another = |other: &Started| other.agent != one.agent && who(other, None) == called;
        let piece = self.agents.iter().any(is_another).then(|| piece(one.agent));
        let name = who(one, piece.as_deref());
        Target { machine: one.machine.clone(), agent: Some(one.agent), name }
    }

    fn computers_called(&self, called: &str) -> Vec<&Computer> {
        those(&self.computers, |one| &one.label, called)
    }
}

/// What the person can call an agent. One without a name goes by its AI's.
fn called(one: &Started) -> &str {
    let label = one.label.get();
    if label.is_empty() { one.route.display_name() } else { label }
}

/// How long ago this agent was started, as its id says.
fn age(agent: AgentId, now: WallTime) -> Duration {
    let now = u64::try_from(now.0 / 1_000).unwrap_or_default();
    Duration::from_millis(now.saturating_sub(agent.ulid().timestamp_ms()))
}

fn on(computer: &Computer) -> Target {
    let machine = computer.machine.clone();
    Target { machine, agent: None, name: name(&computer.label) }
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
    // One line never means more than one agent, unless it means a whole computer.
    let who = match targets {
        [Target { agent: Some(_), .. }] => "It",
        _ => "Every agent that you started there, and each that you start later,",
    };
    let lines = format!(
        "\nAllow everything {whom}, {lasts}?\n\
         {who} then does whatever it decides to, and nobody asks you: it sends, pays, deletes, \
         installs, types passwords and opens sign-in files. Only its own judgment then stands \
         between a page that misleads it and your files, accounts and money.\n\
         To delete a home folder or a whole disk it still needs your finger each time, and it \
         cannot change this switch or its record.\n\
         Type `no` to leave everything as it is. Once it is on, `off` ends it at any time."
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
    // The second is for names that are too long for it.
    match targets {
        [Target { agent: Some(_), name, .. }] => {
            says(name, "its").or_else(|_| says("the agent that Eileen's window names", "its"))
        }
        _ => says(&format!("your agents {}", whom(targets)), "their")
            .or_else(|_| says("the agents that Eileen's window names", "their")),
    }
}

#[cfg(test)]
mod tests {
    use eileen_contracts::ids::Untrusted;
    use eileen_contracts::jobs::Route;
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
            // The one of the highest number was started last, a minute after the one before.
            agent: AgentId::from_parts(60_000 * u64::from(number), number.into()),
            label: Untrusted::new(label.to_owned()),
            route: Route::CLAUDE,
        }
    }

    /// So many minutes after the first agent could have been started.
    const fn minute(number: i64) -> WallTime {
        WallTime(number * 60_000_000)
    }

    /// Some computers and agents, some of which have the same name.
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
        There { computers: vec![desk, kims], agents, now: minute(10) }
    }

    /// Whom `line` means, and for how long, or what the person reads instead.
    fn meant(line: &str) -> Result<(String, Option<Duration>), Unclear> {
        let wish = Wish::of(line).expect("it is such a line");
        let targets = wish.whom(&there())?;
        Ok((whom(&targets.iter().collect::<Vec<_>>()), wish.time))
    }

    /// What the person reads after `line`, and the agents of which they pick one.
    fn several(line: &str, there: &There) -> (String, Vec<Target>) {
        match Wish::of(line).unwrap().whom(there) {
            Err(Unclear::Several(says, targets)) => (says, targets),
            other => panic!("{line}: {other:?}"),
        }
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
                "allow everything for tests on Kim's laptop",
                "for Claude on “Kim's laptop” (tests)",
                Some(60),
            ),
            // The words in a name count for nothing where the whole of it is somebody's.
            ("allow everything for “work on the docs for 2 days”", docs, Some(60)),
            ("allow everything for work on the docs for 2 days for 1 hour", docs, Some(60)),
            ("allow everything for Claude", "for Claude on desk", Some(60)),
            ("allow everything for desk", "for Claude on “Kim's laptop” (desk)", Some(60)),
            // One of those that share a name, as the person read it.
            ("allow everything for tests #00002", "for Claude on desk (tests #00002)", Some(60)),
            ("allow everything for #00003 for 5 min", "for Claude on desk (tests #00003)", Some(5)),
            ("allow everything for 00003 on desk", "for Claude on desk (tests #00003)", Some(60)),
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
            // No time begins within a word.
            (
                "for tests-for 5 minutes",
                format!("No agent here is called “tests-for 5 minutes”. {agents}. {FORMS}"),
            ),
            (
                "for 99999999 hours",
                format!("No agent here is called “99999999 hours”. {agents}. {FORMS}"),
            ),
            ("desk", format!("Eileen does not know what desk says there. {FORMS}")),
        ] {
            let nobody = Unclear::Nobody(says);
            assert_eq!(meant(&format!("allow everything {line}")), Err(nobody), "{line}");
        }
        let says = |line: &str, there: &There| match Wish::of(line).unwrap().whom(there) {
            Err(Unclear::Nobody(says)) => says,
            other => panic!("{line}: {other:?}"),
        };
        let nobody = There::default();
        let none = "No computer that takes orders from here was connected yet.";
        assert_eq!(says("allow everything", &nobody), none);
        assert_eq!(says("allow everything on desk", &nobody), none);
        let none = format!("No agent here is called desk. None runs now. {FORMS}");
        assert_eq!(says("allow everything for desk", &nobody), none);
        // Many names are not all told.
        let boxes = (1..=20).map(|number| computer(number, &format!("box-{number}")));
        let many = There { computers: boxes.collect(), ..There::default() };
        let says = says("allow everything on desk", &many);
        assert!(
            says.contains(" There is box-1, box-10, ") && says.contains(" and 12 more. "),
            "{says}"
        );
    }

    #[test]
    fn of_agents_that_share_a_name_the_person_picks_one() {
        let mut there = there();
        let (says, targets) = several("allow everything for tests for 5 minutes", &there);
        let list = "\
3 agents are called tests. Type the number of the one that you mean.
1: Claude on “Kim's laptop” (tests), started 6 minutes ago
2: Claude on desk (tests #00003), started 7 minutes ago
3: Claude on desk (tests #00002), started 8 minutes ago";
        assert_eq!(says, list);
        // Each number is the agent that stands behind it.
        let picked: Vec<_> = targets.iter().map(|one| one.agent.unwrap()).collect();
        let tests = |number: usize| there.agents[number - 1].agent;
        assert_eq!(picked, [tests(4), tests(3), tests(2)]);
        // A computer behind the name leaves out those of another.
        let (says, targets) = several("allow everything for Tests on desk", &there);
        let list = "\
2 agents are called “Tests on desk”. Type the number of the one that you mean.
1: Claude on desk (tests #00003), started 7 minutes ago
2: Claude on desk (tests #00002), started 8 minutes ago";
        assert_eq!((says.as_str(), targets.len()), (list, 2));
        // Another computer can make the piece of an id fit one that the person means.
        let kims = there.computers[1].clone();
        there.agents.push(agent(2, &kims, "docs"));
        let (says, targets) = several("allow everything for #00002", &there);
        assert!(says.contains("(docs)") && says.contains("(tests #00002)"), "{says}");
        assert_eq!(targets.len(), 2);

        // A list can be read whole, so only the newest are in a long one. The clock was set back
        // since the last of them was started.
        let desk = computer(1, "desk");
        there.agents = (1..=20).map(|number| agent(number, &desk, "")).collect();
        there.now = minute(18);
        let (says, targets) = several("allow everything for claude", &there);
        let begins = "\
20 agents are called claude, and these are the newest. Type the number of the one that you mean.
1: Claude on desk (#0000M), started less than a minute ago
2: Claude on desk (#0000K), started less than a minute ago
3: Claude on desk (#0000J), started less than a minute ago
4: Claude on desk (#0000H), started 1 minute ago
";
        assert!(says.starts_with(begins), "{says}");
        assert_eq!((says.lines().count(), targets.len()), (1 + LISTED, LISTED));
    }

    /// What the terminal and the system's window ask about these.
    fn asks(targets: &[Target], time: Option<Duration>) -> (String, String) {
        let targets: Vec<_> = targets.iter().collect();
        let sentence = sentence(&targets, time).unwrap().as_str().to_owned();
        (question(&targets, time, MOST_COLUMNS), sentence)
    }

    /// The same after `line`.
    fn asked(line: &str) -> (String, String) {
        let wish = Wish::of(line).unwrap();
        asks(&wish.whom(&there()).unwrap(), wish.time)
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
Type `no` to leave everything as it is. Once it is on, `off` ends it at any
time.";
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

        // A sentence that says it all would be too long for the system's window.
        let desk = computer(1, &"b".repeat(30));
        let agents = [1, 2].map(|number| agent(number, &desk, &"a".repeat(30)));
        let there = There { computers: vec![desk; 5], agents: agents.to_vec(), now: minute(3) };
        for (line, who, its) in [
            ("allow everything", "agents", "their"),
            ("allow everything for #00002", "agent", "its"),
        ] {
            let targets = Wish::of(line).unwrap().whom(&there).unwrap();
            let (_, sentence) = asks(&targets, None);
            let read = format!(
                "let the {who} that Eileen's window names do everything without asking you, until \
                 you turn it off. Then only {its} own judgment stands between a misleading page \
                 and your files, accounts and money"
            );
            assert_eq!(sentence, read);
        }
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
            let there = There { computers, agents, now: minute(20) };
            for words in [line.clone(), format!("on {line}"), format!("for {line}")] {
                let whole = format!("allow everything {words}");
                match Wish::of(&whole).unwrap().whom(&there) {
                    Ok(targets) => prop_assert!(!targets.is_empty(), "it is for nobody"),
                    Err(Unclear::Nobody(says)) => prop_assert!(says.lines().count() <= 1, "{says}"),
                    Err(Unclear::Several(says, targets)) => {
                        // Each number has one line, whatever the names are.
                        prop_assert_eq!(says.lines().count(), 1 + targets.len());
                    }
                }
            }
            let time = minutes.map(|minutes| minutes * MINUTE);
            for targets in [there.everybody().unwrap(), vec![there.agent(&there.agents[0])]] {
                let targets: Vec<_> = targets.iter().collect();
                prop_assert!(sentence(&targets, time).is_ok());
                for row in question(&targets, time, width).lines() {
                    prop_assert!(columns(row) <= width, "{row}");
                }
            }
        }
    }
}
