//! Why an install of an approved MCP server ended (BUILD.md section 2.5, "Accepting an MCP
//! server"), each reason in one fixed sentence.

use std::io;

use super::NO_GIT;
use super::lock::LockRefusal;

/// Why an approved server is not installed. The messages are the sentences Eileen says.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InstallFailure {
    /// The list of packages was refused, or nothing in the server's own one stands out to start.
    #[error(transparent)]
    Refused(#[from] LockRefusal),
    /// Node.js could not be started, or did not say which platform it runs on.
    #[error(
        "That server needs Node.js, and this computer has none that works, so nothing was installed."
    )]
    NoNode,
    /// npm could not be started, or something ended before npm said a word.
    #[error(
        "That server needs npm, which comes with Node.js, and it does not work on this computer, so nothing was installed."
    )]
    NoNpm,
    /// uv could not be started, or did not say which Pythons there are.
    #[error(
        "That server needs uv, which installs Python packages, and this computer has none that works, so nothing was installed."
    )]
    NoUv,
    /// uv found no Python that a server can be installed for.
    #[error(
        "That server needs Python, and this computer has none that works, so nothing was installed."
    )]
    NoPython,
    /// The package's registry was not reached.
    #[error("{} could not reach {}, so nothing was installed.", .0.program(), .0.registry())]
    Offline(Source),
    /// The certificate that came from there is not trusted.
    #[error(
        "{} does not trust the connection to {}, so nothing was installed. The computer's clock may be wrong, or another program may be reading along.",
        .0.program(),
        .0.registry()
    )]
    NotTrusted(Source),
    /// The registry answered with an error of its own.
    #[error("{} answered with an error, so nothing was installed. It may work later.", .0.registry())]
    Registry(Source),
    /// npmjs.org has no such package or version, or no longer has it.
    #[error("npmjs.org does not have every part of that server, so nothing was installed.")]
    Gone,
    /// `PyPI` has no such version of a package, or none that is made for any Python here.
    #[error(
        "PyPI has no version of that server, or of a part of it, for the Python on this computer, so nothing was installed."
    )]
    NoFit,
    /// `PyPI` has a package only in a form that is still to be built, which runs its own code.
    #[error(
        "Part of that server comes only as source code, and Eileen builds none, so nothing was installed."
    )]
    NeedsBuilding,
    /// The list of packages that uv worked out is not one, or not one for the approved server.
    #[error("uv did not write a package list Eileen can read, so nothing was installed.")]
    NoList,
    /// A package asks for one from git, a file, a folder or another address.
    #[error(
        "Part of that server does not come from npmjs.org as it should, so Eileen will not install it."
    )]
    Elsewhere,
    /// A package is not the one that its checksum is for.
    #[error("Part of that server does not match its checksum, so Eileen will not install it.")]
    WrongChecksum,
    /// A package that the server needs is for another OS or processor.
    #[error("That server is not made for this kind of computer, so nothing was installed.")]
    WrongPlatform,
    /// The disk has no space left.
    #[error("The disk is full, so nothing was installed.")]
    DiskFull,
    /// A file may not be written: in the server's folder, or in the one for downloads.
    #[error(
        "This computer did not let a file be written, so nothing was installed. What went wrong is in the log."
    )]
    NotAllowed,
    /// A command was stopped at its time limit.
    #[error(
        "{} took too long, so Eileen stopped it, and nothing was installed. The connection to {} may be slow.",
        .0.program(),
        .0.registry()
    )]
    TooSlow(Source),
    /// npm said that it was done, but not everything is there as it should be. It says why only in
    /// lines that a publisher can write too, so the sentence has the cause that was seen, a full
    /// disk, as a guess.
    #[error(
        "npm left out a part of that server, so Eileen removed the rest. The disk may be full."
    )]
    Incomplete,
    /// The server is there and named no tools: it ended first, did not answer, or has none.
    #[error(
        "That server named no tools, so nothing was installed. It may need its app to be open, or a setting that Eileen cannot give it yet. What it said is in the log."
    )]
    NoTools,
    /// The same, and there are install scripts that did not run.
    #[error(
        "That server named no tools, so nothing was installed. It may need an install script, and Eileen runs none, or a setting that Eileen cannot give it yet. What it said is in the log."
    )]
    NeedsScripts,
    /// Anything else.
    #[error("That server could not be installed. What went wrong is in the log.")]
    Other,
}

/// Where a package comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// npmjs.org, through npm.
    Npm,
    /// `PyPI`, through uv.
    Pypi,
}

impl Source {
    const fn program(self) -> &'static str {
        match self {
            Self::Npm => "npm",
            Self::Pypi => "uv",
        }
    }

    const fn registry(self) -> &'static str {
        match self {
            Self::Npm => "npmjs.org",
            Self::Pypi => "PyPI",
        }
    }
}

impl InstallFailure {
    /// What the code stands for that npm gave for an error, with the line that npm wrote next: the
    /// call to the OS that failed, or else the file, if the error is about one. The codes are npm's
    /// own, Node.js' and, for certificates, OpenSSL's.
    pub(super) fn of_code(code: &str, next: &str) -> Self {
        let call = next.strip_prefix("syscall ");
        let no_git = call.is_some_and(|call| call.starts_with("spawn ") && call.ends_with(NO_GIT));
        // Node.js names no call when it tried several addresses and got to none.
        let of_a_connection =
            call.map_or_else(|| !next.starts_with("path "), |call| call == "connect");
        match code {
            "E404" | "ETARGET" | "ENOVERSIONS" => Self::Gone,
            "EINTEGRITY" => Self::WrongChecksum,
            "EBADPLATFORM" => Self::WrongPlatform,
            // How npm 9 and older, and later ones, say that every other address is closed.
            "EUNSUPPORTEDPROXY" | "EINVALIDPROXY" | "EUNSUPPORTEDPROTOCOL" | "ENOGIT" => {
                Self::Elsewhere
            }
            "ENOENT" if no_git => Self::Elsewhere,
            "ENOSPC" => Self::DiskFull,
            // A firewall can forbid that.
            "EACCES" | "EPERM" if of_a_connection => Self::Offline(Source::Npm),
            "EACCES" | "EPERM" | "EROFS" | "EBUSY" => Self::NotAllowed,
            "ENOTFOUND"
            | "EAI_AGAIN"
            | "EAI_FAIL"
            | "ECONNREFUSED"
            | "ECONNRESET"
            | "ECONNABORTED"
            | "EHOSTUNREACH"
            | "ENETUNREACH"
            | "ENETDOWN"
            | "EADDRNOTAVAIL"
            | "EPIPE"
            | "ETIMEDOUT"
            | "ERR_SOCKET_TIMEOUT"
            | "ERR_SOCKET_CONNECTION_TIMEOUT"
            | "FETCH_ERROR"
            | "ECONNECTIONTIMEOUT"
            | "EIDLETIMEOUT"
            | "ERESPONSETIMEOUT"
            | "ETRANSFERTIMEOUT" => Self::Offline(Source::Npm),
            _ if code.starts_with("EALLOW") => Self::Elsewhere,
            _ if is_of_a_certificate(code) => Self::NotTrusted(Source::Npm),
            _ if is_an_http_status(code) => Self::Registry(Source::Npm),
            _ => Self::Other,
        }
    }

    /// Why a file could not be written.
    pub(super) const fn of_write(error: io::ErrorKind) -> Self {
        use io::ErrorKind as Kind;
        if matches!(error, Kind::StorageFull | Kind::QuotaExceeded) {
            Self::DiskFull
        } else if matches!(
            error,
            Kind::PermissionDenied | Kind::ReadOnlyFilesystem | Kind::ResourceBusy
        ) {
            Self::NotAllowed
        } else {
            Self::Other
        }
    }
}

/// Whether a code is about a certificate, or about the encryption of the connection.
fn is_of_a_certificate(code: &str) -> bool {
    code.contains("CERT")
        || code.starts_with("ERR_SSL_")
        || code.starts_with("ERR_TLS_")
        || matches!(
            code,
            "UNABLE_TO_VERIFY_LEAF_SIGNATURE"
                | "INVALID_CA"
                | "INVALID_PURPOSE"
                | "PATH_LENGTH_EXCEEDED"
                | "HOSTNAME_MISMATCH"
                | "EPROTO"
        )
}

/// Whether a code is an answer of the registry's, such as `E503`.
fn is_an_http_status(code: &str) -> bool {
    code.strip_prefix('E').is_some_and(|status| {
        status.len() == 3
            && status.starts_with(['4', '5'])
            && status.bytes().all(|b| b.is_ascii_digit())
    })
}

#[cfg(test)]
mod tests {
    use std::io;

    use super::super::lock::LockRefusal;
    use super::InstallFailure::{self, *};
    use super::Source::{Npm, Pypi};

    const CERTIFICATE: [&str; 12] = [
        "CERT_HAS_EXPIRED",
        "CERT_NOT_YET_VALID",
        "SELF_SIGNED_CERT_IN_CHAIN",
        "UNABLE_TO_GET_ISSUER_CERT_LOCALLY",
        "UNABLE_TO_VERIFY_LEAF_SIGNATURE",
        "INVALID_CA",
        "INVALID_PURPOSE",
        "PATH_LENGTH_EXCEEDED",
        "HOSTNAME_MISMATCH",
        "ERR_TLS_HANDSHAKE_TIMEOUT",
        "ERR_SSL_WRONG_VERSION_NUMBER",
        "EPROTO",
    ];
    const NETWORK: [&str; 19] = [
        "ENOTFOUND",
        "EAI_AGAIN",
        "EAI_FAIL",
        "ECONNREFUSED",
        "ECONNRESET",
        "ECONNABORTED",
        "EHOSTUNREACH",
        "ENETUNREACH",
        "ENETDOWN",
        "EADDRNOTAVAIL",
        "EPIPE",
        "ETIMEDOUT",
        "ERR_SOCKET_TIMEOUT",
        "ERR_SOCKET_CONNECTION_TIMEOUT",
        "FETCH_ERROR",
        "ECONNECTIONTIMEOUT",
        "EIDLETIMEOUT",
        "ERESPONSETIMEOUT",
        "ETRANSFERTIMEOUT",
    ];
    /// The first three are npm's words for an address that is closed to it.
    const ELSEWHERE: [&str; 8] = [
        "EUNSUPPORTEDPROXY",
        "EINVALIDPROXY",
        "EUNSUPPORTEDPROTOCOL",
        "ENOGIT",
        "EALLOWGIT",
        "EALLOWFILE",
        "EALLOWREMOTE",
        "EALLOWDIRECTORY",
    ];

    #[test]
    fn a_code_of_npms_stands_for_one_failure() {
        for (codes, failure) in [
            (&["E404", "ETARGET", "ENOVERSIONS"][..], Gone),
            (&["EINTEGRITY"], WrongChecksum),
            (&["EBADPLATFORM"], WrongPlatform),
            (&ELSEWHERE, Elsewhere),
            (&["ENOSPC"], DiskFull),
            (&["EACCES", "EPERM", "EROFS", "EBUSY"], NotAllowed),
            (&NETWORK, Offline(Npm)),
            (&CERTIFICATE, NotTrusted(Npm)),
            (&["E400", "E401", "E403", "E429", "E500", "E503"], Registry(Npm)),
            (&["EUSAGE", "ERESOLVE", "ENOENT", "ENOTCACHED", "EALREADY"], Other),
            (&["", " E404", "E", "E200", "E600", "E40", "E4040", "E50x", "404", "XE404"], Other),
        ] {
            for code in codes {
                for next in ["syscall open", "path /mcp/x"] {
                    assert_eq!(InstallFailure::of_code(code, next), failure, "{code}, {next}");
                }
                let next = if failure == NotAllowed { "path " } else { "" };
                assert_eq!(InstallFailure::of_code(code, next), failure, "{code}");
            }
        }
    }

    /// Node.js 20 and later try every address of npmjs.org and give one error for them all, with a
    /// code and without a call. An error about a file names the call, or the file at least.
    #[test]
    fn a_connection_that_is_forbidden_is_not_a_file() {
        for (code, next, failure) in [
            ("EACCES", "syscall connect", Offline(Npm)),
            ("EPERM", "syscall connect", Offline(Npm)),
            ("EACCES", "errno EACCES", Offline(Npm)),
            ("EPERM", "", Offline(Npm)),
            ("EACCES", "syscall mkdir", NotAllowed),
            ("EPERM", "syscall connect '/x'", NotAllowed),
            ("EPERM", "syscall ", NotAllowed),
            ("EACCES", "path /mcp/resolve", NotAllowed),
            ("EROFS", "syscall connect", NotAllowed),
            ("EBUSY", "", NotAllowed),
        ] {
            assert_eq!(InstallFailure::of_code(code, next), failure, "{code}, {next}");
        }
    }

    /// npm 9 and 10 want git for a dependency on GitHub over SSH, and get a program that is not
    /// there.
    #[test]
    fn a_package_from_git_is_not_from_npmjs_org() {
        let of = |next: &str| InstallFailure::of_code("ENOENT", next);
        assert_eq!(of("syscall spawn /mcp/resolve/no-git"), Elsewhere);
        for next in [
            "syscall open /mcp/resolve/no-git",
            "syscall spawn sh",
            "syscall respawn x/no-git",
            "syscall spawn x/no-git2",
            "spawn /mcp/resolve/no-git",
            "path spawn /mcp/resolve/no-git",
        ] {
            assert_eq!(of(next), Other, "{next}");
        }
    }

    #[test]
    fn a_file_that_eileen_could_not_write_says_why() {
        for (error, failure) in [
            (io::ErrorKind::StorageFull, DiskFull),
            (io::ErrorKind::QuotaExceeded, DiskFull),
            (io::ErrorKind::PermissionDenied, NotAllowed),
            (io::ErrorKind::ReadOnlyFilesystem, NotAllowed),
            (io::ErrorKind::ResourceBusy, NotAllowed),
            (io::ErrorKind::NotFound, Other),
        ] {
            assert_eq!(InstallFailure::of_write(error), failure);
        }
    }

    #[test]
    fn each_failure_is_a_sentence() {
        for failure in [
            Refused(LockRefusal::OldNpm),
            NoNode,
            NoNpm,
            NoUv,
            NoPython,
            Offline(Npm),
            Offline(Pypi),
            NotTrusted(Npm),
            NotTrusted(Pypi),
            Registry(Npm),
            Registry(Pypi),
            Gone,
            NoFit,
            NeedsBuilding,
            NoList,
            Elsewhere,
            WrongChecksum,
            WrongPlatform,
            DiskFull,
            NotAllowed,
            TooSlow(Npm),
            TooSlow(Pypi),
            Incomplete,
            NoTools,
            NeedsScripts,
            Other,
        ] {
            let said = failure.to_string();
            assert!(said.ends_with('.') && !said.contains(['{', '\n', '_']), "{said}");
        }
        assert_eq!(Refused(LockRefusal::OldNpm).to_string(), LockRefusal::OldNpm.to_string());
        let reached = [Offline(Npm), Offline(Pypi)].map(|failure| failure.to_string());
        assert_eq!(reached[0], "npm could not reach npmjs.org, so nothing was installed.");
        assert_eq!(reached[1], "uv could not reach PyPI, so nothing was installed.");
    }
}
