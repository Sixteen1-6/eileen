//! What `eileen_core::shell` does not read, and why: a shell can make something else of it. The
//! shells themselves say so, as in the comparison (`super`), and nothing here holds the name of a
//! program.

use std::collections::BTreeSet;
use std::fs;

use eileen_core::shell::bash;

use super::{folder, output, set_up, shells};

/// How a word could stand for one of a shell's own commands, for `ITEM` a place in a list whose
/// number is worked out by running `ran`, and for `x` a folder.
const SHAPES: &str = "ITEM|ITEM EXIT|ITEM -eq 0|%d ITEM|-v ITEM|-v ITEM y|-g ITEM|-A ITEM|\
     -a ITEM y|-p ITEM|-t ITEM|-C ITEM|zsh -c ITEM|x|cd x|'cd x'|'cd x' DEBUG; :|zsh -c 'cd x'|\
     -c 1 -C 'cd x #' y|./script";

/// Tries all the commands of its own that the shell `name` says it has, in a user's set-up or in
/// its own: in no line that is read does one run what a word of it holds, or move the shell.
async fn own_commands(name: &str, users: bool) {
    const TRY: &str = "
ran() { printf '%s\\n' \"$line\" >&7; echo 0; }
start=$PWD
exec 7>&1 1>/dev/null 2>/dev/null 8<\"$1\" </dev/null
ELSEWHERE=$PWD
eval \"$2\"
while IFS= read -r line <&8; do
  (eval \"$line\"; [ \"$PWD\" = \"$start\" ] || printf '%s\\n' \"$line\" >&7) <three-lines
done";
    let root = folder(&format!("own-commands-{name}-{users}"));
    fs::create_dir_all(root.join("x")).unwrap();
    fs::write(root.join("script"), "cd x").unwrap();
    fs::write(root.join("three-lines"), "1\n2\n3\n").unwrap();
    fs::write(root.join("try.sh"), TRY).unwrap();
    let (ask, item) = if name == "zsh" {
        ("zmodload zsh/parameter; print -rl -- ${(k)builtins}", "'path[$(ran)]'")
    } else {
        ("compgen -b", "'PIPESTATUS[$(ran)]'")
    };
    for shell in shells(name, &root).await {
        let commands = output(&shell, &["-c", ask], &root).await;
        // Two that stop a process, and the one that is there to move the shell.
        let commands = commands.lines().filter(|name| !["kill", "suspend", "cd"].contains(name));
        let lines = commands.flat_map(|name| {
            let shapes = SHAPES.split('|');
            shapes.map(move |shape| format!("{name} {}\n", shape.replace("ITEM", item)))
        });
        fs::write(root.join("lines"), lines.collect::<String>()).unwrap();
        let did = output(&shell, &["try.sh", "lines", &set_up(name, users)], &root).await;
        let read: BTreeSet<_> = did.lines().filter(|line| bash(line).is_ok()).collect();
        assert!(read.is_empty(), "{} does more in {read:#?}", shell.version);
        assert!(did.contains("eval cd x\n"), "{} tried nothing: {did}", shell.version);
    }
    fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn no_command_of_bashs_own_does_more_than_its_words_say() {
    own_commands("bash", false).await;
    own_commands("bash", true).await;
}

#[tokio::test]
async fn no_command_of_zshs_own_does_more_than_its_words_say() {
    own_commands("zsh", false).await;
}

#[tokio::test]
async fn no_command_of_zshs_own_does_so_in_a_users_set_up_either() {
    own_commands("zsh", true).await;
}

/// Why some lines are not read: what a shell can make of them, each a shell, what its user may have
/// set, the line, and the words that `p` then gets behind the folder it runs in.
const LEFT_OUT: &[(&str, &str, &str, &str)] = &[
    ("", "CDPATH=$PWD/else", "cd q && p", "/else/q"),
    ("bash", "shopt -s cdable_vars; q=$PWD/else/q", "cd q && p", "/else/q"),
    ("zsh", "setopt cdablevars; q=$PWD/else/q", "cd q && p", "/else/q"),
    ("bash", "set -k", "p a=1 b", " b"),
    ("bash", "HOME=/h", "p a=~", " a=/h"),
    ("zsh", "setopt rcquotes", "p 'a''b'", " a'b"),
    ("zsh", "alias -g ...=../..", "p ...", " ../.."),
    ("zsh", "", "printf %d 'path[$(p x)]'", " x"),
    ("", "", "read 'a[$(p x)]'", " x"),
    ("bash 3.2", "", "p \"$(cat <<'EOF'\nx) $(p y) (\nEOF\n)\"", " y"),
    #[cfg(target_os = "macos")]
    ("bash", "LC_ALL=zh_CN.GBK", "p \"\u{4e2d}\\$(p x)\"", " x"),
];

#[tokio::test]
async fn what_is_left_out_can_be_something_else() {
    let root = folder("left-out");
    fs::create_dir_all(root.join("else/q")).unwrap();
    for (of, set_up, line, expected) in LEFT_OUT {
        assert!(bash(line).is_err(), "{line:?} is read");
        for name in ["bash", "zsh"] {
            for shell in shells(name, &root).await {
                if !format!("{name} {}", shell.version).starts_with(of) {
                    continue;
                }
                let script = format!(
                    "p() {{ echo \"${{PWD#$root}} $*\" >&7; }}
root=$PWD
exec 7>&1 1>/dev/null 2>/dev/null </dev/null
{set_up}
eval \"$1\""
                );
                let did = output(&shell, &["-c", &script, "p", line], &root).await;
                let same = |did: &str| did.trim_end() == expected.trim_end();
                assert!(did.lines().any(same), "{name} {}: {line:?} is {did:?}", shell.version);
            }
        }
    }
    fs::remove_dir_all(root).unwrap();
}
