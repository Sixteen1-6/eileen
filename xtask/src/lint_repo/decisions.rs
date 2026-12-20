//! Check 12: the decision log follows the grammar of its existing records (BUILD.md section
//! 4b.3).
//!
//! `docs/DECISIONS.md` opens with a title and an introduction, then holds one record per
//! decision: a heading `## D<n>. <title>`, then its fields as top-level bullets
//! (`- <Field>: ...`) in this order: Date, Status, the optional Supersedes and Amends, Decision,
//! Why, Consequences and Source. A field may go on in indented lines and nested bullets, and
//! every field says something. The Date is `YYYY-MM-DD`. The Status is `accepted`, `proposed`
//! or `superseded by D<n>`, then optionally `; amended by D<n>`; a list of records is joined by
//! `, ` or `and`, and a note in parentheses may follow the state or any record.
//!
//! Numbers are sequential: each record is one above the last, except across numbers that
//! `xtask/tidy/decisions.toml` lists as held. An open amendment holds its numbers until it
//! merges, and the records after it need not wait (D87 and D88 were held that way when this
//! check was written). Every `D<n>` the log names outside fenced code, in a heading's title or
//! in a field, is a record in it.

use std::collections::BTreeSet;

use super::tidy::Tidy;
use super::{Check, Finding, Tree, TreeError};

/// The decision log.
const LOG: &str = "docs/DECISIONS.md";

/// Where held numbers are listed, for fixes.
const HELD: &str = "xtask/tidy/decisions.toml";

/// A record's fields in their order, each with whether a record must have it.
const FIELDS: [(&str, bool); 8] = [
    ("Date", true),
    ("Status", true),
    ("Supersedes", false),
    ("Amends", false),
    ("Decision", true),
    ("Why", true),
    ("Consequences", true),
    ("Source", true),
];

/// The field order, for fixes.
const ORDER: &str =
    "Date, Status, Supersedes (optional), Amends (optional), Decision, Why, Consequences, Source";

/// How a Status line is written, for fixes.
const STATUS_FORM: &str = "write `accepted`, `proposed` or `superseded by D<n>`, then optionally \
     `; amended by D<n>`; join records with `, ` or `and`, and put any note in parentheses after \
     the state or a record";

/// Runs check 12.
pub(crate) fn check(
    tree: &dyn Tree,
    tidy: &Tidy,
    findings: &mut Vec<Finding>,
) -> Result<(), TreeError> {
    let Some(text) = tree.read(LOG)? else {
        findings.push(Finding::new(
            Check::Decisions,
            LOG,
            None,
            "the decision log is missing or is not UTF-8 text",
            "restore docs/DECISIONS.md from main",
        ));
        return Ok(());
    };
    for (line, problem, fix) in Log::scan(&text, &tidy.held_decisions).problems {
        findings.push(Finding::new(Check::Decisions, LOG, Some(line), problem, fix));
    }
    Ok(())
}

/// One field of the record being read.
#[derive(Debug)]
struct Field {
    /// Its place in [`FIELDS`].
    index: usize,
    /// Its line.
    line: usize,
    /// Whether it says anything, on its own line or below it.
    said: bool,
}

/// The record being read.
#[derive(Debug)]
struct Record {
    /// Its number, `n` of `D<n>`.
    number: u32,
    /// Its heading's line.
    line: usize,
    /// Its fields so far, in the order written.
    fields: Vec<Field>,
    /// Whether text before its first field was reported.
    early: bool,
}

/// Where the reader is.
#[derive(Debug)]
enum Place {
    /// The title and introduction, before the first record.
    Intro,
    /// Inside a record.
    Record(Record),
    /// After a heading that is not a record's, up to the next heading.
    Skip,
}

/// A problem: the line, what is wrong and the fix.
type Problem = (usize, String, String);

/// An open fenced code block: its marker character, the length of its run and its line.
#[derive(Debug, Clone, Copy)]
struct Fence {
    marker: char,
    run: usize,
    line: usize,
}

impl Fence {
    /// The fence a line opens, if it starts with three or more backticks or tildes.
    fn opened_by(trimmed: &str, line: usize) -> Option<Self> {
        let marker = trimmed.chars().next().filter(|c| matches!(c, '`' | '~'))?;
        let run = trimmed.chars().take_while(|c| *c == marker).count();
        (run >= 3).then_some(Self { marker, run, line })
    }

    /// Whether a line closes this fence: a run at least as long, of the same character alone.
    fn closed_by(self, trimmed: &str) -> bool {
        let trimmed = trimmed.trim_end();
        trimmed.chars().count() >= self.run && trimmed.chars().all(|c| c == self.marker)
    }
}

/// The log, read line by line.
#[derive(Debug)]
struct Log<'a> {
    /// Numbers an open amendment holds, which the records may skip.
    held: &'a BTreeSet<u32>,
    /// Where the reader is.
    place: Place,
    /// The highest record number so far.
    last: u32,
    /// Every record number in the log.
    numbers: BTreeSet<u32>,
    /// Each line outside fenced code that may name records, with its line number.
    prose: Vec<(usize, String)>,
    /// What is wrong, in the order found.
    problems: Vec<Problem>,
}

impl<'a> Log<'a> {
    fn scan(text: &str, held: &'a BTreeSet<u32>) -> Self {
        let mut log = Self {
            held,
            place: Place::Intro,
            last: 0,
            numbers: BTreeSet::new(),
            prose: Vec::new(),
            problems: Vec::new(),
        };
        let mut fence: Option<Fence> = None;
        for (index, line) in text.lines().enumerate() {
            let line_no = index + 1;
            let trimmed = line.trim_start();
            if let Some(open) = fence {
                if open.closed_by(trimmed) {
                    fence = None;
                }
                log.continued(line_no);
                continue;
            }
            if let Some(open) = Fence::opened_by(trimmed, line_no) {
                fence = Some(open);
                log.continued(line_no);
                continue;
            }
            if let Some(heading) = line.strip_prefix("## ") {
                log.end_record();
                log.heading(line_no, heading);
                continue;
            }
            log.prose.push((line_no, line.to_owned()));
            if line.trim().is_empty() {
                continue;
            }
            if trimmed.len() < line.len() {
                log.continued(line_no);
            } else if let Some(field) = line.strip_prefix("- ") {
                log.field(line_no, field);
            } else {
                log.loose(line_no);
            }
        }
        if let Some(open) = fence {
            let run: String = std::iter::repeat_n(open.marker, open.run).collect();
            log.fail(
                open.line,
                "a fenced code block opened here never closes, so the rest of the log is unread",
                format!("close it with a line of `{run}`"),
            );
        }
        log.end_record();
        log.references();
        log
    }

    fn fail(&mut self, line: usize, problem: impl Into<String>, fix: impl Into<String>) {
        self.problems.push((line, problem.into(), fix.into()));
    }

    /// A `## ` line: a record's heading, or a problem.
    fn heading(&mut self, line: usize, text: &str) {
        let Some((number, title)) = record_heading(text) else {
            self.place = Place::Skip;
            self.fail(
                line,
                format!("the heading `## {text}` is not a record's"),
                "write a record's heading as `## D<n>. <title>`; the log has no other `## ` \
                 headings",
            );
            return;
        };
        self.number(line, number);
        if title.trim().is_empty() {
            self.fail(line, format!("D{number} has no title"), "write `## D<n>. <title>`");
        }
        self.prose.push((line, title.to_owned()));
        self.last = self.last.max(number);
        self.numbers.insert(number);
        self.place = Place::Record(Record { number, line, fields: Vec::new(), early: false });
    }

    /// Holds a record's number to the sequence: one above the last, except across held numbers.
    fn number(&mut self, line: usize, number: u32) {
        let last = self.last;
        let next = last.saturating_add(1);
        let fix = format!("number it D{next}");
        if self.numbers.contains(&number) {
            self.fail(line, format!("D{number} is already a record"), fix);
        } else if number < last {
            self.fail(line, format!("D{number} comes after D{last}; numbers are sequential"), fix);
        } else if let Some(first) = (next..number).find(|n| !self.held.contains(n)) {
            self.fail(
                line,
                format!(
                    "D{number} follows D{last}, skipping D{first}, which no open amendment holds"
                ),
                format!(
                    "{fix}, or list each number an open amendment holds in {HELD} with the pull \
                     request that holds it"
                ),
            );
        }
    }

    /// A top-level bullet inside a record: one of its fields, in order.
    fn field(&mut self, line: usize, text: &str) {
        if !matches!(self.place, Place::Record(_)) {
            return;
        }
        let named = text.split_once(':').and_then(|(name, value)| {
            FIELDS.iter().position(|(field, _)| *field == name).map(|index| (index, value.trim()))
        });
        let Some((index, value)) = named else {
            self.fail(
                line,
                format!("`- {}` is not one of the record's fields", excerpt(text)),
                format!("indent it under a field, or name one of the fields: {ORDER}"),
            );
            return;
        };
        let Place::Record(record) = &mut self.place else { return };
        let name = FIELDS.get(index).map_or("", |(name, _)| *name);
        let inline = matches!(name, "Date" | "Status");
        let after = record.fields.iter().map(|field| field.index).max();
        let twice = record.fields.iter().any(|field| field.index == index);
        // A Date or Status is read from its own line, which reports an empty one.
        record.fields.push(Field { index, line, said: inline || !value.is_empty() });
        let number = record.number;
        if twice {
            self.fail(
                line,
                format!("D{number} has a second {name} field"),
                "merge the two into one",
            );
        } else if after.is_some_and(|after| after > index) {
            self.fail(
                line,
                format!("D{number}'s {name} field comes after a field that follows it"),
                format!("order the fields: {ORDER}"),
            );
        }
        match name {
            _ if inline && value.is_empty() => self.fail(
                line,
                format!("D{number}'s {name} field is empty"),
                format!("write the {name} on the field's own line"),
            ),
            "Date" if !is_date(value) => self.fail(
                line,
                format!("D{number}'s Date `{}` is not `YYYY-MM-DD`", excerpt(value)),
                "write the date the decision was made as `YYYY-MM-DD`",
            ),
            "Status" => {
                if let Err(rest) = status(value) {
                    self.fail(
                        line,
                        format!(
                            "D{number}'s Status leaves the log's grammar at `{}`",
                            excerpt(rest)
                        ),
                        STATUS_FORM,
                    );
                }
            }
            _ => {}
        }
    }

    /// An indented or fenced line: it continues the field above it.
    fn continued(&mut self, line: usize) {
        let Place::Record(record) = &mut self.place else { return };
        if let Some(field) = record.fields.last_mut() {
            field.said = true;
        } else if !record.early {
            record.early = true;
            let number = record.number;
            self.fail(
                line,
                format!("text in D{number} before its first field"),
                format!("start the record with its fields: {ORDER}"),
            );
        }
    }

    /// A line at the margin that is neither a heading nor a field.
    fn loose(&mut self, line: usize) {
        if let Place::Record(record) = &self.place {
            let number = record.number;
            self.fail(
                line,
                format!("text in D{number} outside its fields"),
                "indent it under the field it belongs to; every line of a record is in a field",
            );
        }
    }

    /// Checks the record just read for missing and empty fields.
    fn end_record(&mut self) {
        let Place::Record(record) = std::mem::replace(&mut self.place, Place::Intro) else {
            return;
        };
        for (index, (name, required)) in FIELDS.iter().enumerate() {
            if *required && !record.fields.iter().any(|field| field.index == index) {
                self.fail(
                    record.line,
                    format!("D{} has no {name} field", record.number),
                    format!("add `- {name}: ...`, keeping the order {ORDER}"),
                );
            }
        }
        for field in record.fields.iter().filter(|field| !field.said) {
            let name = FIELDS.get(field.index).map_or("", |(name, _)| *name);
            self.fail(
                field.line,
                format!("D{}'s {name} field is empty", record.number),
                "say it on the field's line or in nested bullets below it",
            );
        }
    }

    /// Every `D<n>` outside fenced code names a record of the log.
    fn references(&mut self) {
        let prose = std::mem::take(&mut self.prose);
        for (line, text) in &prose {
            let named: BTreeSet<&str> = record_names(text).collect();
            for digits in named {
                // `D07` is not how the log names D7, and a number too large to read is no record.
                let exists = !digits.starts_with('0')
                    && digits.parse().is_ok_and(|number| self.numbers.contains(&number));
                if !exists {
                    self.fail(
                        *line,
                        format!("D{digits} is named but is not a record in the log"),
                        format!("name an existing record, or add D{digits} first"),
                    );
                }
            }
        }
    }
}

/// The number and title of a record's heading, `D<n>. <title>`.
fn record_heading(text: &str) -> Option<(u32, &str)> {
    let rest = text.strip_prefix('D')?;
    let (digits, title) = rest.split_once(". ")?;
    if digits.starts_with('0') || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    Some((digits.parse().ok()?, title))
}

/// The digits of each record a line names: `D` and digits, standing alone as a word.
fn record_names(text: &str) -> impl Iterator<Item = &str> {
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    text.match_indices('D').filter_map(move |(at, _)| {
        if text.get(..at)?.chars().next_back().is_some_and(word) {
            return None;
        }
        let rest = text.get(at + 1..)?;
        let digits = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
        if digits == 0 || rest.get(digits..)?.chars().next().is_some_and(word) {
            return None;
        }
        rest.get(..digits)
    })
}

/// Whether `value` is a date written `YYYY-MM-DD`.
fn is_date(value: &str) -> bool {
    let mut parts = value.split('-');
    let part = |text: Option<&str>, len: usize, range: std::ops::RangeInclusive<u32>| {
        text.filter(|text| text.len() == len && text.bytes().all(|byte| byte.is_ascii_digit()))
            .and_then(|text| text.parse().ok())
            .is_some_and(|number| range.contains(&number))
    };
    part(parts.next(), 4, 1..=9999)
        && part(parts.next(), 2, 1..=12)
        && part(parts.next(), 2, 1..=31)
        && parts.next().is_none()
}

/// Reads a Status value; on failure, the text where it leaves the grammar.
fn status(value: &str) -> Result<(), &str> {
    let rest = if let Some(list) = value.strip_prefix("superseded by ") {
        records(list)?
    } else if let Some(rest) =
        value.strip_prefix("accepted").or_else(|| value.strip_prefix("proposed"))
    {
        note(rest)?
    } else {
        return Err(value);
    };
    let rest = match rest.strip_prefix("; amended by ") {
        Some(list) => records(list)?,
        None => rest,
    };
    if rest.is_empty() { Ok(()) } else { Err(rest) }
}

/// Skips an optional ` (<note>)`, whose parentheses may nest.
fn note(text: &str) -> Result<&str, &str> {
    let Some(inner) = text.strip_prefix(" (") else { return Ok(text) };
    let mut depth = 1_usize;
    for (at, c) in inner.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return inner.get(at + 1..).ok_or(text);
                }
            }
            _ => {}
        }
    }
    Err(text)
}

/// Skips a list of records, `D<n>` each with an optional note, joined by `, `, ` and ` or
/// `, and `.
fn records(text: &str) -> Result<&str, &str> {
    let mut rest = text;
    loop {
        let digits = rest.strip_prefix('D').map_or("", |after| {
            let end = after.find(|c: char| !c.is_ascii_digit()).unwrap_or(after.len());
            after.get(..end).unwrap_or("")
        });
        if digits.is_empty() {
            return Err(rest);
        }
        rest = note(rest.get(1 + digits.len()..).ok_or(rest)?)?;
        match [", and ", ", ", " and "].into_iter().find_map(|join| rest.strip_prefix(join)) {
            Some(next) => rest = next,
            None => return Ok(rest),
        }
    }
}

/// The start of `text`, short enough to quote in a finding.
fn excerpt(text: &str) -> String {
    const LONGEST: usize = 48;
    if text.chars().count() <= LONGEST {
        text.to_owned()
    } else {
        format!("{}...", text.chars().take(LONGEST).collect::<String>())
    }
}

#[cfg(test)]
mod tests {
    use super::super::mem::{GOOD_DECISIONS, MemTree};
    use super::super::{Check, run};
    use super::status;

    /// Check 12's findings, as `line: problem`, over the clean fixture with this log.
    fn found(log: &str) -> Vec<String> {
        let mut tree = MemTree::clean();
        tree.set("docs/DECISIONS.md", log);
        run(&tree)
            .unwrap()
            .into_iter()
            .filter(|f| f.check == Check::Decisions)
            .map(|f| format!("{}: {}", f.line.unwrap_or(0), f.problem))
            .collect()
    }

    /// The line of the fixture log that starts with `text`.
    fn line(text: &str) -> usize {
        GOOD_DECISIONS.lines().position(|line| line.starts_with(text)).unwrap() + 1
    }

    /// The fixture log with one text replaced, which must occur exactly once.
    fn seeded(from: &str, to: &str) -> String {
        assert_eq!(GOOD_DECISIONS.matches(from).count(), 1, "seed `{from}` once");
        GOOD_DECISIONS.replace(from, to)
    }

    #[test]
    fn the_fixture_log_passes() {
        assert_eq!(found(GOOD_DECISIONS), Vec::<String>::new(), "every accepted form");
    }

    #[test]
    fn a_missing_log_fails() {
        let mut tree = MemTree::clean();
        tree.remove("docs/DECISIONS.md");
        let found: Vec<_> =
            run(&tree).unwrap().into_iter().filter(|f| f.check == Check::Decisions).collect();
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].problem.contains("missing"), "{found:?}");
    }

    #[test]
    fn every_status_form_of_the_grammar_reads() {
        for value in [
            "accepted",
            "proposed",
            "superseded by D19",
            "superseded by D17 and D38",
            "superseded by D16 (scrubbed of the earlier name by owner answer 15 of 2026-10-20)",
            "accepted; amended by D21",
            "accepted; amended by D40 and D43",
            "accepted; amended by D62, D71 and D77 (the `Notes` class; and, proposed, pending)",
            "accepted (owner answer 1 of 2026-10-20); amended by D42, D53, D58 and D94",
            "accepted (owner direction of 2026-10-20, \"stay at the frontier\"); amended by D62",
            "accepted (owner direction; two parts are proposed (see section 7))",
            "accepted; amended by D18 (API keys), D19 (worker names), and D77 (proposed)",
        ] {
            assert_eq!(status(value), Ok(()), "{value}");
        }
    }

    #[test]
    fn a_status_outside_the_grammar_fails() {
        for (value, stops_at) in [
            ("approved", "approved"),
            ("accepted (owner); two parts are proposed", "; two parts are proposed"),
            ("accepted (unclosed", " (unclosed"),
            ("superseded by D9 and", " and"),
            ("superseded by nothing", "nothing"),
            ("accepted; amended by 3", "3"),
            ("accepted; amended by D3,D4", ",D4"),
            ("amended by D3", "amended by D3"),
            ("Accepted", "Accepted"),
            ("accepted.", "."),
        ] {
            assert_eq!(status(value), Err(stops_at), "{value}");
        }
        let found = found(&seeded("- Status: proposed\n", "- Status: proposed until May\n"));
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(
            found[0].contains("D4's Status leaves the log's grammar at ` until May`"),
            "{found:?}"
        );
    }

    #[test]
    fn a_heading_that_is_not_a_records_fails() {
        for heading in ["## D3 Untitled", "## Decision 3. Untitled", "## D03. Untitled", "## Notes"]
        {
            let log = format!("{GOOD_DECISIONS}\n{heading}\n\n- Date: 2026-04-01\n");
            let found = found(&log);
            assert_eq!(found.len(), 1, "{heading}: {found:?}");
            assert!(found[0].contains("is not a record's"), "{heading}: {found:?}");
        }
        let found = found(&seeded("## D5. Name the fields", "## D5. "));
        assert!(found.iter().any(|f| f.contains("D5 has no title")), "{found:?}");
    }

    #[test]
    fn record_numbers_are_sequential_except_across_held_ones() {
        let at = line("## D5.");
        let repeated = found(&seeded("## D5. Name the fields", "## D4. Name the fields"));
        assert!(repeated.contains(&format!("{at}: D4 is already a record")), "{repeated:?}");
        let falling = found(&seeded("## D6. Keep notes short", "## D3. Keep notes short"));
        assert!(falling.iter().any(|f| f.contains("D3 comes after D5")), "{falling:?}");
        let jump = found(&GOOD_DECISIONS.replace("D6", "D60"));
        let at = line("## D6.");
        assert_eq!(
            jump,
            [format!("{at}: D60 follows D5, skipping D6, which no open amendment holds")],
            "a typed jump"
        );
        let mut unheld = MemTree::clean();
        unheld.remove("xtask/tidy/decisions.toml");
        let found: Vec<_> = run(&unheld).unwrap().into_iter().map(|f| f.problem).collect();
        assert_eq!(found, ["D4 follows D2, skipping D3, which no open amendment holds"], "unheld");
    }

    #[test]
    fn fields_out_of_order_twice_or_missing_fail() {
        let swapped = found(&seeded("- Supersedes: D1\n- Decision:", "- Decision:").replace(
            "- Why: The first was unclear.\n",
            "- Why: The first was unclear.\n- Supersedes: D1\n",
        ));
        assert_eq!(swapped.len(), 1, "{swapped:?}");
        assert!(swapped[0].contains("D2's Supersedes field comes after"), "{swapped:?}");
        let twice = found(&seeded(
            "- Source: the fixture.\n",
            "- Source: the fixture.\n- Source: again.\n",
        ));
        assert_eq!(twice.len(), 1, "{twice:?}");
        assert!(twice[0].contains("D1 has a second Source field"), "{twice:?}");
        let missing = found(&seeded("- Why: Readers scan for them.\n", ""));
        assert_eq!(
            missing,
            [format!("{}: D5 has no Why field", line("## D5."))],
            "the heading's line"
        );
    }

    #[test]
    fn a_loose_line_an_unknown_field_or_an_empty_field_fails() {
        let loose = found(&seeded(
            "- Why: They are read often.\n",
            "- Why: They are read often.\nA stray paragraph.\n",
        ));
        assert!(loose.iter().any(|f| f.contains("text in D6 outside its fields")), "{loose:?}");
        let unknown = found(&seeded(
            "- Consequences: None.\n- Source: D1.",
            "- Consequences: None.\n- Notes: D1.\n- Source: D1.",
        ));
        assert!(unknown.iter().any(|f| f.contains("`- Notes: D1.` is not one of")), "{unknown:?}");
        let first =
            found(&seeded("## D6. Keep notes short\n\n", "## D6. Keep notes short\n\n  Early.\n"));
        assert!(first.iter().any(|f| f.contains("text in D6 before its first field")), "{first:?}");
        let empty = found(&seeded(
            "- Consequences:\n  - Records follow one grammar.\n",
            "- Consequences:\n",
        ));
        assert_eq!(empty.len(), 1, "{empty:?}");
        assert!(empty[0].contains("D1's Consequences field is empty"), "{empty:?}");
    }

    #[test]
    fn a_date_not_written_yyyy_mm_dd_fails() {
        for date in ["2026-1-04", "4 January 2026", "2026-13-04", "2026-01-00", "2026-01-04-1", ""]
        {
            let found = found(&seeded("- Date: 2026-01-04\n", &format!("- Date: {date}\n")));
            assert!(found.iter().any(|f| f.contains("D4's Date")), "{date}: {found:?}");
        }
    }

    #[test]
    fn a_named_record_must_exist_outside_fenced_code() {
        let missing = found(&seeded("- Source: D2.\n\n## D5.", "- Source: D2 and D3.\n\n## D5."));
        let at = line("## D5.") - 2;
        assert_eq!(
            missing,
            [format!("{at}: D3 is named but is not a record in the log")],
            "{missing:?}"
        );
        let status = found(&seeded("amended by D6\n", "amended by D9\n"));
        assert!(status.iter().any(|f| f.contains("D9 is named")), "{status:?}");
        let zero = found(&seeded("- Source: D1.\n", "- Source: D01.\n"));
        assert!(zero.iter().any(|f| f.contains("D01 is named")), "{zero:?}");
        let heading =
            found(&seeded("## D6. Keep notes short", "## D6. Keep notes short, unlike D99"));
        assert!(heading.iter().any(|f| f.contains("D99 is named")), "a title: {heading:?}");
        let not_names = seeded(
            "- Why: They are read often.\n",
            "- Why: They are read often, in HUD3, D3D11 and D2's words.\n  ```text\n  D99\n  \
             ```rust\n  D98\n  ```\n  ~~~~\n  D97\n  ~~~~\n",
        );
        assert_eq!(found(&not_names), Vec::<String>::new(), "words and fenced code");
    }

    #[test]
    fn an_unclosed_fence_or_text_before_the_fields_is_reported_once() {
        let unclosed =
            found(&seeded("- Why: They are read often.\n", "- Why: They are read often.\n  ```\n"));
        let at = line("- Why: They are read often.") + 1;
        assert!(
            unclosed
                .iter()
                .any(|f| f
                    .starts_with(&format!("{at}: a fenced code block opened here never closes"))),
            "{unclosed:?}"
        );
        let early = found(&seeded(
            "## D6. Keep notes short\n\n",
            "## D6. Keep notes short\n\n```\nOne.\nTwo.\n```\n",
        ));
        assert_eq!(
            early.iter().filter(|f| f.contains("before its first field")).count(),
            1,
            "{early:?}"
        );
    }
}
