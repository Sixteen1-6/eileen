//! The report over machine roots in a temporary folder: empty, holding the owner's-shape
//! fixture's facts with a plan and benchmarks, and holding damaged or hostile files.

use std::path::{Path, PathBuf};

use eileen_contracts::ids::{Personal, Untrusted, WallTime};
use eileen_contracts::machine::{
    BenchConditions, BenchKind, BenchResult, FitChoice, FitPause, FitReason, FitSource, FitValue,
    MachineBench, MachineClass, MachinePlan, PLAN_VERSION, PauseCause, Precision, StagedFeature,
    StagedState, UsualMemory,
};
use eileen_platform::FixtureMachine;

use super::{clean, report, thousands, when};
use crate::machine::{BENCH_FILE, FACTS_FILE, PLAN_FILE};

/// 2026-10-26T00:00:00Z, the fixture week's end, µs.
const WEEK_END_US: i64 = 1_792_972_800_000_000;
/// One minute, µs.
const MINUTE_US: i64 = 60_000_000;

fn root(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("eileen-doctor-{}-{name}", std::process::id()));
    drop(std::fs::remove_dir_all(&dir));
    std::fs::create_dir_all(dir.join("machine")).unwrap();
    dir
}

fn write(root: &Path, relative: &str, bytes: impl AsRef<[u8]>) {
    std::fs::write(root.join(relative), bytes).unwrap();
}

fn choice(key: &str, value: FitValue, source: FitSource, fits: bool, sentence: &str) -> FitChoice {
    FitChoice {
        key: key.to_owned(),
        value,
        source,
        fits,
        reason: FitReason::Default,
        sentence: sentence.to_owned(),
    }
}

fn plan() -> MachinePlan {
    MachinePlan {
        v: PLAN_VERSION,
        at: WallTime(WEEK_END_US + MINUTE_US),
        class: MachineClass::Tight,
        usual: UsualMemory {
            hours: 168,
            available_mb: 800,
            plan_items_mb: 1_000,
            headroom_p10_mb: 5_500,
        },
        reserve_mb: 1_500,
        budget_mb: -200,
        choices: vec![
            choice(
                "routing.hot_spare",
                FitValue::Bool(false),
                FitSource::Auto,
                true,
                "The spare brain is off, since the budget is short of it.",
            ),
            choice(
                "speech.asr",
                FitValue::Engine("nemotron".to_owned()),
                FitSource::Override,
                false,
                "You chose Nemotron.",
            ),
            choice(
                "tts.precision",
                FitValue::Precision(Precision::Int8),
                FitSource::Auto,
                true,
                "",
            ),
            choice("tts.threads", FitValue::Count(2), FitSource::Override, true, "You chose 2."),
            choice("memory.cache_mb", FitValue::Mb(1_200), FitSource::Auto, true, "The default."),
        ],
        staged: vec![StagedFeature {
            feature: "speaker_check".to_owned(),
            state: StagedState::OnDemand,
            sentence: "The speaker check runs when you ask.".to_owned(),
        }],
        paused: vec![FitPause {
            key: "voice.clone".to_owned(),
            cause: PauseCause::MemoryLow {
                largest: Some((Personal::new("Private Browser".to_owned()), 2_400)),
            },
            since: WallTime(WEEK_END_US + 2 * MINUTE_US),
        }],
        summary: "This PC is tight on memory, so Eileen runs one brain and no spare.".to_owned(),
    }
}

fn bench(at_minute: i64, kind: BenchKind, result: BenchResult) -> String {
    let bench = MachineBench {
        at: WallTime(WEEK_END_US + at_minute * MINUTE_US),
        kind,
        took_ms: 1_250,
        conditions: BenchConditions {
            available_mb: 2_500,
            cpu_busy_pct: 12,
            on_battery: false,
            eileen_version: "0.1.0".to_owned(),
        },
        result,
    };
    serde_json::to_string(&bench).unwrap()
}

fn failed() -> BenchResult {
    BenchResult::Failed { reason: "the model file is empty".to_owned() }
}

#[test]
fn a_machine_root_with_no_files_says_what_is_missing() {
    let root = root("empty");
    let expected = [
        "Facts: none yet. Eileen writes them each time it starts on this PC.",
        "",
        "Plan: none yet. Eileen writes one once it has planned for this PC.",
        "",
        "Benchmarks: none yet.",
        "",
    ];
    assert_eq!(report(&root), expected.join("\n"), "one sentence per missing file");
    drop(std::fs::remove_dir_all(&root));
}

/// The owner's-shape fixture's facts, as the report gives them.
const FACTS_LINES: &[&str] = &[
    "Facts, read 2026-10-26 00:00 UTC in 140 ms",
    "  System: Windows, build 26200.6899",
    "  Memory: 15,700 MB, commit limit 25,000 MB",
    concat!(
        "  Processor: Fixture mobile processor, 6 performance and 10 efficient cores, Intel, ",
        "16 cores and 22 logical processors, 6 for performance",
    ),
    "  Core classes, fastest first: 6 cores (12 logical), 10 cores (10 logical)",
    "  Instruction sets for int8 inference: AVX2, AVX-VNNI",
    concat!(
        "  Adapters: Fixture integrated GPU (integrated GPU, 128 MB of its own, 7,850 MB ",
        "shared, driver 32.0.101.6079); Fixture NPU (NPU, 0 MB of its own, 7,850 MB shared, ",
        "driver 32.0.100.3104)",
    ),
    "  Execution providers: CPUExecutionProvider",
    "  Data volume: solid-state, 342,000 MB free of 951,000 MB",
    "  Power: on mains, with a battery, battery saver off",
    "  Capture: microphone (built in, 48,000 Hz, 2 channels, the default)",
    "  Playback: speakers (built in, 48,000 Hz, 2 channels, the default)",
    "  Echo reference (loopback): opened",
    "  Monitors: 1",
];

/// [`plan`], as the report gives it.
const PLAN_LINES: &[&str] = &[
    "Plan, made 2026-10-26 00:01 UTC: tight",
    "  This PC is tight on memory, so Eileen runs one brain and no spare.",
    concat!(
        "  Memory, usually (over 168 hours): 800 MB free, 1,000 MB held by Eileen's own extras, ",
        "commit headroom 5,500 MB",
    ),
    "  Budget: -200 MB after the reserve of 1,500 MB",
    concat!(
        "  routing.hot_spare = off (automatic). The spare brain is off, since the budget is ",
        "short of it.",
    ),
    "  speech.asr = nemotron (yours, and the budget does not cover it). You chose Nemotron.",
    "  tts.precision = int8 (automatic). Nothing on this PC changes the default.",
    "  tts.threads = 2 (yours). You chose 2.",
    "  memory.cache_mb = 1,200 MB (automatic). The default.",
    "  speaker_check: on request. The speaker check runs when you ask.",
    concat!(
        "  voice.clone paused since 2026-10-26 00:02 UTC: available memory stayed under the ",
        "reserve; the largest other program held 2,400 MB",
    ),
];

/// The newest benchmark of each kind written in the full test.
const BENCH_LINES: &[&str] = &[
    "Benchmarks, the newest of each",
    concat!(
        "  Voice activity detection: 12.5% of one core, 2026-10-26 00:02 UTC in 1,250 ms ",
        "(2,500 MB free, CPU 12% busy, on mains, Eileen 0.1.0)",
    ),
    concat!(
        "  Recognizer nemotron on 4 threads: real-time factor 0.087, first 240 ms, tail 180 ",
        "ms, 2026-10-26 00:02 UTC in 1,250 ms (2,500 MB free, CPU 12% busy, on mains, ",
        "Eileen 0.1.0)",
    ),
    concat!(
        "  Embedding model minilm: failed, the model file is empty, 2026-10-26 00:04 UTC in ",
        "1,250 ms (2,500 MB free, CPU 12% busy, on mains, Eileen 0.1.0)",
    ),
    concat!(
        "  Disk read: 1,850 MB/s, 2026-10-26 00:03 UTC in 1,250 ms (2,500 MB free, CPU 12% ",
        "busy, on mains, Eileen 0.1.0)",
    ),
];

#[test]
fn the_report_gives_the_facts_the_plan_with_its_reasons_and_the_newest_benchmarks() {
    let root = root("full");
    let fixture = FixtureMachine::owners_shape();
    write(&root, FACTS_FILE, toml::to_string(&fixture.facts).unwrap());
    write(&root, PLAN_FILE, toml::to_string(&plan()).unwrap());
    let asr = BenchKind::Asr { engine: "nemotron".to_owned(), threads: 4 };
    let lines = [
        bench(3, BenchKind::DiskRead, BenchResult::Read { mb_s: 1_850 }),
        bench(1, BenchKind::DiskRead, BenchResult::Read { mb_s: 90 }),
        "not a result".to_owned(),
        bench(2, asr, BenchResult::Speech { rtf_per_mille: 87, first_ms: 240, tail_ms: 180 }),
        bench(2, BenchKind::Vad, BenchResult::Cpu { per_mille_of_core: 125 }),
        bench(4, BenchKind::Embed { model: "minilm".to_owned() }, failed()),
    ];
    write(&root, BENCH_FILE, lines.join("\n"));
    let expected = [FACTS_LINES, &[""], PLAN_LINES, &[""], BENCH_LINES, &[""]].concat();
    let text = report(&root);
    assert_eq!(text, expected.join("\n"), "the facts, the plan's rows and the newest of each kind");
    for personal in ["Fixture microphone array", "Fixture speakers", "Private Browser"] {
        assert!(!text.contains(personal), "{personal:?} is personal and left out");
    }
    drop(std::fs::remove_dir_all(&root));
}

#[test]
fn damaged_files_are_named_without_quoting_them() {
    let root = root("damaged");
    write(&root, FACTS_FILE, "memory_total_mb = \"a secret the parser would quote\"\n");
    write(&root, PLAN_FILE, b"\xff\xfe not text");
    write(&root, BENCH_FILE, vec![b'x'; 1024 * 1024 + 1]);
    let expected = [
        "Facts: machine/facts.toml does not parse. Eileen rewrites it at its next start.",
        "",
        "Plan: machine/plan.toml is not text. Eileen writes it again when it next plans.",
        "",
        "Benchmarks: machine/bench.jsonl is larger than 1 MB.",
        "",
    ];
    let text = report(&root);
    assert_eq!(text, expected.join("\n"), "each file named with what is wrong");
    assert!(!text.contains("secret"), "nothing of the file is quoted");

    let mut later = plan();
    later.v = PLAN_VERSION + 1;
    write(&root, PLAN_FILE, toml::to_string(&later).unwrap());
    write(&root, BENCH_FILE, "not a result\n");
    let text = report(&root);
    let format = format!(
        "Plan: machine/plan.toml is in plan format {}, and this Eileen reads format 1. Eileen \
         writes it again when it next plans.\n",
        PLAN_VERSION + 1
    );
    assert!(text.contains(&format), "a plan from another version says so: {text}");
    assert!(text.ends_with("Benchmarks: none readable yet.\n"), "no readable line: {text}");

    std::fs::remove_file(root.join(FACTS_FILE)).unwrap();
    std::fs::create_dir_all(root.join(FACTS_FILE)).unwrap();
    let text = report(&root);
    let folder = "Facts: machine/facts.toml is not a regular file. Eileen rewrites it at its next";
    assert!(text.starts_with(folder), "only a regular file is opened: {text}");
    drop(std::fs::remove_dir_all(&root));
}

#[test]
fn text_from_every_file_is_cleaned_and_bounded() {
    let root = root("hostile");
    let mut facts = FixtureMachine::owners_shape().facts;
    let hostile = "Evil\u{1b}[2J CPU\u{202e}\nnext\u{2028}line\u{61c}\u{e0041}\u{9b}31m end";
    facts.cpu.name = Untrusted::new(hostile.to_owned());
    facts.os_build = "9".repeat(200);
    write(&root, FACTS_FILE, toml::to_string(&facts).unwrap());
    let mut plan = plan();
    plan.choices[0].sentence = "Off.\u{1b}]0;a title\u{7}\r\nForged line".to_owned();
    write(&root, PLAN_FILE, toml::to_string(&plan).unwrap());
    let mut engine = bench(1, BenchKind::Embed { model: "mini\u{202e}lm".to_owned() }, failed());
    engine = engine.replace("0.1.0", "0.1\\n0");
    write(&root, BENCH_FILE, engine);
    let text = report(&root);
    let processor = "  Processor: Evil[2J CPU next line31m end, Intel, 16 cores";
    assert!(text.contains(processor), "escapes, direction and tags removed: {text}");
    let build = format!("  System: Windows, build {}...\n", "9".repeat(120));
    assert!(text.contains(&build), "cut at 120 characters: {text}");
    let sentence = "  routing.hot_spare = off (automatic). Off.]0;a title Forged line\n";
    assert!(text.contains(sentence), "a plan's sentence stays on its line: {text}");
    assert!(text.contains("  Embedding model minilm: failed, "), "a benchmark's engine: {text}");
    assert!(text.contains(", Eileen 0.1 0)\n"), "a benchmark's version: {text}");
    let unsafe_chars = ['\u{1b}', '\u{7}', '\u{9b}', '\u{202e}', '\u{2028}', '\u{61c}', '\r'];
    assert!(!text.contains(unsafe_chars), "nothing that moves or hides text: {text:?}");
    assert_eq!(clean("plain"), "plain", "plain text is unchanged");
    drop(std::fs::remove_dir_all(&root));
}

#[test]
fn numbers_and_times_read_plainly() {
    let grouped: Vec<String> = [0, 999, 1_000, 25_000, 1_234_567].map(thousands).into();
    assert_eq!(grouped, ["0", "999", "1,000", "25,000", "1,234,567"], "groups of three");
    assert_eq!(when(WallTime(WEEK_END_US)), "2026-10-26 00:00 UTC", "midnight");
    assert_eq!(when(WallTime(WEEK_END_US - MINUTE_US)), "2026-10-25 23:59 UTC", "a minute before");
    assert_eq!(when(WallTime(-MINUTE_US)), "1969-12-31 23:59 UTC", "before the epoch");
}
