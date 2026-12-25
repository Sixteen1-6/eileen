//! What `eileen_core::shell` does not read, and why: a shell can make something else of it. The
//! shells themselves say so, as in the comparison (`super`), and nothing here holds the name of a
//! program.

use std::collections::BTreeSet;
use std::fs;

use eileen_core::shell::bash;

use super::{folder, output, set_up, shells};

/// The commands of a shell's own that are read, `cd` aside, which is there to move it.
const READ: &[&str] = &["echo", "false", "printf", "pwd", "test", "true"];

/// What could make one of them do more than its words say, before a word and after it.
const BEFORE: &str = "|-e|-f|-n|-z|-P|-t|-v|-v V|1 -eq|%s|%b|%d|x%-3ln|'%*s'|'%s %d' x|'\\u0025d'";
const AFTER: &str = "| y|-eq 0";

/// The words: a place in a list whose number is worked out by running `ran`, a sum that sets `V`,
/// one inside such a place, and the name of `V`.
const WORDS: &str = "'LIST[$(ran)]'|'V=1'|'LIST[V=1]'|V";

/// Whatever a shell says is a command of its own is unclear with any words, but for `cd` and `READ`.
/// All that could make one of those do more is tried, in the shell's own set-up and a user's: in no
/// line that is read does it run what a word holds, set a variable or move the shell.
async fn own_commands(name: &str) {
    const TRY: &str = "
ran() { printf '%s\\n' \"$line\" >&7; echo 0; }
start=$PWD
exec 7>&1 1>/dev/null 2>/dev/null 8<\"$1\" </dev/null
ELSEWHERE=$PWD
eval \"$2\"
while IFS= read -r line <&8; do
  (V=old; eval \"$line\"; [ \"$PWD $V\" = \"$start old\" ] || printf '%s\\n' \"$line\" >&7)
done";
    let root = folder(&format!("own-commands-{name}"));
    fs::write(root.join("try.sh"), TRY).unwrap();
    let (ask, list) = if name == "zsh" {
        ("zmodload zsh/parameter; print -rl -- ${(k)builtins}", "path")
    } else {
        ("compgen -b", "PIPESTATUS")
    };
    let ways = BEFORE.split('|').flat_map(|before| {
        let words = WORDS.split('|').map(move |word| format!("{before} {word}"));
        words.flat_map(|words| AFTER.split('|').map(move |after| format!("{words} {after}")))
    });
    let ways: Vec<_> = ways.map(|way| way.replace("LIST", list)).collect();
    for shell in shells(name, &root).await {
        let commands = output(&shell, &["-c", ask], &root).await;
        let is_read = |name: &&str| {
            let plain = ["", "x", "./x", "-f x"].map(str::to_owned);
            plain.iter().chain(&ways).any(|way| bash(&format!("{name} {way}")).is_ok())
        };
        let read: BTreeSet<_> = commands.lines().filter(is_read).collect();
        let expected = READ.iter().copied().chain(["cd"]).collect();
        assert_eq!(read, expected, "the commands of {}'s own that are read", shell.version);

        let lines =
            READ.iter().flat_map(|name| ways.iter().map(move |way| format!("{name} {way}\n")));
        fs::write(root.join("lines"), lines.collect::<String>()).unwrap();
        for users in [false, true] {
            let did = output(&shell, &["try.sh", "lines", &set_up(name, users)], &root).await;
            let read: BTreeSet<_> = did.lines().filter(|line| bash(line).is_ok()).collect();
            assert!(read.is_empty(), "{} does more in {read:#?}", shell.version);
            assert!(did.contains("printf x%-3ln V"), "{} tried nothing: {did}", shell.version);
        }
    }
    fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn no_command_of_bashs_own_does_more_than_its_words_say() {
    own_commands("bash").await;
}

#[tokio::test]
async fn no_command_of_zshs_own_does_more_than_its_words_say() {
    own_commands("zsh").await;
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
    ("zsh", "setopt cshjunkiequotes", "p 'a\\\nb'", " a"),
    ("bash", "", "jobs -x cd ./else && p a", "/else a"),
    // Behind the line it puts words that differ from one bash to the next.
    ("bash", "", "compgen -C 'p x;:' y", " x"),
    ("zsh", "", "zstyle -e ':a' b 'cd ./else' && zstyle -a ':a' b c; p a", "/else a"),
    ("zsh", "", "getopts a 'path[$(p x)]' -a", " x"),
    ("", "", "read 'a[$(p x)]'", " x"),
    ("zsh", "", "printf %d 'path[$(p x)]'", " x"),
    ("zsh", "", "printf %d 'HOME=1'; p ~", " 1"),
    ("zsh", "", "printf '\\u0025d' 'HOME=1'; p ~", " 1"),
    ("zsh", "", "test -t 'HOME=1'; p ~", " 1"),
    ("", "", "printf x%n HOME; p ~", " 1"),
    ("", "", "printf -v HOME x; p ~", " x"),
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
