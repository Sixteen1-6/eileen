//! What the core's rule makes of a line by the facts that are looked up here: the two halves of
//! "Git runs code too" and of "Settings that start programs" (BUILD.md section 2.12) held together,
//! for the repositories and the settings in a job's folders.

use eileen_contracts::jobs::{JobKind, ObservedSource, Taint};
use eileen_core::tiers::{Call, Here, claude_tool_tier};
use serde_json::json;

use super::{Computer, FORMS};
use crate::paths::tests::disk::spelled;

/// Why the user is asked about `line`, in a job that has read nothing from outside and in one that
/// has.
fn asked(computer: &Computer, line: &str) -> [String; 2] {
    let facts = computer.facts(line, &computer.cwd, &computer.disk);
    let input = json!({ "command": line });
    // What the line wipes and whether it reaches Eileen's own files is not asked here.
    let here = Here {
        home: "",
        folder: &computer.cwd,
        variables: &computer.env,
        data: &[],
        work: &[],
        program: &[],
        reads_as_judged: true,
    };
    [None, Some(ObservedSource::Web)].map(|source| {
        let taint = Taint { sources: source.into_iter().collect(), private_read: false };
        let verdict = claude_tool_tier(&Call {
            kind: JobKind::Coding,
            tool: "Bash",
            input: &input,
            paths: &facts.paths,
            repositories: &facts.git,
            free: &[],
            taint: &taint,
            here: &here,
        });
        let why = verdict.reasons.iter().map(|reason| format!("{:?}", reason.why));
        why.collect::<Vec<_>>().join(" ")
    })
}

/// Without a repository, or without one that it uses, `git diff` compares two files as `diff` does.
#[test]
fn what_git_may_compare_without_a_repository_is_asked_about() {
    let (outside, nobody) = ("Outside(Read)", "NoRepository");
    let rows = [
        ("git diff main feature -- sub '*.rs' ':!sub/*.lock' ':(exclude)b'", ""),
        // On Linux a file with the name `HEAD~1` could be the `.git` beside it. None is there.
        ("git diff HEAD~1 HEAD", ""),
        ("git diff out", ""),
        // `out` leads out of the job's folder.
        ("git diff a out", outside),
        ("git diff -- a out", outside),
        ("cd ./sub && mkdir objects refs && echo 'ref: refs/x' > HEAD && git status", nobody),
    ];
    for form in FORMS {
        let computer = Computer::new(form);
        for (line, why) in rows {
            assert_eq!(asked(&computer, line), [why, why], "{line} in {form:?}");
        }
    }
}

#[test]
fn git_in_a_submodule_is_asked_about_only_for_what_the_submodule_runs() {
    let (other, hooks, program) = ("OtherRepository", "Hooks", "NamedProgram");
    let rows = [
        // The line, and why it is asked about before and after the job has read from outside.
        ("git -C plain status", "", ""),
        ("cd ./plain && git log -p", "", ""),
        ("git -C plain commit -m x", "", ""),
        ("git -C hooked status", "", ""),
        ("git -C hooked commit -m x", "", hooks),
        ("git -C filtered status", "", program),
        ("git -C filtered commit -m x", "", program),
        // Its file names a folder in the job's repository that is a link to another one.
        ("git -C moved status", other, other),
        ("cd ./moved && git log -p", other, other),
        // One of its own, in the job's folder.
        ("git -C nested status", "", other),
        // That is the job's repository itself, which names a program too.
        ("git log", "", program),
    ];
    for form in FORMS {
        let mut computer = Computer::new(form);
        let at = |path: &str| spelled(form, path);
        for name in ["plain", "hooked", "filtered"] {
            computer.disk.git_dir(&at(&format!("~/job/.git/modules/{name}")));
        }
        for name in ["plain", "hooked", "filtered", "moved"] {
            let pointer = format!("gitdir: ../.git/modules/{name}\n");
            computer.disk.write(&at(&format!("~/job/{name}/.git")), pointer);
        }
        computer.disk.git_dir(&at("~/job/nested/.git"));
        computer.disk.add(&at("~/job/.git/modules/hooked/hooks/post-commit"));
        computer.disk.link(&at("~/job/.git/modules/moved"), &at("~/other/.git"));
        let filter = "[filter \"x\"]\n\tclean = python3 -m x\n";
        for git_dir in [".git", ".git/modules/filtered"] {
            computer.disk.write(&at(&format!("~/job/{git_dir}/config")), filter);
        }
        for (line, before, after) in rows {
            assert_eq!(asked(&computer, line), [before, after], "{line} in {form:?}");
        }
    }
}

#[test]
fn settings_that_start_programs_are_asked_about_before_they_are_written() {
    let asks = "ProgramSettings";
    let rows = [
        ("cat .vscode/tasks.json && ls .claude", ""),
        ("echo x > .vscode/tasks.json", asks),
        ("cd ./.claude && echo x >> settings.json", asks),
        ("mkdir -p sub/new/.husky", asks),
        ("echo x > ~/temp/.envrc", asks),
        // A link by the name of what it leads to, and one by its own.
        ("echo x > tasks/new.json", asks),
        ("echo x > .idea/new.xml", asks),
        // What the claude CLI keeps in its folder for a second session is a project like this one.
        ("echo x > .claude/worktrees/a/src/b", ""),
        ("echo x > src/vscode.md", ""),
        // Elsewhere the user's own settings are asked about in the same way, and nothing else.
        ("echo x > ~/other/.vscode/tasks.json", "ProgramSettings Outside(Write)"),
        ("echo x > ~/.zshrc", "ProgramSettings Outside(Write)"),
        ("echo x > ~/other/notes", "Outside(Write)"),
        ("cat ~/.zshrc", "Outside(Read)"),
    ];
    for form in FORMS {
        let mut computer = Computer::new(form);
        let at = |path: &str| spelled(form, path);
        computer.disk.link(&at("~/job/tasks"), &at("~/job/.vscode"));
        computer.disk.link(&at("~/job/.idea"), &at("~/job/sub"));
        for (line, why) in rows {
            assert_eq!(asked(&computer, line), [why, why], "{line} in {form:?}");
        }
    }
}
