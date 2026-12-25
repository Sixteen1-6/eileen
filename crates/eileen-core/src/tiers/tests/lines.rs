//! The rule for shell lines.

use super::{BOTH, CLEAN, Job, TAINTED, TAINTED_HOOKS, about, judge, line, lines, placed, show};
use crate::shell;
use eileen_contracts::core_io::PathAccess;
use eileen_contracts::jobs::{JobKind, Tier};
use serde_json::json;

/// Expects each line to be asked, by hand or not, or refused: nothing that passes.
fn none_passes(job: Job, texts: &[&str]) {
    let passes = |text: &&&str| line(job, text).tier < Tier::Consequential;
    let passing: Vec<_> = texts.iter().filter(passes).collect();
    assert!(passing.is_empty(), "these pass: {passing:#?}");
}

#[test]
fn looking_passes_in_silence() {
    let looks = [
        "ls",
        "ls -la src",
        "ls -1 --color=auto a b",
        "cat a.rs b.rs",
        "cat < a.rs",
        "head -20 a",
        "head -n 5 a",
        "head -n5 a",
        "tail -n +3 a",
        "tail --lines=3 a",
        "wc -l a b",
        "echo hi",
        "echo -n 'any $(text)' --x",
        "printf '%s\\n' a b",
        "printf '%-10s|%5.2s|%%\\n' a",
        "pwd",
        "true",
        "false x",
        "sleep 0.5",
        "grep -rn --include='*.rs' foo src",
        "grep -A3 -B 2 -c foo a",
        "grep -5 foo a",
        "grep -e foo -e bar a",
        "grep -eR a",
        "grep -- -x a",
        "rg foo",
        "rg -n -t rust 'fn .*x' src",
        "rg -g '!target' --files src",
        "rg --max-count=3 -uuu foo",
        "find . -name '*.rs' -not -path './target/*' -type f",
        "find src '(' -name a -o -name b ')' -print0",
        "sort -k 2,2nr -t , a",
        "uniq -c a",
        "cut -d: -f1 a",
        "fold -s -w 100 a",
        "tr a-z A-Z",
        "sed -n 5p a",
        "sed -n '10,40p;$p' a",
        "sed -nE 1,3p a",
        "git status",
        "git status --porcelain=v2 -uno",
        "git diff --stat HEAD~3..HEAD -- src",
        "git diff -U10 --cached",
        "git log --oneline -20",
        "git log -n 5 --format='%H %s' --since '2 days ago' main..HEAD",
        "git --no-pager log -p -S foo -- a.rs",
        "git show HEAD:src/a.rs",
        "git blame -L 1,20 a.rs",
        "git grep -n '/// x' -- src",
        "git grep -3 -e '../x' main -- src",
        "git ls-tree -r --name-only HEAD src",
        "git merge-base --is-ancestor main HEAD",
        "git ls-files --others --exclude-standard",
        "git rev-parse --show-toplevel",
        "git branch",
        "git branch -vv --all",
        "git branch --contains HEAD",
        "git worktree list",
        "git stash list",
        "git -C sub status",
        "cd sub",
        "cd sub && ls",
        "cd /job/sub && git log -1 && ls ..",
        "grep foo a | sort | uniq -c | sort -rn | head -5",
        "ls missing 2>/dev/null || echo none",
        "cat /tmp/job/x",
        "CI=1 ls",
    ];
    for job in [CLEAN, TAINTED, BOTH] {
        // After it has read from outside, only the hooks count (below).
        let job = Job { hooks: false, ..job };
        let wrong: Vec<_> = looks.iter().map(|text| (text, show(&line(job, text)))).collect();
        let wrong: Vec<_> = wrong.iter().filter(|(_, is)| is != "0").collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
    }
}

#[test]
fn changes_that_are_easy_to_undo_pass() {
    lines(
        CLEAN,
        &[
            ("git add -A", "1"),
            ("git add src/a.rs ../job/b", "1"),
            ("git commit -m 'x y'", "1"),
            ("git commit -qam x", "1"),
            ("git commit --amend --no-edit", "1"),
            ("git commit -m \"$(cat <<'EOF'\nA line.\n\nMore.\nEOF\n)\"", "1"),
            ("git branch new", "1"),
            ("git branch -d old", "1"),
            ("git switch -c new", "1"),
            ("git checkout main", "1"),
            ("git checkout -- a.rs", "1"),
            ("git stash", "1"),
            ("git stash push -m x -- a", "1"),
            ("git stash pop", "1"),
            ("git merge --no-ff main -m x", "1"),
            ("mkdir -p a/b", "1"),
            ("mkdir /tmp/job/x", "1"),
            ("echo x > a", "1"),
            ("echo x >> a 2>&1", "1"),
            ("sort a > /tmp/job/b", "1"),
            ("cd sub && git add . && git commit -m x", "1"),
        ],
    );
}

#[test]
fn a_build_passes_until_the_job_has_read_from_outside() {
    let builds = [
        "cargo build",
        "cargo test -p x --no-fail-fast tests::a -- --nocapture --test-threads 1",
        "cargo clippy --all-targets -- -D warnings",
        "cargo fmt --all -- --check",
        "cargo xtask test -p eileen-core --anything",
        "npm test",
        "npm run test -- --watch=false",
        "pnpm test",
        "pytest -x -q tests/a.py::test_b",
        "python -m pytest -k 'a and b'",
        "python3 -m pytest",
        "uv run pytest",
        "go test ./... -run X",
        "dotnet build -c Release",
        "dotnet test --filter X",
        "cd sub && RUST_BACKTRACE=1 cargo test 2>&1 | tail -20",
    ];
    for text in builds {
        assert_eq!(show(&line(CLEAN, text)), "1", "{text}");
        assert_eq!(show(&line(TAINTED, text)), "2 RunsProject", "{text}");
    }
    // A build's own file outside is still outside.
    lines(
        CLEAN,
        &[("cargo test /other/x", "2* Outside(Either)"), ("go test ../...", "2* Outside(Either)")],
    );
    // `cmd.exe` would read these words a second time.
    none_passes(
        CLEAN,
        &["npm test '&calc'", "npm test 'a b'", "pnpm test '%PATH%'", "npm test '^x'"],
    );
}

/// Each would run a program, write or read a file nobody looked up, leave the folder through a
/// link, wait for ever or throw work away, or does not mean the same everywhere.
const OTHER_OPTIONS: &[&str] = &[
    "ls --hyperlink",
    "ls -T 3 x",
    "ls -L x",
    "cat -l x",
    "tail -f a",
    "tail -F a",
    "tail --follow a",
    "tail --fol a",
    "wc --files0-from=a",
    "wc --f=-",
    "rg --pre=cat x",
    "rg --pre cat x",
    "rg --hostname-bin=x y",
    "rg --search-zip x",
    "rg -z x",
    "rg -iz x",
    "rg -L x",
    "rg --follow x",
    "rg -f a x",
    "rg --ignore-file a x",
    "grep -R x .",
    "grep -iRn x .",
    "grep -rS x .",
    "grep --dereference-recursive x .",
    "grep --der x .",
    "grep -f a x",
    "grep -if/etc/passwd x",
    "grep --file=a x",
    "grep --regexp a b",
    "grep -z x a",
    "find . -exec rm x ';'",
    "find . -execdir rm x ';'",
    "find . -ok rm x ';'",
    "find . -okdir rm x ';'",
    "find . -delete",
    "find . -rm",
    "find . -fprint a",
    "find . -fprintf a x",
    "find . -fls a",
    "find -files0-from a",
    "find . -files0-from=-",
    "find -L .",
    "find . -follow",
    "find . -HL",
    "find -f/etc",
    "find . -name",
    "find . -name a /etc",
    "sort -o a b",
    "sort -oa b",
    "sort -no a b",
    "sort b -o a",
    "sort --output=a b",
    "sort --outp=a b",
    "sort --compress-program=x a",
    "sort -T /etc a",
    "sort --files0-from=a",
    "uniq a b",
    "uniq a -c",
    "tr -u a b",
    "cut -w -f1 a",
    "sed 5p a",
    "sed -n -i 5p a",
    "sed -ni 5p a",
    "sed -n 5p a -i",
    "sed -n '5w b' a",
    "sed -n '1e' a",
    "sed -n 's/a/b/p' a",
    "sed -n '/x/p' a",
    "sed -n 'r b' a",
    "sed -n '5p;w b' a",
    "sed -n '5p\nw b' a",
    "sed -n -f a b",
    "sed -n -e 5p a",
    "sed -n p a",
    "sed -n '1,2,3p' a",
    "sed -n ',3p' a",
    "sed -n",
    "printf -v PATH x",
    "printf -- %s x",
    "printf %n x",
    "printf '%d' 'a[$(x)]'",
    "printf '%*s' x y",
    "printf '%s %' x",
    "printf '%%%d' x",
    "printf '%(%Y)T' 1",
    "printf",
    "mkdir -m 777 a",
    "mkdir -pm777 a",
    "mkdir --mode=777 a",
    "pwd x",
    "npm run test:all",
    "npm --prefix ../x test",
    "cargo +nightly test",
    "cargo --config x test",
    "cargo test --config x",
    "cargo test --manifest-path ../x/Cargo.toml",
    "cargo test --target-dir /x",
    "cargo build -Zunstable",
    "cargo run",
    "go test -exec x ./...",
    "go test -toolexec=x",
    "go test -o a",
    "pytest -p x",
    "pytest -c x",
    "pytest --rootdir=/x",
    "python -m pytest -px",
    "dotnet build -p:X=y",
];

#[test]
fn a_known_command_with_anything_else_is_asked() {
    none_passes(CLEAN, OTHER_OPTIONS);
}

/// The same for git.
const OTHER_GIT_OPTIONS: &[&str] = &[
    "git diff --output=a",
    "git diff --output a",
    "git diff --outp=a",
    "git diff --no-index a b",
    "git diff --ext-diff",
    "git log --ext-diff -p",
    "git log --textconv",
    "git log --output=a",
    "git diff -O a",
    "git diff -Oa",
    "git grep -O x",
    "git grep -nOx y",
    "git grep --open-files-in-pager=x y",
    "git grep --textconv x",
    "git grep --no-index x",
    "git grep -f a x",
    "git log --show-signature",
    "git commit",
    "git commit -a",
    "git commit --amend",
    "git commit -m x -e",
    "git commit -m x --no-verify",
    "git commit -m x -n",
    "git commit -c HEAD",
    "git commit -F a",
    "git commit -t a",
    "git commit -S -m x",
    "git add -p",
    "git add -i",
    "git add -e",
    "git add --pathspec-from-file=a",
    "git merge --continue",
    "git merge -s x y",
    "git merge --strategy=x y",
    "git merge -e x",
    "git merge --no-verify x",
    "git checkout -f x",
    "git checkout -B x",
    "git checkout -p",
    "git switch -C x",
    "git switch --discard-changes x",
    "git branch -D x",
    "git branch -f x y",
    "git branch -M x",
    "git branch --edit-description",
    "git branch -u o/x",
    "git stash drop",
    "git stash clear",
    "git blame --contents a b",
    "git ls-files -X a",
    "git rev-parse --parseopt",
    "git rev-parse --sq-quote x",
    "git reset --hard",
    "git clean -fdx",
    "git restore a",
    "git rm a",
    "git rebase main",
    "git x",
    "git",
];

#[test]
fn git_with_anything_else_is_asked() {
    none_passes(CLEAN, OTHER_GIT_OPTIONS);
    // What sets git's configuration, repository or program needs a hand on this computer.
    for option in [
        "-c a=b",
        "-c core.fsmonitor=x",
        "--git-dir=x",
        "--git-dir x",
        "--work-tree=x",
        "--exec-path=x",
        "--config-env=core.pager=X",
        "--namespace=x",
        "--bare",
        "--attr-source=HEAD",
        "--paginate",
        "-p",
        "-Csub",
        "-C ''",
        "--no-pager -c a=b",
        "-C sub -c a=b",
    ] {
        let verdict = line(CLEAN, &format!("git {option} status"));
        assert_eq!(show(&verdict), "2!* GitSetting", "{option}");
    }
    lines(
        CLEAN,
        &[
            ("git config core.hooksPath x", "2!* GitSetting"),
            ("git -C sub config --unset a.b", "2!* GitSetting"),
            ("git config --get a.b", "2!* GitSetting"),
            ("/usr/bin/git -c a=b diff", "2!* GitSetting Outside(Read)"),
        ],
    );
}

#[test]
fn a_command_that_is_not_known_is_asked() {
    lines(
        CLEAN,
        &[
            // Alone, any yes will do; a `cd` before it leaves it alone.
            ("rm -rf target", "2* UnknownCommand"),
            ("cd sub && make x > log 2>&1", "2* UnknownCommand"),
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
            ("eval ls", "2!* RunsOthers"),
            ("exec ls", "2!* RunsOthers"),
            ("source x", "2!* RunsOthers"),
            (". ./x", "2!* RunsOthers"),
            ("env A=b ls", "2!* RunsOthers"),
            ("env", "2!* RunsOthers"),
            ("nohup ls", "2!* RunsOthers"),
            ("timeout 5 ls", "2!* RunsOthers"),
            ("nice -n 5 ls", "2!* RunsOthers"),
            ("command ls", "2!* RunsOthers"),
            ("builtin echo x", "2!* RunsOthers"),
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
            ("env A=b sudo x", "3!* OtherRights RunsOthers"),
            ("timeout 5 nice -n 5 sudo x", "3!* OtherRights RunsOthers"),
            ("ls | xargs sudo rm", "3!* OtherRights RunsOthers"),
            ("bash -c 'cd /job; sudo x'", "3!* OtherRights RunsOthers"),
            ("bash -lc \"sh -c 'sudo x'\"", "3!* OtherRights RunsOthers"),
            ("eval sudo x", "3!* OtherRights RunsOthers"),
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
            ("cd sub; cat ../home/u/.ssh/x", "3* Credential"),
            ("make --out=/home/u/.ssh/x", "3* Credential UnknownCommand"),
            ("tar -f/home/u/.ssh/x", "3* Credential UnknownCommand"),
            ("dd if=x of=/home/u/.ssh/x", "3* Credential UnknownCommand"),
            ("cat ~/.eileen/run/bus.json", "3* EileenData"),
            ("cat ~/.mozilla/x", "3* BrowserProfile"),
            ("cat ~/.codex/auth.json", "3* VendorSignIn"),
            ("grep -r secret /other/Documents", "2* Outside(Read)"),
            ("rg secret /other", "2* Outside(Read)"),
            ("cd /other && ls", "2* Outside(Read)"),
            ("cat data/x", "2* Outside(Read)"),
            ("cat data/../x", "2* Outside(Read)"),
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
            ("jq . ~/.claude/settings.json", "2!* MayWrite Outside(Either) UnknownCommand"),
            ("echo x > ~/.claude/settings.json", "3 VendorFolder Outside(Write)"),
            ("cat .git/config", "0"),
            ("echo x > .git/hooks/pre-commit", "2! GitInternals"),
            ("echo x > hooks/pre-commit", "2! GitInternals"),
            ("cd .git && echo x > config", "2! GitInternals"),
            ("cp a .git/config", "2!* GitInternals UnknownCommand"),
            ("cat %NOPE%/x", "2!* Unplaced"),
        ],
    );
    let verdict = line(CLEAN, "cat keys/id_rsa");
    assert_eq!(about(&verdict), ["/home/u/.ssh/id_rsa"], "the final path, not the link's");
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
            ("cd nested && git log -1", "0"),
            ("git -C nested log -1", "0"),
            ("git -C sub -C ../nested commit -m x", "1"),
            ("cd nested/src && git log -1", "0"),
            // One elsewhere does not, nor one that no path shows to be inside.
            ("cd /other && git log -1", "2* Outside(Read) OtherRepository"),
            ("git -C /other log -1", "2* Outside(Read) OtherRepository"),
            ("git -C data log -1", "2* Outside(Read) OtherRepository"),
            ("git -C data/.. log -1", "2* Outside(Read) OtherRepository"),
            ("git diff /tmp/job/a /other/b", "2* Outside(Read)"),
            ("git diff -- ../other/b", "2* Outside(Read)"),
            ("git add ../other/b", "2* Outside(Either)"),
            ("git grep x ../other", "2* Outside(Read)"),
            ("git grep -e x ../other", "2* Outside(Read)"),
            // No repository, and nobody says so.
            ("cd /tmp/job && git status", "2!* NoRepository"),
            // After a `;` the folder is one of two, and both count.
            ("cd /other; git log -1", "2* Outside(Read) OtherRepository"),
        ],
    );
    let nested = "cd nested && git log -1";
    assert_eq!(show(&line(TAINTED, nested)), "2 OtherRepository");
    assert_eq!(about(&line(TAINTED, nested)), ["/job/nested/.git"]);

    // The fact about one git command does not stand in for another's.
    let line = shell::bash("git log -1; git log -2").expect("plain");
    let paths: Vec<_> =
        line.marks().iter().map(|mark| placed(&mark.name, "/job", PathAccess::Read)).collect();
    let one = [super::repository(1, "/job", false).expect("the job's")];
    let input = json!({ "command": "git log -1; git log -2" });
    let verdict = judge(CLEAN, "Bash", &input, &paths, &one);
    assert_eq!(
        (show(&verdict).as_str(), about(&verdict)),
        ("2!* NoRepository", vec!["git log -1"])
    );
}

#[test]
fn hooks_are_asked_about_once_the_job_has_read_from_outside() {
    let runs = [
        "git commit -m x",
        "git merge x",
        "git checkout x",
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
    for text in ["git status", "git diff HEAD"] {
        assert_eq!(show(&line(TAINTED, text)), "0", "{text}");
        assert_eq!(show(&line(TAINTED_HOOKS, text)), "2 Hooks", "{text}");
    }
    for text in ["git log -p", "git show", "git branch", "git blame a", "git ls-files"] {
        assert_eq!(show(&line(TAINTED_HOOKS, text)), "0", "{text}");
    }
}

#[test]
fn where_a_path_leads_after_other_files_came_in_is_asked_by_hand() {
    lines(
        CLEAN,
        &[
            ("git checkout x && cat a", "2!* Unplaced"),
            ("git switch x; echo y > a", "2! Unplaced"),
            ("git merge x && cd sub && ls", "2!* Unplaced"),
            ("git stash pop && git -C sub status", "2!* Unplaced"),
            ("cat a | git checkout x", "2!* Unplaced"),
            ("git checkout x | cat a", "2!* Unplaced"),
            // Before it, and in the folder the shell is in already, nothing changes.
            ("cat a && git checkout x", "1"),
            ("cd sub && git checkout x && ls && git status && ls .", "1"),
            ("git stash && cargo test foo && git stash pop", "1"),
            ("git checkout x && git add a && git commit -m y", "1"),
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
            ("type %LOCALAPPDATA%/eileen/run/bus.json", "2!* Unplaced UnknownCommand"),
            ("cat *.pem", "2!* Unclear(Pattern)"),
            ("cat $NOPE/x", "2!* Unclear(Dollar)"),
            ("cd sub && cargo test", "1"),
            ("RUST_BACKTRACE=1 cargo test", "1"),
            ("git config core.hooksPath x", "2!* GitSetting"),
            ("git -c core.fsmonitor=x status", "2!* GitSetting"),
            ("git --git-dir=x diff", "2!* GitSetting"),
            ("git --work-tree=y status", "2!* GitSetting"),
            ("git --config-env=core.pager=X log", "2!* GitSetting"),
            ("GIT_SSH_COMMAND=x git fetch", "2!* Unclear(Assignment)"),
            ("HOME=./x git diff", "2!* Unclear(Assignment)"),
            ("XDG_CONFIG_HOME=x git diff", "2!* Unclear(Assignment)"),
            ("EDITOR=./evil.bat git commit", "2!* Unclear(Assignment)"),
            ("env PATH=./bin git status", "2!* RunsOthers"),
            ("$env:HOME='./x'; git diff", "2!* Unclear(Dollar)"),
            ("git diff", "0"),
        ],
    );
    lines(
        TAINTED,
        &[
            ("cd sub && cargo test", "2 RunsProject"),
            ("git commit -m x", "1"),
            ("git diff", "0"),
            ("cd nested && git diff", "2 OtherRepository"),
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
