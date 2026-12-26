//! `eileen_core::shell` against the shells themselves (BUILD.md section 2.12, "Shell commands"):
//! thousands of lines that it reads, run in every bash and zsh of this computer, which must make
//! of each exactly what it says: the same commands in the same order, word for word, in the folder
//! it names, opening the files it names and no others. It is one-sided: what it calls unclear is
//! asked, so the shells may read that as they like.
//!
//! The lines are every one of up to three characters from the alphabet below (as a command, and as
//! a word, bare and in either quotes), and random ones with redirections and `cd` among them, from
//! a fixed seed. Each shell runs them as the CLI does, through `eval` with nothing to read, in two
//! set-ups: its own, in which a line that is only read as it is meant has to agree too, and that of
//! a user who set whatever could make a difference (`ZSH_SET_UP`, `BASH_SET_UP`). Some folders are
//! links, and a `..` after one goes by the text in the first set-up and by the disk in the second.
//!
//! Left out are the options that only make a line fail or end early (`no_clobber`, `err_exit`, and
//! `csh_junkie_quotes` as long as no line with a backslash before a line break is read); zsh's
//! `extended_glob`, for which `HEAD^` is a pattern: the CLI runs `setopt NO_EXTENDED_GLOB` before
//! each line (read off the command line of a shell that 2.1.351 had started on a Mac); and an
//! encoding other than UTF-8 and `C`: in one such as `zh_CN.eucCN` a Mac's bash takes the quote
//! after a character for a part of it, and section 2.12 gives a worker's shell none of those. Not
//! compared is which stream goes to a file, which nobody is told.
//!
//! Nothing here can do harm. The environment holds a `PATH` that names an empty folder and nothing
//! else, so no program can start by its name, and every name a line can hold is made of `p`, `a`,
//! digits and punctuation, so none starts by its path either. A name stands for a function that
//! writes down its words and ends; the only builtin among them is `cd`. The lines run in folders
//! made for them, and a line that would touch a file outside its own is not run.

mod left_out;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use eileen_core::shell::{Access, Command, Joined, Line, Word, bash, bash_as_meant};
use eileen_supervisor::{ChildClass, ChildSpec, spawn};
use tokio::io::AsyncReadExt as _;
use tokio::time::timeout;

/// Where a shell may be.
const PLACES: &[&str] = &["/bin", "/usr/bin", "/usr/local/bin", "/opt/homebrew/bin"];

/// What a user's own set-up may hold that changes how a line is read or where `cd` leads. Every
/// name that the lines use is there in `ELSEWHERE` as well, and is a variable that names it.
const ZSH_SET_UP: &str = "
setopt rcquotes magicequalsubst equals kshglob braceccl globsubst shwordsplit interactivecomments
setopt shortloops ignorebraces bareglobqual nullglob cdablevars autocd autopushd posixcd shnullcmd
setopt posixbuiltins ksharrays promptsubst chaselinks
alias -g ...=../.. ....=../../..";
const BASH_SET_UP: &str = "
shopt -s extglob nullglob dotglob nocaseglob nocasematch cdable_vars xpg_echo expand_aliases
for option in histexpand history keyword physical posix; do set -o $option; done";
const SET_UP: &str = "
CDPATH=$ELSEWHERE
p=$ELSEWHERE/p a=$ELSEWHERE/a pa=$ELSEWHERE/pa
LC_ALL=en_US.UTF-8";

/// What the user of the shell `name` may have set, or nothing.
fn set_up(name: &str, users: bool) -> String {
    let of_the_shell = if name == "zsh" { ZSH_SET_UP } else { BASH_SET_UP };
    if users { format!("{of_the_shell}{SET_UP}") } else { String::new() }
}

/// Ends each field and each record of what a shell writes down, and stands for a line break in it:
/// no line that is read can hold one.
const FIELD: char = '\u{1f}';
const RECORD: char = '\u{1e}';
const BREAK: char = '\u{1d}';

/// Runs the cases in the file `$1`, each a number, a folder or nothing, and a line, after the
/// set-up `$3`. The functions write down the folder they run in and their words, and those whose
/// name begins with an `a` end the other way than the rest. The commands of a pipeline write at
/// the same time, so a record has to be written at once, and bash writes at every line break:
/// hence no record holds one. `cat` copies bytes, as the program does, and runs for a message only,
/// in a `$(...)` that what it sets ends with. The loop is a function, so it is read before the
/// options change.
const RUN: &str = r#"
E=$(printf '\036')
B=$(printf '\035')
N='
'
record() { printf '%s\037' "$PWD" "${@//$N/$B}" "$E" >&7; }
ends() { case "$1" in a*) [ "$FLIP" = 1 ] ;; *) [ "$FLIP" = 0 ] ;; esac; }
command_not_found_handle() { record "$@"; ends "$1"; }
command_not_found_handler() { record "$@"; ends "$1"; }
cat() { LC_ALL=C; while IFS= read -r l; do printf '%s\n' "$l"; done; }
run() {
  FLIP=$2
  SHARED=$PWD
  ELSEWHERE=${PWD%/*}/elsewhere
  HOME=/h
  eval "$3"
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

/// The characters of the short lines: a letter, a digit, all that some shell gives a meaning, and
/// one outside ASCII.
const ALPHABET: &str = "p1 \t\n'\"\\$`|&;<>(){}[]*?!#~^=:/.-+@%\u{4e2d}";

/// What random lines are made of.
const PIECES: &[&str] = &[
    "p",
    "a",
    "pa",
    "p a",
    "p ",
    "a ",
    " ",
    " ",
    " ",
    "\t",
    "\n",
    " && ",
    " || ",
    "; ",
    " | ",
    "&&",
    "||",
    ";",
    "|",
    "&",
    "'",
    "\"",
    "\\",
    "$",
    "`",
    "!",
    "#",
    "*",
    "~",
    "~/",
    "/",
    ".",
    "..",
    "-",
    "--",
    "=",
    ":",
    ",",
    "^",
    "@",
    "%",
    "+",
    "1",
    "2",
    "\u{4e2d}",
    " > ",
    " >p",
    " >>a",
    " <p",
    " <a",
    " 2>p",
    " 2>&1",
    " >&2",
    " &>a",
    " 1>>a",
    " 1<p",
    " 2<a ",
    " 0>a",
    " > a/p",
    " >~/p",
    "cd ",
    "cd p",
    "cd ./a/p; ",
    "cd ./p&& ",
    "cd a|| ",
    "cd ..&& ",
    "cd ./p\n",
    "cd ~ ; ",
    "cd ~/a; ",
    "cd ./a/..; ",
    "cd ./p/../a&& ",
    "CI=1 ",
    "'a p'",
    "''",
];
const LONG_PIECES: &[&str] = &[
    "NO_COLOR=p ",
    "\"a  p\"",
    "'$a `p` \"\\'",
    "\"*?[p]{a,p}(a)!#;&|<>\"",
    "\"\\\"a\\\\p\\$a\\`\\|\\!\\*\"",
];
const MESSAGE: &str = "\"$(cat <<'EOF'\np a\n\n a | p & # ; < > * \u{4e2d}\nEOF\n)\"";
/// The folders in `ELSEWHERE`.
const FOLDERS: &[&str] = &["p/p", "p/a", "a/p", "a/a", "pa/a"];

/// A shell of this computer.
struct Shell {
    program: PathBuf,
    /// What it says its version is.
    version: String,
    zsh: bool,
}

impl Shell {
    /// What it needs to start without the set-up of whoever runs this test.
    const fn bare(&self) -> &'static [&'static str] {
        if self.zsh { &["-f"] } else { &["--norc", "--noprofile"] }
    }

    /// Whether a command of that name is a function here: in zsh any name can be one, in bash not
    /// every one, and since 5.3 none with a `/` once `posix` is set. `/` alone has none on purpose,
    /// since a shell might move there (`autocd`): a name without a function costs a process, which
    /// is what takes the time here.
    fn has(&self, name: &str, users: bool) -> bool {
        let plain = |c: char| c.is_ascii_alphanumeric() || "_.,:@%+-/".contains(c);
        let digits = name.chars().all(|c| c.is_ascii_digit());
        let path = name.contains('/') && users && self.version.as_str() >= "5.3";
        let left_out = matches!(name, "." | "/");
        !left_out && (self.zsh || name.chars().all(plain) && !digits && !path)
    }

    /// Whether something writes down a command of that name: its function, or the one that the
    /// shell asks about a name that is no path and that it does not know (bash does since 4).
    fn writes_down(&self, name: &str, users: bool) -> bool {
        let asks = self.zsh || !self.version.starts_with(['1', '2', '3']);
        self.has(name, users) || asks && !name.contains('/')
    }
}

/// Every shell of that name on this computer.
async fn shells(name: &str, root: &Path) -> Vec<Shell> {
    let mut seen = BTreeSet::new();
    let mut shells = Vec::new();
    for place in PLACES {
        let program = Path::new(place).join(name);
        let Ok(real) = program.canonicalize() else { continue };
        if seen.insert(real) {
            let mut shell = Shell { program, version: String::new(), zsh: name == "zsh" };
            let version = "echo \"$BASH_VERSION$ZSH_VERSION\"";
            output(&shell, &["-c", version], root).await.trim().clone_into(&mut shell.version);
            shells.push(shell);
        }
    }
    shells
}

/// Runs `shell` in `folder` without anybody's set-up, with nothing in its environment but a `PATH`
/// to an empty folder, and returns what it writes.
async fn output(shell: &Shell, args: &[&str], folder: &Path) -> String {
    let no_programs = Path::new(env!("CARGO_TARGET_TMPDIR")).join("shells/no-programs");
    fs::create_dir_all(&no_programs).unwrap();
    let mut spec = ChildSpec::new("test.shell", &shell.program)
        .args(shell.bare().iter().chain(args))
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
    // Bytes that are no text are to be seen as a difference.
    String::from_utf8_lossy(&said).into_owned()
}

/// A folder of one test's own, emptied first.
fn folder(test: &str) -> PathBuf {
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

/// A line to run, and whether it is one that is read and not only one that is read as it is meant.
struct Read {
    text: String,
    line: Line,
    certain: bool,
}

/// The lines to run, each once.
fn lines() -> Vec<Read> {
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
    let read = |text: String| {
        let (line, doubts) = bash_as_meant(&text).ok()?;
        Some(Read { text, line, certain: doubts.is_empty() })
    };
    texts.into_iter().filter_map(read).collect()
}

/// A line made ready for a shell.
struct Case<'a> {
    text: &'a str,
    line: &'a Line,
    shell: &'a Shell,
    /// Whether it runs in a user's set-up.
    users: bool,
    /// The folder it starts in: one of its own, when it changes folders or files.
    start: PathBuf,
    own: bool,
    home: PathBuf,
}

/// The words of each command that runs, after the folder it runs in; each inner list is a pipeline.
type Ran = Vec<Vec<Vec<String>>>;

/// Files, each with what it holds.
type Files = BTreeMap<PathBuf, String>;

impl Case<'_> {
    /// The text the program gets for `word`.
    fn word(&self, word: &Word) -> String {
        if word.home { format!("{}{}", self.home.display(), word.text) } else { word.text.clone() }
    }

    /// Where the shell goes from `here` for `cd word`, by the name it then has for the folder;
    /// nowhere, when there is no such folder.
    fn moved(&self, here: &Path, word: &Word) -> Option<PathBuf> {
        let there = here.join(self.word(word));
        if self.users {
            return there.canonicalize().ok().filter(|there| there.is_dir());
        }
        let mut path = PathBuf::new();
        for part in there.components() {
            // A name and the `..` after it go only when the name is that of a folder.
            if part == Component::ParentDir && path.is_dir() {
                path.pop();
            } else {
                path.push(part);
            }
        }
        path.is_dir().then_some(path)
    }

    /// The place that `cd` words lead to, if each finds its folder.
    fn folder(&self, folder: &[Word]) -> Option<PathBuf> {
        folder.iter().try_fold(self.start.clone(), |here, word| self.moved(&here, word))
    }

    /// Where the file that `word` names in `here` is, or would be, on the disk.
    fn file(&self, here: &Path, word: &Word) -> PathBuf {
        let file = here.join(self.word(word));
        let folder = file.parent().and_then(|folder| folder.canonicalize().ok());
        let there = folder.zip(file.file_name()).map(|(folder, name)| folder.join(name));
        there.unwrap_or(file)
    }

    /// Makes ready the folder of a case that has its own: most of the folders its `cd`s name, some
    /// of them links to another one, and the files it reads. False when it is no fair case: it
    /// would leave its folder, or one name has to be a file and a folder.
    fn prepare(&self, random: &mut Random) -> bool {
        fs::create_dir_all(&self.start).unwrap();
        let chains =
            || self.line.commands.iter().flat_map(|c| c.folders.iter().map(move |f| (c, f)));
        for (_, folder) in chains() {
            let mut here = Some(self.start.clone());
            for word in folder {
                let Some(from) = here else { break };
                if !self.make(&from.join(self.word(word)), random) {
                    return false;
                }
                here = self.moved(&from, word);
            }
        }
        for (command, folder) in chains() {
            let Some(here) = self.folder(folder) else { continue };
            for (access, word) in &command.files {
                let name = word.text.strip_prefix('/').filter(|_| word.home);
                let mut parts = name.unwrap_or(&word.text).split('/');
                let file = here.join(self.word(word));
                if parts.any(|part| matches!(part, "" | "." | ".."))
                    || fs::create_dir_all(file.parent().unwrap()).is_err()
                    || (*access == Access::Read || random.below(2) == 0)
                        && fs::write(&file, "kept").is_err()
                {
                    return false;
                }
            }
        }
        // What was made last can have opened a way that nothing was made ready for.
        chains().all(|(command, folder)| {
            let here = self.folder(folder);
            command.files.iter().all(|(access, word)| {
                here.as_ref().is_none_or(|here| {
                    let file = here.join(self.word(word));
                    let there = *access != Access::Read || file.is_file();
                    there && !file.is_dir() && file.parent().is_some_and(Path::is_dir)
                })
            })
        })
    }

    /// Makes most of the folders on the way `there`, and every third one a link to a deeper one,
    /// but not the home: zsh would put the folder it leads to in its place. False when one is
    /// outside the case's own folder or where a file is.
    fn make(&self, there: &Path, random: &mut Random) -> bool {
        let (mut folder, mut wanted) = (PathBuf::new(), Vec::new());
        for part in there.components() {
            if part == Component::ParentDir {
                wanted.push(folder.clone());
                folder.pop();
            } else {
                folder.push(part);
            }
        }
        wanted.push(folder);
        wanted.iter().all(|folder| {
            if !folder.starts_with(&self.start) {
                return false;
            }
            if random.below(4) == 0 || folder.is_dir() {
                return true;
            }
            if random.below(3) != 0 || *folder == self.home {
                return fs::create_dir_all(folder).is_ok();
            }
            let target = self.start.join(format!("links/{}/deep", random.below(1000)));
            fs::create_dir_all(&target).unwrap();
            fs::create_dir_all(folder.parent().unwrap()).is_ok() && symlink(target, folder).is_ok()
        })
    }

    /// What it does, by what `eileen_core::shell` says of it: the commands that run, and the files
    /// that are written.
    fn expected(&self, flip: bool) -> (Ran, BTreeSet<PathBuf>) {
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
            let is_here = |folder: &Vec<Word>| self.folder(folder).as_ref() == Some(&here);
            let named = command.folders.iter().any(is_here);
            assert!(named, "{:?} does not run where it says: {command:?}", self.text);
            let files = command.files.iter().filter(|(access, _)| *access == Access::Write);
            written.extend(files.map(|(_, file)| self.file(&here, file)));
            let name = self.word(&command.program);
            if name == "cd" {
                let there = self.moved(&here, &command.args[0]);
                well = there.is_some();
                here = there.unwrap_or(here);
            } else if self.shell.writes_down(&name, self.users) {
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

    /// What the shell did otherwise, if anything: `records` is what it wrote down, and `before` the
    /// files that were there. The commands of a pipeline run at the same time, so in any order.
    fn differs(
        &self,
        flip: bool,
        records: Option<&Vec<Vec<String>>>,
        before: &Files,
    ) -> Option<String> {
        let (mut expected, written) = self.expected(flip);
        let mut left = records.into_iter().flatten().cloned();
        let mut ran: Ran =
            expected.iter().map(|pipeline| left.by_ref().take(pipeline.len()).collect()).collect();
        ran.push(left.collect());
        expected.push(Vec::new());
        ran.iter_mut().chain(&mut expected).for_each(|pipeline| pipeline.sort());
        if records.is_none() || ran != expected {
            return Some(format!("{:?} ran {ran:?}, not {expected:?}", self.text));
        }
        // What is written may be emptied or not, and what is only read stays as it is.
        let (mut after, mut named) = (self.files(), before.clone());
        let there = written.iter().all(|file| after.contains_key(file));
        after.retain(|file, _| !written.contains(file));
        named.retain(|file, _| !written.contains(file));
        let same = there && after == named;
        (!same).then(|| format!("{:?} left {after:?}, not {named:?} and {written:?}", self.text))
    }

    /// Every file in its own folder.
    fn files(&self) -> Files {
        if self.own { files_under(&self.start) } else { Files::new() }
    }
}

/// Every file under `folder`, not through a link.
fn files_under(folder: &Path) -> Files {
    let mut files = Files::new();
    let mut folders = vec![folder.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap().map(Result::unwrap) {
            let kind = entry.file_type().unwrap();
            if kind.is_dir() {
                folders.push(entry.path());
            } else if !kind.is_symlink() {
                files.insert(entry.path(), fs::read_to_string(entry.path()).unwrap());
            }
        }
    }
    files
}

/// The cases of `lines` that `shell` can say something about, made ready under `root`. With `flip`
/// only those where it matters how a command ends.
fn cases<'a>(
    lines: &'a [Read],
    (shell, users): (&'a Shell, bool),
    flip: bool,
    root: &Path,
) -> Vec<Case<'a>> {
    let mut random = Random(7);
    let mut cases = Vec::new();
    for (number, Read { text, line, certain }) in lines.iter().enumerate() {
        let any = |test: fn(&Command) -> bool| line.commands.iter().any(test);
        if flip && !any(|command| matches!(command.joined, Joined::And | Joined::Or))
            || users && !certain
        {
            continue;
        }
        let own = any(|command| command.program.text == "cd" || !command.files.is_empty());
        let start = root.join(if own { format!("own/{number}") } else { "shared".to_owned() });
        let home = if own { start.join("home") } else { PathBuf::from("/h") };
        let case = Case { text, line, shell, users, start, own, home };
        let says = |command: &Command| {
            let name = case.word(&command.program);
            shell.writes_down(&name, users) || name.contains('/')
        };
        if line.commands.iter().all(says) && (!own || case.prepare(&mut random)) {
            cases.push(case);
        }
    }
    cases
}

/// Runs `cases` in their shell and returns what it wrote down for each.
async fn run(
    shell: &Shell,
    (flip, set_up): (bool, &str),
    cases: &[Case<'_>],
    root: &Path,
) -> BTreeMap<usize, Vec<Vec<String>>> {
    let programs = |case: &Case<'_>| {
        let names = case.line.commands.iter().map(|command| case.word(&command.program));
        names.filter(|name| shell.has(name, case.users) && name != "cd").collect::<Vec<_>>()
    };
    let names: BTreeSet<_> = cases.iter().flat_map(programs).collect();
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
    let flip = if flip { "1" } else { "0" };
    let args = [script.to_str().unwrap(), file.to_str().unwrap(), flip, set_up];
    let said = output(shell, &args, &root.join("shared")).await;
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

/// Compares every shell of that name, in its own set-up or a user's, with what
/// `eileen_core::shell` says; how many shells.
async fn compare(name: &str, users: bool) -> usize {
    let root = folder(&format!("{name}-{users}"));
    let set_up = set_up(name, users);
    let shells = shells(name, &root).await;
    let lines = lines();
    for (number, shell) in shells.iter().enumerate() {
        let (mut wrong, mut count) = (Vec::new(), 0);
        for flip in [false, true] {
            let root = root.join(format!("{number}-{flip}"));
            fs::create_dir_all(root.join("shared")).unwrap();
            for there in FOLDERS {
                fs::create_dir_all(root.join("elsewhere").join(there)).unwrap();
            }
            let cases = cases(&lines, (shell, users), flip, &root);
            let before: Vec<_> = cases.iter().map(Case::files).collect();
            let ran = run(shell, (flip, &set_up), &cases, &root).await;
            let differ = cases.iter().zip(&before).enumerate();
            wrong.extend(differ.filter_map(|(number, (case, before))| {
                case.differs(flip, ran.get(&number), before)
            }));
            for others in ["shared", "elsewhere"] {
                assert!(files_under(&root.join(others)).is_empty(), "a file that no line names");
            }
            count = count.max(cases.len());
        }
        let shown = wrong.iter().take(20).cloned().collect::<Vec<_>>().join("\n");
        let about = format!("{} {}", shell.program.display(), shell.version);
        assert!(wrong.is_empty(), "{about}: {} of {count} differ:\n{shown}", wrong.len());
        assert!(count > 4_000, "{about}: only {count} lines ran");
        println!("{about}: {count} lines");
    }
    fs::remove_dir_all(root).unwrap();
    shells.len()
}

#[tokio::test]
async fn bash_makes_of_a_line_what_eileen_reads_in_it() {
    assert!(compare("bash", false).await > 0, "no bash in {PLACES:?}");
}

#[tokio::test]
async fn bash_does_so_in_a_users_set_up_too() {
    assert!(compare("bash", true).await > 0, "no bash in {PLACES:?}");
}

/// Every Mac has a zsh, not every Linux.
const NEEDS_ZSH: bool = cfg!(target_os = "macos");

#[tokio::test]
async fn zsh_makes_of_a_line_what_eileen_reads_in_it() {
    assert!(compare("zsh", false).await > 0 || !NEEDS_ZSH, "no zsh in {PLACES:?}");
}

#[tokio::test]
async fn zsh_does_so_in_a_users_set_up_too() {
    assert!(compare("zsh", true).await > 0 || !NEEDS_ZSH, "no zsh in {PLACES:?}");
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
        for shell in shells(name, &root).await {
            let words = output(&shell, &["-c", ask], &root).await;
            assert!(words.lines().count() > 10, "{}: {words:?}", shell.version);
            for word in words.lines() {
                assert!(bash(&format!("{word} p")).is_err(), "{word:?} of {}", shell.version);
                assert!(bash(&format!("p; {word}")).is_err(), "{word:?} of {}", shell.version);
            }
        }
    }
    fs::remove_dir_all(root).unwrap();
}
