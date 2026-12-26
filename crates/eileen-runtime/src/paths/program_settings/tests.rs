//! The list, entry by entry, and which part of a path counts. What a class comes of it stands in
//! `paths::tests`.

use eileen_platform::PathForm;

use super::{NAMES, begins, has_one};
use crate::paths::broad_key;

const FORMS: [PathForm; 2] = [PathForm::Windows, PathForm::Linux];

/// Every entry with a path that it finds, and one that looks like it and is nobody's settings.
const ROWS: [(&str, &str, &str); 98] = [
    (".claude", ".claude/settings.json", "claude/settings.json"),
    (".mcp.json", "sub/.mcp.json", "a.mcp.json"),
    (".codex", ".codex/config.toml", ".codexignore"),
    (".cursor", ".cursor/cli.json", ".cursorrules"),
    (".grok", ".grok/settings.json", "grok/settings.json"),
    (".agents", ".agents/skills/x/run.sh", "agents/run.sh"),
    (".agent", ".agent/skills/x/run.sh", ".agent.md"),
    (".config/goose", ".config/goose/settings.json", "goose/settings.json"),
    (".*-plugin", ".claude-plugin/plugin.json", "claude-plugin/plugin.json"),
    ("hooks.json", "hooks/hooks.json", "webhooks.json"),
    (".lsp.json", ".lsp.json", "a.lsp.json"),
    ("monitors/monitors.json", "monitors/monitors.json", "monitors.json"),
    ("mcp.json", "sub/mcp.json", "mcp.jsonl"),
    (".gemini", ".gemini/settings.json", ".geminiignore"),
    (".qwen", ".qwen/settings.json", ".qwenignore"),
    ("gemini-extension.json", "gemini-extension.json", "gemini-extension.md"),
    (".opencode", ".opencode/plugins/x.ts", "opencode/plugins/x.ts"),
    ("opencode.json*", "opencode.jsonc", "opencode.js"),
    (".kilo*", ".kilocode/plugin/x.ts", "kilocode/plugin/x.ts"),
    ("kilo.json*", "kilo.json", "kilo.js"),
    (".crush", ".crush/plugins/x.sh", ".crushignore"),
    (".crush.json", ".crush.json", ".crush.jsonl"),
    ("crushrc", "crushrc", "crushrc.md"),
    ("crush.json", "crush.json", "candycrush.json"),
    (".amp", ".amp/plugins/x.ts", ".ampignore"),
    (".pi", ".pi/extensions/x.ts", ".pip/pip.conf"),
    (".github/agents", ".github/agents/x.agent.md", "agents/x.agent.md"),
    (".github/copilot", ".github/copilot/settings.json", ".github/copilot-instructions.md"),
    (".github/extensions", ".github/extensions/x/extension.mjs", "extensions/x/extension.mjs"),
    (".github/hooks", ".github/hooks/x.json", ".github/actions/hooks/action.yml"),
    (".github/lsp.json", ".github/lsp.json", "lsp.json"),
    (".github/skills", ".github/skills/x/run.sh", ".github/skills.md"),
    (".amazonq", ".amazonq/cli-agents/x.json", ".amazon/x.json"),
    (".augment", ".augment/settings.json", ".augment-guidelines"),
    (".cline", ".cline/hooks/x", ".clineignore"),
    (".clinerules/hooks", ".clinerules/hooks/x", ".clinerules/x.md"),
    (".continue", ".continue/settings.json", ".continueignore"),
    ("*.continuerc.json", ".continuerc.json", ".continuerc.js"),
    (".devin", ".devin/hooks.v1.json", ".devin.md"),
    (".windsurf", ".windsurf/x.json", ".windsurfrules"),
    (".factory", ".factory/settings.json", "factory/settings.json"),
    (".kiro", ".kiro/settings/x.json", ".kiroignore"),
    (".openhands", ".openhands/setup.sh", ".openhands_instructions"),
    (".roo", ".roo/x.json", ".roorules"),
    (".vibe", ".vibe/config.toml", "vibe/config.toml"),
    (".aider.conf.yml", ".aider.conf.yml", ".aiderignore"),
    (".vscode", ".vscode/tasks.json", ".vscodeignore"),
    ("*.code-workspace", "x.code-workspace", "code-workspace"),
    ("*.sublime-project", "x.sublime-project", "x.sublime-syntax"),
    (".idea", ".idea/startup.xml", "idea/startup.xml"),
    (".zed", ".zed/settings.json", "zed/settings.json"),
    (".helix", ".helix/languages.toml", "helix/languages.toml"),
    (".obsidian", ".obsidian/plugins/x/main.js", "obsidian/plugins/x/main.js"),
    (".vim", ".vim/coc-settings.json", "syntax/x.vim"),
    (".vimrc", ".vimrc", "vimrc.txt"),
    (".gvimrc", ".gvimrc", "gvimrc.txt"),
    (".exrc", ".exrc", ".exrc.md"),
    ("_vimrc", "_vimrc", "vimrc"),
    ("_gvimrc", "_gvimrc", "gvimrc"),
    ("_exrc", "_exrc", "exrc"),
    (".devcontainer*", ".devcontainer.json", "devcontainer.json"),
    (".husky*", ".husky/pre-commit", "husky/pre-commit"),
    (".githooks", ".githooks/pre-commit", "githooks/pre-commit"),
    ("lefthook.*", "lefthook.yml", "lefthook"),
    ("lefthook-local.*", "lefthook-local.yml", "lefthook-ci.yml"),
    (".lefthook*", ".lefthook/x.sh", "x.lefthook"),
    (".pre-commit-config.*", ".pre-commit-config.yaml", ".pre-commit-hooks.yaml"),
    ("prek.toml", "sub/prek.toml", "prek.lock"),
    ("hk.*pkl", ".config/hk.local.pkl", "Config.pkl"),
    ("hk.toml", "hk.toml", "hk.md"),
    ("hk.y*ml", "hk.yaml", "zh-hk.yaml"),
    ("hk.json", "hk.json", "zh-hk.json"),
    ("captainhook.json", "captainhook.json", "captainhook.md"),
    (".hg", ".hg/hgrc", ".hgignore"),
    (".sl", ".sl/config", ".slugignore"),
    (".gitconfig", ".gitconfig", ".gitignore"),
    (".config/git", ".config/git/config", ".config/gitlab/config"),
    (".envrc*", ".envrc.private", ".env"),
    (".direnv", ".direnv/flake-profile.rc", "direnv/direnvrc"),
    ("mise.*toml", "mise.local.toml", "mise.lock"),
    (".mise.*toml", ".mise.toml", ".mise.lock"),
    (".mise", ".mise/tasks/x", "mise/tasks/x"),
    ("mise/config.*toml", "mise/config.toml", "mise/settings.toml"),
    ("mise/conf.d", "mise/conf.d/x.toml", "nginx/conf.d/x.conf"),
    (".config/mise", ".config/mise/x.toml", ".config/x/mise"),
    (".tool-versions", ".tool-versions", "tool-versions"),
    (".*shrc", ".zshrc", "zshrc.md"),
    (".*profile", ".bash_profile", "profile"),
    (".*login", ".zlogin", "login"),
    (".*logout", ".bash_logout", "logout"),
    (".zshenv", ".zshenv", ".zsh_history"),
    (".bash_aliases", ".bash_aliases", "bash_aliases.md"),
    (".config/fish", ".config/fish/config.fish", "fish/config.fish"),
    ("*profile.ps1", "Microsoft.PowerShell_profile.ps1", "profile.psm1"),
    (".config/autostart", ".config/autostart/x.desktop", "autostart/x.desktop"),
    (".config/systemd", ".config/systemd/user/x.service", "systemd/user/x.service"),
    ("Library/LaunchAgents", "Library/LaunchAgents/x.plist", "LaunchAgents/x.plist"),
    ("Programs/Startup", "Start Menu/Programs/Startup/x.lnk", "Start Menu/Programs/x.lnk"),
];

fn parts(path: &str) -> Vec<String> {
    path.split('/').map(str::to_owned).collect()
}

/// The entries that find `path`.
fn found(path: &str) -> Vec<&'static str> {
    let parts: Vec<_> = parts(path).iter().map(|part| broad_key(part)).collect();
    let stands = |name: &&str| (0..parts.len()).any(|at| begins(&parts[at..], name));
    NAMES.iter().copied().filter(stands).collect()
}

#[test]
fn each_entry_finds_its_own_settings_and_no_more() {
    let entries: Vec<_> = ROWS.iter().map(|(name, ..)| *name).collect();
    assert_eq!(entries, NAMES, "each entry of the list has its row");
    for (name, example, near) in ROWS {
        assert_eq!(found(example), [name], "{example}");
        assert_eq!(found(near), [""; 0], "{near}");
        // In any case, with what Windows leaves off the end of a name, and with all below it.
        for path in [example.to_uppercase(), format!("{example}. "), format!("{example}::$DATA")] {
            assert_eq!(found(&path), [name], "{path}");
            assert_eq!(found(&format!("{path}/x")), [name], "{path}/x");
        }
    }
}

#[test]
fn what_a_project_is_made_of_is_not_on_the_list() {
    for path in [
        "src/main.rs",
        "build.rs",
        "Cargo.toml",
        ".cargo/config.toml",
        "package.json",
        ".npmrc",
        ".yarn/releases/yarn.cjs",
        "Makefile",
        "gradle/wrapper/gradle-wrapper.properties",
        "pyproject.toml",
        "plugin.json",
        ".gitignore",
        ".gitattributes",
        ".gitmodules",
        ".github/workflows/ci.yml",
        ".github/dependabot.yml",
        ".editorconfig",
        ".env",
        ".eslintrc.json",
        ".prettierrc",
        ".lintstagedrc.json",
        ".nvim.lua",
        ".dir-locals.el",
        ".jj/repo/store",
        "AGENTS.md",
        "CLAUDE.md",
        "docs/claude/settings.json",
        "src/hooks/use_state.ts",
        "config/profile.json",
    ] {
        assert_eq!(found(path), [""; 0], "{path}");
    }
}

/// Whether a path in the job's folder, whose name has `root` components, has one of the names: the
/// path as written and where it leads, all of which exists.
fn has(written: &str, last: &str, root: usize, form: PathForm) -> bool {
    let last = parts(last);
    has_one(&parts(written), &last, root..last.len(), form)
}

#[test]
fn a_name_counts_from_the_job_s_own_folder_on() {
    for form in FORMS {
        for (path, root, expected) in [
            ("u/work/job", 3, false),
            ("u/work/job/src/a", 3, false),
            ("u/work/job/.claude/settings.json", 3, true),
            ("u/work/job/sub/deep/.Vscode", 3, true),
            // Where the user has put the job's folder is no matter, and what it is itself is one.
            ("u/.codex/worktrees/1/job/src/a", 5, false),
            ("u/.config/git/job/a", 4, false),
            ("u/.claude/src/a", 2, true),
            ("u/.github/skills/a", 3, true),
            (".claude/a", 0, true),
            // A working tree of the claude CLI's is a project of its own.
            ("u/work/job/.claude/worktrees", 3, true),
            ("u/work/job/.claude/worktrees/x", 3, false),
            ("u/work/job/.Claude/WorkTrees/x/src/a", 3, false),
            ("u/work/job/.claude/worktrees/x/.mcp.json", 3, true),
            ("u/work/job/.claude/worktrees/x/.claude/a", 3, true),
            ("u/work/job/.claude/worktrees/x/.claude/worktrees/y/a", 3, false),
            ("u/work/job/.husky/.claude/worktrees/x/a", 3, true),
            ("u/work/job/worktrees/x/.claude/a", 3, true),
        ] {
            assert_eq!(has(path, path, root, form), expected, "{path} in {form:?}");
        }
    }
}

#[test]
fn a_link_counts_by_its_own_name_too() {
    let there = "u/work/job/src/x";
    for form in FORMS {
        for (written, last, expected) in [
            ("u/work/job/link/x", there, false),
            ("u/work/job/.claude/x", there, true),
            ("u/work/job/link/x", "u/work/job/.claude/x", true),
            ("u/work/job/.CLAUDE/x", "u/work/job/.claude/worktrees/y/x", true),
            // One of the two components of an entry is the link.
            ("u/work/job/.github/hooks/x", "u/work/job/.github/run/x", true),
            ("u/work/job/.github/hooks/x", "u/work/job/gh/hooks/x", true),
            ("u/work/job/.github/run/x", "u/work/job/gh/run/x", false),
            // The name of the last folder is the same in both.
            ("u/work/job/.claude/a/x", "u/work/job/.claude/worktrees/y/a/x", true),
            // Linux keeps a `..` in the path as it is written.
            ("u/work/job/.claude/../src/x", there, true),
            ("u/work/job/.claude/worktrees/y/../../x", there, true),
            // A link to the job's folder, or to one in it, has a name of its own.
            (".claude/src/x", there, true),
            ("u/.claude/x", there, true),
            // One above it has none that counts.
            ("u/.codex/job/src/x", there, false),
            (".vscode/job/src/x", there, false),
            ("u/work/job/.claude/worktrees/y/x", there, false),
            // Nor has a folder that both go through on the way there.
            ("u/.codex/link/x", "u/.codex/job/src/x", false),
        ] {
            assert_eq!(has(written, last, 3, form), expected, "{written} to {last} in {form:?}");
        }
    }
}

#[test]
fn a_short_name_of_windows_may_be_any_of_them_on_linux() {
    // How many components the job's folder has, and how many of the path exist.
    for (path, root, there, expected) in [
        ("u/work/job/CLAUDE~1/settings.json", 3, 5, true),
        ("u/work/job/CLAUDE~1/new/a", 3, 4, true),
        ("u/work/job/src/notes~1.txt", 3, 5, true),
        ("u/work/job/src/notes~x.txt", 3, 5, false),
        ("u/work/job/src/longer_name~1.txt", 3, 5, false),
        // One that nothing has is none, such as a commit in `git diff HEAD~1 a`.
        ("u/work/job/HEAD~1", 3, 3, false),
        ("u/work/job/src/new/HEAD~1", 3, 4, false),
        // The job's folder may have such a name, and one above it. It may be missing itself.
        ("u/WORK~1/JOB~1/src/a", 3, 5, false),
        ("u/WORK~1/JOB~1/src/a", 3, 1, false),
    ] {
        let path = parts(path);
        let has = |form| has_one(&path, &path, root..there, form);
        assert_eq!(has(PathForm::Linux), expected, "{path:?}");
        // On Windows the final path has the long name.
        assert!(!has(PathForm::Windows), "{path:?}");
    }
}
