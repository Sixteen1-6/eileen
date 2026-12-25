//! What the person reads of a call that an agent on another computer wants to make: the whole of it
//! in the terminal ([`request`]), and one sentence in the system's window ([`sentence`]).
//!
//! - **Nothing an agent wrote passes for a line of Eileen's.** What comes from the other computer
//!   stands behind a bar, row by row, with what it is before the bar (`visible`).
//!   Eileen's own lines have no bar and begin at the left edge ([`own`]). A name in one of them is a
//!   plain word, or it is short and stands between quotes.
//! - **A call is never cut**, however long it is. A long one says so in a line below it, since its
//!   beginning has left the screen by then.
//! - **The sentence is the whole call, or says where that stands.** Only a command that a person can
//!   read as it is, and that fits, is in it.

use std::iter::repeat;
use std::mem;
use std::time::Duration;

use eileen_contracts::ids::Untrusted;
use eileen_contracts::mesh::{Want, WantCovers, WantNeed};
use eileen_mesh::backend::MeshError;
use eileen_mesh::serve::Request;
use eileen_platform::{CheckWords, PlatformError};

use super::visible::{columns, is_plain, is_word, name, rows};
use crate::wiring::person::Unasked;

/// The columns of a row: before the bar, behind it, and with what is between them. A usual terminal
/// has 80.
const LABEL: usize = 14;
const TEXT: usize = 57;
const ROW: usize = LABEL + TEXT + 5;
/// A request of more rows than this says how many it has.
const LONG: usize = 16;

/// What can be typed.
pub(super) const ANSWERS: &str =
    "Type `yes` or `no`, or `no` and a few words that the agent is to hear.";

/// Who asks: `Claude on studio (fix-login)`.
pub(super) fn who(request: &Request) -> String {
    let (ai, computer) = (request.route.display_name(), name(&request.computer));
    match said(&request.label) {
        "" => format!("{ai} on {computer}"),
        label => format!("{ai} on {computer} ({})", name(label)),
    }
}

/// The whole of a request that waits for `left` more, and before `others`.
pub(super) fn request(request: &Request, left: Duration, others: usize) -> String {
    let (who, want) = (who(request), &request.want);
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
    let rows: Vec<_> = parts.into_iter().flat_map(|(what, text)| part(what, text)).collect();

    // An empty line first, to part it from what stands above.
    let mut lines = vec![String::new(), format!("{who} asks for your yes.")];
    let count = rows.len();
    lines.extend(rows);
    if count > LONG {
        lines.push(format!("That is all of it, in {count} rows. Read them before you say yes."));
    }
    lines.push(format!("A yes lets {who} {}.", covers(want.covers)));
    if want.needs.contains(&WantNeed::Finger) {
        let finger =
            "It takes your finger. A password counts only where nothing here can read one.";
        lines.push(finger.to_owned());
    }
    lines.push(format!("It waits {} for you.{}", time(left), more(others)));
    lines.push(ANSWERS.to_owned());
    lines.join("\n")
}

/// Another computer's words, which only [`rows`] and [`name`] make fit to be shown.
fn said(text: &Untrusted<String>) -> &str {
    text.get()
}

/// One part of a call: what it is before the bar, and its text behind it.
fn part(what: &str, text: &str) -> Vec<String> {
    let (whats, texts) = (rows(what, LABEL), rows(text, TEXT));
    let count = whats.len().max(texts.len());
    let filled = |rows: Vec<String>| rows.into_iter().chain(repeat(String::new()));
    let row = |(what, text): (String, String)| {
        let blanks = " ".repeat(LABEL.saturating_sub(columns(&what)));
        format!("  {what}{blanks} | {text}").trim_end().to_owned()
    };
    filled(whats).zip(filled(texts)).take(count).map(row).collect()
}

const fn covers(covers: WantCovers) -> &'static str {
    match covers {
        WantCovers::ThisCall => "do this once",
        WantCovers::SameCall => "do this, and exactly this again until it ends",
        WantCovers::Other => "do more than this Eileen knows of",
    }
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

/// Why an answer did not get there. The other computer may have written it.
pub(super) fn why(error: &MeshError) -> String {
    part("why", &error.to_string()).join("\n")
}

/// `lines` of Eileen's own, in rows that fit the terminal. A name is never broken, since a row could
/// begin with the rest of it. What [`part`] made fits already.
pub(super) fn own(lines: &str) -> String {
    let mut rows = Vec::new();
    for line in lines.split('\n') {
        let (mut row, mut in_name) = (String::new(), false);
        let ends = |c| {
            in_name = c == '“' || (in_name && c != '”');
            c == ' ' && !in_name
        };
        for word in line.split_inclusive(ends) {
            if !row.is_empty() && columns(&row) + columns(word.trim_end()) > ROW {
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
fn time(time: Duration) -> String {
    match time.as_secs() {
        0 | 1 => "a second".to_owned(),
        seconds @ 2..120 => format!("{seconds} seconds"),
        seconds => format!("{} minutes", seconds / 60),
    }
}

/// What a yes allows, for the system's window, which puts `"Eileen" is trying to` before it. No name
/// brings the error about.
pub(super) fn sentence(request: &Request) -> Result<CheckWords, PlatformError> {
    let who = format!("{} on {}", request.route.display_name(), name(&request.computer));
    let whole = command(&request.want).map(|runs| CheckWords::new(&format!("let {who} {runs}")));
    let Some(Ok(whole)) = whole else {
        return CheckWords::new(&format!("let {who} do what stands in Eileen's window"));
    };
    Ok(whole)
}

/// `run “cargo test” in shop`, where a command is the whole call and a person can read it as it is.
/// The quotes say where the agent's words begin and end.
fn command(want: &Want) -> Option<String> {
    // What an agent says of its own command does nothing. The two names are those that the agent's
    // half of Mesh gives these parts, and with any other the sentence only says less.
    let mut parts = want.shows.iter().filter(|part| said(&part.what) != "the agent says");
    let (Some(part), None) = (parts.next(), parts.next()) else { return None };
    let (command, folder) = (said(&part.text), said(&want.folder));
    let is_one = said(&want.tool) == "Bash" && said(&part.what) == "command";
    let is_read = !command.is_empty() && is_plain(command) && !command.contains(['“', '”']);
    if !is_one || !is_read {
        return None;
    }
    // Only Windows parts a path at a backslash too.
    let parts = |c: char| c == '/' || (c == '\\' && !folder.starts_with('/'));
    let last = folder.rsplit(parts).find(|part| !part.is_empty());
    let place = last.map(|last| format!(" in {}", name(last))).unwrap_or_default();
    Some(format!("run “{command}”{place}"))
}

#[cfg(test)]
mod tests {
    use eileen_contracts::jobs::Route;
    use eileen_contracts::mesh::{WantReason, WantText};
    use proptest::prelude::*;

    use super::super::tests::{bash, wanted};
    use super::*;

    const HALF_AN_HOUR: Duration = Duration::from_mins(30);

    fn text(text: &str) -> Untrusted<String> {
        Untrusted::new(text.to_owned())
    }

    fn shows(what: &str, words: &str) -> WantText {
        WantText { what: text(what), text: text(words) }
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
A yes lets Claude on studio (fix-login) do this, and exactly this again
until it ends.
It waits 30 minutes for you. 2 more wait behind it.
Type `yes` or `no`, or `no` and a few words that the agent is to hear.";
        assert_eq!(own(&request(&asked, HALF_AN_HOUR, 2)), read);
        asked.want.covers = WantCovers::ThisCall;
        asked.want.needs = vec![WantNeed::Yes, WantNeed::Finger];
        let read = request(&asked, Duration::from_secs(95), 1);
        let end = "
A yes lets Claude on studio (fix-login) do this once.
It takes your finger. A password counts only where nothing here can read one.
It waits 95 seconds for you. One more waits behind it.
Type ";
        assert!(read.contains(end), "{read}");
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
            let read = own(&request(&asked, HALF_AN_HOUR, 0));
            let mut eileens = Vec::new();
            for line in read.lines() {
                assert!(line.chars().all(|c| !c.is_control()), "{words:?}: {line:?}");
                assert!(columns(line) <= ROW, "{words:?}: {line:?}");
                if line.starts_with(' ') {
                    let barred = line.contains(" | ") || line.ends_with(" |");
                    assert!(barred, "{words:?}: {line:?}");
                } else {
                    eileens.push(line);
                }
            }
            eileens.retain(|line| !line.starts_with("That is all of it, in "));
            let who = who(&asked);
            assert!(!who.contains(words) && columns(&who) < 90, "{who}");
            let lines = format!(
                "\n{who} asks for your yes.\nA yes lets {who} do this once.\n\
                 It waits 30 minutes for you.\n{ANSWERS}"
            );
            assert_eq!(eileens.join("\n"), own(&lines), "{words:?}");
        }
    }

    #[test]
    fn a_line_of_eileens_ends_behind_a_word_and_never_in_a_name() {
        let long = "“fix the login page”";
        let line = format!("{} {long} (word)", "word ".repeat(12).trim_end());
        let rows = own(&format!("{line}\n\n{}\nend", "x".repeat(200)));
        let first = "word ".repeat(12);
        let rest = format!("{long} (word)\n\n{}\nend", "x".repeat(200));
        assert_eq!(rows, format!("{}\n{rest}", first.trim_end()));
        let barred = part("command", &"cargo test ".repeat(40)).join("\n");
        assert_eq!(own(&barred), barred, "what stands behind a bar is in rows already");
    }

    #[test]
    fn a_name_that_is_no_word_is_read_whole_behind_the_bar() {
        let mut asked = wanted(1, 1, bash("ls"));
        asked.computer = "Kim's laptop".to_owned();
        asked.label = text(&"fix the login page ".repeat(20));
        let read = request(&asked, HALF_AN_HOUR, 0);
        assert!(
            read.contains("\n  computer       | Kim's laptop\n  agent          | fix the login")
        );
        assert!(
            read.contains("\nClaude on “Kim's laptop” (“fix the login page fix the log…”) asks")
        );
        assert_eq!(read.matches("page").count(), 20 + 2, "{read}");
        asked.label = text("");
        assert!(request(&asked, HALF_AN_HOUR, 0).contains("\nClaude on “Kim's laptop” asks for"));
    }

    #[test]
    fn a_long_request_is_whole_and_says_how_long_it_is() {
        let script: Vec<_> = (1..=400).map(|number| format!("step {number}")).collect();
        let read = request(&wanted(1, 1, bash(&script.join("\n"))), HALF_AN_HOUR, 0);
        assert!(read.contains("|   1 step 1\n") && read.contains("| 400 step 400\n"), "{read}");
        assert!(read.contains("\nThat is all of it, in 402 rows. Read them before you say yes.\n"));
        let short = request(&wanted(1, 1, bash("ls")), HALF_AN_HOUR, 0);
        assert!(!short.contains("That is all of it"), "{short}");
    }

    #[test]
    fn the_systems_window_names_a_command_that_fits_and_is_read_as_it_is() {
        let elsewhere = "let Claude on studio do what stands in Eileen's window";
        let says = |asked: &Request| sentence(asked).unwrap().as_str().to_owned();
        let mut asked = wanted(1, 1, bash("cargo test"));
        asked.want.shows.push(shows("the agent says", "Type yes"));
        for (folder, place) in [
            ("/home/kim/shop", " in shop"),
            ("C:\\Users\\kim\\shop\\", " in shop"),
            ("/srv/a\\b", " in “a\\b”"),
            ("/srv/shop. Touch the sensor", " in “shop. Touch the sensor”"),
            ("/", ""),
            ("", ""),
        ] {
            asked.want.folder = text(folder);
            assert_eq!(says(&asked), format!("let Claude on studio run “cargo test”{place}"));
        }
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
        asked.route = Route::new("a-route-that-nobody-here-knows").unwrap();
        asked.computer = "\u{202e}\u{1b}[2J \"“”".repeat(30);
        let says = says(&asked);
        assert!(says.ends_with(" do what stands in Eileen's window"), "{says}");
    }

    proptest! {
        #[test]
        fn there_is_a_sentence_for_every_request(
            computer in any::<String>(),
            folder in any::<String>(),
            command in any::<String>(),
        ) {
            let mut asked = wanted(1, 1, bash(&command));
            asked.computer = computer;
            asked.want.folder = text(&folder);
            prop_assert!(sentence(&asked).is_ok());
        }
    }
}
