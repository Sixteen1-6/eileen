//! Check 31 over pages made for it, and over this repository's own.

use std::fs;

use super::*;
use crate::repo::mem::MemRepo;

/// A page with all that the check reads: two built controls and their proof, planned ones, and a
/// list of what is not there yet that starts on one line and ends on another.
const TRUE_PAGE: &str = "\
# What Eileen still controls

| | Control | Eileen's own job | A screen driver |
|---|---|---|---|
| 1 | Each action is checked | **Built** | **No** |
| 2 | Your okay | Planned. Until then it is refused, which is **built** | **No** |
| 3 | A record | **Not built** | Planned, to be built later |

### Built, and the tests that hold it

- **1 and 2.** The hook refuses, as
  `eileen-core::jobs::tests::the_hook_refuses` shows.

### Not built, and where it is planned

- **A screen driver**: BUILD.md section 2.18. Not there
  yet: `crates/eileen-core/src/handoff.rs` (BUILD.md section 3.3),
  `scenarios/handoff`. The job model is in `crates/eileen-core/src/jobs.rs`.
- **3**: it goes there too, as a `JobRecord::Kept`. None is kept today
  (`eileen-core::jobs::tests::it_keeps_no_record`).
";
const JOBS: &str = "\
#[cfg(test)]
mod tests {
    #[test]
    fn the_hook_refuses() {}
    #[test]
    fn it_keeps_no_record() {}
}
";

fn repo(page: &str) -> MemRepo {
    MemRepo::default()
        .file("Cargo.toml", "[workspace]\nmembers = [\"crates/*\"]\n")
        .file("crates/eileen-core/Cargo.toml", "[package]\nname = \"eileen-core\"\n")
        .file("crates/eileen-core/src/jobs.rs", JOBS)
        .file(PAGE, page)
}

/// The page with one part of it written differently.
fn page(from: &str, to: &str) -> String {
    assert!(TRUE_PAGE.contains(from), "the page has `{from}`");
    TRUE_PAGE.replacen(from, to, 1)
}

/// Each problem's place, what it is and how to fix it.
fn problems(repo: &dyn Repo) -> Vec<(Place, String)> {
    let mut outcome = Outcome::default();
    let changes = repo.changed_files().expect("the changes are known");
    check(repo, &changes, &mut outcome).expect("the repository answers");
    let text = |finding: super::super::Finding| {
        (finding.place, format!("{}. To fix it, {}", finding.problem, finding.fix))
    };
    outcome.findings.into_iter().map(text).collect()
}

#[track_caller]
fn assert_one(repo: &dyn Repo, place: Place, needle: &str) {
    let found = problems(repo);
    let [(at, problem)] = found.as_slice() else { panic!("one problem, not {found:#?}") };
    assert_eq!(*at, place, "{problem}");
    assert!(problem.contains(needle), "`{problem}` says `{needle}`");
    assert!(problem.contains(PAGE), "`{problem}` names the page");
}

#[test]
fn a_page_that_is_true_passes() {
    assert_eq!(problems(&repo(TRUE_PAGE)), [], "nothing on it is stale");
}

#[test]
fn a_test_the_page_rests_on_cannot_go_away() {
    let renamed = JOBS.replace("the_hook_refuses", "the_hook_asks");
    let gone = repo(TRUE_PAGE).file("crates/eileen-core/src/jobs.rs", &renamed);
    assert_one(&gone, Place::Page(PAGE, 12), "there is no `fn the_hook_refuses`");
    let no_test = JOBS.replacen("#[test]", "", 1);
    let no_test = repo(TRUE_PAGE).file("crates/eileen-core/src/jobs.rs", &no_test);
    assert_one(&no_test, Place::Page(PAGE, 12), "is not a test");
}

#[test]
fn what_is_built_cannot_stay_listed_as_not_there() {
    let built = |repo: MemRepo| repo.file("scenarios/handoff/stop/scenario.toml", "");
    let file = repo(TRUE_PAGE).file("crates/eileen-core/src/handoff.rs", "");
    assert_one(&file, Place::Page(PAGE, 17), "`crates/eileen-core/src/handoff.rs` is not there");
    assert_one(&built(repo(TRUE_PAGE)), Place::Page(PAGE, 18), "`scenarios/handoff` is not there");
    for words in ["*Not there\n  yet*:", "These are not there\n  yet:"] {
        let other = repo(&page("Not there\n  yet:", words));
        assert_one(&built(other), Place::Page(PAGE, 18), "`scenarios/handoff` is not there");
    }
}

#[test]
fn a_built_control_needs_an_entry_that_names_a_test() {
    let row = page("| **Not built** |", "| **Partly built** |");
    assert_one(&repo(&row), Place::Page(PAGE, 7), "add `- **3.**`");
    let no_name = row.replace("### Not built", "- **3.** Its record is `kept`.\n\n### Not built");
    assert_one(&repo(&no_name), Place::Page(PAGE, 7), "add `- **3.**`");
}

/// The tests of Eileen's own job say nothing about a screen driver.
#[test]
fn each_column_needs_a_test_of_its_own() {
    let driver = page("**Built** | **No**", "**Built** | **Built**");
    assert_one(&repo(&driver), Place::Page(PAGE, 5), "add `- **1, a screen driver.**`");
    let entry = "- **1, a screen driver.** `eileen-core::jobs::tests::it_keeps_no_record`.\n\n###";
    let proven = driver.replace("### Not built", &format!("{entry} Not built"));
    assert_eq!(problems(&repo(&proven)), [], "its own entry is its proof");
}

#[test]
fn what_cannot_be_read_fails() {
    let stray = page("The hook refuses", "The `hook refuses");
    let found = problems(&repo(&stray));
    assert_eq!(found.len(), 3, "the backtick, and the two rows its entry no longer proves");
    assert_one(
        &repo(&page("Each action is checked", "Each `action is checked")),
        Place::Page(PAGE, 5),
        "a backtick with no partner",
    );
    let fence = page("Not there\n  yet: `crates", "Not there yet:\n\n```\na\n\nb\n```\n`crates");
    assert_one(&repo(&fence), Place::Page(PAGE, 16), "names no path");
    assert_one(&repo("Moved to the wiki.\n"), Place::Page(PAGE, 1), "marks no control as built");
}

#[test]
fn the_page_stays_where_it_is() {
    let before = MemRepo::default().changed("docs/BUILD.md", "# Build\n");
    assert_eq!(problems(&before), [], "a branch from before the page has none");
    assert_one(&repo(TRUE_PAGE).deleted(PAGE), Place::Files, "is deleted or renamed");
}

/// The merge queue passes `pr-meta` at once and runs the tests on the pull requests it puts
/// together, so this notices two that are true apart and not together, unless they change
/// nothing but documents.
#[test]
fn this_repository_s_own_page_is_true() {
    let repo = checkout();
    assert!(repo.read_head(PAGE).expect("it is in memory").is_some(), "the page is there");
    assert_eq!(problems(&repo), [], "merge main first if your branch does not have this problem");
}

/// The repository on disk, without build output and hidden folders. Files that the check does
/// not read are there, but empty.
fn checkout() -> MemRepo {
    let root = crate::repo_root();
    let mut repo = MemRepo::default();
    let mut folders = vec![String::new()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(root.join(&folder)).expect("a folder can be listed") {
            let entry = entry.expect("a folder can be listed");
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = format!("{folder}{name}");
            if entry.file_type().expect("an entry has a type").is_dir() {
                if !name.starts_with('.') && !matches!(name.as_str(), "target" | "node_modules") {
                    folders.push(format!("{path}/"));
                }
                continue;
            }
            let read = [".rs", ".toml", ".md"].iter().any(|end| name.ends_with(end));
            let text = if read { fs::read_to_string(entry.path()) } else { Ok(String::new()) };
            repo = repo.file(&path, &text.unwrap_or_default());
        }
    }
    repo
}
