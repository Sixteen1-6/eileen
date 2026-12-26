use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use super::{
    ClaudeInstall, ClaudeVersion, InstallKind, LocateEnv, LocateError, MIN_CLI, Refusal,
    RefusalReason, is_desktop_app_copy, lexical, locate_claude,
};

/// A folder under the system's temporary folder, deleted when dropped.
pub(crate) struct Scratch(PathBuf);

impl Scratch {
    pub(crate) fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("eileen-locate-{}-{n}", std::process::id()));
        if dir.exists() {
            fs::remove_dir_all(&dir).unwrap();
        }
        fs::create_dir_all(&dir).unwrap();
        // The macOS temporary folder sits under `/var`, a link to `/private/var`, and locating
        // follows every link, so the expected paths start from the folder's real path. Windows
        // keeps the plain path: canonicalising there adds the `\\?\` prefix.
        #[cfg(unix)]
        let dir = fs::canonicalize(&dir).unwrap();
        Self(dir)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }

    /// Writes `text` at `relative`, making its folders.
    pub(crate) fn file(&self, relative: &str, text: &str) -> PathBuf {
        let path: PathBuf = relative.split('/').fold(self.0.clone(), |path, part| path.join(part));
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // A file another process still holds open stays; the next run's name differs.
        let _cleanup: Result<(), _> = fs::remove_dir_all(&self.0);
    }
}

/// The `claude.cmd` npm 10 writes for a package whose bin is a native executable.
pub(crate) const CMD_SHIM: &str = "@ECHO off\r\nGOTO start\r\n:find_dp0\r\nSET dp0=%~dp0\r\n\
EXIT /b\r\n:start\r\nSETLOCAL\r\nCALL :find_dp0\r\n\
\"%dp0%\\node_modules\\@anthropic-ai\\claude-code\\bin\\claude.exe\"   %*\r\n";

/// The `claude.ps1` npm 10 writes beside it.
const PS1_SHIM: &str = "#!/usr/bin/env pwsh\n\
$basedir=Split-Path $MyInvocation.MyCommand.Definition -Parent\n\
$exe=\"\"\n\
if ($MyInvocation.ExpectingInput) {\n\
  $input | & \"$basedir/node_modules/@anthropic-ai/claude-code/bin/claude.exe\"   $args\n\
} else {\n\
  & \"$basedir/node_modules/@anthropic-ai/claude-code/bin/claude.exe\"   $args\n\
}\nexit $LASTEXITCODE\n";

/// The `claude.cmd` npm writes for a package whose bin is a script that node runs.
const NODE_SCRIPT_SHIM: &str = "@ECHO off\r\nSETLOCAL\r\nCALL :find_dp0\r\n\
IF EXIST \"%dp0%\\node.exe\" (\r\n  SET \"_prog=%dp0%\\node.exe\"\r\n) ELSE (\r\n  SET \"_prog=node\"\r\n)\r\n\
endLocal & \"%_prog%\"  \"%dp0%\\node_modules\\@anthropic-ai\\claude-code\\cli.js\" %*\r\n";

/// A missing closing quote leaves the shim without a target even with a binary installed.
pub(crate) const TRUNCATED_SHIM: &str =
    include_str!("../../../../fuzz/regressions/cli_locate/shim-truncated");
const LONGER_VARIABLE: &str = include_str!("../../../../fuzz/regressions/cli_locate/shim-variable");

/// A fake npm global folder at `npm/` holding the shims and the package at `version`.
pub(crate) fn npm_layout(scratch: &Scratch, version: &str) -> (PathBuf, PathBuf) {
    let shim = scratch.file("npm/claude.cmd", CMD_SHIM);
    scratch.file("npm/claude.ps1", PS1_SHIM);
    scratch.file("npm/claude", "#!/bin/sh\n");
    let exe = scratch.file("npm/node_modules/@anthropic-ai/claude-code/bin/claude.exe", "MZ");
    scratch.file(
        "npm/node_modules/@anthropic-ai/claude-code/package.json",
        &format!("{{\"name\":\"@anthropic-ai/claude-code\",\"version\":\"{version}\"}}"),
    );
    (shim, exe)
}

/// What `npm install -g` of a package with the CLI's `bin` leaves under `prefix`, a folder of
/// `scratch`'s, as npm 11.21.3 does with `--prefix` and with `NPM_CONFIG_PREFIX`: the link in
/// `bin/` and the binary it leads to, writable by the user alone whatever the umask.
#[cfg(unix)]
pub(crate) fn npm_global(scratch: &Scratch, prefix: &Path) -> (PathBuf, PathBuf) {
    use std::os::unix::fs::{PermissionsExt as _, symlink};

    let package = Path::new("lib/node_modules/@anthropic-ai/claude-code");
    let exe = prefix.join(package).join("bin/claude.exe");
    let link = prefix.join("bin/claude");
    for file in [&exe, &link] {
        fs::create_dir_all(file.parent().unwrap()).unwrap();
    }
    fs::write(&exe, "binary").unwrap();
    fs::write(prefix.join(package).join("package.json"), "{\"version\":\"2.1.304\"}").unwrap();
    symlink(Path::new("..").join(package).join("bin/claude.exe"), &link).unwrap();
    for path in exe.ancestors().take_while(|path| path.starts_with(scratch.path())) {
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }
    (link, exe)
}

/// A Windows host whose `PATH` is `dirs`, with no npm or native folder of its own.
pub(crate) fn windows_env(dirs: &[&Path]) -> LocateEnv {
    LocateEnv {
        path_dirs: dirs.iter().map(|dir| dir.to_path_buf()).collect(),
        windows: true,
        ..LocateEnv::default()
    }
}

fn version(text: &str) -> ClaudeVersion {
    ClaudeVersion::parse(text).unwrap()
}

#[test]
fn a_truncated_shim_has_no_quoted_target() {
    assert_eq!(super::shim_targets(TRUNCATED_SHIM, Path::new("npm")).next(), None);
}

#[test]
fn a_longer_variable_is_not_basedir() {
    assert_eq!(super::shim_targets(LONGER_VARIABLE, Path::new("npm")).next(), None);
}

#[test]
fn malformed_shims_cannot_select_the_package_binary() {
    let scratch = Scratch::new();
    let (shim, _) = npm_layout(&scratch, "2.1.304");
    let env = windows_env(&[&scratch.path().join("npm")]);
    let partial = include_str!("../../../../fuzz/corpus/cli_locate/shim-truncated");
    for text in [
        TRUNCATED_SHIM,
        LONGER_VARIABLE,
        partial,
        r#""%dp0%\other\cli.js""#,
        &format!("{NODE_SCRIPT_SHIM}{LONGER_VARIABLE}"),
        &format!("{NODE_SCRIPT_SHIM}{partial}"),
    ] {
        fs::write(&shim, text).unwrap();
        assert_eq!(
            locate_claude(&env),
            Err(LocateError::NoUsableCli {
                windows: true,
                refused: vec![Refusal {
                    path: shim.clone(),
                    reason: RefusalReason::ShimWithoutBinary,
                }],
            }),
            "the package binary is present but the shim is invalid: {text:?}"
        );
    }
}

#[test]
fn a_legacy_node_shim_can_use_the_package_binary() {
    let scratch = Scratch::new();
    let (shim, exe) = npm_layout(&scratch, "2.1.304");
    fs::write(&shim, NODE_SCRIPT_SHIM).unwrap();

    let install = locate_claude(&windows_env(&[&scratch.path().join("npm")])).unwrap();

    assert_eq!(install.kind, InstallKind::NpmShim { shim });
    assert_eq!(install.exe, exe);
}

#[test]
fn powershell_preserves_a_nondefault_shim_target() {
    let dir = Path::new("npm");
    let text = r#"& "$basedir/custom/bin/claude.exe" $args"#;
    let targets = Vec::from_iter(super::shim_targets(text, dir));
    assert_eq!(targets, [dir.join("custom").join("bin").join("claude.exe")]);
}

#[test]
fn shim_targets_follow_the_file_order() {
    let text = include_str!("../../../../fuzz/regressions/cli_locate/shim-order");
    let dir = Path::new("npm");
    let targets = Vec::from_iter(super::shim_targets(text, dir));
    assert_eq!(targets, [dir.join("a").join("claude.exe"), dir.join("claude.exe")]);
}

#[test]
fn invalid_utf8_in_package_json_gives_no_version() {
    let scratch = Scratch::new();
    let (_, exe) = npm_layout(&scratch, "2.1.304");
    let bytes = include_bytes!("../../../../fuzz/regressions/cli_locate/package-invalid-utf8");
    let package = scratch.path().join("npm/node_modules/@anthropic-ai/claude-code/package.json");
    fs::write(package, bytes).unwrap();
    assert_eq!(super::layout_version(&exe), None, "the metadata is not valid JSON");
}

#[test]
fn the_npm_shim_resolves_to_the_real_binary() {
    let scratch = Scratch::new();
    let (shim, exe) = npm_layout(&scratch, "2.1.304");

    let install = locate_claude(&windows_env(&[&scratch.path().join("npm")])).unwrap();

    assert_eq!(
        install,
        ClaudeInstall {
            kind: InstallKind::NpmShim { shim },
            exe,
            version: Some(version("2.1.304")),
            skipped: Vec::new(),
        },
        "the cmd shim leads to the package's binary, whose version its package.json gives"
    );
}

#[test]
fn the_powershell_shim_resolves_when_it_is_the_only_one() {
    let scratch = Scratch::new();
    let shim = scratch.file("npm/claude.ps1", PS1_SHIM);
    let exe = scratch.file("npm/node_modules/@anthropic-ai/claude-code/bin/claude.exe", "MZ");

    let install = locate_claude(&windows_env(&[&scratch.path().join("npm")])).unwrap();

    assert_eq!(install.kind, InstallKind::NpmShim { shim }, "the ps1 shim is the npm shim");
    assert_eq!(install.exe, exe, "and its target the binary");
    assert_eq!(install.version, None, "no package.json, so no version from the layout");
}

#[test]
fn the_npm_folder_under_appdata_is_searched_when_path_lacks_it() {
    let scratch = Scratch::new();
    let (shim, exe) = npm_layout(&scratch, "2.1.300");
    let env = LocateEnv { appdata: Some(scratch.path().to_path_buf()), ..windows_env(&[]) };

    let install = locate_claude(&env).unwrap();

    assert_eq!(install.kind, InstallKind::NpmShim { shim }, "%APPDATA%\\npm holds the shim");
    assert_eq!(install.exe, exe, "and the package's binary is behind it");
}

#[test]
fn a_shim_that_runs_a_node_script_is_refused() {
    let scratch = Scratch::new();
    let shim = scratch.file("npm/claude.cmd", NODE_SCRIPT_SHIM);
    scratch.file("npm/node_modules/@anthropic-ai/claude-code/cli.js", "");

    let found = locate_claude(&windows_env(&[&scratch.path().join("npm")]));

    assert_eq!(
        found,
        Err(LocateError::NoUsableCli {
            windows: true,
            refused: vec![Refusal { path: shim, reason: RefusalReason::ShimWithoutBinary }],
        }),
        "a package without a native binary has no real executable to run"
    );
}

#[test]
fn the_native_layout_resolves_to_its_binary_and_leaves_the_version_to_the_cli() {
    let scratch = Scratch::new();
    let exe = scratch.file("home/.local/bin/claude.exe", "MZ");
    scratch.file("home/.local/share/claude/versions/2.1.290", "MZ");
    scratch.file("home/.local/share/claude/versions/2.1.304", "MZ");
    scratch.file("home/.local/share/claude/versions/not-a-version", "");
    let env = LocateEnv { home: Some(scratch.path().join("home")), ..windows_env(&[]) };

    let install = locate_claude(&env).unwrap();

    assert_eq!(
        install,
        ClaudeInstall { kind: InstallKind::Native, exe, version: None, skipped: Vec::new() },
        "the native installer's binary is a copy of some release, not always the newest one"
    );
}

#[test]
fn the_desktop_app_copy_is_refused() {
    let scratch = Scratch::new();
    let exe =
        scratch.file("Local/Claude-Data/app-2.31226.1.0/claude-code/2.1.295/claude.exe", "MZ");

    let found = locate_claude(&windows_env(&[exe.parent().unwrap()]));

    assert_eq!(
        found,
        Err(LocateError::NoUsableCli {
            windows: true,
            refused: vec![Refusal { path: exe, reason: RefusalReason::DesktopApp }],
        }),
        "the copy bundled with the Claude desktop app is never run"
    );
}

#[test]
fn the_desktop_app_copy_is_skipped_for_the_npm_install_after_it() {
    let scratch = Scratch::new();
    let desktop = scratch.file("Roaming/Claude/claude-code/2.1.295/claude.exe", "MZ");
    let (shim, exe) = npm_layout(&scratch, "2.1.304");

    let install =
        locate_claude(&windows_env(&[desktop.parent().unwrap(), &scratch.path().join("npm")]))
            .unwrap();

    assert_eq!(install.kind, InstallKind::NpmShim { shim }, "the npm install is chosen");
    assert_eq!(install.exe, exe, "with its own binary");
    assert_eq!(
        install.skipped,
        vec![Refusal { path: desktop, reason: RefusalReason::DesktopApp }],
        "and the desktop copy before it on PATH is named as skipped"
    );
}

#[test]
fn a_shim_that_leads_into_the_desktop_app_is_refused() {
    let scratch = Scratch::new();
    let shim = scratch.file(
        "npm/claude.cmd",
        "@ECHO off\r\n\"%dp0%\\..\\WindowsApps\\Claude_2.31226.1.0_x64__k\\claude.exe\" %*\r\n",
    );
    scratch.file("WindowsApps/Claude_2.31226.1.0_x64__k/claude.exe", "MZ");

    let found = locate_claude(&windows_env(&[&scratch.path().join("npm")]));

    assert_eq!(
        found,
        Err(LocateError::NoUsableCli {
            windows: true,
            refused: vec![Refusal { path: shim, reason: RefusalReason::DesktopApp }],
        }),
        "the shim's target is checked as well as the shim"
    );
}

#[test]
fn a_missing_cli_is_a_typed_error() {
    let scratch = Scratch::new();
    let empty = scratch.path().join("bin");
    fs::create_dir_all(&empty).unwrap();
    let env = LocateEnv { appdata: Some(scratch.path().join("Roaming")), ..windows_env(&[&empty]) };

    let found = locate_claude(&env);

    assert_eq!(
        found,
        Err(LocateError::NotFound {
            searched: vec![empty, scratch.path().join("Roaming").join("npm")],
            windows: true,
        }),
        "every folder searched is named, PATH first and then the npm folder"
    );
}

#[test]
fn a_missing_cli_off_windows_names_the_native_installer() {
    let missing = |windows| locate_claude(&LocateEnv { windows, ..LocateEnv::default() });
    assert_eq!(
        missing(false).unwrap_err().to_string(),
        "no claude CLI was found (searched 0 folders); Claude Code's native installer puts one in \
         ~/.local/bin, which Eileen always searches",
        "the install Eileen finds whatever PATH it was started with"
    );
    assert_eq!(
        missing(true).unwrap_err().to_string(),
        "no claude CLI was found (searched 0 folders)",
        "on Windows npm's folder is as good a route"
    );
}

/// A run logs this message and nothing else of the search.
#[test]
fn an_error_names_the_copies_that_were_passed_over() {
    let unusable = |windows, paths: &[&str]| {
        let refusal = |path: &&str| Refusal {
            path: PathBuf::from(path),
            reason: RefusalReason::UnknownInstall,
        };
        LocateError::NoUsableCli { refused: paths.iter().map(refusal).collect(), windows }
            .to_string()
    };
    assert_eq!(
        unusable(false, &["/a/claude"]),
        "no usable claude CLI was found: passed over /a/claude (not an npm or native-installer \
         copy); Claude Code's native installer puts one in ~/.local/bin, which Eileen always \
         searches",
        "with the route off Windows"
    );
    let why = "(not an npm or native-installer copy)";
    assert_eq!(
        unusable(true, &["/a", "/b", "/c", "/d", "/e"]),
        format!(
            "no usable claude CLI was found: passed over /a {why}, /b {why}, /c {why}, 2 more"
        ),
        "the first three, so the line stays short"
    );
}

#[test]
fn a_folder_under_the_users_claude_folder_is_never_searched() {
    let scratch = Scratch::new();
    let local = scratch.path().join("home").join(".claude").join("local");
    scratch.file("home/.claude/local/claude.cmd", CMD_SHIM);

    let found = locate_claude(&windows_env(&[&local]));

    assert_eq!(
        found,
        Err(LocateError::NoUsableCli {
            windows: true,
            refused: vec![Refusal { path: local, reason: RefusalReason::UnderClaudeFolder }],
        }),
        "a PATH folder under .claude is refused before anything in it is looked at"
    );
}

#[cfg(unix)]
#[test]
fn an_npm_link_on_unix_resolves_to_the_package_binary() {
    let scratch = Scratch::new();
    let exe = scratch.file("lib/node_modules/@anthropic-ai/claude-code/bin/claude.exe", "MZ");
    scratch.file(
        "lib/node_modules/@anthropic-ai/claude-code/package.json",
        "{\"version\":\"2.1.304\"}",
    );
    fs::create_dir_all(scratch.path().join("bin")).unwrap();
    let link = scratch.path().join("bin").join("claude");
    std::os::unix::fs::symlink(&exe, &link).unwrap();
    let env = LocateEnv { windows: false, ..windows_env(&[&scratch.path().join("bin")]) };

    let install = locate_claude(&env).unwrap();

    assert_eq!(install.kind, InstallKind::NpmShim { shim: link }, "npm's link is its shim");
    assert_eq!(install.exe, exe, "the link's target is the binary");
    assert_eq!(install.version, Some(version("2.1.304")), "read from the package");
}

#[test]
fn desktop_app_paths_are_recognised_in_windows_form_on_any_os() {
    for path in [
        r"C:\Users\u\AppData\Local\Claude-Data\x\claude-code\2.1.304\claude.exe",
        r"C:\Users\u\AppData\Roaming\Claude\claude-code\2.1.295\claude.exe",
        r"C:\Users\u\AppData\Local\AnthropicClaude\app-1.0\claude.exe",
        r"C:\Program Files\WindowsApps\Claude_2.31226.1.0_x64__abc\app\claude.exe",
        r"C:\Users\u\AppData\Local\Packages\Claude_abc\LocalCache\claude.exe",
    ] {
        assert!(is_desktop_app_copy(Path::new(path)), "{path} is the desktop app's");
    }
    for path in [
        r"C:\Users\u\AppData\Roaming\npm\node_modules\@anthropic-ai\claude-code\bin\claude.exe",
        r"C:\Users\u\.local\bin\claude.exe",
        r"C:\Users\u\.local\share\claude\versions\2.1.304",
        r"C:\Users\u\Packages\notes\claude.exe",
    ] {
        assert!(!is_desktop_app_copy(Path::new(path)), "{path} is not the desktop app's");
    }
}

#[test]
fn versions_compare_by_number_and_the_floor_is_2_1_295() {
    assert!(version("2.1.99") < version("2.1.100"), "by number, not by text");
    assert!(version("2.1.294") < MIN_CLI, "under the floor");
    assert_eq!(MIN_CLI, version("2.1.295"), "the first that reads `onFailure`");
    assert_eq!(
        ClaudeVersion::parse_version_output("2.1.304 (Claude Code)\n"),
        Some(version("2.1.304")),
        "`claude --version` prints the number first"
    );
    assert_eq!(ClaudeVersion::parse("2.1"), None, "three parts");
    assert_eq!(ClaudeVersion::parse("2.1.x"), None, "numbers only");
    assert_eq!(version("2.1.304").to_string(), "2.1.304", "displays as written");
}

#[test]
fn a_claude_exe_comes_before_the_shims_in_one_folder() {
    let scratch = Scratch::new();
    let exe = scratch.file("home/.local/bin/claude.exe", "MZ");
    scratch.file("home/.local/bin/claude.cmd", CMD_SHIM);

    let install = locate_claude(&windows_env(&[&scratch.path().join("home/.local/bin")])).unwrap();

    assert_eq!(install.exe, exe, "cmd.exe runs claude.exe first, as the default PATHEXT orders");
    assert_eq!(install.kind, InstallKind::Native, "the native installer's");
}

#[test]
fn a_bare_claude_exe_in_another_folder_is_passed_over() {
    let scratch = Scratch::new();
    let stray = scratch.file("tools/claude.exe", "MZ");
    let (shim, exe) = npm_layout(&scratch, "2.1.304");
    let env = windows_env(&[&scratch.path().join("tools"), &scratch.path().join("npm")]);

    let install = locate_claude(&env).unwrap();

    assert_eq!(install.exe, exe, "the npm install after it is chosen");
    assert_eq!(install.kind, InstallKind::NpmShim { shim }, "through its shim");
    assert_eq!(
        install.skipped,
        vec![Refusal { path: stray, reason: RefusalReason::UnknownInstall }],
        "an executable of neither layout is named and passed over"
    );
}

#[test]
fn a_shim_in_the_native_folder_is_not_taken_for_the_native_install() {
    let scratch = Scratch::new();
    scratch.file("tools/claude.exe", "MZ");
    let shim = scratch.file(
        "home/.local/bin/claude.cmd",
        "@ECHO off\r\n\"%dp0%\\..\\..\\..\\tools\\claude.exe\" %*\r\n",
    );

    let found = locate_claude(&windows_env(&[&scratch.path().join("home/.local/bin")]));

    assert_eq!(
        found,
        Err(LocateError::NoUsableCli {
            windows: true,
            refused: vec![Refusal { path: shim, reason: RefusalReason::UnknownInstall }],
        }),
        "the native installer writes no shims, so where it leads decides"
    );
}

#[test]
fn a_shim_that_names_a_binary_outside_the_npm_package_is_passed_over() {
    let scratch = Scratch::new();
    scratch.file("elsewhere/claude.exe", "MZ");
    let shim =
        scratch.file("npm/claude.cmd", "@ECHO off\r\n\"%dp0%\\..\\elsewhere\\claude.exe\" %*\r\n");

    let found = locate_claude(&windows_env(&[&scratch.path().join("npm")]));

    assert_eq!(
        found,
        Err(LocateError::NoUsableCli {
            windows: true,
            refused: vec![Refusal { path: shim, reason: RefusalReason::UnknownInstall }],
        }),
        "a shim is accepted only when it leads into npm's package"
    );
}

#[test]
fn a_shim_that_leads_under_a_claude_folder_is_refused_before_anything_there_is_looked_at() {
    let scratch = Scratch::new();
    let shim = scratch.file(
        "npm/claude.cmd",
        "@ECHO off\r\n\"%dp0%\\..\\home\\.claude\\local\\claude.exe\" %*\r\n",
    );

    let found = locate_claude(&windows_env(&[&scratch.path().join("npm")]));

    assert_eq!(
        found,
        Err(LocateError::NoUsableCli {
            windows: true,
            refused: vec![Refusal { path: shim, reason: RefusalReason::UnderClaudeFolder }],
        }),
        "refused by name: the target does not even exist, so no check of it ran first"
    );
}

#[test]
fn lexical_paths_drop_dots_and_apply_parents() {
    let path: PathBuf = ["a", "b", "..", "c", ".", "d"].iter().collect();
    let expected: PathBuf = ["a", "c", "d"].iter().collect();
    assert_eq!(lexical(&path), expected, "each `..` takes off the folder before it");
    let up: PathBuf = ["..", "a"].iter().collect();
    assert_eq!(lexical(&up), up, "a leading `..` stays");
}

#[cfg(unix)]
#[test]
fn a_link_into_the_desktop_app_is_refused() {
    let scratch = Scratch::new();
    let target = scratch.file("Roaming/Claude/claude-code/2.1.295/claude", "MZ");
    fs::create_dir_all(scratch.path().join("bin")).unwrap();
    let link = scratch.path().join("bin").join("claude");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    let env = LocateEnv { windows: false, ..windows_env(&[&scratch.path().join("bin")]) };

    let found = locate_claude(&env);

    assert_eq!(
        found,
        Err(LocateError::NoUsableCli {
            windows: false,
            refused: vec![Refusal { path: link, reason: RefusalReason::DesktopApp }],
        }),
        "the link's target is checked, not only the link"
    );
}

#[cfg(unix)]
#[test]
fn a_link_into_a_claude_folder_is_refused_without_following_it() {
    let scratch = Scratch::new();
    fs::create_dir_all(scratch.path().join("bin")).unwrap();
    let link = scratch.path().join("bin").join("claude");
    let target = scratch.path().join("home").join(".claude").join("local").join("claude");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    let env = LocateEnv { windows: false, ..windows_env(&[&scratch.path().join("bin")]) };

    let found = locate_claude(&env);

    assert_eq!(
        found,
        Err(LocateError::NoUsableCli {
            windows: false,
            refused: vec![Refusal { path: link, reason: RefusalReason::UnderClaudeFolder }],
        }),
        "refused by the target's name: the target does not exist, so nothing followed the link"
    );
}

#[cfg(unix)]
#[test]
fn a_folder_link_on_the_way_is_followed_too() {
    let scratch = Scratch::new();
    let target = scratch.file("Local/Claude-Data/x/claude", "MZ");
    let link = scratch.path().join("links");
    std::os::unix::fs::symlink(target.parent().unwrap(), &link).unwrap();
    let env = LocateEnv { windows: false, ..windows_env(&[&link]) };

    let found = locate_claude(&env);

    assert_eq!(
        found,
        Err(LocateError::NoUsableCli {
            windows: false,
            refused: vec![Refusal { path: link.join("claude"), reason: RefusalReason::DesktopApp }],
        }),
        "a linked folder, like a Windows junction, is resolved before the desktop check"
    );
}

#[cfg(unix)]
#[test]
fn a_path_folder_linked_into_a_claude_folder_is_refused() {
    let scratch = Scratch::new();
    let link = scratch.path().join("bin");
    let target = scratch.path().join("home").join(".claude").join("local");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    let env = LocateEnv { windows: false, ..windows_env(&[&link]) };

    let found = locate_claude(&env);

    assert_eq!(
        found,
        Err(LocateError::NoUsableCli {
            windows: false,
            refused: vec![Refusal { path: link, reason: RefusalReason::UnderClaudeFolder }],
        }),
        "the folder's link is read, and its target refused by name before anything in it"
    );
}

#[cfg(unix)]
#[test]
fn the_native_link_on_unix_resolves_to_its_release() {
    let scratch = Scratch::new();
    let release = scratch.file("home/.local/share/claude/versions/2.1.316", "MZ");
    fs::create_dir_all(scratch.path().join("home/.local/bin")).unwrap();
    let link = scratch.path().join("home/.local/bin/claude");
    std::os::unix::fs::symlink(&release, &link).unwrap();
    let env =
        LocateEnv { windows: false, ..windows_env(&[&scratch.path().join("home/.local/bin")]) };

    let install = locate_claude(&env).unwrap();

    assert_eq!(install.kind, InstallKind::Native, "the native installer's link");
    assert_eq!(install.exe, release, "the release it leads to is the binary");
    assert_eq!(install.version, Some(version("2.1.316")), "named by the release");
}

/// The release's path as Claude Code 2.1.358 lays it out on macOS, under `versions`.
#[cfg(unix)]
const MAC_BUNDLE: &str = "bundles/2.1.358@2e91923ba1d1.7b359c16/claude.app/Contents/MacOS/claude";

#[cfg(unix)]
#[test]
fn a_native_release_in_a_macos_app_bundle_resolves_to_the_program_in_it() {
    let scratch = Scratch::new();
    let versions = scratch.path().join("home/.local/share/claude/versions");
    let exe = scratch.file(&format!("home/.local/share/claude/versions/{MAC_BUNDLE}"), "MZ");
    // `~/.local/bin/claude` leads to `versions/2.1.358`, itself a link into the bundle, beside
    // the release before it, which is a file.
    scratch.file("home/.local/share/claude/versions/2.1.351", "MZ");
    std::os::unix::fs::symlink(MAC_BUNDLE, versions.join("2.1.358")).unwrap();
    fs::create_dir_all(scratch.path().join("home/.local/bin")).unwrap();
    let link = scratch.path().join("home/.local/bin/claude");
    std::os::unix::fs::symlink(versions.join("2.1.358"), &link).unwrap();
    let env =
        LocateEnv { windows: false, ..windows_env(&[&scratch.path().join("home/.local/bin")]) };

    let install = locate_claude(&env).unwrap();

    assert_eq!(install.kind, InstallKind::Native, "the native installer's link");
    assert_eq!(install.exe, exe, "the program inside the bundle is the binary");
    assert_eq!(install.version, Some(version("2.1.358")), "named by the bundle's folder");
}

#[cfg(unix)]
#[test]
fn an_app_bundle_that_is_not_a_native_release_is_passed_over() {
    let inside = "claude.app/Contents/MacOS/claude";
    for elsewhere in [
        // Not under the installer's `versions/bundles`.
        format!("home/Downloads/2.1.358@2e91923ba1d1.7b359c16/{inside}"),
        format!("home/.local/share/claude/versions/2.1.358@2e91923ba1d1.7b359c16/{inside}"),
        format!("home/.local/share/other/versions/bundles/2.1.358@2e91923ba1d1.7b359c16/{inside}"),
        // A folder that names no version, or no build of one.
        format!("home/.local/share/claude/versions/bundles/latest@2e91923ba1d1.7b359c16/{inside}"),
        format!("home/.local/share/claude/versions/bundles/2.1.358/{inside}"),
        format!("home/.local/share/claude/versions/bundles/2.1.358@/{inside}"),
        // Another program, and another app.
        "home/.local/share/claude/versions/bundles/2.1.358@2e91923ba1d1.7b359c16/claude.app/\
         Contents/MacOS/helper"
            .to_owned(),
        "home/.local/share/claude/versions/bundles/2.1.358@2e91923ba1d1.7b359c16/other.app/\
         Contents/MacOS/claude"
            .to_owned(),
    ] {
        let scratch = Scratch::new();
        let exe = scratch.file(&elsewhere, "MZ");
        fs::create_dir_all(scratch.path().join("bin")).unwrap();
        let link = scratch.path().join("bin/claude");
        std::os::unix::fs::symlink(&exe, &link).unwrap();
        let env = LocateEnv { windows: false, ..windows_env(&[&scratch.path().join("bin")]) };

        let found = locate_claude(&env);

        assert_eq!(
            found,
            Err(LocateError::NoUsableCli {
                windows: false,
                refused: vec![Refusal { path: link, reason: RefusalReason::UnknownInstall }],
            }),
            "{elsewhere}"
        );
    }
}

#[cfg(unix)]
#[test]
fn a_unix_claude_outside_both_layouts_is_passed_over() {
    let scratch = Scratch::new();
    let stray = scratch.file("bin/claude", "#!/bin/sh\n");
    let env = LocateEnv { windows: false, ..windows_env(&[&scratch.path().join("bin")]) };

    let found = locate_claude(&env);

    assert_eq!(
        found,
        Err(LocateError::NoUsableCli {
            windows: false,
            refused: vec![Refusal { path: stray, reason: RefusalReason::UnknownInstall }],
        }),
        "neither npm's link nor the native installer's"
    );
}

#[cfg(unix)]
#[test]
fn a_link_in_the_native_folder_to_another_binary_is_passed_over() {
    let scratch = Scratch::new();
    let other = scratch.file("tools/claude", "MZ");
    fs::create_dir_all(scratch.path().join("home/.local/bin")).unwrap();
    let link = scratch.path().join("home/.local/bin/claude");
    std::os::unix::fs::symlink(&other, &link).unwrap();
    let env =
        LocateEnv { windows: false, ..windows_env(&[&scratch.path().join("home/.local/bin")]) };

    let found = locate_claude(&env);

    assert_eq!(
        found,
        Err(LocateError::NoUsableCli {
            windows: false,
            refused: vec![Refusal { path: link, reason: RefusalReason::UnknownInstall }],
        }),
        "the folder the link sits in does not make what it leads to the native install"
    );
}
