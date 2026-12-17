//! An in-memory tree for the fixture tests, starting from a clean repository that passes every
//! check, so each test seeds exactly one violation.

use std::collections::BTreeMap;

use super::{Tree, TreeError};

/// A tree of fixture files.
#[derive(Debug, Clone, Default)]
pub(crate) struct MemTree {
    files: BTreeMap<String, String>,
    paths: Vec<String>,
}

/// A crate doc with every heading of BUILD.md section 4b.4.
pub(crate) const GOOD_CRATE_DOC: &str = "\
//! A demo crate for the fixtures.
//!
//! # Owns
//!
//! - The demo.
//!
//! # Does not own
//!
//! - Anything else.
//!
//! # Invariants
//!
//! - None (a test says so).
//!
//! # Boundaries
//!
//! - Called by nobody; may depend on nothing.
//!
//! # Testing
//!
//! - Fast command: `cargo xtask test -p demo`.
//!
//! # Traps
//!
//! - None.
//!
//! # Logs and tracing
//!
//! - None.
//!
//! # Do not change without a decision record
//!
//! - Nothing.

#![forbid(unsafe_code)]

/// The answer.
pub const ANSWER: u8 = 42;
";

/// A decision log with every form check 12 accepts: notes after a state and after a record,
/// lists joined by `, ` and `and`, the optional fields, nested bullets and a number skipped
/// because `xtask/tidy/decisions.toml` holds it.
pub(crate) const GOOD_DECISIONS: &str = "\
# Decisions

The fixture log, one record per decision.

## D1. Keep a log

- Date: 2026-01-02
- Status: superseded by D2 (its wording) and D4
- Decision: Keep a decision log.
- Why: So choices are written down.
- Consequences:
  - Records follow one grammar.
- Source: the fixture.

## D2. Keep a better log

- Date: 2026-01-03
- Status: accepted (the owner's answer, \"yes (twice)\"); amended by D4 (its dates), D5 and D6
- Supersedes: D1
- Decision:
  - Keep a better log.
- Why: The first was unclear.
- Consequences: None.
- Source: D1.

## D4. Date the records

- Date: 2026-01-04
- Status: proposed
- Amends: D2 (its dates)
- Decision: Date every record.
- Why: An open amendment held the number before it.
- Consequences: None.
- Source: D2.

## D5. Name the fields

- Date: 2026-02-28
- Status: accepted; amended by D6
- Amends: D2
- Decision: Name every field.
- Why: Readers scan for them.
- Consequences: None.
- Source: D2.

## D6. Keep notes short

- Date: 2026-03-01
- Status: accepted
- Amends: D2 and D5
- Decision: Keep notes short.
- Why: They are read often.
- Consequences: None.
- Source: D2.
";

/// A playbook whose numbered sections without subsections each cite a source of one kind: a
/// research report by its anchor, a decision record, a primary source dated in its link text
/// and an autolink in a dated list item.
pub(crate) const GOOD_PLAYBOOK: &str = "\
# Playbook

How the fixture works; see [the notes](a.md) and [the reports](research/).

## How to use this

Read it.

## 1. Practices

An introduction with no citation.

### 1.1 Research first

Measured, as [the report](research/r.md#2-findings) says.

### 1.2 Decide in writing

Recorded in [D2](DECISIONS.md#d2-keep-a-better-log).

### 1.3 Read the docs

The [docs (read 2026-01-05)](https://example.com/docs) agree.

## 2. A chapter without sections

- Per <https://example.com/chapter>, read 2026-01-06.

## References

- [The report](research/r.md)
";

/// The research report the fixture playbook cites, with one heading three times.
pub(crate) const GOOD_REPORT: &str = "# Report\n\n## 2. Findings\n\nText.\n\n## Notes\n\nOne.\n\n\
     ## Notes\n\nTwo.\n\n## Notes\n\nThree.\n";

/// The fuzz workspace's manifest: one real target and one stub, as cargo-fuzz declares them.
pub(crate) const GOOD_FUZZ_CARGO: &str = "\
[package]
name = \"demo-fuzz\"

[[bin]]
name = \"demo_real\"
path = \"fuzz_targets/demo_real.rs\"
test = false

[[bin]]
name = \"demo_stub\"
path = \"fuzz_targets/demo_stub.rs\"
test = false

[dependencies]
libfuzzer-sys = \"0.4\"
demo = { path = \"../crates/demo\" }
";

/// A workflow with pinned actions and a read-only token, whose scripts print what would fail.
pub(crate) const GOOD_WORKFLOW: &str = "\
# The fixture workflow.
name: ci
on: pull_request
permissions:
  contents: read
jobs:
  test:
    runs-on: ubuntu-24.04
    steps:
      - uses: actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1 # v7.0.1
        with:
          persist-credentials: false
      - run: |
          echo \"uses: org/unpinned@main\"

          echo \"permissions: write-all\"
      - run: >-
          echo uses: org/folded@main
      - name: after the script
        run: echo done
  prune:
    runs-on: ubuntu-24.04
    permissions:
      actions: write # deletes caches
    steps:
      - uses: ./.github/actions/local
      - uses: docker://a@sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef
  call:
    uses: ./.github/workflows/reusable.yml
";

/// The names table, cut to one span and one event.
pub(crate) const GOOD_NAMES: &str = "\
//! Every span and event name Eileen emits.

names! {
    /// A user turn, its kind on the next line.
    TURN = \"turn\",
        Span, \"core\", parents: [Root], outlives: false, fields: [\"turn_id\"];
    /// A child process started.
    CHILD_SPAWNED = \"child.spawned\", Event, \"supervisor\",
        parents: [Any], outlives: false, fields: [];
}
";

/// A module that opens spans and emits a named event and a plain line; its test emits a name
/// the table does not declare.
pub(crate) const GOOD_TRACE: &str = "\
//! The demo's spans.

use eileen_trace::names;

/// Opens the demo's spans.
pub fn trace() {
    let _turn = tracing::info_span!(parent: None, names::TURN, turn_id = \"turn_1\");
    let _span = tracing::span!(tracing::Level::INFO, names::TURN);
    tracing::info!(name: names::CHILD_SPAWNED, pid = 1);
    tracing::warn!(\"a plain line, {}\", 1);
    tracing::event!(name: names::CHILD_SPAWNED, target: \"demo\", parent: None, Level::INFO);
    let _c = tracing::span!(target: \"demo\", parent: f::<u8, u16>(), Level::INFO, names::TURN);
    let _ = futures::future::ready(()).instrument(_span);
}

#[cfg(test)]
mod tests {
    #[test]
    fn made_up_names_are_fine_here() {
        let _span = tracing::info_span!(\"made.up\");
        assert_eq!(1, 1, \"one\");
    }
}
";

impl MemTree {
    /// A small repository that passes every check: a workspace of one crate, the root
    /// guidance pair and the tidy files.
    pub(crate) fn clean() -> Self {
        let mut tree = Self::default();
        tree.set(
            "Cargo.toml",
            "[workspace]\nmembers = [\"crates/*\"]\n\n[workspace.lints.rust]\nunsafe_code = \"deny\"\n\n\
             [workspace.lints.clippy]\nundocumented_unsafe_blocks = \"deny\"\n\
             multiple_unsafe_ops_per_block = \"deny\"\n",
        );
        tree.set("crates/demo/Cargo.toml", "[package]\nname = \"demo\"\n");
        tree.set("crates/demo/src/lib.rs", GOOD_CRATE_DOC);
        tree.set(
            "crates/demo/src/main.rs",
            "//! The demo binary; its guidance is the crate doc.\n\nfn main() {}\n",
        );
        tree.set(
            "crates/demo/tests/it/main.rs",
            "//! Integration tests.\n\n#[cfg(test)]\nmod fuzz_corpus;\n\n\
             #[test]\nfn it_works() {\n    \
             assert_eq!(1, 1, \"one\");\n}\n",
        );
        tree.set("AGENTS.md", "# Guide\n\nRun `cargo xtask lint-repo` before pushing.\n");
        tree.set("CLAUDE.md", "@AGENTS.md\n\n# Claude only\n");
        tree.set("docs/a.md", "Plain prose, with a comma, a colon: and a hyphen-word.\n");
        tree.set("docs/DECISIONS.md", GOOD_DECISIONS);
        tree.set("docs/PLAYBOOK.md", GOOD_PLAYBOOK);
        tree.set("fuzz/Cargo.toml", GOOD_FUZZ_CARGO);
        tree.set(".github/workflows/ci.yml", GOOD_WORKFLOW);
        tree.set("crates/eileen-trace/src/names.rs", GOOD_NAMES);
        tree.set("crates/demo/src/trace.rs", GOOD_TRACE);
        tree.set(
            "fuzz/fuzz_targets/demo_real.rs",
            "//! The demo's real target.\n\nfn main() {\n    \
             let _ = demo::fuzz_entry::demo_real(&[]);\n}\n",
        );
        tree.set(
            "fuzz/fuzz_targets/demo_stub.rs",
            "//! The demo's stub target.\n\nfn main() {\n    \
             let _ = demo::fuzz_entry::demo_stub(&[]);\n}\n",
        );
        tree.set("fuzz/corpus/demo_real/seed", "a seed");
        tree.set("fuzz/regressions/demo_real/crash", "a crash");
        tree.set(
            "crates/demo/src/fuzz_entry.rs",
            "//! Fuzz entries.\n\n/// Reads its input.\n\
             pub fn demo_real(data: &[u8]) -> usize {\n    data.len()\n}\n\n\
             /// Reads nothing yet.\npub fn demo_stub(_data: &[u8]) {}\n",
        );
        tree.set(
            "crates/demo/tests/it/fuzz_corpus.rs",
            "//! Replays the corpus.\n\n#[test]\nfn demo_real_replays() {\n    \
             assert_eq!(demo::fuzz_entry::demo_real(b\"x\"), 1, \"one byte\");\n}\n",
        );
        tree.set("docs/research/r.md", GOOD_REPORT);
        tree.set(
            "xtask/tidy/denylist.toml",
            "salt = \"00112233445566778899aabbccddeeff\"\nentries = []\n",
        );
        tree.set(
            "xtask/tidy/exempt.toml",
            "[[exempt]]\npath = \"docs/research\"\nreason = \"quotes third-party text\"\n",
        );
        tree.set("xtask/tidy/allow.toml", "module = []\n");
        tree.set(
            "xtask/tidy/decisions.toml",
            "[[held]]\nnumber = 3\nreason = \"an open amendment, the fixture's\"\n",
        );
        tree.set(
            "xtask/tidy/guidance.toml",
            "[[nested]]\ndir = \"fuzz\"\nreason = \"nightly toolchain\"\n\n\
             [[ignore]]\ndir = \"templates\"\nreason = \"copies for other projects\"\n",
        );
        tree.set(
            "xtask/tidy/disallowed-methods.toml",
            "[[exempt]]\npath = \"xtask\"\nreason = \"the development tool\"\n\n\
             [[site]]\npath = \"crates/demo/src/spawn.rs\"\nfunction = \"spawn_child\"\n\
             spawns = true\nreason = \"the demo's one spawn\"\n",
        );
        tree.set(
            "xtask/tidy/credential-boundary.toml",
            "paths = [\".vendor-cli/secret.json\"]\ncommands = [\"vendor mcp add\"]\n\
             extensions = [\"rs\", \"toml\", \"json\"]\n\n\
             [[exempt]]\npath = \"xtask/tidy\"\nreason = \"the list itself\"\n",
        );
        tree
    }

    /// Adds or replaces a file.
    pub(crate) fn set(&mut self, path: &str, text: &str) {
        self.files.insert(path.to_owned(), text.to_owned());
        self.paths = self.files.keys().cloned().collect();
    }

    /// Removes a file.
    pub(crate) fn remove(&mut self, path: &str) {
        self.files.remove(path);
        self.paths = self.files.keys().cloned().collect();
    }
}

impl Tree for MemTree {
    fn files(&self) -> &[String] {
        &self.paths
    }

    fn read(&self, path: &str) -> Result<Option<String>, TreeError> {
        Ok(self.files.get(path).cloned())
    }

    fn reader(&self, path: &str) -> Result<Box<dyn std::io::Read + '_>, TreeError> {
        let text = self.files.get(path).ok_or_else(|| TreeError(format!("missing {path}")))?;
        Ok(Box::new(text.as_bytes()))
    }
}
