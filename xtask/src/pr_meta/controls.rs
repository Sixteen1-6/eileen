//! Check 31 keeps `docs/HANDOFF-CONTROLS.md` true. The page tells the user which of Eileen's
//! controls still hold once another AI has a task, so a stale line on it is a promise that
//! nobody keeps. What can be checked without a reader is checked: the tests it names exist, each
//! control it marks as built names one, and what it lists as not there yet is not there. Where
//! the page is written in a way this cannot read, it fails instead of passing over it.

use super::resolve::{self, Resolution};
use super::{Check, Outcome, Place};
use crate::repo::{Change, ChangeKind, Repo, RepoError};

/// The page, from the repository root.
const PAGE: &str = "docs/HANDOFF-CONTROLS.md";
/// The heading over the entries that name the tests of each built control.
const PROOF: &str = "### Built, and the tests that hold it";
/// Starts a list of paths that do not exist yet, in any case. Its sentence ends the list.
const ABSENT: &str = "not there yet:";

/// Checks the page at the head commit. A branch from before the page has nothing to check, but
/// no pull request may take the page away.
pub(super) fn check(
    repo: &dyn Repo,
    changes: &[Change],
    outcome: &mut Outcome,
) -> Result<(), RepoError> {
    let Some(page) = repo.read_head(PAGE)? else {
        if changes.iter().any(|change| change.path == PAGE && change.kind == ChangeKind::Deleted) {
            outcome.fail(
                Check::Controls,
                Place::Files,
                format!("`{PAGE}` is deleted or renamed"),
                "keep the page at its path: it tells the user what Eileen controls after a handoff",
            );
        }
        return Ok(());
    };
    let claims = Claims::read(&page);
    let mut fail = |line: usize, problem: String, fix: String| {
        outcome.fail(Check::Controls, Place::Page(PAGE, line), format!("{PAGE} {problem}"), fix);
    };
    for (line, what) in &claims.unreadable {
        fail(
            *line,
            format!("has {what}"),
            "correct it, so that the page can be checked".to_owned(),
        );
    }
    if claims.built.is_empty() {
        fail(
            1,
            "marks no control as built".to_owned(),
            "bring back its table, with a numbered row for each control".to_owned(),
        );
    }
    let members = resolve::members(repo)?;
    for (line, test) in &claims.tests {
        let resolution = match resolve::parse_test_id(test) {
            Ok(id) => resolve::resolve_test(repo, &members, &id)?,
            Err(why) => Resolution::Missing(why),
        };
        if let Resolution::Missing(why) = resolution {
            let fix = "the page tells the user what Eileen still controls after a handoff: name \
                       the test that shows the same now, or correct what the page says there";
            let problem = format!("rests on the test `{test}`, which does not exist: {why}");
            fail(*line, problem, fix.to_owned());
        }
    }
    for (line, path) in &claims.absent {
        if exists(repo, path)? {
            let fix = "say on the page what is built now, and name its tests";
            fail(*line, format!("says that `{path}` is not there yet, and it is"), fix.to_owned());
        }
    }
    for (line, cell) in claims.built.iter().filter(|(_, cell)| !claims.proven.contains(cell)) {
        let label = cell.label(&claims.columns);
        let fix = format!("add `- **{label}.**` and its test under `{PROOF}`, or call it planned");
        fail(*line, format!("marks {label} as built, and no entry for it names a test"), fix);
    }
    Ok(())
}

/// A cell of the page's table: a control, and who holds the task.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Cell {
    row: u32,
    /// From 0, which is Eileen's own job.
    column: usize,
}

impl Cell {
    /// How an entry of the proof names it: by its row, and by its column if that is not the first.
    fn label(self, columns: &[String]) -> String {
        match columns.get(self.column).filter(|_| self.column > 0) {
            Some(column) => format!("{}, {column}", self.row),
            None => self.row.to_string(),
        }
    }
}

/// What the page says that can be checked, each with its line.
#[derive(Debug, Default)]
struct Claims {
    /// The table's columns after the control's name, in lower case.
    columns: Vec<String>,
    built: Vec<(usize, Cell)>,
    /// The cells whose entry in the proof names a test.
    proven: Vec<Cell>,
    tests: Vec<(usize, String)>,
    /// The paths listed as not there yet.
    absent: Vec<(usize, String)>,
    /// What this cannot read.
    unreadable: Vec<(usize, &'static str)>,
}

impl Claims {
    fn read(page: &str) -> Self {
        let mut claims = Self::default();
        let mut in_proof = false;
        // The cells that the entry being read is the proof of.
        let mut entry = Vec::new();
        for block in blocks(page) {
            if block.text.starts_with('#') {
                in_proof = block.text == PROOF || (in_proof && block.text.starts_with("####"));
                entry.clear();
            }
            if block.text.starts_with('|') {
                claims.read_row(&block);
            }
            if in_proof && let Some(rest) = block.text.strip_prefix("- **") {
                entry = claims.cells_of(rest.split("**").next().unwrap_or(rest));
            }
            if claims.read_spans(&block) {
                claims.proven.append(&mut entry);
            }
        }
        claims
    }

    /// A row of a table: the columns' names, or a control by its number.
    fn read_row(&mut self, block: &Block) {
        let cells: Vec<&str> = block.text.trim_matches('|').split('|').map(str::trim).collect();
        let [number, _, holders @ ..] = cells.as_slice() else { return };
        if number.is_empty() {
            self.columns = holders.iter().map(|name| name.to_lowercase()).collect();
        }
        let Ok(row) = number.trim_matches('*').parse() else { return };
        for (column, holder) in holders.iter().enumerate() {
            let built = holder.split("**").skip(1).step_by(2).any(|bold| {
                let bold = bold.to_lowercase();
                bold.contains("built") && !bold.contains("not built")
            });
            if built {
                self.built.push((block.line, Cell { row, column }));
            }
        }
    }

    /// The cells that an entry's label names: its rows, for Eileen's own job if it names no
    /// column.
    fn cells_of(&self, label: &str) -> Vec<Cell> {
        let label = label.to_lowercase();
        let named = |column: &usize| self.columns.get(*column).is_some_and(|c| label.contains(c));
        let mut columns: Vec<usize> = (0..self.columns.len()).filter(named).collect();
        if columns.is_empty() {
            columns.push(0);
        }
        label
            .split(|c: char| !c.is_ascii_digit())
            .filter_map(|row| row.parse().ok())
            .flat_map(|row| columns.iter().map(move |column| Cell { row, column: *column }))
            .collect()
    }

    /// What a block has in backticks. Returns whether it names a test.
    fn read_spans(&mut self, block: &Block) -> bool {
        let pieces: Vec<&str> = block.text.split('`').collect();
        if pieces.len().is_multiple_of(2) {
            self.unreadable.push((block.line, "a backtick with no partner in the text from here"));
            return false;
        }
        let (tests, listed) = (self.tests.len(), self.absent.len());
        let mut line = block.line;
        let (mut lists, mut in_list) = (false, false);
        for (index, piece) in pieces.into_iter().enumerate() {
            if index.is_multiple_of(2) {
                // Prose is wrapped and may be emphasised, so its words are joined first.
                let plain = piece.replace(['*', '_'], "").to_lowercase();
                let prose = plain.split_whitespace().collect::<Vec<_>>().join(" ");
                let (starts, rest) = match prose.rsplit_once(ABSENT) {
                    Some((_, rest)) => (true, rest),
                    None => (false, prose.as_str()),
                };
                lists |= starts;
                in_list = (starts || in_list) && !rest.ends_with('.') && !rest.contains(". ");
            } else if in_list {
                self.absent.push((line, piece.to_owned()));
            } else if piece.contains("::") && piece.starts_with(|c: char| c.is_ascii_lowercase()) {
                // A Rust type also has colons, but no package starts with a capital.
                self.tests.push((line, piece.to_owned()));
            }
            line += piece.matches('\n').count();
        }
        if lists && self.absent.len() == listed {
            self.unreadable
                .push((block.line, "a list of what is not there yet that names no path"));
        }
        self.tests.len() > tests
    }
}

/// A paragraph, a list entry, a row of a table or a heading, with its first line.
#[derive(Debug)]
struct Block {
    line: usize,
    text: String,
}

/// The page in blocks, without fenced code. Markdown pairs backticks inside a block, so one that
/// was forgotten spoils only its own.
fn blocks(page: &str) -> Vec<Block> {
    let mut blocks: Vec<Block> = Vec::new();
    let mut fenced = false;
    let mut open = false;
    for (text, line) in page.lines().zip(1..) {
        let fence = text.trim_start().starts_with("```");
        fenced ^= fence;
        if fence || fenced || text.trim().is_empty() {
            open = false;
            continue;
        }
        let starts = ["- ", "|", "#"].iter().any(|mark| text.starts_with(mark));
        match blocks.last_mut() {
            Some(block) if open && !starts => {
                block.text.push('\n');
                block.text.push_str(text);
            }
            Some(_) | None => blocks.push(Block { line, text: text.to_owned() }),
        }
        open = true;
    }
    blocks
}

/// Whether the head commit has a file or a folder at `path`.
fn exists(repo: &dyn Repo, path: &str) -> Result<bool, RepoError> {
    let path = path.trim_end_matches('/');
    let (parent, name) = path.rsplit_once('/').unwrap_or(("", path));
    let folder = repo.list_dirs_head(parent)?.iter().any(|dir| dir == name);
    Ok(folder || repo.read_head(path)?.is_some())
}

#[cfg(test)]
mod tests;
