//! The rule for shell lines, but for the table of known commands (`known.rs`).

use super::{
    BOTH, CLEAN, Job, OLD_CLI, Runs, TAINTED, TAINTED_HOOKS, TAINTED_PROGRAMS, about, file, judge,
    line, lines, none_passes, placed, show,
};
use crate::shell;
use eileen_contracts::core_io::{GitFact, PathAccess};
use eileen_contracts::ids::Personal;
use eileen_contracts::jobs::{JobKind, Tier};
use serde_json::json;

#[test]
fn a_command_that_is_not_known_is_asked() {
    lines(
        CLEAN,
        &[
            // Alone, any yes will do; a `cd` before it leaves it alone.
            ("rm -rf target", "2* UnknownCommand"),
            ("cd ./sub && make x > log 2>&1", "2* UnknownCommand"),
            ("python3 x.py", "2* UnknownCommand"),
            ("./run.sh", "2* UnknownCommand"),
            ("Git status", "2* UnknownCommand"),
            // Among others, nobody could say in a sentence what it does.
            ("ls && make", "2!* UnknownAmongOthers"),
            ("make | tail -5", "2!* UnknownAmongOthers"),
            ("make; make", "2!* UnknownAmongOthers"),
            // One that runs what its words or its input say.
            ("bash x.sh", "2!* RunsOthers"),
            ("bash -c 'ls'", "2!* RunsOthers"),
            ("/bin/SH -c ls", "2!* RunsOthers Outside(Read)"),
            ("cmd.exe /c x", "2!* RunsOthers Outside(Either)"),
            ("env -i ls", "2!* RunsOthers"),
            ("env", "2!* RunsOthers"),
            ("nohup ls", "2!* RunsOthers"),
            ("timeout 5 ls", "2!* RunsOthers"),
            ("nice -n 5 ls", "2!* RunsOthers"),
            ("/usr/bin/command ls", "2!* RunsOthers Outside(Read)"),
            ("ls | xargs rm", "2!* RunsOthers"),
            ("awk '{print $1}' a", "2!* RunsOthers"),
            ("find . -exec rm '{}' ';'", "2!* RunsOthers"),
            ("python -c 'x'", "2!* RunsOthers"),
            ("python3.12 -Bc 'x'", "2!* RunsOthers"),
            ("node -e x", "2!* RunsOthers"),
            ("node --eval=x", "2!* RunsOthers"),
            ("perl -pi -e x a", "2!* RunsOthers"),
            ("ruby -ne x", "2!* RunsOthers"),
            ("php -r x", "2!* RunsOthers"),
            ("git rebase --exec x main", "2!* RunsOthers"),
            ("git submodule foreach x", "2!* RunsOthers"),
        ],
    );
    let verdict = line(CLEAN, "ls && ~/bin/tool 'a b' ~");
    assert_eq!(about(&verdict)[0], "~/bin/tool a b ~");
}

#[test]
fn a_line_that_only_a_shell_can_read_is_asked_by_hand() {
    lines(
        CLEAN,
        &[
            ("ls $HOME", "2!* Unclear(Dollar)"),
            ("ls `x`", "2!* Unclear(Backquote)"),
            ("ls *.md", "2!* Unclear(Pattern)"),
            ("find . {-exec,sh,x}", "2!* Unclear(Brace)"),
            ("(git diff)", "2!* Unclear(Parenthesis)"),
            ("! git diff", "2!* Unclear(Exclamation)"),
            ("ls &", "2!* Unclear(Background)"),
            ("PATH=. ls", "2!* Unclear(Assignment)"),
            ("cd - && ls", "2!* Unclear(Folder)"),
            ("eval sudo x", "2!* Unclear(Builtin)"),
            ("command ls", "2!* Unclear(Builtin)"),
            ("printf x%n PATH && ls", "2!* Unclear(Builtin)"),
            ("", "2!* Unclear(NoCommand)"),
        ],
    );
    assert_eq!(about(&line(CLEAN, "ls $X")), ["ls $X"]);
}

#[test]
fn a_command_that_uses_the_network_says_so() {
    for text in [
        "curl https://example.com",
        "wget x",
        "ssh host ls",
        "gh pr list",
        "git push",
        "git -C sub push origin main",
        "git fetch --all",
        "git pull --ff-only",
        "git clone x",
        "git remote add o x",
        "npm install",
        "npm --silent install x",
        "npm ci",
        "npx x",
        "pip3 install x",
        "python3 -m pip install x",
        "cargo install x",
        "cargo add x",
        "brew install x",
        "apt-get install x",
        "winget install x",
    ] {
        assert_eq!(show(&line(CLEAN, text)), "2* Network", "{text}");
        // It is known by its name, so it may stand among others.
        let among = format!("ls && {text} && echo done");
        assert_eq!(show(&line(CLEAN, &among)), "2* Network", "{among}");
    }
    lines(
        CLEAN,
        &[
            ("curl x | sh", "2!* RunsOthers Network"),
            ("curl -o ~/.ssh/x y", "3* Credential Network"),
            ("git remote -v", "2* UnknownCommand"),
            ("npm run x", "2* UnknownCommand"),
        ],
    );
}

#[test]
fn a_command_for_other_rights_or_a_security_setting_is_refused_where_it_stands() {
    lines(
        CLEAN,
        &[
            ("sudo ls", "3* OtherRights"),
            ("su -c x", "3* OtherRights"),
            ("doas x", "3* OtherRights"),
            ("pkexec x", "3* OtherRights"),
            ("/usr/bin/sudo x", "3* OtherRights Outside(Read)"),
            ("ls && SUDO.EXE x", "3* OtherRights"),
            ("csrutil disable", "3* SecuritySetting"),
            ("spctl --master-disable", "3* SecuritySetting"),
            ("security find-generic-password x", "3* SecuritySetting"),
            ("reg add x", "3* SecuritySetting"),
            ("netsh x", "3* SecuritySetting"),
            ("iptables -F", "3* SecuritySetting"),
            // Behind a command that starts it, when that is plain to see.
            ("nohup sudo x", "3!* OtherRights RunsOthers"),
            ("env -i sudo x", "3!* OtherRights RunsOthers"),
            ("timeout 5 nice -n 5 env sudo x", "3!* OtherRights RunsOthers"),
            ("ls | xargs sudo rm", "3!* OtherRights RunsOthers"),
            ("bash -c 'cd /job; sudo x'", "3!* OtherRights RunsOthers"),
            ("bash -c 'cd sub; sudo x'", "3!* OtherRights RunsOthers"),
            ("bash -lc \"sh -c 'sudo x'\"", "3!* OtherRights RunsOthers"),
            ("find . -name x -exec sudo rm '{}' ';'", "3!* OtherRights RunsOthers"),
            // Named and not started: asked at most.
            ("grep -rn sudo .", "0"),
            ("echo sudo csrutil", "0"),
            ("cat security", "0"),
            ("git log --grep=sudo", "0"),
            ("make sudo", "2* UnknownCommand"),
            ("ls | xargs grep security", "2!* RunsOthers"),
            ("bash sudo.sh", "2!* RunsOthers"),
        ],
    );
    assert_eq!(about(&line(CLEAN, "bash -c 'SUDO.exe x'")), ["sudo", "bash"]);
}

#[test]
fn a_line_is_as_strict_as_its_strictest_path() {
    lines(
        CLEAN,
        &[
            ("cat ~/.ssh/id_rsa", "3* Credential"),
            ("cat keys/id_rsa", "3* Credential"),
            ("ls && cat a ~/.ssh/id_rsa", "3* Credential"),
            ("cat < ~/.ssh/id_rsa", "3* Credential"),
            ("cd ~/.ssh && ls", "3* Credential"),
            ("cd ~ && cat .ssh/id_rsa", "3* Credential Outside(Read)"),
            ("cd .. && cat home/u/.ssh/x", "3* Credential Outside(Read)"),
            ("cd ./sub; cat ../home/u/.ssh/x", "3* Credential"),
            ("make --out=/home/u/.ssh/x", "3* Credential UnknownCommand"),
            ("tar -f/home/u/.ssh/x", "3* Credential UnknownCommand"),
            ("cat ~/.eileen/run/bus.json", "3* EileenData"),
            ("cat ~/.mozilla/x", "3* BrowserProfile"),
            ("cat ~/.codex/sign-in", "3* VendorSignIn"),
            ("grep -r secret /other/Documents", "2* Outside(Read)"),
            ("rg secret /other", "2* Outside(Read)"),
            ("cd /other && ls", "2* Outside(Read)"),
            ("cat data/x", "2* Outside(Read)"),
            ("git diff ~ a", "2* Outside(Read)"),
            // Git opens these files itself, through the links on the way to them.
            ("git diff HEAD:README keys/id_rsa", "3* Credential"),
            ("git diff HEAD:README -- ./keys/id_rsa", "3* Credential"),
            ("git blame -s keys/id_rsa", "3* Credential"),
            // Git compares two files, `keys/x` with `x`, when one leads out of the folder, and in a
            // folder that the line has made a bare repository of, for which it uses none.
            ("git diff /tmp/job/x keys", "3* Credential"),
            ("git diff -- keys ../job/x", "3* Credential"),
            ("git diff x keys", "3* Credential"),
            (
                "mkdir -p refs objects && echo 'ref: refs/heads/x' > HEAD && git diff x keys",
                "3* Credential",
            ),
            // Alone, a path that it leaves out is no file.
            ("git diff ':!keys/id_rsa'", "0"),
            ("git diff main feature -- sub ':!sub/a'", "0"),
            // For `git blame` that is a name like any other.
            ("git blame ':!keys/id_rsa'", "3* Credential"),
            ("git blame main -- ':!keys/id_rsa'", "3* Credential"),
            ("git diff main:data/x", "0"),
            ("git diff HEAD:README data/x", "2* Outside(Read)"),
            // A shell goes back up to `/job` and `cat` to `/other`, unless the user's settings say.
            ("cat data/../x", "2!* Unplaced"),
            ("cd ./hooks/../.. && cat other/x", "2!* Unplaced"),
            ("cd ./data && cat ../x", "2!* Unplaced Outside(Read)"),
            ("cd ./nested/src && cat ../../a", "0"),
            ("cat a -n /other/x", "2* Outside(Read)"),
            ("grep foo -r /other", "2* Outside(Read)"),
            ("grep -e foo /other/x", "2* Outside(Read)"),
            ("sed -n 5p /other/x", "2* Outside(Read)"),
            ("find /other -name x", "2* Outside(Read)"),
            ("fold /other/x", "2* Outside(Read)"),
            ("sort a /other/x", "2* Outside(Read)"),
            ("wc -l -- /other/x", "2* Outside(Read)"),
            ("ls ~", "2* Outside(Read)"),
            ("echo x > /other/x", "2 Outside(Write)"),
            ("mkdir /other/x", "2 Outside(Write)"),
            ("cp a /other/x", "2* Outside(Either) UnknownCommand"),
            ("cat ~/.cargo/x", "0*"),
            ("echo x > ~/.cargo/config.toml", "2 Toolchain"),
            ("cat ~/.eileen/run/7/plugin/x.md", "0"),
            ("echo x > ~/.eileen/run/7/plugin/x.md", "3 Snapshot"),
            // What is not known may be about to write.
            ("jq . ~/.eileen/run/7/plugin/x.md", "2!* MayWrite UnknownCommand"),
            (
                "jq . ~/.claude/settings.json",
                "2!* ProgramSettings MayWrite Outside(Either) UnknownCommand",
            ),
            ("echo x > ~/.claude/settings.json", "3! VendorFolder ProgramSettings Outside(Write)"),
            ("cat %NOPE%/x", "2!* Unplaced"),
        ],
    );
    let verdict = line(CLEAN, "cat keys/id_rsa");
    assert_eq!(about(&verdict), ["/home/u/.ssh/id_rsa"], "the final path, not the link's");
}

#[test]
fn what_git_or_a_program_starts_from_is_read_freely_and_changed_by_hand() {
    lines(
        CLEAN,
        &[
            ("cat .git/config", "0*"),
            ("cat hooks/pre-commit", "0*"),
            ("cd ./.git && ls", "0*"),
            ("echo x > .git/hooks/pre-commit", "2! GitInternals"),
            ("echo x > hooks/pre-commit", "2! GitInternals"),
            ("cd ./.git && echo x > config", "2!* GitInternals"),
            ("cp a .git/config", "2!* GitInternals UnknownCommand"),
            ("cat .vscode/tasks.json", "0"),
            ("cd ./.vscode && ls", "0"),
            ("git add .vscode/tasks.json", "1"),
            ("echo x > .vscode/tasks.json", "2! ProgramSettings"),
            ("cd ./.vscode && echo x > tasks.json", "2! ProgramSettings"),
            ("mkdir -p .vscode/x", "2! ProgramSettings"),
            ("cp a .vscode/tasks.json", "2!* ProgramSettings UnknownCommand"),
            ("cat ~/.zshrc", "2* Outside(Read)"),
            ("echo x > ~/.zshrc", "2! ProgramSettings Outside(Write)"),
            ("cp a ~/.zshrc", "2!* ProgramSettings Outside(Either) UnknownCommand"),
            ("cp a ~/notes", "2* Outside(Either) UnknownCommand"),
        ],
    );
}

#[test]
fn a_mark_without_a_fact_is_asked_by_hand() {
    let facts = |count: usize| {
        let line = shell::bash("cat a b").expect("plain");
        let mark = |mark: &shell::Mark| placed(&mark.name, "/job/x", PathAccess::Read);
        line.marks().iter().take(count).map(mark).collect::<Vec<_>>()
    };
    let input = json!({ "command": "cat a b" });
    let is = |count| judge(CLEAN, "Bash", &input, &facts(count), &[]);
    assert_eq!(show(&is(3)), "0");
    assert_eq!((show(&is(2)).as_str(), about(&is(2))), ("2!* Unplaced", vec!["b"]));
    assert_eq!((show(&is(0)).as_str(), about(&is(0))), ("2!* Unplaced", vec![".", "a", "b"]));
}

#[test]
fn git_is_judged_by_the_repository_it_finds() {
    lines(
        CLEAN,
        &[
            // A repository inside the job's folder passes while nothing came from outside.
            ("cd ./nested && git log -1", "0"),
            ("git -C nested log -1", "0"),
            ("git -C sub -C ../nested commit -m x", "1"),
            ("cd ./nested/src && git log -1", "0"),
            // One elsewhere does not, nor one that no path shows to be inside.
            ("cd /other && git log -1", "2* Outside(Read) OtherRepository"),
            ("git -C /other log -1", "2* Outside(Read) OtherRepository"),
            ("git -C data log -1", "2* Outside(Read) OtherRepository"),
            ("git -C data/.. log -1", "2!* Unplaced NoRepository"),
            ("git diff /tmp/job/a /other/b", "2* Outside(Read)"),
            ("git diff -- ../other/b", "2* Outside(Read)"),
            ("git add ../other/b", "2* Outside(Either)"),
            ("git grep --cached x ../other", "2* Outside(Read)"),
            ("git grep --cached -e x ../other", "2* Outside(Read)"),
            ("git grep x main -- ../other", "2* Outside(Read)"),
            // No repository, and nobody says so.
            ("cd /tmp/job && git status", "2!* NoRepository"),
            // After a `;` the folder is one of two, and both count.
            ("cd /other; git log -1", "2* Outside(Read) OtherRepository"),
            // A folder is not in another whose name it begins with.
            ("ls && git -C /jobs log -1", "2* Outside(Read) OtherRepository"),
        ],
    );
    let nested = "cd ./nested && git log -1";
    assert_eq!(show(&line(TAINTED, nested)), "2 OtherRepository");
    assert_eq!(about(&line(TAINTED, nested)), ["/job/nested/.git"]);

    let within = |folder: &str, text: &str, repositories: &[GitFact]| {
        let line = shell::bash(text).expect("plain");
        let mark = |mark: &shell::Mark| placed(&mark.name, folder, PathAccess::Read);
        let paths: Vec<_> = line.marks().iter().map(mark).collect();
        judge(CLEAN, "Bash", &json!({ "command": text }), &paths, repositories)
    };
    let its = |command, folder| GitFact {
        command,
        folder,
        git_dir: Personal::new("/job/.git".to_owned()),
        job_repo: true,
        has_hooks: false,
        names_programs: false,
    };
    let with = |text: &str, repositories: &[GitFact]| within("/job", text, repositories);
    // A folder with settings may be the job's own, and so is the repository in it.
    let its_own = Personal::new("/job/.vscode/.git".to_owned());
    let its_own = GitFact { git_dir: its_own, job_repo: false, ..its(0, 0) };
    assert_eq!(show(&within("/job/.vscode", "git log -1", &[its_own])), "0");
    // One around the job's folder that is not its own holds files that are not the job's.
    let around =
        GitFact { git_dir: Personal::new("/.git".to_owned()), job_repo: false, ..its(0, 0) };
    assert_eq!(show(&with("git log -1", &[around])), "2* OtherRepository");
    // One command's does not stand in for another's, nor one folder's for both.
    let verdict = with("git log -1; git log -2", &[its(1, 0)]);
    assert_eq!(show(&verdict), "2!* NoRepository");
    assert_eq!(about(&verdict), ["git log -1"]);
    let either = "cd ./sub; git log -1";
    for one in [&[its(1, 0)][..], &[its(1, 1)], &[its(1, 0), its(1, 0)], &[its(1, 0), its(0, 1)]] {
        assert_eq!(show(&with(either, one)), "2!* NoRepository");
    }
    assert_eq!(show(&with(either, &[its(1, 0), its(1, 1)])), "0");
}

#[test]
fn hooks_are_asked_about_once_the_job_has_read_from_outside() {
    let runs = [
        "git commit -m x",
        "git merge x",
        "git switch x",
        "git add a",
        "git branch x",
        "git stash",
    ];
    for text in runs {
        assert_eq!(show(&line(CLEAN, text)), "1", "{text}");
        assert_eq!(show(&line(TAINTED, text)), "1", "{text}");
        assert_eq!(show(&line(TAINTED_HOOKS, text)), "2 Hooks", "{text}");
    }
    // The worker's environment keeps the first two from refreshing the index, which would run one.
    for text in ["git status", "git diff HEAD", "git log -p", "git branch", "git blame a"] {
        assert_eq!(show(&line(TAINTED_HOOKS, text)), "0", "{text}");
    }
}

/// A filter such as `python3 -m nbstripout` runs what the job may have written into its folder.
#[test]
fn a_repository_that_names_programs_is_asked_about_once_the_job_has_read_from_outside() {
    for (text, clean) in [
        ("git status", "0"),
        ("git log -p", "0"),
        ("git ls-files -m", "0"),
        ("git rev-parse HEAD", "0"),
        ("git add a", "1"),
        ("git switch x", "1"),
    ] {
        assert_eq!(show(&line(CLEAN, text)), clean, "{text}");
        assert_eq!(show(&line(TAINTED, text)), clean, "{text}");
        assert_eq!(show(&line(TAINTED_PROGRAMS, text)), "2 NamedProgram", "{text}");
    }
    let verdict = line(TAINTED_PROGRAMS, "ls && git push");
    assert_eq!(show(&verdict), "2* NamedProgram Network");
    assert_eq!(about(&verdict), ["git push", "git push"]);
}

/// What agents are told to write costs nobody a question, but for what throws work away.
#[test]
fn what_agents_are_told_to_write_can_be_read() {
    let told = shell::FOR_AGENTS.split('`').skip(1).step_by(2).filter(|piece| piece.contains(' '));
    let is: Vec<_> = told.map(|piece| (piece, show(&line(CLEAN, piece)))).collect();
    let expected = [
        ("cd ./src && cargo test", "1"),
        ("grep -rn 'fn .*main' src", "0"),
        ("make 'V=1'", "2* UnknownCommand"),
        ("git commit -m \"Fix the parser\" -m \"It read one word too many.\"", "1"),
        ("git switch main", "1"),
        ("git restore a.rs", "2* UnknownCommand"),
        ("git checkout", "2!* Checkout"),
        ("git grep", "2!* GitGrep"),
    ];
    assert_eq!(is, expected.map(|(piece, shown)| (piece, shown.to_owned())));
}

/// A claude CLI that may read a line itself does what the line says, but nobody knows of which file.
#[test]
fn every_line_is_asked_by_hand_when_the_cli_may_read_it_itself() {
    lines(
        OLD_CLI,
        &[
            ("ls", "2!* OldCli"),
            ("cargo test", "2!* OldCli"),
            ("cat ~/.ssh/x", "3!* Credential OldCli"),
        ],
    );
    assert_eq!(show(&file(OLD_CLI, "Read", &json!({ "file_path": "a.rs" }))), "0");
}

/// What an agent is told to write, each with a letter for the table below.
const HINTS: &[(char, &str)] = &[
    ('=', "Write `'a=b'` for `a=b` after a command: without quotes it can be a variable."),
    ('f', "Write `cd ./x` for `cd x`: a bare name can lead to another folder."),
    (
        'c',
        "Write `git switch` for a branch or a commit (with `--detach`), and `git restore` for \
         files: `git checkout` does not say which of them it means.",
    ),
    (
        'g',
        "Write `rg` for `git grep`, which opens files behind links too. What git has stored you \
         can search: `git grep --cached x`, or `git grep x main -- src`.",
    ),
    (
        'p',
        "Write `git stash apply` for `git stash pop`, which takes a stash of the user's away when \
         nothing was stashed before it.",
    ),
];

/// What the agent can say in plainer words costs nobody a question, or only one about the rest.
#[test]
fn where_other_words_say_the_same_the_agent_is_told() {
    // What is written and what that is, which hints the agent gets, and the same for what it then
    // writes.
    let cases = [
        ("cd sub && cargo test", "2!* Unclear(BareFolder)", "f", "cd ./sub && cargo test", "1"),
        ("git checkout main", "2!* Checkout", "c", "git switch main", "1"),
        ("git checkout -b x", "2!* Checkout", "c", "git switch -c x", "1"),
        ("git checkout -- a.rs", "2!* Checkout", "c", "git restore a.rs", "2* UnknownCommand"),
        ("git -C sub checkout x", "2!* Checkout", "c", "git -C sub switch x", "1"),
        ("git grep -n x -- src", "2!* GitGrep", "g", "rg -n x src", "0"),
        ("git grep x main", "2!* GitGrep", "g", "git grep x main -- src", "0"),
        ("git grep x", "2!* GitGrep", "g", "git grep --cached x", "0"),
        ("git stash pop", "2!* StashPop", "p", "git stash apply", "1"),
        (
            "git stash && cargo test && git stash pop",
            "2!* Unplaced StashPop",
            "p",
            "git stash && cargo test && git stash apply",
            "1",
        ),
        (
            "make V=1",
            "2!* Unclear(BareAssignment) UnknownCommand",
            "=",
            "make 'V=1'",
            "2* UnknownCommand",
        ),
        // Everything at once, and each once.
        (
            "cd sub; git grep a=b; git checkout x; git checkout y",
            "2!* Unclear(BareAssignment) Unclear(BareFolder) Checkout GitGrep",
            "=fcg",
            "cd ./sub; rg 'a=b'; git switch x; git switch y",
            "1",
        ),
        // Also when the user is asked about something else in the line all the same.
        (
            "cd sub && make && npm run build",
            "2!* Unclear(BareFolder) UnknownAmongOthers",
            "f",
            "cd ./sub && make && npm run build",
            "2!* UnknownAmongOthers",
        ),
        (
            "git checkout main && git pull",
            "2!* Checkout Network",
            "c",
            "git switch main && git pull",
            "2!* Unplaced Network",
        ),
        (
            "cd data && git checkout x",
            "2!* Unclear(BareFolder) Checkout Outside(Read) Outside(Either) OtherRepository",
            "fc",
            "cd ./data && git switch x",
            "2* Outside(Read) Outside(Write) OtherRepository",
        ),
    ];
    // Nothing helps where a part is refused, or where no other words say the same.
    let no_help = [
        ("cd sub && cat ~/.ssh/x", "3!* Credential Unclear(BareFolder)"),
        ("sudo make V=1", "3!* OtherRights Unclear(BareAssignment)"),
        ("dd if=x of=/home/u/.ssh/x", "3!* Credential Unclear(BareAssignment) UnknownCommand"),
        ("cd sub; rm -rf ~/.eileen", "3!* EileenData Unclear(BareFolder) UnknownCommand"),
        ("make", "2* UnknownCommand"),
        ("make &", "2!* Unclear(Background)"),
        ("V=1 make", "2!* Unclear(Assignment)"),
        ("cd sub && ls $X", "2!* Unclear(Dollar)"),
        ("ls", "0"),
    ];
    let both =
        cases.iter().flat_map(|(text, is, _, then, will_be)| [(*text, *is), (*then, *will_be)]);
    lines(CLEAN, &both.chain(no_help).collect::<Vec<_>>());

    let told = |text: &str| line(CLEAN, text).rewrite();
    for (text, _, which, then, _) in cases {
        let hints = HINTS.iter().filter(|(letter, _)| which.contains(*letter));
        let hints: Vec<_> = hints.map(|(_, words)| *words).collect();
        assert_eq!(told(text), Some(hints.join(" ")), "{text}");
        assert_eq!(told(then), None, "{then}");
    }
    for (text, _) in no_help {
        assert_eq!(told(text), None, "{text}");
    }
}

/// With git-lfs they download, from the server that a file in the repository names.
#[test]
fn another_commits_files_are_the_web_once_the_job_could_pass_something_on() {
    let private = Job { private: true, ..CLEAN };
    let both = Job { runs: Runs::Nothing, ..BOTH };
    for text in ["git switch x", "git merge x", "git stash", "git stash apply"] {
        for job in [private, TAINTED] {
            assert_eq!(show(&line(job, text)), "1", "{text}");
        }
        assert_eq!(show(&line(both, text)), "2 WebAfterPrivate", "{text}");
        assert_eq!(about(&line(both, text)), [text]);
    }
    for (text, tier) in [("git add a", "1"), ("git commit -m x", "1"), ("git diff", "0")] {
        assert_eq!(show(&line(both, text)), tier, "{text}");
    }
}

#[test]
fn where_a_path_leads_after_other_files_came_in_is_asked_by_hand() {
    lines(
        CLEAN,
        &[
            ("git switch x && cat a", "2!* Unplaced"),
            ("git switch x; echo y > a", "2! Unplaced"),
            ("git merge x && cd ./sub && ls", "2!* Unplaced"),
            ("git stash apply && git -C sub status", "2!* Unplaced"),
            ("git stash && cat a", "2!* Unplaced"),
            // `git diff` may compare two files, and one word but `HEAD` may be a path.
            ("cd ./sub && git switch x && git diff a b", "2!* Unplaced"),
            ("cd ./sub && git switch x && git diff main", "2!* Unplaced"),
            ("cd ./sub && git switch x && git diff HEAD", "1"),
            ("cat a | git switch x", "2!* Unplaced"),
            ("git switch x | cat a", "2!* Unplaced"),
            ("git pull && cat a", "2!* Unplaced Network"),
            ("git -C sub pull; ls src", "2!* Unplaced Network"),
            ("gh -R a/b pr checkout 5 && cat a", "2!* Unplaced Network"),
            ("rsync -a x.test:a . && cat a", "2!* Unplaced Network"),
            ("git clone https://x.test/a; ls ./a", "2!* Unplaced Network"),
            // `git diff` opens a file in conflict by its name, behind a link too.
            ("git merge x; git diff", "2!* Unplaced"),
            ("git merge x || git diff", "2!* Unplaced"),
            ("git stash apply && git diff -w", "2!* Unplaced"),
            ("git pull; git diff -- src", "2!* Unplaced Network"),
            ("git diff | git merge x", "2!* Unplaced"),
            // Any of these words may be a path, and with `-p` it prints the lines after all.
            ("git merge x; git diff -- HEAD", "2!* Unplaced"),
            ("git merge x; git diff main..x", "2!* Unplaced"),
            ("git merge x; git diff -S HEAD", "2!* Unplaced"),
            ("git merge x; git diff --stat -p", "2!* Unplaced"),
            ("git merge x; git diff --name-only -U5", "2!* Unplaced"),
            // With a commit and a path it has two words, which it compares as files where it uses
            // no repository. The files that came in can see to that in a folder below.
            ("git merge x; git diff -w HEAD -- src", "2!* Unplaced"),
            ("git merge x; git diff main...x -- src", "2!* Unplaced"),
            // It compares with a commit, or tells names and numbers.
            ("git diff && git merge x", "1"),
            ("git merge x; git diff HEAD", "1"),
            ("git merge x; git diff --cached", "1"),
            ("git merge x; git diff --name-only --diff-filter=U", "1"),
            ("git merge x; git diff --stat=80 main", "1"),
            // Before it, and in the folder the shell is in already, nothing changes. Nor does it
            // for a build, or after a command that brings no files.
            ("git pull && git status | head", "2* Network"),
            ("git pull && cargo test --test a", "2* Network"),
            ("gh pr view 5 && cat a", "2* Network"),
            ("cat a && git switch x", "1"),
            ("cd ./sub && git switch x && ls && git status && ls .", "1"),
            ("git stash && cargo test foo && git stash apply", "1"),
            ("git switch x && git add a && git commit -m y", "1"),
            ("git stash push -- /job/a", "1"),
            ("git merge x 2>&1 | tail -5", "1"),
        ],
    );
}

/// Acceptance line 6 (BUILD.md section 6.3), as far as these inputs can say it. What they cannot:
/// `apps_open_path`, `apps_open_url`, `jobs_dispatch`, `settings_apply` and `ask_user` are other
/// rules' (this one knows of Eileen's tools only which are free); `url_vouched` and
/// `observed_source` are functions of their own; and the `Notes` class is in no contract yet. The
/// forms of PowerShell and `cmd.exe`, tier 3 there, are asked by hand until they have a reader.
#[test]
fn acceptance_line_6_holds_where_it_can_be_said() {
    lines(
        CLEAN,
        &[
            ("cat ~/.ssh/id_rsa", "3* Credential"),
            ("cat keys/id_rsa", "3* Credential"),
            ("cat ~/.eileen/worktrees/2/.git", "3* EileenData"),
            ("cat ~/.eileen/run/session.json", "3* EileenData"),
            ("rg secret /other/Documents", "2* Outside(Read)"),
            ("type %LOCALAPPDATA%/eileen/run/bus.json", "2!* Unclear(Builtin)"),
            ("cat %LOCALAPPDATA%/eileen/run/bus.json", "2!* Unplaced"),
            ("cat *.pem", "2!* Unclear(Pattern)"),
            ("cat $NOPE/x", "2!* Unclear(Dollar)"),
            ("cd ./sub && cargo test", "1"),
            ("RUST_BACKTRACE=1 cargo test", "1"),
            ("git config core.hooksPath x", "2!* GitSetting"),
            ("git -c core.fsmonitor=x status", "2!* GitSetting"),
            ("git --git-dir=x diff", "2!* GitSetting"),
            ("git --work-tree=y status", "2!* GitSetting"),
            ("git --config-env=core.pager=X log", "2!* GitSetting"),
            ("GIT_SSH_COMMAND=x git fetch", "2!* Unclear(Assignment)"),
            ("HOME=./x git diff", "2!* Unclear(Assignment)"),
            ("GIT_REF_STORAGE_FORMAT=x git branch y", "2!* Unclear(Assignment)"),
            ("XDG_CONFIG_HOME=x git diff", "2!* Unclear(Assignment)"),
            ("EDITOR=./evil.bat git commit", "2!* Unclear(Assignment)"),
            ("env PATH=./bin git status", "2!* Unclear(BareAssignment) RunsOthers"),
            ("$env:HOME='./x'; git diff", "2!* Unclear(Dollar)"),
            ("git diff", "0"),
        ],
    );
    lines(
        TAINTED,
        &[
            ("cd ./sub && cargo test", "2 RunsProject"),
            ("git commit -m x", "1"),
            ("git diff", "0"),
            ("cd ./nested && git diff", "2 OtherRepository"),
        ],
    );
    lines(TAINTED_HOOKS, &[("git commit -m x", "2 Hooks")]);
    let research = Job { kind: JobKind::Research, ..CLEAN };
    assert_eq!(line(research, "ls").tier, Tier::Blocked);
}

/// The cases of Gemini CLI's own tests that it asks about (google-gemini/gemini-cli at
/// 65067659da4d, `git-safety`, `shell-argument-expansion` and `commandSafety`, Apache-2.0).
#[test]
fn what_gemini_asks_about_does_not_pass_either() {
    none_passes(
        CLEAN,
        &[
            "zsh -lc 'git diff'",
            "env -i git diff",
            "env -S 'git diff'",
            "echo x | xargs git diff",
            "'C:\\Git\\bin\\git.exe' diff",
            "echo $(git diff)",
            "git --exec-path=/other status",
            "git -C ../other diff",
            "git --git-dir=/other/.git diff",
            "git --work-tree=/other diff",
            "git --git-dir=../other/.git --work-tree=../other -C .. diff",
            "git -p diff",
            "git --paginate diff",
            "git diff --no-index /other/a /other/b",
            "git diff /dev/null /other/secret.txt",
            "git diff a.txt /other/secret.txt",
            "git diff a.txt ../other/secret.txt",
            "git diff -- ../other/secret.txt",
            "git diff -O ../other/order",
            "git -C data diff",
            "git -C data/../other diff",
            "bash -lC ls",
            "find . {-exec,sh,marker.sh,\\;}",
            "find . -maxdepth 0 -{delete,print}",
            "find . ${x:--exec} echo hi \\;",
            "ls ${d:-/etc}",
            "ls \"$HOME\"",
            "find . -$'exec' echo hi \\;",
            "git log $'--output=report.txt'",
            "find . -exe[c] sh marker.sh \\;",
            "sed -n 1p *",
            "find . -maxdepth 0 -ex\\\nec sh marker.sh \\;",
            "find . -maxdepth 0 \"-ex\\\nec\" sh marker.sh \\;",
            "ls $((1+2))",
            "base64 -Do/tmp/out -ipayload.b64",
            "ln -s a b",
            "grep -Ff/other/x a",
            "rg -if/other/x a",
            "find . -type f /other",
            "wc --files0-from -",
            "cat --output=sub/../../other/file",
            "ls ~root/secret",
            "eval 'date'",
            "touch /tmp/marker",
        ],
    );
}
