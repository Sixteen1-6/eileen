//! Mesh M0 (D91). Count all hosts so reviewers can see changes in upstream destinations.
//! Only company domains fail the check. Third-party hosts belong on the strip list.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read};

use super::{Check, Finding, Tree, TreeError, has_extension};

const MAX_LINE_BYTES: u64 = 1024 * 1024;
const DENIED: &str = include_str!("../../data/mesh-denied-hosts.txt");
const FILE_SUFFIXES: &[&str] = &[
    "ts", "tsx", "js", "jsx", "mts", "cts", "mjs", "cjs", "json", "toml", "css", "html", "svg",
    "png", "txt", "yaml", "yml", "lock",
];

fn denied(host: &str) -> bool {
    DENIED.lines().map(str::trim).filter(|s| !s.is_empty() && !s.starts_with('#')).any(|domain| {
        host.strip_suffix(domain).is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
    })
}

/// Count every occurrence, with one finding at the first occurrence of each denied host.
pub(super) fn check(
    tree: &dyn Tree,
    findings: &mut Vec<Finding>,
) -> Result<BTreeMap<String, usize>, TreeError> {
    let mut counts = BTreeMap::new();
    for path in tree.files().iter().filter(|path| path.starts_with("mesh/")) {
        for (host, hits) in scan_file(path, tree.reader(path)?)? {
            if !counts.contains_key(&host) && denied(&host) {
                findings.push(Finding::new(
                    Check::MeshHosts,
                    path,
                    Some(hits.first_line),
                    format!("Mesh names the company host `{host}`"),
                    "remove the reference from mesh/ (decision D91)",
                ));
            }
            *counts.entry(host).or_default() += hits.count;
        }
    }
    Ok(counts)
}

#[derive(PartialEq, Eq)]
struct Hits {
    first_line: usize,
    count: usize,
}

/// Keep counts local until EOF. A NUL or invalid UTF-8 anywhere makes the whole file binary.
fn scan_file(path: &str, reader: impl Read) -> Result<BTreeMap<String, Hits>, TreeError> {
    let source = ["ts", "tsx", "js", "jsx", "mts", "cts", "mjs", "cjs", "rs", "dart"]
        .iter()
        .any(|ext| has_extension(path, ext));
    let mut hosts = BTreeMap::new();
    let mut reader = BufReader::new(reader);
    let mut bytes = Vec::new();
    for line in 1.. {
        bytes.clear();
        let size = reader
            .by_ref()
            .take(MAX_LINE_BYTES + 1)
            .read_until(b'\n', &mut bytes)
            .map_err(|error| TreeError(format!("cannot read {path}:{line}: {error}")))?;
        if size == 0 {
            break;
        }
        if bytes.contains(&0) {
            return Ok(BTreeMap::new());
        }
        // A split character at the byte limit is not evidence that a file is binary.
        let overlong = size as u64 > MAX_LINE_BYTES && !bytes.ends_with(b"\n");
        let text = match str::from_utf8(&bytes) {
            Ok(text) if !overlong => text,
            Err(error) if !overlong || error.error_len().is_some() => return Ok(BTreeMap::new()),
            _ => {
                return Err(TreeError(format!(
                    "mesh-hosts cannot scan {path}:{line}: line exceeds 1 MiB. \
                     Split the line and rerun cargo xtask lint-repo --check mesh-hosts"
                )));
            }
        };
        scan(text, source, |host| {
            hosts
                .entry(host.to_ascii_lowercase())
                .or_insert(Hits { first_line: line, count: 0 })
                .count += 1;
        });
    }
    Ok(hosts)
}

/// Treat a template expression as a boundary before splitting at braces. Look for every
/// explicit URL, including callbacks, without interpreting user information or paths as hosts.
fn scan(line: &str, source: bool, mut record: impl FnMut(&str)) {
    // Internationalized names can also use these three label separators.
    let dots = ['。', '．', '｡'];
    let normalized = line.contains(dots).then(|| line.replace(dots, "."));
    let line = normalized.as_deref().unwrap_or(line);
    let delimiter = |c: char| c.is_whitespace() || "\"'`<>(){},;|".contains(c);
    for fragment in line.split("${") {
        let mut after_quote = false;
        for token in fragment.split_inclusive(delimiter) {
            let in_code = source && !after_quote;
            after_quote = token.ends_with(['"', '\'', '`']);
            let word = token.trim_end_matches(delimiter);
            if word.is_empty() {
                continue;
            }
            let urls =
                word.strip_prefix("//").or_else(|| word.split_once("://").map(|(_, url)| url));
            if let Some(urls) = urls {
                for host in urls.split("://").filter_map(url_host) {
                    record(host);
                }
            } else if let Some(host) = bare_host(word, in_code) {
                record(host);
            }
        }
    }
}

/// Keep whole values such as host=example.org:443. Splitting on punctuation inside a path
/// would turn an import like ./helper.ts into a destination.
fn bare_host(word: &str, in_code: bool) -> Option<&str> {
    let head = word.split(['/', '?', '#']).next()?;
    let value = head.rsplit('=').next()?.trim_matches(['[', ']', '*', '!', '.']);
    let mut parts = value.split(':');
    let name = parts.next()?.trim_matches('.');
    let (_, suffix) = name.rsplit_once('.')?;
    if suffix.len() < 2
        || !(suffix.chars().all(char::is_alphabetic) || suffix.starts_with("xn--"))
        || !valid_name(name)
        || FILE_SUFFIXES.iter().any(|ext| suffix.eq_ignore_ascii_case(ext))
    {
        return None;
    }
    // Unquoted dotted expressions in source are usually member accesses. Keep host:port
    // pairs and never rely on the source heuristic to exclude a company domain.
    let port = parts.next().is_some_and(|s| s.parse::<u16>().is_ok());
    (!in_code || port || denied(&name.to_ascii_lowercase())).then_some(name)
}

/// URLs can also name a single machine, a loopback address or a bracketed IPv6 address.
fn url_host(rest: &str) -> Option<&str> {
    let authority = rest.split(['/', '?', '#']).next()?;
    let server = authority.rsplit('@').next()?;
    if let Some(bracketed) = server.strip_prefix('[') {
        let (ip, _) = bracketed.split_once(']')?;
        return ip.parse::<std::net::Ipv6Addr>().is_ok().then_some(ip);
    }
    let host = server.split(':').next()?.trim_end_matches(['.', '!', ']', '*']);
    valid_name(host).then_some(host)
}

/// Keep Unicode labels as written. The company suffix is ASCII and can be checked directly.
fn valid_name(name: &str) -> bool {
    name.chars().count() <= 253
        && name.split('.').all(|label| {
            (1..=63).contains(&label.chars().count())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label.chars().all(|c| {
                    c.is_ascii_alphanumeric() || c == '-' || (!c.is_ascii() && !c.is_control())
                })
        })
}

/// Arbitrary file bytes exercise binary detection and the line cap. Each host must survive
/// a round trip through a callback in a template, even if the outer URL names the same host.
pub(crate) fn fuzz(data: &[u8]) -> Result<(), &'static str> {
    let hosts = match scan_file("mesh/input", data) {
        Ok(hosts) => hosts,
        Err(_) if data.split(|&b| b == b'\n').any(|line| line.len() as u64 > MAX_LINE_BYTES) => {
            return Ok(());
        }
        Err(_) => return Err("a bounded in-memory file could not be scanned"),
    };
    if !hosts.is_empty() && (data.contains(&0) || str::from_utf8(data).is_err()) {
        return Err("a binary file contributed hosts");
    }
    let source = scan_file("mesh/input.ts", data).map_err(|_| "source changed the line cap")?;
    for (host, hits) in &hosts {
        if denied(host) && source.get(host) != Some(hits) {
            return Err("the source filter changed a company host's count or first line");
        }
        let authority = if host.contains(':') { format!("[{host}]") } else { host.clone() };
        let template = format!("https://example.org/?next=wss://{authority}${{path}}");
        let mut seen = Vec::new();
        scan(&template, true, |name| seen.push(name.to_owned()));
        if seen != ["example.org", host.as_str()] {
            return Err("a host changed or disappeared in a template callback");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;
    use std::process::ExitCode;

    use crate::lint_repo;

    fn fixture(name: &str, seed: impl FnOnce(&Path)) -> (ExitCode, String) {
        let root = std::env::temp_dir().join(format!("xtask-mesh-{name}-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        seed(&root);
        let mut out = Vec::new();
        let result = lint_repo::main(&root, Some("mesh-hosts"), &mut out);
        fs::remove_dir_all(root).unwrap();
        (result.unwrap(), String::from_utf8(out).unwrap())
    }

    fn source(name: &str, text: &str) -> (ExitCode, String) {
        fixture(name, |root| {
            fs::create_dir_all(root.join("mesh")).unwrap();
            fs::write(root.join("mesh/config.ts"), text).unwrap();
        })
    }

    #[test]
    fn template_path_keeps_the_literal_host() {
        let (code, report) =
            source("template", "const url = `wss://harness-api.autonomous.ai${path}`");
        assert_eq!(code, ExitCode::from(crate::EXIT_FINDINGS), "{report}");
        assert!(report.contains("harness-api.autonomous.ai 1\n"), "{report}");
    }

    #[test]
    fn redirect_counts_each_authority_but_not_path_segments() {
        let (code, report) = source(
            "redirect",
            "https://example.org/login?redirect_uri=https://harness.autonomous.ai/callback\n\
             //example.org/autonomous.ai?next=http://a.test/?url=https://b.test/file.ts",
        );
        assert_eq!(code, ExitCode::from(crate::EXIT_FINDINGS), "{report}");
        let hosts = "a.test 1\nb.test 1\nexample.org 2\nharness.autonomous.ai 1\n";
        assert!(report.contains(hosts), "{report}");
        assert!(!report.contains("file.ts"), "{report}");
    }

    #[test]
    fn international_subdomains_fail() {
        let (code, report) = source(
            "unicode",
            "https://café.autonomous.ai/\nhttps://例子.AutonomousDev.xyz/\n\
             https://例子。autonomousdev.xyz/",
        );
        assert_eq!(code, ExitCode::from(crate::EXIT_FINDINGS), "{report}");
        assert!(report.contains("café.autonomous.ai 1\n"), "{report}");
        assert!(report.contains("例子.autonomousdev.xyz 2\n"), "{report}");
    }

    #[test]
    fn source_inventory_excludes_member_access_and_files() {
        let (code, report) = source(
            "source",
            "console.log(process.env.TOKEN)\n\
             import './helper.ts'\n\
             const token = options.server.token;\n\
             const file = 'package.json';\n\
             const path = `/v1/${options.id}`; console.log(path.length);\n\
             const token2 = flag ? config.token: process.env.TOKEN;\n\
             const host = 'relay.example.org:443';\n\
             connect('api.example.net');",
        );
        assert_eq!(code, ExitCode::SUCCESS, "{report}");
        assert_eq!(
            report,
            "lint-repo: check mesh-hosts over 1 file\napi.example.net 1\nrelay.example.org 1\nlint-repo: passed\n"
        );
    }

    #[test]
    fn bare_hosts_stop_before_the_query_and_path() {
        let (code, report) = source(
            "bare-path",
            "const name = 'autonomous.ai/login?path=file.ts';\n\
             const other = 'example.org/path/autonomous.ai';",
        );
        assert_eq!(code, ExitCode::from(crate::EXIT_FINDINGS), "{report}");
        assert!(report.contains("autonomous.ai 1\nexample.org 1\n"), "{report}");
    }

    #[test]
    fn company_host_fails() {
        let (code, report) = fixture("company", |root| {
            fs::create_dir_all(root.join("mesh/cli")).unwrap();
            let text = "server\nhttps://Autonomous.AI:443/api\nhttps://autonomous.ai!\n";
            fs::write(root.join("mesh/cli/config"), text).unwrap();
        });
        assert_eq!(code, ExitCode::from(crate::EXIT_FINDINGS), "{report}");
        assert!(report.contains("check mesh-hosts failed at mesh/cli/config:2"), "{report}");
        assert!(report.contains("autonomous.ai 2"), "{report}");
    }

    #[test]
    fn clean_hosts_are_counted_in_order() {
        let (code, report) = fixture("clean", |root| {
            fs::create_dir_all(root.join("mesh")).unwrap();
            let bare = "notautonomous.ai (GitHub.com). autonomous.ai.example.org";
            let url = "https://autonomous.ai@github.com/autonomous.ai deepgram.com:443";
            fs::write(root.join("mesh/a"), bare).unwrap();
            fs::write(root.join("mesh/b"), url).unwrap();
            fs::write(root.join("outside"), "autonomous.ai").unwrap();
        });
        assert_eq!(code, ExitCode::SUCCESS, "{report}");
        let hosts = "autonomous.ai.example.org 1\ndeepgram.com 1\ngithub.com 2\nnotautonomous.ai 1";
        assert!(report.contains(hosts), "{report}");
    }

    #[test]
    fn binary_files_and_installed_packages_are_skipped() {
        let (code, report) = fixture("skipped", |root| {
            let dir = root.join("mesh/cli");
            fs::create_dir_all(dir.join("node_modules/pkg")).unwrap();
            fs::write(dir.join("node_modules/pkg/index.js"), "autonomous.ai").unwrap();
            fs::write(dir.join("nul"), b"autonomous.ai\n\0").unwrap();
            fs::write(dir.join("invalid"), b"autonomous.ai\n\xff").unwrap();
            fs::write(dir.join("binary"), vec![0xff; 1024 * 1024 + 1]).unwrap();
            let mut at_limit = b"example.org ".to_vec();
            at_limit.resize(1024 * 1024, b' ');
            fs::write(dir.join("limit"), at_limit).unwrap();
        });
        assert_eq!(code, ExitCode::SUCCESS, "{report}");
        assert!(!report.contains("autonomous.ai"), "{report}");
        assert!(report.contains("example.org 1"), "{report}");
    }

    #[test]
    fn large_lockfile_checks_hosts_past_one_mib() {
        let mut text = " ".repeat(1024 * 1024 - 1);
        text.push_str("\nhttps://autonomous.ai/file\nhttps://example.org\n");
        let (code, report) = fixture("large", |root| {
            fs::create_dir_all(root.join("mesh")).unwrap();
            fs::write(root.join("mesh/yarn.lock"), text).unwrap();
        });
        assert_eq!(code, ExitCode::from(crate::EXIT_FINDINGS), "{report}");
        assert!(report.contains("mesh/yarn.lock:2"), "{report}");
        assert!(report.contains("example.org 1"), "{report}");
    }

    #[test]
    fn an_overlong_line_names_the_unchecked_file() {
        let mut text = " ".repeat(1024 * 1024 - 1);
        text.push_str("界 https://autonomous.ai");
        let (code, report) = source("long-line", &text);
        assert_eq!(code, ExitCode::from(crate::EXIT_ERROR), "{report}");
        assert!(report.contains("mesh/config.ts:1"), "{report}");
        assert!(report.contains("1 MiB"), "{report}");
    }

    #[test]
    fn bare_subdomain_fails() {
        let (code, report) = fixture("staging", |root| {
            fs::create_dir_all(root.join("mesh")).unwrap();
            fs::write(root.join("mesh/.config"), "host = Auth.Staging.AutonomousDev.XYZ.").unwrap();
        });
        assert_eq!(code, ExitCode::from(crate::EXIT_FINDINGS), "{report}");
        assert!(report.contains("auth.staging.autonomousdev.xyz 1"), "{report}");
    }

    #[test]
    fn missing_mesh_passes() {
        let (code, report) = fixture("absent", |root| {
            fs::write(root.join("Cargo.toml"), "invalid TOML").unwrap();
        });
        assert_eq!(code, ExitCode::SUCCESS, "{report}");
    }

    #[test]
    fn full_suite_checks_mesh() {
        let mut tree = lint_repo::mem::MemTree::clean();
        tree.set("mesh/cli/config", "[wss://harness-api.autonomous.ai]");
        let findings = lint_repo::run(&tree).unwrap();
        assert_eq!(findings.len(), 1, "{findings:?}");
        assert_eq!(findings[0].check, lint_repo::Check::MeshHosts, "{findings:?}");
    }

    #[test]
    fn unknown_check_exits_two() {
        let args = ["lint-repo", "--check", "other"].map(std::ffi::OsString::from);
        let mut out = Vec::new();
        let code = crate::dispatch(args, &mut out).unwrap();
        assert_eq!(code, ExitCode::from(2), "a usage error");
        assert_eq!(out.as_slice(), b"xtask: unknown check `other`\n", "name the unknown check");
    }
}
