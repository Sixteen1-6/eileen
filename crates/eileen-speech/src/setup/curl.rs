//! The transport: the OS's own `curl`, run through the supervisor.
//!
//! BUILD.md reaches the network from Eileen's own code this way already (section 2.5's registry
//! query), so setup adds no HTTP or TLS crate, and Windows and macOS keep `curl` patched. It is
//! started by its full path, with no configuration file, an environment of the few variables it
//! needs, only the one scheme allowed and no redirects: where a redirect may go is for
//! [`super::fetch`] to say. The answer's head comes first on its output (`--include`), then the
//! file.
//!
//! `curl` itself gives up a connection that stays too slow. That ends a `curl` left behind on
//! macOS, where nothing stops a child when Ctrl+C ends setup. It is no limit on a whole download,
//! since `curl` starts its 30 s again at each burst: [`super::fetch`] has that one.

use std::ffi::OsString;
use std::io;
use std::path::PathBuf;
use std::pin::Pin;
use std::task::{Context, Poll};

use eileen_supervisor::{Child, ChildClass, ChildSpec, spawn};
use tokio::io::{AsyncBufReadExt as _, AsyncRead, AsyncReadExt as _, BufReader, ReadBuf};
use tokio::process::ChildStdout;

use super::fetch::{Answer, Head, NoAnswer, Transport};

/// The most read of an answer's heads, interim ones included. GitHub's are about 5 KiB.
const MAX_HEAD: u64 = 64 * 1024;
/// The most kept of what `curl` says went wrong.
const MAX_SAID: u64 = 300;
/// How long, in seconds, `curl` waits for a connection, and lets one be slower than [`SLOWEST`].
const PATIENCE: u32 = 30;
/// The slowest a download may be, in bytes a second.
const SLOWEST: u32 = 16 * 1024;
/// All a server learns of who asks.
const USER_AGENT: &str = "eileen-setup";

/// What `curl` gets of the environment: what Windows' TLS needs to start, and the proxy and
/// certificates of a network that has its own. The rest, tokens included, stays here.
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

/// `curl`'s exit codes for a failure that can pass: no name or connection, a cut or an empty
/// answer, a timeout, and a handshake that broke off.
const PASSING: [i32; 9] = [5, 6, 7, 18, 28, 35, 52, 55, 56];

/// The OS's `curl`.
pub(crate) struct Curl {
    program: PathBuf,
    env: Vec<(OsString, OsString)>,
    scheme: &'static str,
    /// [`PATIENCE`], but for the tests.
    patience: u32,
}

impl Curl {
    /// The one the OS ships, with the variables of [`PASSED`] that `var` has.
    pub(crate) fn new(var: impl Fn(&str) -> Option<OsString>) -> Self {
        let program = if cfg!(windows) {
            let windows = var("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
            PathBuf::from(windows).join("System32").join("curl.exe")
        } else {
            PathBuf::from("/usr/bin/curl")
        };
        let env = PASSED.iter().filter_map(|name| Some((name.into(), var(name)?))).collect();
        Self { program, env, scheme: "https://", patience: PATIENCE }
    }

    fn spec(&self, url: &str, from: u64) -> ChildSpec {
        let scheme = self.scheme.trim_end_matches("://");
        let patience = self.patience.to_string();
        // `--disable` is read only as the first argument. One version of HTTP, whichever `curl`
        // the OS has, leaves one kind of answer to read.
        let mut spec = ChildSpec::new("curl", &self.program)
            .args(["--disable", "--silent", "--show-error", "--globoff"])
            .args(["--include", "--suppress-connect-headers", "--http1.1", "--tlsv1.2"])
            .args(["--proto", &format!("={scheme}"), "--user-agent", USER_AGENT])
            .args(["--connect-timeout", &patience, "--speed-time", &patience])
            .args(["--speed-limit", &SLOWEST.to_string()])
            .class(ChildClass::Tool);
        if from > 0 {
            spec = spec.args(["--range", &format!("{from}-")]);
        }
        spec.env_clear = true;
        spec.raw_stderr = true;
        spec.args(["--url", url]).envs(self.env.iter().cloned())
    }
}

impl Transport for Curl {
    fn scheme(&self) -> &'static str {
        self.scheme
    }

    async fn get(&self, url: &str, from: u64) -> Result<Answer, NoAnswer> {
        let failed = |why: &str| NoAnswer { why: why.to_owned(), passes: false };
        let mut child = spawn(&self.spec(url, from)).map_err(|why| failed(&why.to_string()))?;
        let stdout = child.take_stdout().ok_or_else(|| failed("curl has no output"))?;
        let mut out = BufReader::new(stdout).take(MAX_HEAD);
        loop {
            let mut bytes = Vec::new();
            let mut ended = false;
            while !ended && !bytes.ends_with(b"\n\r\n") && !bytes.ends_with(b"\n\n") {
                ended = matches!(out.read_until(b'\n', &mut bytes).await, Ok(0) | Err(_));
            }
            if ended && out.limit() > 0 {
                return Err(why(child).await);
            }
            match Head::parse(&bytes) {
                Some(Head { status: 100..=199, .. }) => {}
                Some(head) => {
                    let body = Box::new(Body { out: out.into_inner(), _curl: child });
                    return Ok(Answer { head, body });
                }
                None => return Err(failed("the server's answer does not read as HTTP")),
            }
        }
    }
}

/// Why `curl` ended without an answer.
async fn why(mut curl: Child) -> NoAnswer {
    let mut said = Vec::new();
    if let Some(stderr) = curl.take_stderr() {
        // What was read before an error is still worth showing.
        drop(stderr.take(MAX_SAID).read_to_end(&mut said).await);
    }
    let code = curl.wait().await.ok().and_then(|status| status.code());
    NoAnswer::from_curl(&said, code)
}

impl NoAnswer {
    /// The first line `curl` said, since what follows is advice on `curl`'s own options, and by its
    /// exit code whether it can pass.
    fn from_curl(said: &[u8], code: Option<i32>) -> Self {
        let said = String::from_utf8_lossy(said);
        let why = match (said.trim().lines().next(), code) {
            (Some(said), _) => said.to_owned(),
            (None, Some(code)) => format!("curl ended with code {code}"),
            (None, None) => "curl was stopped".to_owned(),
        };
        Self { why, passes: code.is_some_and(|code| PASSING.contains(&code)) }
    }
}

/// The file as `curl` writes it. Dropping it stops `curl`.
struct Body {
    out: BufReader<ChildStdout>,
    _curl: Child,
}

impl AsyncRead for Body {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().out).poll_read(cx, buf)
    }
}

impl Head {
    /// Reads a head that ends in its blank line. A field that does not read is as if it were not
    /// there: the bytes of the file are counted and hashed whatever the head says.
    pub(crate) fn parse(bytes: &[u8]) -> Option<Self> {
        let text = String::from_utf8_lossy(bytes);
        if !text.ends_with("\n\r\n") && !text.ends_with("\n\n") {
            return None;
        }
        let mut lines = text.lines();
        let (version, status) = lines.next()?.split_once(' ')?;
        let status = status.split(' ').next().filter(|status| status.len() == 3)?;
        let status = number(status).and_then(|status| u16::try_from(status).ok())?;
        if !version.starts_with("HTTP/") || !(100..=599).contains(&status) {
            return None;
        }
        let mut head = Self { status, ..Self::default() };
        for (name, value) in lines.filter_map(|line| line.split_once(':')) {
            let value = value.trim();
            match name.to_ascii_lowercase().as_str() {
                "content-length" => head.length = number(value),
                "content-range" => head.range = range(value),
                "location" => head.location = Some(value.to_owned()),
                _ => {}
            }
        }
        Some(head)
    }
}

/// `bytes 5-11/12`: from byte 5 of 12.
fn range(value: &str) -> Option<(u64, u64)> {
    let (part, size) = value.strip_prefix("bytes ")?.split_once('/')?;
    let (from, _) = part.split_once('-')?;
    Some((number(from)?, number(size)?))
}

/// Digits only: `parse` alone would take a sign.
fn number(text: &str) -> Option<u64> {
    text.bytes().all(|byte| byte.is_ascii_digit()).then(|| text.parse().ok())?
}

#[cfg(test)]
mod tests;
