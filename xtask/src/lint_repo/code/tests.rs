//! Fixture tests of checks 10, 14 and 16: each seeds one violation into the clean tree.

use super::super::mem::MemTree;
use super::super::{Check, run};

fn found(tree: &MemTree, check: Check) -> Vec<String> {
    run(tree)
        .unwrap()
        .into_iter()
        .filter(|f| f.check == check)
        .map(|f| format!("{}:{} {}", f.path, f.line.unwrap_or(0), f.problem))
        .collect()
}

#[test]
fn unsafe_code_outside_an_ffi_module_fails() {
    let mut tree = MemTree::clean();
    tree.set(
        "crates/demo/src/io.rs",
        "// unsafe in a comment is fine\nconst S: &str = \"unsafe\";\nfn f() {\n    unsafe { g() }\n}\n",
    );
    tree.set(
        "crates/demo/src/ffi.rs",
        "fn h() {\n    // SAFETY: none needed.\n    unsafe { g() }\n}\n",
    );
    tree.set("crates/demo/src/ffi/uia.rs", "unsafe fn k() {}\n");
    let found = found(&tree, Check::Unsafe);
    assert_eq!(found, ["crates/demo/src/io.rs:4 unsafe code outside an `ffi` module"], "{found:?}");
}

#[test]
fn a_native_link_outside_a_mac_crates_ffi_module_or_list_fails() {
    let audio = "#[link(name = \"CoreAudio\", kind = \"framework\")]\nunsafe extern \"C\" {}\n";
    let mut tree = MemTree::clean();
    tree.set("crates/demo-mac/src/ffi/hal.rs", audio);
    tree.set(
        "crates/demo-mac/src/ffi.rs",
        "// \u{e9}t\u{e9}: a wide letter before the line\n#[link(name = \"objc\")]\nunsafe extern \"C\" {}\n",
    );
    tree.set(
        "crates/demo/src/doc.rs",
        "/// `#[link(name = \"z\")]` in a doc\nconst S: &str = \"#[link(name = \\\"z\\\")]\";\n\
         unsafe extern \"C\" {\n    #[link_name = \"y\"]\n    fn x();\n}\n",
    );
    tree.set(
        "crates/demo/src/calls.rs",
        "fn link(a: u8) {}\nfn g(x: X) {\n    x.link(1);\n    X::link(2);\n    \
         assert_eq!(link(3), link(4));\n    f(a, link(5));\n    \
         let v = vec![link(6)];\n    let w = [link(7), link(8)];\n    \
         cfg_attr(a, link(9));\n}\n",
    );
    tree.set("crates/demo-mac/src/io.rs", audio);
    tree.set("crates/demo-win/src/ffi.rs", audio);
    tree.set("crates/demo/nested-mac/src/ffi.rs", "#[link(name = \"objc\")]\n");
    tree.set(
        "crates/demo/src/a.rs",
        "# [link(name = \"z\")]\nunsafe extern \"C\" {}\n# ! [ link(name = \"y\")]\n",
    );
    tree.set("crates/demo/src/b.rs", "#[ cfg_attr(unix, link(name = \"z\"))]\n");
    tree.set(
        "crates/demo/src/e.rs",
        "#[cfg_attr(a, cfg_attr(b, link(name = \"z\")))]\n#![cfg_attr(all(a, b), inline, link(name = \"z\"))]\n",
    );
    tree.set(
        "crates/demo-mac/src/ffi/spaced.rs",
        "#[link(name=\"objc\")]\n#[link( kind = \"framework\" , name = \"CoreAudio\" )]\n\
         #[link(name = \"objc\", modifiers = \"+verbatim\")]\n#[link(name = \"z\", name = \"objc\")]\n",
    );
    tree.set(
        "crates/demo-mac/src/ffi/gl.rs",
        "#[link(name = \"OpenGL\", kind = \"framework\")]\nunsafe extern \"C\" {}\n\
         #[link(name = \"objc\", kind = \"framework\")]\nunsafe extern \"C\" {}\n\
         #[cfg_attr(target_os = \"macos\", link(name = \"z\"))]\nunsafe extern \"C\" {}\n",
    );
    let found: Vec<String> =
        found(&tree, Check::Unsafe).into_iter().filter(|f| f.contains("link")).collect();
    assert_eq!(
        found,
        [
            "crates/demo-mac/src/ffi/gl.rs:1 links `name = \"OpenGL\", kind = \"framework\"`, \
             not one of the libraries a `-mac` crate may link",
            "crates/demo-mac/src/ffi/gl.rs:3 links `name = \"objc\", kind = \"framework\"`, \
             not one of the libraries a `-mac` crate may link",
            "crates/demo-mac/src/ffi/gl.rs:5 links `name = \"z\"`, \
             not one of the libraries a `-mac` crate may link",
            "crates/demo-mac/src/ffi/spaced.rs:3 links `name = \"objc\", modifiers = \
             \"+verbatim\"`, not one of the libraries a `-mac` crate may link",
            "crates/demo-mac/src/ffi/spaced.rs:4 links `name = \"z\", name = \"objc\"`, not one \
             of the libraries a `-mac` crate may link",
            "crates/demo-mac/src/io.rs:1 a `#[link]` outside a `-mac` crate's `ffi` module",
            "crates/demo-win/src/ffi.rs:1 a `#[link]` outside a `-mac` crate's `ffi` module",
            "crates/demo/nested-mac/src/ffi.rs:1 a `#[link]` outside a `-mac` crate's `ffi` module",
            "crates/demo/src/a.rs:1 a `#[link]` outside a `-mac` crate's `ffi` module",
            "crates/demo/src/a.rs:3 a `#[link]` outside a `-mac` crate's `ffi` module",
            "crates/demo/src/b.rs:1 a `#[link]` outside a `-mac` crate's `ffi` module",
            "crates/demo/src/e.rs:1 a `#[link]` outside a `-mac` crate's `ffi` module",
            "crates/demo/src/e.rs:2 a `#[link]` outside a `-mac` crate's `ffi` module",
        ],
        "{found:?}"
    );
}

/// Some frameworks are for one crate or two: the user's yes is the overlay's to ask for, other apps'
/// windows are desktop control's to touch, and the HUD draws its own.
#[test]
fn a_framework_that_only_another_mac_crate_may_link_fails() {
    let link = |name: &str| format!("#[link(name = \"{name}\", kind = \"framework\")]\n");
    let check = link("LocalAuthentication");
    let windows =
        ["ApplicationServices", "AppKit", "CoreFoundation", "CoreGraphics"].map(link).concat();
    let hud = ["AppKit", "CoreFoundation", "CoreGraphics", "CoreText", "IOKit", "QuartzCore"];
    let hud = hud.map(link).concat();
    let mut tree = MemTree::clean();
    for (dir, holds) in [("shell", &check), ("desktop", &windows), ("hud", &hud)] {
        tree.set(&format!("crates/eileen-{dir}-mac/src/ffi.rs"), holds);
    }
    assert_eq!(found(&tree, Check::Unsafe), Vec::<String>::new());

    let problem = |path: &str, line: usize, name: &str| {
        format!(
            "{path}:{line} links `name = \"{name}\", kind = \"framework\"`, not one of the \
             libraries a `-mac` crate may link"
        )
    };
    tree.set("crates/demo-mac/src/ffi.rs", &format!("{check}{windows}"));
    tree.set("crates/eileen-desktop-mac/src/ffi/check.rs", &check);
    tree.set("crates/eileen-desktop-mac/src/ffi/text.rs", &link("CoreText"));
    tree.set("crates/eileen-hud-mac/src/ffi/ask.rs", &link("ApplicationServices"));
    tree.set("crates/eileen-shell-mac/src/ffi/windows.rs", &link("AppKit"));
    assert_eq!(
        found(&tree, Check::Unsafe),
        [
            problem("crates/demo-mac/src/ffi.rs", 1, "LocalAuthentication"),
            problem("crates/demo-mac/src/ffi.rs", 2, "ApplicationServices"),
            problem("crates/demo-mac/src/ffi.rs", 3, "AppKit"),
            problem("crates/demo-mac/src/ffi.rs", 4, "CoreFoundation"),
            problem("crates/demo-mac/src/ffi.rs", 5, "CoreGraphics"),
            problem("crates/eileen-desktop-mac/src/ffi/check.rs", 1, "LocalAuthentication"),
            problem("crates/eileen-desktop-mac/src/ffi/text.rs", 1, "CoreText"),
            problem("crates/eileen-hud-mac/src/ffi/ask.rs", 1, "ApplicationServices"),
            problem("crates/eileen-shell-mac/src/ffi/windows.rs", 1, "AppKit"),
        ]
    );
}

#[test]
fn a_build_script_or_cargo_config_that_links_fails() {
    let mut tree = MemTree::clean();
    tree.set(
        "crates/demo/build.rs",
        "fn main() {\n    println!(\"cargo:rerun-if-changed=build.rs\");\n    \
         println!(\"cargo:rustc-link-lib=framework=OpenGL\");\n}\n",
    );
    tree.set("crates/other/Cargo.toml", "[package]\nname = \"other\"\nbuild = \"make.rs\"\n");
    tree.set(
        "crates/other/make.rs",
        "fn main() {\n    println!(\"cargo::rustc-link-arg=-lz\");\n}\n",
    );
    tree.set(
        "crates/quiet/build.rs",
        "fn main() {\n    println!(\"cargo:rerun-if-changed=x\");\n}\n",
    );
    tree.set(
        ".cargo/config.toml",
        "[target.x86_64-pc-windows-msvc]\nrustflags = [\"-C\", \"target-feature=+crt-static\"]\n\n\
         [target.aarch64-apple-darwin]\nrustflags = [\"-l\", \"framework=OpenGL\"]\n\n\
         [build]\nrustflags = \"-C link-arg=-lz\"\n",
    );
    tree.set("crates/demo/.cargo/config", "[target.x.foo]\nrustc-link-lib = [\"z\"]\n");
    let found: Vec<String> =
        found(&tree, Check::Unsafe).into_iter().filter(|f| f.contains("link")).collect();
    assert_eq!(
        found,
        [
            ".cargo/config.toml:0 `rustflags` links `link-arg=-lz` outside a `-mac` crate's \
             `ffi` module",
            ".cargo/config.toml:0 `rustflags` links `-l` outside a `-mac` crate's `ffi` module",
            "crates/demo/.cargo/config:0 `rustc-link-lib` links outside a `-mac` crate's `ffi` \
             module",
            "crates/demo/build.rs:3 a build script links `rustc-link-lib` outside a `-mac` \
             crate's `ffi` module",
            "crates/other/make.rs:2 a build script links `rustc-link-arg` outside a `-mac` \
             crate's `ffi` module",
        ],
        "{found:?}"
    );
}

/// How many links the crate's own `ffi` files have, which all pass.
fn own_links(crate_name: &str, modules: &[&str]) -> usize {
    let mut tree = MemTree::clean();
    let mut links = 0;
    for module in modules {
        let path = format!("crates/{crate_name}/src/ffi/{module}.rs");
        let text = std::fs::read_to_string(crate::repo_root().join(&path)).unwrap();
        links += text.matches("#[link(").count();
        tree.set(&path, &text);
    }
    assert_eq!(found(&tree, Check::Unsafe), Vec::<String>::new(), "{crate_name}");
    links
}

#[test]
fn the_mac_audio_crates_own_links_pass() {
    let links = own_links("eileen-audio-mac", &["hal", "objc", "unit"]);
    assert_eq!(links, 4, "CoreAudio, AudioToolbox, AVFoundation and objc");
}

#[test]
fn the_mac_shell_crates_own_links_pass() {
    let links = own_links("eileen-shell-mac", &["local_auth"]);
    assert_eq!(links, 2, "LocalAuthentication and objc");
}

#[test]
fn the_workspace_must_deny_unsafe_code_and_undocumented_blocks() {
    let mut tree = MemTree::clean();
    tree.set(
        "Cargo.toml",
        "[workspace]\nmembers = [\"crates/*\"]\n\n[workspace.lints.rust]\nunsafe_code = \"warn\"\n\n\
         [workspace.lints.clippy]\nundocumented_unsafe_blocks = { level = \"deny\", priority = 1 }\n",
    );
    let found = found(&tree, Check::Unsafe);
    assert_eq!(found.len(), 2, "unsafe_code warns and one lint is missing: {found:?}");
    assert!(found.iter().any(|f| f.contains("`unsafe_code`")), "{found:?}");
    assert!(found.iter().any(|f| f.contains("`multiple_unsafe_ops_per_block`")), "{found:?}");
}

#[test]
fn the_real_workspace_lints_deny_unsafe_code_and_hold_the_safety_comments() {
    // Check 10 is delegated to clippy for the safety comments and the one operation per block;
    // its configuration assertion runs over the repository's own root manifest.
    let manifest = std::fs::read_to_string(crate::repo_root().join("Cargo.toml")).unwrap();
    let mut tree = MemTree::clean();
    tree.set("Cargo.toml", &manifest);
    assert_eq!(found(&tree, Check::Unsafe), Vec::<String>::new(), "the root Cargo.toml");
    for lint in [
        "unsafe_code = \"deny\"",
        "undocumented_unsafe_blocks = \"deny\"",
        "multiple_unsafe_ops_per_block = \"deny\"",
    ] {
        assert!(manifest.contains(lint), "the root Cargo.toml has `{lint}`");
    }
}

#[test]
fn a_credential_path_or_the_registration_command_in_source_fails() {
    let mut tree = MemTree::clean();
    tree.set(
        "crates/demo/src/io.rs",
        "// see C:\\\\Users\\\\x\\\\.VENDOR-CLI\\\\secret.json\nfn f() {}\n",
    );
    tree.set("crates/demo/config.toml", "run = \"vendor mcp add eileen\"\n");
    tree.set("docs/a.md", "Markdown may name .vendor-cli/secret.json to say it is never read.\n");
    let found = found(&tree, Check::CredentialBoundary);
    assert_eq!(found.len(), 2, "the source and the configuration, not the docs: {found:?}");
    assert!(found[0].starts_with("crates/demo/config.toml:1 names `vendor mcp add`"), "{found:?}");
    assert!(
        found[1].starts_with("crates/demo/src/io.rs:1 names `.vendor-cli/secret.json`"),
        "{found:?}"
    );
}

#[test]
fn a_spawn_outside_the_sanctioned_sites_fails() {
    let mut tree = MemTree::clean();
    tree.set(
        "crates/demo/src/spawn.rs",
        "#[expect(clippy::disallowed_methods, reason = \"the demo's one spawn\")]\n\
         pub(crate) fn spawn_child() {\n    std::process::Command::new(\"x\");\n}\n\
         fn other() {\n    let c = Command::new(\"y\");\n}\n\
         /// Never `Command::new` here.\nfn quiet() { let s = \"Command::new\"; }\n",
    );
    tree.set("xtask/src/run.rs", "fn git() { std::process::Command::new(\"git\"); }\n");
    let found = found(&tree, Check::CredentialBoundary);
    assert_eq!(
        found,
        ["crates/demo/src/spawn.rs:6 a process spawn outside the supervisor"],
        "{found:?}"
    );
}

#[test]
fn an_extra_disallowed_methods_expectation_fails() {
    let mut tree = MemTree::clean();
    tree.set(
        "crates/demo/src/clock.rs",
        "#[expect(\n    clippy::disallowed_methods,\n    reason = \"another clock\"\n)]\nfn now() {}\n\
         fn start() {\n    #[expect(clippy::disallowed_methods, reason = \"a test daemon\")]\n    let x = 1;\n}\n\
         #[expect(clippy::too_many_lines, reason = \"long\")]\nfn long() {}\n",
    );
    let found = found(&tree, Check::CredentialBoundary);
    assert_eq!(found.len(), 2, "the function and the statement, not the other lint: {found:?}");
    assert!(found[0].contains(":1 ") && found[0].contains("on `now`"), "{found:?}");
    assert!(found[1].contains(":7 ") && found[1].contains("on `start`"), "{found:?}");
}

#[test]
fn a_module_wide_or_cfg_attr_disallowed_methods_expectation_fails() {
    let mut tree = MemTree::clean();
    tree.set(
        "crates/demo/src/clock.rs",
        "#![expect(clippy::disallowed_methods, reason = \"the whole module\")]\n\
         #[cfg_attr(test, expect(clippy::disallowed_methods, reason = \"tests only\"))]\n\
         fn now() {}\n#[cfg_attr(windows, expect(clippy::too_many_lines, reason = \"long\"))]\n\
         fn long() {}\n",
    );
    let found = found(&tree, Check::CredentialBoundary);
    assert_eq!(found.len(), 2, "the module and the function, not the other lint: {found:?}");
    assert!(found.iter().any(|f| f.contains(":1 ") && f.contains("the whole module")), "{found:?}");
    assert!(found.iter().any(|f| f.contains(":2 ") && f.contains("on `now`")), "{found:?}");
}

#[test]
fn an_ignore_or_should_panic_under_cfg_attr_fails() {
    let mut tree = MemTree::clean();
    tree.set(
        "crates/demo/tests/it/more.rs",
        "#[test]\n#[cfg_attr(windows, ignore = \"slow\")]\nfn a() {}\n\
         #[test]\n#[cfg_attr(unix, should_panic)]\nfn b() {}\n#[cfg_attr(test, derive(Debug))]\nstruct C;\n",
    );
    let found = found(&tree, Check::Tests);
    assert_eq!(
        found,
        [
            "crates/demo/tests/it/more.rs:2 a `#[ignore]` test",
            "crates/demo/tests/it/more.rs:5 a `#[should_panic]` test"
        ],
        "{found:?}"
    );
}

#[test]
fn ignored_and_panicking_tests_fail() {
    let mut tree = MemTree::clean();
    tree.set(
        "crates/demo/tests/it/more.rs",
        "#[test]\n#[ignore = \"slow\"]\nfn a() {}\n#[test]\n#[should_panic]\nfn b() {}\n\
         const S: &str = \"#[ignore]\";\n",
    );
    let found = found(&tree, Check::Tests);
    assert_eq!(
        found,
        [
            "crates/demo/tests/it/more.rs:2 a `#[ignore]` test",
            "crates/demo/tests/it/more.rs:5 a `#[should_panic]` test"
        ],
        "{found:?}"
    );
}

#[test]
fn a_real_sleep_in_test_code_fails() {
    let mut tree = MemTree::clean();
    tree.set(
        "crates/demo/src/lib.rs",
        &format!(
            "{}\nfn wait() {{ std::thread::sleep(D); }}\n\n#[cfg(test)]\nmod tests {{\n    #[test]\n    fn t() {{\n        \
             std::thread::sleep(D);\n        clock.sleep(D);\n    }}\n}}\n",
            super::super::mem::GOOD_CRATE_DOC
        ),
    );
    tree.set(
        "crates/demo/tests/it/wait.rs",
        "use tokio::time::sleep;\n\n#[tokio::test]\nasync fn t() {\n    sleep(D).await;\n}\n",
    );
    tree.set(
        "crates/demo/tests/it/paused.rs",
        "#[tokio::test(start_paused = true)]\nasync fn t() {\n    tokio::time::sleep(D).await;\n}\n",
    );
    let found = found(&tree, Check::Tests);
    let lines: Vec<&str> = found.iter().map(|f| f.split(' ').next().unwrap_or_default()).collect();
    let doc_lines = super::super::mem::GOOD_CRATE_DOC.lines().count();
    assert_eq!(
        lines,
        [
            format!("crates/demo/src/lib.rs:{}", doc_lines + 8).as_str(),
            "crates/demo/tests/it/wait.rs:5"
        ],
        "the test module's thread sleep and the unpaused tokio sleep, not the product code, the \
         manual clock or paused time: {found:?}"
    );
}

#[test]
fn a_long_module_needs_a_reason() {
    let mut tree = MemTree::clean();
    tree.set("crates/demo/src/big.rs", &"// a line\n".repeat(801));
    let found_long = found(&tree, Check::Tests);
    assert_eq!(
        found_long,
        ["crates/demo/src/big.rs:801 the module has 801 lines; over 800 needs a reason"]
    );
    tree.set(
        "xtask/tidy/allow.toml",
        "[[module]]\npath = \"crates/demo/src/big.rs\"\nreason = \"one table\"\n",
    );
    assert!(found(&tree, Check::Tests).is_empty(), "listed with a reason");
}
