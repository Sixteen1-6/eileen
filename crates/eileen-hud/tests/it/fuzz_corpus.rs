//! Replay the `hud_line` seeds and any minimised crashes on every OS (BUILD.md section 4.7).

use std::path::{Path, PathBuf};

use eileen_contracts::hud::{HudInput, HudLine};
use eileen_hud::fuzz_entry;
use eileen_hud::protocol::{decode_input, decode_state, decode_state_line};

const MAX_SEED_BYTES: u64 = 4096;

fn fuzz_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fuzz")
}

fn files(folder: &Path) -> Vec<PathBuf> {
    if !folder.try_exists().unwrap() {
        return Vec::new();
    }
    let mut paths: Vec<_> = std::fs::read_dir(folder).unwrap().map(|e| e.unwrap().path()).collect();
    paths.sort();
    paths
}

fn name(path: &Path) -> &str {
    path.file_name().unwrap().to_str().unwrap()
}

#[test]
fn hud_line_corpus_replays() {
    let corpus = files(&fuzz_dir().join("corpus/hud_line"));
    assert!(!corpus.is_empty(), "fuzz/corpus/hud_line/ has no seeds");
    for seed in &corpus {
        let size = std::fs::metadata(seed).unwrap().len();
        assert!(size <= MAX_SEED_BYTES, "{} is {size} bytes, over the cap", seed.display());
    }
    let regressions = files(&fuzz_dir().join("regressions/hud_line"));
    for input in corpus.iter().chain(&regressions) {
        if let Err(broken) = fuzz_entry::hud_line(&std::fs::read(input).unwrap()) {
            panic!("{}: {broken}", input.display());
        }
    }
}

// A refused line is an ordinary fuzz case, so check what each named seed stands for: a protocol
// change must not leave the corpus with no line of a kind the HUD reads, or turn a refused seed
// into an accepted one without anyone noticing.
#[test]
fn every_seed_reads_as_its_name_says() {
    let corpus = files(&fuzz_dir().join("corpus/hud_line"));
    let mut inputs = Vec::new();
    let mut numbers = Vec::new();
    for seed in &corpus {
        let bytes = std::fs::read(seed).unwrap();
        let name = name(seed);
        if name.starts_with("state-") {
            let line = decode_state_line(&bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
            numbers.extend(line.seq);
        } else if name.starts_with("took-") {
            let line = serde_json::from_slice(&bytes).unwrap();
            assert!(matches!(line, HudLine::Took(_)), "{name}: {line:?}");
        } else if name.starts_with("input-") {
            inputs.push(decode_input(&bytes).unwrap_or_else(|e| panic!("{name}: {e}")).input);
        } else {
            assert!(
                name.starts_with("refused-"),
                "{name} is not state-, input-, took- or refused-"
            );
            assert!(decode_state(&bytes).is_err() && decode_input(&bytes).is_err(), "{name}");
        }
    }
    assert_eq!(numbers.len(), 1, "one state asks for an answer");
    let kinds: Vec<_> = inputs.iter().map(kind).collect();
    for kind in ALL_KINDS {
        assert!(kinds.contains(kind), "no input- seed sends {kind}");
    }
}

/// Every kind of `HudInput`, by its wire name.
const ALL_KINDS: &[&str] = &[
    "mute",
    "unmute",
    "approve",
    "deny",
    "cancel_job",
    "pause_desktop_jobs",
    "continue_desktop_jobs",
    "save_scenario",
    "dismiss_panel",
    "approve_skill_line",
    "approve_draft",
    "answer",
    "accept_route",
    "run_heard_line",
    "set_setting",
    "consent_own_voice",
    "first_run",
    "start_anyway",
    "fix",
    "back",
    "end_bypass",
    "show_bypassed",
    "pages",
    "drop_file",
];

/// The wire name of an input's kind. The match has no wildcard, so a new `HudInput` variant
/// fails to compile here until it has a name, a place in `ALL_KINDS` and a seed.
fn kind(input: &HudInput) -> &'static str {
    match input {
        HudInput::Mute => "mute",
        HudInput::Unmute { .. } => "unmute",
        HudInput::Approve(_) => "approve",
        HudInput::Deny(_) => "deny",
        HudInput::CancelJob(_) => "cancel_job",
        HudInput::PauseDesktopJobs => "pause_desktop_jobs",
        HudInput::ContinueDesktopJobs => "continue_desktop_jobs",
        HudInput::SaveScenario { .. } => "save_scenario",
        HudInput::DismissPanel => "dismiss_panel",
        HudInput::ApproveSkillLine { .. } => "approve_skill_line",
        HudInput::ApproveDraft { .. } => "approve_draft",
        HudInput::Answer { .. } => "answer",
        HudInput::AcceptRoute { .. } => "accept_route",
        HudInput::RunHeardLine { .. } => "run_heard_line",
        HudInput::SetSetting { .. } => "set_setting",
        HudInput::ConsentOwnVoice { .. } => "consent_own_voice",
        HudInput::FirstRun { .. } => "first_run",
        HudInput::StartAnyway(_) => "start_anyway",
        HudInput::Fix { .. } => "fix",
        HudInput::Back { .. } => "back",
        HudInput::EndBypass => "end_bypass",
        HudInput::ShowBypassed => "show_bypassed",
        HudInput::Pages { .. } => "pages",
        HudInput::DropFile { .. } => "drop_file",
    }
}
