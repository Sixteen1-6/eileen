//! The machine panel (BUILD.md section 2.16, WP8 acceptance 11): the plan's summary, what the
//! live re-check let go, every row of the plan with its value, its reason and whether it is
//! automatic or the user's, the staged features with the speaker check's state, the facts, the
//! audio endpoints and the last measurements. A row the user overrode has "Back to automatic",
//! which sends `SetSetting` with the value `"auto"` through the normal settings flow. The
//! endpoint names are personal and appear only here, never on the chip.

use std::time::Duration;

use eileen_contracts::hud::{HudInput, MachineView};
use eileen_contracts::ids::{Personal, WallTime};
use eileen_contracts::machine::{
    BenchKind, BenchResult, FitChoice, FitPause, FitSource, FitValue, MachineBench, MachineClass,
    PauseCause, Precision, StagedFeature, StagedState,
};

use super::{Block, Button, Ctx, Panel, Tone};

/// "Back to automatic"'s width.
const BACK_WIDTH: u32 = 128;
/// A minute in the microseconds of a [`WallTime`].
const MINUTE: i64 = 60_000_000;

/// The machine panel's title and blocks.
pub(super) fn panel(view: &MachineView, ctx: Ctx<'_>) -> Panel {
    let mut blocks = vec![Block::body(&view.summary, 3, ctx)];
    if !view.paused.is_empty() {
        blocks.push(Block::Heading("Paused now".to_owned()));
        blocks.extend(view.paused.iter().map(|pause| paused(pause, ctx)));
    }
    if !view.choices.is_empty() {
        blocks.push(Block::Heading("The plan".to_owned()));
        blocks.extend(view.choices.iter().map(|row| choice(row, ctx)));
    }
    if !view.staged.is_empty() {
        blocks.push(Block::Heading("Optional features".to_owned()));
        blocks.extend(view.staged.iter().map(|feature| staged(feature, ctx)));
    }
    let lines = [
        ("Facts", view.facts.iter().map(String::as_str).collect::<Vec<_>>()),
        ("Audio", view.endpoints.iter().map(|name| name.get().as_str()).collect()),
    ];
    for (heading, lines) in lines {
        if !lines.is_empty() {
            blocks.push(Block::Heading(heading.to_owned()));
            blocks.extend(lines.into_iter().map(|line| Block::line(line, Tone::Plain, 2, ctx)));
        }
    }
    if !view.benches.is_empty() {
        blocks.push(Block::Heading("Last measurements".to_owned()));
        let line = |bench| Block::line(&measured(bench), Tone::Plain, 2, ctx);
        blocks.extend(view.benches.iter().map(line));
    }
    Panel { title: format!("This PC: {}", class(view.class)), blocks }
}

/// The class in words.
const fn class(class: MachineClass) -> &'static str {
    match class {
        MachineClass::Tight => "tight on memory",
        MachineClass::Standard => "standard",
        MachineClass::Roomy => "roomy",
    }
}

/// An item the live re-check let go: its key, why, and for how long.
fn paused(pause: &FitPause, ctx: Ctx<'_>) -> Block {
    let cause = match &pause.cause {
        PauseCause::MemoryLow { largest: Some((name, mb)) } => {
            format!("Memory is low; {} uses {}", name.get(), size(*mb))
        }
        PauseCause::MemoryLow { largest: None } => "Memory is low".to_owned(),
        PauseCause::Paging { kb_s } => format!("The PC is paging at {kb_s} KB/s"),
        PauseCause::BatterySaver => "Battery saver is on".to_owned(),
    };
    let minutes = minutes_since(pause.since, ctx.now);
    let since = if minutes == 0 { "just now".to_owned() } else { format!("for {minutes} min") };
    let detail = format!("{cause}. Paused {since}.");
    Block::entry(format!("{} paused", pause.key), &detail, Tone::Warn, None, ctx)
}

/// The whole minutes from `since` to `now`.
fn minutes_since(since: WallTime, now: WallTime) -> i64 {
    now.0.saturating_sub(since.0).max(0) / MINUTE
}

/// How long the panel says the same of everything that is paused.
pub(in crate::layout) fn paused_for(view: &MachineView, now: WallTime) -> Option<Duration> {
    let next = |pause: &FitPause| {
        let minute = minutes_since(pause.since, now).saturating_add(1).saturating_mul(MINUTE);
        let left = pause.since.0.saturating_add(minute).saturating_sub(now.0);
        u64::try_from(left).ok().map(Duration::from_micros)
    };
    view.paused.iter().filter_map(next).min()
}

/// A row of the plan: its key and value, who chose it and why, and "Back to automatic" when
/// the user chose it.
fn choice(choice: &FitChoice, ctx: Ctx<'_>) -> Block {
    let head = format!("{}: {}", choice.key, value(&choice.value));
    let (source, button) = match choice.source {
        FitSource::Auto => ("Automatic", None),
        FitSource::Override => {
            let input = HudInput::SetSetting {
                key: choice.key.clone(),
                value: Personal::new(serde_json::Value::String("auto".to_owned())),
            };
            ("Your choice", Some(Button::own("Back to automatic", input, BACK_WIDTH)))
        }
    };
    let (budget, tone) =
        if choice.fits { ("", Tone::Plain) } else { (", over the budget", Tone::Warn) };
    Block::entry(head, &format!("{source}{budget}. {}", choice.sentence), tone, button, ctx)
}

/// A value in words.
fn value(value: &FitValue) -> String {
    match value {
        FitValue::Bool(true) => "on".to_owned(),
        FitValue::Bool(false) => "off".to_owned(),
        FitValue::Count(count) => count.to_string(),
        FitValue::Engine(name) => name.clone(),
        FitValue::Precision(precision) => self::precision(*precision).to_owned(),
        FitValue::Mb(mb) => size(*mb),
    }
}

/// A precision in words.
const fn precision(precision: Precision) -> &'static str {
    match precision {
        Precision::Fp32 => "fp32",
        Precision::Int8 => "int8",
        Precision::Q8 => "q8",
        Precision::Q4 => "q4",
    }
}

/// A size: megabytes under 1 GB, else gigabytes rounded to the nearest tenth, without a
/// trailing ".0".
fn size(mb: u32) -> String {
    if mb < 1024 {
        return format!("{mb} MB");
    }
    let tenths = (u64::from(mb) * 10 + 512) / 1024;
    match tenths % 10 {
        0 => format!("{} GB", tenths / 10),
        tenth => format!("{}.{tenth} GB", tenths / 10),
    }
}

/// A staged feature: its name, then its sentence, which gives its state and reason. One in use
/// is plain and the others are dim.
fn staged(feature: &StagedFeature, ctx: Ctx<'_>) -> Block {
    let tone = match feature.state {
        StagedState::On => Tone::Plain,
        StagedState::Off | StagedState::OnDemand | StagedState::Shadow => Tone::Dim,
    };
    Block::entry(feature.feature.clone(), &feature.sentence, tone, None, ctx)
}

/// A benchmark in one line: what ran, what it measured (the tail only for a recognizer, whose
/// tail it is), and "on battery" when it ran there.
fn measured(bench: &MachineBench) -> String {
    let kind = match &bench.kind {
        BenchKind::Vad => "Voice activity".to_owned(),
        BenchKind::Asr { engine, threads } => format!("Recognizer {engine}, {threads} threads"),
        BenchKind::Tts { engine, precision, threads } => {
            format!("Voice {engine} {}, {threads} threads", self::precision(*precision))
        }
        BenchKind::CloneTtfa { engine } => format!("Cloning {engine}"),
        BenchKind::Embed { model } => format!("Embedding {model}"),
        BenchKind::DiskRead => "Disk read".to_owned(),
    };
    let result = match &bench.result {
        BenchResult::Cpu { per_mille_of_core } => {
            format!(": {}.{}% of a core", per_mille_of_core / 10, per_mille_of_core % 10)
        }
        BenchResult::Speech { rtf_per_mille, first_ms, tail_ms } => {
            let (whole, part) = (rtf_per_mille / 1000, rtf_per_mille % 1000);
            let tail = match bench.kind {
                BenchKind::Asr { .. } => format!(", tail {tail_ms} ms"),
                BenchKind::Vad
                | BenchKind::Tts { .. }
                | BenchKind::CloneTtfa { .. }
                | BenchKind::Embed { .. }
                | BenchKind::DiskRead => String::new(),
            };
            format!(": real-time factor {whole}.{part:03}, first {first_ms} ms{tail}")
        }
        BenchResult::Latency { p50_ms, p95_ms } => {
            format!(": {p50_ms} ms median, {p95_ms} ms at p95")
        }
        BenchResult::Read { mb_s } => format!(": {mb_s} MB/s"),
        BenchResult::Failed { reason } => format!(" failed: {reason}"),
    };
    let battery = if bench.conditions.on_battery { ", on battery" } else { "" };
    format!("{kind}{result}{battery}")
}
