//! `eileen_core::shell` against the shells themselves (BUILD.md section 2.12, "Shell commands"):
//! thousands of lines that it reads, run in every bash and zsh of this computer, which must make
//! of each exactly what it says: the same commands in the same order, word for word, in the folder
//! it names, writing the files it names and no others. It is one-sided: what it calls unclear is
//! asked, so the shells may read that as they like.
//!
//! The lines are every one of up to three characters from the alphabet below (as a command, and as
//! a word, bare and in either quotes), and random ones with redirections and `cd` among them, from
//! a fixed seed. Each shell runs them as the CLI does, through `eval` with nothing to read: once
//! with its own defaults, and once with the options that a user's own set-up could bring and that
//! change how a line is read. Left out are zsh's `extended_glob`, which the CLI turns off and which
//! would make a pattern of `HEAD^`, and options that only make a line fail (`no_clobber`,
//! `csh_junkie_quotes`).
//!
//! Nothing here can do harm. The environment holds a `PATH` that names an empty folder and nothing
//! else, so no program can start by its name, and every name a line can hold is made of `p`, `a`,
//! digits and punctuation, so none starts by its path either. A name stands for a function that
//! writes down its words and ends; the only builtin among them is `cd`. The lines run in folders
//! made for them, and a line that would touch a file outside its own is not run.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use eileen_core::shell::{Access, Command, Joined, Line, Redirect, Unclear, Word, bash};
use eileen_supervisor::{ChildClass, ChildSpec, spawn};
use tokio::io::AsyncReadExt as _;
use tokio::time::timeout;

/// Where a shell may be.
const PLACES: &[&str] = &["/bin", "/usr/bin", "/usr/local/bin", "/opt/homebrew/bin"];

/// The options that change how a line is read, if a user's own set-up sets them.
const ZSH_OPTIONS: &str = "rcquotes magicequalsubst equals kshglob braceccl globsubst shwordsplit \
     interactivecomments shortloops ignorebraces bareglobqual nullglob cdablevars autocd autopushd \
     posixcd shnullcmd posixbuiltins ksharrays";
const BASH_OPTIONS: &str = "extglob nullglob dotglob nocaseglob nocasematch cdable_vars xpg_echo \
     expand_aliases histexpand history posix";

/// Ends each field and each record of what a shell writes down, and stands for a line break in it:
/// no line that is read can hold one.
const FIELD: char = '\u{1f}';
const RECORD: char = '\u{1e}';
const BREAK: char = '\u{1d}';

/// Runs the cases in the file `$1`, each a number, a folder or nothing, and a line. The functions
/// write down the folder they run in and their words, and those whose name begins with an `a` end
/// the other way than the rest. The commands of a pipeline write at the same time, so a record has
/// to be written at once, and bash writes at every line break: hence no record holds one. The loop
/// is a function, so it is read before the options change.
const RUN: &str = r#"
E=$(printf '\036')
B=$(printf '\035')
N='
'
record() { printf '%s\037' "$PWD" "${@//$N/$B}" "$E" >&7; }
ends() { case "$1" in a*) [ "$FLIP" = 1 ] ;; *) [ "$FLIP" = 0 ] ;; esac; }
command_not_found_handle() { record "$@"; ends "$1"; }
command_not_found_handler() { record "$@"; ends "$1"; }
cat() { while IFS= read -r l; do printf '%s\n' "$l"; done; }
run() {
  FLIP=$2
  SHARED=$PWD
  HOME=/h
  if [ -n "$ZSH_VERSION" ]; then
    for option in $=3; do setopt "$option"; done
  else
    for option in $3; do shopt -s "$option" || set -o "$option"; done
  fi
  while IFS= read -r -d "$E" id && IFS= read -r -d "$E" own && IFS= read -r -d "$E" line; do
    printf 'CASE\037%s\037\036\037' "$id" >&7
    if [ -n "$own" ]; then
      HOME=$own/home
      cd "$own" && eval "$line"
      cd "$SHARED"
      HOME=/h
    else
      eval "$line"
    fi
  done <&8
}
exec 7>&1 1>/dev/null 2>/dev/null 8<"$1" </dev/null
run "$@"
"#;

/// The characters of the short lines: a letter, a digit, and all that some shell gives a meaning.
const ALPHABET: &str = "p1 \t\n'\"\\$`|&;<>(){}[]*?!#~^=:/.-+@%\u{e9}";

/// What random lines are made of.
const PIECES: &[&str] = &[
    "p", "a", "pa", "p a", "p ", "a ", " ", " ", " ", "\t", "\n", " && ", " || ", "; ", " | ",
    "&&", "||", ";", "|", "&", "'", "\"", "\\", "$", "`", "!", "#", "*", "~", "~/", "/", ".", "..",
    "-", "--", "=", ":", ",", "^", "@", "%", "+", "1", "2", "\u{e9}", " > ", " >p", " >>a", " <p",
    " <a", " 2>p", " 2>&1", " >&2", " &>a", " 1>>a", " > a/p", " >~/p", "cd ", "cd p", "cd a/p; ",
    "cd p&& ", "cd a|| ", "cd ..&& ", "cd ./p\n", "cd ~ ; ", "cd ~/a; ", "CI=1 ", "'a p'", "''",
];
const LONG_PIECES: &[&str] = &[
    "NO_COLOR=p ",
    "\"a  p\"",
    "'$a `p` \"\\'",
    "\"*?[p]{a,p}(a)!#;&|<>\"",
    "\"\\\"a\\\\p\\$a\\`\\|\\!\\*\"",
];
const MESSAGE: &str = "\"$(cat <<'EOF'\np a\n\n a | p & # ; < > * \u{e9}\nEOF\n)\"";

/// A shell of this computer.
struct Shell {
    program: PathBuf,
    /// What it says its version is.
    version: String,
    zsh: bool,
    /// The options that a user's own set-up sets in it.
    options: &'static str,
}

impl Shell {
    /// Whether a command of that name is a function here: in zsh any name can be one, in bash not
    /// every one, and since 5.3 none with a `/` once `posix` is set. `/` alone has none on purpose,
    /// since a shell might move there (`autocd`): a name without a function costs a process, which
    /// is what takes the time here.
    fn has(&self, name: &str) -> bool {
        let plain = |c: char| c.is_ascii_alphanumeric() || "_.,:@%+-/".contains(c);
        let digits = name.chars().all(|c| c.is_ascii_digit());
        let path = name.contains('/') && !self.options.is_empty() && self.version.as_str() >= "5.3";
        let left_out = matches!(name, "." | "/");
        !left_out && (self.zsh || name.chars().all(plain) && !digits && !path)
    }

    /// Whether something writes down a command of that name: its function, or the one that the
    /// shell asks about a name that is no path and that it does not know (bash does since 4).
    fn writes_down(&self, name: &str) -> bool {
        let asks = self.zsh || !self.version.starts_with(['1', '2', '3']);
        self.has(name) || asks && !name.contains('/')
    }
}

/// Every shell of that name on this computer, to run with these options.
async fn shells(name: &str, options: &'static str, root: &Path) -> Vec<Shell> {
    let mut seen = BTreeSet::new();
    let mut shells = Vec::new();
    for place in PLACES {
        let program = Path::new(place).join(name);
        let Ok(real) = program.canonicalize() else { continue };
        if seen.insert(real) {
            let ask = "echo \"$BASH_VERSION$ZSH_VERSION\"";
            let version = output(&program, &["-c", ask], root).await.trim().to_owned();
            shells.push(Shell { program, version, zsh: name == "zsh", options });
        }
    }
    shells
}

/// Runs `program` in `folder` with nothing in its environment but a `PATH` to an empty folder, and
/// returns what it writes.
async fn output(program: &Path, args: &[&str], folder: &Path) -> String {
    let no_programs = Path::new(env!("CARGO_TARGET_TMPDIR")).join("shells/no-programs");
    fs::create_dir_all(&no_programs).unwrap();
    let mut spec = ChildSpec::new("test.shell", program)
        .args(args)
        .envs([("PATH", no_programs)])
        .class(ChildClass::Tool);
    spec.env_clear = true;
    spec.cwd = Some(folder.to_owned());
    let mut child = spawn(&spec).unwrap();
    let mut said = Vec::new();
    let mut stdout = child.take_stdout().unwrap();
    let hang = Duration::from_secs(25);
    timeout(hang, stdout.read_to_end(&mut said)).await.expect("the shell hung").unwrap();
    timeout(hang, child.wait()).await.expect("the shell did not exit").unwrap();
    String::from_utf8(said).unwrap()
}

/// A folder of one test's own, emptied first.
fn folder(test: impl AsRef<Path>) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("shells").join(test);
    let _ignored = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    root.canonicalize().unwrap()
}

/// Random numbers from a fixed seed (`SplitMix64`).
struct Random(u64);

impl Random {
    fn below(&mut self, end: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        usize::try_from((z ^ (z >> 31)) % u64::try_from(end).unwrap()).unwrap()
    }
}

/// The lines to run: those that are read, each once.
fn lines() -> Vec<(String, Line)> {
    let mut texts = BTreeSet::new();
    let mut short = vec![String::new()];
    for length in 1..=3 {
        short =
            short.iter().flat_map(|s| ALPHABET.chars().map(move |c| format!("{s}{c}"))).collect();
        for s in &short {
            texts.extend([s.clone(), format!("p {s}")]);
            if length < 3 {
                texts.extend([format!("p '{s}'"), format!("p \"{s}\""), format!("p a{s}a")]);
            }
        }
    }
    let pieces: Vec<_> = PIECES.iter().chain(LONG_PIECES).copied().collect();
    let mut random = Random(20_261_224);
    for _ in 0..60_000 {
        let count = 1 + random.below(12);
        let mut line: Vec<_> = (0..count).map(|_| pieces[random.below(pieces.len())]).collect();
        // Now and then only, since each costs the shell a process.
        if random.below(50) == 0 {
            line[random.below(count)] = MESSAGE;
        }
        texts.insert(line.concat());
    }
    texts.into_iter().filter_map(|text| bash(&text).ok().map(|line| (text, line))).collect()
}

/// A line to run.
struct Case<'a> {
    text: &'a str,
    line: &'a Line,
    /// The folder it starts in: one of its own, when it changes folders or files.
    start: PathBuf,
    own: bool,
    home: PathBuf,
}

/// The words of each command that runs, after the folder it runs in; each inner list is a pipeline.
type Ran = Vec<Vec<Vec<String>>>;

impl Case<'_> {
    /// The text the program gets for `word`.
    fn word(&self, word: &Word) -> String {
        if word.home { format!("{}{}", self.home.display(), word.text) } else { word.text.clone() }
    }

    /// The place that `word` names, seen from `here`.
    fn path(&self, here: &Path, word: &Word) -> PathBuf {
        let mut path = PathBuf::new();
        for part in here.join(self.word(word)).components() {
            match part {
                Component::CurDir => {}
                Component::ParentDir => {
                    path.pop();
                }
                Component::Prefix(_) | Component::RootDir | Component::Normal(_) => path.push(part),
            }
        }
        path
    }

    /// The place that `cd` words lead to.
    fn folder(&self, folder: &[Word]) -> PathBuf {
        folder.iter().fold(self.start.clone(), |here, word| self.path(&here, word))
    }

    /// Makes ready the folder of a case that has its own: most of the folders its `cd`s lead to,
    /// so that some are missing, and the files it reads. False when it is no fair case: it would
    /// leave its folder, or one name has to be a file and a folder.
    fn prepare(&self, random: &mut Random) -> bool {
        fs::create_dir_all(&self.start).unwrap();
        let mut files = Vec::new();
        for command in &self.line.commands {
            for folder in &command.folders {
                for length in 1..=folder.len() {
                    let there = self.folder(&folder[..length]);
                    if !there.starts_with(&self.start)
                        || random.below(4) != 0 && fs::create_dir_all(there).is_err()
                    {
                        return false;
                    }
                }
                for (access, word) in command.redirects.iter().filter_map(Redirect::file) {
                    let name = word.text.strip_prefix('/').filter(|_| word.home);
                    let mut parts = name.unwrap_or(&word.text).split('/');
                    if parts.any(|part| matches!(part, "" | "." | "..")) {
                        return false;
                    }
                    files.push((access, self.path(&self.folder(folder), word)));
                }
            }
        }
        let made = files.iter().all(|(access, file)| {
            let parent = fs::create_dir_all(file.parent().unwrap()).is_ok();
            parent && (*access != Access::Read || fs::write(file, "").is_ok())
        });
        made && files.iter().all(|(_, file)| !file.is_dir())
    }

    /// What it does, by what `eileen_core::shell` says of it: the commands that run, and the files
    /// that are written.
    fn expected(&self, shell: &Shell, flip: bool) -> (Ran, BTreeSet<PathBuf>) {
        let (mut here, mut well) = (self.start.clone(), true);
        let (mut ran, mut written) = (Ran::new(), BTreeSet::new());
        let mut runs = true;
        for command in &self.line.commands {
            match command.joined {
                Joined::Pipe => {}
                Joined::And => runs = well,
                Joined::Or => runs = !well,
                Joined::First | Joined::Then => runs = true,
            }
            if !runs {
                continue;
            }
            if command.joined != Joined::Pipe {
                ran.push(Vec::new());
            }
            let named = command.folders.iter().any(|folder| self.folder(folder) == here);
            assert!(named, "{:?} does not run where it says: {command:?}", self.text);
            for (access, file) in command.redirects.iter().filter_map(Redirect::file) {
                if access == Access::Write {
                    written.insert(self.path(&here, file));
                }
            }
            let name = self.word(&command.program);
            if name == "cd" {
                let there = self.path(&here, &command.args[0]);
                well = there.is_dir();
                here = if well { there } else { here };
            } else if shell.writes_down(&name) {
                let words = command.words().map(|word| self.word(word));
                let record = [here.display().to_string()].into_iter().chain(words).collect();
                ran.last_mut().unwrap().push(record);
                well = name.starts_with('a') == flip;
            } else {
                // No such program.
                well = false;
            }
        }
        (ran, written)
    }

    /// What a shell did otherwise, if anything: `records` is what it wrote down, and `before` the
    /// files that were there. The commands of a pipeline run at the same time, so in any order.
    fn differs(
        &self,
        shell: &Shell,
        flip: bool,
        records: Option<&Vec<Vec<String>>>,
        before: &BTreeSet<PathBuf>,
    ) -> Option<String> {
        let (mut expected, written) = self.expected(shell, flip);
        let mut left = records.into_iter().flatten().cloned();
        let mut ran: Ran =
            expected.iter().map(|pipeline| left.by_ref().take(pipeline.len()).collect()).collect();
        ran.push(left.collect());
        expected.push(Vec::new());
        ran.iter_mut().chain(&mut expected).for_each(|pipeline| pipeline.sort());
        if records.is_none() || ran != expected {
            return Some(format!("{:?} ran {ran:?}, not {expected:?}", self.text));
        }
        let there = if self.own { files_under(&self.start) } else { BTreeSet::new() };
        let named = before.union(&written).cloned().collect();
        (there != named).then(|| format!("{:?} left {there:?}, not {named:?}", self.text))
    }
}

/// Every file under `folder`.
fn files_under(folder: &Path) -> BTreeSet<PathBuf> {
    let mut files = BTreeSet::new();
    let mut folders = vec![folder.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap().map(Result::unwrap) {
            if entry.file_type().unwrap().is_dir() {
                folders.push(entry.path());
            } else {
                files.insert(entry.path());
            }
        }
    }
    files
}

/// The cases of `lines` that `shell` can say something about, made ready under `root`. With `flip`
/// only those where it matters how a command ends.
fn cases<'a>(lines: &'a [(String, Line)], shell: &Shell, flip: bool, root: &Path) -> Vec<Case<'a>> {
    let mut random = Random(7);
    let mut cases = Vec::new();
    for (number, (text, line)) in lines.iter().enumerate() {
        let any = |test: fn(&Command) -> bool| line.commands.iter().any(test);
        if flip && !any(|command| matches!(command.joined, Joined::And | Joined::Or)) {
            continue;
        }
        let own = any(|command| {
            command.program.text == "cd" || command.redirects.iter().any(|to| to.file().is_some())
        });
        let start = root.join(if own { format!("own/{number}") } else { "shared".to_owned() });
        let home = if own { start.join("home") } else { PathBuf::from("/h") };
        let case = Case { text, line, start, own, home };
        // A `.` reads a file.
        let says = |command: &Command| {
            let name = case.word(&command.program);
            name != "." && (shell.writes_down(&name) || name.contains('/'))
        };
        if line.commands.iter().all(says) && (!own || case.prepare(&mut random)) {
            cases.push(case);
        }
    }
    cases
}

/// Runs `cases` in `shell` and returns what it wrote down for each.
async fn run(
    shell: &Shell,
    flip: bool,
    cases: &[Case<'_>],
    root: &Path,
) -> BTreeMap<usize, Vec<Vec<String>>> {
    let names = cases
        .iter()
        .flat_map(|case| case.line.commands.iter().map(|command| case.word(&command.program)));
    let names: BTreeSet<_> = names.filter(|name| shell.has(name) && name != "cd").collect();
    let functions = names.iter().map(|name| {
        let quote = if shell.zsh { "'" } else { "" };
        let name = format!("{quote}{}{quote}", name.replace('\'', r"'\''"));
        format!("function {name} {{ record {name} \"$@\"; ends {name}; }}\n")
    });
    let script = root.join("run.sh");
    fs::write(&script, functions.collect::<String>() + RUN).unwrap();
    let data = cases.iter().enumerate().map(|(number, case)| {
        let own = if case.own { case.start.display().to_string() } else { String::new() };
        format!("{number}{RECORD}{own}{RECORD}{}{RECORD}", case.text)
    });
    let file = root.join("cases");
    fs::write(&file, data.collect::<String>()).unwrap();
    let mut args = if shell.zsh { vec!["-f"] } else { vec!["--norc", "--noprofile"] };
    let flip = if flip { "1" } else { "0" };
    args.extend([script.to_str().unwrap(), file.to_str().unwrap(), flip, shell.options]);
    let said = output(&shell.program, &args, &root.join("shared")).await;
    let mut ran: BTreeMap<_, Vec<Vec<String>>> = BTreeMap::new();
    let mut number = usize::MAX;
    for record in said.split_terminator(&format!("{RECORD}{FIELD}")) {
        let mut fields: Vec<_> =
            record.split(FIELD).map(|field| field.replace(BREAK, "\n")).collect();
        assert_eq!(fields.pop().as_deref(), Some(""), "a whole record: {record:?}");
        if fields[0] == "CASE" {
            number = fields[1].parse().unwrap();
            ran.insert(number, Vec::new());
        } else {
            ran.get_mut(&number).unwrap().push(fields);
        }
    }
    ran
}

/// Compares every shell of that name, with these options set, with what `eileen_core::shell` says;
/// how many shells.
async fn compare(name: &str, options: &'static str) -> usize {
    let root = folder(if options.is_empty() { name.to_owned() } else { format!("{name}-options") });
    let shells = shells(name, options, &root).await;
    let lines = lines();
    for (number, shell) in shells.iter().enumerate() {
        let (mut wrong, mut count) = (Vec::new(), 0);
        for flip in [false, true] {
            let root = root.join(format!("{number}-{flip}"));
            fs::create_dir_all(root.join("shared")).unwrap();
            let cases = cases(&lines, shell, flip, &root);
            let own = |case: &Case<'_>| {
                if case.own { files_under(&case.start) } else { BTreeSet::new() }
            };
            let before: Vec<_> = cases.iter().map(own).collect();
            let ran = run(shell, flip, &cases, &root).await;
            let differ = cases.iter().zip(&before).enumerate();
            wrong.extend(differ.filter_map(|(number, (case, before))| {
                case.differs(shell, flip, ran.get(&number), before)
            }));
            assert!(files_under(&root.join("shared")).is_empty(), "a file that no line names");
            count += cases.len();
        }
        let shown = wrong.iter().take(20).cloned().collect::<Vec<_>>().join("\n");
        let about = format!("{} {}", shell.program.display(), shell.version);
        assert!(wrong.is_empty(), "{about}: {} of {count} differ:\n{shown}", wrong.len());
        assert!(count > 5_000, "{about}: only {count} lines ran");
        println!("{about}: {count} lines");
    }
    shells.len()
}

#[tokio::test]
async fn bash_makes_of_a_line_what_eileen_reads_in_it() {
    assert!(compare("bash", "").await > 0, "no bash in {PLACES:?}");
}

#[tokio::test]
async fn bash_does_so_with_a_users_options_too() {
    assert!(compare("bash", BASH_OPTIONS).await > 0, "no bash in {PLACES:?}");
}

/// Every Mac has a zsh, not every Linux.
const NEEDS_ZSH: bool = cfg!(target_os = "macos");

#[tokio::test]
async fn zsh_makes_of_a_line_what_eileen_reads_in_it() {
    assert!(compare("zsh", "").await > 0 || !NEEDS_ZSH, "no zsh in {PLACES:?}");
}

#[tokio::test]
async fn zsh_does_so_with_a_users_options_too() {
    assert!(compare("zsh", ZSH_OPTIONS).await > 0 || !NEEDS_ZSH, "no zsh in {PLACES:?}");
}

/// The words of a shell's own grammar, from the shell itself: each is unclear where a command
/// begins, so none is ever taken for a program's name.
#[tokio::test]
async fn no_word_of_a_shells_own_grammar_begins_a_command() {
    let root = folder("words");
    for (name, ask) in [
        ("bash", "compgen -k"),
        ("zsh", "zmodload zsh/parameter; print -rl -- ${(k)reswords} noglob -"),
    ] {
        for shell in shells(name, "", &root).await {
            let words = output(&shell.program, &["-c", ask], &root).await;
            assert!(words.lines().count() > 10, "{}: {words:?}", shell.version);
            for word in words.lines() {
                assert!(bash(&format!("{word} p")).is_err(), "{word:?} of {}", shell.version);
                assert!(bash(&format!("p; {word}")).is_err(), "{word:?} of {}", shell.version);
            }
        }
    }
}

/// Why the text of a commit message in a here document may hold no parenthesis: bash 3.2 ends the
/// `$(` at the first `)` in it, and then runs what the text says.
#[tokio::test]
async fn bash_3_2_ends_a_message_early() {
    let root = folder("message");
    let line = "p \"$(cat <<'EOF'\nx) $(printf RAN >&7) (\nEOF\n)\"";
    assert_eq!(bash(line), Err(Unclear::Dollar), "so it is not read");
    let script = format!("exec 7>&1 1>/dev/null 2>/dev/null; p() {{ :; }}; cat() {{ :; }}\n{line}");
    for shell in shells("bash", "", &root).await {
        let said = output(&shell.program, &["-c", &script], &root).await;
        assert_eq!(said.contains("RAN"), shell.version.starts_with("3.2"), "{}", shell.version);
    }
}
