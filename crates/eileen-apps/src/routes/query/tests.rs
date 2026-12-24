use std::ffi::OsString;
use std::path::Path;

use super::{LOOKUP_DEADLINE_MS, PageQuery, QueryFailure};
use crate::routes::registry::{MAX_REPLY_BYTES, PageUrl};

fn query(left_ms: u64, var: impl Fn(&str) -> Option<OsString>) -> PageQuery {
    PageQuery::new(&PageUrl::new("resolve", None).unwrap(), left_ms, var)
}

/// The argument after `flag`.
fn after<'a>(query: &'a PageQuery, flag: &str) -> Option<&'a str> {
    let at = query.args.iter().position(|arg| arg == flag)?;
    query.args.get(at + 1).map(String::as_str)
}

#[test]
fn the_arguments_are_fixed_but_for_the_address_and_the_time_left() {
    let query = query(LOOKUP_DEADLINE_MS, |_| None);
    let cap = MAX_REPLY_BYTES.to_string();
    let url = "https://registry.modelcontextprotocol.io/v0.1/servers?search=resolve&version=latest&limit=100";
    assert_eq!(
        query.args,
        [
            "--disable",
            "--silent",
            "--show-error",
            "--fail",
            "--globoff",
            "--http1.1",
            "--tlsv1.2",
            "--proto",
            "=https",
            "--user-agent",
            "eileen",
            "--header",
            "Accept: application/json",
            "--connect-timeout",
            "5",
            "--max-time",
            "10.000",
            "--max-filesize",
            cap.as_str(),
            "--url",
            url,
        ],
        "--disable first, or curl reads the user's .curlrc; no --location, --retry or --output"
    );
}

#[test]
fn a_page_gets_the_time_the_lookup_has_left() {
    for (left_ms, max_time) in
        [(9_999, "9.999"), (1_050, "1.050"), (7, "0.007"), (0, "0.001"), (60_000, "10.000")]
    {
        let query = query(left_ms, |_| None);
        assert_eq!(after(&query, "--max-time"), Some(max_time), "{left_ms}");
    }
}

#[test]
fn curl_is_the_systems_own() {
    let windows = |name: &str| (name == "SystemRoot").then(|| OsString::from(r"D:\Windows"));
    let (found, unknown) = (query(1, windows).program, query(1, |_| None).program);
    if cfg!(windows) {
        assert_eq!(found, Path::new(r"D:\Windows\System32\curl.exe"));
        assert_eq!(unknown, Path::new(r"C:\Windows\System32\curl.exe"));
    } else {
        assert_eq!(found, Path::new("/usr/bin/curl"));
        assert_eq!(unknown, Path::new("/usr/bin/curl"));
    }
}

#[test]
fn curl_gets_the_proxy_and_none_of_the_users_tokens() {
    let ours = [
        ("https_proxy", "http://proxy.example:3128"),
        ("SSL_CERT_FILE", "/etc/ssl/office.pem"),
        ("GITHUB_TOKEN", "a-token"),
        ("PATH", "/home/someone/bin"),
        ("CURL_HOME", "/home/someone"),
        ("HOME", "/home/someone"),
    ];
    let var = |name: &str| {
        ours.iter().find(|(ours, _)| *ours == name).map(|(_, value)| OsString::from(value))
    };
    let expected: Vec<(OsString, OsString)> =
        ours.iter().take(2).map(|(name, value)| (name.into(), value.into())).collect();
    assert_eq!(query(1, var).env, expected);
}

#[test]
fn curl_exit_codes_become_failures() {
    let exit = |code| QueryFailure::from_exit(Some(code), false);
    assert_eq!(exit(0), None);
    for (codes, failure) in [
        ([5, 6, 7, 18, 52, 55, 56, 97].as_slice(), QueryFailure::Unreachable),
        (&[28], QueryFailure::TimedOut),
        (&[63], QueryFailure::TooLarge),
        (&[22], QueryFailure::Refused),
        (&[35, 58, 59, 60, 77, 83, 91], QueryFailure::Insecure),
        (&[1], QueryFailure::Other(Some(1))),
        (&[2], QueryFailure::Other(Some(2))),
    ] {
        for code in codes {
            assert_eq!(exit(*code), Some(failure), "{code}");
        }
    }
    assert_eq!(QueryFailure::from_exit(None, false), Some(QueryFailure::Other(None)), "a signal");
}

#[test]
fn a_kill_at_the_deadline_is_a_timeout_whatever_the_exit_code() {
    for code in [Some(1), None, Some(0), Some(137)] {
        assert_eq!(QueryFailure::from_exit(code, true), Some(QueryFailure::TimedOut), "{code:?}");
    }
}
