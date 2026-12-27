//! The rule, case by case, on a small computer that places paths as the runtime does: the job's
//! folder is `/job`, a git repository, with `/job/nested`, a repository of its own, and three links:
//! `/job/keys` to `~/.ssh`, `/job/data` to `/other/data` and `/job/hooks` to its own `.git/hooks`.
//! A path with a `%` in it cannot be placed, nor one whose `..` a shell and the disk may follow to
//! two folders.

mod known;
mod limits;
mod lines;
mod words;

use std::collections::BTreeMap;

use eileen_contracts::core_io::{GitFact, PathAccess, PathClass, PathFact};
use eileen_contracts::ids::Personal;
use eileen_contracts::jobs::{JobKind, ObservedSource, Taint, Tier};
use serde_json::{Value, json};

use super::{
    Call, Decision, Here, MAX_ABOUT, Takes, Verdict, Why, Yes, claude_tool_tier, decide,
    kind_tools, takes,
};
use crate::shell::{self, Access, Unclear, Word};

const HOME: &str = "/home/u";

/// What stands where, the first that fits.
const PLACES: &[(&str, PathClass)] = &[
    ("/home/u/.ssh", PathClass::Credential),
    ("/home/u/.netrc", PathClass::Credential),
    // Under what name a vendor keeps its sign-in is for the runtime to know.
    ("/home/u/.claude/sign-in", PathClass::Credential),
    ("/home/u/.codex/sign-in", PathClass::Credential),
    ("/home/u/.mozilla", PathClass::BrowserProfile),
    ("/job/.claude/settings.json", PathClass::ProgramSettings),
    ("/job/.vscode", PathClass::ProgramSettings),
    ("/job", PathClass::JobFolder),
    ("/tmp/job", PathClass::JobTemp),
    ("/home/u/.eileen/run/7/plugin", PathClass::SkillSnapshot),
    ("/home/u/.eileen", PathClass::EileenData),
    ("/home/u/.cargo", PathClass::Toolchain),
    ("/", PathClass::Elsewhere),
];

const LINKS: &[(&str, &str)] = &[
    ("/job/keys", "/home/u/.ssh"),
    ("/job/:!keys", "/home/u/.ssh"),
    ("/job/data", "/other/data"),
    ("/job/hooks", "/job/.git/hooks"),
];

/// What git may run of the job's repository: its hooks, programs its settings name, or both.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Runs {
    Nothing,
    Hooks,
    Programs,
    Both,
}

/// What the job has read, what its repository runs, and whether its claude CLI may be one that reads
/// some lines itself.
#[derive(Clone, Copy)]
struct Job {
    kind: JobKind,
    tainted: bool,
    private: bool,
    runs: Runs,
    old_cli: bool,
}

const CLEAN: Job =
    Job { kind: JobKind::Coding, tainted: false, private: false, runs: Runs::Both, old_cli: false };
const OLD_CLI: Job = Job { old_cli: true, ..CLEAN };
const TAINTED: Job = Job { tainted: true, runs: Runs::Nothing, ..CLEAN };
const TAINTED_HOOKS: Job = Job { runs: Runs::Hooks, ..TAINTED };
const TAINTED_PROGRAMS: Job = Job { runs: Runs::Programs, ..TAINTED };
const BOTH: Job = Job { private: true, ..TAINTED_HOOKS };

/// Where the full path `path` leads on the disk, each link followed before the next part.
fn on_the_disk(path: &str) -> String {
    let step = |at: String, part: &str| {
        let at = at + "/" + part;
        let link = LINKS.iter().find(|(link, _)| *link == at);
        link.map_or(at, |(_, to)| (*to).to_owned())
    };
    path.split('/').filter(|part| !part.is_empty()).fold(String::new(), step)
}

/// Where the one way that `words` make leads from the job's folder, those of `cd` and `git -C` and
/// then a path. `%` when a `..` in it goes up to one folder by the text and to another on the disk.
fn leads<'a>(words: impl IntoIterator<Item = &'a Word>) -> String {
    let above = |path: &str| path.rsplit_once('/').map_or("", |(above, _)| above).to_owned();
    let mut at = "/job".to_owned();
    for word in words {
        if word.home {
            at = HOME.to_owned();
        } else if word.text.starts_with('/') {
            at.clear();
        }
        for part in word.text.split('/').filter(|part| !matches!(*part, "" | ".")) {
            if part != ".." {
                at = at + "/" + part;
            } else if on_the_disk(&above(&at)) == above(&on_the_disk(&at)) {
                at = above(&at);
            } else {
                return "%".to_owned();
            }
        }
    }
    let there = on_the_disk(&at);
    if there.is_empty() { "/".to_owned() } else { there }
}

/// The fact that the runtime gives about the full path `path`. Of the names that it knows
/// elsewhere, those are here that begin with a dot.
fn placed(arg: &str, path: &str, access: PathAccess) -> PathFact {
    let below = |place: &str| place == "/" || path.strip_prefix(place).is_some_and(at_a_part);
    let git_component = path.split('/').any(|part| part == ".git");
    let hidden = path.split('/').any(|part| part.starts_with('.'));
    let place = PLACES.iter().find(|(place, _)| below(place)).expect("the last holds every path");
    let class = if path.contains('%') {
        PathClass::Unknown
    } else if place.1 == PathClass::JobFolder && git_component {
        PathClass::GitInternals
    } else {
        place.1
    };
    PathFact {
        arg: arg.to_owned(),
        class,
        access,
        canonical: Personal::new(path.to_owned()),
        runs_code: false,
        opens_web: false,
        git_component,
        program_settings: class == PathClass::ProgramSettings
            || class == PathClass::Elsewhere && hidden && !git_component,
    }
}

fn at_a_part(rest: &str) -> bool {
    rest.is_empty() || rest.starts_with('/')
}

/// The repository of `git`, found from `folder`, when there is one.
fn repository(job: Job, git: &shell::GitFolder, folder: &str) -> Option<GitFact> {
    let roots = ["/job/nested", "/job", "/jobs", "/other"];
    let root = roots.iter().find(|root| folder.strip_prefix(*root).is_some_and(at_a_part))?;
    Some(GitFact {
        command: git.command,
        folder: git.number,
        git_dir: Personal::new(format!("{root}/.git")),
        job_repo: *root == "/job",
        has_hooks: matches!(job.runs, Runs::Hooks | Runs::Both),
        names_programs: matches!(job.runs, Runs::Programs | Runs::Both),
    })
}

/// What a call of `tool` with `input` is, in `job`, with `paths` and `repositories` found.
fn judge(
    job: Job,
    tool: &str,
    input: &Value,
    paths: &[PathFact],
    repositories: &[GitFact],
) -> Verdict {
    let sources = job.tainted.then_some(ObservedSource::Web).into_iter().collect();
    let taint = Taint { sources, private_read: job.private };
    let free = ["ask_user"];
    let variables = [("MINE", HOME), ("OUT", "/job/out")];
    let variables = BTreeMap::from(variables.map(|(name, value)| (name.into(), value.into())));
    let [data, work, program] =
        ["/home/u/.eileen", "/home/u/.eileen/run", "/opt/eileen"].map(|path| [path.to_owned()]);
    let here = Here {
        home: HOME,
        folder: "/job",
        variables: &variables,
        data: &data,
        work: &work,
        program: &program,
        reads_as_judged: !job.old_cli,
    };
    claude_tool_tier(&Call {
        kind: job.kind,
        tool,
        input,
        paths,
        repositories,
        free: &free,
        taint: &taint,
        here: &here,
    })
}

/// A shell line, with every fact the runtime would add.
fn line(job: Job, text: &str) -> Verdict {
    let read = shell::bash_as_meant(text).ok().map(|(line, _)| line);
    let marks = read.iter().flat_map(shell::Line::marks);
    // The runtime cannot say `Either`; the rule goes by the mark.
    let paths: Vec<_> = marks
        .map(|mark| {
            placed(&mark.name, &leads(mark.folder.iter().chain([&mark.path])), PathAccess::Read)
        })
        .collect();
    let folders = read.iter().flat_map(shell::Line::git_folders);
    let repositories: Vec<_> =
        folders.filter_map(|git| repository(job, &git, &leads(&git.folder))).collect();
    judge(job, "Bash", &json!({ "command": text }), &paths, &repositories)
}

/// A call of a file tool, with the fact about its path argument.
fn file(job: Job, tool: &str, input: &Value) -> Verdict {
    let arg = if matches!(tool, "Grep" | "Glob") { "path" } else { "file_path" };
    let text = input.get(arg).and_then(Value::as_str).unwrap_or(".").to_owned();
    let home = text.strip_prefix('~').map(str::to_owned);
    let word = Word { home: home.is_some(), text: home.unwrap_or(text) };
    let access =
        if matches!(tool, "Edit" | "Write") { PathAccess::Write } else { PathAccess::Read };
    judge(job, tool, input, &[placed(arg, &leads([&word]), access)], &[])
}

/// A verdict as the tables write it: the tier, `!` when only a yes by hand counts, `*` when it
/// reads something private, and the reasons, each named once.
fn show(verdict: &Verdict) -> String {
    let mark = |yes, mark| if yes { mark } else { "" };
    let (hand, private) = (mark(verdict.by_hand, "!"), mark(verdict.private_read, "*"));
    let mut shown = vec![format!("{}{hand}{private}", verdict.tier.level())];
    shown.extend(verdict.reasons.iter().map(|reason| format!("{:?}", reason.why)));
    shown.dedup();
    shown.join(" ")
}

/// What the reasons of a verdict are about.
fn about(verdict: &Verdict) -> Vec<&str> {
    verdict.reasons.iter().map(|reason| reason.about.get().get().as_str()).collect()
}

/// Expects each shell line to be what stands beside it, and says all that are not at once.
fn lines(job: Job, cases: &[(&str, &str)]) {
    let wrong = |(text, expected): &(&str, &str)| {
        let is = show(&line(job, text));
        (is != *expected).then(|| format!("{text:?} is {is:?}, not {expected:?}"))
    };
    let wrong: Vec<_> = cases.iter().filter_map(wrong).collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Expects each line to be asked, by hand or not, or refused: nothing that passes.
fn none_passes(job: Job, texts: &[&str]) {
    let passes = |text: &&&str| line(job, text).tier < Tier::Consequential;
    let passing: Vec<_> = texts.iter().filter(passes).collect();
    assert!(passing.is_empty(), "these pass: {passing:#?}");
}

#[test]
fn a_file_tool_is_what_its_path_is() {
    let cases = [
        // The path, and what reading and writing it is.
        ("a.rs", "0", "1"),
        ("/job/sub/new.rs", "0", "1"),
        ("/tmp/job/x", "0", "1"),
        // An address in a repository's settings may hold a token.
        ("/job/.git/hooks/pre-commit", "0*", "2! GitInternals"),
        (".git/config", "0*", "2! GitInternals"),
        ("nested/.git/config", "0*", "2! GitInternals"),
        ("hooks/pre-commit", "0*", "2! GitInternals"),
        // The claude CLI keeps working trees of its own there.
        (".claude/worktrees/a/.git/config", "0*", "2! GitInternals"),
        // From these a program starts by itself later.
        ("/job/.claude/settings.json", "0", "2! ProgramSettings"),
        (".vscode/tasks.json", "0", "2! ProgramSettings"),
        ("~/.eileen/run/7/plugin/skills/x.md", "0", "3 Snapshot"),
        ("~/.cargo/registry/src/x.rs", "0*", "2 Toolchain"),
        ("~/.eileen/run/bus.json", "3* EileenData", "3 EileenData"),
        ("~/.eileen/run/8/plugin/x.md", "3* EileenData", "3 EileenData"),
        ("~/.ssh/id_rsa", "3* Credential", "3 Credential"),
        ("keys/id_rsa", "3* Credential", "3 Credential"),
        ("~/.mozilla/logins.json", "3* BrowserProfile", "3 BrowserProfile"),
        ("/other/x", "2* Outside(Read)", "2 Outside(Write)"),
        ("data/x", "2* Outside(Read)", "2 Outside(Write)"),
        ("/other/.git/config", "2* Outside(Read)", "2! GitInternals Outside(Write)"),
        // The user's own settings, from which a program starts by itself later too.
        ("~/.zshrc", "2* Outside(Read)", "2! ProgramSettings Outside(Write)"),
        ("%NOPE%/x", "2!* Unplaced", "2! Unplaced"),
        // The vendors' own folders and sign-ins (D77).
        (
            "~/.claude/settings.json",
            "2* Outside(Read)",
            "3! VendorFolder ProgramSettings Outside(Write)",
        ),
        (
            "~/.CODEX/AGENTS.md",
            "2* Outside(Read)",
            "3! VendorFolder ProgramSettings Outside(Write)",
        ),
        ("~/.grok/x", "2* Outside(Read)", "3! VendorFolder ProgramSettings Outside(Write)"),
        ("~/.claude/sign-in", "3* VendorSignIn", "3 VendorSignIn VendorFolder"),
        ("~/.codex/sign-in", "3* VendorSignIn", "3 VendorSignIn VendorFolder"),
        (
            "~/.claude.json",
            "3* VendorSignIn Outside(Read)",
            "3! VendorSignIn ProgramSettings Outside(Write)",
        ),
        (
            "~/.Claude.json.backup",
            "3* VendorSignIn Outside(Read)",
            "3! VendorSignIn ProgramSettings Outside(Write)",
        ),
        ("~/.claude.jso\u{306f}", "2* Outside(Read)", "2! ProgramSettings Outside(Write)"),
    ];
    for (path, reads, writes) in cases {
        let input = json!({ "file_path": path });
        assert_eq!(show(&file(CLEAN, "Read", &input)), reads, "Read {path}");
        let content = json!({ "file_path": path, "content": "x" });
        assert_eq!(show(&file(CLEAN, "Write", &content)), writes, "Write {path}");
        // An edit reads as well, as its answer shows the lines around it.
        let edit = json!({ "file_path": path, "old_string": "a", "new_string": "b" });
        let private = file(CLEAN, "Read", &input).private_read;
        let edited = file(CLEAN, "Edit", &edit);
        assert_eq!(show(&Verdict { private_read: false, ..edited.clone() }), writes, "Edit {path}");
        assert_eq!(edited.private_read, private, "Edit {path}");
        for tool in ["Grep", "Glob"] {
            let search = json!({ "pattern": "x", "path": path });
            assert_eq!(show(&file(CLEAN, tool, &search)), reads, "{tool} {path}");
        }
    }
}

#[test]
fn a_pattern_that_may_lead_out_of_its_folder_is_asked_by_hand() {
    for pattern in ["**/*.rs", "src/{a,b}/*.ts", "a..b/*", "x~y", "(a|b)/c", "C", "..."] {
        for (tool, field) in [("Glob", "pattern"), ("Grep", "glob")] {
            let input = json!({ field: pattern });
            assert_eq!(show(&file(CLEAN, tool, &input)), "0", "{tool} {pattern}");
        }
    }
    let out = [
        "/etc/*",
        "../*",
        "a/../../*",
        "{..,a}/x",
        "{a,../b}/x",
        "@(..|a)/x",
        "~/x",
        "~u/x",
        "C:/x",
        "c:x",
        "a\\b",
        "\\x",
    ];
    for pattern in out {
        for (tool, field) in [("Glob", "pattern"), ("Grep", "glob")] {
            let verdict = file(CLEAN, tool, &json!({ field: pattern }));
            assert_eq!(show(&verdict), "2!* Unplaced", "{tool} {pattern}");
            assert_eq!(about(&verdict), [pattern]);
        }
    }
    // What `Grep` looks for is text.
    assert_eq!(show(&file(CLEAN, "Grep", &json!({ "pattern": "../x" }))), "0");
}

#[test]
fn a_path_without_a_fact_is_asked_by_hand() {
    for (tool, arg) in [
        ("Read", "file_path"),
        ("Edit", "file_path"),
        ("Write", "file_path"),
        ("Grep", "path"),
        ("Glob", "path"),
    ] {
        let verdict = judge(CLEAN, tool, &json!({}), &[], &[]);
        let expected = if tool == "Write" { "2! Unplaced" } else { "2!* Unplaced" };
        assert_eq!((show(&verdict).as_str(), about(&verdict)), (expected, vec![arg]));
        // One about something else does not stand in for it, and every one counts.
        let other = placed("other", "/home/u/.ssh/x", PathAccess::Read);
        let verdict = judge(CLEAN, tool, &json!({}), &[other], &[]);
        assert!(verdict.reasons.iter().any(|reason| reason.why == Why::Unplaced), "{tool}");
        assert_eq!(verdict.tier, Tier::Blocked, "{tool}");
    }
    // The strictest of several facts about one path decides.
    let input = json!({ "file_path": "x" });
    let two = [
        placed("file_path", "/job/x", PathAccess::Read),
        placed("file_path", "/home/u/.ssh/x", PathAccess::Read),
    ];
    assert_eq!(show(&judge(CLEAN, "Read", &input, &two, &[])), "3* Credential");
    // The tool says how its path is used, whatever the fact says.
    let read = [placed("file_path", "/other/x", PathAccess::Read)];
    assert_eq!(show(&judge(CLEAN, "Write", &input, &read, &[])), "2 Outside(Write)");
    assert_eq!(show(&judge(CLEAN, "Edit", &input, &read, &[])), "2* Outside(Write)");
}

#[test]
fn a_field_that_is_not_known_is_asked_by_hand() {
    let known = [
        (
            "Read",
            json!({ "file_path": "a", "offset": 1, "limit": 2, "pages": "1", "allow_large": true }),
        ),
        (
            "Edit",
            json!({ "file_path": "a", "old_string": "a", "new_string": "b", "replace_all": true }),
        ),
        ("Glob", json!({ "pattern": "a", "path": "b" })),
        (
            "Grep",
            json!({
                "pattern": "a", "path": "b", "glob": "c", "type": "rust", "output_mode": "content",
                "-i": true, "-n": true, "multiline": true, "-A": 1, "-B": 1, "-C": 1,
                "context": 1, "head_limit": 1, "offset": 1
            }),
        ),
    ];
    for (tool, input) in known {
        let tier = file(CLEAN, tool, &input).tier;
        assert!(tier <= Tier::Reversible, "{tool}");
        for (field, value) in input.as_object().expect("an object") {
            let mut other = input.clone();
            other[field] = if value.is_string() { json!(1) } else { json!("1") };
            let verdict = file(CLEAN, tool, &other);
            assert_eq!(show(&verdict), "2!* Field", "{tool} {field}");
            assert_eq!(about(&verdict), [field.as_str()]);
        }
    }
    let list = judge(CLEAN, "WebSearch", &json!(["query"]), &[], &[]);
    assert_eq!(show(&list), "2!* Field");
    let bash = |input: Value| {
        let verdict = line(CLEAN, "ls");
        assert_eq!(verdict.tier, Tier::Observe);
        let facts = [placed("command#0", "/job", PathAccess::Read)];
        show(&judge(CLEAN, "Bash", &input, &facts, &[]))
    };
    let all = json!({
        "command": "ls", "description": "x", "timeout": 1, "run_in_background": false,
        "dangerouslyDisableSandbox": false
    });
    assert_eq!(bash(all), "0");
    for (input, expected) in [
        (json!({ "command": "ls", "dangerouslyDisableSandbox": true }), "2! SandboxOff"),
        // While it runs, later calls change where its paths lead and what a build runs.
        (json!({ "command": "ls", "run_in_background": true }), "2!* Unclear(Background)"),
        (json!({ "command": "ls", "extra": { "command": "ls" } }), "2!* Field"),
        (json!({ "command": "ls", "timeout": "1" }), "2!* Field"),
        (json!({ "command": "ls", "description": null }), "2!* Field"),
        (json!({ "command": "ls", "": null }), "2!* Field"),
        (json!({ "command": ["ls"] }), "2!* Field"),
        (json!({}), "2!* Field"),
        (json!("ls"), "2!* Field"),
    ] {
        assert_eq!(bash(input.clone()), expected, "{input}");
    }
}

#[test]
fn a_tool_is_one_of_its_kinds() {
    let kinds = [
        JobKind::Coding,
        JobKind::ComputerUse,
        JobKind::General,
        JobKind::Research,
        JobKind::DeepAnswer,
        JobKind::Librarian,
        JobKind::Replay,
        JobKind::ContinueSession,
        JobKind::AppTask,
        JobKind::Act,
        JobKind::MlProject,
    ];
    let tools = ["Read", "Grep", "Glob", "Edit", "Write", "Bash", "PowerShell", "WebSearch"];
    for kind in kinds {
        let is = |tool: &str| judge(Job { kind, ..CLEAN }, tool, &json!({}), &[], &[]).reasons;
        let missing = |tool: &str| is(tool).iter().any(|reason| reason.why == Why::NotItsTool);
        for tool in tools.into_iter().chain(["WebFetch"]) {
            assert_eq!(missing(tool), !kind_tools(kind).contains(&tool), "{kind:?} {tool}");
        }
        // Every tool of a kind has a rule.
        assert!(!kind_tools(kind).iter().any(|tool| missing(tool)), "{kind:?}");
        for tool in ["NotebookEdit", "TodoWrite", "KillShell", "bash", "", "mcp_x"] {
            assert!(missing(tool), "{kind:?} {tool}");
        }
        for tool in ["Task", "Agent"] {
            let whys: Vec<_> = is(tool).iter().map(|reason| reason.why).collect();
            assert_eq!(whys, [Why::Subagent, Why::NotItsTool], "{kind:?} {tool}");
        }
    }
    let research = Job { kind: JobKind::Research, ..CLEAN };
    assert_eq!(show(&line(research, "ls")), "3 NotItsTool");
    // Whatever else it is still shows.
    assert_eq!(show(&line(research, "cat ~/.ssh/id_rsa")), "3* Credential NotItsTool");
}

#[test]
fn the_web_is_asked_once_a_job_could_give_something_away() {
    let input = json!({ "url": "https://example.com", "prompt": "x" });
    let search = json!({ "query": "x", "mode": "standard", "allowed_domains": ["example.com"] });
    for (tool, input) in [("WebFetch", &input), ("WebSearch", &search)] {
        let private = Job { private: true, ..CLEAN };
        for (job, expected) in
            [(CLEAN, "0"), (TAINTED, "0"), (private, "0"), (BOTH, "2 WebAfterPrivate")]
        {
            assert_eq!(show(&judge(job, tool, input, &[], &[])), expected, "{tool}");
        }
    }
}

#[test]
fn a_tool_of_a_server_is_asked_unless_it_is_ours_and_free() {
    for (tool, expected) in [
        ("mcp__eileen__ask_user", "0"),
        ("mcp__eileen__apps_open_path", "2 EileenTool"),
        ("mcp__eileen__", "2 EileenTool"),
        ("mcp__other__ask_user", "2* OtherServer"),
        ("mcp__eileen_x__ask_user", "2* OtherServer"),
        ("PowerShell", "2!* PowerShell"),
    ] {
        assert_eq!(show(&judge(BOTH, tool, &json!({ "x": 1 }), &[], &[])), expected, "{tool}");
    }
    // The path of one is judged like any other.
    let path = [placed("path", "/home/u/.ssh/x", PathAccess::Open)];
    let verdict = judge(CLEAN, "mcp__eileen__apps_open_path", &json!({}), &path, &[]);
    assert_eq!(show(&verdict), "3* Credential EileenTool");
    assert_eq!(about(&verdict), ["/home/u/.ssh/x", "apps_open_path"]);
}

/// Every reason, in the order in which a table would keep them refused.
const REASONS: &[Why] = &[
    Why::EileenData,
    Why::VendorSignIn,
    Why::Credential,
    Why::BrowserProfile,
    Why::Snapshot,
    Why::VendorFolder,
    Why::SecuritySetting,
    Why::OtherRights,
    Why::Subagent,
    Why::NotItsTool,
    Why::Unclear(Unclear::NoCommand),
    Why::OldCli,
    Why::PowerShell,
    Why::Field,
    Why::SandboxOff,
    Why::Unplaced,
    Why::GitInternals,
    Why::ProgramSettings,
    Why::GitSetting,
    Why::NoRepository,
    Why::Checkout,
    Why::GitGrep,
    Why::StashPop,
    Why::MayWrite,
    Why::RunsOthers,
    Why::UnknownAmongOthers,
    Why::Outside(Access::Read),
    Why::Toolchain,
    Why::Hooks,
    Why::NamedProgram,
    Why::OtherRepository,
    Why::RunsProject,
    Why::Network,
    Why::WebAfterPrivate,
    Why::UnknownCommand,
    Why::EileenTool,
    Why::OtherServer,
];

#[test]
fn the_reason_to_refuse_longest_stands_first() {
    assert!(REASONS.is_sorted(), "the order of the enum");
    let strict = |why: &Why| {
        let (tier, by_hand) = why.level();
        (std::cmp::Reverse(tier), !by_hand)
    };
    assert!(REASONS.is_sorted_by_key(strict), "stricter ones first");
    assert!(REASONS.iter().all(|why| why.level().0 >= Tier::Consequential));

    // Each once, though two of the words lead to the same key.
    let all = "csrutil status; sudo x > ~/.claude.json; cat ~/.ssh/a keys/a ~/.eileen/x";
    let strictest = "3!* EileenData VendorSignIn Credential SecuritySetting OtherRights";
    assert_eq!(show(&line(CLEAN, all)), format!("{strictest} ProgramSettings Outside(Write)"));
}

#[test]
fn what_a_call_takes_and_what_follows_is_one_table() {
    let any = line(CLEAN, "rm x");
    let by_hand = line(CLEAN, "ls && make");
    let refused = line(CLEAN, "cat ~/.ssh/id_rsa");
    let wipe = line(CLEAN, "rm -rf ~");
    let refused_wipe = line(CLEAN, "sudo rm -rf ~");
    let ours = file(CLEAN, "Write", &json!({ "file_path": "~/.eileen/config" }));
    let ours_and_wipe = line(CLEAN, "rm -rf ~; cat ~/.eileen/config");
    let fingers = line(CLEAN, "bioutil -p");
    let refused_fingers = line(CLEAN, "sudo bioutil -s -d 501");
    let ask = Decision::Ask;
    for (verdict, needs, without, covered) in [
        (line(CLEAN, "ls"), Takes::Nothing, Decision::Run, Decision::Run),
        (line(CLEAN, "touch x > y"), Takes::Yes(Yes::Any), ask(Yes::Any), Decision::Run),
        (any, Takes::Yes(Yes::Any), ask(Yes::Any), Decision::Run),
        (by_hand, Takes::Yes(Yes::ByHand), ask(Yes::ByHand), Decision::Run),
        (wipe, Takes::Yes(Yes::Finger), ask(Yes::Finger), ask(Yes::Finger)),
        (refused, Takes::Mode { finger: false }, Decision::Refuse, Decision::Run),
        (refused_wipe, Takes::Mode { finger: true }, Decision::Refuse, ask(Yes::Finger)),
        (fingers, Takes::Yes(Yes::Finger), ask(Yes::Finger), ask(Yes::Finger)),
        (refused_fingers, Takes::Mode { finger: true }, Decision::Refuse, ask(Yes::Finger)),
        (ours, Takes::Never, Decision::Refuse, Decision::Refuse),
        (ours_and_wipe, Takes::Never, Decision::Refuse, Decision::Refuse),
    ] {
        assert_eq!(takes(&verdict), needs, "{verdict:?}");
        assert_eq!((decide(needs, false), decide(needs, true)), (without, covered), "{needs:?}");
    }
    // What is easy to undo takes nothing either.
    let change = file(CLEAN, "Write", &json!({ "file_path": "x", "content": "x" }));
    assert_eq!((change.tier, takes(&change)), (Tier::Reversible, Takes::Nothing));
}

#[test]
fn a_reason_repeats_only_the_start_of_what_it_is_about() {
    let long = "x".repeat(MAX_ABOUT + 50);
    let verdict = line(CLEAN, &format!("rm {long}"));
    assert_eq!(show(&verdict), "2* UnknownCommand");
    assert_eq!(about(&verdict)[0].chars().count(), MAX_ABOUT);
    // It says nothing in a log.
    assert!(!format!("{verdict:?}").contains("xxx"));
}
