//! Check 20's scan: the workflows' actions and token permissions (BUILD.md sections 4b.3 and
//! 4.6).
//!
//! Every `uses:` of a workflow, `.github/workflows/<name>.yml` or `.yaml`, and of a composite
//! action under `.github/` (`action.yml` or `action.yaml`) names a path of this repository
//! (`$/...` at the commit the workflow runs from, which zizmor asks for, or `./...` in the
//! runner's checkout), a container image by digest (`docker://<image>@sha256:<64 hex digits>`),
//! or an action or reusable workflow at a full commit SHA with its version in the comment after
//! it (`owner/repo@<40 hex digits> # v1.2.3`), the form Dependabot keeps current. A tag or a
//! branch can move under a workflow; a SHA cannot.
//!
//! Every workflow sets `permissions` at the top, and they are read-only there: `{}`, `read-all`,
//! or scopes that are each `read` or `none`. A job that must write sets its own `permissions`,
//! which replace the workflow's, and names each scope it writes; `write-all` is refused
//! everywhere. zizmor, the check's delegated half, audits the rest of each workflow.
//!
//! The workflows are written in YAML's block style, so this reads them line by line: each
//! mapping entry's key, value and trailing comment, with list markers counted as indentation.
//! The lines of a literal or folded block scalar (a `run:` script) are skipped, so a script
//! that prints `uses:` is not an entry. A flow collection (`{...}` or `[...]`) is read only as
//! the value of `permissions`; any other that holds `uses` or `permissions`, such as a step or
//! a job written in flow style, is reported, so that it cannot hide what the scan would refuse.

use super::{Check, Finding, Tree, TreeError, has_extension};

/// Where GitHub reads workflows; it ignores subfolders.
const WORKFLOWS: &str = ".github/workflows/";

/// How to pin an action.
const PIN: &str = "pin it to a full commit SHA with the version in a comment, as \
     `owner/repo@<40 hex digits> # v1.2.3` (Dependabot keeps both current)";

/// How to pin a container image.
const DIGEST: &str = "pin the image by digest, as `docker://<image>@sha256:<64 hex digits>`";

/// The text that marks a flow collection as holding a step, a job or a token's scopes.
const FLOW_KEYS: [&str; 4] = ["uses:", "uses\":", "uses':", "permissions"];

/// One mapping entry, as its line writes it.
#[derive(Debug, PartialEq, Eq)]
struct Entry<'a> {
    /// The 1-based line.
    line: usize,
    /// The key's column; list markers in front of it count.
    indent: usize,
    /// The key, unquoted.
    key: &'a str,
    /// The value without its comment, trimmed and unquoted; empty when a block follows.
    value: &'a str,
    /// The comment after the value, without its `#`, trimmed.
    comment: &'a str,
}

/// Runs check 20's scan.
pub(crate) fn check(tree: &dyn Tree, findings: &mut Vec<Finding>) -> Result<(), TreeError> {
    for path in tree.files() {
        let workflow = path.strip_prefix(WORKFLOWS).is_some_and(|name| !name.contains('/'))
            && (has_extension(path, "yml") || has_extension(path, "yaml"));
        let action = path.starts_with(".github/")
            && path
                .rsplit('/')
                .next()
                .is_some_and(|name| name == "action.yml" || name == "action.yaml");
        if !workflow && !action {
            continue;
        }
        let Some(text) = tree.read(path)? else {
            findings.push(Finding::new(
                Check::Actions,
                path,
                None,
                "is not UTF-8 text",
                "save it as UTF-8",
            ));
            continue;
        };
        let Parsed { entries, flows } = parse(&text);
        for line in flows {
            findings.push(Finding::new(
                Check::Actions,
                path,
                Some(line),
                "writes a step, a job or token scopes in flow style, which the scan cannot read",
                "write it in block style, one key per line",
            ));
        }
        for entry in entries.iter().filter(|entry| entry.key == "uses") {
            if let Some((problem, fix)) = unpinned(entry) {
                findings.push(Finding::new(Check::Actions, path, Some(entry.line), problem, fix));
            }
        }
        if workflow {
            permissions(path, &entries, findings);
        }
    }
    Ok(())
}

/// What is wrong with a `uses:` target and how to fix it, if anything.
fn unpinned(entry: &Entry<'_>) -> Option<(String, &'static str)> {
    let target = entry.value;
    if target.starts_with("./") || target.starts_with("$/") {
        return None;
    }
    if let Some(image) = target.strip_prefix("docker://") {
        let digest = image.rsplit_once("@sha256:").map(|(_, digest)| digest);
        return (!digest.is_some_and(|digest| is_hex(digest, 64)))
            .then(|| (format!("runs the image `{target}` without a full digest"), DIGEST));
    }
    let Some((action, reference)) = target.rsplit_once('@') else {
        let problem = format!("uses `{target}` with no ref, so it runs whatever is on its branch");
        return Some((problem, PIN));
    };
    if !is_hex(reference, 40) {
        let problem =
            format!("uses `{action}` at `{reference}`, not a full commit SHA, so it can move");
        return Some((problem, PIN));
    }
    let word = entry.comment.split_whitespace().next().unwrap_or_default();
    let number = word.strip_prefix('v').unwrap_or(word);
    let version = !number.is_empty()
        && number
            .split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()));
    (!version).then(|| {
        (format!("pins `{action}` with no version, as `v1.2.3`, in the comment after the SHA"), PIN)
    })
}

/// Whether `text` is exactly `digits` lowercase hex digits, as git writes an object id.
fn is_hex(text: &str, digits: usize) -> bool {
    text.len() == digits && text.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// Checks the workflow's `permissions` and each job's.
fn permissions(path: &str, entries: &[Entry<'_>], findings: &mut Vec<Finding>) {
    match entries.iter().position(|entry| entry.indent == 0 && entry.key == "permissions") {
        Some(at) => grant(path, entries, at, false, findings),
        None => findings.push(Finding::new(
            Check::Actions,
            path,
            None,
            "sets no `permissions` at the top, so its jobs get the repository's default token",
            "add `permissions:` with `contents: read` at the top level",
        )),
    }
    let Some(jobs) = entries.iter().position(|entry| entry.indent == 0 && entry.key == "jobs")
    else {
        return;
    };
    let body = children(entries, jobs);
    let Some(job_indent) = body.first().map(|entry| entry.indent) else {
        return;
    };
    for (index, job) in body.iter().enumerate() {
        if job.indent != job_indent {
            continue;
        }
        let keys = children(body, index);
        let Some(key_indent) = keys.first().map(|entry| entry.indent) else {
            continue;
        };
        if let Some(at) =
            keys.iter().position(|entry| entry.indent == key_indent && entry.key == "permissions")
        {
            grant(path, keys, at, true, findings);
        }
    }
}

/// The entries nested under `entries[at]`: those after it, up to the first one that is not
/// indented further.
fn children<'e, 'a>(entries: &'e [Entry<'a>], at: usize) -> &'e [Entry<'a>] {
    let Some(parent) = entries.get(at) else {
        return &[];
    };
    let rest = entries.get(at + 1..).unwrap_or_default();
    let end = rest.iter().position(|entry| entry.indent <= parent.indent).unwrap_or(rest.len());
    rest.get(..end).unwrap_or_default()
}

/// Checks one `permissions` entry. A job may write; the workflow, whose token every job without
/// its own `permissions` gets, may not.
fn grant(path: &str, entries: &[Entry<'_>], at: usize, job: bool, findings: &mut Vec<Finding>) {
    let Some(entry) = entries.get(at) else {
        return;
    };
    let mut report = |line: usize, problem: String, fix: &str| {
        findings.push(Finding::new(Check::Actions, path, Some(line), problem, fix));
    };
    let scopes: Vec<(usize, &str, &str)> = match entry.value {
        "" => {
            children(entries, at).iter().map(|scope| (scope.line, scope.key, scope.value)).collect()
        }
        "read-all" => return,
        "write-all" => {
            let fix = if job {
                "name each scope the job writes, as `contents: write`"
            } else {
                "use `contents: read` at the top and name write scopes in the jobs that need them"
            };
            return report(entry.line, "grants `write-all`".to_owned(), fix);
        }
        flow if flow.starts_with('{') && flow.ends_with('}') => {
            let inner = flow.trim_start_matches('{').trim_end_matches('}');
            let mut pairs = Vec::new();
            for pair in inner.split(',').map(str::trim).filter(|pair| !pair.is_empty()) {
                let Some((scope, access)) = pair.split_once(':') else {
                    return report(
                        entry.line,
                        format!("sets `permissions` to `{flow}`, not a list of scopes"),
                        "write each scope as `<scope>: <access>`",
                    );
                };
                pairs.push((entry.line, unquote(scope.trim()), unquote(access.trim())));
            }
            pairs
        }
        other => {
            return report(
                entry.line,
                format!("sets `permissions` to `{other}`, not a list of scopes"),
                "list the scopes under it, as `contents: read`",
            );
        }
    };
    if scopes.is_empty() && entry.value.is_empty() {
        return report(
            entry.line,
            "sets `permissions` with no scopes".to_owned(),
            "list the scopes, as `contents: read`, or write `permissions: {}` for none",
        );
    }
    for (line, scope, access) in scopes {
        match access {
            "read" | "none" => {}
            "write" if job => {}
            "write" => report(
                line,
                format!("grants `{scope}: write` to every job"),
                "keep the workflow's scopes `read` and name the write scope in the job that needs \
                 it, under that job's `permissions`",
            ),
            other => report(
                line,
                format!("gives `{scope}` the access `{other}`"),
                "use `read`, `none`, or `write` in a job's `permissions`",
            ),
        }
    }
}

/// What the scan reads of a file.
struct Parsed<'a> {
    /// The mapping entries in block style, in order, without the lines of block scalars or flow
    /// collections.
    entries: Vec<Entry<'a>>,
    /// The first line of each flow collection that holds `uses` or `permissions`, other than a
    /// `permissions` entry's own value.
    flows: Vec<usize>,
}

/// An open flow collection, while its lines last.
struct Flow {
    /// Where it starts.
    line: usize,
    /// Brackets opened and not yet closed.
    depth: usize,
    /// Whether it holds `uses` or `permissions`.
    flagged: bool,
}

/// Reads the entries and flow collections of a workflow or action, line by line.
fn parse(text: &str) -> Parsed<'_> {
    let mut parsed = Parsed { entries: Vec::new(), flows: Vec::new() };
    // The indent a block scalar's lines exceed, while they last.
    let mut scalar: Option<usize> = None;
    let mut flow: Option<Flow> = None;
    for (index, raw) in text.lines().enumerate() {
        let content = raw.trim_start_matches(' ');
        let mut indent = raw.len() - content.len();
        if let Some(parent) = scalar {
            if content.trim().is_empty() || indent > parent {
                continue;
            }
            scalar = None;
        }
        if let Some(open) = flow.as_mut() {
            let (code, _) = split_comment(content);
            open.flagged |= FLOW_KEYS.iter().any(|key| code.contains(key));
            open.depth = depth(open.depth, code);
            if open.depth == 0 {
                if open.flagged {
                    parsed.flows.push(open.line);
                }
                flow = None;
            }
            continue;
        }
        let mut rest = content;
        let mut dash = None;
        while let Some(after) = rest.strip_prefix('-') {
            let item = after.trim_start_matches(' ');
            if item.len() == after.len() && !after.is_empty() {
                break;
            }
            dash = Some(indent);
            indent += rest.len() - item.len();
            rest = item;
        }
        let (key, after) = key(rest).unwrap_or(("", rest));
        let (value, comment) = split_comment(after);
        if is_block_scalar(value) && (!key.is_empty() || dash.is_some()) {
            // A key's scalar lines are indented past the key; an item's past its dash.
            scalar = Some(if key.is_empty() { dash.unwrap_or(indent) } else { indent });
        }
        if value.starts_with(['{', '[']) && key != "permissions" {
            let open = Flow {
                line: index + 1,
                depth: depth(0, value),
                flagged: FLOW_KEYS.iter().any(|key| value.contains(key)),
            };
            if open.depth > 0 {
                flow = Some(open);
            } else if open.flagged {
                parsed.flows.push(open.line);
            }
            continue;
        }
        if !key.is_empty() {
            parsed.entries.push(Entry {
                line: index + 1,
                indent,
                key,
                value: unquote(value),
                comment,
            });
        }
    }
    parsed
}

/// The brackets still open after `code`, outside quotes, starting from `depth`.
fn depth(depth: usize, code: &str) -> usize {
    let mut depth = depth;
    let mut quote = None;
    for c in code.chars() {
        match (quote, c) {
            (None, '"' | '\'') => quote = Some(c),
            (Some(open), _) if c == open => quote = None,
            (None, '{' | '[') => depth += 1,
            (None, '}' | ']') => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    depth
}

/// Whether a value opens a literal or folded block scalar, after any tag or anchor.
fn is_block_scalar(value: &str) -> bool {
    let mut words = value.split_whitespace().skip_while(|word| word.starts_with(['!', '&']));
    let indicator = words.next().is_some_and(|word| {
        word.starts_with(['|', '>'])
            && word.chars().skip(1).all(|c| c.is_ascii_digit() || c == '-' || c == '+')
    });
    indicator && words.next().is_none()
}

/// A mapping key at the start of `text` and what follows its colon.
fn key(text: &str) -> Option<(&str, &str)> {
    let first = text.chars().next()?;
    let (key, rest) = if first == '"' || first == '\'' {
        let close = text.get(1..)?.find(first)? + 1;
        (text.get(1..close)?, text.get(close + 1..)?)
    } else {
        let end = text
            .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.')))
            .unwrap_or(text.len());
        (text.get(..end)?, text.get(end..)?)
    };
    let after = rest.trim_start_matches([' ', '\t']).strip_prefix(':')?;
    (!key.is_empty() && (after.is_empty() || after.starts_with([' ', '\t'])))
        .then_some((key, after))
}

/// A value and its trailing comment: a `#` after a space, outside quotes.
fn split_comment(text: &str) -> (&str, &str) {
    let mut quote = None;
    let mut previous = ' ';
    for (at, c) in text.char_indices() {
        match (quote, c) {
            (None, '"' | '\'') => quote = Some(c),
            (Some(open), _) if c == open => quote = None,
            (None, '#') if previous == ' ' || previous == '\t' => {
                let comment = text.get(at + 1..).unwrap_or_default();
                return (text.get(..at).unwrap_or_default().trim(), comment.trim());
            }
            _ => {}
        }
        previous = c;
    }
    (text.trim(), "")
}

/// `text` without one pair of matching quotes around it.
fn unquote(text: &str) -> &str {
    for quote in ['"', '\''] {
        if let Some(inner) = text.strip_prefix(quote).and_then(|rest| rest.strip_suffix(quote)) {
            return inner;
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use crate::lint_repo::mem::{GOOD_WORKFLOW, MemTree};
    use crate::lint_repo::{Check, Finding, run};

    const WORKFLOW: &str = ".github/workflows/ci.yml";

    const CHECKOUT: &str = "actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1 # v7.0.1";

    fn findings(tree: &MemTree) -> Vec<Finding> {
        run(tree).unwrap().into_iter().filter(|f| f.check == Check::Actions).collect()
    }

    /// The findings of the fixture workflow with `from` replaced by `to`, as (line, problem).
    fn edited(from: &str, to: &str) -> Vec<(Option<usize>, String)> {
        assert!(GOOD_WORKFLOW.contains(from), "the fixture has `{from}`");
        let mut tree = MemTree::clean();
        tree.set(WORKFLOW, &GOOD_WORKFLOW.replacen(from, to, 1));
        findings(&tree).into_iter().map(|f| (f.line, f.problem)).collect()
    }

    fn one(from: &str, to: &str, needle: &str) {
        let found = edited(from, to);
        assert_eq!(found.len(), 1, "`{to}`: {found:?}");
        assert!(found.iter().all(|(_, problem)| problem.contains(needle)), "`{to}`: {found:?}");
    }

    /// The fix of the one finding the edit makes.
    fn fix(from: &str, to: &str) -> String {
        let mut tree = MemTree::clean();
        tree.set(WORKFLOW, &GOOD_WORKFLOW.replacen(from, to, 1));
        let found = findings(&tree);
        assert_eq!(found.len(), 1, "`{to}`: {found:?}");
        found.into_iter().map(|f| f.fix).collect()
    }

    fn none(from: &str, to: &str) {
        assert_eq!(edited(from, to), Vec::new(), "`{to}` passes");
    }

    #[test]
    fn the_fixture_workflow_passes() {
        assert_eq!(findings(&MemTree::clean()), Vec::new(), "pinned, read-only at the top");
        let mut tree = MemTree::clean();
        tree.set(".github/workflows/other.yaml", GOOD_WORKFLOW);
        tree.set(".github/workflows/notes/ignored.yml", "on: push\n");
        tree.set(".github/dependabot.yml", "version: 2\n");
        assert_eq!(findings(&tree), Vec::new(), "a `.yaml` workflow; no workflow in a subfolder");
    }

    #[test]
    fn an_action_is_pinned_to_a_sha_with_its_version() {
        let pinned = "actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1";
        one(CHECKOUT, "actions/checkout@v7", "can move");
        one(CHECKOUT, "actions/checkout@main # v7.0.1", "can move");
        one(CHECKOUT, "actions/checkout@3d3c42e # v7.0.1", "can move");
        one(CHECKOUT, "actions/checkout", "no ref");
        one(CHECKOUT, pinned, "no version");
        one(CHECKOUT, &format!("{pinned} # the latest"), "no version");
        one(CHECKOUT, &format!("{pinned} # v7.x"), "no version");
        one(
            CHECKOUT,
            &CHECKOUT.to_uppercase().replace("ACTIONS/CHECKOUT", "actions/checkout"),
            "can move",
        );
        assert!(fix(CHECKOUT, "actions/checkout@v7").contains("full commit SHA"), "the pin");
        none(CHECKOUT, &format!("\"{pinned}\" # 7.0.1"));
        none(CHECKOUT, &format!("'{pinned}' # v7.0.1"));
        let found = edited(CHECKOUT, "actions/checkout@v7");
        let line = GOOD_WORKFLOW.lines().position(|l| l.contains(CHECKOUT)).unwrap() + 1;
        assert_eq!(found.first().and_then(|(at, _)| *at), Some(line), "on the `uses:` line");
        let image = "docker://a@sha256:";
        one(image, "docker://a:3 # ", "full digest");
        one(image, "docker://a@sha256:0123 # ", "full digest");
        assert!(fix(image, "docker://a:3 # ").contains("by digest"), "an image's own fix");
        let reusable = "uses: ./.github/workflows/reusable.yml";
        one(reusable, "uses: org/repo/.github/workflows/reusable.yml@v1", "can move");
        none(reusable, "uses: $/.github/workflows/reusable.yml");
        let mut tree = MemTree::clean();
        tree.set(
            ".github/actions/setup/action.yml",
            "name: setup\nruns:\n  using: composite\n  steps:\n    - uses: org/tool@v2\n",
        );
        let found = findings(&tree);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found.iter().map(|f| f.line).collect::<Vec<_>>(), [Some(5)], "{found:?}");
    }

    #[test]
    fn a_script_that_prints_uses_is_not_a_step() {
        // The fixture's `run: |` and `run: >-` scripts print an unpinned `uses:` and a
        // `permissions:` line; neither is an entry, and the step after them still is.
        assert!(GOOD_WORKFLOW.contains("echo \"uses: org/unpinned@main\""), "the fixture");
        one("name: after the script", "uses: org/after@v1", "can move");
        let script = "      - run: |\n";
        let scalars = [
            "      - run: |2+\n",
            "      - run: | # the script\n",
            "      - run: !!str |\n",
            "      - run: &script >\n",
        ];
        for header in scalars {
            none(script, header);
        }
        // A list item that is itself a block scalar, as `args:` lists of an action can hold.
        none(script, "      - with:\n          args:\n            - |\n");
    }

    #[test]
    fn a_key_may_have_spaces_before_its_colon() {
        one(CHECKOUT, "org/x@main", "can move");
        one(&format!("uses: {CHECKOUT}"), "uses : org/x@main", "can move");
        one("    permissions:\n", "    permissions :\n      contents: write-all\n", "`write-all`");
    }

    #[test]
    fn a_step_or_job_in_flow_style_is_reported() {
        let step = format!("      - uses: {CHECKOUT}\n");
        one(&step, "      - { uses: org/x@main }\n", "flow style");
        one(&step, "      - {\n          uses: org/x@main,\n        }\n", "flow style");
        one(
            "    steps:\n      - uses: ./",
            "    steps: [ { uses: ./x } ]\n    s:\n      - uses: ./",
            "flow style",
        );
        let job = "  call:\n    uses: ./.github/workflows/reusable.yml\n";
        one(job, "  call: { runs-on: x, permissions: write-all }\n", "flow style");
        none(job, "  call:\n    runs-on: [self-hosted, linux]\n    if: ${{ always() }}\n");
    }

    #[test]
    fn the_workflow_token_is_read_only() {
        let top = "permissions:\n  contents: read\n";
        one(top, "", "no `permissions`");
        one(top, "permissions:\n  contents: write\n", "every job");
        one(top, "permissions:\n  contents: read\n  issues: write\n", "every job");
        one(top, "permissions: write-all\n", "write-all");
        one(top, "permissions: { contents: write }\n", "every job");
        one(top, "permissions:\n  contents: admin\n", "`admin`");
        one(top, "permissions: contents\n", "not a list of scopes");
        one(top, "permissions:\n", "no scopes");
        none(top, "permissions: {}\n");
        none(top, "permissions: read-all\n");
        none(top, "permissions: { contents: read, pull-requests: none }\n");
        none(top, "permissions:\n  contents: read # the code\n  id-token: none\n");
        none(top, "\"permissions\":\n  'contents': \"read\"\n");
        // Only the top level and a job's own keys hold the token's scopes.
        let with = "        with:\n          persist-credentials: false\n";
        none(with, &format!("{with}          permissions: write-all\n"));
    }

    #[test]
    fn a_job_names_each_scope_it_writes() {
        let job = "      actions: write # deletes caches\n";
        none(job, "      actions: write\n      issues: write\n");
        none(job, "      actions: read\n");
        let block = format!("    permissions:\n{job}");
        one(&block, "    permissions: write-all\n", "write-all");
        one(job, "      actions: everything\n", "`everything`");
        one(&block, "    permissions: { actions: write, x }\n", "not a list");
        // A job that calls a reusable workflow names what the called jobs may write.
        let call = "  call:\n    uses: ./.github/workflows/reusable.yml\n";
        none(call, &format!("{call}    permissions:\n      contents: write\n"));
        one(call, &format!("{call}    permissions: write-all\n"), "write-all");
    }
}
