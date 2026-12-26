//! Integration tests for xtask's public entry points.

#[cfg(test)]
mod fuzz_corpus;
#[cfg(test)]
mod lint_baseline;
#[cfg(test)]
mod public_docs;
#[cfg(test)]
#[cfg(unix)]
mod reports;
#[cfg(test)]
mod weekly_plan;
#[cfg(test)]
mod wp_notes_merge;
