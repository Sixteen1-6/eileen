//! For which computers an npm package is made, and which one the user's Node.js runs on (BUILD.md
//! section 2.5, "Accepting an MCP server").
//!
//! A package with a program in it is often published once for each OS and processor. What needs it
//! then names all of them as optional, and npm installs those that are for this computer, going by
//! their `os`, `cpu` and `libc`. Eileen has to know which ones these are, since npm says nothing
//! when it could not get one of them (see [`super::lock`]).
//!
//! What counts is not the computer but the Node.js on it: on Windows for ARM one made for x64 runs
//! too, and needs the packages for x64. So Eileen asks Node.js itself.
//!
//! npm also passes over an optional package whose `engines` leave out the user's Node.js. Eileen
//! does not: many of these are programs of their own, which need no Node.js at all.

use std::slice;

use serde_json::Value;

/// The program that says which platform it runs on, given [`ASK`].
pub const NODE: &str = "node";
/// The arguments that make Node.js write that to stdout: its names for the OS and the processor
/// and, on Linux, for the C library that it runs with. Its report on itself tells that one, here
/// without the part that looks up other computers' names, which can take long.
pub const ASK: [&str; 2] = [
    "-p",
    "(p => [p.platform, p.arch, p.platform !== 'linux' ? '' : \
     (p.report.excludeNetwork = true, p.report.getReport()).header.glibcVersionRuntime \
     ? 'glibc' : 'musl'].join(' '))(process)",
];
/// The OS that has more than one C library in common use.
const LINUX: &str = "linux";
/// The longest name of an OS, a processor or a C library accepted.
const MAX_WORD: usize = 32;

/// What package names say for an OS, each with Node.js's word for it.
const OS_NAMES: [(&str, &str); 15] = [
    ("aix", "aix"),
    ("android", "android"),
    ("darwin", "darwin"),
    ("macos", "darwin"),
    ("osx", "darwin"),
    ("freebsd", "freebsd"),
    ("linux", "linux"),
    ("linuxmusl", "linux"),
    ("netbsd", "netbsd"),
    ("openbsd", "openbsd"),
    ("openharmony", "openharmony"),
    ("sunos", "sunos"),
    ("win32", "win32"),
    ("windows", "win32"),
    WASM,
];
/// The same for a processor.
const CPU_NAMES: [(&str, &str); 15] = [
    ("arm", "arm"),
    ("armv6", "arm"),
    ("armv7", "arm"),
    ("arm64", "arm64"),
    ("aarch64", "arm64"),
    ("ia32", "ia32"),
    ("loong64", "loong64"),
    ("mips64el", "mips64el"),
    ("ppc64", "ppc64"),
    ("ppc64le", "ppc64"),
    ("riscv64", "riscv64"),
    ("s390x", "s390x"),
    ("x64", "x64"),
    ("amd64", "x64"),
    WASM,
];
/// Neither an OS nor a processor, but what runs on any of them where nothing else does.
const WASM: (&str, &str) = ("wasm32", "wasm32");
/// The same for a C library.
const LIBC_NAMES: [(&str, &str); 6] = [
    ("glibc", "glibc"),
    ("gnu", "glibc"),
    ("gnueabihf", "glibc"),
    ("musl", "musl"),
    ("musleabihf", "musl"),
    ("linuxmusl", "musl"),
];

/// The platform that the user's Node.js runs on, in the words that npm packages use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Platform {
    os: String,
    cpu: String,
    /// On Linux alone.
    libc: Option<String>,
}

impl Platform {
    /// Reads what Node.js answered to [`ASK`], such as `win32 x64`, or `linux arm64 glibc` with
    /// the C library, there alone. `None` when it is anything else.
    #[must_use]
    pub fn read(answer: &str) -> Option<Self> {
        let plain = |word: &&str| {
            word.len() <= MAX_WORD && word.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        };
        let words: Option<Vec<&str>> =
            answer.split_ascii_whitespace().map(|word| Some(word).filter(plain)).collect();
        let (os, cpu, libc) = match *words?.as_slice() {
            [os, cpu] if os != LINUX => (os, cpu, None),
            [LINUX, cpu, libc] => (LINUX, cpu, Some(libc.to_owned())),
            _ => return None,
        };
        Some(Self { os: os.to_owned(), cpu: cpu.to_owned(), libc })
    }

    /// Whether a package is made for this platform, by what its entry in a lockfile says. npm 10
    /// and older, and some of npm 11, leave a package's `libc` out of a lockfile, so with them one
    /// for the other C library is too.
    pub(super) fn suits(&self, entry: &Value) -> bool {
        let own = [("os", Some(&self.os)), ("cpu", Some(&self.cpu)), ("libc", self.libc.as_ref())];
        own.into_iter().all(|(field, own)| {
            entry.get(field).is_none_or(|rule| own.is_some_and(|own| allows(rule, own)))
        })
    }

    /// Whether a package is made for other platforms, by its name alone, as `@img/sharp-darwin-x64`
    /// is on Windows. Of one that npm did not find, there is nothing else to go by.
    ///
    /// The name has to say both the OS and the processor. One word can mean something else, as in
    /// `@azure/arm-resources` and `is-windows`.
    pub(super) fn is_named_elsewhere(&self, name: &str) -> bool {
        let name = name.rsplit('/').next().unwrap_or(name);
        let named = |names: &[(&str, &'static str)]| -> Vec<&'static str> {
            let known = |part| names.iter().find(|(word, _)| *word == part).map(|(_, own)| *own);
            name.split(['-', '_', '.']).filter_map(known).collect()
        };
        let (os, cpu, libc) = (named(&OS_NAMES), named(&CPU_NAMES), named(&LIBC_NAMES));
        let others = |named: &[&str], own: &str| !named.is_empty() && !named.contains(&own);
        !os.is_empty()
            && !cpu.is_empty()
            && (others(&os, &self.os)
                || others(&cpu, &self.cpu)
                || self.libc.as_ref().is_some_and(|own| others(&libc, own)))
    }
}

/// Whether a field allows this platform, as npm reads it: one word or a list of them, where a `!`
/// before a word forbids that one. A field that npm cannot read allows none.
fn allows(rule: &Value, own: &str) -> bool {
    let rule = rule.as_array().map_or_else(|| slice::from_ref(rule), Vec::as_slice);
    let Some(words) = rule.iter().map(Value::as_str).collect::<Option<Vec<_>>>() else {
        return false;
    };
    let (forbidden, allowed): (Vec<&str>, Vec<&str>) =
        words.iter().partition(|word| word.starts_with('!'));
    words == ["any"]
        || !forbidden.iter().any(|word| word.strip_prefix('!') == Some(own))
            && (allowed.is_empty() || allowed.contains(&own))
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::Platform;

    fn platform(answer: &str) -> Platform {
        Platform::read(answer).unwrap()
    }

    #[test]
    fn an_answer_is_two_words_or_on_linux_three() {
        for (answer, libc) in [
            ("win32 x64 \n", None),
            ("darwin arm64 \r\n", None),
            ("linux x64 glibc\n", Some("glibc")),
            ("linux arm64 musl", Some("musl")),
            ("some_os x64", None),
        ] {
            let read = platform(answer);
            assert_eq!(read.libc.as_deref(), libc);
            assert_eq!(
                format!("{} {}", read.os, read.cpu),
                answer.split(' ').take(2).collect::<Vec<_>>().join(" ")
            );
        }
        let long = "x".repeat(33);
        for answer in [
            "",
            "\n",
            "win32",
            "linux x64",
            "linux x64 glibc 2.39",
            "linux x64 glibc more",
            "win32 x64 glibc",
            "win32 x64!",
            "win32 \u{1b}[33mx64",
            &format!("win32 {long}"),
        ] {
            assert_eq!(Platform::read(answer), None, "{answer:?}");
        }
        assert!(Platform::read(&format!("win32 {}", "x".repeat(32))).is_some());
    }

    /// Each row was read by npm 12's own check too.
    #[test]
    fn a_package_is_for_the_platforms_that_npm_installs_it_on() {
        let on = |entry: &Value| {
            ["win32 x64", "darwin arm64", "linux x64 glibc", "linux x64 musl"]
                .map(|answer| platform(answer).suits(entry))
        };
        for (entry, expected) in [
            (json!({}), [true; 4]),
            (json!({ "os": ["win32"] }), [true, false, false, false]),
            (json!({ "os": "win32" }), [true, false, false, false]),
            (json!({ "os": ["darwin", "linux"] }), [false, true, true, true]),
            (json!({ "os": ["!win32"] }), [false, true, true, true]),
            (json!({ "os": ["!win32", "!darwin"] }), [false, false, true, true]),
            (json!({ "os": ["linux", "!linux"] }), [false; 4]),
            (json!({ "os": ["!win32", "darwin"] }), [false, true, false, false]),
            (json!({ "os": ["any"] }), [true; 4]),
            (json!({ "os": ["any", "win32"] }), [true, false, false, false]),
            (json!({ "os": [] }), [true; 4]),
            (json!({ "os": ["win32"], "cpu": ["arm64"] }), [false; 4]),
            (json!({ "cpu": ["x64"] }), [true, false, true, true]),
            (json!({ "os": ["linux"], "libc": ["glibc"] }), [false, false, true, false]),
            (json!({ "libc": ["!glibc"] }), [false, false, false, true]),
            (json!({ "os": 7 }), [false; 4]),
            (json!({ "cpu": ["x64", 7] }), [false; 4]),
            (json!({ "cpu": { "x64": true } }), [false; 4]),
        ] {
            assert_eq!(on(&entry), expected, "{entry}");
        }
    }

    #[test]
    fn a_name_can_say_that_a_package_is_for_other_platforms() {
        let elsewhere = |name: &str| {
            ["win32 x64", "darwin arm64", "linux x64 glibc", "linux x64 musl"]
                .map(|answer| platform(answer).is_named_elsewhere(name))
        };
        for (name, expected) in [
            ("@esbuild/win32-x64", [false, true, true, true]),
            ("@img/sharp-darwin-arm64", [true, false, true, true]),
            ("@img/sharp-linux-x64", [true, true, false, false]),
            ("@img/sharp-linuxmusl-x64", [true, true, true, false]),
            ("@rollup/rollup-linux-x64-gnu", [true, true, false, true]),
            ("@rollup/rollup-win32-x64-gnu", [false, true, true, true]),
            ("lightningcss-linux-arm-gnueabihf", [true; 4]),
            ("some.program_macos_aarch64", [true, false, true, true]),
            ("some-windows.amd64", [false, true, true, true]),
            ("@img/sharp-wasm32", [true; 4]),
            // It says two, and one is this one.
            ("linux-to-darwin-x64", [true, true, false, false]),
            // Nothing in the name says anything, or only a part of a word or the scope does.
            ("fsevents", [false; 4]),
            ("linuxify-win32x64", [false; 4]),
            ("@win32-x64/registry", [false; 4]),
            // One word alone can mean something else.
            ("@azure/arm-resources", [false; 4]),
            ("windows-iana", [false; 4]),
            ("gnu-linux", [false; 4]),
        ] {
            assert_eq!(elsewhere(name), expected, "{name}");
        }
    }
}
