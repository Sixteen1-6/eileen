//! The brain's allowlist on each kind of host (BUILD.md section 2.12): Windows' where variable
//! names ignore case, the Unix list where they keep it, and the runtime folder that the `eileen`
//! shim alone gets on the second. `HostEnv::names_ignore_case` picks it, so both lists are
//! tested on every OS.

use eileen_contracts::harness::SessionSpec;
use serde_json::Value;

use super::off_switches::BRAIN_VARS;
use super::{SESSION_VARS, brain, coding_worker, config, librarian, portable_json};
use crate::session::{
    BRAIN_ALLOWLIST, BRAIN_ALLOWLIST_UNIX, HostEnv, SessionEnv, probe_env, session_files,
};

/// What the Unix list leaves out: the folder of the user's sockets, the session bus, the two
/// display servers and the SSH agent.
const LEFT_OUT: [&str; 5] =
    ["XDG_RUNTIME_DIR", "DBUS_SESSION_BUS_ADDRESS", "DISPLAY", "WAYLAND_DISPLAY", "SSH_AUTH_SOCK"];

/// A user's environment on an Ubuntu desktop: every name on the Unix list, every name it leaves
/// out, the user's shell, a vendor's key, and `home` in lower case, which a host whose names keep
/// their case holds as a variable of its own.
fn linux_host() -> HostEnv {
    let vars = [
        ("HOME", "/home/someone"),
        ("USER", "someone"),
        ("LOGNAME", "someone"),
        ("LANG", "en_GB.UTF-8"),
        ("LC_ALL", "C.UTF-8"),
        ("LC_CTYPE", "en_GB.UTF-8"),
        ("TMPDIR", "/tmp/someone"),
        ("XDG_CONFIG_HOME", "/home/someone/.config"),
        ("XDG_DATA_HOME", "/home/someone/.local/share"),
        ("XDG_STATE_HOME", "/home/someone/.local/state"),
        ("XDG_CACHE_HOME", "/home/someone/.cache"),
        ("PATH", "/usr/local/bin:/usr/bin:/bin"),
        ("XDG_RUNTIME_DIR", "/run/user/1000"),
        ("DBUS_SESSION_BUS_ADDRESS", "unix:path=/run/user/1000/bus"),
        ("DISPLAY", ":0"),
        ("WAYLAND_DISPLAY", "wayland-0"),
        ("SSH_AUTH_SOCK", "/run/user/1000/keyring/ssh"),
        ("SHELL", "/bin/bash"),
        ("ANTHROPIC_API_KEY", "not-a-real-key"),
        ("home", "/elsewhere"),
    ];
    HostEnv {
        vars: vars.map(|(name, value)| (name.to_owned(), value.to_owned())).into(),
        names_ignore_case: false,
        ..HostEnv::default()
    }
}

/// The host's own value of `name`, spelled exactly so.
fn value<'host>(host: &'host HostEnv, name: &str) -> Option<&'host str> {
    host.vars.iter().find(|(var, _)| var == name).map(|(_, value)| value.as_str())
}

fn brain_env(host: &HostEnv) -> SessionEnv {
    session_files(&brain(), &config(), host).unwrap().env
}

#[test]
fn where_names_keep_their_case_a_session_without_a_shell_holds_the_unix_list() {
    assert_eq!(
        BRAIN_ALLOWLIST_UNIX,
        [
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
        ],
        "the Unix list as section 2.12 names it"
    );
    let host = linux_host();
    for (kind, spec) in [("brain", brain()), ("librarian", librarian())] {
        let env = session_files(&spec, &config(), &host).unwrap().env;
        for name in BRAIN_ALLOWLIST_UNIX {
            assert_eq!(env.get(name), value(&host, name), "{kind}: {name} is on the Unix list");
        }
        for name in env.names() {
            assert!(
                BRAIN_ALLOWLIST_UNIX.contains(&name)
                    || SESSION_VARS.contains(&name)
                    || BRAIN_VARS.contains(&name),
                "{kind}: {name} is neither on the Unix list nor the session's own"
            );
        }
    }
    assert_eq!(
        probe_env(&host, "probe").get("HOME"),
        Some("/home/someone"),
        "the model-alias probe takes the same list"
    );
    let built = HostEnv { brain_path: Some("/usr/bin:/bin".to_owned()), ..linux_host() };
    assert_eq!(brain_env(&built).get("PATH"), Some("/usr/bin:/bin"), "the constructed PATH wins");
}

#[test]
fn where_names_keep_their_case_the_brain_gets_no_socket_folder_bus_display_or_agent() {
    let host = linux_host();
    let env = brain_env(&host);
    for name in LEFT_OUT {
        assert!(value(&host, name).is_some(), "the user's environment holds {name}");
        assert!(env.get(name).is_none(), "{name} is left out of the Unix list");
        assert!(
            !BRAIN_ALLOWLIST.iter().any(|allowed| allowed.eq_ignore_ascii_case(name)),
            "{name} is not on Windows' list either"
        );
    }
    for name in ["SHELL", "ANTHROPIC_API_KEY", "home"] {
        assert!(env.get(name).is_none(), "{name} is on neither list");
    }
}

#[test]
fn where_names_ignore_case_the_brain_holds_the_windows_list_alone() {
    assert_eq!(
        BRAIN_ALLOWLIST,
        [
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
        ],
        "Windows' list as section 2.12 names it"
    );
    let mut host = linux_host();
    host.names_ignore_case = true;
    host.vars.extend(
        [("SystemRoot", r"C:\Windows"), ("USERPROFILE", r"C:\Users\someone")]
            .map(|(name, value)| (name.to_owned(), value.to_owned())),
    );
    let env = brain_env(&host);
    assert_eq!(env.get("SystemRoot"), Some(r"C:\Windows"), "a name on Windows' list");
    assert_eq!(env.get("USERPROFILE"), Some(r"C:\Users\someone"), "the Windows home folder");
    for name in BRAIN_ALLOWLIST_UNIX.iter().filter(|name| **name != "PATH").chain(&LEFT_OUT) {
        assert!(env.get(name).is_none(), "{name} is not on Windows' list");
    }
}

/// `linux_host()` with `XDG_RUNTIME_DIR` set to `folder`, or unset.
fn with_runtime_dir(folder: Option<&str>) -> HostEnv {
    let mut host = linux_host();
    host.vars.retain(|(name, _)| name != "XDG_RUNTIME_DIR");
    if let Some(folder) = folder {
        host.vars.push(("XDG_RUNTIME_DIR".to_owned(), folder.to_owned()));
    }
    host
}

/// The `env` that the MCP config gives Eileen's own server, the `eileen` shim.
fn shim_env(spec: &SessionSpec, host: &HostEnv) -> Value {
    let files = session_files(spec, &config(), host).unwrap();
    files.mcp_config["mcpServers"]["eileen"]["env"].clone()
}

#[test]
fn where_names_keep_their_case_the_shim_alone_gets_the_hosts_runtime_folder() {
    // WSLg's folder, which no fallback to `/run/user/<uid>` would find.
    let host = with_runtime_dir(Some("/mnt/wslg/runtime-dir"));
    for (kind, spec) in
        [("brain", brain()), ("librarian", librarian()), ("coding worker", coding_worker())]
    {
        assert_eq!(
            shim_env(&spec, &host)["XDG_RUNTIME_DIR"],
            "/mnt/wslg/runtime-dir",
            "{kind}: the host's folder as written, never ${{XDG_RUNTIME_DIR}}, which the CLI \
             would expand from its own environment"
        );
    }
    let files = session_files(&brain(), &config(), &host).unwrap();
    assert!(files.env.get("XDG_RUNTIME_DIR").is_none(), "never in the brain's environment");
    insta::assert_json_snapshot!("brain_mcp_unix", portable_json(&files.mcp_config));
    let mut windows = host;
    windows.names_ignore_case = true;
    // Where names keep their case, `xdg_runtime_dir` is another variable, which the core
    // never reads.
    let mut lower_case = with_runtime_dir(None);
    lower_case.vars.push(("xdg_runtime_dir".to_owned(), "/run/user/1000".to_owned()));
    let others = [
        ("lower case", lower_case),
        ("unset", with_runtime_dir(None)),
        ("empty", with_runtime_dir(Some(""))),
        ("relative", with_runtime_dir(Some("relative/run"))),
        ("expandable", with_runtime_dir(Some("/run/user/${EILEEN_SHIM_TOKEN}"))),
        ("names that ignore case", windows),
    ];
    for (case, host) in others {
        let env = shim_env(&brain(), &host);
        assert_eq!(env.get("XDG_RUNTIME_DIR"), None, "{case}: the shim gets no runtime folder");
        assert_eq!(
            env.as_object().map(serde_json::Map::len),
            Some(2),
            "{case}: the shim's token and the core's id alone"
        );
    }
}
