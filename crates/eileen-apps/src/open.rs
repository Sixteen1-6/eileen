//! The per-call decisions of `apps_open_path` and `apps_open_uri` (BUILD.md section 2.7, "Files,
//! folders and deep links"): the tier of opening a path, from the runtime's `PathFact` and the
//! named app, and whether a URI's scheme may be opened at all.
//!
//! Both are conservative on their own: a path the runtime did not classify is tier 2, and the
//! extension and app checks here repeat the runtime's `runs_code` rather than trust it alone.
//! The egress rule for paths that open the web once a job is tainted (section 2.12) is the
//! core's, since only the core knows the job's taint.

use eileen_contracts::core_io::{PathClass, PathFact};
use eileen_contracts::jobs::Tier;
use eileen_contracts::tools::apps::AppsOpenPath;

mod linux;

/// The argument of `apps_open_path` whose `PathFact` decides the tier.
const PATH_ARG: &str = "path";

/// Extensions that run code when opened: section 2.7's list, plus the Windows package and
/// launcher types that install or start an app. Linux's are in [`linux`].
const RUNS_CODE_EXTENSIONS: &[&str] = &[
    "exe",
    "com",
    "bat",
    "cmd",
    "ps1",
    "vbs",
    "vbe",
    "js",
    "jse",
    "wsf",
    "wsh",
    "hta",
    "msi",
    "msp",
    "scr",
    "cpl",
    "reg",
    "jar",
    "py",
    "pyw",
    "pif",
    "application",
    "appref-ms",
    "appinstaller",
    "msix",
    "msixbundle",
    "appx",
    "appxbundle",
];

/// Apps that start a shell or an interpreter (section 2.7), by file stem. Linux's are in
/// [`linux`].
const INTERPRETERS: &[&str] = &[
    "powershell",
    "pwsh",
    "cmd",
    "wscript",
    "cscript",
    "mshta",
    "node",
    "bash",
    "sh",
    "zsh",
    "wsl",
    "rundll32",
    "regsvr32",
    "msiexec",
    "py",
    "pyw",
];

/// The longest URI `apps_open_uri` reads.
const MAX_URI_LEN: usize = 2048;

/// Schemes no setting can approve: the web and files have their own tools, and the rest run
/// code, read files or have carried remote-code bugs. Linux's are in [`linux`].
const NEVER_ALLOWED: &[&str] = &[
    "http",
    "https",
    "file",
    "ftp",
    "smb",
    "javascript",
    "vbscript",
    "data",
    "blob",
    "about",
    "shell",
    "mhtml",
    "mk",
    "its",
    "ms-its",
    "res",
    "hcp",
    "ms-msdt",
    "search",
    "search-ms",
    "ms-search",
    "ms-officecmd",
    "ms-appinstaller",
    "ms-cxh",
    "ms-cxh-full",
];

/// The tier of one `apps_open_path` call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpenPathTier {
    /// The tier.
    pub tier: Tier,
    /// A tier-2 open that only a click on the HUD may approve, never a voice.
    pub hud_only: bool,
    /// Why.
    pub reason: OpenPathReason,
}

/// Why an `apps_open_path` call got its tier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenPathReason {
    /// A document or folder: tier 1.
    Document,
    /// Eileen's data, a credential or a browser profile: tier 3.
    Protected(PathClass),
    /// Opening it runs code: tier 2, HUD only.
    RunsCode,
    /// `with_app` names a shell, an interpreter or a script: tier 2, HUD only.
    Interpreter,
    /// The runtime gave no usable fact for the path: tier 2, HUD only.
    Unclassified,
}

impl OpenPathTier {
    const fn new(reason: OpenPathReason) -> Self {
        let (tier, hud_only) = match reason {
            OpenPathReason::Document => (Tier::Reversible, false),
            OpenPathReason::Protected(_) => (Tier::Blocked, false),
            OpenPathReason::RunsCode
            | OpenPathReason::Interpreter
            | OpenPathReason::Unclassified => (Tier::Consequential, true),
        };
        Self { tier, hud_only, reason }
    }
}

/// The tier of opening `args.path`, from the runtime's facts for the call.
///
/// The runtime gives one fact for each name the path reaches (a hard link's other names, a
/// shortcut's target), in no order that says which matters, so the strictest of them decides.
#[must_use]
pub fn open_path_tier(args: &AppsOpenPath, facts: &[PathFact]) -> OpenPathTier {
    let facts: Vec<&PathFact> = facts.iter().filter(|fact| fact.arg == PATH_ARG).collect();
    let protected = facts.iter().map(|fact| fact.class).find(|class| {
        matches!(class, PathClass::EileenData | PathClass::Credential | PathClass::BrowserProfile)
    });
    let runs_code = runs_code_by_name(&args.path)
        || facts.iter().any(|fact| fact.runs_code || runs_code_by_name(fact.canonical.get()));
    let unclassified =
        facts.is_empty() || facts.iter().any(|fact| fact.class == PathClass::Unknown);
    let reason = if let Some(class) = protected {
        OpenPathReason::Protected(class)
    } else if runs_code {
        OpenPathReason::RunsCode
    } else if args.with_app.as_deref().is_some_and(is_interpreter) {
        OpenPathReason::Interpreter
    } else if unclassified {
        OpenPathReason::Unclassified
    } else {
        OpenPathReason::Document
    };
    OpenPathTier::new(reason)
}

/// Whether a file name's extension runs code. Windows drops trailing dots and spaces, so
/// `setup.exe. ` opens `setup.exe`.
fn runs_code_by_name(path: &str) -> bool {
    extension(path).is_some_and(|ext| runs_code_extension(&ext))
}

/// Whether a lowercase extension runs code, on whichever OS: one OS's entry can only raise the
/// tier on another.
fn runs_code_extension(ext: &str) -> bool {
    RUNS_CODE_EXTENSIONS.contains(&ext) || linux::RUNS_CODE_EXTENSIONS.contains(&ext)
}

/// Whether an app name, a bare name or a full path, starts a shell or an interpreter, or is a
/// script itself.
fn is_interpreter(app: &str) -> bool {
    let name = file_name(app).to_ascii_lowercase();
    let name = linux::app_name(&name, app.contains(['/', '\\']));
    let (stem, ext) = match name.rsplit_once('.') {
        Some((stem, ext)) => (stem, Some(ext)),
        None => (name, None),
    };
    let script = ext.is_some_and(|ext| !matches!(ext, "exe" | "com") && runs_code_extension(ext));
    let listed = |name: &str| {
        name.starts_with("python")
            || INTERPRETERS.contains(&name)
            || linux::INTERPRETERS.contains(&name)
    };
    script || listed(stem) || linux::listed_names(name).into_iter().any(listed)
}

/// The last component of a path, with Windows' trailing dots and spaces removed.
fn file_name(path: &str) -> &str {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    name.trim_end_matches(['.', ' '])
}

/// The lowercase extension of a path's last component.
fn extension(path: &str) -> Option<String> {
    let (_, ext) = file_name(path).rsplit_once('.')?;
    (!ext.is_empty()).then(|| ext.to_ascii_lowercase())
}

/// A URI `apps_open_uri` may open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UriScheme {
    /// `ms-settings:`, a Settings page.
    Settings,
    /// `mailto:`, which only opens a draft for the user to send.
    MailCompose,
    /// An app protocol the user approved in `permissions.uri_schemes`, lowercase.
    Approved(String),
}

/// Why `apps_open_uri` refused a URI. The messages are the sentences Eileen shows.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum UriRefusal {
    /// No scheme, a bad one, spaces or control characters, or over 2048 characters.
    #[error("That link is not well formed, so Eileen will not open it.")]
    Malformed,
    /// A scheme no setting can approve.
    #[error("Eileen never opens `{0}:` links.")]
    NeverAllowed(String),
    /// A scheme the user has not approved.
    #[error("`{0}:` is not an approved app link. Approve it in settings to let Eileen open it.")]
    NotApproved(String),
    /// A `mailto:` link that would attach a file.
    #[error("Eileen does not open mail links that attach files.")]
    MailAttachment,
}

/// Checks a URI against the allowlist: `ms-settings:`, `mailto:` without attachments, and the
/// schemes in `approved` (`permissions.uri_schemes`, with or without the colon). The web,
/// files and the schemes in the `NEVER_ALLOWED` tables are refused even when approved.
pub fn check_uri(uri: &str, approved: &[String]) -> Result<UriScheme, UriRefusal> {
    if uri.len() > MAX_URI_LEN || uri.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(UriRefusal::Malformed);
    }
    let (scheme, rest) = uri.split_once(':').ok_or(UriRefusal::Malformed)?;
    if !scheme_ok(scheme) {
        return Err(UriRefusal::Malformed);
    }
    let scheme = scheme.to_ascii_lowercase();
    if NEVER_ALLOWED.contains(&scheme.as_str()) || linux::NEVER_ALLOWED.contains(&scheme.as_str()) {
        return Err(UriRefusal::NeverAllowed(scheme));
    }
    match scheme.as_str() {
        "ms-settings" => Ok(UriScheme::Settings),
        "mailto" if attaches(rest) => Err(UriRefusal::MailAttachment),
        "mailto" => Ok(UriScheme::MailCompose),
        _ if approved
            .iter()
            .any(|entry| entry.trim_end_matches(':').eq_ignore_ascii_case(&scheme)) =>
        {
            Ok(UriScheme::Approved(scheme))
        }
        _ => Err(UriRefusal::NotApproved(scheme)),
    }
}

/// RFC 3986's scheme: a letter, then letters, digits, `+`, `-` and `.`.
fn scheme_ok(scheme: &str) -> bool {
    scheme.bytes().next().is_some_and(|b| b.is_ascii_alphabetic())
        && scheme.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
}

/// Whether a `mailto:` link's query names an attachment (`attach`, `attachment`), in any case
/// and percent-encoded or not.
fn attaches(rest: &str) -> bool {
    let Some((_, query)) = rest.split_once('?') else { return false };
    query.split('&').any(|field| {
        let key = field.split_once('=').map_or(field, |(key, _)| key);
        percent_decoded(key).to_ascii_lowercase().starts_with(b"attach")
    })
}

/// The bytes of `text` with each `%XX` escape decoded; a `%` without two hex digits stays.
fn percent_decoded(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while let Some(&byte) = bytes.get(i) {
        let escaped = (byte == b'%')
            .then(|| bytes.get(i + 1..i + 3))
            .flatten()
            .filter(|hex| hex.iter().all(u8::is_ascii_hexdigit))
            .and_then(|hex| std::str::from_utf8(hex).ok())
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        let (decoded, width) = escaped.map_or((byte, 1), |decoded| (decoded, 3));
        out.push(decoded);
        i += width;
    }
    out
}

#[cfg(test)]
mod tests {
    use eileen_contracts::core_io::{PathAccess, PathClass, PathFact};
    use eileen_contracts::ids::Personal;
    use eileen_contracts::jobs::Tier;
    use eileen_contracts::tools::apps::AppsOpenPath;

    use super::{
        OpenPathReason, UriRefusal, UriScheme, check_uri, open_path_tier, percent_decoded,
    };

    fn args(path: &str, with_app: Option<&str>) -> AppsOpenPath {
        AppsOpenPath { path: path.to_owned(), with_app: with_app.map(str::to_owned) }
    }

    fn fact(class: PathClass, canonical: &str) -> PathFact {
        PathFact {
            arg: "path".to_owned(),
            class,
            access: PathAccess::Open,
            canonical: Personal::new(canonical.to_owned()),
            runs_code: false,
            opens_web: false,
            git_component: false,
            program_settings: false,
        }
    }

    fn tier(
        path: &str,
        with_app: Option<&str>,
        facts: &[PathFact],
    ) -> (Tier, bool, OpenPathReason) {
        let decided = open_path_tier(&args(path, with_app), facts);
        (decided.tier, decided.hud_only, decided.reason)
    }

    #[test]
    fn documents_and_folders_are_tier_one() {
        let doc = r"C:\Users\me\Documents\cut.docx";
        assert_eq!(
            tier(doc, None, &[fact(PathClass::Elsewhere, doc)]),
            (Tier::Reversible, false, OpenPathReason::Document)
        );
        let folder = r"C:\Users\me\Videos";
        assert_eq!(
            tier(folder, Some("explorer"), &[fact(PathClass::JobFolder, folder)]).0,
            Tier::Reversible
        );
    }

    #[test]
    fn protected_paths_are_tier_three() {
        for class in [PathClass::EileenData, PathClass::Credential, PathClass::BrowserProfile] {
            let decided = tier(r"C:\x\notes.txt", None, &[fact(class, r"C:\x\notes.txt")]);
            assert_eq!(
                decided,
                (Tier::Blocked, false, OpenPathReason::Protected(class)),
                "{class:?}"
            );
        }
        let mut code = fact(PathClass::Credential, r"C:\x\run.exe");
        code.runs_code = true;
        assert_eq!(tier(r"C:\x\run.exe", None, &[code]).0, Tier::Blocked, "tier 3 wins over code");
    }

    #[test]
    fn code_is_tier_two_on_the_hud_only() {
        let mut lnk = fact(PathClass::Elsewhere, r"C:\Users\me\Desktop\tool.lnk");
        lnk.runs_code = true;
        let runs = (Tier::Consequential, true, OpenPathReason::RunsCode);
        assert_eq!(tier(r"C:\Users\me\Desktop\tool.lnk", None, &[lnk]), runs, "the runtime's fact");
        for path in [
            r"C:\d\setup.EXE",
            r"C:\d\a.ps1",
            "/home/me/x.py",
            r"C:\d\setup.exe. ",
            r"C:\d\app.msix",
        ] {
            assert_eq!(tier(path, None, &[fact(PathClass::Elsewhere, path)]), runs, "{path:?}");
        }
        let alias = fact(PathClass::Elsewhere, r"C:\d\payload.bat");
        assert_eq!(
            tier(r"C:\d\innocent.txt", None, &[alias]),
            runs,
            "the canonical path's extension"
        );
    }

    #[test]
    fn interpreters_and_scripts_as_the_app_are_tier_two_on_the_hud_only() {
        let doc = r"C:\d\notes.txt";
        let interp = (Tier::Consequential, true, OpenPathReason::Interpreter);
        for app in [
            "powershell",
            "PWSH.EXE",
            r"C:\Windows\System32\cmd.exe",
            "python3.12",
            "pythonw",
            "wsl",
            "rundll32",
            "mshta.exe",
            "evil.bat",
            "launcher.ps1",
            "cmd.exe. ",
        ] {
            assert_eq!(tier(doc, Some(app), &[fact(PathClass::Elsewhere, doc)]), interp, "{app}");
        }
        for app in ["notepad", "Photoshop.exe", "Resolve", "code"] {
            assert_eq!(
                tier(doc, Some(app), &[fact(PathClass::Elsewhere, doc)]).0,
                Tier::Reversible,
                "{app}"
            );
        }
    }

    #[test]
    fn an_unclassified_path_is_tier_two_on_the_hud_only() {
        let unclassified = (Tier::Consequential, true, OpenPathReason::Unclassified);
        assert_eq!(tier(r"C:\d\notes.txt", None, &[]), unclassified, "no fact");
        assert_eq!(tier(r"C:\d\*.txt", None, &[fact(PathClass::Unknown, "*")]), unclassified);
        let mut other = fact(PathClass::Elsewhere, r"C:\d\notes.txt");
        other.arg = "with_app".to_owned();
        assert_eq!(
            tier(r"C:\d\notes.txt", None, &[other]),
            unclassified,
            "another argument's fact"
        );
    }

    #[test]
    fn the_strictest_name_a_path_reaches_decides() {
        let doc = "/home/me/notes.txt";
        let named =
            |class, canonical: &str| [fact(PathClass::JobFolder, doc), fact(class, canonical)];
        let mut marked = named(PathClass::Elsewhere, "/home/me/tool");
        marked[1].runs_code = true;
        let rows = [
            (named(PathClass::Elsewhere, "/home/me/copy.txt"), OpenPathReason::Document),
            (named(PathClass::Elsewhere, r"C:\d\run.ps1"), OpenPathReason::RunsCode),
            (marked, OpenPathReason::RunsCode),
            (named(PathClass::Unknown, doc), OpenPathReason::Unclassified),
            (
                named(PathClass::Credential, "/home/me/.ssh/id_ed25519"),
                OpenPathReason::Protected(PathClass::Credential),
            ),
        ];
        for (mut facts, reason) in rows {
            assert_eq!(tier(doc, None, &facts).2, reason, "{facts:?}");
            facts.reverse();
            assert_eq!(tier(doc, None, &facts).2, reason, "in either order: {facts:?}");
        }
    }

    #[test]
    fn settings_and_mail_drafts_open_without_approval() {
        assert_eq!(check_uri("ms-settings:sound", &[]), Ok(UriScheme::Settings));
        assert_eq!(check_uri("MS-Settings:privacy-microphone", &[]), Ok(UriScheme::Settings));
        assert_eq!(
            check_uri("mailto:someone@example.com?subject=Cut%20ready", &[]),
            Ok(UriScheme::MailCompose)
        );
        for attach in [
            "mailto:a@b.c?attach=C:\\x.txt",
            "mailto:a@b.c?subject=x&Attachment=/etc/passwd",
            "mailto:a@b.c?%61ttach=x",
            "mailto:a@b.c?%41%54TACHMENT=x",
        ] {
            assert_eq!(check_uri(attach, &[]), Err(UriRefusal::MailAttachment), "{attach}");
        }
    }

    #[test]
    fn app_protocols_need_approval_and_some_never_open() {
        let approved = vec![
            "spotify:".to_owned(),
            "Zoommtg".to_owned(),
            "ms-msdt".to_owned(),
            "https".to_owned(),
        ];
        assert_eq!(
            check_uri("spotify:track:4uLU6hMCjMI75M1A2tKUQC", &approved),
            Ok(UriScheme::Approved("spotify".to_owned()))
        );
        assert_eq!(
            check_uri("zoommtg:join?confno=1", &approved),
            Ok(UriScheme::Approved("zoommtg".to_owned()))
        );
        assert_eq!(
            check_uri("slack:open", &approved),
            Err(UriRefusal::NotApproved("slack".to_owned()))
        );
        for never in [
            "ms-msdt:/id",
            "HTTPS://example.com",
            "file:///C:/x",
            "search-ms:query=x",
            "javascript:alert(1)",
        ] {
            assert!(
                matches!(check_uri(never, &approved), Err(UriRefusal::NeverAllowed(_))),
                "{never}"
            );
        }
    }

    #[test]
    fn malformed_uris_are_refused() {
        for bad in [
            "",
            "no-scheme",
            ":x",
            "1abc:x",
            "a_b:x",
            "ms-settings:sound page",
            "mailto:a@b.c\r\nbcc:x",
            "spotify:\u{7}",
        ] {
            assert_eq!(check_uri(bad, &[]), Err(UriRefusal::Malformed), "{bad:?}");
        }
        let long = format!("ms-settings:{}", "a".repeat(2048));
        assert_eq!(check_uri(&long, &[]), Err(UriRefusal::Malformed), "over 2048 characters");
    }

    #[test]
    fn only_complete_hex_escapes_decode() {
        assert_eq!(percent_decoded("%41%zz%4"), b"A%zz%4");
        assert_eq!(percent_decoded("%+1%-1x"), b"%+1%-1x", "no sign in an escape");
        assert_eq!(percent_decoded("%e2%9C%93"), "\u{2713}".as_bytes());
    }

    #[test]
    fn refusals_read_as_sentences() {
        let message = UriRefusal::NotApproved("slack".to_owned()).to_string();
        assert_eq!(
            message,
            "`slack:` is not an approved app link. Approve it in settings to let Eileen open it."
        );
        assert!(UriRefusal::NeverAllowed("file".to_owned()).to_string().ends_with('.'));
    }
}
