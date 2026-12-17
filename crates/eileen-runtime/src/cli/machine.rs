//! `eileen doctor machine` (BUILD.md sections 2.16 and 3.5): the machine profile's facts, the
//! plan with its reasons and the last result of each benchmark, read from the files the
//! machine profile keeps under the machine root (`machine/facts.toml`, `machine/plan.toml` and
//! `machine/bench.jsonl`). The machine profile rewrites the facts with each change and the plan
//! with each `MachineCmd::WritePlan`, so once `eileen run` wires it and the core plans, the one
//! report serves with Eileen running and with it stopped, with no connection to it.
//!
//! Any program of the user can write those files, so each string printed from them goes
//! through `eileen_contracts::desktop::sanitize` (control, direction and invisible characters
//! removed, line breaks made spaces) and stops at 120 characters, only a regular file of at most
//! 1 MB is read, and a parser's message, which can quote the file, is never printed. Names
//! marked `Personal` (the audio endpoints, another program) are left out, because a report is
//! often pasted into a bug report.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Read as _, Write as _};
use std::path::Path;

use eileen_buildguard::samples::Store;
use eileen_contracts::connectors::Platform;
use eileen_contracts::desktop::sanitize;
use eileen_contracts::ids::WallTime;
use eileen_contracts::machine::{
    AdapterFacts, AdapterKind, AudioFacts, BenchKind, BenchResult, CpuFacts, CpuFeature, CpuVendor,
    DiskMedia, EndpointBus, EndpointFacts, EndpointForm, FitChoice, FitPause, FitReason, FitSource,
    FitValue, MachineBench, MachineClass, MachineFacts, MachinePlan, PLAN_VERSION, PauseCause,
    Precision, StagedState,
};

use super::CliError;
use crate::machine::{BENCH_FILE, FACTS_FILE, PLAN_FILE};

#[cfg(test)]
mod tests;

/// The most of each file that is read.
const FILE_MOST: u64 = 1024 * 1024;
/// The most characters of one string from a file that are printed.
const TEXT_MOST: usize = 120;
/// What a file that does not parse is, in the report.
const DOES_NOT_PARSE: &str = "does not parse";

/// Prints the report for the real machine root. `--bench` runs the speech process's
/// benchmarks, which `eileen-speech.exe bench` does not offer yet.
pub(super) fn show(bench: bool) -> Result<(), CliError> {
    if bench {
        return Err(CliError::NotBuiltInSpeech { command: "eileen doctor machine --bench" });
    }
    // The error names only the variables that are not set, never a path.
    let store = Store::machine().map_err(|error| CliError::NoMachineRoot(error.to_string()))?;
    let text = report(store.root());
    io::stdout().lock().write_all(text.as_bytes()).map_err(|e| CliError::DoctorOutput(e.kind()))
}

/// The report for the machine root `root`, one line each, ending in a newline.
pub(crate) fn report(root: &Path) -> String {
    let mut lines = Vec::new();
    let facts = read(&root.join(FACTS_FILE))
        .parsed(|text| toml::from_str(text).map_err(|_| DOES_NOT_PARSE.to_owned()));
    facts_part(&mut lines, facts);
    lines.push(String::new());
    let plan = read(&root.join(PLAN_FILE)).parsed(plan_from);
    plan_part(&mut lines, plan);
    lines.push(String::new());
    bench_part(&mut lines, read(&root.join(BENCH_FILE)));
    let mut text = lines.join("\n");
    text.push('\n');
    text
}

/// What reading one of the files gave.
enum Found<T> {
    /// The file is not there.
    Missing,
    /// It is there and could not be used: why, in words that never quote it.
    Unusable(String),
    /// What it holds.
    Read(T),
}

impl Found<Vec<u8>> {
    /// The file's text parsed by `parse`, which says why it could not be used.
    fn parsed<T>(self, parse: impl FnOnce(&str) -> Result<T, String>) -> Found<T> {
        match self {
            Self::Missing => Found::Missing,
            Self::Unusable(why) => Found::Unusable(why),
            Self::Read(bytes) => match std::str::from_utf8(&bytes) {
                Ok(text) => parse(text).map_or_else(Found::Unusable, Found::Read),
                Err(_) => Found::Unusable("is not text".to_owned()),
            },
        }
    }
}

/// Reads at most [`FILE_MOST`] of `path`, if it is a regular file: opening a named pipe there
/// would wait for a writer with no deadline.
fn read(path: &Path) -> Found<Vec<u8>> {
    let unusable = |why: &str| Found::Unusable(why.to_owned());
    match std::fs::metadata(path) {
        Ok(metadata) if metadata.is_file() => {}
        Ok(_) => return unusable("is not a regular file"),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Found::Missing,
        Err(_) => return unusable("could not be read"),
    }
    let Ok(file) = File::open(path) else { return unusable("could not be read") };
    let mut bytes = Vec::new();
    let most = usize::try_from(FILE_MOST).unwrap_or(usize::MAX);
    match file.take(FILE_MOST.saturating_add(1)).read_to_end(&mut bytes) {
        Ok(read) if read > most => unusable("is larger than 1 MB"),
        Ok(_) => Found::Read(bytes),
        Err(_) => unusable("could not be read"),
    }
}

/// The plan in `text`, read for its format version first, so a plan from another version says
/// so rather than failing to parse.
fn plan_from(text: &str) -> Result<MachinePlan, String> {
    let version = toml::from_str::<toml::Table>(text)
        .ok()
        .and_then(|table| table.get("v").and_then(toml::Value::as_integer));
    match version {
        Some(v) if v == i64::from(PLAN_VERSION) => {}
        Some(v) => {
            return Err(format!(
                "is in plan format {v}, and this Eileen reads format {PLAN_VERSION}"
            ));
        }
        None => return Err(DOES_NOT_PARSE.to_owned()),
    }
    toml::from_str(text).map_err(|_| DOES_NOT_PARSE.to_owned())
}

/// The facts, in plain words.
fn facts_part(lines: &mut Vec<String>, found: Found<MachineFacts>) {
    let facts = match found {
        Found::Missing => {
            lines
                .push("Facts: none yet. Eileen writes them each time it starts on this PC.".into());
            return;
        }
        Found::Unusable(why) => {
            lines.push(format!("Facts: {FACTS_FILE} {why}. Eileen rewrites it at its next start."));
            return;
        }
        Found::Read(facts) => facts,
    };
    lines.push(format!("Facts, read {} in {} ms", when(facts.read_at), facts.probe_ms));
    lines.push(format!("  System: {}, build {}", platform(facts.os), clean(&facts.os_build)));
    lines.push(format!(
        "  Memory: {}, commit limit {}",
        mb(facts.memory_total_mb.into()),
        mb(facts.commit_limit_mb.into())
    ));
    processor(lines, &facts.cpu);
    let adapters: Vec<String> = facts.adapters.iter().map(adapter).collect();
    lines.push(format!("  Adapters: {}", listed(&adapters)));
    let providers: Vec<String> = facts.execution_providers.iter().map(|name| clean(name)).collect();
    lines.push(format!(
        "  Execution providers: {}",
        if providers.is_empty() { "not reported yet".to_owned() } else { providers.join(", ") }
    ));
    let disk = &facts.disk;
    lines.push(format!(
        "  Data volume: {}, {} free of {}",
        media(disk.media),
        mb(disk.data_free_mb),
        mb(disk.data_total_mb)
    ));
    let power = facts.power;
    let source = match (power.has_battery, power.on_battery) {
        (_, true) => "on battery",
        (true, false) => "on mains, with a battery",
        (false, false) => "on mains, no battery",
    };
    let saver = if power.battery_saver { "on" } else { "off" };
    lines.push(format!("  Power: {source}, battery saver {saver}"));
    audio(lines, &facts.audio);
    lines.push(format!("  Monitors: {}", facts.monitors));
    if !facts.degraded.is_empty() {
        let degraded: Vec<String> = facts.degraded.iter().map(|name| clean(name)).collect();
        lines.push(format!("  Not read: {}", degraded.join(", ")));
    }
}

/// The processor: name, maker, cores by efficiency class and instruction sets.
fn processor(lines: &mut Vec<String>, cpu: &CpuFacts) {
    lines.push(format!(
        "  Processor: {}, {}, {} cores and {} logical processors, {} for performance",
        clean(cpu.name.get()),
        vendor(cpu.vendor),
        cpu.physical,
        cpu.logical,
        cpu.performance_cores(),
    ));
    let mut classes = cpu.classes.clone();
    classes.sort_by_key(|class| std::cmp::Reverse(class.efficiency_class));
    let classes: Vec<String> = classes
        .iter()
        .map(|class| format!("{} cores ({} logical)", class.physical, class.logical))
        .collect();
    lines.push(format!(
        "  Core classes, fastest first: {}",
        if classes.is_empty() { "not read".to_owned() } else { classes.join(", ") }
    ));
    let features: Vec<&str> = cpu.features.iter().map(|feature| feature_name(*feature)).collect();
    lines.push(format!(
        "  Instruction sets for int8 inference: {}",
        if features.is_empty() { "none".to_owned() } else { features.join(", ") }
    ));
}

/// The audio endpoints by form and connection, never by name.
fn audio(lines: &mut Vec<String>, audio: &AudioFacts) {
    let side = |endpoints: &[EndpointFacts], default: Option<u8>| {
        let each: Vec<String> = endpoints
            .iter()
            .enumerate()
            .map(|(index, endpoint)| {
                let default = default.is_some_and(|chosen| usize::from(chosen) == index);
                format!(
                    "{} ({}, {} Hz, {} channels{})",
                    form(endpoint.form),
                    bus(endpoint.bus),
                    thousands(endpoint.mix_hz.into()),
                    endpoint.channels,
                    if default { ", the default" } else { "" },
                )
            })
            .collect();
        if each.is_empty() { "none reported".to_owned() } else { each.join("; ") }
    };
    lines.push(format!("  Capture: {}", side(&audio.capture, audio.default_capture)));
    lines.push(format!("  Playback: {}", side(&audio.render, audio.default_render)));
    let loopback = if audio.loopback { "opened" } else { "not opened" };
    lines.push(format!("  Echo reference (loopback): {loopback}"));
}

/// The plan: its class, summary and budget, then each row with its value and reason.
fn plan_part(lines: &mut Vec<String>, found: Found<MachinePlan>) {
    let plan = match found {
        Found::Missing => {
            lines.push("Plan: none yet. Eileen writes one once it has planned for this PC.".into());
            return;
        }
        Found::Unusable(why) => {
            lines.push(format!(
                "Plan: {PLAN_FILE} {why}. Eileen writes it again when it next plans."
            ));
            return;
        }
        Found::Read(plan) => plan,
    };
    lines.push(format!("Plan, made {}: {}", when(plan.at), class(plan.class)));
    lines.push(format!("  {}", clean(&plan.summary)));
    let usual = plan.usual;
    let over = match usual.hours {
        0 => "from the first minute after start".to_owned(),
        1 => "over 1 hour".to_owned(),
        hours => format!("over {hours} hours"),
    };
    lines.push(format!(
        "  Memory, usually ({over}): {} free, {} held by Eileen's own extras, commit headroom {}",
        mb(usual.available_mb.into()),
        mb(usual.plan_items_mb.into()),
        mb(usual.headroom_p10_mb.into()),
    ));
    lines.push(format!(
        "  Budget: {} after the reserve of {}",
        signed_mb(plan.budget_mb),
        mb(plan.reserve_mb.into())
    ));
    for choice in &plan.choices {
        lines.push(format!("  {}", choice_line(choice)));
    }
    for staged in &plan.staged {
        lines.push(format!(
            "  {}: {}. {}",
            clean(&staged.feature),
            staged_state(staged.state),
            clean(&staged.sentence)
        ));
    }
    for pause in &plan.paused {
        lines.push(format!("  {}", pause_line(pause)));
    }
}

/// One row of the plan.
fn choice_line(choice: &FitChoice) -> String {
    let value = match &choice.value {
        FitValue::Bool(true) => "on".to_owned(),
        FitValue::Bool(false) => "off".to_owned(),
        FitValue::Count(count) => count.to_string(),
        FitValue::Engine(engine) => clean(engine),
        FitValue::Precision(precision) => precision_name(*precision).to_owned(),
        FitValue::Mb(size) => mb((*size).into()),
    };
    let source = match (choice.source, choice.fits) {
        (FitSource::Auto, _) => "automatic",
        (FitSource::Override, true) => "yours",
        (FitSource::Override, false) => "yours, and the budget does not cover it",
    };
    let mut sentence = clean(&choice.sentence);
    if sentence.is_empty() {
        sentence = reason(&choice.reason);
    }
    format!("{} = {value} ({source}). {sentence}", clean(&choice.key))
}

/// A row's reason in words, for a row whose sentence is missing.
fn reason(reason: &FitReason) -> String {
    match reason {
        FitReason::Budget { cost_mb, left_mb } => format!(
            "It costs {}, leaving {} of the budget.",
            mb((*cost_mb).into()),
            signed_mb(*left_mb)
        ),
        FitReason::Measured { kind, result } => {
            format!("Measured here: {}, {}.", kind_name(kind), measured(result))
        }
        FitReason::Cores { performance } => format!("This PC has {performance} performance cores."),
        FitReason::Disk { free_mb } => {
            format!("The data volume has {} free.", mb(*free_mb))
        }
        FitReason::BatterySaver => "Battery saver is on.".to_owned(),
        FitReason::NotAdopted { by } => format!("Not adopted by {}.", clean(by)),
        FitReason::UserChose => "You set it.".to_owned(),
        FitReason::HeldBack => "Held back: admission keeps it from starting.".to_owned(),
        FitReason::Default => "Nothing on this PC changes the default.".to_owned(),
    }
}

/// An item the live re-check let go. The largest program's name is personal and left out.
fn pause_line(pause: &FitPause) -> String {
    let cause = match &pause.cause {
        PauseCause::MemoryLow { largest: Some((_, working_mb)) } => format!(
            "available memory stayed under the reserve; the largest other program held {}",
            mb((*working_mb).into())
        ),
        PauseCause::MemoryLow { largest: None } => {
            "available memory stayed under the reserve".to_owned()
        }
        PauseCause::Paging { kb_s } => {
            format!("paging stayed at {} KB/s", thousands((*kb_s).into()))
        }
        PauseCause::BatterySaver => "battery saver is on".to_owned(),
    };
    format!("{} paused since {}: {cause}", clean(&pause.key), when(pause.since))
}

/// The newest result of each kind, in the order of section 2.16's table.
fn bench_part(lines: &mut Vec<String>, found: Found<Vec<u8>>) {
    let bytes = match found {
        Found::Missing => {
            lines.push("Benchmarks: none yet.".to_owned());
            return;
        }
        Found::Unusable(why) => {
            lines.push(format!("Benchmarks: {BENCH_FILE} {why}."));
            return;
        }
        Found::Read(bytes) => bytes,
    };
    let mut newest: BTreeMap<KindKey, MachineBench> = BTreeMap::new();
    for line in bytes.split(|&byte| byte == b'\n') {
        let Ok(bench) = serde_json::from_slice::<MachineBench>(line) else { continue };
        let key = kind_key(&bench.kind);
        if newest.get(&key).is_none_or(|kept| kept.at <= bench.at) {
            newest.insert(key, bench);
        }
    }
    if newest.is_empty() {
        lines.push("Benchmarks: none readable yet.".to_owned());
        return;
    }
    lines.push("Benchmarks, the newest of each".to_owned());
    for bench in newest.into_values() {
        let conditions = &bench.conditions;
        lines.push(format!(
            "  {}: {}, {} in {} ms ({} free, CPU {}% busy, {}, Eileen {})",
            kind_name(&bench.kind),
            measured(&bench.result),
            when(bench.at),
            thousands(bench.took_ms.into()),
            mb(conditions.available_mb.into()),
            conditions.cpu_busy_pct,
            if conditions.on_battery { "on battery" } else { "on mains" },
            clean(&conditions.eileen_version),
        ));
    }
}

/// A kind's place in section 2.16's table, then its engine, threads and precision.
type KindKey = (u8, String, u8, u8);

/// The [`KindKey`] of `kind`.
fn kind_key(kind: &BenchKind) -> KindKey {
    match kind {
        BenchKind::Vad => (0, String::new(), 0, 0),
        BenchKind::Asr { engine, threads } => (1, engine.clone(), *threads, 0),
        BenchKind::Tts { engine, precision, threads } => {
            (2, engine.clone(), *threads, precision_rank(*precision))
        }
        BenchKind::CloneTtfa { engine } => (3, engine.clone(), 0, 0),
        BenchKind::Embed { model } => (4, model.clone(), 0, 0),
        BenchKind::DiskRead => (5, String::new(), 0, 0),
    }
}

/// A kind in words, with its engine and threads.
fn kind_name(kind: &BenchKind) -> String {
    match kind {
        BenchKind::Vad => "Voice activity detection".to_owned(),
        BenchKind::Asr { engine, threads } => {
            format!("Recognizer {} on {threads} threads", clean(engine))
        }
        BenchKind::Tts { engine, precision, threads } => format!(
            "Voice {} at {} on {threads} threads",
            clean(engine),
            precision_name(*precision)
        ),
        BenchKind::CloneTtfa { engine } => format!("Voice cloning {}", clean(engine)),
        BenchKind::Embed { model } => format!("Embedding model {}", clean(model)),
        BenchKind::DiskRead => "Disk read".to_owned(),
    }
}

/// What a benchmark measured, in words.
fn measured(result: &BenchResult) -> String {
    match result {
        BenchResult::Cpu { per_mille_of_core } => {
            format!("{}.{}% of one core", per_mille_of_core / 10, per_mille_of_core % 10)
        }
        BenchResult::Speech { rtf_per_mille, first_ms, tail_ms } => format!(
            "real-time factor {}.{:03}, first {} ms, tail {} ms",
            rtf_per_mille / 1_000,
            rtf_per_mille % 1_000,
            thousands((*first_ms).into()),
            thousands((*tail_ms).into())
        ),
        BenchResult::Latency { p50_ms, p95_ms } => format!(
            "median {} ms, 95th percentile {} ms",
            thousands((*p50_ms).into()),
            thousands((*p95_ms).into())
        ),
        BenchResult::Read { mb_s } => format!("{} MB/s", thousands((*mb_s).into())),
        BenchResult::Failed { reason } => format!("failed, {}", clean(reason)),
    }
}

/// An instant as `2026-10-26 00:00 UTC`.
fn when(at: WallTime) -> String {
    let minutes = at.0.div_euclid(60_000_000).rem_euclid(24 * 60);
    format!("{} {:02}:{:02} UTC", at.date(), minutes / 60, minutes % 60)
}

/// `size` MB with thousands separated: `15,700 MB`.
fn mb(size: u64) -> String {
    format!("{} MB", thousands(size))
}

/// A size that may be negative.
fn signed_mb(size: i32) -> String {
    let sign = if size < 0 { "-" } else { "" };
    format!("{sign}{}", mb(size.unsigned_abs().into()))
}

/// `value` with a comma between each group of three digits.
fn thousands(value: u64) -> String {
    let digits = value.to_string();
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
}

/// A list joined with semicolons, or `none reported`.
fn listed(items: &[String]) -> String {
    if items.is_empty() { "none reported".to_owned() } else { items.join("; ") }
}

/// Text from a file, safe to print on one line: sanitized as UI Automation text is, its line
/// breaks and tabs made spaces, and past [`TEXT_MOST`] characters cut to end in `...`.
fn clean(text: &str) -> String {
    let sanitized = sanitize(text, TEXT_MOST.saturating_add(1)).into_inner();
    let mut cleaned: String = sanitized
        .chars()
        .take(TEXT_MOST)
        .map(|c| if c == '\n' || c == '\t' { ' ' } else { c })
        .collect();
    if sanitized.chars().nth(TEXT_MOST).is_some() {
        cleaned.push_str("...");
    }
    cleaned
}

/// An adapter: name, kind, memory and driver.
fn adapter(adapter: &AdapterFacts) -> String {
    let kind = match adapter.kind {
        AdapterKind::IntegratedGpu => "integrated GPU",
        AdapterKind::DiscreteGpu => "discrete GPU",
        AdapterKind::Npu => "NPU",
    };
    format!(
        "{} ({kind}, {} of its own, {} shared, driver {})",
        clean(adapter.name.get()),
        mb(adapter.dedicated_mb.into()),
        mb(adapter.shared_mb.into()),
        clean(&adapter.driver)
    )
}

const fn platform(os: Platform) -> &'static str {
    match os {
        Platform::Windows => "Windows",
        Platform::Linux => "Linux",
        Platform::MacOs => "macOS",
    }
}

const fn vendor(vendor: CpuVendor) -> &'static str {
    match vendor {
        CpuVendor::Intel => "Intel",
        CpuVendor::Amd => "AMD",
        CpuVendor::Arm => "Arm",
        CpuVendor::Other => "another maker",
    }
}

const fn feature_name(feature: CpuFeature) -> &'static str {
    match feature {
        CpuFeature::Avx2 => "AVX2",
        CpuFeature::Avx512 => "AVX-512",
        CpuFeature::AvxVnni => "AVX-VNNI",
        CpuFeature::Neon => "NEON",
        CpuFeature::DotProd => "DotProd",
    }
}

const fn media(media: DiskMedia) -> &'static str {
    match media {
        DiskMedia::Ssd => "solid-state",
        DiskMedia::Hdd => "spinning disk",
        DiskMedia::Unknown => "media unknown",
    }
}

const fn form(form: EndpointForm) -> &'static str {
    match form {
        EndpointForm::Microphone => "microphone",
        EndpointForm::Headset => "headset",
        EndpointForm::Headphones => "headphones",
        EndpointForm::Speakers => "speakers",
        EndpointForm::LineIn => "line input",
        EndpointForm::Other => "other",
    }
}

const fn bus(bus: EndpointBus) -> &'static str {
    match bus {
        EndpointBus::Builtin => "built in",
        EndpointBus::Usb => "USB",
        EndpointBus::Bluetooth => "Bluetooth",
        EndpointBus::Other => "other connection",
    }
}

const fn class(class: MachineClass) -> &'static str {
    match class {
        MachineClass::Tight => "tight",
        MachineClass::Standard => "standard",
        MachineClass::Roomy => "roomy",
    }
}

const fn precision_name(precision: Precision) -> &'static str {
    match precision {
        Precision::Fp32 => "fp32",
        Precision::Int8 => "int8",
        Precision::Q8 => "q8",
        Precision::Q4 => "q4",
    }
}

const fn precision_rank(precision: Precision) -> u8 {
    match precision {
        Precision::Fp32 => 0,
        Precision::Int8 => 1,
        Precision::Q8 => 2,
        Precision::Q4 => 3,
    }
}

const fn staged_state(state: StagedState) -> &'static str {
    match state {
        StagedState::Off => "off",
        StagedState::OnDemand => "on request",
        StagedState::Shadow => "measured, not acted on",
        StagedState::On => "on",
    }
}
