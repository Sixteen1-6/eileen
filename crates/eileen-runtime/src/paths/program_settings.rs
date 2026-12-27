//! The names of settings from which a program starts by itself later (BUILD.md section 2.12,
//! "Settings that start programs"), which make a path in the job's folders a
//! [`PathClass::ProgramSettings`](super::PathClass::ProgramSettings) and flag one that is
//! `Elsewhere`.
//!
//! What a worker writes in the job's folder does nothing until something runs it, and running is
//! judged by itself. These are the exception, as git's hooks are: an agent, an editor, a shell or a
//! commit reads them and starts what they name, in a session of the user's own that Eileen does not
//! see.
//!
//! **What is on the list.** Settings, no part of what the project builds, from which something
//! starts with no question about what has changed: when somebody opens the folder in an editor or
//! an agent, goes into it in a shell or commits there. And the start files of the user's own shell
//! and desktop, which some keep in a repository. A folder counts with all that is in it, because
//! the scripts that such settings name stand beside them.
//!
//! **What is not.**
//!
//! - What starts when somebody runs a tool in the project, which is judged then: `package.json`,
//!   `Makefile` and `build.rs`, and the tools' own settings (`.npmrc`, `.cargo`, the wrappers of
//!   Gradle and Maven). An editor that builds a project as it opens it runs all of them, and there
//!   is hardly a job that writes none.
//! - What its own program asks about again once it has changed: Neovim's `.nvim.lua`, Emacs'
//!   `.dir-locals.el`.
//! - What a hook or an `.envrc` that is there already goes on to read among the project's files: a
//!   script, `.lintstagedrc`, `flake.nix`.
//! - `.env`, though Aider takes its settings from there as well and one of them names a command
//!   (`AIDER_LINT_CMD`). It is hardly ever Aider's, and hardly a project is without one.
//! - What an agent reads as text and does not run (`AGENTS.md`), and what runs elsewhere after a
//!   push, which is asked (`.github/workflows`).
//!
//! **Outside the job's folders** lie the user's own settings and the system's, and the second list
//! adds them. It takes whole folders, since every write there is asked about in any case and a name
//! that is not such a setting costs no further question. What it leaves out is where the user's
//! documents and temporary files lie, for which a spoken yes is enough.
//!
//! **A list is no proof.** A program that nobody thought of is not on it, and neither is a folder
//! of hooks with a name of its own. Where a name on the list is a link, the file that it leads to
//! is found by that name and not by its own, and where that one is a link too, the name between the
//! two is not seen. Git puts such files in place with a branch. A folder
//! that is moved or copied has the name of its new place alone: `mv x .github` is asked about, as
//! every `mv` is, but not for the `hooks` that `x` may hold. And capitals are compared as Windows
//! does, so the few letters that a Mac takes for others besides (the sign for kelvin for a `k`) are
//! told apart here.
//!
//! Prior art: the claude CLI's "protected paths" (code.claude.com/docs/en/permission-modes, read on
//! 2026-12-25), which this began with. VS Code (microsoft/vscode at f5b2b95fc582,
//! `src/vs/platform/chat/common/chatSettings.ts`, `ALWAYS_CHECKED_EDIT_PATTERNS`) always asks its
//! user about the settings of the other agents too. Codex (openai/codex at f8cc658d4616,
//! `codex-rs/protocol/src/permissions.rs`) keeps `.git`, `.agents`, `.codex` and `.aws` from being
//! written, at the top of a folder only. Zed (zed-industries/zed at 51241d4560e9,
//! `crates/agent/src/tools/tool_permissions.rs`) compares the path as written and its final one,
//! without case, which is done here too. None of them says why a name is on its list; here each has
//! the program that reads it for its reason, looked up in its code or its documentation.
//!
//! For the second list: VS Code's `editFileToolUtils.tsx` (at f5b2b95fc582, in
//! `extensions/copilot/src/extension/tools/node`) asks about every hidden name in the user's home,
//! and about all of `Library` and `AppData`, where documents of iCloud Drive and temporary files
//! lie too. Falco's rules (falcosecurity/rules at e7b066bfbc8d) report a write to a shell's start
//! files, to cron's tables and anywhere in `/etc`, and `BlockBlock` (objective-see/BlockBlock at
//! 9d53e2230633, `Daemon/Daemon/watchList.plist`) one to what starts by itself on a Mac.

use std::ops::Range;

use super::{PathForm, broad_key, is_short_name, strip_prefix_ignore_case};

/// The names. `/` stands between two components, and one `*` for any characters within one.
const NAMES: &[&str] = &[
    // The claude CLI: hooks, a status line, commands and skills that run something. `.mcp.json`
    // names MCP servers, to other agents too.
    ".claude",
    ".mcp.json",
    // Codex: hooks and MCP servers.
    ".codex",
    // Cursor: MCP servers, and hooks that need no trust of their own.
    ".cursor",
    // Grok: hooks.
    ".grok",
    // Skills with scripts, for several agents, and goose's plugins with hooks.
    ".agents",
    ".agent",
    ".config/goose",
    // A plugin that an agent may load from where it stands: its manifest (`.claude-plugin`,
    // `.codex-plugin`), hooks, language servers, and commands that go on for the whole session.
    ".*-plugin",
    "hooks.json",
    ".lsp.json",
    "monitors/monitors.json",
    // The MCP servers of Junie, Trae and others.
    "mcp.json",
    // Gemini CLI, and Qwen Code, which is made from it: MCP servers, and commands that find and
    // call tools.
    ".gemini",
    ".qwen",
    "gemini-extension.json",
    // opencode, and Kilo, which is made from it: each script in a folder of plugins, MCP servers.
    ".opencode",
    "opencode.json*",
    ".kilo*",
    "kilo.json*",
    // Crush: a `crushrc` that it runs when it starts, and the scripts of its plugins. A `.crushrc`
    // is found among the shells' own files.
    ".crush",
    ".crush.json",
    "crushrc",
    "crush.json",
    // Amp and pi: each script in a folder of plugins or of extensions.
    ".amp",
    ".pi",
    // Copilot, in an editor and in a terminal: hooks, settings, agents with MCP servers, skills,
    // language servers, and extensions, each a script.
    ".github/agents",
    ".github/copilot",
    ".github/extensions",
    ".github/hooks",
    ".github/lsp.json",
    ".github/skills",
    // Hooks or MCP servers of Amazon Q, Augment, Cline, whose other `.clinerules` are text,
    // Continue, Devin's editor, which was Windsurf, Factory, Kiro, OpenHands, Roo Code and Vibe.
    ".amazonq",
    ".augment",
    ".cline",
    ".clinerules/hooks",
    ".continue",
    "*.continuerc.json",
    ".devin",
    ".windsurf",
    ".factory",
    ".kiro",
    ".openhands",
    ".roo",
    ".vibe",
    // Aider: a command after each of its edits.
    ".aider.conf.yml",
    // VS Code and the editors that are made from it: a task may run when the folder opens, and a
    // setting names the program that an extension starts. A folder is trusted once and for all.
    ".vscode",
    "*.code-workspace",
    // Sublime Text: its LSP package starts the servers that a project's file names.
    "*.sublime-project",
    // JetBrains' editors: tasks at the start, and programs that run when a file changes.
    ".idea",
    // Zed: the programs of language servers and of MCP servers. It trusts a folder once, too.
    ".zed",
    // Helix: the programs of language servers. Only the coming version asks whether to trust a
    // folder, and again once a file in `.helix` has changed.
    ".helix",
    // Obsidian: the scripts of a vault's plugins, once its restricted mode is off.
    ".obsidian",
    // Vim, in the folder that it starts in and with `exrc` on, asks nothing about a file that
    // belongs to the user. On Windows the names begin with a `_`. `.vim` also has the settings that
    // coc.nvim takes from a project.
    ".vim",
    ".vimrc",
    ".gvimrc",
    ".exrc",
    "_vimrc",
    "_gvimrc",
    "_exrc",
    // An editor that opens the folder in a container runs a command outside of it first.
    ".devcontainer*",
    // Git's hooks where a repository has them among its files: husky's folder, the name that most
    // give to a folder of their own, and what lefthook, pre-commit, prek, hk and CaptainHook read at
    // each commit.
    ".husky*",
    ".githooks",
    "lefthook.*",
    "lefthook-local.*",
    ".lefthook*",
    ".pre-commit-config.*",
    "prek.toml",
    "hk.*pkl",
    "hk.toml",
    "hk.y*ml",
    "hk.json",
    "captainhook.json",
    // What Mercurial and Sapling keep for themselves, with settings that name hooks.
    ".hg",
    ".sl",
    // Git's settings, the user's own or those that a repository includes.
    ".gitconfig",
    ".config/git",
    // A shell that goes into the folder: direnv, which asks about an `.envrc` that has changed and
    // not about what that one loads, such as the scripts that nix-direnv keeps in `.direnv`, and
    // mise, which trusts a path, whatever comes to stand there. It works out a `.tool-versions` that
    // holds a template, which may run a program, and before 2026.3.10 it asked nothing about that.
    ".envrc*",
    ".direnv",
    "mise.*toml",
    ".mise.*toml",
    ".mise",
    "mise/config.*toml",
    "mise/conf.d",
    ".config/mise",
    ".tool-versions",
    // The start files of the user's own shells: `.bashrc`, `.zshrc`, `.bash_profile`, `.zlogin`.
    ".*shrc",
    ".*profile",
    ".*login",
    ".*logout",
    ".zshenv",
    ".bash_aliases",
    ".config/fish",
    "*profile.ps1",
    // What starts when the user signs in, on Linux, on a Mac and on Windows.
    ".config/autostart",
    ".config/systemd",
    "Library/LaunchAgents",
    "Programs/Startup",
];

/// What counts besides [`NAMES`] outside the job's folders: the settings of the user's own programs
/// and of the system, from which something starts when the computer does, when the user signs in,
/// at a set hour or as soon as a program opens. A write there is asked about in any case, so a name
/// that covers more than such settings costs no question. It only makes a spoken yes too little.
const OUTSIDE: &[&str] = &[
    // Whatever is hidden. That is where programs keep the user's settings on Linux and many of them
    // on a Mac and on Windows: `~/.tmux.conf`, `~/.config/nvim`, `~/.config/sway`,
    // `~/.local/share/systemd`, `~/.xinitrc`.
    ".*",
    // The same on a Mac: editors, agents and Terminal, whose settings name a command to begin with.
    "Library/Application Support",
    "Library/Preferences",
    // And on Windows: most programs' settings, what Windows Terminal opens, and Neovim's with what
    // it keeps, plugins that it loads by itself among them.
    "AppData/Roaming",
    "AppData/Local/Packages",
    "AppData/Local/Microsoft",
    "AppData/Local/nvim",
    "AppData/Local/nvim-data",
    // The system's settings: services, cron's tables and the start files of everybody's shell, on
    // Linux and a Mac, and those that Homebrew and Git for Windows have for themselves.
    "etc",
    "Library/LaunchDaemons",
    // What `crontab` and `at` write.
    "spool/cron",
    "spool/at",
    "var/at",
];

/// Whether a path in the job's folders has one of [`NAMES`]. `last` are the components of its final
/// path, of which `below` says those below the job's folder that exist, and `written` are the
/// components of the path as the call has it.
///
/// What is above the job's folder does not count, because the user has put the folder there. Its
/// own name does: whoever starts a job in `~/.claude` has it write such settings.
pub(super) fn has_one(
    written: &[String],
    last: &[String],
    below: Range<usize>,
    form: PathForm,
) -> bool {
    let root = below.start;
    let (written, last) = (keys(written), keys(last));
    let is_short = may_be_short(last.get(below), form);
    let from_the_job =
        |parts: &[String]| stands_in(parts, root.saturating_sub(1)..parts.len(), &[]);
    // The path as written goes into the job's folder by that folder's own name, or a link takes it
    // there. Then those names count which the final path does not have, unless they end above it.
    let before = alike(written.iter().zip(&last));
    let rest = |parts: &[String]| parts.len().saturating_sub(before);
    let (ours, theirs) = (written.iter().rev(), last.iter().rev());
    let after = alike(ours.take(rest(&written)).zip(theirs.take(rest(&last))));
    let is_written = if before >= root {
        from_the_job(&written)
    } else {
        last.len().saturating_sub(after) >= root && stands_in(&written, before..written.len(), &[])
    };
    is_short || is_written || from_the_job(&last)
}

/// Whether a path outside the job's folders has one of [`NAMES`] or of [`OUTSIDE`], wherever it
/// stands. `last` are the components of its final path, of which the first `there` exist, and
/// `written` are those of the path as the call has it. There a name that ends with the component
/// `from` does not count: up to it the path is that of a job's folder, which has a link in it.
pub(super) fn has_one_outside(
    written: &[String],
    from: usize,
    last: &[String],
    there: usize,
    form: PathForm,
) -> bool {
    let (written, last) = (keys(written), keys(last));
    may_be_short(last.get(..there), form)
        || stands_in(&written, from..written.len(), OUTSIDE)
        || stands_in(&last, 0..last.len(), OUTSIDE)
}

/// The components as they are compared.
fn keys(parts: &[String]) -> Vec<String> {
    parts.iter().map(|part| broad_key(part)).collect()
}

/// Whether one of `parts`, all of which exist, may be the short name of any other. On Linux a disk
/// of Windows' opens a file by that name too, and the kernel keeps it.
fn may_be_short(parts: Option<&[String]>, form: PathForm) -> bool {
    form == PathForm::Linux && parts.unwrap_or_default().iter().any(|part| is_short_name(part))
}

/// How many pairs are the same before the first that is not.
fn alike<'a>(pairs: impl Iterator<Item = (&'a String, &'a String)>) -> usize {
    pairs.take_while(|(ours, theirs)| ours == theirs).count()
}

/// Whether one of [`NAMES`] or of `more` stands in `parts` with a component of its in `range`.
fn stands_in(parts: &[String], range: Range<usize>, more: &[&str]) -> bool {
    // The claude CLI keeps working trees in its folder, each of them a project like the one around
    // it. The key of a `..`, which may lead out of one again, is empty.
    let is_tree = |from: &[String]| {
        matches!(from, [folder, trees, _, ..] if folder == ".CLAUDE" && trees == "WORKTREES")
            && !from.iter().any(String::is_empty)
    };
    let one_stands = |at: usize| {
        let from = parts.get(at..).unwrap_or_default();
        let ends = |name: &str| at.saturating_add(name.split('/').count());
        let mut names = NAMES.iter().chain(more);
        !is_tree(from) && names.any(|name| ends(name) > range.start && begins(from, name))
    };
    (0..range.end).any(one_stands)
}

/// Whether `parts` begin with those of `name`.
fn begins(parts: &[String], name: &str) -> bool {
    let names = name.split('/');
    names.clone().count() <= parts.len()
        && names.zip(parts).all(|(name, part)| is_named(part, name))
}

/// Whether the component `part` is `name`, whose `*` stands for any characters.
fn is_named(part: &str, name: &str) -> bool {
    let Some((start, end)) = name.split_once('*') else { return part.eq_ignore_ascii_case(name) };
    let Some(rest) = strip_prefix_ignore_case(part, start) else { return false };
    let tail = rest.len().checked_sub(end.len()).and_then(|at| rest.get(at..));
    tail.is_some_and(|tail| tail.eq_ignore_ascii_case(end))
}

#[cfg(test)]
mod tests;
