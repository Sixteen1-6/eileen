//! What the reader makes of a line, case by case. That the shells make the same of it is
//! `crates/eileen-runtime/tests/it/shells.rs`'s to show.

use super::{
    Access, Joined, Line, MAX_BYTES, MAX_COMMANDS, MAX_FOLDERS, MAX_MARKS, MAX_WORDS, Unclear,
    Word, bash, bash_as_meant,
};

/// A word as the tests write it: `[text]`, with a `~` before it for one from the home folder.
fn word(word: &Word) -> String {
    format!("{}[{}]", if word.home { "~" } else { "" }, word.text)
}

/// A line as the tests write it.
fn show(line: &Line) -> String {
    let mut shown = String::new();
    for command in &line.commands {
        shown += match command.joined {
            Joined::First => "",
            Joined::And => " && ",
            Joined::Or => " || ",
            Joined::Then => " ; ",
            Joined::Pipe => " | ",
        };
        for setting in &command.settings {
            shown = shown + "(" + setting + ")";
        }
        shown.extend(command.words().map(word));
        for (access, file) in &command.files {
            shown += if *access == Access::Read { " <" } else { " >" };
            shown += &word(file);
        }
    }
    shown
}

/// Expects each line to be read as the text beside it.
fn reads(cases: &[(&str, &str)]) {
    for (line, expected) in cases {
        let read = bash(line).unwrap_or_else(|why| panic!("{line:?} is unclear: {why:?}"));
        assert_eq!(show(&read), *expected, "{line:?}");
    }
}

/// Expects each line to be unclear for the reason beside it.
fn unclear(cases: &[(&str, Unclear)]) {
    for (line, expected) in cases {
        assert_eq!(bash(line).map(|read| show(&read)), Err(*expected), "{line:?}");
    }
}

#[test]
fn words_are_what_the_program_gets() {
    reads(&[
        ("ls", "[ls]"),
        ("  ls\t-la  src/x.rs ", "[ls][-la][src/x.rs]"),
        ("ls a_b.c:d,e@f%g+h-i=j K9", "[ls][a_b.c:d,e@f%g+h-i=j][K9]"),
        ("p 'a b' \"c d\" '' \"\"", "[p][a b][c d][][]"),
        ("p a'b c'd\"e f\"g", "[p][ab cde fg]"),
        ("p '$x `y` \\z \"' \"it's #1 (a) {b} *\"", "[p][$x `y` \\z \"][it's #1 (a) {b} *]"),
        ("p 'caf\u{e9}' \"\u{4f60}\"", "[p][caf\u{e9}][\u{4f60}]"),
        ("p 'two\nlines'", "[p][two\nlines]"),
        ("p \"a\\|b\\.\\!\" 'c\\'", "[p][a\\|b\\.\\!][c\\]"),
        ("p \"\\\"a\\\\ \\$b \\`c\\`\\\"\"", "[p][\"a\\ $b `c`\"]"),
        ("ls ~ ~/x ~/'a b'", "[ls]~[]~[/x]~[/a b]"),
        ("ls '~' \"~/x\"", "[ls][~][~/x]"),
        ("git show HEAD~1 HEAD^ a^2~3 HEAD~~", "[git][show][HEAD~1][HEAD^][a^2~3][HEAD~~]"),
        ("p --a=b --c= -d=e", "[p][--a=b][--c=][-d=e]"),
        ("~/bin/x", "~[/bin/x]"),
        ("ls . .. ./... a...b '...' \"....\"", "[ls][.][..][./...][a...b][...][....]"),
    ]);
}

#[test]
fn commands_are_joined_as_written() {
    reads(&[
        ("a && b || c ; d | e", "[a] && [b] || [c] ; [d] | [e]"),
        ("a&&b||c;d|e", "[a] && [b] || [c] ; [d] | [e]"),
        ("a\nb\n\n\t c\n", "[a] ; [b] ; [c]"),
        ("a;\nb;", "[a] ; [b]"),
        ("a &&\nb |\n\nc ||\n d", "[a] && [b] | [c] || [d]"),
    ]);
    for line in ["", "  \n", ";", "a &&", "a |", "&& a", "a ; ; b", "a\n;b", "a | && b", "a || "] {
        assert_eq!(bash(line), Err(Unclear::NoCommand), "{line:?}");
    }
}

#[test]
fn a_redirection_names_its_file() {
    reads(&[
        ("a > x", "[a] >[x]"),
        ("a >x 2>y", "[a] >[x] >[y]"),
        ("a >> x 1>>y 2>> z 1> w", "[a] >[x] >[y] >[z] >[w]"),
        ("a < x 0<y 0< z", "[a] <[x] <[y] <[z]"),
        ("a &> x", "[a] >[x]"),
        ("a 2>&1", "[a]"),
        ("a 1>&2 >&2 b", "[a][b]"),
        ("a > x 2>&1|b", "[a] >[x] | [b]"),
        ("a > 'x y' b", "[a][b] >[x y]"),
        ("a 2 >x", "[a][2] >[x]"),
        ("a > ~/x", "[a] >~[/x]"),
    ]);
    unclear(&[
        ("a>x", Unclear::Redirection),
        ("a b2>x", Unclear::Redirection),
        ("a 'b'>x", Unclear::Redirection),
        ("a &>x>y", Unclear::Redirection),
        ("a b&>x", Unclear::Redirection),
        ("a <1-2>x", Unclear::Redirection),
        ("a 3>x", Unclear::Redirection),
        ("a 12>x", Unclear::Redirection),
        ("a 1<x >y", Unclear::Redirection),
        ("a 2<x", Unclear::Redirection),
        ("a 0>x", Unclear::Redirection),
        ("a 0>>x", Unclear::Redirection),
        ("a 0>&1", Unclear::Redirection),
        ("a &>>x", Unclear::Redirection),
        ("a >|x", Unclear::Redirection),
        ("a <>x", Unclear::Redirection),
        ("a <&2", Unclear::Redirection),
        ("a >&x", Unclear::Redirection),
        ("a >&3", Unclear::Redirection),
        ("a 2>&1x", Unclear::Redirection),
        ("a 2>&1-", Unclear::Redirection),
        ("a >>&1", Unclear::Redirection),
        ("a >", Unclear::Redirection),
        ("a > ; b", Unclear::Redirection),
        ("a > > x", Unclear::Redirection),
        ("a > /dev/tcp/b/80", Unclear::Redirection),
        ("a < '/dev/udp/b/80'", Unclear::Redirection),
        ("a > <x", Unclear::Redirection),
        ("> x", Unclear::Redirection),
        ("> x a", Unclear::Redirection),
        ("a && >x", Unclear::Redirection),
        ("CI=1 > x a", Unclear::Redirection),
        ("a << x", Unclear::HereDocument),
        ("a <<< x", Unclear::HereDocument),
        ("a <(b)", Unclear::ProcessSubstitution),
        ("a >(b)", Unclear::ProcessSubstitution),
    ]);
}

#[test]
fn whatever_only_a_shell_can_work_out_is_unclear() {
    unclear(&[
        ("ls $HOME", Unclear::Dollar),
        ("ls \"$HOME\"", Unclear::Dollar),
        ("ls $(pwd)", Unclear::Dollar),
        ("ls `pwd`", Unclear::Backquote),
        ("ls \"`pwd`\"", Unclear::Backquote),
        ("(ls)", Unclear::Parenthesis),
        ("ls )", Unclear::Parenthesis),
        ("{ ls", Unclear::Brace),
        ("ls a{b,c}", Unclear::Brace),
        ("ls }", Unclear::Brace),
        ("ls *.rs", Unclear::Pattern),
        ("ls a?", Unclear::Pattern),
        ("ls [ab]", Unclear::Pattern),
        ("ls ]", Unclear::Pattern),
        ("[ -f x ]", Unclear::Pattern),
        ("! ls", Unclear::Exclamation),
        ("ls a!b", Unclear::Exclamation),
        ("ls # x", Unclear::Hash),
        ("ls a#b", Unclear::Hash),
        ("ls a\\ b", Unclear::Backslash),
        ("ls \\\nx", Unclear::Backslash),
        ("ls \"a\\\nb\"", Unclear::Backslash),
        ("ls \"a\\", Unclear::Unfinished),
        ("ls \"a\\\"", Unclear::Unfinished),
        ("ls \"\\\\$x\"", Unclear::Dollar),
        ("ls \"\u{4e2d}\\$x\"", Unclear::Backslash),
        ("ls \"a\u{e9}\\\\\"", Unclear::Backslash),
        ("ls &", Unclear::Background),
        ("ls & ls", Unclear::Background),
        ("ls |& ls", Unclear::PipeBoth),
        ("ls ;; ls", Unclear::CaseEnd),
        ("ls 'a", Unclear::Unfinished),
        ("ls \"a", Unclear::Unfinished),
        ("ls caf\u{e9}", Unclear::NotAscii),
        ("ls\u{a0}x", Unclear::NotAscii),
        ("ls a\rb", Unclear::Control),
        ("ls 'a\0b'", Unclear::Control),
        ("ls '\u{1b}[31m'", Unclear::Control),
        ("ls \"\u{85}\"", Unclear::Control),
    ]);
}

#[test]
fn whatever_the_shells_read_differently_is_unclear() {
    unclear(&[
        ("ls ~x", Unclear::Expansion),
        ("ls ~+", Unclear::Expansion),
        ("ls ~'x'", Unclear::Expansion),
        ("ls a=~/x", Unclear::Expansion),
        ("ls a:~/x", Unclear::Expansion),
        ("ls -~x", Unclear::Expansion),
        ("ls ^x", Unclear::Expansion),
        ("ls a-^x", Unclear::Expansion),
        ("ls 'a'^x", Unclear::Expansion),
        ("ls =ls", Unclear::Expansion),
        ("ls a==b", Unclear::Expansion),
        ("ls a:=b", Unclear::Expansion),
        ("ls ''=b", Unclear::Expansion),
        ("ls ...", Unclear::Expansion),
        ("ls > ....", Unclear::Expansion),
        ("... x", Unclear::Expansion),
        ("ls 'a\\\nb'", Unclear::Backslash),
        ("ls 'a''b'", Unclear::QuotedTwice),
        ("ls ''''", Unclear::QuotedTwice),
    ]);
}

#[test]
fn a_command_begins_with_a_name_that_no_shell_takes_for_more() {
    for (names, why) in
        [(super::read::KEYWORDS, Unclear::Keyword), (super::read::BUILTINS, Unclear::Builtin)]
    {
        for name in names.split(' ') {
            for line in [name.to_owned(), format!("ls && {name} x"), format!("'{name}' x")] {
                assert_eq!(bash(&line), Err(why), "{line:?}");
            }
            assert!(bash(&format!("ls {name}")).is_ok(), "{name} is a word like any other");
        }
    }
    for line in ["- ls", "%1", "+x", "@x", ",x", ": x", "'' x", "'-x'", "' ls'"] {
        assert_eq!(bash(line), Err(Unclear::Name), "{line:?}");
    }
    reads(&[
        ("./x", "[./x]"),
        ("/bin/ls", "[/bin/ls]"),
        ("_x", "[_x]"),
        ("7z x", "[7z][x]"),
        ("'my tool' x", "[my tool][x]"),
    ]);
}

#[test]
fn a_command_of_the_shells_own_gets_no_word_that_it_would_work_out() {
    for line in [
        "printf",
        "printf 'a\\n\\033[1m\\x25d'",
        "printf '%s\\n' a 'PATH=1' 'a[$(x)]'",
        "printf '%-10s|%5.2s|%b%c%q%%\\n' a",
        "test -f 'a[$(x)]'",
        "test -z ''",
        "test -d ~/x",
        "/usr/bin/printf %d 'a[$(x)]'",
        "/bin/test -t 'PATH=1'",
        "echo printf %n PATH",
    ] {
        assert!(bash(line).is_ok(), "{line:?}");
    }
    for line in [
        // These set a variable, `PATH` too, in every shell.
        "printf %n PATH",
        "printf 'a%-5ln' PATH",
        "printf -v PATH a",
        "printf -vPATH a",
        "printf -- %s a",
        // And these in zsh, which works a number out as a sum.
        "printf %d 'PATH=1'",
        "printf '%*s' 'PATH=1' a",
        "printf '%.2f' 'a[$(x)]'",
        "printf '%s%x' a 'PATH=1'",
        "printf '%%%d' 'PATH=1'",
        "printf '%1$d' 'PATH=1'",
        "printf '\\u0025d' 'PATH=1'",
        "printf '\\U00000025d' 'PATH=1'",
        // bash prints nothing for the first of these, and zsh does.
        "printf '%1$s' a",
        "printf '%(%Y)T' 1",
        "printf '%s %' a",
        "test -t 'PATH=1'",
        "test -v 'a[$(x)]'",
        "test 'a[$(x)]' -eq 0",
        "test -f a -o -t 1",
        "test -f",
        "test a",
        "test",
        // The rest move the shell or run their words in it, each in one of the shells.
        "jobs -x cd ./x && p a",
        "compgen -C x y",
        "zstyle -e ':a' b 'cd ./x' && zstyle -a ':a' b c; p a",
        "getopts a 'path[$(x)]' -a",
        "hash p=/x; p a",
    ] {
        assert_eq!(bash(line), Err(Unclear::Builtin), "{line:?}");
    }
}

#[test]
fn only_five_variables_may_be_set_and_only_to_a_plain_word() {
    reads(&[
        ("RUST_BACKTRACE=1 cargo test", "(RUST_BACKTRACE=1)[cargo][test]"),
        ("CI=1 NO_COLOR=1 a", "(CI=1)(NO_COLOR=1)[a]"),
        ("RUST_LOG=a::b=debug,c a", "(RUST_LOG=a::b=debug,c)[a]"),
        ("CARGO_TERM_COLOR=never a", "(CARGO_TERM_COLOR=never)[a]"),
        ("a 'b=1' b'='1 --b=1 1=b b.c=1 ./b=1", "[a][b=1][b=1][--b=1][1=b][b.c=1][./b=1]"),
    ]);
    for line in [
        "PATH=x a",
        "HOME=x a",
        "GIT_DIR=x git status",
        "GIT_REF_STORAGE_FORMAT=x git status",
        "GIT_OBJECT_STORAGE_FORMAT=x git status",
        "GIT_REFERENCE_BACKEND=x git status",
        "a && EDITOR=x b",
        "x=1",
        "x+=1 a",
        "1=x a",
        "CI=1",
        "CI= a",
        "CI=a/b a",
        "CI='1' a",
        "CI=\"1\" a",
        "'a=b' c",
        "./a=b",
        "ci=1 a",
    ] {
        assert_eq!(bash(line), Err(Unclear::Assignment), "{line:?}");
    }
    unclear(&[
        ("CI=$x a", Unclear::Dollar),
        ("CI=~/x a", Unclear::Expansion),
        ("'CI'=1 a", Unclear::Expansion),
    ]);
}

#[test]
fn a_commit_message_in_a_here_document_is_one_word() {
    let message = |text: &str| format!("git commit -m \"$(cat <<'EOF'\n{text}\nEOF\n)\"");
    let words = |text: &str| bash(&message(text)).map(|line| line.commands[0].args[2].text.clone());
    for (text, word) in [
        ("Fix it", "Fix it"),
        ("Fix it\n\nBecause: a & b | c; #7 <x> *", "Fix it\n\nBecause: a & b | c; #7 <x> *"),
        ("Fix it\n\n", "Fix it"),
        ("caf\u{e9}\n EOF\nEOFs", "caf\u{e9}\n EOF\nEOFs"),
    ] {
        assert_eq!(words(text).as_deref(), Ok(word), "{text:?}");
    }
    for twice in ["a\nEOF\nb", "EOF\nb", "a\nEOF"] {
        assert_eq!(words(twice), Err(Unclear::Dollar), "its end twice: {twice:?}");
    }
    for bad in ["(", ")", "'", "\"", "`", "$", "\\"] {
        assert_eq!(words(&format!("a {bad} b")), Err(Unclear::Dollar), "{bad:?} in the text");
    }
    for other in [
        "a \"$(cat <<EOF\nx\nEOF\n)\"",
        "a \"$(cat <<-'EOF'\nx\nEOF\n)\"",
        "a \"$(cat <<'EOF' >y\nx\nEOF\n)\"",
        "a \"$(cat x <<'EOF'\nx\nEOF\n)\"",
        "a \"$(cat <<'END'\nx\nEND\n)\"",
        "a \"$(cat <<'EOF'\nx\nEOF\n); b\"",
        "a \"$(cat <<'EOF'\nx\nEOF )\"",
        "a \"x$(cat <<'EOF'\nx\nEOF\n)\"",
        "a $(cat <<'EOF'\nx\nEOF\n)",
    ] {
        assert_eq!(bash(other), Err(Unclear::Dollar), "{other:?}");
    }
    reads(&[("a \"$(cat <<'EOF'\nx\nEOF\n)\" -q | b", "[a][x][-q] | [b]")]);
}

/// The folders of each command of `line`, each as the `cd` words that lead to it.
fn folders(line: &str) -> Vec<Vec<String>> {
    let read = bash(line).unwrap_or_else(|why| panic!("{line:?} is unclear: {why:?}"));
    let chain = |folder: &Vec<Word>| folder.iter().map(word).collect::<String>();
    read.commands.iter().map(|command| command.folders.iter().map(chain).collect()).collect()
}

#[test]
fn a_command_runs_where_every_cd_before_it_may_have_led() {
    for (line, expected) in [
        ("a && b", vec![vec![""], vec![""]]),
        ("cd ./x && a", vec![vec![""], vec!["[./x]"]]),
        ("cd ./x && cd .. && a", vec![vec![""], vec!["[./x]"], vec!["[./x][..]"]]),
        ("cd ./x && a | b", vec![vec![""], vec!["[./x]"], vec!["[./x]"]]),
        ("cd ./x; a", vec![vec![""], vec!["[./x]", ""]]),
        ("cd ./x\na && b", vec![vec![""], vec!["[./x]", ""], vec!["[./x]", ""]]),
        ("cd ./x || a", vec![vec![""], vec![""]]),
        ("cd ./x || a && b", vec![vec![""], vec![""], vec!["[./x]", ""]]),
        ("cd ./x && a || b", vec![vec![""], vec!["[./x]"], vec!["", "[./x]"]]),
        ("a || cd ./x && b", vec![vec![""], vec![""], vec!["", "[./x]"]]),
        ("a && cd ./x; b", vec![vec![""], vec![""], vec!["[./x]", ""]]),
        ("cd ./x && cd /y && a", vec![vec![""], vec!["[./x]"], vec!["[/y]"]]),
        ("cd ./x && cd ~/y && a", vec![vec![""], vec!["[./x]"], vec!["~[/y]"]]),
        ("cd /y; cd /z; a", vec![vec![""], vec!["[/y]", ""], vec!["[/z]", "[/y]", ""]]),
        ("cd ~ >x 2>&1 && a", vec![vec![""], vec!["~[]"]]),
        ("a cd x && b", vec![vec![""], vec![""]]),
    ] {
        assert_eq!(folders(line), expected, "{line:?}");
    }
    for line in [
        "cd",
        "cd -",
        "cd -P x",
        "cd -- x",
        "cd +1",
        "cd ''",
        "cd a b",
        "cd x | a",
        "a | cd x",
        "'cd' x | a",
    ] {
        assert_eq!(bash(line), Err(Unclear::Folder), "{line:?}");
    }
}

#[test]
fn a_word_that_may_set_a_variable_is_read_only_as_it_is_meant() {
    for (bare, meant) in [
        ("CI=1", "CI=1"),
        ("_b9=", "_b9="),
        ("b+=c", "b+=c"),
        ("b='c d'", "b=c d"),
        ("b=\"c d\"/e", "b=c d/e"),
    ] {
        let line = format!("a {bare} x");
        assert_eq!(bash(&line), Err(Unclear::BareAssignment), "{line:?}");
        // In quotes it is a word like any other.
        let quoted = bash(&format!("a '{meant}' x")).unwrap();
        assert_eq!(bash_as_meant(&line), Ok((quoted, vec![Unclear::BareAssignment])), "{line:?}");
    }
    let both = bash_as_meant("cd src && make V=1").unwrap().1;
    assert_eq!(both, [Unclear::BareAssignment, Unclear::BareFolder]);
    // Before a command it is not what anybody writes in quotes.
    assert_eq!(bash_as_meant("V=1 make"), Err(Unclear::Assignment));
}

#[test]
fn a_bare_name_after_cd_is_read_only_as_it_is_meant() {
    for (bare, meant) in [
        ("src", "[./src]"),
        ("src/x", "[./src/x]"),
        (".src", "[./.src]"),
        ("..src/x", "[./..src/x]"),
        ("HOME", "[./HOME]"),
        ("'a b'", "[./a b]"),
        ("'~/x'", "[./~/x]"),
        ("C:", "[./C:]"),
        ("CC:/x", "[./CC:/x]"),
    ] {
        let line = format!("cd /y && cd {bare} && a");
        assert_eq!(bash(&line), Err(Unclear::BareFolder), "{line:?}");
        let (read, doubts) = bash_as_meant(&line).unwrap();
        assert_eq!(doubts, [Unclear::BareFolder], "{line:?}");
        let folder: String = read.commands[2].folders[0].iter().map(word).collect();
        assert_eq!(folder, format!("[/y]{meant}"), "{line:?}");
    }
    for certain in [
        ".", "..", "./x", "../x", "'./a b'", "/", "/x", "~", "~/x", "C:/x", "'C:\\x'", "./-",
        ".//x",
    ] {
        let line = format!("cd {certain}");
        assert_eq!(bash_as_meant(&line), bash(&line).map(|read| (read, Vec::new())), "{line:?}");
        assert!(bash(&line).is_ok(), "{line:?}");
    }
}

/// The marks of `line`: how each path is used, the path, and `in` its folder when that is not
/// the one the line starts in.
fn marks(line: &str) -> Vec<String> {
    let read = bash(line).unwrap_or_else(|why| panic!("{line:?} is unclear: {why:?}"));
    let shown = |mark: &super::Mark| {
        let how = match mark.access {
            Access::Read => "read",
            Access::Write => "write",
            Access::Either => "either",
        };
        let folder: String = mark.folder.iter().map(word).collect();
        let folder = if folder.is_empty() { folder } else { format!(" in {folder}") };
        format!("{} {how} {}{folder}", mark.command, word(&mark.path))
    };
    read.marks().iter().map(shown).collect()
}

#[test]
fn every_path_a_line_names_is_marked() {
    for (line, expected) in [
        ("x", vec!["0 either [.]"]),
        ("x a -v", vec!["0 either [.]", "0 either [a]", "0 either [-v]"]),
        ("./x", vec!["0 either [.]", "0 read [./x]"]),
        ("~/x", vec!["0 either [.]", "0 read ~[/x]"]),
        (
            "x > a 2>> b < c &> d 2>&1",
            vec!["0 either [.]", "0 write [a]", "0 write [b]", "0 read [c]", "0 write [d]"],
        ),
        ("x /dev/null > /dev/null 2>/dev/null", vec!["0 either [.]"]),
        (&format!("x{} a", " /dev/null".repeat(MAX_MARKS)), vec!["0 either [.]", "0 either [a]"]),
        (
            "cd ./s && x a",
            vec!["0 read [.]", "0 read [./s]", "1 either [.] in [./s]", "1 either [a] in [./s]"],
        ),
        (
            "cd ./s; x a",
            vec![
                "0 read [.]",
                "0 read [./s]",
                "1 either [.] in [./s]",
                "1 either [a] in [./s]",
                "1 either [.]",
                "1 either [a]",
            ],
        ),
    ] {
        assert_eq!(marks(line), expected, "{line:?}");
    }
    let names: Vec<_> =
        bash("a b; c d").unwrap().marks().into_iter().map(|mark| mark.name).collect();
    assert_eq!(names, ["command#0", "command#1", "command#2", "command#3"]);
}

#[test]
fn the_words_of_a_known_command_that_name_its_files_are_marked() {
    for (line, expected) in [
        ("cat a - ~/b", "0 read [.], 0 read [a], 0 read ~[/b]"),
        ("cat < a > b", "0 read [.], 0 read [a], 0 write [b]"),
        ("/bin/cat a", "0 either [.], 0 either [a], 0 read [/bin/cat]"),
        ("echo a ~ /b", "0 read [.]"),
        ("head -n 5 -c3 a", "0 read [.], 0 read [a]"),
        // Not every tool reads an option after a file as one.
        ("head a -n 5", "0 read [.], 0 read [a], 0 read [-n], 0 read [5]"),
        ("cat -- -n", "0 read [.], 0 read [-n]"),
        ("grep a b c", "0 read [.], 0 read [b], 0 read [c]"),
        ("grep -ie a b", "0 read [.], 0 read [b]"),
        ("grep --regexp=a b", "0 read [.], 0 read [b]"),
        ("rg --files a", "0 read [.], 0 read [a]"),
        ("sed -n 5p a", "0 read [.], 0 read [a]"),
        ("find a b -name c", "0 read [.], 0 read [a], 0 read [b]"),
        ("mkdir -p a", "0 write [.], 0 write [a]"),
        // Git keeps to its repository, but for a path that leaves it, and `git diff` may compare
        // two files that need none.
        ("git log a ../b", "0 read [.], 0 read [../b]"),
        ("git diff a", "0 read [.]"),
        ("git diff -- ../b", "0 read [.], 0 read [../b]"),
        ("git diff a b", "0 read [.], 0 read [a], 0 read [b]"),
        ("git diff a -- ':!b'", "0 read [.], 0 read [a], 0 read [--], 0 read [:!b]"),
        ("git add a /b ~/c", "0 write [.], 0 either [/b], 0 either ~[/c]"),
        (
            "cd ./s && git -C t log ../b > c",
            "0 read [.], 0 read [./s], 1 read [.] in [./s][t], 1 read [../b] in [./s][t], 1 write [c] in [./s]",
        ),
        // Any part of a word for the project's own program may be a file.
        (
            "pytest a.py::b",
            "0 write [.], 0 either [a.py], 0 either [a.py], 0 either [:b], 0 either [b]",
        ),
        (
            "pytest a::../b",
            "0 write [.], 0 either [a::../b], 0 either [a], 0 either [:../b], 0 either [../b]",
        ),
        ("pytest -- --a/../b", "0 write [.], 0 either [--a/../b]"),
        (
            "go test ./... -run a",
            "0 write [.], 0 either [./], 0 either [-run], 0 either [un], 0 either [n], 0 either [a]",
        ),
        ("cargo test ::a", "0 write [.], 0 either [.], 0 either [:a], 0 either [a]"),
    ] {
        assert_eq!(marks(line).join(", "), expected, "{line:?}");
    }
}

#[test]
fn every_part_of_a_word_that_may_be_a_path_is_marked() {
    for (word, paths) in [
        ("a", "[a]"),
        ("~", "~[]"),
        ("'~/a'", "[~/a]"),
        ("''", ""),
        ("-", "[-]"),
        ("--notes", "[--notes]"),
        ("--d/../../out", "[--d/../../out]"),
        ("--out=../y", "[--out=../y][../y]"),
        ("--ini=dir=/x", "[--ini=dir=/x][dir=/x][/x]"),
        ("--out:/x", "[--out:/x][--out][/x]"),
        ("a:b:c", "[a:b:c][a][b:c][b][c]"),
        ("~/.keys:/x:ro", "~[/.keys:/x:ro]~[/.keys][/x:ro][/x][ro]"),
        ("a,b", "[a,b][a][b]"),
        (
            "--mount=type=bind,source=/a/b:c,target=/d",
            "[--mount=type=bind,source=/a/b:c,target=/d][--mount=type=bind,source=/a/b]\
             [--mount=type=bind][type=bind,source=/a/b:c,target=/d][type=bind,source=/a/b]\
             [type=bind][bind,source=/a/b:c,target=/d][bind,source=/a/b][bind]\
             [source=/a/b:c,target=/d][source=/a/b][source=/a/b:c][/a/b:c,target=/d][/a/b][/a/b:c]\
             [c,target=/d][c][target=/d][/d]",
        ),
        ("--volume=C:/a,D:/b", "[--volume=C:/a,D:/b][--volume=C:/a][C:/a,D:/b][C:/a][D:/b]"),
        ("-C..", "[-C..][..]"),
        ("-nf/out/x", "[-nf/out/x][f/out/x][/out/x]"),
        ("-flink", "[-flink][link][ink][nk][k]"),
        ("-f=x", "[-f=x][=x][x]"),
        ("'-f\\y'", "[-f\\y][\\y]"),
        ("-Wno-error", "[-Wno-error][no-error][o-error][-error]"),
        ("@/y", "[@/y][/y]"),
        ("--d=@/y", "[--d=@/y][@/y][/y]"),
        ("https://a.b/c", "[https://a.b/c]"),
        ("--url=https://a.b/c", "[--url=https://a.b/c][https://a.b/c]"),
        ("file:///x", "[file:///x][file][///x]"),
        ("--out://x", "[--out://x][--out][//x]"),
        ("C:/x", "[C:/x]"),
        ("ab:/x", "[ab:/x][ab][/x]"),
        ("--out='C:\\x'", "[--out=C:\\x][C:\\x]"),
        ("-C:/x", "[-C:/x][-C][:/x][/x]"),
    ] {
        let read = bash(&format!("p {word}")).unwrap();
        let named: String = read.marks()[1..].iter().map(|mark| self::word(&mark.path)).collect();
        assert_eq!(named, paths, "{word:?}");
    }
}

#[test]
fn a_git_command_looks_for_its_repository_where_it_works() {
    let folders = |line: &str| {
        let shown = |git: &super::GitFolder| {
            let folder: String = git.folder.iter().map(word).collect();
            format!("{}.{} {folder}", git.command, git.number)
        };
        bash(line).unwrap().git_folders().iter().map(shown).collect::<Vec<_>>()
    };
    assert_eq!(folders("git log"), ["0.0 "]);
    assert_eq!(folders("ls | /usr/bin/GIT.exe log"), ["1.0 "]);
    assert_eq!(folders("cd ./a && git -C b --no-pager -C ~/c -C d log"), ["1.0 ~[/c][d]"]);
    assert_eq!(folders("cd ./a; git -C b log"), ["1.0 [./a][b]", "1.1 [b]"]);
    // What comes after an option that sets the repository says nothing.
    assert_eq!(folders("git --git-dir=x -C a log; git log -C a"), ["0.0 ", "1.0 "]);
    assert_eq!(folders("ls; echo git"), [""; 0]);
}

#[test]
fn a_line_past_a_limit_is_unclear() {
    let limits = [
        (
            format!("a '{}'", "x".repeat(MAX_BYTES - 4)),
            format!("a '{}'", "x".repeat(MAX_BYTES - 3)),
        ),
        (vec!["a"; MAX_COMMANDS].join(";"), vec!["a"; MAX_COMMANDS + 1].join(";")),
        (
            format!("a{}", " /dev/null".repeat(MAX_WORDS - 1)),
            format!("a{}", " /dev/null".repeat(MAX_WORDS)),
        ),
        (format!("a{}", " b".repeat(MAX_MARKS - 1)), format!("a{}", " b".repeat(MAX_MARKS))),
        (format!("a -{}", "b".repeat(MAX_MARKS - 1)), format!("a -{}", "b".repeat(MAX_MARKS))),
        (cds(MAX_FOLDERS - 1), cds(MAX_FOLDERS)),
        // Each of the eight folders that the last command may run in counts, beside the `cd`s' 56.
        (
            format!("{}{}", cds(MAX_FOLDERS - 1), " b".repeat(24)),
            format!("{}{}", cds(MAX_FOLDERS - 1), " b".repeat(25)),
        ),
    ];
    for (most, more) in limits {
        assert!(bash(&most).is_ok(), "{most:.40}");
        assert_eq!(bash(&more), Err(Unclear::TooMuch), "{more:.40}");
    }
}

/// `count` folders one after the other, each of which may have failed.
fn cds(count: usize) -> String {
    let folders: Vec<_> = (0..count).map(|n| format!("cd /{n}")).collect();
    folders.join("; ") + "; a"
}

/// A line of the greatest length can name thousands of paths, each nearly as long as itself.
#[test]
fn no_more_paths_are_written_down_than_are_too_many() {
    let mut line = bash("a b").unwrap();
    for piece in [":", "=b", "@b:"] {
        let text = piece.repeat((MAX_BYTES - 4) / piece.len());
        assert_eq!(bash(&format!("a '{text}'")), Err(Unclear::TooMuch), "{piece:?}");
        line.commands[0].args = vec![Word { text, home: false }; 3];
        assert_eq!(line.commands[0].uses().len(), MAX_MARKS + 1, "{piece:?}");
    }
}
