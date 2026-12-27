//! What a person reads of a verdict, and an agent hears of it: a name and a sentence for every rule.
//!
//! Eileen's words come first. What the worker wrote comes last, in quotes that nothing in it can
//! end, with every line break and every character that nobody sees written out. So no piece of a
//! call passes for a sentence of Eileen's.
//!
//! The person has the whole call beside the sentence. The agent can do something about it: of a
//! line that only a shell can read, it hears what is in the way, and of a part that it can write so
//! that less is in doubt, how ([`Verdict::rewrite`]).

use eileen_contracts::ids::{Personal, Untrusted};
use eileen_contracts::jobs::Tier;

use super::{MAX_ABOUT, Reason, Verdict, Why, Wipe, Wiped};
use crate::shell::{Access, Unclear};

/// What an agent is told to write for a part of a line that would be asked about: something that
/// passes, or that has a better question.
const REWRITES: &[(Why, &str)] = &[
    (
        Why::Unclear(Unclear::BareAssignment),
        "Write `'a=b'` for `a=b` after a command: without quotes it can be a variable.",
    ),
    (
        Why::Unclear(Unclear::BareFolder),
        "Write `cd ./x` for `cd x`: a bare name can lead to another folder.",
    ),
    (
        Why::Checkout,
        "Write `git switch` for a branch or a commit (with `--detach`), and `git restore` for \
         files: `git checkout` does not say which of them it means.",
    ),
    (
        Why::GitGrep,
        "Write `rg` for `git grep`, which opens files behind links too. What git has stored you \
         can search: `git grep --cached x`, or `git grep x main -- src`.",
    ),
    (
        Why::StashPop,
        "Write `git stash apply` for `git stash pop`, which takes a stash of the user's away when \
         nothing was stashed before it.",
    ),
];

impl Verdict {
    /// How the agent can write the call so that less of it is in doubt, unless something in it is
    /// refused anyway. Whoever would ask the user refuses it with these words instead. Written so,
    /// it passes, or it is asked about with a better question.
    #[must_use]
    pub fn rewrite(&self) -> Option<String> {
        if self.tier >= Tier::Blocked || self.reaches_eileen {
            return None;
        }
        let is_there = |why: Why| self.reasons.iter().any(|reason| reason.why == why);
        let hints = REWRITES.iter().filter(|(why, _)| is_there(*why)).map(|(_, words)| *words);
        let hints: Vec<_> = hints.collect();
        (!hints.is_empty()).then(|| hints.join(" "))
    }
}

impl Why {
    /// The name of the rule, for a record, or for whoever has words of their own for it.
    #[must_use]
    pub const fn rule(self) -> &'static str {
        match self {
            Self::EileenData => "eileen_data",
            Self::VendorSignIn => "vendor_sign_in",
            Self::Credential => "credential",
            Self::BrowserProfile => "browser_profile",
            Self::Snapshot => "snapshot",
            Self::VendorFolder => "vendor_folder",
            Self::SecuritySetting => "security_setting",
            Self::OtherRights => "other_rights",
            Self::Subagent => "subagent",
            Self::NotItsTool => "not_its_tool",
            Self::Unclear(_) => "unclear",
            Self::OldCli => "old_cli",
            Self::PowerShell => "powershell",
            Self::Field => "field",
            Self::SandboxOff => "sandbox_off",
            Self::Unplaced => "unplaced",
            Self::GitInternals => "git_internals",
            Self::ProgramSettings => "program_settings",
            Self::GitSetting => "git_setting",
            Self::NoRepository => "no_repository",
            Self::Checkout => "checkout",
            Self::GitGrep => "git_grep",
            Self::StashPop => "stash_pop",
            Self::MayWrite => "may_write",
            Self::RunsOthers => "runs_others",
            Self::UnknownAmongOthers => "unknown_among_others",
            Self::Outside(_) => "outside",
            Self::Toolchain => "toolchain",
            Self::Hooks => "hooks",
            Self::NamedProgram => "named_program",
            Self::OtherRepository => "other_repository",
            Self::RunsProject => "runs_project",
            Self::Network => "network",
            Self::WebAfterPrivate => "web_after_private",
            Self::UnknownCommand => "unknown_command",
            Self::EileenTool => "eileen_tool",
            Self::OtherServer => "other_server",
        }
    }

    /// What the rule says of a call, in one sentence.
    #[must_use]
    pub const fn words(self) -> &'static str {
        match self {
            Self::EileenData => "It uses Eileen's own files.",
            Self::VendorSignIn => "It uses the file with an AI vendor's sign-in.",
            Self::Credential => "It uses a store of passwords, keys or tokens.",
            Self::BrowserProfile => "It uses a browser's cookies and passwords.",
            Self::Snapshot => "It changes the skills that Eileen gave the agent.",
            Self::VendorFolder => {
                "It changes what other sessions of an AI tool load when they start."
            }
            Self::SecuritySetting => "It changes a security setting, or reads what one guards.",
            Self::OtherRights => "It takes the rights of another user.",
            Self::Subagent => "It starts another agent.",
            Self::NotItsTool => "It is a tool that the agent does not have.",
            Self::Unclear(what) => unclear(what),
            Self::OldCli => {
                "This Claude Code is too old to be sure that the line runs as Eileen read it."
            }
            Self::PowerShell => "Eileen cannot read PowerShell.",
            Self::Field => "It has a part that Eileen does not know.",
            Self::SandboxOff => "It asks to run outside the sandbox.",
            Self::Unplaced => "Eileen cannot tell where this path leads.",
            Self::GitInternals => "It may change what git keeps for itself.",
            Self::ProgramSettings => {
                "It may change settings from which a program starts by itself later."
            }
            Self::GitSetting => "It sets which configuration, repository or program git uses.",
            Self::NoRepository => "Eileen cannot tell which repository this git command uses.",
            Self::Checkout => {
                "It goes to a branch or throws away what was written into a file, and its words do \
                 not say which."
            }
            Self::GitGrep => "It prints from files behind links too, which can lead anywhere.",
            Self::StashPop => "It takes a stash away, which can be one of the user's.",
            Self::MayWrite => {
                "Eileen does not know what this does to a place that nothing may change."
            }
            Self::RunsOthers => "It runs whatever its words or its input say.",
            Self::UnknownAmongOthers => "Eileen does not know this one of its commands.",
            Self::Outside(access) => outside(access),
            Self::Toolchain => "It changes a folder with programs that builds use.",
            Self::Hooks => "It runs the repository's hooks, which the agent may have written.",
            Self::NamedProgram => {
                "It may run a program that the repository's settings name, which the agent may \
                 have written."
            }
            Self::OtherRepository => "It uses a repository that is not the agent's.",
            Self::RunsProject => "It runs the project's code, which the agent may have written.",
            Self::Network => "It uses the network.",
            Self::WebAfterPrivate => {
                "It could tell the web what the agent read outside its folder."
            }
            Self::UnknownCommand => "Eileen does not know this command.",
            Self::EileenTool => "It is a tool of Eileen's that needs a yes.",
            Self::OtherServer => "It is a tool of another program.",
        }
    }
}

const fn outside(access: Access) -> &'static str {
    match access {
        Access::Read => "It reads outside the agent's folder.",
        Access::Write => "It writes outside the agent's folder.",
        Access::Either => "It may read or write outside the agent's folder.",
    }
}

/// The sentence about a line that only a shell can read, because of what is named here.
macro_rules! only_a_shell {
    ($what:literal) => {
        concat!("Only a shell can tell what this line does, because of ", $what, ".")
    };
}

const fn unclear(what: Unclear) -> &'static str {
    match what {
        Unclear::NoCommand => only_a_shell!("a place where a command is missing"),
        Unclear::Dollar => only_a_shell!("a $ that a shell fills in"),
        Unclear::Backquote => only_a_shell!("a backquote"),
        Unclear::Parenthesis => only_a_shell!("a parenthesis outside quotes"),
        Unclear::Brace => only_a_shell!("a { or } outside quotes"),
        Unclear::Pattern => only_a_shell!("a *, ?, [ or ] outside quotes"),
        Unclear::Exclamation => only_a_shell!("a ! outside single quotes"),
        Unclear::Hash => only_a_shell!("a # outside quotes"),
        Unclear::Backslash => only_a_shell!("a backslash that not every shell reads alike"),
        Unclear::Background => {
            "It goes on in the background, while later calls can change what it reads and runs."
        }
        Unclear::PipeBoth => only_a_shell!("a |&"),
        Unclear::CaseEnd => only_a_shell!("a ;;"),
        Unclear::HereDocument => only_a_shell!("a text given with <<"),
        Unclear::ProcessSubstitution => only_a_shell!("a <( or >("),
        Unclear::Redirection => only_a_shell!("a redirection that not every shell reads alike"),
        Unclear::Keyword => only_a_shell!("a word of the shell's own, such as if or for"),
        Unclear::Assignment => only_a_shell!("a NAME=value, which sets a variable"),
        Unclear::BareAssignment => {
            only_a_shell!("a NAME=value without quotes, which may set a variable")
        }
        Unclear::Name => only_a_shell!("a command's name that not every shell reads alike"),
        Unclear::Expansion => only_a_shell!("a ~, ^, = or ... that not every shell reads alike"),
        Unclear::QuotedTwice => only_a_shell!("two quoted pieces with nothing between them"),
        Unclear::Unfinished => only_a_shell!("a quote that does not end"),
        Unclear::Control => only_a_shell!("a character that nobody can see"),
        Unclear::NotAscii => only_a_shell!("a character outside ASCII that is not in quotes"),
        Unclear::Builtin => {
            only_a_shell!("a command of the shell's own, which can change what comes after it")
        }
        Unclear::Folder => only_a_shell!("a cd that nobody else can follow"),
        Unclear::BareFolder => only_a_shell!("a cd to a bare name, which can lead elsewhere"),
        Unclear::TooMuch => only_a_shell!("its length"),
    }
}

impl Reason {
    /// The rule's sentence with the piece of the call it is about, as one line of text. It is
    /// personal, since the piece may be a path.
    #[must_use]
    pub fn sentence(&self) -> Personal<String> {
        sentence(self.why.words(), &self.about)
    }
}

impl Wipe {
    /// The name of the rule about wiping, as [`Why::rule`] gives those of the others.
    pub const RULE: &'static str = "wipe";

    /// What the rule says of a call, in one sentence.
    #[must_use]
    pub const fn words(&self) -> &'static str {
        match (self.what, self.if_empty) {
            (Wiped::Home, false) => {
                "It deletes the home folder, a folder that holds it, or all that is in one of them."
            }
            (Wiped::Home, true) => {
                "It deletes the home folder, a folder that holds it, or all that is in one of \
                 them, if a variable or a command's output in it is empty."
            }
            (Wiped::Drive, false) => "It deletes all that is on a drive.",
            (Wiped::Drive, true) => {
                "It deletes all that is on a drive, if a variable or a command's output in it is \
                 empty."
            }
            (Wiped::Disk, _) => "It formats or erases a disk.",
            (Wiped::Fingers, _) => {
                "It changes which fingers this computer knows, or when it asks for one."
            }
            (Wiped::Unread, _) => "It is too long for Eileen to see all that it deletes.",
        }
    }

    /// What the agent can do to go on without the user's finger, where anything will do.
    #[must_use]
    pub const fn instead(&self) -> Option<&'static str> {
        match (self.what, self.if_empty) {
            (_, true) => Some(
                "To go on without the person's finger, write the path out, or ${NAME:?} in place \
                 of the variable.",
            ),
            (Wiped::Unread, _) => {
                Some("To go on without the person's finger, make several shorter calls of it.")
            }
            _ => None,
        }
    }

    /// The rule's sentence with the command it is about, as one line of text. It is personal, since
    /// the command may name a path.
    #[must_use]
    pub fn sentence(&self) -> Personal<String> {
        sentence(self.words(), &self.about)
    }
}

/// `words`, and behind them `about` in quotes.
fn sentence(words: &str, about: &Untrusted<Personal<String>>) -> Personal<String> {
    let about = about.get().get();
    if about.is_empty() {
        return Personal::new(words.to_owned());
    }
    let mut text = format!("{}: \"", words.trim_end_matches('.'));
    // A name with an accent of its own character stays readable, which one character by itself
    // would not.
    let mut chars = about.escape_debug();
    while let Some(char) = chars.next() {
        if char != '\\' {
            text.push(char);
            continue;
        }
        match chars.next() {
            // The only double quotes are Eileen's.
            Some('"') => text.push('\''),
            Some(plain @ ('\\' | '\'')) => text.push(plain),
            other => {
                text.push('\\');
                text.extend(other);
            }
        }
    }
    let cut = if about.chars().count() < MAX_ABOUT { "" } else { "..." };
    text = text + cut + "\".";
    Personal::new(text)
}
