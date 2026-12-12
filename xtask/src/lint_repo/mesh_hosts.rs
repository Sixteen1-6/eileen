//! Mesh M0 (D91). Count all hosts so reviewers can see changes in upstream destinations.
//! Only company domains fail the check. Third-party hosts belong on the strip list.

use std::collections::BTreeMap;

use super::{Check, Finding, Tree, TreeError};

const MAX_BYTES: u64 = 1024 * 1024;
const DENIED: &str = include_str!("../../data/mesh-denied-hosts.txt");

/// Count every occurrence, with one finding at the first occurrence of each denied host.
pub(super) fn check(
    tree: &dyn Tree,
    findings: &mut Vec<Finding>,
) -> Result<BTreeMap<String, usize>, TreeError> {
    let denied: Vec<_> = DENIED
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect();
    let mut counts = BTreeMap::new();
    for path in tree.files().iter().filter(|path| path.starts_with("mesh/")) {
        let Some(text) = tree.read_bounded(path, MAX_BYTES)? else { continue };
        for (index, line) in text.lines().enumerate() {
            scan(line, |host| {
                let host = host.to_ascii_lowercase();
                if denied.iter().any(|domain| matches_domain(&host, domain))
                    && !counts.contains_key(&host)
                {
                    findings.push(Finding::new(
                        Check::MeshHosts,
                        path,
                        Some(index + 1),
                        format!("Mesh names the company host `{host}`"),
                        "remove the reference from mesh/ (decision D91)",
                    ));
                }
                *counts.entry(host).or_default() += 1;
            });
        }
    }
    Ok(counts)
}

fn matches_domain(host: &str, domain: &str) -> bool {
    host.strip_suffix(domain).is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
}

/// Isolate URLs before looking for bare names so that neither user information nor a
/// filename in the path counts as a second host.
fn scan(line: &str, mut record: impl FnMut(&str)) {
    for word in line.split(|c: char| c.is_whitespace() || "\"'`<>(){},;|".contains(c)) {
        let url = word.split_once("://").map(|(_, rest)| rest).or_else(|| word.strip_prefix("//"));
        if let Some(rest) = url {
            if let Some(host) = url_host(rest) {
                record(host);
            }
            continue;
        }
        for token in word.split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '.' | '-')) {
            let name = token.trim_matches('.');
            if let Some((_, suffix)) = name.rsplit_once('.')
                && suffix.len() >= 2
                && (suffix.bytes().all(|b| b.is_ascii_alphabetic()) || suffix.starts_with("xn--"))
                && valid_name(name)
            {
                record(name);
            }
        }
    }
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

fn valid_name(name: &str) -> bool {
    name.len() <= 253
        && name.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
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
    fn binary_and_oversized_files_are_skipped() {
        let (code, report) = fixture("skipped", |root| {
            let dir = root.join("mesh/cli");
            fs::create_dir_all(dir.join("node_modules/pkg")).unwrap();
            fs::write(dir.join("node_modules/pkg/index.js"), "autonomous.ai").unwrap();
            fs::write(dir.join("nul"), b"autonomous.ai\0").unwrap();
            fs::write(dir.join("invalid"), b"autonomous.ai\xff").unwrap();
            let mut bytes = b"autonomous.ai ".to_vec();
            bytes.resize(1024 * 1024 + 1, b' ');
            fs::write(dir.join("large"), bytes).unwrap();
            let mut at_limit = b"example.org ".to_vec();
            at_limit.resize(1024 * 1024, b' ');
            fs::write(dir.join("limit"), at_limit).unwrap();
        });
        assert_eq!(code, ExitCode::SUCCESS, "{report}");
        assert!(!report.contains("autonomous.ai"), "{report}");
        assert!(report.contains("example.org 1"), "{report}");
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
