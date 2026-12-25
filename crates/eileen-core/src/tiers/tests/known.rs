//! The table of known commands: what passes, and that nothing else does.

use super::{BOTH, CLEAN, Job, Runs, TAINTED, line, lines, none_passes, show};
use crate::shell::known::names;
use eileen_contracts::jobs::Tier;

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
        "grep foo a /dev/null",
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
        "git diff origin/main...HEAD -- src/a.rs ':!src/b.rs' ':^d' ':(exclude)c/*'",
        "git diff HEAD:src/a.rs src/a.rs",
        "git diff -U10 --cached",
        "git log --oneline -20",
        "git log -n 5 --format='%H %s' --since '2 days ago' main..HEAD",
        "git --no-pager log -p -S foo -- a.rs",
        "git show HEAD:src/a.rs",
        "git blame -L 1,20 src/a.rs",
        "git grep --cached -n '/// x' -- src",
        "git grep --cached -e x -e y",
        "git grep -3 '../x' main v1 -- src",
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
        "cd ./sub",
        "cd ./sub && ls",
        "cd /job/sub && git log -1 && ls ..",
        "grep foo a | sort | uniq -c | sort -rn | head -5",
        "ls missing 2>/dev/null || echo none",
        "cat /tmp/job/x",
        "CI=1 ls",
    ];
    for job in [CLEAN, TAINTED, BOTH] {
        // None of these runs a hook.
        let job = Job { runs: Runs::Hooks, ..job };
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
            ("git switch main", "1"),
            ("git switch --detach HEAD~1", "1"),
            ("git switch --orphan new", "1"),
            ("git switch --no-overwrite-ignore main", "1"),
            ("git stash", "1"),
            ("git stash push -m x -- a", "1"),
            ("git stash apply", "1"),
            ("git merge --no-ff main -m x", "1"),
            ("git merge --quit", "1"),
            ("mkdir -p a/b", "1"),
            ("mkdir /tmp/job/x", "1"),
            ("echo x > a", "1"),
            ("echo x >> a 2>&1", "1"),
            ("sort a > /tmp/job/b", "1"),
            ("cd ./sub && git add . && git commit -m x", "1"),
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
        "dotnet test a.csproj --filter X",
        "cd ./sub && RUST_BACKTRACE=1 cargo test 2>&1 | tail -20",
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

/// Goes through the table itself, so a row that comes later is tried too.
#[test]
fn every_known_command_has_its_files_looked_up() {
    let only_text = ["echo", "true", "false", "printf", "sleep", "tr"];
    // Of these none follows a link on the way to a file of the repository's (tried with git 2.54):
    // they look at what git has stored, or refuse.
    let behind_no_link = [
        "git status",
        "git log",
        "git show",
        "git stash list",
        "git stash show",
        "git ls-files",
        "git ls-tree",
        "git grep",
        "git merge-base",
        "git rev-parse",
        "git branch",
        "git add",
        "git switch",
        "git stash push",
        "git stash apply",
        "git merge",
    ];
    for name in names().filter(|name| !only_text.contains(name)) {
        // The words that some want before their files.
        let first = match name {
            "sed" => " -n 5p",
            "grep" | "rg" => " x",
            "git grep" => " --cached x",
            "git commit" => " -m x",
            _ => "",
        };
        let is = |file: &str| line(CLEAN, &format!("{name}{first}{file}")).tier;
        assert!(is("").min(is(" ./a")) < Tier::Consequential, "{name}");
        for file in [" /other/x", " ~", " a/../../x", " .."] {
            assert_eq!(is(file), Tier::Consequential, "{name}{first}{file}");
        }
        // The link `keys` leads to the user's own.
        let refused = is(" keys/id_rsa") == Tier::Blocked;
        assert_eq!(refused, !behind_no_link.contains(&name), "{name}{first} keys/id_rsa");
    }
}

/// Each would run a program, write or read a file nobody looked up, leave the folder through a
/// link, wait for ever or throw work away, or does not mean the same everywhere, if anything.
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
    "wc --lines=a b",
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
    "sort +1 -2 a",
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
    "git diff HEAD:a ':(top)keys/id_rsa'",
    "git diff HEAD:a :/keys/id_rsa",
    "git diff HEAD:a ':(literal)keys/id_rsa'",
    // It opens the files of the folder, behind a link too.
    "git grep x",
    "git grep -n x -- src",
    "git grep --untracked x",
    // `main` is a commit or a file, unless a `--` says which.
    "git grep x main",
    "git grep x -n -- src",
    "git grep x main -n -- src",
    "git grep -e x -- main -- src",
    "git grep x main -e -- src",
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
    "git grep --open=x y",
    "git grep --textconv x",
    "git grep --no-index x",
    "git grep -f a x",
    "git log --show-signature",
    "git log '--format=%h %G? %s'",
    "git log --pretty=%GK",
    "git show --format=%+GS",
    "git show '--format=%h% GS'",
    "git stash list --format=%-GS",
    "git branch '--format=%(refname) %(signature:grade)'",
    "git branch --sort=signature",
    "git branch --sort=-signature:key",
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
    // The file that it takes in may stand behind a link.
    "git commit -m x a",
    "git commit -m x -- a",
    "git commit -am x .",
    "git commit --amend --no-edit a",
    "git add -p",
    "git add -i",
    "git add -e",
    "git add --pathspec-from-file=a",
    // What was written to settle a conflict is saved nowhere.
    "git merge --abort",
    "git rebase --abort",
    "git cherry-pick --abort",
    "git revert --abort",
    "git am --abort",
    "git merge --continue",
    "git merge -s x y",
    "git merge --strategy=x y",
    "git merge -e x",
    "git merge --no-verify x",
    "git switch -f x",
    "git switch -m x",
    "git switch -C x",
    "git switch --discard-changes x",
    "git branch -D x",
    "git branch -f x y",
    "git branch -M x",
    "git branch --edit-description",
    "git branch -u o/x",
    "git stash drop",
    "git stash clear",
    // With nothing to stash before it, it takes one of the user's.
    "git stash pop",
    "git stash branch x",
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
        "-c a.b=c",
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
        "--no-pager -c a.b=c",
        "-C sub -c a.b=c",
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
            ("/usr/bin/git -c a.b=c diff", "2!* GitSetting Outside(Read)"),
        ],
    );
}
