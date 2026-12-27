//! BUILD.md section 4.6 runs `cargo xtask lint-repo` on every push to a pull request: `hygiene`
//! runs it, and `all-green` waits for `hygiene`, so a new problem or a fixed baseline entry
//! blocks the merge.

use super::{CI, job, position, steps};

#[test]
fn hygiene_runs_the_repository_checks() {
    let steps = steps(&job(CI, "hygiene"));
    let at = position(&steps, &["run: cargo --locked xtask lint-repo"]);
    let step = &steps[at];
    assert!(!step.contains("if:"), "every run, pull requests and main alike: {step}");
    assert!(!step.contains("continue-on-error"), "a problem fails the job: {step}");
    let aggregate = job(CI, "all-green");
    assert!(
        aggregate.iter().any(|line| line.trim().starts_with("needs:") && line.contains("hygiene")),
        "all-green waits for hygiene: {aggregate:#?}"
    );
}
