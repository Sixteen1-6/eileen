//! Check 13's cooling-off half (BUILD.md sections 4.1 and 4b.3): `hygiene` runs
//! `cargo xtask deps-age` on every pull request that changes `Cargo.lock`, against the pull
//! request's base, after cargo-deny has fetched the packages its `cargo metadata` reads.

use super::{CI, job, position, steps};

#[test]
fn hygiene_holds_new_crate_versions_to_the_cooling_off_period() {
    let steps = steps(&job(CI, "hygiene"));
    let at = position(&steps, &["cargo --locked xtask deps-age --base \"$BASE\""]);
    let step = &steps[at];
    assert!(step.contains("if: github.event_name == 'pull_request'"), "pull requests: {step}");
    assert!(
        step.contains("BASE: ${{ github.event.pull_request.base.sha }}\n"),
        "the base through the environment, never a template in the script: {step}"
    );
    assert!(step.contains("git fetch --no-tags --depth=1 origin \"$BASE\"\n"), "{step}");
    assert!(step.contains("git diff --quiet \"$BASE\" HEAD -- Cargo.lock"), "{step}");
    assert!(!step.contains("continue-on-error"), "a held version fails the job: {step}");
    let deny = position(&steps, &["cargo deny --locked check"]);
    assert!(deny < at, "after cargo-deny, whose fetch cargo metadata reuses");
}
