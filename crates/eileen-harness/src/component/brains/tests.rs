use eileen_contracts::harness::EnvPolicy;
use eileen_contracts::ids::SessionId;
use eileen_contracts::jobs::{Route, Toolset};

use super::{BOUNDARY, PROMPT, brain_session, brain_spec, prompt};
use crate::BrainModel;
use crate::session::{is_brain, shim_role};

fn model() -> BrainModel {
    BrainModel { route: Route::Claude, model: "claude-haiku-5-5".to_owned() }
}

#[test]
fn each_instance_has_its_own_session_and_another_run_has_others() {
    let run = SessionId::from_parts(1_700_000_000_000, 41);
    let (one, two) = (brain_session(run, 1), brain_session(run, 2));
    assert_ne!(one, two, "two instances");
    assert_eq!(one, brain_session(run, 1), "the same instance of the same run");
    let next_run = SessionId::from_parts(1_700_000_000_000, 9_000);
    assert_ne!(one, brain_session(next_run, 1), "another run");
    let edge = SessionId::from_parts(5, (1 << 80) - 1);
    assert_ne!(brain_session(edge, 1), brain_session(edge, 2), "the random part wraps");
}

#[test]
fn the_spec_is_a_brain_with_the_allowlist_in_its_own_scratch_folder() {
    let session = brain_session(SessionId::from_parts(1_700_000_000_000, 41), 3);
    let spec = brain_spec(session, &model(), "");
    assert!(is_brain(&spec), "the brain toolset");
    assert_eq!(spec.toolsets, [Toolset::Brain, Toolset::Act], "and act, nothing else");
    assert_eq!(shim_role(&spec), eileen_contracts::core_io::ShimRole::Brain, "its shim's role");
    assert_eq!(spec.env, EnvPolicy::ConstructedAllowlist, "no user environment");
    assert_eq!(spec.cwd, format!("run/{session}/cwd"), "a folder of its own");
    assert_eq!(spec.model, "claude-haiku-5-5", "the resolved id");
    assert!(spec.hook_endpoint.path.is_empty() && spec.shim.pipe.is_empty(), "no endpoint yet");
}

#[test]
fn a_summary_goes_after_the_boundary_and_the_fixed_part_stays_the_same() {
    let fresh = prompt("  ");
    assert_eq!(fresh, PROMPT.trim_end(), "no boundary with nothing after it");
    let recycled = prompt("The user asked about rivers.");
    let (fixed, rest) = recycled.split_once(&format!("\n{BOUNDARY}\n")).expect("the boundary");
    assert_eq!(fixed, fresh, "the cached part is unchanged");
    assert_eq!(rest, "[summary] The user asked about rivers.", "a labelled block, as data");
    assert!(PROMPT.contains("[summary]"), "which the prompt names as background");
}

#[test]
fn the_prompt_is_short_and_plain() {
    // About four characters a token: the plan caps the prompt at 1,500 tokens.
    assert!(PROMPT.len() < 6_000, "{} bytes", PROMPT.len());
    // The markers of section 2.3's turn and reply format, which the core writes or cuts at.
    for marker in ["---hud---", "---ignore---", "[addressee: unsure]", "[interrupted]"] {
        assert!(PROMPT.contains(marker), "the prompt names {marker}");
    }
    assert!(!PROMPT.contains(['\u{2013}', '\u{2014}']), "no dashes");
    assert!(!PROMPT.contains(BOUNDARY), "the boundary is added per spawn");
}
