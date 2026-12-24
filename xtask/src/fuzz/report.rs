//! The report a fuzz run ends with: how much each target ran, so that "clean" has a size, and
//! for a failure what it said and the commands that replay it. They hold the failing input
//! itself, so they work in another checkout, and once the run's files are gone.

/// The kinds of input that end a run, as libFuzzer names their files: `<kind>-<SHA-1>`. It
/// also keeps a `slow-unit` for an input that takes ten seconds, which ends nothing.
const FAILING: [&str; 4] = ["crash", "leak", "oom", "timeout"];

/// The longest input the commands hold. libFuzzer makes none longer unless a seed is.
const SHOWN_BYTES: usize = 4096;

/// How many lines of a failed run the report quotes, and the longest it quotes of one.
const QUOTED_LINES: usize = 3;
const QUOTED_CHARS: usize = 300;

/// One target of a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Outcome {
    pub(super) target: String,
    /// The crate whose replay test runs the target's stored inputs.
    pub(super) package: String,
    pub(super) end: End,
    pub(super) log: Log,
}

/// How a target's run ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum End {
    /// It ran its whole time.
    Clean,
    /// It stopped early, on this input if it kept one.
    Failed(Option<Input>),
    /// It never started: memory stayed too tight.
    NotRun,
}

/// A failing input, by the name libFuzzer gave its file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Input {
    pub(super) name: String,
    pub(super) bytes: Vec<u8>,
}

/// What a run's log says.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Log {
    /// How many inputs it ran: libFuzzer's closing count, or the one in its last status line
    /// if it was stopped.
    pub(super) runs: Option<u64>,
    /// How many edges of the code they reached, from the last status line.
    pub(super) edges: Option<u64>,
    /// The name of the failing input it kept.
    pub(super) input: Option<String>,
    /// Whether the code panicked, rather than libFuzzer or a sanitizer stopping it.
    pub(super) panicked: bool,
    /// The lines that say why it failed: the panic, libFuzzer's or a sanitizer's error, or
    /// else the last ones.
    pub(super) why: Vec<String>,
}

/// Reads a run's log.
pub(super) fn read_log(text: &str) -> Log {
    let mut log = Log::default();
    if let Some((runs, edges)) = text.lines().rev().find_map(status) {
        (log.runs, log.edges) = (Some(runs), edges);
    }
    let closing = |line: &str| line.strip_prefix("stat::number_of_executed_units: ")?.parse().ok();
    log.runs = text.lines().rev().find_map(closing).or(log.runs);
    log.input = text.lines().rev().find_map(kept).map(str::to_owned);
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        if line.contains(" panicked at ") {
            log.panicked = true;
            log.why.push(quoted(line));
            log.why.extend(lines.next().map(quoted));
        } else if line.contains("ERROR: ") {
            log.why.push(quoted(line));
        }
    }
    log.why.truncate(QUOTED_LINES);
    if log.why.is_empty() {
        let last = text.lines().rev().filter(|line| !line.trim().is_empty()).take(QUOTED_LINES);
        log.why = last.map(quoted).collect();
        log.why.reverse();
    }
    log
}

/// The inputs run and the edges reached of one libFuzzer status line, such as
/// `#131543 DONE   cov: 4098 ft: 9283 corp: 877/325Kb lim: 2630 exec/s: 10118 rss: 467Mb`.
fn status(line: &str) -> Option<(u64, Option<u64>)> {
    let mut words = line.strip_prefix('#')?.split_whitespace();
    let runs = words.next()?.parse().ok()?;
    let edges = words.skip_while(|word| *word != "cov:").nth(1);
    Some((runs, edges.and_then(|edges| edges.parse().ok())))
}

/// The file name of a failing input, from the line in which libFuzzer says where it wrote it:
/// `artifact_prefix='<folder>/'; Test unit written to <folder>/crash-<SHA-1>`. An input can
/// print such a line too, so nothing but such a name passes.
fn kept(line: &str) -> Option<&str> {
    let (_, path) = line.split_once("; Test unit written to ")?;
    let name = path.rsplit('/').next()?;
    let (kind, hash) = name.rsplit_once('-')?;
    let sha1 = hash.len() == 40 && hash.bytes().all(|byte| byte.is_ascii_hexdigit());
    (sha1 && FAILING.contains(&kind)).then_some(name)
}

/// A line without control characters other than tabs, since an input can put some into a panic
/// message that change what a terminal shows.
pub(super) fn printable(line: &str) -> String {
    line.chars().map(|c| if c.is_control() && c != '\t' { '?' } else { c }).collect()
}

/// A line as the report quotes it: printable ASCII without backticks, since an input can put
/// anything into a panic message, and no longer than [`QUOTED_CHARS`].
fn quoted(line: &str) -> String {
    let kept = line.trim().chars().map(|c| match c {
        '`' => '\'',
        ' '..='~' => c,
        _ => '?',
    });
    kept.take(QUOTED_CHARS).collect()
}

/// The report, in Markdown. `commit` is what was fuzzed.
pub(super) fn render(commit: &str, minutes: u32, outcomes: &[Outcome]) -> String {
    let count = |end: fn(&End) -> bool| outcomes.iter().filter(|o| end(&o.end)).count();
    let head = format!(
        "Fuzzed {} for {} each at {commit}: {} clean, {} failed{}.",
        crate::count(outcomes.len(), "target", "targets"),
        if minutes == 1 { "a minute".to_owned() } else { format!("{minutes} minutes") },
        count(|end| *end == End::Clean),
        count(|end| matches!(end, End::Failed(_))),
        match count(|end| *end == End::NotRun) {
            0 => String::new(),
            n => format!(", {n} not started for want of memory"),
        },
    );
    let mut lines = vec![
        head,
        String::new(),
        "| Target | Result | Inputs run | Edges reached |".to_owned(),
        "|---|---|---|---|".to_owned(),
    ];
    let number = |n: Option<u64>| n.map_or_else(|| "unknown".to_owned(), grouped);
    for Outcome { target, end, log, .. } in outcomes {
        let result = match end {
            End::Clean => "clean",
            End::Failed(Some(_)) => "**found a failing input**",
            End::Failed(None) => "**failed without a failing input**",
            End::NotRun => {
                lines.push(format!("| `{target}` | **not started** | none | none |"));
                continue;
            }
        };
        let (runs, edges) = (number(log.runs), number(log.edges));
        lines.push(format!("| `{target}` | {result} | {runs} | {edges} |"));
    }
    for outcome in outcomes {
        let End::Failed(input) = &outcome.end else {
            continue;
        };
        let target = &outcome.target;
        lines.push(String::new());
        lines.push(match input {
            Some(input) => format!("`{target}` fails on `{}`:", input.name),
            None => format!("`{target}` failed. Its log says:"),
        });
        lines.extend([String::new(), "```text".to_owned()]);
        lines.extend(outcome.log.why.iter().cloned());
        lines.push("```".to_owned());
        if let Some(input) = input {
            lines.extend(replay(outcome, input));
        }
    }
    lines.push(String::new());
    lines.join("\n")
}

/// How to replay a failing input: store it as a regression and run what fails on it. For a
/// panic that is the entry crate's replay test, which needs no cargo-fuzz. A hang, a leak, a
/// blow-up of memory or a sanitizer's finding shows only in a fuzz run, which tries the stored
/// inputs before it makes any of its own.
fn replay(outcome: &Outcome, input: &Input) -> Vec<String> {
    let target = &outcome.target;
    let Input { name, bytes } = input;
    let folder = format!("fuzz/regressions/{target}");
    let (hint, store) = if bytes.len() <= SHOWN_BYTES {
        ("", format!("echo {} | base64 --decode > {folder}/{name}", base64(bytes)))
    } else {
        (
            " The input is too long to show, so copy it from the run's files.",
            format!("cp fuzz/artifacts/{target}/{name} {folder}/"),
        )
    };
    let run = if outcome.log.panicked {
        format!("cargo xtask test -p {} fuzz_corpus", outcome.package)
    } else {
        format!("cargo xtask fuzz {target} --minutes 1")
    };
    vec![
        String::new(),
        format!("To replay it, with a last command that fails until the code is fixed:{hint}"),
        String::new(),
        "```sh".to_owned(),
        format!("mkdir -p {folder}"),
        store,
        run,
        "```".to_owned(),
    ]
}

/// `bytes` in Base64, as `base64 --decode` reads them back.
fn base64(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::new();
    for three in bytes.chunks(3) {
        let bits = (0..3).fold(0, |bits, at| {
            bits << 8 | usize::from(three.get(at).copied().unwrap_or_default())
        });
        for (at, shift) in [18, 12, 6, 0].into_iter().enumerate() {
            let digit = DIGITS.get(bits >> shift & 63).filter(|_| at <= three.len());
            text.push(char::from(digit.copied().unwrap_or(b'=')));
        }
    }
    text
}

/// `n` with a comma between thousands.
fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut text = String::new();
    for (left, digit) in (1..=digits.len()).rev().zip(digits.chars()) {
        text.push(digit);
        if left > 1 && left % 3 == 1 {
            text.push(',');
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::{End, Input, Log, Outcome, SHOWN_BYTES, base64, grouped, read_log, render};

    /// What libFuzzer and cargo-fuzz write when a target panics on an input, shortened. The
    /// slow input before it ends nothing.
    const CRASH: &str = "\
INFO: Running with entropic power schedule (0xFF, 100).
#2\tINITED cov: 12 ft: 12 corp: 1/1b exec/s: 0 rss: 40Mb
Slowest unit: 12 s:
artifact_prefix='/r/fuzz/artifacts/demo/'; Test unit written to /r/fuzz/artifacts/demo/slow-unit-0f0e0d0c0b0a09080706050403020100ffeeddcc
Base64: c2xvdw==
#4096\tpulse  cov: 512 ft: 900 corp: 88/12Kb lim: 40 exec/s: 2048 rss: 90Mb
#4177\tNEW    cov: 513 ft: 901 corp: 89/12Kb lim: 40 exec/s: 2048 rss: 90Mb L: 9/9 MS: 1 EraseBytes-

thread '<unnamed>' (4242) panicked at fuzz_targets/demo.rs:9:9:
the length `\u{1b}[31m\u{fffd}` is over the frame's end
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
==4242== ERROR: libFuzzer: deadly signal
    #0 0x55d0c0a1b2c3 in __sanitizer_print_stack_trace
SUMMARY: libFuzzer: deadly signal
artifact_prefix='/r/fuzz/artifacts/demo/'; Test unit written to /r/fuzz/artifacts/demo/crash-000102030405060708090a0b0c0d0e0f10111213
stat::number_of_executed_units: 4301
stat::average_exec_per_sec:     2048
Error: Fuzz target exited with exit status: 77
";
    const NAME: &str = "crash-000102030405060708090a0b0c0d0e0f10111213";

    fn outcome(target: &str, end: End, log: Log) -> Outcome {
        Outcome { target: target.to_owned(), package: "eileen-demo".to_owned(), end, log }
    }

    fn input(name: &str, bytes: &[u8]) -> End {
        End::Failed(Some(Input { name: name.to_owned(), bytes: bytes.to_vec() }))
    }

    #[test]
    fn a_log_gives_the_last_status_the_failing_input_and_the_reason() {
        let log = read_log(CRASH);
        assert_eq!((log.runs, log.edges), (Some(4_301), Some(513)), "not the stack trace's `#0`");
        assert_eq!(log.input.as_deref(), Some(NAME), "not the slow one");
        assert!(log.panicked);
        assert_eq!(
            log.why,
            [
                "thread '<unnamed>' (4242) panicked at fuzz_targets/demo.rs:9:9:",
                "the length '?[31m?' is over the frame's end",
                "==4242== ERROR: libFuzzer: deadly signal",
            ],
            "printable, and with nothing that could end the report's code block"
        );
        let stopped = read_log("#1024\tpulse  cov: 7 ft: 9\nxtask: demo failed (stopped)\n");
        assert_eq!((stopped.runs, stopped.edges), (Some(1_024), Some(7)), "no closing count");
        assert_eq!(stopped.why.last().map(String::as_str), Some("xtask: demo failed (stopped)"));
        let unbuilt = read_log("error[E0425]: no `x`\n\nError: failed to build fuzz script\n");
        assert_eq!((unbuilt.runs, unbuilt.edges, unbuilt.panicked), (None, None, false));
        assert_eq!(unbuilt.why, ["error[E0425]: no 'x'", "Error: failed to build fuzz script"]);
        let capped = read_log(&format!("ERROR: {}", "x".repeat(5_000)));
        assert_eq!(capped.why[0].len(), super::QUOTED_CHARS, "one line cannot fill the report");
        assert_eq!(read_log(""), Log::default());
    }

    #[test]
    fn only_libfuzzers_own_names_are_a_failing_input() {
        let line = |name: &str| format!("artifact_prefix='a/'; Test unit written to a/{name}\n");
        for kind in ["crash", "leak", "oom", "timeout"] {
            let name = NAME.replace("crash", kind);
            assert_eq!(read_log(&line(&name)).input, Some(name), "{kind}");
        }
        let made_up = [
            NAME.replace("crash", "slow-unit"),
            NAME.replace("crash", "minimized-from"),
            NAME.replace("crash-", ""),
            "crash-0102; rm -rf ~".to_owned(),
            format!("{NAME}/.."),
            format!("{NAME} "),
        ];
        for name in made_up {
            assert_eq!(read_log(&line(&name)).input, None, "`{name}`");
        }
    }

    #[test]
    fn a_report_says_what_clean_stands_for_and_how_to_replay_a_failure() {
        let clean = Log { runs: Some(1_234_567), edges: Some(4_098), ..Log::default() };
        let unbuilt = read_log("Error: failed to build fuzz script\n");
        let outcomes = [
            outcome("hud_line", End::Clean, clean),
            outcome("demo", input(NAME, b"\x1b[31m\xff"), read_log(CRASH)),
            outcome("sim", End::Failed(None), unbuilt),
        ];
        let expected = "\
Fuzzed 3 targets for 10 minutes each at `db4640902fd7`: 1 clean, 2 failed.

| Target | Result | Inputs run | Edges reached |
|---|---|---|---|
| `hud_line` | clean | 1,234,567 | 4,098 |
| `demo` | **found a failing input** | 4,301 | 513 |
| `sim` | **failed without a failing input** | unknown | unknown |

`demo` fails on `crash-000102030405060708090a0b0c0d0e0f10111213`:

```text
thread '<unnamed>' (4242) panicked at fuzz_targets/demo.rs:9:9:
the length '?[31m?' is over the frame's end
==4242== ERROR: libFuzzer: deadly signal
```

To replay it, with a last command that fails until the code is fixed:

```sh
mkdir -p fuzz/regressions/demo
echo G1szMW3/ | base64 --decode > \
fuzz/regressions/demo/crash-000102030405060708090a0b0c0d0e0f10111213
cargo xtask test -p eileen-demo fuzz_corpus
```

`sim` failed. Its log says:

```text
Error: failed to build fuzz script
```
";
        assert_eq!(render("`db4640902fd7`", 10, &outcomes), expected);
    }

    #[test]
    fn a_target_that_never_started_is_not_clean() {
        let outcomes = [
            outcome("hud_line", End::Clean, Log::default()),
            outcome("sim", End::NotRun, Log::default()),
        ];
        let report = render("`db4640902fd7`", 1, &outcomes);
        let head = "Fuzzed 2 targets for a minute each at `db4640902fd7`: 1 clean, 0 failed, 1 \
                    not started for want of memory.\n";
        assert!(report.starts_with(head), "{report}");
        assert!(report.contains("\n| `sim` | **not started** | none | none |\n"), "{report}");
    }

    #[test]
    fn the_commands_fail_on_what_was_found() {
        let hang = NAME.replace("crash", "timeout");
        let panicked = Log { panicked: true, ..Log::default() };
        let test = "\ncargo xtask test -p eileen-demo fuzz_corpus\n";
        let fuzz = "\ncargo xtask fuzz demo --minutes 1\n";
        for (name, log, command) in [
            (NAME, panicked, test),
            // An address sanitizer's finding, which the replay test would run without it.
            (NAME, Log::default(), fuzz),
            (&hang, Log::default(), fuzz),
        ] {
            let report = render("`0`", 1, &[outcome("demo", input(name, b"x"), log)]);
            assert!(report.contains(command), "{name}: {report}");
        }
        let long = vec![b'x'; SHOWN_BYTES + 1];
        let report = render("`0`", 1, &[outcome("demo", input(NAME, &long), Log::default())]);
        let copy = format!("\ncp fuzz/artifacts/demo/{NAME} fuzz/regressions/demo/\n");
        assert!(report.contains(&copy) && report.contains("too long to show"), "{report}");
    }

    #[test]
    fn base64_is_the_standard_alphabet_with_padding() {
        // The test vectors of RFC 4648, section 10, then every digit once.
        let vectors = [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ];
        for (bytes, text) in vectors {
            assert_eq!(base64(bytes.as_bytes()), text);
        }
        let digits = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let every: Vec<u8> = (0..64_u32)
            .collect::<Vec<_>>()
            .chunks(4)
            .flat_map(|four| {
                let bits = four.iter().fold(0, |bits, digit| bits << 6 | digit);
                bits.to_be_bytes()[1..].to_vec()
            })
            .collect();
        assert_eq!(base64(&every), digits);
    }

    #[test]
    fn nothing_printed_can_steer_a_terminal() {
        let line = "\u{1b}[2Jgone\u{9b}31m\r#12\tcov: ─ é";
        assert_eq!(super::printable(line), "?[2Jgone?31m?#12\tcov: ─ é");
    }

    #[test]
    fn thousands_are_grouped() {
        for (n, text) in [(0, "0"), (999, "999"), (1_000, "1,000"), (1_234_567, "1,234,567")] {
            assert_eq!(grouped(n), text);
        }
    }
}
