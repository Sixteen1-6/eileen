//! The install plan for an approved MCP server (BUILD.md section 2.5, "Accepting an MCP
//! server"): which package of the registry entry to install, the exact command that installs it
//! once into the app's folder, and the refusals, each a sentence Eileen says.
//!
//! The plan installs only from npm and `PyPI`, at one exact version, and lets neither run anything
//! of the package: npm gets `--ignore-scripts`, and uv `--only-binary :all:`, since building a
//! source distribution runs its own code. OCI images and remote-only entries are refused.
//!
//! An npm install runs npm twice. The plan's command only works out the tree and writes it to
//! `package-lock.json` in the folder. [`lock`] checks that lockfile and writes the one `npm ci`
//! then installs from. Which packages of the tree the server needs depends on the [`platform`] that
//! the user's Node.js runs on, so Node.js is asked for that first. Last, the server is started and
//! asked for its [`tools`]. [`run`] takes the install through all of that, step by step, and
//! [`failure`] says why one ended early.

pub mod failure;
pub mod lock;
mod needed;
pub mod platform;
mod range;
pub mod run;
pub(crate) mod said;
pub mod tools;

use eileen_contracts::learn::PackageType;
use eileen_contracts::tools::worker::RegistryServer;

/// The npm registry the MCP registry checks npm packages against.
pub const NPM_REGISTRY: &str = "https://registry.npmjs.org/";
/// The `PyPI` index the MCP registry checks `PyPI` packages against.
pub const PYPI_INDEX: &str = "https://pypi.org/simple";
/// What both npm commands of an install are told: run no package's scripts, reach no address but
/// npmjs.org's, take nothing from git, a file or a folder, and ask for nothing but the packages.
///
/// npm opens no connection through a proxy of a kind it does not know, so this one closes every
/// address but the registry's, which needs none. npm 10 is why: it fetches a dependency on GitHub
/// without git and runs its `prepare` script while it only works out the tree, whatever
/// `--ignore-scripts` says, and it does not know the four `--allow` switches. `--allow-remote`
/// stays open, since `none` also stops npm 11.14 at every package and later ones at a package
/// that bundles others.
///
/// npm tries a download three times. It waits 1 s and then 10 s between them here, not its own
/// 10 s and 60 s, which would hold the user up for minutes when a checksum is wrong.
const NPM_SWITCHES: [&str; 12] = [
    "--ignore-scripts",
    // npm calls a file that it could not write a warning.
    "--loglevel=warn",
    "--https-proxy=closed://only-npmjs.org",
    "--noproxy=registry.npmjs.org",
    "--fetch-retry-mintimeout=1000",
    "--allow-git=none",
    "--allow-remote=all",
    "--allow-file=none",
    "--allow-directory=none",
    "--no-audit",
    "--no-fund",
    "--no-update-notifier",
];
/// The program that npm gets for git, in the install's folder, where there is none.
const NO_GIT: &str = "/no-git";
/// The variables that an install's commands get from Eileen's own environment, where they are
/// set, and no others: npm, uv and Node.js take settings from variables too, such as
/// `npm_config_omit`, `UV_INDEX` and `NODE_OPTIONS`, which names files for Node.js to run first.
/// On Windows the case of a name does not count, and `PATH` is often written `Path`.
///
/// They are what the MCP SDK for Python starts a server with, the other names of the folder for
/// temporary files, and the certificates that a company or a virus scanner had the user add.
pub const ENV: [&str; 28] = [
    "APPDATA",
    "COMSPEC",
    "HOME",
    "HOMEDRIVE",
    "HOMEPATH",
    "LOCALAPPDATA",
    "LOGNAME",
    "NODE_EXTRA_CA_CERTS",
    "PATH",
    "PATHEXT",
    "PROCESSOR_ARCHITECTURE",
    "PROGRAMDATA",
    "PROGRAMFILES",
    "PROGRAMFILES(X86)",
    "PROGRAMW6432",
    "SHELL",
    "SSL_CERT_DIR",
    "SSL_CERT_FILE",
    "SYSTEMDRIVE",
    "SYSTEMROOT",
    "TEMP",
    "TERM",
    "TMP",
    "TMPDIR",
    "USER",
    "USERNAME",
    "USERPROFILE",
    "WINDIR",
];
/// The status of an entry that may be installed.
const ACTIVE: &str = "active";
/// npm's longest package name.
const MAX_NPM_NAME: usize = 214;
/// The longest `PyPI` name accepted.
const MAX_PYPI_NAME: usize = 100;
/// The longest version accepted.
const MAX_VERSION: usize = 64;

/// The first command of an install into the app's folder: for npm it resolves the tree only,
/// for `PyPI` it installs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallPlan {
    /// The entry's id in the MCP registry.
    pub registry_id: String,
    /// The package registry.
    pub package_type: PackageType,
    /// The package.
    pub identifier: String,
    /// The exact version.
    pub version: String,
    /// The folder to install it into.
    pub folder: String,
    /// The program to start through the supervisor: `npm` or `uv`.
    pub program: &'static str,
    /// Its arguments.
    pub args: Vec<String>,
}

/// Why a server was not installed. The messages are the sentences Eileen says.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InstallRefusal {
    /// The registry no longer lists the entry as active.
    #[error("That server is marked {0} in the registry, so Eileen will not install it.")]
    Inactive(String),
    /// The entry has no package, only a remote endpoint or nothing.
    #[error(
        "That server runs only on someone else's machine, and Eileen installs only local servers for now."
    )]
    RemoteOnly,
    /// The entry's only packages are container images.
    #[error("That server comes only as a container image, which Eileen does not install for now.")]
    Oci,
    /// The entry's packages are on registries Eileen does not install from.
    #[error("That server comes only from {0}, and Eileen installs from npm and PyPI.")]
    Unsupported(String),
    /// The package name is not a plain name on its registry.
    #[error("The package name in that entry is not one Eileen can install safely.")]
    BadIdentifier,
    /// The version is not one exact version.
    #[error("That entry does not name one exact version, so Eileen will not install it.")]
    BadVersion,
    /// The folder would read as an option, or has a `$`.
    #[error("The install folder is not a plain path.")]
    BadFolder,
}

/// The plan for installing `server` into `folder`, a new one for this install under
/// `%LOCALAPPDATA%\eileen\mcp\<app>\`: its first npm package, else its first `PyPI` package. The
/// folder must be empty, since npm adds the package to a `package.json` it finds there.
///
/// No session starts a server from a folder with a `$` in its path, because the claude CLI puts
/// variables into what it is told to start (`SessionError::ExpandableMcpArg` in `eileen-harness`).
pub fn plan_install(server: &RegistryServer, folder: &str) -> Result<InstallPlan, InstallRefusal> {
    let status = server.status.get();
    if status != ACTIVE {
        return Err(InstallRefusal::Inactive(
            status.chars().filter(char::is_ascii_alphabetic).take(20).collect(),
        ));
    }
    let bad = |c: char| c == '$' || c.is_control();
    if folder.is_empty() || folder.starts_with('-') || folder.contains(bad) {
        return Err(InstallRefusal::BadFolder);
    }
    let of_type = |kind: &str| {
        server
            .packages
            .iter()
            .find(|package| package.registry_type.get().eq_ignore_ascii_case(kind))
    };
    let (package_type, package) = match (of_type("npm"), of_type("pypi")) {
        (Some(npm), _) => (PackageType::Npm, npm),
        (None, Some(pypi)) => (PackageType::Pypi, pypi),
        (None, None) => return Err(refusal_for(server)),
    };
    let identifier = package.identifier.get().clone();
    let version = package.version.get().clone();
    let (program, args) = match package_type {
        PackageType::Npm => {
            if !npm_name_ok(&identifier) {
                return Err(InstallRefusal::BadIdentifier);
            }
            if !semver_ok(&version) {
                return Err(InstallRefusal::BadVersion);
            }
            let mut args = npm_args(&["install", "--package-lock-only", "--save-exact"], folder);
            args.push(format!("{identifier}@{version}"));
            ("npm", args)
        }
        PackageType::Pypi | PackageType::AppBundled => {
            if !pypi_name_ok(&identifier) {
                return Err(InstallRefusal::BadIdentifier);
            }
            if !pep440_ok(&version) {
                return Err(InstallRefusal::BadVersion);
            }
            let args = [
                "pip",
                "install",
                "--target",
                folder,
                "--only-binary",
                ":all:",
                "--index-url",
                PYPI_INDEX,
            ]
            .into_iter()
            .map(str::to_owned)
            .chain([format!("{identifier}=={version}")])
            .collect();
            ("uv", args)
        }
    };
    Ok(InstallPlan {
        registry_id: server.registry_id.clone(),
        package_type,
        identifier,
        version,
        folder: folder.to_owned(),
        program,
        args,
    })
}

/// The arguments of an npm command that works in `folder` alone. It gets paths there that do not
/// exist for the user's npm settings, which can stop npm from writing a lockfile and hold their
/// npm token, and for git and the shell, the two programs npm could start.
fn npm_args(command: &[&str], folder: &str) -> Vec<String> {
    command
        .iter()
        .chain(&NPM_SWITCHES)
        .map(|arg| (*arg).to_owned())
        .chain([
            format!("--git={folder}{NO_GIT}"),
            format!("--script-shell={folder}/no-shell"),
            // npm refuses to read one file as both.
            format!("--userconfig={folder}/no-user-npmrc"),
            format!("--globalconfig={folder}/no-global-npmrc"),
            format!("--registry={NPM_REGISTRY}"),
            "--prefix".to_owned(),
            folder.to_owned(),
        ])
        .collect()
}

/// The refusal for an entry with no npm or `PyPI` package.
fn refusal_for(server: &RegistryServer) -> InstallRefusal {
    let mut kinds: Vec<String> = server
        .packages
        .iter()
        .map(|package| package.registry_type.get().to_ascii_lowercase())
        .filter(|kind| !kind.is_empty() && kind.chars().all(|c| c.is_ascii_alphanumeric()))
        .collect();
    kinds.sort();
    kinds.dedup();
    match kinds.as_slice() {
        _ if server.packages.is_empty() => InstallRefusal::RemoteOnly,
        [only] if only == "oci" => InstallRefusal::Oci,
        [] => InstallRefusal::Unsupported("an unknown registry".to_owned()),
        named => InstallRefusal::Unsupported(named.join(" and ")),
    }
}

/// An npm package name: an optional `@scope/`, then lowercase letters, digits, `-`, `.`, `_`
/// and `~`, not starting with `.` or `_` (npm's rule) or `-` (it would read as an option), at
/// most 214 characters.
fn npm_name_ok(name: &str) -> bool {
    let part_ok = |part: &str| {
        !part.is_empty()
            && !part.starts_with(['.', '_', '-'])
            && part.bytes().all(|b| {
                b.is_ascii_lowercase()
                    || b.is_ascii_digit()
                    || matches!(b, b'-' | b'.' | b'_' | b'~')
            })
    };
    let shape_ok = match name.strip_prefix('@') {
        Some(scoped) => {
            scoped.split_once('/').is_some_and(|(scope, rest)| part_ok(scope) && part_ok(rest))
        }
        None => part_ok(name),
    };
    name.len() <= MAX_NPM_NAME && shape_ok
}

/// A `PyPI` project name (PEP 508): letters, digits, `.`, `_` and `-`, starting and ending with a
/// letter or digit.
fn pypi_name_ok(name: &str) -> bool {
    name.len() <= MAX_PYPI_NAME
        && name.bytes().next().is_some_and(|b| b.is_ascii_alphanumeric())
        && name.bytes().last().is_some_and(|b| b.is_ascii_alphanumeric())
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// One exact semantic version: `MAJOR.MINOR.PATCH`, numbers without leading zeros, then an
/// optional `-prerelease` and `+build`.
fn semver_ok(version: &str) -> bool {
    let number = |n: &str| {
        !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) && (n == "0" || !n.starts_with('0'))
    };
    let idents = |text: &str, numeric_rule: bool| {
        text.split('.').all(|id| {
            !id.is_empty()
                && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                && (!numeric_rule || !id.bytes().all(|b| b.is_ascii_digit()) || number(id))
        })
    };
    let (rest, build) = version.split_once('+').map_or((version, None), |(r, b)| (r, Some(b)));
    let (core, pre) = rest.split_once('-').map_or((rest, None), |(c, p)| (c, Some(p)));
    let mut parts = core.split('.');
    let core_ok = matches!((parts.next(), parts.next(), parts.next(), parts.next()),
        (Some(a), Some(b), Some(c), None) if number(a) && number(b) && number(c));
    version.len() <= MAX_VERSION
        && core_ok
        && pre.is_none_or(|pre| idents(pre, true))
        && build.is_none_or(|build| idents(build, false))
}

/// One exact public PEP 440 version in normal form: `N(.N)*`, then optional `aN`, `bN` or
/// `rcN`, `.postN` and `.devN`; no local `+` part, no epoch, no wildcard.
fn pep440_ok(version: &str) -> bool {
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    let (rest, dev) = version.split_once(".dev").map_or((version, None), |(r, d)| (r, Some(d)));
    let (rest, post) = rest.split_once(".post").map_or((rest, None), |(r, p)| (r, Some(p)));
    let pre_at = rest.find(|c: char| c.is_ascii_alphabetic());
    let (release, pre) = pre_at.map_or((rest, None), |at| {
        rest.split_at_checked(at).map_or((rest, None), |(r, p)| (r, Some(p)))
    });
    let pre_ok = pre.is_none_or(|pre| {
        ["rc", "a", "b"].iter().any(|tag| pre.strip_prefix(tag).is_some_and(digits))
    });
    version.len() <= MAX_VERSION
        && release.split('.').all(digits)
        && pre_ok
        && post.is_none_or(digits)
        && dev.is_none_or(digits)
}

#[cfg(test)]
mod tests {
    use eileen_contracts::ids::Untrusted;
    use eileen_contracts::learn::PackageType;
    use eileen_contracts::tools::worker::{RegistryPackage, RegistryServer};

    use super::{ENV, InstallRefusal, pep440_ok, plan_install, semver_ok};

    const FOLDER: &str = r"C:\Users\me\AppData\Local\eileen\mcp\resolve";

    fn package(kind: &str, identifier: &str, version: &str) -> RegistryPackage {
        RegistryPackage {
            registry_type: Untrusted::new(kind.to_owned()),
            identifier: Untrusted::new(identifier.to_owned()),
            version: Untrusted::new(version.to_owned()),
        }
    }

    fn server(status: &str, packages: Vec<RegistryPackage>) -> RegistryServer {
        RegistryServer {
            registry_id: "io.github.someone/resolve-mcp@1.2.0".to_owned(),
            name: Untrusted::new("io.github.someone/resolve-mcp".to_owned()),
            namespace: "io.github.someone".to_owned(),
            from_app_vendor: false,
            status: Untrusted::new(status.to_owned()),
            description: Untrusted::new(String::new()),
            source_url: Untrusted::new(String::new()),
            packages,
        }
    }

    #[test]
    fn npm_resolves_one_exact_version_without_scripts() {
        let entry = server(
            "active",
            vec![
                package("pypi", "resolve-mcp", "1.2.0"),
                package("npm", "@someone/resolve-mcp", "1.2.0"),
            ],
        );
        let plan = plan_install(&entry, FOLDER).unwrap();
        assert_eq!((plan.package_type, plan.program), (PackageType::Npm, "npm"), "npm first");
        let at = |file: &str| format!("{FOLDER}/{file}");
        assert_eq!(
            plan.args,
            [
                "install",
                "--package-lock-only",
                "--save-exact",
                "--ignore-scripts",
                "--loglevel=warn",
                "--https-proxy=closed://only-npmjs.org",
                "--noproxy=registry.npmjs.org",
                "--fetch-retry-mintimeout=1000",
                "--allow-git=none",
                "--allow-remote=all",
                "--allow-file=none",
                "--allow-directory=none",
                "--no-audit",
                "--no-fund",
                "--no-update-notifier",
                &format!("--git={}", at("no-git")),
                &format!("--script-shell={}", at("no-shell")),
                &format!("--userconfig={}", at("no-user-npmrc")),
                &format!("--globalconfig={}", at("no-global-npmrc")),
                "--registry=https://registry.npmjs.org/",
                "--prefix",
                FOLDER,
                "@someone/resolve-mcp@1.2.0",
            ]
        );
    }

    /// Every name counts here: each is one more thing that decides what a command does.
    #[test]
    fn a_command_gets_only_what_it_needs_of_the_environment() {
        assert_eq!(
            ENV.join(" "),
            "APPDATA COMSPEC HOME HOMEDRIVE HOMEPATH LOCALAPPDATA LOGNAME NODE_EXTRA_CA_CERTS PATH \
             PATHEXT PROCESSOR_ARCHITECTURE PROGRAMDATA PROGRAMFILES PROGRAMFILES(X86) PROGRAMW6432 \
             SHELL SSL_CERT_DIR SSL_CERT_FILE SYSTEMDRIVE SYSTEMROOT TEMP TERM TMP TMPDIR USER \
             USERNAME USERPROFILE WINDIR"
        );
        for name in ENV.map(str::to_ascii_lowercase) {
            let of_the_tools = ["npm_", "node_", "uv_", "pip_", "python", "git_"];
            let is_a_setting = of_the_tools.iter().any(|start| name.starts_with(start));
            assert!(!is_a_setting || name == "node_extra_ca_certs", "{name}");
            assert!(!name.ends_with("_proxy"), "{name}");
        }
    }

    #[test]
    fn pypi_installs_wheels_only() {
        let plan = plan_install(
            &server("active", vec![package("PyPI", "resolve_tools", "0.9.0rc1")]),
            FOLDER,
        )
        .unwrap();
        assert_eq!((plan.package_type, plan.program), (PackageType::Pypi, "uv"));
        assert_eq!(
            plan.args,
            [
                "pip",
                "install",
                "--target",
                FOLDER,
                "--only-binary",
                ":all:",
                "--index-url",
                "https://pypi.org/simple",
                "resolve_tools==0.9.0rc1"
            ]
        );
    }

    #[test]
    fn remote_oci_and_other_registries_are_refused_with_a_sentence() {
        assert_eq!(
            plan_install(&server("active", vec![]), FOLDER),
            Err(InstallRefusal::RemoteOnly)
        );
        assert_eq!(
            plan_install(&server("active", vec![package("oci", "docker.io/x/y", "1.0.0")]), FOLDER),
            Err(InstallRefusal::Oci)
        );
        let others = server(
            "active",
            vec![
                package("nuget", "X", "1.0.0"),
                package("mcpb", "https://x/y.mcpb", "1.0.0"),
                package("oci", "z", "1"),
            ],
        );
        assert_eq!(
            plan_install(&others, FOLDER),
            Err(InstallRefusal::Unsupported("mcpb and nuget and oci".to_owned()))
        );
        assert_eq!(
            plan_install(&server("deprecated", vec![package("npm", "x", "1.0.0")]), FOLDER)
                .unwrap_err()
                .to_string(),
            "That server is marked deprecated in the registry, so Eileen will not install it."
        );
        assert!(InstallRefusal::RemoteOnly.to_string().ends_with('.'));
    }

    #[test]
    fn names_that_could_be_options_or_urls_are_refused() {
        for bad in [
            "--global",
            "-x",
            "git+https://github.com/x/y",
            "file:../x",
            "x@1.0.0",
            "X",
            ".hidden",
            "@scope",
            "@/x",
            "a b",
        ] {
            assert_eq!(
                plan_install(&server("active", vec![package("npm", bad, "1.0.0")]), FOLDER),
                Err(InstallRefusal::BadIdentifier),
                "npm {bad}"
            );
        }
        for bad in ["-r", "x==1", "../x", "x[extra]", "x;y", "-"] {
            assert_eq!(
                plan_install(&server("active", vec![package("pypi", bad, "1.0.0")]), FOLDER),
                Err(InstallRefusal::BadIdentifier),
                "pypi {bad}"
            );
        }
        for bad in ["", "--prefix", "C:\\Users\\a$b\\mcp", "/home/${USER}/mcp", "/mcp\n"] {
            assert_eq!(
                plan_install(&server("active", vec![package("npm", "x", "1.0.0")]), bad),
                Err(InstallRefusal::BadFolder),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn versions_are_exact() {
        for good in ["1.2.0", "0.0.1", "21.1.0-beta.2+build.7", "1.0.0-rc.1", "1.0.0+20261213"] {
            assert!(semver_ok(good), "{good}");
        }
        for bad in [
            "", "1.2", "^1.2.0", "~1.2.0", "1.2.x", "01.2.0", "1.2.0-01", "1.2.0 ", "latest",
            "1.2.0-", ">=1.0.0",
        ] {
            assert!(!semver_ok(bad), "{bad:?}");
        }
        for good in ["1.0", "2024.1.15", "0.9.0rc1", "1.0a2", "1.0.post3", "1.0b1.dev4"] {
            assert!(pep440_ok(good), "{good}");
        }
        for bad in ["", "1.0+local", "1!2.0", "1.*", ">=1.0", "1.0c1", "1.0rc", "v1.0", "1..0"] {
            assert!(!pep440_ok(bad), "{bad:?}");
        }
        assert_eq!(
            plan_install(&server("active", vec![package("npm", "x", "^1.0.0")]), FOLDER),
            Err(InstallRefusal::BadVersion)
        );
    }
}
