//! The commands that are known (BUILD.md section 2.12, "Shell commands"): what each does at most,
//! the options it may have, and which of its words name files. One table, plain data. A command
//! that does not fit its row is not known, and is asked.
//!
//! **What may stand here.** The options are an allowlist: one that is missing, or that is only the
//! beginning of one (`sort --outp=x` writes the file `x` all the same), makes the command unknown,
//! so what is left out needs no entry. Left out on purpose is whatever would
//!
//! - start a program: `rg --pre`, `--hostname-bin` and `-z`, `find -exec`, `git grep -O`,
//!   `sort --compress-program`, `git diff --ext-diff`, `git merge -s`, `cargo --config`, and
//!   `git log --format=%G?`, for which git starts `gpg`;
//! - write a file, or read one, that nothing here would look up: `sort -o` and `-T`, `sed -i`,
//!   `find -delete` and `-fprint`, `git diff --output` and `--no-index`, `grep -f`;
//! - walk out of the folder through a link: `rg -L`, `grep -R`, `find -L`, `git grep` in the files
//!   of the folder, `git commit` with a path, which takes in the file that stands there, and
//!   `git add --renormalize`, which takes in a file that git knows even where its folder has become
//!   a link;
//! - open an editor or never end: `git commit` without a message, `tail -f`;
//! - throw work away: `git branch -D`, `git stash drop`, `git merge --abort`, which forgets how a
//!   conflict was settled, `git stash pop`, which takes one of the user's when there was nothing to
//!   stash, and `git checkout`, whose words do not say whether it goes to another branch or writes
//!   over a file.
//!
//! **What git writes over all the same.** `git switch`, `git merge` and `git stash apply` refuse to
//! write over a file that was changed or that git does not know, but not over one that it ignores
//! here and the other commit has, such as `.env` (tried with git 2.54). With
//! `--no-overwrite-ignore` `git switch` refuses that too, `git merge` only where it has nothing to
//! merge.
//!
//! **One meaning everywhere.** An option is here only if every version of the tool takes a value
//! for it, or every version takes none: GNU's, the BSDs' that a Mac has, and the `ugrep` and `bfs`
//! that the CLI puts in the place of `grep` and `find`. So `ls -T` is not here: it takes a number
//! in GNU's and nothing in BSD's, where the next word would be a file. A value that only some of
//! them take as the next word has to be joined to its option (`--context=3`). What still differs is
//! an option after the first word that is none: GNU's tools read it, BSD's take it, and all after
//! it, for files. So from that word on, every word is looked up as a file, whatever it looks like.

use super::git::Git;
use super::marks::{any_of, leaves};
use super::{Access, Command, Word};

/// What a command does at most.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Does {
    /// It reads and prints.
    Look,
    /// It changes files or the repository.
    Change,
    /// It puts another commit's files into the working tree, links among them, so nobody can say
    /// before it has run where a path leads after it.
    Swap,
    /// It runs the project's own code: a build or its tests.
    Build,
}

impl Does {
    /// How it uses the folder it works in.
    pub(super) const fn access(self) -> Access {
        match self {
            Self::Look => Access::Read,
            Self::Change | Self::Swap | Self::Build => Access::Write,
        }
    }
}

/// What a known command does, and the files its words name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Usage {
    pub(crate) does: Does,
    /// It is a `git diff` that prints a file in conflict as it stands in the folder. Git opens that
    /// one by its name, through a link on the way as well.
    pub(crate) opens_conflicts: bool,
    pub(super) paths: Vec<(Access, Word)>,
}

/// What the words are that are no options.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Operands {
    /// There are none.
    None,
    /// Text, which names no file.
    Text,
    /// Files.
    Files(Access),
    /// One file at most, to read: `uniq` writes the second.
    OneFile,
    /// A pattern, unless an option gives it, then files to read.
    Pattern,
    /// `sed`: which lines to print, by their numbers, then files to read.
    Lines,
    /// `find`: folders to read, then tests that only look.
    Tests,
    /// git's: names in the repository and paths. Git looks at what it has stored, or follows no link
    /// on the way to a file, so only what may lead out of the folder is looked up.
    Git,
    /// `git diff`: the same, but it opens the files it names, through a link on the way as well.
    GitDiff,
    /// `git blame`: the same, and a path is a path however it begins.
    GitBlame,
    /// `git grep`: a pattern, unless an option gives it, then the same. Without a commit or
    /// `--cached` it opens the files of the folder, through a link on the way as well.
    GitGrep,
    /// Words for the project's own program, any of which may name a file.
    Own,
}

/// One row: commands with the same options.
struct Known {
    /// Each a program and, where it has them, its subcommands.
    names: &'static [&'static str],
    does: Does,
    /// The options that take no value; short ones may stand together, `-la`. `-#` is a number,
    /// `-20`, and [`ANY`] any word at all, which is then no option.
    flags: &'static [&'static str],
    /// The options that take one, joined to them or as the next word.
    values: &'static [&'static str],
    /// The options that take one only when it is joined to them, and need none: `--color=auto`,
    /// `-U5`.
    joined: &'static [&'static str],
    /// One of these has to be there.
    needs: &'static str,
    operands: Operands,
}

const ANY: &str = "-*";

/// A command that prints what is in files.
const LOOK: Known = Known {
    names: &[],
    does: Does::Look,
    flags: &[],
    values: &[],
    joined: &[],
    needs: "",
    operands: Operands::Files(Access::Read),
};

const GIT: Known = Known { operands: Operands::Git, ..LOOK };

const CARGO_FLAGS: &str = "--workspace --all --all-targets --all-features --no-default-features \
     --lib --bins --examples --tests --benches --release -r --locked --offline --frozen -q --quiet \
     -v --verbose --keep-going";

const CARGO: Known = Known {
    does: Does::Build,
    flags: &[CARGO_FLAGS],
    values: &["-p --package --exclude -j --jobs -F --features --bin --example --test --bench \
               --profile --target --color --message-format"],
    operands: Operands::Own,
    ..LOOK
};

/// What git's commands that show changes have in common.
const DIFF: &str = "--stat --shortstat --numstat --dirstat --summary --name-only --name-status \
     --cached --staged --raw -p -u --patch --no-patch -s -w -b -a -z -q --quiet --exit-code --check \
     -W --find-renames --find-copies --find-copies-harder --no-renames --function-context \
     --cc -c -m --text --color --no-color --word-diff --color-words --color-moved \
     --ignore-all-space --ignore-space-change --ignore-space-at-eol --ignore-blank-lines \
     --ignore-cr-at-eol --minimal --patience --histogram --full-index --binary --abbrev \
     --no-prefix --relative --no-ext-diff --no-textconv --merge-base";
const DIFF_VALUES: &str = "-S -G";
const DIFF_JOINED: &str = "-U -M -C -B --stat --dirstat --diff-filter --unified --find-renames --find-copies \
     --word-diff --word-diff-regex --color --color-moved --color-words --abbrev \
     --inter-hunk-context --diff-algorithm --relative --format --pretty";

/// What git's commands that list commits have in common.
const LOG: &str = "-# -i -E -F -g --oneline --graph --decorate --no-decorate --all --branches \
     --tags --remotes --reverse --follow --merges --no-merges --first-parent --left-right \
     --left-only --right-only --cherry --cherry-pick --cherry-mark --topo-order --date-order \
     --abbrev-commit --no-abbrev-commit --boundary --ancestry-path --simplify-by-decoration \
     --full-history --all-match --invert-grep --not --no-walk --parents --walk-reflogs --source";
const LOG_VALUES: &str = "-n -L --max-count --skip --since --after --until --before --author \
     --committer --grep";
const LOG_JOINED: &str = "--date --decorate --glob --exclude --branches --tags --remotes";

/// Every known command. The first row that fits counts, so the harmless form of one stands first.
const KNOWN: &[Known] = &[
    Known { names: &["cd"], ..LOOK },
    // Of `printf` the reader lets only formats through that print their words.
    Known {
        names: &["echo", "true", "false", "printf"],
        flags: &[ANY],
        operands: Operands::Text,
        ..LOOK
    },
    Known { names: &["pwd"], flags: &["-L -P"], operands: Operands::None, ..LOOK },
    Known { names: &["sleep"], operands: Operands::Text, ..LOOK },
    Known {
        names: &["ls"],
        flags: &[
            "-1 -a -A -c -C -d -f -F -g -G -h -i -k -l -m -n -o -p -q -r -R -s -S -t -u -U -x \
                  --all --almost-all --classify --color --directory --group-directories-first \
                  --human-readable --inode --recursive --reverse --size",
        ],
        joined: &["--color --format --sort --time --time-style"],
        ..LOOK
    },
    Known {
        names: &["cat"],
        flags: &["-A -b -e -E -n -s -t -T -u -v --number --show-all"],
        ..LOOK
    },
    Known {
        names: &["head", "tail"],
        flags: &["-# -q -r -v --quiet --silent --verbose"],
        values: &["-c -n --bytes --lines"],
        ..LOOK
    },
    Known {
        names: &["wc"],
        flags: &["-c -l -L -m -w --bytes --chars --lines --max-line-length --words"],
        ..LOOK
    },
    Known {
        names: &["sort"],
        flags: &["-b -c -C -d -f -g -h -i -m -M -n -r -s -u -V -z --check --human-numeric-sort \
                  --ignore-case --numeric-sort --reverse --stable --unique --version-sort"],
        values: &["-k -t --field-separator --key"],
        ..LOOK
    },
    Known {
        names: &["uniq"],
        flags: &["-c -d -i -u --count --ignore-case --repeated --unique"],
        values: &["-f -s -w --skip-chars --skip-fields"],
        operands: Operands::OneFile,
        ..LOOK
    },
    Known {
        names: &["cut"],
        flags: &["-n -s -z --complement --only-delimited"],
        values: &["-b -c -d -f --bytes --characters --delimiter --fields"],
        joined: &["--output-delimiter"],
        ..LOOK
    },
    Known { names: &["fold"], flags: &["-b -s --bytes --spaces"], values: &["-w --width"], ..LOOK },
    Known {
        names: &["tr"],
        flags: &["-c -C -d -s --complement --delete --squeeze-repeats"],
        operands: Operands::Text,
        ..LOOK
    },
    Known {
        names: &["sed"],
        flags: &["-n -E -r --quiet --silent"],
        needs: "-n --quiet --silent",
        operands: Operands::Lines,
        ..LOOK
    },
    Known { names: &["find"], flags: &[ANY], operands: Operands::Tests, ..LOOK },
    Known {
        names: &["grep"],
        flags: &[
            "-# -a -b -c -E -F -G -h -H -i -I -l -L -n -o -P -q -r -s -v -w -x --byte-offset \
                  --color --colour --count --extended-regexp --files-with-matches \
                  --files-without-match --fixed-strings --ignore-case --invert-match \
                  --line-buffered --line-number --line-regexp --no-filename --no-messages \
                  --only-matching --perl-regexp --quiet --recursive --silent --text \
                  --with-filename --word-regexp",
        ],
        values: &["-A -B -C -e -m"],
        joined: &["--after-context --before-context --binary-files --color --colour --context \
                   --exclude --exclude-dir --include --max-count --regexp"],
        operands: Operands::Pattern,
        ..LOOK
    },
    Known {
        names: &["rg"],
        flags: &["-. -0 -a -c -F -H -i -I -l -n -N -o -p -P -q -s -S -u -U -v -w -x \
                  --case-sensitive --column --count --count-matches --files --files-with-matches \
                  --files-without-match --fixed-strings --heading --hidden --ignore-case \
                  --invert-match --json --line-number --line-regexp --multiline \
                  --multiline-dotall --no-config --no-filename --no-heading --no-ignore \
                  --no-ignore-vcs --no-line-number --no-messages --null --only-matching --passthru \
                  --pcre2 --pretty --quiet --smart-case --stats --text --trim --type-list \
                  --unrestricted --vimgrep --with-filename --word-regexp"],
        values: &["-A -B -C -e -E -g -j -m -M -r -t -T --after-context --before-context --color \
                   --colors --context --context-separator --encoding --engine --glob --iglob \
                   --max-columns --max-count --max-depth --max-filesize --regexp --replace --sort \
                   --sortr --threads --type --type-not"],
        operands: Operands::Pattern,
        ..LOOK
    },
    Known {
        names: &["git status"],
        flags: &["-s -b -v -u -z -uno -uall -unormal --short --branch --show-stash --porcelain \
                  --long --verbose --ignored --ahead-behind --no-ahead-behind --no-renames"],
        joined: &["--ignored --porcelain --untracked-files"],
        ..GIT
    },
    Known {
        names: &["git diff"],
        flags: &[DIFF],
        values: &[DIFF_VALUES],
        joined: &[DIFF_JOINED],
        operands: Operands::GitDiff,
        ..GIT
    },
    Known {
        names: &["git log", "git show", "git stash list", "git stash show"],
        flags: &[DIFF, LOG],
        values: &[DIFF_VALUES, LOG_VALUES],
        joined: &[DIFF_JOINED, LOG_JOINED],
        ..GIT
    },
    Known {
        names: &["git grep"],
        flags: &[
            "-# -a -c -E -F -G -h -H -i -I -l -L -n -o -p -P -q -v -w -W -z --cached --color \
                  --column --count --extended-regexp --files-with-matches --files-without-match \
                  --fixed-strings --full-name --function-context --heading --ignore-case \
                  --invert-match --line-number --name-only --no-color --null --only-matching \
                  --perl-regexp --quiet --show-function --text --word-regexp",
        ],
        values: &["-A -B -C -e -m --max-count --max-depth"],
        joined: &["--after-context --before-context --color --context"],
        operands: Operands::GitGrep,
        ..GIT
    },
    Known {
        names: &["git blame"],
        flags: &["-b -c -e -f -l -n -s -t -w --line-porcelain --porcelain --show-email \
                  --show-name --show-number"],
        values: &["-L"],
        joined: &["-C -M --abbrev --date --since"],
        operands: Operands::GitBlame,
        ..GIT
    },
    Known {
        names: &["git ls-files"],
        flags: &["-c -d -i -m -o -s -t -u -v -z --cached --deleted --directory --error-unmatch \
                  --exclude-standard --full-name --ignored --modified --others --stage --unmerged"],
        ..GIT
    },
    Known {
        names: &["git ls-tree"],
        flags: &["-d -l -r -t -z --abbrev --full-name --full-tree --long --name-only \
                  --name-status --object-only"],
        joined: &["--abbrev --format"],
        ..GIT
    },
    Known {
        names: &["git merge-base"],
        flags: &["-a --all --fork-point --independent --is-ancestor --octopus"],
        ..GIT
    },
    Known {
        names: &["git rev-parse"],
        flags: &["-q --abbrev-ref --absolute-git-dir --all --branches --git-common-dir --git-dir \
                  --is-bare-repository --is-inside-work-tree --is-shallow-repository --quiet \
                  --short --show-cdup --show-prefix --show-toplevel --symbolic-full-name --verify"],
        joined: &["--abbrev-ref --branches --path-format --short"],
        ..GIT
    },
    Known {
        names: &["git worktree list"],
        flags: &["-v -z --porcelain --verbose"],
        operands: Operands::None,
        ..GIT
    },
    // A name after it, and `git branch` makes that branch.
    Known {
        names: &["git branch"],
        flags: &["-a -i -r -v --all --contains --ignore-case --merged --no-color --no-column \
                  --no-merged --remotes --show-current --verbose"],
        values: &["--contains --merged --no-merged --points-at"],
        joined: &["--color --contains --format --merged --no-merged --points-at --sort"],
        operands: Operands::None,
        ..GIT
    },
    Known {
        names: &["git branch"],
        does: Does::Change,
        flags: &["-c -d -l -m -q -t --copy --delete --list --move --no-track --quiet --track"],
        joined: &["--track"],
        ..GIT
    },
    Known {
        names: &["git add"],
        does: Does::Change,
        flags: &["-A -f -n -N -u -v --all --dry-run --force --ignore-errors --intent-to-add \
                  --refresh --update --verbose"],
        joined: &["--chmod"],
        ..GIT
    },
    Known {
        names: &["git commit"],
        does: Does::Change,
        flags: &["-a -q -s -v --all --allow-empty --amend --dry-run --no-edit --quiet --signoff \
                  --verbose"],
        values: &["-m --message"],
        needs: "-m --message --no-edit",
        operands: Operands::None,
        ..GIT
    },
    Known {
        names: &["git switch"],
        does: Does::Swap,
        flags: &["-d -q -t --detach --guess --no-guess --no-overwrite-ignore --no-track --quiet \
                  --track"],
        values: &["-c --create --orphan"],
        joined: &["--track"],
        ..GIT
    },
    Known {
        names: &["git stash push", "git stash apply"],
        does: Does::Swap,
        flags: &["-a -k -q -S -u --all --include-untracked --index --keep-index --no-keep-index \
                  --quiet --staged"],
        values: &["-m --message"],
        ..GIT
    },
    Known {
        names: &["git stash"],
        does: Does::Swap,
        flags: &["-a -k -q -S -u --all --include-untracked --keep-index --no-keep-index --quiet \
                  --staged"],
        values: &["-m --message"],
        operands: Operands::None,
        ..GIT
    },
    Known {
        names: &["git merge"],
        does: Does::Swap,
        flags: &["-n -q -v --allow-unrelated-histories --autostash --commit --ff --ff-only \
                  --no-commit --no-edit --no-ff --no-overwrite-ignore --no-stat --quiet --quit \
                  --signoff --squash --stat --verbose"],
        values: &["-m"],
        ..GIT
    },
    Known {
        names: &["mkdir"],
        does: Does::Change,
        flags: &["-p -v --parents --verbose"],
        operands: Operands::Files(Access::Write),
        ..LOOK
    },
    Known { names: &["cargo build", "cargo check"], ..CARGO },
    Known {
        names: &["cargo test"],
        flags: &[CARGO_FLAGS, "--doc --no-run --no-fail-fast"],
        ..CARGO
    },
    Known {
        names: &["cargo clippy"],
        flags: &[CARGO_FLAGS, "--allow-dirty --allow-staged --fix --no-deps"],
        ..CARGO
    },
    Known { names: &["cargo fmt"], flags: &[CARGO_FLAGS, "--check"], ..CARGO },
    // A program of the project's own, whose options nobody here can know.
    Known { names: &["cargo xtask"], flags: &[ANY], ..CARGO },
    Known {
        names: &["npm test", "npm run test", "pnpm test"],
        does: Does::Build,
        flags: &["-s -ws --if-present --silent --workspaces"],
        values: &["-w --workspace"],
        operands: Operands::Own,
        ..LOOK
    },
    Known {
        names: &["pytest", "python -m pytest", "python3 -m pytest", "uv run pytest"],
        does: Does::Build,
        flags: &["-l -q -s -v -x --co --collect-only --exitfirst --failed-first --ff \
                  --last-failed --lf --no-header --no-summary --quiet --showlocals --sw --verbose"],
        values: &["-k -m -n -r --color --deselect --durations --ignore --maxfail --tb"],
        operands: Operands::Own,
        ..LOOK
    },
    Known {
        names: &["go test"],
        does: Does::Build,
        flags: &["-benchmem -cover -failfast -json -race -short -v"],
        values: &["-bench -benchtime -count -cpu -list -parallel -run -shuffle -skip -tags \
                   -timeout -vet"],
        operands: Operands::Own,
        ..LOOK
    },
    Known {
        names: &["dotnet build", "dotnet test"],
        does: Does::Build,
        flags: &["--no-build --no-incremental --no-restore --nologo"],
        values: &["-c -f -v --configuration --filter --framework --verbosity"],
        operands: Operands::Own,
        ..LOOK
    },
];

/// `find`'s tests that only look and take no word, and those that take one.
const FIND: &[&str] =
    &["( ) ! , -a -and -o -or -not -true -false -print -print0 -ls -prune -quit \
     -empty -executable -readable -writable -mount -xdev -nouser -nogroup"];
const FIND_VALUES: &[&str] = &["-name -iname -path -ipath -wholename -iwholename -regex -iregex \
     -type -size -maxdepth -mindepth -mtime -mmin -atime -amin -ctime -cmin -newermt -perm -user \
     -group -links -inum -printf"];

/// What `command` does, when it is known.
pub(crate) fn usage(command: &Command) -> Option<Usage> {
    let program = command.program.text.as_str();
    // On Windows these are batch files, so `cmd.exe` reads their words a second time.
    let batch = matches!(program, "npm" | "pnpm");
    let plain = |c: char| c.is_ascii_alphanumeric() || "_./:=@,+-".contains(c);
    if batch && !command.args.iter().all(|word| word.text.chars().all(plain)) {
        return None;
    }
    // An option of git's own that sets something stays in front, and no name fits that.
    let args = Git::of(command).map_or(command.args.as_slice(), |git| git.words);
    KNOWN.iter().find_map(|known| {
        let words = known.names.iter().find_map(|name| after(name, program, args))?;
        known.usage(words)
    })
}

/// Every name in the table, so that a test can try them all.
#[cfg(test)]
pub(crate) fn names() -> impl Iterator<Item = &'static str> {
    KNOWN.iter().flat_map(|known| known.names).copied()
}

/// The words after `name`, when `program` and its `args` begin with it.
fn after<'a>(name: &str, program: &str, args: &'a [Word]) -> Option<&'a [Word]> {
    let mut parts = name.split(' ');
    parts.next().filter(|first| *first == program)?;
    parts.try_fold(args, |args, part| {
        args.split_first().filter(|(word, _)| word.text == part).map(|(_, rest)| rest)
    })
}

fn has(lists: &[&str], name: &str) -> bool {
    lists.iter().flat_map(|list| list.split(' ')).any(|one| one == name)
}

impl Known {
    /// What it does with `words`, those after the name; none when this row does not fit them.
    fn usage(&self, words: &[Word]) -> Option<Usage> {
        let (mut left, mut operands, mut given) = (words, None, Vec::new());
        while let [word, rest @ ..] = left {
            let text = word.text.as_str();
            if !text.starts_with('-') || text == "-" || has(self.flags, ANY) {
                operands.get_or_insert(left);
                left = rest;
            } else if text == "--" {
                operands.get_or_insert(rest);
                break;
            } else {
                left = rest.get(self.option(text, !rest.is_empty(), &mut given)?..)?;
            }
        }
        if !self.needs.is_empty() && !given.iter().any(|name| has(&[self.needs], name)) {
            return None;
        }
        let operands = operands.unwrap_or_default();
        let opens_conflicts =
            self.operands == Operands::GitDiff && opens_conflicts(words, operands, &given);
        let paths = self.operands(operands, &given)?;
        Some(Usage { does: self.does, opens_conflicts, paths })
    }

    /// Reads the option `text`, after which there are `more` words or none, and adds its name to
    /// `given`. Returns how many words after it are its value; none when it may not be there.
    fn option(&self, text: &str, more: bool, given: &mut Vec<String>) -> Option<usize> {
        let (name, joined) = text.split_once('=').map_or((text, false), |(name, _)| (name, true));
        if SHOWS.contains(&name) && checks_a_signature(text) {
            return None;
        }
        let words = if joined && (has(self.values, name) || has(self.joined, name)) {
            0
        } else if !joined && more && has(self.values, name) {
            1
        } else if !joined && has(self.flags, name) {
            0
        } else {
            return self.cluster(text, given);
        };
        given.push(name.to_owned());
        Some(words)
    }

    /// Reads short options that stand together, of which the last may take a value: `-rn`, `-n5`.
    fn cluster(&self, text: &str, given: &mut Vec<String>) -> Option<usize> {
        let letters = text.strip_prefix('-').filter(|letters| !letters.starts_with('-'))?;
        if letters.chars().all(|c| c.is_ascii_digit()) {
            return has(self.flags, "-#").then_some(0);
        }
        let mut letters = letters.chars();
        while let Some(letter) = letters.next() {
            let name = format!("-{letter}");
            let last = letters.as_str().is_empty();
            let (value, joined) = (has(self.values, &name), has(self.joined, &name));
            let flag = has(self.flags, &name);
            given.push(name);
            if value && last {
                return Some(1);
            }
            if value || joined {
                return Some(0);
            }
            if !flag {
                return None;
            }
        }
        Some(0)
    }

    /// The files that `words` name, from the first that is no option to the end.
    fn operands(&self, words: &[Word], given: &[String]) -> Option<Vec<(Access, Word)>> {
        let files = |words: &[Word], access| named(words, access, |word| word.text != "-");
        // The words after a pattern, which stands first unless an option gave it.
        let is_given = given.iter().any(|name| has(&["-e --regexp --files --type-list"], name));
        let after = words.get(usize::from(!is_given)..).unwrap_or_default();
        match self.operands {
            Operands::None => words.is_empty().then(Vec::new),
            Operands::Text => Some(Vec::new()),
            Operands::Files(access) => Some(files(words, access)),
            Operands::OneFile => (words.len() < 2).then(|| files(words, Access::Read)),
            Operands::Pattern => Some(files(after, Access::Read)),
            Operands::Lines => {
                let (script, rest) = words.split_first()?;
                prints_lines(&script.text).then(|| files(rest, Access::Read))
            }
            Operands::Tests => tests(words).map(|folders| files(folders, Access::Read)),
            Operands::Git if self.does != Does::Look => {
                Some(named(words, Access::Either, leads_out))
            }
            Operands::Git => Some(named(words, Access::Read, leads_out)),
            Operands::GitDiff => compared(words),
            Operands::GitBlame => Some(named(words, Access::Read, has_folder)),
            Operands::GitGrep => {
                // Between the pattern and a `--` git takes every word for a commit, or ends.
                let end = after.iter().position(|word| word.text == "--").unwrap_or_default();
                let mut commits = after.iter().take(end);
                let in_commits = end > 0 && !is_given && !commits.any(|c| c.text.starts_with('-'));
                let is_stored = in_commits || given.iter().any(|name| name == "--cached");
                is_stored.then(|| named(after, Access::Read, leads_out))
            }
            Operands::Own => {
                let named = any_of(words).into_iter();
                Some(named.map(|(access, word)| (access, file_of(&word))).collect())
            }
        }
    }
}

/// Those of `words` that are paths by `is_path`.
fn named(words: &[Word], access: Access, is_path: fn(&Word) -> bool) -> Vec<(Access, Word)> {
    words.iter().filter(|word| is_path(word)).map(|word| (access, word.clone())).collect()
}

fn leads_out(word: &Word) -> bool {
    word.home || leaves(&word.text)
}

/// Whether a link may stand on the way to the file that `word` names. One in its last place is no
/// harm: git shows only where it leads.
fn has_folder(word: &Word) -> bool {
    leads_out(word) || word.text.contains('/')
}

/// The files that `git diff` may open for `words`: one with a `/`, since `main:a/b` can be a path
/// as well. Two of them it may compare as `diff` does, so each is a path as it stands. It does when
/// one leads out of the folder (with `/tmp/a keys` it opens `keys/a`), and when it uses no
/// repository, as after `mkdir objects refs && echo 'ref: x' > HEAD`. None when a word says by a
/// `:` how git is to read it, `:(top)a/b`, unless it leaves a path out.
fn compared(words: &[Word]) -> Option<Vec<(Access, Word)>> {
    let leaves_out =
        |word: &Word| [":!", ":^", ":(exclude)"].iter().any(|out| word.text.starts_with(out));
    if words.iter().any(|word| word.text.starts_with(':') && !leaves_out(word)) {
        return None;
    }
    let are_files = words.len() > 1;
    let opened = words.iter().filter(|word| are_files || has_folder(word) && !leaves_out(word));
    Some(opened.map(|word| (Access::Read, word.clone())).collect())
}

/// Whether a `git diff` with the words `words`, of which `given` are its options and `operands`
/// start at the first that is none, prints a file in conflict from the folder. It does not when it
/// looks at what is stored, compares with a commit, or tells no more than names and numbers. What
/// stands before a `--` is a commit, and so is `HEAD`; any other word may be a path.
fn opens_conflicts(words: &[Word], operands: &[Word], given: &[String]) -> bool {
    let any = |names| given.iter().any(|name| has(&[names], name));
    let dashes = |words: &[Word]| words.iter().position(|word| word.text == "--");
    let has_commit = dashes(operands).map_or_else(
        || dashes(words).is_none() && operands.first().is_some_and(|word| word.text == "HEAD"),
        |at| at > 0,
    );
    let is_short = any(SHORT) && !any("-p -u -U --patch --unified --binary");
    !has_commit && !is_short && !any("--cached --staged")
}

/// The options with which `git diff` prints nothing of a file, unless another asks for it.
const SHORT: &str = "-s --check --dirstat --name-only --name-status --no-patch --numstat --quiet \
     --raw --shortstat --stat --summary";

/// The options by which git is told what to show of a commit or a branch.
const SHOWS: &[&str] = &["--format", "--pretty", "--sort"];

/// Whether one of these wants to know who signed: `%G?`, `%+GS`, `%(signature)`, or sorted by it.
/// Git asks `gpg`, which may look the signer's key up on a server that the signature names.
fn checks_a_signature(text: &str) -> bool {
    let mut fields = text.split('%').skip(1);
    text.contains("signature")
        || fields.any(|field| field.trim_start_matches(['+', '-', ' ']).starts_with('G'))
}

/// Whether a `sed` script only prints lines by their numbers: `5p`, `1,40p`, `1,5p;$p`.
fn prints_lines(script: &str) -> bool {
    let line =
        |text: &str| text == "$" || !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    script.split(';').all(|print| {
        let lines = print.strip_suffix('p');
        lines.is_some_and(|lines| lines.splitn(2, ',').all(line))
    })
}

/// The folders before the tests of a `find` that only looks.
fn tests(words: &[Word]) -> Option<&[Word]> {
    let is_test = |word: &Word| word.text.starts_with(['-', '(', ')', '!', ',']);
    let (folders, tests) = words.split_at(words.iter().position(is_test).unwrap_or(words.len()));
    let mut tests = tests.iter();
    while let Some(word) = tests.next() {
        if has(FIND_VALUES, &word.text) {
            tests.next()?;
        } else if !has(FIND, &word.text) {
            return None;
        }
    }
    Some(folders)
}

/// The file in a word for the project's own program: `tests/x.py` in `tests/x.py::test_a`, and the
/// folder in Go's `./...`. The whole word, when what follows would lead on to somewhere else.
fn file_of(word: &Word) -> Word {
    let text = word.text.as_str();
    let cut = text.split_once("::").or_else(|| text.split_once("..."));
    let text = match cut {
        Some((file, rest)) if !leaves(rest) => file,
        _ => text,
    };
    let here = text.is_empty() && !word.home;
    Word { text: if here { "." } else { text }.to_owned(), home: word.home }
}
