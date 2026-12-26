//! The two environment policies of section 2.12, and the variables every session adds.
//!
//! Whether two names are one variable is the host's rule ([`HostEnv::names_ignore_case`]):
//! Windows treats `Path` and `PATH` as one variable, so there a session variable replaces every
//! spelling of its name, while Linux keeps `http_proxy` and `HTTP_PROXY` apart and so does this
//! module. A denylisted name is caught in any case on every host: it is named like a secret or
//! gives a worker's line another meaning, and one too many removed is the better side to err on.
//! The same rule picks the brain's allowlist: Windows' variables where names ignore case, the
//! Unix ones where they keep it.

use std::collections::BTreeMap;
use std::fmt;

use eileen_contracts::harness::{EnvPolicy, SessionSpec};
use eileen_contracts::jobs::JobKind;

use crate::HarnessConfig;

/// The session's id, which the hooks send as `X-Eileen-Session`.
pub(super) const SESSION_ID: &str = "EILEEN_SESSION_ID";
/// The hook endpoint's bearer token.
pub(super) const HOOK_TOKEN: &str = "EILEEN_HOOK_TOKEN";
/// The shim's token for the dispatcher pipe.
pub(super) const SHIM_TOKEN: &str = "EILEEN_SHIM_TOKEN";
/// The core's process id, which the shim holds the process behind the dispatcher's pipe to
/// (section 2.12).
pub(super) const CORE_PID: &str = "EILEEN_CORE_PID";
/// The folder of the user's sockets on Linux, the dispatcher's among them (section 2.12).
pub(super) const RUNTIME_DIR: &str = "XDG_RUNTIME_DIR";

/// What the brain's environment may hold on Windows besides the session's own variables
/// (section 2.12).
pub const BRAIN_ALLOWLIST: [&str; 16] = [
    "SystemRoot",
    "SystemDrive",
    "windir",
    "USERPROFILE",
    "HOMEDRIVE",
    "HOMEPATH",
    "APPDATA",
    "LOCALAPPDATA",
    "TEMP",
    "TMP",
    "PATH",
    "PATHEXT",
    "COMSPEC",
    "NUMBER_OF_PROCESSORS",
    "PROCESSOR_ARCHITECTURE",
    "OS",
];

/// What the brain's environment may hold on Linux, and any host whose variable names keep their
/// case, besides the session's own variables (section 2.12): the home folder, under which the
/// CLI keeps its sign-in, the user's names, the locale, the temporary folder, the XDG base
/// folders and `PATH`. `XDG_RUNTIME_DIR`, `DBUS_SESSION_BUS_ADDRESS`, `DISPLAY`,
/// `WAYLAND_DISPLAY` and `SSH_AUTH_SOCK` stay out: they would reach the user's sockets, Eileen's
/// among them, the session bus, the display servers and the SSH agent. The `eileen` shim gets
/// the first in its own `env` in the MCP config instead.
pub const BRAIN_ALLOWLIST_UNIX: [&str; 12] = [
    "HOME",
    "USER",
    "LOGNAME",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "TMPDIR",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_STATE_HOME",
    "XDG_CACHE_HOME",
    "PATH",
];

/// What survives the worker denylist (section 2.12): the CLI finds Git Bash through the first,
/// and the rest carry the user's proxy and certificate settings.
pub const PASS_THROUGH: [&str; 5] =
    ["CLAUDE_CODE_GIT_BASH_PATH", "HTTPS_PROXY", "HTTP_PROXY", "NO_PROXY", "NODE_EXTRA_CA_CERTS"];

/// The prefixes of the worker denylist: every vendor's variables and every AWS variable.
const DENIED_PREFIXES: [&str; 8] =
    ["CLAUDE", "ANTHROPIC", "MCP_", "OPENAI", "CODEX_", "XAI_", "DEEPSEEK", "AWS_"];

/// The suffixes of the worker denylist: anything named like a key, token or secret.
const DENIED_SUFFIXES: [&str; 3] = ["_API_KEY", "_TOKEN", "_SECRET"];

/// The names the worker denylist removes on their own.
const DENIED_NAMES: [&str; 2] = ["GH_TOKEN", "GITHUB_TOKEN"];

/// What would give a worker's line another meaning than the one Eileen judged, which the denylist
/// removes too: where a shell's `cd` looks first, the options that `rg` and macOS' `grep` add to
/// their own, another program for `git diff`, another repository's branches and contents, and what
/// git counts as one repository's own.
const MISLEADING: [&str; 21] = [
    "CDPATH",
    "GREP_OPTIONS",
    "RIPGREP_CONFIG_PATH",
    "GIT_EXTERNAL_DIFF",
    // New in git 2.54 and in the versions after it, and not in the list below.
    "GIT_REFERENCE_BACKEND",
    "GIT_REF_STORAGE_FORMAT",
    "GIT_OBJECT_STORAGE_FORMAT",
    // `git rev-parse --local-env-vars` of git 2.54, which git unsets before it works in another
    // repository. `GIT_CONFIG_COUNT` is one too, and is set anew.
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_COMMON_DIR",
    "GIT_CONFIG",
    "GIT_CONFIG_PARAMETERS",
    "GIT_DIR",
    "GIT_GRAFT_FILE",
    "GIT_IMPLICIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_NO_REPLACE_OBJECTS",
    "GIT_OBJECT_DIRECTORY",
    "GIT_PREFIX",
    "GIT_REPLACE_REF_BASE",
    "GIT_SHALLOW_FILE",
    "GIT_WORK_TREE",
];

/// What says in which character set a program reads and writes.
const LOCALE: [&str; 3] = ["LC_ALL", "LC_CTYPE", "LANG"];

/// The locale `value` in UTF-8, as which Eileen reads a line, so that a shell splits it where
/// Eileen did. In a set whose characters have two bytes, such as EUC or GBK, a shell can take the
/// quote after a letter of UTF-8 for a part of that letter, and then what stood in quotes runs. A
/// name without a set can stand for such a one, so it gets UTF-8 too. The language and what follows
/// an `@` stay, but for glibc's `@euro`, which names a set. So do C and POSIX, where every byte
/// stands alone, and macOS' bare `UTF-8`. `None` for what is no single name, but one for each
/// category, or a path.
fn in_utf8(value: &str) -> Option<String> {
    if !value.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"_-.@".contains(&byte)) {
        return None;
    }
    if ["", "C", "POSIX"].contains(&value) || value.eq_ignore_ascii_case("UTF-8") {
        return Some(value.to_owned());
    }
    let (name, variant) = value.split_at(value.find('@').unwrap_or(value.len()));
    let language = name.split_once('.').map_or(name, |(language, _set)| language);
    let variant = if variant == "@euro" { "" } else { variant };
    Some(format!("{language}.UTF-8{variant}"))
}

/// Git configuration every worker gets, at command scope, which outranks the repository's: no
/// fsmonitor hook runs, git never adopts a bare repository it finds, and `git diff` leaves the
/// index as it was (section 2.12, "Git runs code too").
const GIT_CONFIG: [(&str, &str); 7] = [
    ("GIT_CONFIG_COUNT", "3"),
    ("GIT_CONFIG_KEY_0", "core.fsmonitor"),
    ("GIT_CONFIG_VALUE_0", "false"),
    ("GIT_CONFIG_KEY_1", "safe.bareRepository"),
    ("GIT_CONFIG_VALUE_1", "explicit"),
    ("GIT_CONFIG_KEY_2", "diff.autoRefreshIndex"),
    ("GIT_CONFIG_VALUE_2", "false"),
];

/// What else makes a worker's command do what Eileen judged and no more (section 2.12).
const AS_JUDGED: [(&str, &str); 3] = [
    // `git status` leaves the index as it was.
    ("GIT_OPTIONAL_LOCKS", "0"),
    // Else a `cd` carries over to later calls, also to one that was judged before it ran. The
    // runtime looks every path up from the session's own folder.
    ("CLAUDE_BASH_MAINTAIN_PROJECT_WORKING_DIR", "1"),
    // Else the CLI on Windows answers some reading commands itself, by its own reading of the
    // line. Eileen reads it as Git Bash does.
    ("CLAUDE_CODE_DISABLE_IN_PROCESS_SHELL_READS", "1"),
];

/// The separator between folders in `PATH`.
const PATH_SEPARATOR: char = if cfg!(windows) { ';' } else { ':' };

/// What the runtime read from the user's machine for a spawn. The harness reads none of it
/// itself, so the policies are tested without touching the process's environment.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct HostEnv {
    /// The user's environment, as the runtime read it.
    pub vars: Vec<(String, String)>,
    /// System plus user `PATH` read from the registry, so a freshly installed toolchain is
    /// seen. A worker's `PATH` when present; otherwise the user's own.
    pub registry_path: Option<String>,
    /// The brain's constructed `PATH`: the system folders, git and the claude install folder.
    /// The brain's `PATH` when present; otherwise the user's own. Whoever builds the `HostEnv`
    /// constructs it, on every host; the harness only uses it.
    pub brain_path: Option<String>,
    /// Toolchain folders the runtime found, which a coding session's `PATH` gets when it lacks
    /// them: in front on Windows (`%USERPROFILE%\.cargo\bin`, Node, uv), and last elsewhere,
    /// where [`toolchain_dirs`](crate::locate::toolchain_dirs) finds them.
    pub toolchain_dirs: Vec<String>,
    /// Whether the host treats variable names, and the folders in `PATH`, without regard to
    /// ASCII case. It also picks the brain's allowlist: [`BRAIN_ALLOWLIST`] when set,
    /// [`BRAIN_ALLOWLIST_UNIX`] when not; the end of `PATH` a worker's toolchain folders go to;
    /// and only when not does the `eileen` shim get the host's `XDG_RUNTIME_DIR`. The runtime sets
    /// it to `cfg!(windows)`; it is a field so both rules, and both lists, are tested on every OS.
    pub names_ignore_case: bool,
}

/// Names only: the values can hold the user's secrets.
impl fmt::Debug for HostEnv {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HostEnv")
            .field("vars", &self.vars.iter().map(|(name, _)| name).collect::<Vec<_>>())
            .field("registry_path", &self.registry_path.is_some())
            .field("brain_path", &self.brain_path.is_some())
            .field("toolchain_dirs", &self.toolchain_dirs.len())
            .field("names_ignore_case", &self.names_ignore_case)
            .finish()
    }
}

/// Whether `a` and `b` name one variable, or one folder, on a host with that rule.
fn same_name(a: &str, b: &str, ignore_case: bool) -> bool {
    if ignore_case { a.eq_ignore_ascii_case(b) } else { a == b }
}

/// A session's whole environment. `Debug` shows the names only, because the values include the
/// session's tokens.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct SessionEnv {
    vars: BTreeMap<String, String>,
    ignore_case: bool,
}

impl SessionEnv {
    const fn new(ignore_case: bool) -> Self {
        Self { vars: BTreeMap::new(), ignore_case }
    }

    /// The value of `name`, by the host's rule for names.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&str> {
        self.vars
            .iter()
            .find(|(key, _)| same_name(key, name, self.ignore_case))
            .map(|(_, value)| value.as_str())
    }

    /// The variables, in name order, for the spawn.
    pub fn vars(&self) -> impl Iterator<Item = (&str, &str)> {
        self.vars.iter().map(|(name, value)| (name.as_str(), value.as_str()))
    }

    /// The names, in order.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.vars.keys().map(String::as_str)
    }

    /// Sets `name`, replacing every spelling the host counts as the same variable.
    fn set(&mut self, name: &str, value: String) {
        let ignore_case = self.ignore_case;
        self.vars.retain(|key, _| !same_name(key, name, ignore_case));
        self.vars.insert(name.to_owned(), value);
    }
}

impl fmt::Debug for SessionEnv {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("SessionEnv").field(&self.vars.keys().collect::<Vec<_>>()).finish()
    }
}

/// Whether the worker denylist removes `name` (section 2.12). The pass-through list is not
/// denylisted.
#[must_use]
pub fn is_denylisted(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    if PASS_THROUGH.contains(&upper.as_str()) {
        return false;
    }
    DENIED_NAMES.contains(&upper.as_str())
        || MISLEADING.contains(&upper.as_str())
        || DENIED_PREFIXES.iter().any(|prefix| upper.starts_with(prefix))
        || DENIED_SUFFIXES.iter().any(|suffix| upper.ends_with(suffix))
}

/// `MAX_MCP_OUTPUT_TOKENS` in every session: the CLI's default spill line, above every result
/// budget of section 3.3.9.
pub(super) const MAX_MCP_OUTPUT_TOKENS: u32 = 25_000;

/// `MCP_TOOL_TIMEOUT` for a hold of `hook_hold_s`: the hold plus 30 s, in milliseconds, the
/// backstop on an `approve` call held while the user decides (contract report, finding 8).
#[must_use]
pub fn mcp_tool_timeout_ms(hook_hold_s: u16) -> u32 {
    (u32::from(hook_hold_s) + 30) * 1000
}

pub(super) fn session_env(spec: &SessionSpec, cfg: &HarnessConfig, host: &HostEnv) -> SessionEnv {
    let mut env = match spec.env {
        EnvPolicy::WorkerDenylist => worker_env(spec.kind, host),
        EnvPolicy::ConstructedAllowlist => brain_base(host),
    };
    add_session_vars(&mut env, spec, cfg);
    env
}

/// The environment the session's process gets, without its two tokens: what its path arguments
/// are placed against, kept by the registry beside the tokens themselves.
pub(super) fn grounds_env(
    spec: &SessionSpec,
    cfg: &HarnessConfig,
    host: &HostEnv,
) -> Vec<(String, String)> {
    session_env(spec, cfg, host)
        .vars()
        .filter(|(name, _)| ![HOOK_TOKEN, SHIM_TOKEN].contains(name))
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .collect()
}

/// A worker's environment for a job of `kind`, before the session's own variables: the user's
/// without the denylist and with its locale in UTF-8 ([`in_utf8`]), `PATH` from the registry when
/// the runtime read it, with the toolchain folders it lacks for a coding job ([`with_toolchains`]),
/// the git configuration and what keeps its commands to what was judged. `eileen doctor claude`
/// checks the CLI and the toolchains in this same environment, so the two cannot drift apart.
pub(crate) fn worker_env(kind: JobKind, host: &HostEnv) -> SessionEnv {
    let mut env = SessionEnv::new(host.names_ignore_case);
    for (name, value) in &host.vars {
        let locale = LOCALE.iter().any(|one| same_name(name, one, host.names_ignore_case));
        let value = if locale { in_utf8(value) } else { Some(value.clone()) };
        if let Some(value) = value.filter(|_| !is_denylisted(name)) {
            env.set(name, value);
        }
    }
    if let Some(path) = &host.registry_path {
        env.set("PATH", path.clone());
    }
    if kind == JobKind::Coding {
        let path = env.get("PATH").unwrap_or_default().to_owned();
        let missing: Vec<&str> = host
            .toolchain_dirs
            .iter()
            .map(String::as_str)
            .filter(|dir| {
                !path.split(PATH_SEPARATOR).any(|part| same_name(part, dir, host.names_ignore_case))
            })
            .collect();
        if !missing.is_empty()
            && let Some(path) = with_toolchains(&path, &missing, host.names_ignore_case)
        {
            env.set("PATH", path);
        }
    }
    for (name, value) in GIT_CONFIG.into_iter().chain(AS_JUDGED) {
        env.set(name, value.to_owned());
    }
    env
}

/// `path` with the toolchain folders `missing` from it: in front on Windows, last elsewhere.
/// Those folders are the user's to write, so a command of one job can leave a `git` or an `ls`
/// there. In front of the system's folders it would run in every later job, and a worker runs
/// `git status` and `ls` with no approval (section 2.12). `None` elsewhere when `path` is empty:
/// a shell then uses the system folders it was built with, whose place these alone would take.
fn with_toolchains(path: &str, missing: &[&str], windows: bool) -> Option<String> {
    let missing = missing.join(&PATH_SEPARATOR.to_string());
    match (path.is_empty(), windows) {
        (true, true) => Some(missing),
        (true, false) => None,
        (false, true) => Some(format!("{missing}{PATH_SEPARATOR}{path}")),
        (false, false) => Some(format!("{path}{PATH_SEPARATOR}{missing}")),
    }
}

fn brain_base(host: &HostEnv) -> SessionEnv {
    let mut env = SessionEnv::new(host.names_ignore_case);
    let allowlist: &[&str] =
        if host.names_ignore_case { &BRAIN_ALLOWLIST } else { &BRAIN_ALLOWLIST_UNIX };
    for (name, value) in &host.vars {
        if allowlist.iter().any(|allowed| same_name(allowed, name, host.names_ignore_case)) {
            env.set(name, value.clone());
        }
    }
    if let Some(path) = &host.brain_path {
        env.set("PATH", path.clone());
    }
    env
}

/// The host's `XDG_RUNTIME_DIR` for the `eileen` shim's own `env` in the MCP config, on a host
/// whose names keep their case, when it is an absolute path with no `$` (section 2.12). It is
/// written as it is: the CLI would expand `${XDG_RUNTIME_DIR}`, or a `$` in the value, from its
/// own environment, which the brain's list leaves without it. With no value written, the shim
/// reaches the dispatcher only where the core's own rule (`eileen_supervisor::ipc`) gives the
/// same folder without the variable: a core bound under an absolute folder holding a `$` is out
/// of its reach.
pub(super) fn shim_runtime_dir(host: &HostEnv) -> Option<&str> {
    if host.names_ignore_case {
        return None;
    }
    let (_, folder) = host.vars.iter().find(|(name, _)| name == RUNTIME_DIR)?;
    Some(folder.as_str()).filter(|folder| folder.starts_with('/') && !folder.contains('$'))
}

/// The model-alias probe's environment (`crate::models`): the brain's allowlist, since the
/// probe has no tools either, with every session's switches off (`add_off_switches`) and
/// `run_folder` as its session id. It holds no token, since the probe has no hook and no MCP
/// server.
pub(crate) fn probe_env(host: &HostEnv, run_folder: &str) -> SessionEnv {
    let mut env = brain_base(host);
    add_off_switches(&mut env);
    env.set(SESSION_ID, run_folder.to_owned());
    env
}

/// What every Claude process Eileen starts turns off, set after the policy has run.
fn add_off_switches(env: &mut SessionEnv) {
    env.set("ENABLE_CLAUDEAI_MCP_SERVERS", "false".to_owned());
    // D77: vendor memory stays off in every session until the memory gate passes.
    env.set("CLAUDE_CODE_DISABLE_AUTO_MEMORY", "1".to_owned());
    env.set("CLAUDE_CODE_DISABLE_FILE_CHECKPOINTING", "1".to_owned());
    // Workflows start subagents, which no session gets in v0.1 (`tools::KEPT_OUT_TOOLS`).
    env.set("CLAUDE_CODE_DISABLE_WORKFLOWS", "1".to_owned());
    // A `result` must stay the end of the work the core counts it as, so nothing runs on in the
    // background after it (section 3.3.8, "Claude CLI 2.1.346").
    env.set("CLAUDE_CODE_DISABLE_BACKGROUND_TASKS", "1".to_owned());
    // A mod is code that runs inside the CLI. In its bypass the CLI takes up one that an agent
    // writes for its own session, with nobody asked, and it could answer for the guard for as long
    // as the session lives (section 2.20). With this, from 2.1.287 on, the CLI watches for none.
    env.set("CLAUDE_CODE_PLUGIN_DIR_WATCH", "0".to_owned());
    // The CLI's own spill line, set so a user's lower value cannot push it under the result
    // budgets of section 3.3.9.
    env.set("MAX_MCP_OUTPUT_TOKENS", MAX_MCP_OUTPUT_TOKENS.to_string());
}

/// The session's own variables, which every policy adds last, so a user's variable of the same
/// name never survives.
fn add_session_vars(env: &mut SessionEnv, spec: &SessionSpec, cfg: &HarnessConfig) {
    add_off_switches(env);
    if super::is_brain(spec) {
        // The core's recycle is the only thing that shortens the brain's context, so the vendor
        // never compacts it in the middle of an answer.
        env.set("DISABLE_AUTO_COMPACT", "1".to_owned());
        // How long a call's first try waits for any answer: ten seconds is the least the CLI takes,
        // and three minutes its default. The user waits for this one, and hears what is wrong soon
        // after, so nobody waits for its next try, which the CLI gives ten minutes.
        env.set("CLAUDE_STREAM_FIRST_BYTE_TIMEOUT_MS", "10000".to_owned());
    }
    env.set(SESSION_ID, spec.session.to_string());
    env.set(HOOK_TOKEN, spec.hook_endpoint.token.expose().to_owned());
    env.set(SHIM_TOKEN, spec.shim.token.expose().to_owned());
    // The harness is a library of the core, so this process is the core.
    env.set(CORE_PID, std::process::id().to_string());
    env.set("MCP_TOOL_TIMEOUT", mcp_tool_timeout_ms(cfg.hook_hold_s).to_string());
    // From 2.1.203 on the CLI also ends a call that was silent for 30 minutes. A call held for the
    // user is silent for as long as it is held, so the timeout above stays the CLI's only limit.
    env.set("CLAUDE_CODE_MCP_TOOL_IDLE_TIMEOUT", "0".to_owned());
    // The span of the spawn is the session's own: the low 64 bits of its ULID.
    let span = u64::try_from(spec.session.ulid().0 & u128::from(u64::MAX)).unwrap_or(u64::MAX);
    if let Some(traceparent) = spec.trace.traceparent(span) {
        env.set("TRACEPARENT", traceparent);
    }
    if let Some(slot) = spec.build_slot {
        env.set("CARGO_BUILD_JOBS", slot.cargo_jobs.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_worker_s_command_runs_where_it_was_judged_and_git_writes_nothing_beside_it() {
        let pinned = [
            ("CLAUDE_BASH_MAINTAIN_PROJECT_WORKING_DIR", "1"),
            ("GIT_OPTIONAL_LOCKS", "0"),
            ("GIT_CONFIG_COUNT", "3"),
            ("GIT_CONFIG_KEY_2", "diff.autoRefreshIndex"),
            ("GIT_CONFIG_VALUE_2", "false"),
        ];
        // What the user set for their own sessions and their own git does not count here.
        let theirs = pinned.map(|(name, _)| (name.to_owned(), "their own".to_owned()));
        let host = HostEnv { vars: theirs.into(), ..HostEnv::default() };
        for kind in [JobKind::Coding, JobKind::Research] {
            let env = worker_env(kind, &host);
            for (name, value) in pinned {
                assert_eq!(env.get(name), Some(value), "{name}");
            }
        }
    }

    #[test]
    fn what_would_give_a_line_another_meaning_does_not_reach_a_worker() {
        // `git rev-parse --local-env-vars` of git 2.54, but for the count of settings, which every
        // worker gets anew.
        let of_one_repository = [
            "GIT_ALTERNATE_OBJECT_DIRECTORIES",
            "GIT_COMMON_DIR",
            "GIT_CONFIG",
            "GIT_CONFIG_PARAMETERS",
            "GIT_DIR",
            "GIT_GRAFT_FILE",
            "GIT_IMPLICIT_WORK_TREE",
            "GIT_INDEX_FILE",
            "GIT_NO_REPLACE_OBJECTS",
            "GIT_OBJECT_DIRECTORY",
            "GIT_PREFIX",
            "GIT_REPLACE_REF_BASE",
            "GIT_SHALLOW_FILE",
            "GIT_WORK_TREE",
        ];
        let others = [
            "CDPATH",
            "GIT_EXTERNAL_DIFF",
            "GIT_OBJECT_STORAGE_FORMAT",
            "GIT_REFERENCE_BACKEND",
            "GIT_REF_STORAGE_FORMAT",
            "GREP_OPTIONS",
            "RIPGREP_CONFIG_PATH",
        ];
        // What the user chose for all their repositories is theirs to choose.
        let kept = ["GIT_AUTHOR_NAME", "GIT_CONFIG_GLOBAL", "GIT_SSH_COMMAND"];
        let theirs = of_one_repository.iter().chain(&others).chain(&kept);
        let vars = theirs.map(|name| ((*name).to_owned(), "their own".to_owned())).collect();
        let env = worker_env(JobKind::Coding, &HostEnv { vars, ..HostEnv::default() });
        for name in of_one_repository.into_iter().chain(others) {
            assert_eq!(env.get(name), None, "{name}");
        }
        for name in kept {
            assert_eq!(env.get(name), Some("their own"), "{name}");
        }
        // On Windows the CLI would else answer `cat x` itself, not as the shell reads the line.
        assert_eq!(env.get("CLAUDE_CODE_DISABLE_IN_PROCESS_SHELL_READS"), Some("1"));
    }

    /// macOS' bash in the locale `zh_CN.eucCN` runs what stands in quotes in the line
    /// `echo "\u{4e2d}" "; rm x; " "\u{4e2d}"`.
    #[test]
    fn a_worker_s_shell_reads_its_line_as_utf_8_and_keeps_the_user_s_language() {
        let of = |name: &str, value: &str, names_ignore_case: bool| {
            let vars = vec![(name.to_owned(), value.to_owned())];
            let host = HostEnv { vars, names_ignore_case, ..HostEnv::default() };
            worker_env(JobKind::Coding, &host).get(name).map(str::to_owned)
        };
        let bare = ["", "C", "POSIX", "UTF-8", "utf-8"];
        let named = ["C.UTF-8", "en_US.UTF-8", "ca_ES.UTF-8@valencia"];
        let changed = [
            ("zh_CN.eucCN", "zh_CN.UTF-8"),
            ("zh_CN.GBK", "zh_CN.UTF-8"),
            ("ja_JP.utf8", "ja_JP.UTF-8"),
            ("ko_KR", "ko_KR.UTF-8"),
            ("sr_RS@latin", "sr_RS.UTF-8@latin"),
            ("de_DE@euro", "de_DE.UTF-8"),
            ("x.UTF-8.GBK", "x.UTF-8"),
            ("de_DE.UTF-8@euro.GBK", "de_DE.UTF-8@euro.GBK"),
        ];
        // One name for each category, as macOS and as Linux write them, and a folder.
        let none = [
            "sr_RS.UTF-8@latin/zh_CN.eucCN/C/C/C/C",
            "LC_NUMERIC=C.UTF-8@x;LC_CTYPE=zh_CN.GBK",
            "/usr/lib/locale/zh_CN.gbk",
        ];
        let kept = bare.into_iter().chain(named).map(|value| (value, Some(value)));
        let changed = changed.map(|(value, now)| (value, Some(now)));
        let cases = kept.chain(changed).chain(none.map(|value| (value, None)));
        for (value, now) in cases {
            for name in ["LC_ALL", "LC_CTYPE", "LANG"] {
                assert_eq!(of(name, value, false).as_deref(), now, "{name}={value}");
            }
        }
        // Another variable where names keep their case, and the same one where they do not.
        assert_eq!(of("lang", "zh_CN.GBK", false).as_deref(), Some("zh_CN.GBK"));
        assert_eq!(of("lang", "zh_CN.GBK", true).as_deref(), Some("zh_CN.UTF-8"));
        // It has the language of messages only.
        assert_eq!(of("LC_MESSAGES", "zh_CN.GBK", false).as_deref(), Some("zh_CN.GBK"));
    }
}
