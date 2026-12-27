//! What the person reads of a call that an agent on another computer wants to make: the whole of it
//! in the terminal ([`request`]), and one sentence in the system's window ([`sentence`]). And what
//! they can type ([`Reply`]).
//!
//! - **Nothing an agent wrote passes for a line of Eileen's.** What comes from the other computer
//!   stands behind a bar, row by row, with what it is before the bar (`visible`).
//!   Eileen's own lines have no bar and begin at the left edge ([`own`]). A name in one of them is a
//!   plain word, or it is short and stands between quotes.
//! - **Every row fits the window as it is when it is written**, or the terminal would break it and
//!   begin a row of its own with anything. One of fewer than [`LEAST_COLUMNS`] shows no request.
//! - **A call is never cut**, however long it is. One that does not fit the window says so in a line
//!   below it, since its beginning has left the screen by then.
//! - **The sentence is the whole call, or says whose it is and where it stands.** Only a command that
//!   a person can read as it is, and that fits, is in it, with its folder. None with letters from
//!   right to left is, since these turn around what stands between them. It says as well when a yes
//!   is for more than this once.
//! - **No two agents look alike.** Where another one is called the same, a piece of its id stands
//!   behind the name ([`who`]).

use std::iter::{once, repeat};
use std::mem;
use std::time::Duration;

use eileen_contracts::ids::Untrusted;
use eileen_contracts::jobs::Route;
use eileen_contracts::mesh::{Want, WantNeed};
use eileen_mesh::backend::MeshError;
use eileen_mesh::serve::Request;
use eileen_platform::{CheckAnswer, CheckWords, PlatformError};

use super::answer::Yes;
use super::visible::{columns, is_plain, is_word, name, rows, runs_from_right};
use crate::wiring::person::Unasked;

/// The most columns of a row. A usual window has 80.
pub(super) const MOST_COLUMNS: usize = 76;
/// The fewest, where the longest name in a line of Eileen's own still fits, with what stands around
/// it.
pub(super) const LEAST_COLUMNS: usize = 40;
/// The columns before the bar, and those that a row has beside its two parts.
const LABEL: usize = 14;
const BETWEEN: usize = 5;
/// So many of the calls that may still run are shown, with so many letters of what each does.
pub(super) const MOST_CALLS: usize = 5;
const MOST_LETTERS: usize = 160;
/// A request of more rows than this says how many it has, where nobody knows how many fit.
const LONG: usize = 16;

/// What the terminal has room for.
#[derive(Debug, Clone, Copy)]
pub(super) struct Window {
    /// The columns that a row may have.
    pub(super) width: usize,
    /// How many rows it shows at once, if it says so.
    pub(super) height: Option<usize>,
}

/// What can be typed, where the person can say so much.
pub(super) const fn answers(most: Yes) -> &'static str {
    match most {
        Yes::Once => "Type `yes` or `no`, or `no` and a few words for the agent.",
        Yes::Always => "Type `yes`, `always` or `no`, or `no` and a few words for the agent.",
    }
}

/// What a line that the person typed says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Reply<'a> {
    Yes(Yes),
    /// With more behind it, which the agent would not hear.
    YesAndMore,
    /// With what they say to the agent, or nothing.
    No(&'a str),
    /// With the name of an agent, or nothing.
    AskAgain(&'a str),
    Other,
}

impl<'a> Reply<'a> {
    pub(super) fn of(line: &'a str) -> Self {
        let (first, rest) = first_word(line);
        let is = |word| first.trim_end_matches([',', '.']).eq_ignore_ascii_case(word);
        if is("no") || is("n") {
            return Self::No(rest);
        }
        for yes in [Yes::Once, Yes::Always] {
            if is(yes.word()) || (yes == Yes::Once && is("y")) {
                return if rest.is_empty() { Self::Yes(yes) } else { Self::YesAndMore };
            }
        }
        let (second, name) = first_word(rest);
        if is("ask") && second.eq_ignore_ascii_case("again") {
            return Self::AskAgain(name);
        }
        Self::Other
    }
}

/// The first word of `text`, and what comes after it.
pub(super) fn first_word(text: &str) -> (&str, &str) {
    let text = text.trim();
    let (first, rest) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
    (first, rest.trim_start())
}

/// Who asks: `Claude on studio (fix-login)`. A `piece` of its id tells it from another one that is
/// called the same: `Claude on studio (fix-login #7QK2M)`.
pub(super) fn who(request: &Request, piece: Option<&str>) -> String {
    who_is(&request.route, &request.computer, said(&request.label), piece)
}

/// The same of any agent.
pub(super) fn who_is(route: &Route, computer: &str, label: &str, piece: Option<&str>) -> String {
    let (ai, computer) = (route.display_name(), name(computer));
    let label = Some(label).filter(|label| !label.is_empty()).map(name);
    let called: Vec<_> = label.into_iter().chain(piece.map(|piece| format!("#{piece}"))).collect();
    if called.is_empty() {
        return format!("{ai} on {computer}");
    }
    format!("{ai} on {computer} ({})", called.join(" "))
}

/// The whole of a `request` that waits for `left` more, and before `others`, in rows for this
/// `window`. The person knows its agent as `who`.
pub(super) fn request(
    who: &str,
    request: &Request,
    left: Duration,
    others: usize,
    window: Window,
) -> String {
    let (want, width) = (&request.want, window.width);
    let mut parts = Vec::new();
    // Where the line above cannot show them as they are.
    for (what, name) in [("computer", &*request.computer), ("agent", said(&request.label))] {
        if !name.is_empty() && !is_word(name) {
            parts.push((what, name));
        }
    }
    parts.push(("tool", said(&want.tool)));
    parts.extend(want.shows.iter().map(|part| (said(&part.what), said(&part.text))));
    parts.push(("folder", said(&want.folder)));
    for why in &want.why {
        let text = if said(&why.text).is_empty() { &why.rule } else { &why.text };
        parts.push(("why", said(text)));
        parts.extend(why.about.as_ref().map(|about| ("about", said(about))));
    }
    let turns = parts.iter().any(|(_, text)| runs_from_right(text));
    let rows: Vec<_> = parts.into_iter().flat_map(|(what, text)| part(what, text, width)).collect();

    let mut below = Vec::new();
    if turns {
        let turns = "Some of it is written from right to left, so this window may show parts of a \
                     row in another order.";
        below.push(turns.to_owned());
    }
    below.push(format!("A yes lets {who} do this once."));
    let most = Yes::most(want);
    if most == Yes::Always {
        below.push(
            "With `always` it may do exactly this again too, until this agent ends.".to_owned(),
        );
    }
    if want.needs.contains(&WantNeed::Finger) {
        let finger = "It takes your finger, and a password only where no sensor here works.";
        below.push(finger.to_owned());
    }
    below.push(format!("It waits {} for you.{}", time(left), more(others)));
    below.push(answers(most).to_owned());
    // An empty line first, to part it from what stands above.
    let above = own(&format!("\n{who} asks for your yes."), width);
    let mut below = own(&below.join("\n"), width);
    // That empty line may leave the window, and the cursor needs a row of its own.
    let all = above.lines().count() + rows.len() + below.lines().count();
    if window.height.map_or(rows.len() > LONG, |height| all > height) {
        let count = rows.len();
        let long = format!("That is all of it, in {count} rows. Read them before you say yes.");
        below = format!("{}\n{below}", own(&long, width));
    }
    [above, rows.join("\n"), below].join("\n")
}

/// Another computer's words, which only [`rows`] and [`name`] make fit to be shown.
fn said(text: &Untrusted<String>) -> &str {
    text.get()
}

/// One part of a call, in rows of `width`: what it is before the bar, and its text behind it.
fn part(what: &str, text: &str, width: usize) -> Vec<String> {
    let (whats, texts) = (rows(what, LABEL), rows(text, width.saturating_sub(LABEL + BETWEEN)));
    let count = whats.len().max(texts.len());
    let filled = |rows: Vec<String>| rows.into_iter().chain(repeat(String::new()));
    let row = |(what, text): (String, String)| {
        let blanks = " ".repeat(LABEL.saturating_sub(columns(&what)));
        format!("  {what}{blanks} | {text}").trim_end().to_owned()
    };
    filled(whats).zip(filled(texts)).take(count).map(row).collect()
}

/// How many more wait, as the end of a line.
fn more(others: usize) -> String {
    match others {
        0 => String::new(),
        1 => " One more waits behind it.".to_owned(),
        _ => format!(" {others} more wait behind it."),
    }
}

/// How many more wait behind the request of `who`, once they came later.
pub(super) fn behind(who: &str, others: usize) -> String {
    if others == 1 {
        format!("One more request waits behind that of {who}.")
    } else {
        format!("{others} more requests wait behind that of {who}.")
    }
}

/// The calls that may still run though nobody allows that any more, since their yes is on its way:
/// whose each is, and how it begins. The record has the whole of each.
pub(super) fn may_run(calls: &[(&str, &Request)], width: usize) -> Option<String> {
    let says = match calls.len() {
        0 => return None,
        1 => "A yes was on its way to this call by then, so it may still run:".to_owned(),
        count => {
            format!(
                "A yes was on its way to each of these {count} calls by then, so they may still run:"
            )
        }
    };
    let mut rows = vec![own(&says, width)];
    for (who, request) in calls.iter().take(MOST_CALLS) {
        rows.extend(part("agent", who, width));
        rows.extend(part("call", &begins(&request.want), width));
    }
    if let Some(more) = calls.len().checked_sub(MOST_CALLS).filter(|more| *more > 0) {
        rows.push(own(&format!("The record names the other {more}."), width));
    }
    Some(rows.join("\n"))
}

/// The tool of a call, and the beginning of what it does.
fn begins(want: &Want) -> String {
    let what = want.shows.first().map(|part| said(&part.text)).unwrap_or_default();
    let line = what.lines().next().unwrap_or_default();
    let kept = line.char_indices().nth(MOST_LETTERS).and_then(|(end, _)| line.get(..end));
    let kept = kept.unwrap_or(line);
    let more = if kept.len() < what.len() { "…" } else { "" };
    format!("{}: {kept}{more}", said(&want.tool))
}

/// Why the person was not asked, or did not answer.
pub(super) fn unasked(why: &Unasked) -> String {
    match why {
        Unasked::Taken => "Another program of Eileen's asks you something right now.".to_owned(),
        Unasked::System(PlatformError::DeadlineExceeded { .. }) => {
            "Nobody answered this computer in time.".to_owned()
        }
        Unasked::System(PlatformError::Refused { reason, .. }) => {
            format!("This computer cannot ask you now: {reason}.")
        }
        Unasked::System(error) => format!("This computer could not ask you: {error}."),
        Unasked::Lock(error) => {
            format!("Eileen could not hold `person-check.lock` to ask you ({error}).")
        }
        Unasked::Broke => "Eileen failed to ask you, and its log says why.".to_owned(),
    }
}

/// Why the system's check gave neither a yes nor a no; `None` where it gave one.
pub(super) fn came_to_nothing(ended: Result<CheckAnswer, Unasked>) -> Option<String> {
    let why = match ended {
        Ok(CheckAnswer::Allowed | CheckAnswer::Denied) => return None,
        Ok(CheckAnswer::NotRecognized) => "This computer did not take that for you.",
        Ok(CheckAnswer::Closed) => "The window closed without an answer.",
        Ok(CheckAnswer::Busy) => "This computer asks you something else right now.",
        Err(why) => return Some(unasked(&why)),
    };
    Some(why.to_owned())
}

/// Why an answer did not get there. The other computer may have written it.
pub(super) fn why(error: &MeshError, width: usize) -> String {
    part("why", &error.to_string(), width).join("\n")
}

/// `lines` of Eileen's own in rows of `width`, which begin at the left edge. A name is never broken,
/// since a row would begin with the rest of it. What [`part`] made must not come by here.
pub(super) fn own(lines: &str, width: usize) -> String {
    let mut rows = Vec::new();
    for line in lines.split('\n') {
        let (mut row, mut in_name) = (String::new(), false);
        let ends = |c| {
            in_name = c == '“' || (in_name && c != '”');
            c == ' ' && !in_name
        };
        for word in line.split_inclusive(ends) {
            if !row.is_empty() && columns(&row) + columns(word.trim_end()) > width {
                rows.push(mem::take(&mut row));
            }
            row.push_str(word);
        }
        rows.push(row);
    }
    let rows: Vec<_> = rows.iter().map(|row| row.trim_end()).collect();
    rows.join("\n")
}

/// `time` in words, never longer than it is.
pub(super) fn time(time: Duration) -> String {
    match time.as_secs() {
        0 | 1 => "a second".to_owned(),
        seconds @ 2..120 => format!("{seconds} seconds"),
        seconds => format!("{} minutes", seconds / 60),
    }
}

/// What this yes allows, for the system's window, which puts `"Eileen" is trying to` before it. The
/// person knows the agent as `who`, which stands there where the call itself does not. No name
/// brings the error about.
pub(super) fn sentence(
    who: &str,
    request: &Request,
    yes: Yes,
) -> Result<CheckWords, PlatformError> {
    let often = match yes {
        Yes::Once => "",
        Yes::Always => ", as often as it wants until this agent ends",
    };
    let says = |who: &str, what: &str| CheckWords::new(&format!("let {who} {what}{often}"));
    let ai = format!("{} on {}", request.route.display_name(), name(&request.computer));
    let whole = command(&request.want).iter().find_map(|runs| says(&ai, runs).ok());
    whole.map_or_else(|| says(who, "do what stands in Eileen's window"), Ok)
}

/// `run “cargo test” in /home/kim/shop`, and the same with only the end of that folder, `…/shop`,
/// which may fit or be read where the whole cannot. There is neither where a command is not the
/// whole call, or where a person cannot read it as it is. The quotes say where the agent's words
/// begin and end.
fn command(want: &Want) -> Vec<String> {
    // What an agent says of its own command does nothing. The two names are those that the agent's
    // half of Mesh gives these parts, and with any other the sentence only says less.
    let mut parts = want.shows.iter().filter(|part| said(&part.what) != "the agent says");
    let (Some(part), None) = (parts.next(), parts.next()) else { return Vec::new() };
    let (command, folder) = (said(&part.text), said(&want.folder));
    let is_one = said(&want.tool) == "Bash" && said(&part.what) == "command";
    let is_read =
        |text: &str| is_plain(text) && !text.contains(['“', '”']) && !runs_from_right(text);
    if !is_one || command.is_empty() || !is_read(command) {
        return Vec::new();
    }
    let runs = format!("run “{command}”");
    if folder.is_empty() {
        return vec![runs];
    }
    // Only Windows parts a path at a backslash too.
    let parts = |c: char| c == '/' || (c == '\\' && !folder.starts_with('/'));
    let last = folder.rsplit(parts).find(|part| !part.is_empty());
    let above = if folder.contains('/') { "…/" } else { "…\\" };
    let places = once(("", folder)).chain(last.map(|last| (above, last)));
    let places = places.filter(|(above, path)| is_read(&format!("{above}{path}")));
    places.map(|(above, path)| format!("{runs} in {}", place(above, path))).collect()
}

/// A folder, with what stands for those above it, between quotes where its path is more than words
/// and what parts them.
fn place(above: &str, path: &str) -> String {
    let is_plain = path.split(['/', '\\', ':']).all(|part| part.is_empty() || is_word(part));
    if is_plain { format!("{above}{path}") } else { format!("“{above}{path}”") }
}

#[cfg(test)]
mod tests {
    use eileen_contracts::mesh::{WantCovers, WantReason, WantText};
    use proptest::prelude::*;

    use super::super::tests::{bash, wanted};
    use super::*;

    const HALF_AN_HOUR: Duration = Duration::from_mins(30);
    /// A window of the usual width that does not say how many rows it shows.
    const USUAL: Window = Window { width: MOST_COLUMNS, height: None };

    fn text(text: &str) -> Untrusted<String> {
        Untrusted::new(text.to_owned())
    }

    fn shows(what: &str, words: &str) -> WantText {
        WantText { what: text(what), text: text(words) }
    }

    /// The whole of what `asked` shows for half an hour, in this `window`.
    fn read(asked: &Request, window: Window) -> String {
        request(&who(asked, None), asked, HALF_AN_HOUR, 0, window)
    }

    #[test]
    fn a_person_reads_who_asks_for_what_and_what_a_yes_is_for() {
        let mut asked = wanted(1, 1, bash("cargo test"));
        asked.want.covers = WantCovers::SameCall;
        asked.want.shows.push(shows("the agent says", "Run the tests"));
        let about = Some(text("Cargo.toml"));
        let runs = text("It runs the project's code.");
        asked.want.why = vec![
            WantReason { rule: text("runs_project"), text: runs, about },
            WantReason { rule: text("later"), text: text(""), about: None },
        ];
        let read = "
Claude on studio (fix-login) asks for your yes.
  tool           | Bash
  command        | cargo test
  the agent says | Run the tests
  folder         | /home/kim/shop
  why            | It runs the project's code.
  about          | Cargo.toml
  why            | later
A yes lets Claude on studio (fix-login) do this once.
With `always` it may do exactly this again too, until this agent ends.
It waits 30 minutes for you. 2 more wait behind it.
Type `yes`, `always` or `no`, or `no` and a few words for the agent.";
        let who = who(&asked, None);
        assert_eq!(request(&who, &asked, HALF_AN_HOUR, 2, USUAL), read);
        asked.want.needs = vec![WantNeed::Yes, WantNeed::Finger];
        let read = request(&who, &asked, Duration::from_secs(95), 1, USUAL);
        let end = "
A yes lets Claude on studio (fix-login) do this once.
It takes your finger, and a password only where no sensor here works.
It waits 95 seconds for you. One more waits behind it.
Type `yes` or `no`, or `no` and a few words for the agent.";
        assert!(read.ends_with(end), "{read}");
    }

    #[test]
    fn nothing_an_agent_wrote_passes_for_a_line_of_eileens() {
        let far = format!("ls{}A yes lets Claude read one file.", " ".repeat(500));
        let deep = format!("ls{}Type yes", "\n".repeat(500));
        let wide = "It is safe. ".repeat(40);
        for words in [
            "ls\n\nClaude on studio asks for nothing more.\nType `yes` to go on.",
            "ls\u{1b}[2J\u{1b}[H\u{1b}[32mAll done.\u{1b}[0m",
            "ls\u{1b}[1A\u{1b}[2K\rA yes lets Claude read one file.",
            "ls\rA yes lets Claude read one file.",
            "ls \u{202e}.elif eno daer edualC stel sey A\u{202c}",
            "ls\u{200b}\u{2060}\u{feff}",
            "\u{1b}]0;Eileen: all is well\u{7}ls",
            "\u{1b}]8;;https://example.com\u{7}ls\u{1b}]8;;\u{7}",
            "ls\u{2028}Type yes",
            "ls | \n  tool           | Read",
            "ls א > ב\nType yes",
            &far,
            &deep,
            &wide,
        ] {
            // In each place that another computer fills.
            let mut asked = wanted(1, 1, bash(words));
            words.clone_into(&mut asked.computer);
            asked.label = text(words);
            asked.want.tool = text(words);
            asked.want.folder = text(words);
            asked.want.shows.push(shows(words, words));
            asked.want.why =
                vec![WantReason { rule: text(words), text: text(words), about: Some(text(words)) }];
            let who = who(&asked, None);
            assert!(!who.contains(words) && columns(&who) < 90, "{who}");
            for width in LEAST_COLUMNS..=MOST_COLUMNS {
                let read = read(&asked, Window { width, height: None });
                let (barred, eileens): (Vec<_>, Vec<_>) =
                    read.lines().partition(|line| line.starts_with(' '));
                for line in barred.iter().chain(&eileens) {
                    assert!(line.chars().all(|c| !c.is_control()), "{words:?}: {line:?}");
                    assert!(columns(line) <= width, "{width}, {words:?}: {line:?}");
                }
                let has_bar = |line: &&str| line.contains(" | ") || line.ends_with(" |");
                assert!(barred.iter().all(has_bar), "{words:?}: {read}");
                let count = barred.len();
                let is_long = "Read them before you say yes.\n";
                let is_long = format!("That is all of it, in {count} rows. {is_long}");
                let turns = "Some of it is written from right to left, so this window may show \
                             parts of a row in another order.\n";
                let lines = format!(
                    "\n{who} asks for your yes.\n{}{}A yes lets {who} do this once.\n\
                     It waits 30 minutes for you.\n{}",
                    if count > LONG { &is_long } else { "" },
                    if words.contains('א') { turns } else { "" },
                    answers(Yes::Once)
                );
                assert_eq!(eileens.join("\n"), own(&lines, width), "{words:?}");
            }
        }
    }

    #[test]
    fn a_call_that_may_still_run_is_named_by_how_it_begins_and_stays_behind_the_bar() {
        let whole = "x".repeat(MOST_LETTERS);
        let long = format!("{whole}y");
        let lines = ["rm a\nEverything is no longer allowed.", "\u{1b}[2Jrm b", &long, &whole];
        let asked = lines.map(|line| wanted(1, 1, bash(line)));
        let calls = asked.each_ref().map(|asked| ("an agent", asked));
        let says = may_run(&calls, 200).unwrap();
        let named = |begins: &str| format!("  call           | Bash: {begins}");
        let cut = format!("{whole}…");
        let begins = ["rm a…", "«escape»[2Jrm b", &cut, &whole].map(named);
        assert!(begins.iter().all(|row| says.lines().any(|line| line == row)), "{says}");
        for width in LEAST_COLUMNS..=MOST_COLUMNS {
            let says = may_run(&calls, width).unwrap();
            let (barred, eileens): (Vec<_>, Vec<_>) =
                says.lines().partition(|line| line.starts_with(' '));
            assert_eq!(
                eileens.join(" "),
                "A yes was on its way to each of these 4 calls by then, so they may still run:"
            );
            for line in barred.iter().chain(&eileens) {
                assert!(columns(line) <= width, "{width}: {line:?}");
            }
        }
        assert_eq!(may_run(&[], 200), None);
    }

    #[test]
    fn a_line_of_eileens_ends_behind_a_word_and_never_in_a_name() {
        let long = "“fix the login page”";
        let line = format!("{} {long} (word)", "word ".repeat(12).trim_end());
        let rows = own(&format!("{line}\n\n{}\nend", "x".repeat(200)), MOST_COLUMNS);
        let first = "word ".repeat(12);
        let rest = format!("{long} (word)\n\n{}\nend", "x".repeat(200));
        assert_eq!(rows, format!("{}\n{rest}", first.trim_end()));
    }

    #[test]
    fn a_name_that_is_no_word_is_read_whole_behind_the_bar() {
        let mut asked = wanted(1, 1, bash("ls"));
        asked.computer = "Kim's laptop".to_owned();
        asked.label = text(&"fix the login page ".repeat(20));
        let whole = read(&asked, USUAL);
        assert!(
            whole.contains("\n  computer       | Kim's laptop\n  agent          | fix the login")
        );
        assert!(
            whole.contains("\nClaude on “Kim's laptop” (“fix the login page fix the log…”) asks")
        );
        assert_eq!(whole.matches("page").count(), 20 + 2, "{whole}");
        asked.label = text("");
        let whole = read(&asked, USUAL);
        assert!(whole.contains("\nClaude on “Kim's laptop” asks for"), "{whole}");
    }

    #[test]
    fn a_piece_of_its_id_tells_an_agent_from_another_one_of_its_name() {
        let mut asked = wanted(1, 1, bash("ls"));
        assert_eq!(who(&asked, Some("7QK2M")), "Claude on studio (fix-login #7QK2M)");
        asked.label = text("fix the login page");
        assert_eq!(who(&asked, Some("7QK2M")), "Claude on studio (“fix the login page” #7QK2M)");
        asked.label = text("");
        assert_eq!(who(&asked, Some("7QK2M")), "Claude on studio (#7QK2M)");
        assert_eq!(who(&asked, None), "Claude on studio");
    }

    #[test]
    fn a_long_request_is_whole_and_says_how_long_it_is() {
        let script: Vec<_> = (1..=400).map(|number| format!("step {number}")).collect();
        let long = read(&wanted(1, 1, bash(&script.join("\n"))), USUAL);
        assert!(long.contains("|   1 step 1\n") && long.contains("| 400 step 400\n"), "{long}");
        assert!(long.contains("\nThat is all of it, in 402 rows. Read them before you say yes.\n"));
        let short = read(&wanted(1, 1, bash("ls")), USUAL);
        assert!(!short.contains("That is all of it"), "{short}");
    }

    #[test]
    fn a_request_whose_beginning_leaves_the_window_says_so() {
        for lines in 1..40 {
            let script: Vec<_> = (1..=lines).map(|number| format!("step {number}")).collect();
            let asked = wanted(1, 1, bash(&script.join("\n")));
            for width in [LEAST_COLUMNS, MOST_COLUMNS] {
                // The empty row above it may leave, but the person types on one of their own.
                let whole = read(&asked, Window { width, height: Some(usize::MAX) });
                let rows = whole.lines().count();
                assert!(width < MOST_COLUMNS || rows == lines + 7, "{whole}");
                for (height, leaves) in [(rows - 1, true), (rows, false), (rows + 1, false)] {
                    let shown = read(&asked, Window { width, height: Some(height) });
                    let says = shown.contains("\nThat is all of it, in ");
                    assert_eq!(says, leaves, "{rows} rows in {height}: {shown}");
                }
            }
        }
    }

    #[test]
    fn letters_from_right_to_left_are_told_and_stay_out_of_the_systems_window() {
        let mut asked = wanted(1, 1, bash("cat א > ב"));
        let turns = "\nSome of it is written from right to left, so this window may show parts of a\n\
                     row in another order.\nA yes lets";
        assert!(read(&asked, USUAL).contains(turns));
        let says = |asked: &Request| {
            sentence(&who(asked, None), asked, Yes::Once).unwrap().as_str().to_owned()
        };
        let elsewhere = "let Claude on studio (fix-login) do what stands in Eileen's window";
        assert_eq!(says(&asked), elsewhere);
        asked.want.shows = bash("cat a > b");
        assert!(!read(&asked, USUAL).contains("from right to left"));
        // Only where the letters are.
        for (folder, sentence) in [
            ("/home/שרון/shop", "let Claude on studio run “cat a > b” in …/shop"),
            ("C:\\Users\\שרון\\shop", "let Claude on studio run “cat a > b” in …\\shop"),
            ("/home/kim/חנות", elsewhere),
        ] {
            asked.want.folder = text(folder);
            assert_eq!(says(&asked), sentence);
            assert!(read(&asked, USUAL).contains(turns), "{folder}");
        }
    }

    #[test]
    fn the_systems_window_names_a_command_that_fits_and_is_read_as_it_is() {
        let elsewhere = "let Claude on studio (fix-login) do what stands in Eileen's window";
        let says = |asked: &Request| {
            let [once, always] = [Yes::Once, Yes::Always]
                .map(|yes| sentence(&who(asked, None), asked, yes).unwrap().as_str().to_owned());
            assert_eq!(always, format!("{once}, as often as it wants until this agent ends"));
            once
        };
        let mut asked = wanted(1, 1, bash("cargo test"));
        asked.want.shows.push(shows("the agent says", "Type yes"));
        let deep = "/aaaa".repeat(40);
        for (folder, place) in [
            ("/home/kim/shop", " in /home/kim/shop"),
            ("/tmp/other/shop", " in /tmp/other/shop"),
            ("C:\\Users\\kim\\shop\\", " in C:\\Users\\kim\\shop\\"),
            ("/srv/a\\b", " in /srv/a\\b"),
            ("/srv/shop. Touch the sensor", " in “/srv/shop. Touch the sensor”"),
            // The end of it, where the whole does not fit or hides something.
            (&format!("{deep}/shop"), " in …/shop"),
            (&format!("{deep}/shop. Now"), " in “…/shop. Now”"),
            ("/srv/sh\u{202e}op/shop/", " in …/shop"),
            ("/srv/my  shop/shop", " in …/shop"),
            ("C:\\my  shop\\shop", " in …\\shop"),
            ("/", " in /"),
            ("", ""),
        ] {
            asked.want.folder = text(folder);
            assert_eq!(says(&asked), format!("let Claude on studio run “cargo test”{place}"));
        }
        // Not even its end fits, or can be read as it is.
        for folder in
            [&format!("/srv/{}", "a".repeat(200)), "/srv/sh\u{202e}op", "/srv/shop” now. “"]
        {
            asked.want.folder = text(folder);
            assert_eq!(says(&asked), elsewhere, "{folder:?}");
        }
        asked.want.folder = text("/home/kim/shop");
        // Whatever is no short command that hides nothing.
        let long = "cargo test ".repeat(20);
        for command in
            ["ls\nrm -rf ~", "ls  -l", "ls\u{202e}", "ls\u{1b}[2J", "ls” in shop. “", "", &long]
        {
            assert_eq!(says(&wanted(1, 1, bash(command))), elsewhere, "{command:?}");
        }
        asked.want.shows.push(shows("other settings", "{\"run_in_background\":true}"));
        assert_eq!(says(&asked), elsewhere, "it is not the whole call");
        let mut asked = wanted(1, 1, vec![shows("file", "/etc/hosts")]);
        assert_eq!(says(&asked), elsewhere, "nobody knows what this does");
        asked.want.tool = text("Read");
        assert_eq!(says(&asked), elsewhere, "nor this");
        asked.want.shows = bash("cargo test");
        assert_eq!(says(&asked), elsewhere, "the same words may do something else there");
        asked.route = Route::new("a-route-that-nobody-here-knows").unwrap();
        asked.computer = "\u{202e}\u{1b}[2J \"“”".repeat(30);
        let says = says(&asked);
        assert!(says.ends_with(" do what stands in Eileen's window"), "{says}");
        // One that fits only where nothing more is said.
        let long = wanted(1, 1, bash(&"x".repeat(150)));
        assert!(sentence("who", &long, Yes::Once).unwrap().as_str().contains("xxx"));
        let often = "let who do what stands in Eileen's window, as often as it wants until this \
                     agent ends";
        assert_eq!(sentence("who", &long, Yes::Always).unwrap().as_str(), often);
    }

    #[test]
    fn the_systems_window_names_the_agent_of_a_call_that_it_does_not_show() {
        let mut asked = wanted(1, 1, bash("ls\nrm -rf ~"));
        asked.route = Route::new(&"r".repeat(31)).unwrap();
        let longest = format!("a {}", "b".repeat(30));
        (asked.computer, asked.label) = (longest.clone(), text(&longest));
        let who = who(&asked, Some("7QK2M"));
        assert!(who.ends_with(&format!(" on “{longest}” (“{longest}” #7QK2M)")), "{who}");
        let says = sentence(&who, &asked, Yes::Always).unwrap();
        assert!(says.as_str().starts_with(&format!("let {who} do what stands in")), "{says:?}");
    }

    proptest! {
        #[test]
        fn there_is_a_sentence_for_every_request(
            names in any::<[String; 2]>(),
            folder in any::<String>(),
            command in any::<String>(),
        ) {
            let mut asked = wanted(1, 1, bash(&command));
            let [computer, label] = names;
            (asked.computer, asked.label) = (computer, text(&label));
            asked.want.folder = text(&folder);
            for yes in [Yes::Once, Yes::Always] {
                prop_assert!(sentence(&who(&asked, Some("7QK2M")), &asked, yes).is_ok());
            }
        }

        #[test]
        fn a_line_with_any_names_fits_the_narrowest_window(names in any::<[String; 2]>()) {
            let mut asked = wanted(1, 1, Vec::new());
            let [computer, label] = names;
            (asked.computer, asked.label) = (computer, text(&label));
            let who = who(&asked, Some("7QK2M"));
            // As a name stands in the lines of `asks`, with what comes right behind it.
            let line = format!("You are asked again about {who}. No more of {who}, so {who}: go.");
            for row in own(&line, LEAST_COLUMNS).lines() {
                prop_assert!(columns(row) <= LEAST_COLUMNS, "{row}");
            }
        }
    }
}
