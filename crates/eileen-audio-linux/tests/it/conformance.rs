//! The `AudioEndpoints` suite of `tests/conformance/` (docs/LINUX.md section 6) on
//! `eileen-platform`'s `FakeAudioEndpoints`, the reference WP0 keeps beside the trait (`fake`), and
//! on `LinuxAudioEndpoints` through a bridge on the private bus, against the fake `RealtimeKit` of
//! the client's own tests (`linux`). It runs on neither the desktop lane nor a live rtkit: the
//! lane's packages have no `rtkit`. A case the fake breaks or cannot run is a finding for WP0,
//! never a case bent to pass.

mod fake;
mod linux;

#[path = "../conformance/verdict.rs"]
#[expect(unreachable_pub, reason = "the suites' items are public in eileen-platform, their home")]
mod verdict;

#[path = "../conformance/audio_endpoints.rs"]
#[expect(unreachable_pub, reason = "the suites' items are public in eileen-platform, their home")]
mod suite;

#[test]
fn the_verdict_module_is_the_shell_crates_copy() {
    assert_eq!(
        include_str!("../conformance/verdict.rs"),
        include_str!("../../../eileen-shell-linux/tests/conformance/verdict.rs"),
        "the crates' suites share one verdict module, which moves to eileen-platform with them"
    );
}
