//! A shell line (BUILD.md section 2.12, "Shell commands" and "Git runs code too"): each command by
//! the table of known ones, or by what its name says it plainly is; the repository of every git
//! command; and where a path may lead once another commit's files are in place.

use eileen_contracts::core_io::{GitFact, PathClass};
use serde_json::Value;

use super::{Call, Found, Why};
use crate::shell::known::{self, Does};
use crate::shell::{self, Access, Command, Git, Line, Mark, Unclear, Word, program};

/// Commands that change a security setting, or give out what one guards.
const SECURITY: &str = "bcdedit csrutil dscl dseditgroup fdesetup firewall-cmd icacls ip6tables \
     iptables netsh nft pfctl reg secedit security setenforce spctl takeown tccutil ufw visudo";

/// Commands that take the rights of another user.
const RIGHTS: &str = "doas gsudo pkexec run0 runas runuser su sudo sudoedit";

/// Commands that run what their words or their input say, whatever the words are.
const RUNNERS: &str = "ash awk bash busybox cmd command csh dash env expect fish gawk ionice ksh \
     mawk nawk nice nohup parallel powershell pwsh script setsid sh stdbuf tcsh time timeout tmux \
     watch wsl xargs zsh";

/// Programs that do so with one of these: a letter of a short option, or a whole word.
const RUNNERS_WITH: &[(&str, &str, &str)] = &[
    ("find", "", "-exec -execdir -ok -okdir"),
    ("git", "", "--exec -x filter-branch foreach run"),
    ("python pypy", "c", ""),
    ("node bun deno", "ep", "--eval --print"),
    ("perl ruby lua osascript", "eE", ""),
    ("php", "rBRE", "--run"),
];

/// Commands that use the network: programs, and subcommands of programs.
const NETWORK: &str = "aria2c, aws, az, curl, dig, ftp, gcloud, gh, glab, host, http, https, nc, \
     ncat, netcat, nslookup, ping, rclone, rsync, scp, sftp, ssh, telnet, wget, \
     git push, git fetch, git pull, git clone, git remote add, git remote update, git submodule, \
     git ls-remote, git lfs, \
     npm install, npm i, npm ci, npm add, npm update, npm publish, npm exec, npm audit, npx, \
     pnpm install, pnpm i, pnpm add, pnpm update, pnpm publish, pnpm exec, pnpm dlx, yarn, \
     bun install, bun add, bun x, bunx, \
     pip install, pip download, python pip install, pipx, uv add, uv sync, uv pip, uv tool, uvx, \
     poetry install, poetry add, conda install, gem install, bundle install, composer install, \
     cargo install, cargo publish, cargo add, cargo update, cargo fetch, cargo search, \
     go get, go install, go mod, dotnet restore, dotnet add, dotnet tool, docker pull, docker push, \
     brew, apt, apt-get, dnf, yum, pacman, zypper, snap, flatpak, winget, choco, scoop";

/// Those that put files in place which somebody else made, links among them: programs, and the
/// words of which one has to be there.
const BRINGS: &[(&str, &str)] =
    &[("gh glab", "checkout clone co sync"), ("git", "clone pull submodule"), ("rsync", "")];

/// How many commands deep a command that another one starts is looked for.
const DEPTH: u8 = 3;

/// Reads the line of a `Bash` call and finds out what it is, but for where its paths lead. Returns
/// its marks, by whose names the facts about them go.
pub(super) fn line(call: &Call<'_>, found: &mut Found) -> Vec<Mark> {
    let Some(text) = call.input.get("command").and_then(Value::as_str) else {
        found.unseen(Why::Field, "command");
        return Vec::new();
    };
    if !call.here.reads_as_judged {
        found.unseen(Why::OldCli, text);
    }
    // It goes on while later calls change where its paths lead, and what a build runs.
    if call.input.get("run_in_background") == Some(&Value::Bool(true)) {
        found.unseen(Why::Unclear(Unclear::Background), text);
    }
    let (line, doubts) = match shell::bash_as_meant(text) {
        Ok(read) => read,
        Err(why) => {
            found.unseen(Why::Unclear(why), text);
            return Vec::new();
        }
    };
    for doubt in doubts {
        found.unseen(Why::Unclear(doubt), text);
    }
    // A `cd` before it leaves a command alone: it says where the command runs, and that is marked.
    let alone = line.commands.iter().filter(|command| !is_cd(command)).count() < 2;
    for (command, index) in line.commands.iter().zip(0..) {
        one(command, alone, call, found);
        if Git::of(command).is_some() {
            repository(index, command, call, found);
        }
    }
    let marks = line.marks();
    for mark in &marks {
        if !call.paths.iter().any(|fact| fact.arg == mark.name) {
            found.unplaced(&shown(&mark.path), mark.access);
        }
    }
    after_a_swap(&line, &marks, found);
    marks
}

fn is_cd(command: &Command) -> bool {
    !command.program.home && command.program.text == "cd"
}

/// What one command is, by itself.
fn one(command: &Command, alone: bool, call: &Call<'_>, found: &mut Found) {
    let refused = refused(&command.program, &command.args, DEPTH);
    if let Some((why, name)) = &refused {
        found.because(*why, name);
    }
    if let Some(usage) = known::usage(command) {
        // That it changes the folder it works in, the mark of that folder says.
        match usage.does {
            Does::Build if call.taint.untrusted_seen() => {
                found.because(Why::RunsProject, &written(command));
            }
            // With git-lfs, the files it puts in place come from where the repository says.
            Does::Swap => found.web(call, &written(command)),
            Does::Look | Does::Change | Does::Build => {}
        }
        return;
    }
    found.private_read = true;
    let name = command.name();
    if let Some(git) = Git::of(command) {
        let first = git.words.first().map(|word| word.text.as_str());
        if let Some(sets) = git.sets.or_else(|| first.filter(|first| *first == "config")) {
            return found.because(Why::GitSetting, sets);
        }
        let has_better = match (first, git.words.get(1).map(|word| word.text.as_str())) {
            (Some("checkout"), _) => Some(Why::Checkout),
            (Some("grep"), _) => Some(Why::GitGrep),
            (Some("stash"), Some("pop")) => Some(Why::StashPop),
            _ => None,
        };
        if let Some(why) = has_better {
            return found.because(why, &written(command));
        }
    }
    if runs_others(&name, &command.args) {
        found.because(Why::RunsOthers, &name);
    } else if uses_network(command) {
        found.because(Why::Network, &written(command));
    } else if refused.is_none() {
        let why = if alone { Why::UnknownCommand } else { Why::UnknownAmongOthers };
        found.because(why, &written(command));
    }
}

/// The words of `command` with a blank between them, as data to show.
fn written(command: &Command) -> String {
    command.words().map(shown).collect::<Vec<_>>().join(" ")
}

fn shown(word: &Word) -> String {
    format!("{}{}", if word.home { "~" } else { "" }, word.text)
}

/// Whether `list` holds `name`, or `name` without the version at its end (`python3.12`).
fn lists(list: &str, name: &str) -> bool {
    let bare = name.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
    list.split_whitespace().any(|one| one == name || one == bare)
}

/// Whether the program `name` runs what its words `args` or its input say.
fn runs_others(name: &str, args: &[Word]) -> bool {
    lists(RUNNERS, name)
        || RUNNERS_WITH.iter().any(|(names, letters, words)| {
            let asks = |word: &Word| {
                let short = word.text.strip_prefix('-').filter(|rest| !rest.starts_with('-'));
                let option = word.text.split('=').next().unwrap_or_default();
                short.is_some_and(|rest| rest.contains(|c| letters.contains(c)))
                    || words.split_whitespace().any(|one| one == option)
            };
            lists(names, name) && args.iter().any(asks)
        })
}

/// The command, and why it is refused, when `word` with `args` changes a security setting or takes
/// other rights, or plainly starts a command that does. Only where it stands as a command: `grep
/// sudo x` and `xargs grep security` name it and no more.
fn refused(word: &Word, args: &[Word], depth: u8) -> Option<(Why, String)> {
    let name = program(word);
    for (names, why) in [(SECURITY, Why::SecuritySetting), (RIGHTS, Why::OtherRights)] {
        if lists(names, &name) {
            return Some((why, name));
        }
    }
    if depth == 0 || !runs_others(&name, args) {
        return None;
    }
    // A line of its own in one word: `bash -c 'sudo x'`.
    let lines = args.iter().filter(|word| word.text.contains([' ', '\n', '\t']));
    let inside = lines
        .filter_map(|word| shell::bash_as_meant(&word.text).ok())
        .flat_map(|(line, _)| line.commands)
        .find_map(|command| refused(&command.program, &command.args, depth - 1));
    if inside.is_some() {
        return inside;
    }
    // The first word that may be a program's name: `nohup sudo x`, `find . -exec sudo x`.
    let exec = |word: &Word| ["-exec", "-execdir", "-ok", "-okdir"].contains(&word.text.as_str());
    let args = args.get(args.iter().position(exec).map_or(0, |at| at + 1)..)?;
    let start = args.iter().position(|word| {
        let digit = word.text.starts_with(|c: char| c.is_ascii_digit());
        !digit && !word.text.starts_with('-') && !word.text.contains('=')
    })?;
    let (word, args) = args.get(start..)?.split_first()?;
    refused(word, args, depth - 1)
}

/// Whether `command`, its options left out, begins like one of [`NETWORK`].
fn uses_network(command: &Command) -> bool {
    let name = command.name();
    let args = Git::of(command).map_or(command.args.as_slice(), |git| git.words);
    NETWORK.split(", ").any(|known| {
        let mut words = args.iter().map(|word| word.text.as_str()).filter(|w| !w.starts_with('-'));
        let mut parts = known.split(' ');
        parts.next().is_some_and(|program| lists(program, &name))
            && parts.all(|part| words.next() == Some(part))
    })
}

/// Whether `command` is one of [`BRINGS`].
fn brings(command: &Command) -> bool {
    let name = command.name();
    let has = |words: &str| command.args.iter().any(|word| lists(words, &word.text));
    BRINGS.iter().any(|(names, words)| lists(names, &name) && (words.is_empty() || has(words)))
}

/// "Git runs code too": what the repository of the git command at `index` makes of it.
fn repository(index: u16, command: &Command, call: &Call<'_>, found: &mut Found) {
    let facts = || call.repositories.iter().filter(|fact| fact.command == index);
    if (0..).zip(&command.folders).any(|(number, _)| facts().all(|fact| fact.folder != number)) {
        found.unseen(Why::NoRepository, &written(command));
    }
    // Every command that changes something runs hooks: `git add` runs `post-index-change`, `git
    // branch` `reference-transaction`. One that only looks runs none, since a worker's environment
    // keeps `git status` and `git diff` from refreshing the index on the way.
    let hooks = known::usage(command).is_some_and(|usage| usage.does != Does::Look);
    let tainted = call.taint.untrusted_seen();
    for fact in facts() {
        if tainted && fact.has_hooks && hooks {
            found.because(Why::Hooks, &written(command));
        }
        // `python3 -m nbstripout` as a filter runs a module that the job may have written, and
        // nearly every command that looks at a file runs it.
        if tainted && fact.names_programs {
            found.because(Why::NamedProgram, &written(command));
        }
        if !fact.job_repo {
            let ours = lies_in_the_jobs_folders(fact, call);
            found.private_read |= !ours;
            if tainted || !ours {
                found.because(Why::OtherRepository, fact.git_dir.get());
            }
        }
    }
}

/// Whether a path of the call that is in the job's folders holds the git directory of `fact`. If
/// none does, the repository may be one around them, with files that are not the job's.
fn lies_in_the_jobs_folders(fact: &GitFact, call: &Call<'_>) -> bool {
    let ours = |class| {
        use PathClass::{JobFolder, JobTemp, ProgramSettings};
        matches!(class, JobFolder | JobTemp | ProgramSettings)
    };
    call.paths.iter().filter(|path| ours(path.class)).any(|path| {
        let below = fact.git_dir.get().strip_prefix(path.canonical.get().as_str());
        below.is_some_and(|rest| rest.starts_with(['/', '\\']))
    })
}

/// A command that puts another commit's files in place may put links there. The paths were looked
/// up before the line runs, so from its pipeline on, every one but the folder the shell is in
/// already may lead somewhere else, and so may a file in conflict, which `git diff` opens without
/// being told its name. A build is left out: it runs the project's own code anyway.
fn after_a_swap(line: &Line, marks: &[Mark], found: &mut Found) {
    let does = |command: &Command| known::usage(command).map(|usage| usage.does);
    let swaps = |command: &Command| {
        does(command).map_or_else(|| brings(command), |does| does == Does::Swap)
    };
    let Some(at) = line.commands.iter().position(swaps) else {
        return;
    };
    let pipeline = |index: usize| {
        let before = line.commands.iter().take(index + 1);
        before.filter(|command| command.joined != shell::Joined::Pipe).count()
    };
    let later = |index: usize| pipeline(index) >= pipeline(at);
    let here = line.commands.get(at).map(|command| command.folders.as_slice()).unwrap_or_default();
    for mark in marks.iter().filter(|mark| mark.command != at && later(mark.command)) {
        let build = line.commands.get(mark.command).and_then(does) == Some(Does::Build);
        let stays = mark.path.text == "." && here.contains(&mark.folder);
        if !build && !stays {
            found.unplaced(&shown(&mark.path), mark.access);
        }
    }
    for (_, command) in (0..).zip(&line.commands).filter(|(index, _)| later(*index)) {
        if known::usage(command).is_some_and(|usage| usage.opens_conflicts) {
            found.unplaced(&written(command), Access::Read);
        }
    }
}
