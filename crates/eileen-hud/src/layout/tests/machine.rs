//! The machine panel and chip (WP8 acceptance 11), for views shaped like WP0's three fixture
//! machines (`eileen_platform::machine_probe::fixtures`) and for a paused spare. The views are
//! written here, because the plan that makes them is the core's and the HUD cannot depend on it.

use eileen_contracts::hud::{Corner, HudInput, HudPanel, MachineChip, MachineView};
use eileen_contracts::ids::{Personal, WallTime};
use eileen_contracts::machine::{
    BenchConditions, BenchKind, BenchResult, FitChoice, FitPause, FitReason, FitSource, FitValue,
    MachineBench, MachineClass, PauseCause, Precision, StagedFeature, StagedState,
};

use super::{DESKTOP, NOW, frames, lay, state};
use crate::draw::{Frame, Item, Rect};
use crate::layout::Screen;

/// A tall portrait monitor, where the whole panel fits.
const PORTRAIT: Screen = Screen { work_area: Rect { x: 0, y: 0, w: 1440, h: 2520 }, dpi_pct: 100 };

/// One row of the plan, chosen by the profile and within the budget.
fn row(key: &str, value: FitValue, reason: FitReason, sentence: &str) -> FitChoice {
    FitChoice {
        key: key.to_owned(),
        value,
        source: FitSource::Auto,
        fits: true,
        reason,
        sentence: sentence.to_owned(),
    }
}

/// The same row as the user's override.
fn yours(choice: FitChoice, fits: bool) -> FitChoice {
    FitChoice { source: FitSource::Override, fits, reason: FitReason::UserChose, ..choice }
}

fn budget(cost_mb: u32, left_mb: i32) -> FitReason {
    FitReason::Budget { cost_mb, left_mb }
}

fn bench(kind: BenchKind, result: BenchResult, on_battery: bool) -> MachineBench {
    MachineBench {
        at: WallTime(NOW.0 - 3_600_000_000),
        kind,
        took_ms: 900,
        conditions: BenchConditions {
            available_mb: 1800,
            cpu_busy_pct: 12,
            on_battery,
            eileen_version: "0.1.0".to_owned(),
        },
        result,
    }
}

fn asr(threads: u8) -> BenchKind {
    BenchKind::Asr { engine: "nemotron".to_owned(), threads }
}

/// The owner's shape: 16 GB, usually 1.8 GB free, so tight; the user kept a spare anyway,
/// which the budget does not cover.
pub(super) fn owners_shape() -> MachineView {
    let spare = row("routing.hot_spare", FitValue::Bool(false), budget(500, -140), "");
    MachineView {
        summary: "This PC usually has 1.8 GB free, so Eileen keeps no spare brain and starts \
                  the deep session only when memory allows."
            .to_owned(),
        class: MachineClass::Tight,
        choices: vec![
            row(
                "speech.asr",
                FitValue::Engine("nemotron".to_owned()),
                budget(740, 360),
                "The budget covers it.",
            ),
            row(
                "speech.tts_precision",
                FitValue::Precision(Precision::Fp32),
                budget(330, 30),
                "The budget covers fp32.",
            ),
            row(
                "memory.pool_deep",
                FitValue::Count(1),
                budget(500, -470),
                "Starts only when memory allows.",
            ),
            yours(
                FitChoice {
                    value: FitValue::Bool(true),
                    sentence: "You kept a spare; it uses about 500 MB here, so jobs queue more \
                               often."
                        .to_owned(),
                    ..spare
                },
                false,
            ),
            row(
                "speech.threads",
                FitValue::Count(4),
                FitReason::Measured {
                    kind: asr(4),
                    result: BenchResult::Speech { rtf_per_mille: 180, first_ms: 220, tail_ms: 140 },
                },
                "4 threads measured fastest.",
            ),
            row(
                "memory.max_workers",
                FitValue::Count(6),
                FitReason::Cores { performance: 6 },
                "This PC runs six at once.",
            ),
            row("recording.max_mb", FitValue::Mb(2048), FitReason::Default, "The default."),
            row("idle_work", FitValue::Bool(true), FitReason::Default, "Runs while idle."),
        ],
        staged: vec![StagedFeature {
            feature: "speaker_check".to_owned(),
            state: StagedState::Shadow,
            sentence: "Measuring only: 2.1% false accepts, over the 1% bar.".to_owned(),
        }],
        paused: Vec::new(),
        facts: vec![
            "16 GB of memory, usually 1.8 GB free".to_owned(),
            "6 performance cores among 16, 22 logical processors".to_owned(),
            "Integrated graphics and an NPU; solid-state disk; on mains power".to_owned(),
        ],
        endpoints: vec![
            Personal::new("Microphone (Realtek Audio), default".to_owned()),
            Personal::new("Sam's headphones, default".to_owned()),
        ],
        benches: vec![
            bench(
                asr(4),
                BenchResult::Speech { rtf_per_mille: 180, first_ms: 220, tail_ms: 140 },
                false,
            ),
            bench(BenchKind::Vad, BenchResult::Cpu { per_mille_of_core: 12 }, false),
            bench(BenchKind::DiskRead, BenchResult::Read { mb_s: 1850 }, false),
        ],
    }
}

/// An 8 GB laptop with 4 cores of one class, on its battery with battery saver on, usually
/// 0.9 GB free.
fn one_class_laptop() -> MachineView {
    MachineView {
        summary: "This laptop usually has 0.9 GB free and is on battery saver, so idle work \
                  waits."
            .to_owned(),
        class: MachineClass::Tight,
        choices: vec![
            row(
                "speech.tts_precision",
                FitValue::Precision(Precision::Int8),
                budget(170, 10),
                "int8, because fp32 does not fit.",
            ),
            row(
                "memory.max_workers",
                FitValue::Count(4),
                FitReason::Cores { performance: 4 },
                "Four at once.",
            ),
            row(
                "idle_work",
                FitValue::Bool(false),
                FitReason::BatterySaver,
                "Waits while battery saver is on.",
            ),
        ],
        staged: vec![StagedFeature {
            feature: "parakeet".to_owned(),
            state: StagedState::OnDemand,
            sentence: "Loaded when you speak another language.".to_owned(),
        }],
        paused: Vec::new(),
        facts: vec!["8 GB of memory, usually 0.9 GB free".to_owned()],
        endpoints: vec![Personal::new("Laptop microphone, default".to_owned())],
        benches: vec![bench(
            BenchKind::Tts { engine: "kokoro".to_owned(), precision: Precision::Int8, threads: 2 },
            BenchResult::Failed { reason: "it ran out of memory".to_owned() },
            true,
        )],
    }
}

/// A 32 GB desktop with 8 performance cores, usually 14 GB free; the user caps workers at 4.
fn desktop() -> MachineView {
    MachineView {
        summary: "This PC has room: a spare brain and two computer-use sessions.".to_owned(),
        class: MachineClass::Roomy,
        choices: vec![
            row(
                "routing.hot_spare",
                FitValue::Bool(true),
                budget(500, 9800),
                "The budget covers it.",
            ),
            row(
                "memory.pool_computer_use",
                FitValue::Count(2),
                budget(1000, 8800),
                "Roomy, so two.",
            ),
            yours(
                row(
                    "memory.max_workers",
                    FitValue::Count(4),
                    FitReason::Default,
                    "You chose four.",
                ),
                true,
            ),
            row(
                "speech.embed",
                FitValue::Engine("minilm".to_owned()),
                FitReason::Measured {
                    kind: BenchKind::Embed { model: "minilm".to_owned() },
                    result: BenchResult::Latency { p50_ms: 6, p95_ms: 11 },
                },
                "Its round trip stays within 20 ms.",
            ),
        ],
        staged: Vec::new(),
        paused: Vec::new(),
        facts: vec!["32 GB of memory, usually 14 GB free".to_owned()],
        endpoints: vec![Personal::new("USB headset, default".to_owned())],
        benches: vec![bench(
            BenchKind::Embed { model: "minilm".to_owned() },
            BenchResult::Latency { p50_ms: 6, p95_ms: 11 },
            false,
        )],
    }
}

/// The spare, let go five minutes ago because Resolve took 6 GB.
fn paused_spare() -> FitPause {
    FitPause {
        key: "routing.hot_spare".to_owned(),
        cause: PauseCause::MemoryLow { largest: Some((Personal::new("Resolve".to_owned()), 6144)) },
        since: WallTime(NOW.0 - 300_000_000),
    }
}

/// The chip for the paused spare.
pub(super) fn chip() -> MachineChip {
    MachineChip {
        class: MachineClass::Standard,
        paused: vec![paused_spare()],
        battery_saver: false,
        line: Personal::new("spare paused: Resolve, 6 GB".to_owned()),
    }
}

/// Every text on both layers.
fn texts(frame: &Frame) -> Vec<&str> {
    let items = frame.overlay.items.iter().chain(&frame.strip.items);
    items
        .filter_map(|item| match item {
            Item::Text(text) => Some(text.content.as_str()),
            Item::Fill { .. }
            | Item::Stroke { .. }
            | Item::Icon { .. }
            | Item::Thumbnail { .. }
            | Item::Image { .. }
            | Item::Hit { .. }
            | Item::ConsentToggle { .. } => None,
        })
        .collect()
}

#[test]
fn the_machine_panel_for_each_fixture_machine() {
    let mut cases = Vec::new();
    for (name, view) in [
        ("the owner's shape", owners_shape()),
        ("a laptop", one_class_laptop()),
        ("a desktop", desktop()),
    ] {
        let mut state = state(Corner::TopRight);
        state.panel = Some(HudPanel::Machine(view));
        cases.push((name.to_owned(), lay(&state, &PORTRAIT)));
    }
    insta::assert_snapshot!(frames(cases.iter().map(|(h, f)| (h.clone(), f))));
}

#[test]
fn a_paused_spare_shows_on_the_chip_and_the_panel() {
    let mut state = state(Corner::BottomRight);
    state.indicators.machine = Some(chip());
    let mut view = desktop();
    view.class = MachineClass::Standard;
    view.paused = vec![paused_spare()];
    let chip_only = lay(&state, &DESKTOP);
    state.panel = Some(HudPanel::Machine(view));
    let with_panel = lay(&state, &PORTRAIT);
    let cases =
        [("the chip".to_owned(), &chip_only), ("the chip and the panel".to_owned(), &with_panel)];
    insta::assert_snapshot!(frames(cases));

    let texts = texts(&chip_only);
    assert!(texts.contains(&"spare paused: Resolve, 6 GB"), "{texts:?}");
    let panel = self::texts(&with_panel);
    assert!(panel.contains(&"routing.hot_spare paused"), "{panel:?}");
    assert!(panel.contains(&"Memory is low; Resolve uses 6 GB. Paused for 5 min."), "{panel:?}");
}

#[test]
fn every_panel_control_goes_back_to_automatic_or_closes() {
    for view in [owners_shape(), one_class_laptop(), desktop()] {
        let overrides: Vec<_> = view
            .choices
            .iter()
            .filter(|choice| choice.source == FitSource::Override)
            .map(|choice| HudInput::SetSetting {
                key: choice.key.clone(),
                value: Personal::new(serde_json::Value::String("auto".to_owned())),
            })
            .collect();
        let mut state = state(Corner::BottomLeft);
        state.panel = Some(HudPanel::Machine(view));
        let frame = lay(&state, &PORTRAIT);
        let mut inputs: Vec<_> = frame.strip.hits().map(|(_, input)| input.clone()).collect();
        assert_eq!(inputs.remove(0), HudInput::ToggleMute);
        assert_eq!(inputs.remove(0), HudInput::DismissPanel);
        assert_eq!(inputs, overrides);
    }
}

#[test]
fn endpoint_names_appear_only_on_the_panel() {
    let mut state = state(Corner::TopLeft);
    state.indicators.machine = Some(chip());
    let names = ["Microphone (Realtek Audio), default", "Sam's headphones, default"];
    let closed = lay(&state, &PORTRAIT);
    for name in names {
        assert!(!texts(&closed).contains(&name), "{name} with the panel closed");
    }
    state.panel = Some(HudPanel::Machine(owners_shape()));
    let open = lay(&state, &PORTRAIT);
    let overlay = open.overlay.items.iter().filter_map(|item| match item {
        Item::Text(text) => Some(text.content.as_str()),
        Item::Fill { .. }
        | Item::Stroke { .. }
        | Item::Icon { .. }
        | Item::Thumbnail { .. }
        | Item::Image { .. }
        | Item::Hit { .. }
        | Item::ConsentToggle { .. } => None,
    });
    let overlay: Vec<_> = overlay.collect();
    for name in names {
        assert!(texts(&open).contains(&name), "{name} on the panel");
        assert!(!overlay.contains(&name), "{name} never on the chip");
    }
}

#[test]
fn a_short_screen_cuts_the_panel_and_keeps_close() {
    let short = Screen { work_area: Rect { x: 0, y: 0, w: 1366, h: 420 }, dpi_pct: 100 };
    for corner in [Corner::TopRight, Corner::BottomLeft] {
        let mut state = state(corner);
        state.indicators.machine = Some(chip());
        state.panel = Some(HudPanel::Machine(owners_shape()));
        let frame = lay(&state, &short);
        let texts = texts(&frame);
        let count = texts.iter().position(|text| text.ends_with("more rows did not fit"));
        let count = count.unwrap_or_else(|| panic!("{texts:?}"));
        let headings = ["The plan", "Optional features", "Facts", "Audio", "Last measurements"];
        assert!(!headings.contains(&texts[count - 1]), "a heading left last: {texts:?}");
        // Eight plan rows, a staged feature, three facts, two endpoints and three measurements,
        // less the rows shown: headings are not counted.
        let shown = texts[..count].iter().filter(|text| text.starts_with("Automatic.")).count();
        let left = 8 + 1 + 3 + 2 + 3 - shown;
        assert_eq!(texts[count], format!("{left} more rows did not fit"), "{texts:?}");
        assert!(texts.contains(&"spare paused: Resolve, 6 GB"), "the chip keeps its room");
        assert!(frame.strip.hits().any(|(_, input)| *input == HudInput::DismissPanel));
        let strip = frame.strip.bounds;
        assert!(
            strip.y >= 16 && strip.y + i32::try_from(strip.h).unwrap() <= 420 - 16,
            "{strip:?}"
        );
    }

    // Room for the title and the count line only: Close still shows.
    let tiny = Screen { work_area: Rect { x: 0, y: 0, w: 1366, h: 140 }, dpi_pct: 100 };
    let mut state = state(Corner::TopRight);
    state.panel = Some(HudPanel::Machine(owners_shape()));
    let frame = lay(&state, &tiny);
    let inputs: Vec<_> = frame.strip.hits().map(|(_, input)| input.clone()).collect();
    assert_eq!(inputs, [HudInput::ToggleMute, HudInput::DismissPanel]);
    assert!(texts(&frame).contains(&"18 more rows did not fit"), "{:?}", texts(&frame));

    let tinier = Screen { work_area: Rect { x: 0, y: 0, w: 1366, h: 120 }, dpi_pct: 100 };
    let frame = lay(&state, &tinier);
    assert_eq!(frame.strip.hits().count(), 1, "no room for a panel: only the mic");
}

#[test]
fn an_override_keeps_its_whole_reason_above_its_button() {
    let mut state = state(Corner::TopLeft);
    state.panel = Some(HudPanel::Machine(owners_shape()));
    let frame = lay(&state, &PORTRAIT);
    let reason = frame.strip.items.iter().find_map(|item| match item {
        Item::Text(text) if text.content.starts_with("Your choice, over the budget.") => Some(text),
        Item::Fill { .. }
        | Item::Stroke { .. }
        | Item::Text(_)
        | Item::Icon { .. }
        | Item::Thumbnail { .. }
        | Item::Image { .. }
        | Item::Hit { .. }
        | Item::ConsentToggle { .. } => None,
    });
    let reason = reason.unwrap();
    assert_eq!(reason.rect.w, 304, "across the panel");
    let fits = super::super::per_line(304, 12) * usize::from(reason.max_lines);
    assert!(reason.content.chars().count() <= fits, "{} lines", reason.max_lines);
    let (back, _) =
        frame.strip.hits().find(|(_, input)| matches!(input, HudInput::SetSetting { .. })).unwrap();
    assert!(back.y >= reason.rect.y + i32::try_from(reason.rect.h).unwrap(), "below the reason");
}
