//! WP13's lane on Apple silicon (MACOS.md section 6): where it runs, that it refuses another
//! architecture before it builds anything, and that it checks what `logic-linux` checks with the
//! same commands, without the simulator's seeds.

use super::{CI, bash_step, has_key, job, job_text, position, steps};
use crate::repo::mem::ScratchGit;

/// The commands `logic-macos` runs as `logic-linux` does, word for word, so a flag added to one
/// lane and not the other fails here. The docs command is the same but for the crates it leaves
/// out, which [`the_macos_docs_leave_out_the_other_platforms_crates`] checks.
const SHARED_COMMANDS: [&str; 5] = [
    "run: cargo clippy --workspace --all-targets --locked -- -D warnings\n",
    "run: cargo clippy --workspace --locked -- -D warnings\n",
    "run: cargo nextest run --workspace --locked --profile ci\n",
    "run: cargo test --workspace --doc --locked\n",
    "cargo doc --workspace --no-deps --locked",
];

#[test]
fn the_macos_lane_runs_the_linux_checks_on_an_arm64_image() {
    let lane = job(CI, "logic-macos");
    assert!(lane.iter().any(|line| line.trim() == "runs-on: macos-15"), "an arm64 image");
    let lane_steps = steps(&lane);
    let linux_steps = steps(&job(CI, "logic-linux"));
    for command in SHARED_COMMANDS {
        let mac = position(&lane_steps, &[command]);
        let linux = position(&linux_steps, &[command]);
        assert!(!has_key(&lane_steps[mac], "if:"), "logic-macos skips {command}");
        assert!(!has_key(&lane_steps[mac], "continue-on-error:"), "{command} may fail quietly");
        // The docs step's environment is part of it: warnings are denied on both.
        let env = |step: &str| step.lines().filter(|l| l.contains("RUSTDOCFLAGS")).count();
        assert_eq!(env(&lane_steps[mac]), env(&linux_steps[linux]), "{command}: same env");
    }
    let tests = position(&lane_steps, &["run: cargo nextest run"]);
    let upload = position(&lane_steps, &["uses: actions/upload-artifact@"]);
    assert!(tests < upload, "the report is kept after the tests");
    assert!(lane_steps[upload].contains("name: logic-macos-junit\n"), "its own artifact name");
    // The seeds drive the deterministic core with simulated parts and no OS service.
    assert!(!job_text("logic-macos").contains("eileen-sim"), "the seeds run on Linux only");
    // A failed or cancelled lane blocks the merge like the others.
    let aggregate = job_text("all-green");
    let needs = aggregate.lines().find_map(|line| line.trim().strip_prefix("needs: [")).unwrap();
    assert!(needs.trim_end_matches(']').split(", ").any(|name| name == "logic-macos"), "{needs}");
}

/// The `-linux` and `-win` crates are empty on macOS, so their crate docs' links to their own
/// items cannot resolve there; every other crate is documented with warnings denied.
#[test]
fn the_macos_docs_leave_out_the_other_platforms_crates() {
    let repo = ScratchGit::new("macos-docs");
    for krate in ["eileen-core", "eileen-shell-mac", "eileen-shell-linux", "eileen-shell-win"] {
        repo.write(&format!("crates/{krate}/Cargo.toml"), "");
    }
    let cargo = r#"cargo() { echo "cargo $*"; }"#;
    let output =
        bash_step("logic-macos", "cargo doc", cargo).current_dir(repo.path()).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let log = String::from_utf8(output.stdout).unwrap();
    assert_eq!(
        log.trim(),
        "cargo doc --workspace --no-deps --locked --exclude eileen-shell-linux \
         --exclude eileen-shell-win",
        "only the other platforms' crates are left out"
    );
}

#[test]
fn the_macos_lane_stops_on_another_architecture_before_building() {
    let lane_steps = steps(&job(CI, "logic-macos"));
    let check = position(&lane_steps, &["uname -m"]);
    assert!(lane_steps[check].contains("$GITHUB_STEP_SUMMARY"), "the image goes in the summary");
    let checkout = position(&lane_steps, &["uses: actions/checkout@"]);
    let toolchain = position(&lane_steps, &["run: rustup toolchain install"]);
    assert!(checkout < check && check < toolchain, "checked before anything is installed");
    assert!(!has_key(&lane_steps[check], "if:"), "every run checks");
    let repo = ScratchGit::new("macos-arch");
    for (machine, code) in [("arm64", 0), ("x86_64", 1), ("", 1)] {
        let fakes = r#"uname() { test "$1" = -m && echo "$MACHINE"; }
            sw_vers() { echo "15.7.1"; }"#;
        let output = bash_step("logic-macos", "uname -m", fakes)
            .current_dir(repo.path())
            .env("GITHUB_STEP_SUMMARY", repo.path().join("summary"))
            .env("ImageOS", "macos15")
            .env("ImageVersion", "20261201.1")
            .env("MACHINE", machine)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(code), "{machine:?}: {output:?}");
        let summary = std::fs::read_to_string(repo.path().join("summary")).unwrap();
        assert!(summary.contains("macos15 20261201.1"), "the image is recorded: {summary}");
        if code != 0 {
            let log = String::from_utf8_lossy(&output.stdout);
            assert!(log.contains("::error::"), "the failure is annotated: {log}");
        }
    }
}
