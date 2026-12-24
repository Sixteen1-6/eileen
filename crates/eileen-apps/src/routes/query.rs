//! Asking the registry for a page (BUILD.md section 2.5): the OS's own curl, its arguments and
//! environment, and what its end means. The tool handler starts it through the supervisor.
//!
//! Everything is fixed but the page's address, which only [`super::registry`] builds, and the
//! time left. `--disable` turns off the user's `.curlrc`, which could add an output file, a
//! header with a token or another host. Only HTTPS from TLS 1.2 is allowed. No redirect is
//! followed, because there is no `--location`: a redirect's body reaches the parser, which
//! refuses it. There is no `--compressed`, so the cap counts the bytes the parser gets, and no
//! `--retry`, which makes curl 8.14 end an HTTP error with code 0
//! (<https://github.com/curl/curl/issues/17554>). HTTP/1.1 is enough for one small page.
//!
//! curl is started by its full path, never through `PATH`, where a planted one would win, and
//! gets only the few variables `PASSED` lists, so tokens in the environment stay here. The
//! registry learns that Eileen asks and about which app, and nothing about the user.
//!
//! curl stops on its own at the deadline and the size cap. The handler still kills it at the
//! deadline and reads at most one byte past [`MAX_REPLY_BYTES`].

use std::ffi::OsString;
use std::path::PathBuf;

use super::registry::{MAX_REPLY_BYTES, PageUrl};

/// How long one lookup may take, all its pages together, in milliseconds.
pub const LOOKUP_DEADLINE_MS: u64 = 10_000;
/// How long curl may spend connecting, in seconds.
const CONNECT_TIMEOUT_S: u64 = 5;
/// All the registry learns of who asks.
const USER_AGENT: &str = "eileen";

/// What curl gets of the environment: what Windows' TLS needs to start, and the proxy and
/// certificates of a network that has its own.
const PASSED: [&str; 11] = [
    "SystemRoot",
    "SystemDrive",
    "windir",
    "HTTPS_PROXY",
    "https_proxy",
    "ALL_PROXY",
    "all_proxy",
    "NO_PROXY",
    "no_proxy",
    "CURL_CA_BUNDLE",
    "SSL_CERT_FILE",
];

/// The command that asks for one page. curl gets no variable but those in `env`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageQuery {
    /// The OS's curl.
    pub program: PathBuf,
    /// Its arguments.
    pub args: Vec<String>,
    /// Its whole environment.
    pub env: Vec<(OsString, OsString)>,
}

impl PageQuery {
    /// The command for `page` when `left_ms` of the lookup's time is left. `var` reads Eileen's
    /// own environment.
    #[must_use]
    pub fn new(page: &PageUrl, left_ms: u64, var: impl Fn(&str) -> Option<OsString>) -> Self {
        let program = if cfg!(windows) {
            let windows = var("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
            PathBuf::from(windows).join("System32").join("curl.exe")
        } else {
            PathBuf::from("/usr/bin/curl")
        };
        // curl takes 0 as no limit at all.
        let left_ms = left_ms.clamp(1, LOOKUP_DEADLINE_MS);
        let max_time = format!("{}.{:03}", left_ms / 1000, left_ms % 1000);
        // curl reads `--disable` only as the first argument.
        let args = ["--disable", "--silent", "--show-error", "--fail", "--globoff", "--http1.1"]
            .into_iter()
            .chain(["--tlsv1.2", "--proto", "=https", "--user-agent", USER_AGENT])
            .chain(["--header", "Accept: application/json"])
            .map(str::to_owned)
            .chain(["--connect-timeout".to_owned(), CONNECT_TIMEOUT_S.to_string()])
            .chain(["--max-time".to_owned(), max_time])
            .chain(["--max-filesize".to_owned(), MAX_REPLY_BYTES.to_string()])
            .chain(["--url".to_owned(), page.as_str().to_owned()])
            .collect();
        let env = PASSED.iter().filter_map(|name| Some((name.into(), var(name)?))).collect();
        Self { program, args, env }
    }
}

/// Why a query gave no reply to parse.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum QueryFailure {
    /// The registry could not be reached: no name, no connection, no proxy, or a connection that
    /// broke off.
    #[error("the MCP registry could not be reached")]
    Unreachable,
    /// The lookup passed its deadline.
    #[error("the MCP registry did not answer within {} seconds", LOOKUP_DEADLINE_MS / 1000)]
    TimedOut,
    /// The reply passed the size cap.
    #[error("the MCP registry's reply was over the {MAX_REPLY_BYTES}-byte cap")]
    TooLarge,
    /// The registry answered with an HTTP error, which curl names in the log.
    #[error("the MCP registry answered with an error")]
    Refused,
    /// The TLS handshake or the certificate check failed.
    #[error("no secure connection to the MCP registry could be made")]
    Insecure,
    /// curl failed for another reason.
    #[error("the registry query failed (curl exit code {0:?})")]
    Other(Option<i32>),
}

impl QueryFailure {
    /// What the end of a curl run means: `killed` when the handler killed it at the deadline,
    /// which says nothing through the exit code (on Windows a killed job exits with code 1),
    /// else curl's exit code (`None` when a signal ended it). Exit code 0 is not a failure and
    /// gives `None`.
    #[must_use]
    pub const fn from_exit(code: Option<i32>, killed: bool) -> Option<Self> {
        if killed {
            return Some(Self::TimedOut);
        }
        let Some(code) = code else {
            return Some(Self::Other(None));
        };
        Some(match code {
            0 => return None,
            5..=7 | 18 | 52 | 55 | 56 | 97 => Self::Unreachable,
            22 => Self::Refused,
            28 => Self::TimedOut,
            35 | 51 | 53 | 54 | 58 | 59 | 60 | 66 | 77 | 80 | 83 | 90 | 91 => Self::Insecure,
            63 => Self::TooLarge,
            other => Self::Other(Some(other)),
        })
    }
}

#[cfg(test)]
mod tests;
