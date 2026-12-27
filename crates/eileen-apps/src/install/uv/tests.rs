use std::fmt::Write as _;

use serde_json::{Value, json};

use super::super::failure::InstallFailure::{self, *};
use super::super::failure::Source::Pypi;
use super::super::lock::LockRefusal;
use super::{MAX_ANSWER_BYTES, MAX_PACKAGES, MAX_PYTHONS, cause, check_list, program, pythons};

/// A Python, as uv lists it.
fn python(key: &str, version: &str) -> Value {
    json!({
        "key": key,
        "version": version,
        "version_parts": { "major": 3, "minor": 13, "patch": 1 },
        "path": "/usr/local/bin/python3",
        "symlink": null,
        "url": null,
        "os": "linux",
        "variant": "default",
        "implementation": "cpython",
        "arch": key.split('-').nth(3).unwrap_or("x86_64"),
        "libc": "gnu",
    })
}

fn chosen(list: &Value) -> Option<Vec<String>> {
    pythons(list.to_string().as_bytes())
}

/// A list of packages with one checksum each, in the form that uv writes.
fn list(packages: &[&str]) -> String {
    packages.iter().fold(String::new(), |mut list, package| {
        writeln!(list, "{package} \\\n    --hash=sha256:{}", "0a".repeat(32)).unwrap();
        list
    })
}

fn refusal(list: &str) -> InstallFailure {
    check_list(list.as_bytes(), "resolve-mcp", "1.2.0").unwrap_err()
}

#[test]
fn the_newest_python_of_each_version_is_kept_and_the_newest_comes_last() {
    let mut odd = [
        python("pypy-3.11.13-linux-x86_64-gnu", "3.11.13"),
        python("cpython-3.14.2+freethreaded-linux-x86_64-gnu", "3.14.2"),
        python("cpython-3.15.0a2-linux-x86_64-gnu", "3.15.0a2"),
        python("cpython-2.7.18-linux-x86_64-gnu", "2.7.18"),
        python("cpython-3.16-linux-x86_64-gnu", "3.16"),
        python("cpython-3.16.0.1-linux-x86_64-gnu", "3.16.0.1"),
        python("--python-preference", "3.17.0"),
        python("/usr/bin/python3.17", "3.17.0"),
        python(&"a".repeat(101), "3.17.0"),
        python("", "3.17.0"),
    ];
    odd[0]["implementation"] = json!("pypy");
    odd[1]["variant"] = json!("freethreaded");
    let usual = [
        ("cpython-3.13.18-linux-x86_64-gnu", "3.13.18"),
        ("cpython-3.13.18-linux-x86_64-gnu", "3.13.18"),
        ("cpython-3.13.5-linux-x86_64-gnu", "3.13.5"),
        ("cpython-3.9.25-linux-x86_64-gnu", "3.9.25"),
        ("cpython-3.12.3-linux-x86_64-gnu", "3.12.3"),
        ("cpython-3.12.12-linux-x86_64-gnu", "3.12.12"),
    ];
    let usual = usual.map(|(key, version)| python(key, version));
    let all: Vec<_> = odd.into_iter().chain(usual).collect();
    let names = ["3.9.25", "3.12.12", "3.13.18"].map(|v| format!("cpython-{v}-linux-x86_64-gnu"));
    assert_eq!(chosen(&Value::Array(all)), Some(names.to_vec()));
}

/// On Windows, say, where a package may have files for one of them only.
#[test]
fn a_python_for_each_kind_of_processor_is_tried() {
    let listed = [
        ("cpython-3.13.5-windows-x86-none", "3.13.5"),
        ("cpython-3.13.4-windows-x86_64-none", "3.13.4"),
        ("cpython-3.13.4-windows-x86-none", "3.13.4"),
        ("cpython-3.12.9-windows-x86_64-none", "3.12.9"),
        ("cpython-3.12.9-windows-aarch64-none", "3.12.9"),
    ];
    let names = [listed[4], listed[3], listed[1], listed[0]].map(|(key, _)| key.to_owned());
    let list = listed.map(|(key, version)| python(key, version));
    assert_eq!(chosen(&Value::Array(list.to_vec())), Some(names.to_vec()));
}

#[test]
fn only_the_newest_few_pythons_are_tried() {
    let many = (0..20).map(|minor| python(&format!("python-{minor}"), &format!("3.{minor}.0")));
    let names: Vec<_> = (20 - MAX_PYTHONS..20).map(|minor| format!("python-{minor}")).collect();
    assert_eq!(chosen(&many.collect()), Some(names));
}

#[test]
fn an_answer_that_lists_no_pythons_is_told_from_one_that_is_no_list() {
    assert_eq!(chosen(&json!([])), Some(Vec::new()));
    let mut without = python("a", "3.13.1");
    without.as_object_mut().unwrap().remove("variant");
    for bad in [json!({}), json!([1]), json!(null), json!([without])] {
        assert_eq!(chosen(&bad), None, "{bad}");
    }
    assert_eq!(pythons(b""), None);
    assert_eq!(pythons(b"[]\nwarning: x"), None);
}

#[test]
fn a_list_of_uvs_is_what_is_installed() {
    let mut said = list(&["anyio==4.16.0", "resolve-mcp==1.2", "tzdata==1!2026.6.post1"]);
    writeln!(said, "zod==3.0rc1 \\").unwrap();
    writeln!(said, "    --hash=sha256:{} \\", "1".repeat(64)).unwrap();
    writeln!(said, "    --hash=sha256:{}", "f".repeat(64)).unwrap();
    for (identifier, version) in [
        ("resolve-mcp", "1.2"),
        ("Resolve_MCP", "1.2.0"),
        ("resolve.-mcp", "01.02.00"),
        ("resolve-mcp", "0!1.2"),
    ] {
        let install = check_list(said.as_bytes(), identifier, version).unwrap();
        assert_eq!((install.packages, &install.list), (4, &said), "{identifier} {version}");
        assert_eq!(install.digest, format!("blake3:{}", blake3::hash(said.as_bytes()).to_hex()));
    }
}

#[test]
fn a_version_is_the_same_however_its_numbers_are_written() {
    for (one, other) in [
        ("2.0.0rc1", "2rc01"),
        ("1.0.post1", "1.post01"),
        ("1!2.0.dev3", "01!02.dev03"),
        ("10.20", "10.20.0"),
        ("1.0rc0.post0", "1rc00.post00"),
        ("0", "0.0"),
    ] {
        let said = list(&[&format!("resolve-mcp=={one}")]);
        assert!(check_list(said.as_bytes(), "resolve-mcp", other).is_ok(), "{one} {other}");
    }
}

#[test]
fn a_list_has_the_server_at_the_approved_version() {
    for (package, version) in [
        ("resolve-mcp", "1.2.1"),
        ("resolve-mcp", "1!1.2.0"),
        ("resolve-mcp", "1.2.0rc1"),
        ("resolve-mcp", "1.2.0.post1"),
        ("resolve-mcp", "1.2.0.post0"),
        ("resolve-mcp", "1.2.0.1"),
        ("resolve-mcp", "1.0.2"),
        ("resolve-mcp", "10.2.0"),
        ("resolve-mcp", "1.20"),
        ("resolve", "1.2.0"),
        ("resolve-mcp-2", "1.2.0"),
    ] {
        let said = list(&["anyio==4.16.0", &format!("{package}=={version}")]);
        assert_eq!(refusal(&said), NoList, "{package} {version}");
    }
    assert_eq!(refusal(""), NoList);
}

/// Each of these is a line that uv takes in such a list, or one that it could write.
#[test]
fn a_list_holds_nothing_but_packages_with_checksums() {
    let own = list(&["resolve-mcp==1.2.0"]);
    let hash = format!("    --hash=sha256:{}", "0a".repeat(32));
    for line in [
        "--index-url https://example.com/simple",
        "--extra-index-url=https://example.com/simple",
        "-r other.txt",
        "-e .",
        "",
        "# via resolve-mcp",
        "    # via resolve-mcp",
        "anyio @ https://example.com/anyio-1-py3-none-any.whl \\",
        "https://example.com/anyio-1-py3-none-any.whl \\",
        "./anyio-1-py3-none-any.whl \\",
        "anyio==1.0 ; python_version > '3' \\",
        "anyio[trio]==1.0 \\",
        "anyio==1.0+local \\",
        "anyio===1.0 \\",
        "anyio>=1.0 \\",
        "anyio==1.* \\",
        "Anyio==1.0 \\",
        "an_yio==1.0 \\",
        "-anyio==1.0 \\",
        " anyio==1.0 \\",
        "anyio==1.0 --config-settings=a=b \\",
        "resolve-mcp==1.2.0 \\",
        // These two stop where they should go on, and the other way round.
        "anyio==1.0",
        "anyio==1.0 \\\r",
    ] {
        assert_eq!(refusal(&format!("{own}{line}\n{hash}\n")), NoList, "{line}");
        assert_eq!(refusal(&format!("{line}\n{hash}\n{own}")), NoList, "{line}");
    }
    assert_eq!(refusal(&format!("{hash}\n{own}")), NoList, "a checksum of nothing");
    assert_eq!(refusal(&format!("{own}anyio==1.0\n")), NoList, "a package without one");
    assert!(check_list(b"resolve-mcp==1.2.0 \xff", "resolve-mcp", "1.2.0").is_err());
}

#[test]
fn a_checksum_is_a_whole_sha256() {
    let digest = "0a".repeat(32);
    for bad in [
        format!("--hash=sha256:{digest}"),
        format!("    --hash=md5:{digest}"),
        format!("    --hash=sha256:{}", digest.to_uppercase()),
        format!("    --hash=sha256:{digest}0"),
        format!("    --hash=sha256:{}", digest.get(1..).unwrap()),
        format!("    --hash=sha256:{digest} "),
        format!("    --hash=sha256:{digest} \\"),
        format!("    --hash=sha256:{digest}\r"),
        "    --hash=sha256:".to_owned(),
    ] {
        assert_eq!(refusal(&format!("resolve-mcp==1.2.0 \\\n{bad}\n")), NoList, "{bad:?}");
    }
}

#[test]
fn a_list_has_a_limit() {
    let own = "resolve-mcp==1.2.0".to_owned();
    let of = |most: usize| {
        let names: Vec<_> = (1..most).map(|n| format!("a{n}==1")).chain([own.clone()]).collect();
        list(&names.iter().map(String::as_str).collect::<Vec<_>>())
    };
    let most = check_list(of(MAX_PACKAGES).as_bytes(), "resolve-mcp", "1.2.0").unwrap();
    assert_eq!(most.packages, MAX_PACKAGES);
    assert_eq!(refusal(&of(MAX_PACKAGES + 1)), Refused(LockRefusal::TooMany));
    let mut long = list(&[&own]);
    long.push_str(&" ".repeat(MAX_ANSWER_BYTES - long.len()));
    assert_eq!(refusal(&long), NoList);
    assert_eq!(refusal(&format!("{long} ")), Refused(LockRefusal::TooLarge));
}

/// What uv 0.14 says of a package with these files, on Linux.
fn shown(files: &[&str]) -> String {
    let mut said = "Name: resolve-mcp\nVersion: 1.2.0\nLocation: /mcp/env/lib/python3.13/\
        site-packages\nRequires: mcp, pydantic\nRequired-by:\nFiles:\n"
        .to_owned();
    for file in files.iter().chain(&["resolve_mcp/__init__.py", "resolve_mcp/bin/other"]) {
        writeln!(said, "  {file}").unwrap();
    }
    said
}

#[test]
fn a_server_starts_with_the_program_that_has_its_name() {
    let own = "../../../bin/resolve-mcp";
    let alike = "../../../bin/resolve_mcp";
    let other = "../../../bin/serve";
    let rsv = "../../../bin/rsv-mcp";
    for (files, path) in [
        (&[own][..], Some("bin/resolve-mcp")),
        (&[other, alike, own], Some("bin/resolve-mcp")),
        (&[rsv, alike], Some("bin/resolve_mcp")),
        (&[other], Some("bin/serve")),
        (&[other, rsv], Some("bin/rsv-mcp")),
        (&[other, "../../../bin/Rsv_MCP_server"], Some("bin/Rsv_MCP_server")),
        (&["../../Scripts/serve.exe"], Some("Scripts/serve.exe")),
        (&["../../Scripts/Resolve.MCP.exe", rsv], Some("Scripts/Resolve.MCP.exe")),
        // Data that a package has in a folder by the other OS's name.
        (
            &["../../Scripts/resolve-mcp.exe", "../../bin/resolve-mcp"],
            Some("Scripts/resolve-mcp.exe"),
        ),
        (&[own, "../../../Scripts/resolve-mcp.exe"], Some("bin/resolve-mcp")),
        (&[alike, "../../../bin/Resolve-mcp"], None),
        (&[other, rsv, "../../../bin/rsv-mcp-server"], None),
        (&[other, "../../../bin/resolve-mcp-setup"], None),
        (&[], None),
    ] {
        let found = program(shown(files).as_bytes(), "resolve-mcp");
        assert_eq!(found.as_deref(), path, "{files:?}");
    }
    for file in [
        "bin/serve",
        "../bin/serve",
        "../../../../bin/serve",
        "resolve_mcp/../../../../bin/serve",
        "../../../bin/../serve",
        "../../../bin/a/serve",
        "../../../bin/-c",
        "../../../bin/.serve",
        "../../../bin/a b",
        "../../../bin/$HOME",
        "../../../bin/",
        "../../../share/serve",
        "../../Scripts/serve",
        "../../Scripts/serve.cmd",
        "../../Scripts/.exe",
    ] {
        assert_eq!(program(shown(&[file]).as_bytes(), "resolve-mcp"), None, "{file}");
    }
    let without_files = shown(&[own]).replace("Files:\n", "");
    assert_eq!(program(without_files.as_bytes(), "resolve-mcp"), None);
}

/// uv's own words, of the versions 0.14.0, 0.10.0 and 0.6.0.
#[test]
fn a_reason_of_uvs_is_known_by_how_it_begins() {
    for (said, failure) in [
        (
            "error: No solution found when resolving dependencies\n  cause: Because there is no \
             version of mcp-server-time==0.0.1 and you require mcp-server-time==0.0.1, we can \
             conclude that your requirements are unsatisfiable.\n",
            NoFit,
        ),
        (
            "warning: pip-compile's `--no-config` has no effect (uv does not use a configuration \
             file)\n  × No solution found when resolving dependencies:\n  ╰─▶ Because docopt==0.6.2 \
             has no usable wheels and you require\n      docopt==0.6.2, we can conclude that your \
             requirements are unsatisfiable.\n",
            NoFit,
        ),
        (
            "error: No solution found when resolving dependencies\n  cause: Because docopt==0.6.2 \
             has no usable wheels.\n\nhint: Wheels are required for `docopt` because building from \
             source is disabled for all packages (i.e., with `--no-build`)\n",
            NeedsBuilding,
        ),
        (
            "  × No solution found when resolving dependencies:\n  ╰─▶ Because docopt==0.6.2 has no \
             usable wheels.\n\n      hint: Wheels are required for `docopt` because building from \
             source is\n      disabled for all packages (i.e., with `--no-build`)\n",
            NeedsBuilding,
        ),
        (
            "  × Request failed after 3 retries\n  ├─▶ Failed to fetch: `https://pypi.org/simple/x/`\
             \n  ├─▶ client error (Connect)\n  ╰─▶ invalid peer certificate: UnknownIssuer\n  help: \
             Consider enabling use of system TLS certificates with the\n        `--native-tls` \
             command-line flag\n",
            NotTrusted(Pypi),
        ),
        (
            "error: Request failed after 3 retries in 11.0s\n  cause: Failed to fetch: \
             https://pypi.org/simple/x/\n  cause: client error (Connect)\n  cause: dns error\n  \
             cause: error resolving DNS\n  cause: failed to lookup address information: Temporary \
             failure in name resolution\n",
            Offline(Pypi),
        ),
        (
            "error: Failed to fetch: `https://pypi.org/simple/x/`\n  Caused by: Request failed after \
             3 retries\n  Caused by: client error (Connect)\n  Caused by: tcp connect error: \
             Connection refused (os error 111)\n  Caused by: Connection refused (os error 111)\n",
            Offline(Pypi),
        ),
        (
            "error: Request failed after 3 retries in 14.9s\n  cause: error sending request for url \
             (https://pypi.org/simple/x/)\n  cause: operation timed out\n",
            Offline(Pypi),
        ),
        (
            "error: Request failed after 3 retries\n  Caused by: HTTP status server error (503 \
             Service Unavailable) for url (https://pypi.org/simple/x/)\n",
            Registry(Pypi),
        ),
        (
            "Resolved 31 packages in 411ms\n  × Failed to download `attrs==1`\n  ╰─▶ Hash mismatch \
             for `attrs==1`\n\n      Expected:\n        sha256:23\n\n      Computed:\n        \
             sha256:f0\n",
            WrongChecksum,
        ),
        ("error: No interpreter found for Python 3.99 in search path\n", Other),
        ("warning: `requests==2.32.0` is yanked (reason: \"HTTP status 1\")\n", Other),
        ("", Other),
        ("\u{0}\u{1}\u{2}", Other),
    ] {
        assert_eq!(cause(said.as_bytes()), failure, "{said}");
    }
}

/// uv puts the OS's number for an error behind its words, and those of Windows are others.
#[test]
fn a_file_that_uv_cannot_write_is_known_by_the_number_of_the_error() {
    let (full, denied) = if cfg!(windows) { (112, 5) } else { (28, 13) };
    let said = |code: i32| {
        format!(
            "error: Failed to install: mcp-2.4.1-py3-none-any.whl (mcp==2.4.1)\n  cause: failed to \
             copy file from /a to /b: What the OS says (os error {code})\n"
        )
    };
    assert_eq!(cause(said(full).as_bytes()), DiskFull);
    assert_eq!(cause(said(denied).as_bytes()), NotAllowed);
    assert_eq!(cause(said(99_999).as_bytes()), Other);
    let more = format!("{}{}{}", said(denied), said(full), said(99_999));
    assert_eq!(cause(more.as_bytes()), DiskFull, "the last that is about a file");
    for (from, to) in [
        // The words of a part of uv's that makes temporary folders.
        (")\n", ") at path \"/home/ana/.cache/uv/.tmpAbC123\"\n"),
        // Versions up to 0.10 write no line longer than 80 characters.
        (" error ", "\n      error "),
        ("error ", "error\n  │   "),
    ] {
        let said = said(full);
        let (before, after) = said.rsplit_once(from).unwrap();
        assert_eq!(cause(format!("{before}{to}{after}").as_bytes()), DiskFull, "{to:?}");
    }
    for other in [
        "(os error 28",
        "(os 28)",
        "(os error x)",
        "os error 28)",
        "(ose error 28)",
        "(os version 28)",
    ] {
        assert_eq!(cause(other.replace("28", &full.to_string()).as_bytes()), Other, "{other}");
    }
    let first = format!("{}  cause: operation timed out\n{}", said(full), said(denied));
    assert_eq!(cause(first.as_bytes()), Offline(Pypi), "uv's own words come first");
}
