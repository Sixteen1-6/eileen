//! What a system compiles of code in the forms that `rustfmt` gives it when its names are longer.
//! CI holds all of this code to them.

use std::io;

use serde_json::{Value, json};

use super::{System, compiled, compiled_lines, holds};

const LINUX: System = System { family: "unix", os: "linux", arch: "x86_64" };
const MAC: System = System { family: "unix", os: "macos", arch: "aarch64" };
const WINDOWS: System = System { family: "windows", os: "windows", arch: "x86_64" };

/// Lines that Linux does not compile end with a mark that is not part of the code.
const MARK: &str = " // no";
const FORMS: &str = r#"
#[cfg(any(windows, target_os = "linux"))]
fn run_wide(root: &Root<'_>) -> (String, RunWide) {
    RunWide::read(root)
}

/// No lists on a system whose layout is not written yet.
#[cfg(not(any(windows, target_os = "linux")))] // no
fn run_wide(root: &Root<'_>) -> (String, RunWide) { // no
    (absolute(root), RunWide::default()) // no
} // no

#[cfg(all( // no
    test, // no
    not(any(windows, target_os = "linux", all(target_os = "macos", target_arch = "aarch64"))) // no
))] // no
/// With no sound at all.
#[expect( // no
    clippy::too_many_lines, // no
    reason = "one step after the other" // no
)] // no
pub(crate) fn everything_broken_up< // no
    A, // no
    B, // no
>( // no
    a: A, // no
) -> Result< // no
    [A; 2], // no
    B, // no
> // no
where // no
    A: Into<B>, // no

{ // no
    a.into() // no
} // no

#[cfg(windows)] // no
fn without_arguments() // no
-> Result<Something, SomethingElse> { // no
    a() // no
} // no

#[cfg(windows)] // no
use a::{ // no
    b, // no
    c, // no
}; // no
#[cfg(windows)] // no
const BRACKETS: &str = "([{"; // no
const BRACKET: char = '(';
// #[cfg(windows)]
const TEXT: &str = "
#[cfg(windows)]
";
#[cfg(windows)] // no
const TEXT: &str = " // no
a // no
"; // no

// More can come after a parameter in its line, so that one is kept.
fn parameters<
    A,
    #[cfg(windows)] // no
    #[expect(unused)] B: C, // no
>(
    #[cfg(windows)] a: A,
    #[cfg(unix)] b: B,
    c: C,
) {
    a();
}

#[cfg(windows)] // no
fn end_of_the_line<A>( // no
    a: A, // no
) where // no
    A: B, // no
{ // no
    a(); // no
} // no

fn statements() -> A {
    #[cfg(windows)] // no
    let a = if b { // no
        1 // no
    } else { // no
        2 // no
    }; // no
    #[cfg(windows)] // no
    let Some(a) = b // no
        .c() // no
    else { // no
        return; // no
    }; // no
    #[cfg(windows)] // no
    { // no
        a + 1; // no
    } // no
    {
        b + 1;
    }
    #[cfg(windows)] // no
    a(); // no
    {
        b + 1;
    }
    #[cfg(target_os = "macos")] // no
    if a // no
        && b // no
    { // no
        c(); // no
    } // no
    elsewhere();
    #[cfg(windows)] // no
    A { // no
        b, // no
    } // no
    .c(); // no
    #[cfg(windows)] // no
    #[cfg(feature = "fake")] // no
    a(); // no
    A {
        #[cfg(windows)] // no
        b: c + 1, // no
        ..Default::default()
    }
}

fn arms() {
    match a {
        #[cfg(windows)] // no
        A { b, .. } // no
        | C { b, .. } // no
            if b > 1 => // no
        { // no
            b + 1 // no
        } // no
        #[cfg(windows)] // no
        "d" => e( // no
            f, // no
        ), // no
        "g" => h,
        #[cfg(windows)] // no
        1 => { // no
            h // no
        } // no
        ..0 => i,
        #[cfg(windows)] // no
        2 | 3 => i || j, // no
        -1 => j,
        #[cfg(windows)] // no
        _ => k, // no
    }
}

fn arguments() {
    a(
        #[cfg(windows)] // no
        b, // why // no
        |c| c + 1,
        #[cfg(windows)] // no
        d(|| 1), // no
        {
            e + 1
        },
        #[cfg(windows)] // no
        &|c| c + 1, // no
        /* named: */ d,
        #[cfg(windows)] // no
        [|| 1, || 2], // no
        |/* named: */ d| d + 1,
        #[cfg(windows)] // no
        f(|| { // no
            fn g<A>(a: A) // no
            where // no
                A: B, // no
            { // no
                a.b(); // no
            } // no
        }), // no
        h,
    );
}

fn parameters_of_closures() -> impl Fn(A) -> A {
    a(
        |b: B,
         #[cfg(windows)] c: C| {
            b + 1
        },
        |b: B,
         #[cfg(windows)] // no
         #[expect(unused)] // no
         c: C, // no
         #[cfg(windows)] // no
         #[expect(unused)] // no
         (D(d) | E(d)): &[D]| {
            b + 1
        },
        |b: B,
         #[cfg(windows)] // no
         #[expect(unused)] // no
         c: C /* the last */| {
            b + 1
        },
    );
    #[cfg(windows)] // no
    use a::B as _; // no
    |a| a + 1
}

// As somebody laid it out.
const TABLE: [A; 4] = [
    A,     B,
    #[cfg(windows)] A, B(1 + 2),
];

fn last() -> A {
    a();
    #[cfg(windows)] // no
    b() // no
}

mod inner {
    #![cfg(windows)] // no

    #[cfg(target_os = "macos")] // no
    fn a() {} // no

    #[cfg(unix)] // no
    fn b() {} // no
}

#[cfg(any(test, feature = "fake"))]
mod fake {}
"#;

#[test]
fn what_stands_under_a_condition_that_is_false_is_not_compiled() {
    let compiled = compiled_lines(&LINUX, &FORMS.replace(MARK, ""));
    for (at, line) in (1..).zip(FORMS.lines()) {
        let code = !line.trim().is_empty() && !line.trim_start().starts_with("//");
        // What looks like an attribute there is part of a text.
        if line != "#[cfg(windows)]" {
            assert_eq!(compiled.contains(&at), code && !line.ends_with(MARK), "line {at}: {line}");
        }
    }
}

#[test]
fn a_file_can_be_for_one_system() {
    let code = "//! For Windows.\n\n#![cfg(windows)]\n\nfn a() {}\n\n/// B.\nfn b() {}\n";
    assert!(compiled_lines(&LINUX, code).is_empty());
    assert!(compiled_lines(&WINDOWS, code).into_iter().eq([3, 5, 8]));
}

#[test]
fn a_condition_is_false_only_if_no_build_here_meets_it() {
    for (condition, linux, mac, windows) in [
        ("windows", Some(false), Some(false), Some(true)),
        ("unix", Some(true), Some(true), Some(false)),
        ("target_os = \"macos\"", Some(false), Some(true), Some(false)),
        ("target_family = \"unix\"", Some(true), Some(true), Some(false)),
        ("target_arch = \"aarch64\"", Some(false), Some(true), Some(false)),
        ("not(windows)", Some(true), Some(true), Some(false)),
        ("any(windows, target_os = \"macos\")", Some(false), Some(true), Some(true)),
        ("all(unix, not(target_os = \"linux\"))", Some(false), Some(true), Some(false)),
        (
            "all(\n    unix,\n    not(\n        windows,\n    ),\n)",
            Some(true),
            Some(true),
            Some(false),
        ),
        ("any()", Some(false), Some(false), Some(false)),
        ("all()", Some(true), Some(true), Some(true)),
        // Some build may be a test, or have the feature.
        ("test", None, None, None),
        ("not(test)", None, None, None),
        ("feature = \"windows\"", None, None, None),
        ("all(windows, test)", Some(false), Some(false), None),
        ("all(test, unix)", None, None, Some(false)),
        ("any(feature = \"fake\", unix)", Some(true), Some(true), None),
        ("any(test, windows)", None, None, Some(true)),
        // Nothing that this knows.
        ("target_env = \"gnu\"", None, None, None),
        ("version(\"1.99\")", None, None, None),
        ("$windows", None, None, None),
        ("any(windows /* or */, windows)", None, None, None),
        ("", None, None, None),
    ] {
        for (system, expected) in [(LINUX, linux), (MAC, mac), (WINDOWS, windows)] {
            // It ends where its bracket is closed.
            let text = format!("{condition})]\nfn a() {{}}");
            assert_eq!(holds(&system, &text).0, expected, "{condition} on {}", system.os);
        }
    }
}

/// A change to a file from one line to another, as cargo-mutants lists it: its name says where it
/// begins, but not where it ends.
fn change(file: &str, from: u32, to: u32) -> Value {
    json!({
        "name": format!("{file}:{from}:5: replace a -> A::B with C"),
        "file": file,
        "span": {"start": {"line": from, "column": 5}, "end": {"line": to, "column": 9}},
    })
}

/// The first lines of the changes to files with this code that a system keeps.
fn kept(system: &System, code: &str, changes: &[Value]) -> Vec<String> {
    let list = Value::from(changes).to_string();
    let (names, all) = compiled(system, &list, |_| Ok(code.to_owned())).unwrap();
    assert_eq!(all, changes.len());
    names.iter().map(|name| name.split(":5: ").next().unwrap().to_owned()).collect()
}

#[test]
fn the_changes_to_what_is_compiled_are_kept_in_their_order() {
    let code = "#[cfg(windows)]\nfn a() {}\n#[cfg(unix)]\nfn a() {}\n#[cfg(test)]\nfn b() {}\n";
    let all = [("b.rs", 6), ("a.rs", 4), ("b.rs", 2), ("a.rs", 2)];
    let all = all.map(|(file, line)| change(file, line, line));
    assert_eq!(kept(&LINUX, code, &all), ["b.rs:6", "a.rs:4"]);
    assert_eq!(kept(&WINDOWS, code, &all), ["b.rs:6", "b.rs:2", "a.rs:2"]);
    assert_eq!(kept(&LINUX, code, &[]), [""; 0]);
}

/// The value of a function is changed by one for its whole body, which begins with the attribute of
/// its first statement.
#[test]
fn a_change_to_more_is_kept_if_any_of_that_is_compiled() {
    let code = "\
fn supported(name: &str) -> bool {
    #[cfg(windows)]
    if name.ends_with(\".exe\") {
        return true;
    }
    name.len() > 3
}

fn only_there() {
    #[cfg(windows)]
    a();

    // And then, since that is not all:
    #[cfg(windows)]
    b();
}

fn letter() -> char {
    #[cfg(windows)]
    a();
    'b'
}
";
    let bodies = [(2, 6), (10, 15), (19, 21)].map(|(from, to)| change("a.rs", from, to));
    assert_eq!(kept(&LINUX, code, &bodies), ["a.rs:2", "a.rs:19"]);
    assert_eq!(kept(&WINDOWS, code, &bodies), ["a.rs:2", "a.rs:10", "a.rs:19"]);
    let parts = [(3, 3), (3, 5), (6, 6)].map(|(from, to)| change("a.rs", from, to));
    assert_eq!(kept(&LINUX, code, &parts), ["a.rs:6"]);
}

#[test]
fn a_list_that_cannot_be_read_is_an_error() {
    let read = |file: &str| match file {
        "a.rs" => Ok(String::new()),
        _ => Err(io::Error::other("gone")),
    };
    let compiled = |list: &str| compiled(&LINUX, list, read);
    assert_eq!(compiled("\n"), Ok((Vec::new(), 0)), "what it prints if no code is new");
    let two = Value::from([change("a.rs", 1, 1), change("b.rs", 1, 1)]);
    assert_eq!(compiled(&two.to_string()).unwrap_err(), "b.rs: gone");
    let problem = compiled("a.rs:1:5: replace a with b").unwrap_err();
    assert!(problem.starts_with("this is not a list of changes: "), "{problem}");
    // Not even one that would not be kept.
    for part in ["name", "file", "span"] {
        let mut one = change("a.rs", 1, 1);
        one[part].take();
        let problem = compiled(&Value::from([one.clone()]).to_string()).unwrap_err();
        assert_eq!(problem, format!("no name, no file or no lines in the change {one}"));
    }
}
