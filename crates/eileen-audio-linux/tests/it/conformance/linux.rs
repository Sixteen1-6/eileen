//! The suite on `LinuxAudioEndpoints` through a bridge on the private bus, against the fake
//! `RealtimeKit` of the client's tests (`it::rtkit`) on a runtime of its own, as `it::endpoints`
//! runs it, so a registering thread may block while the fake serves it. What the OS holds is what
//! the fake records of each thread by its kernel id: real-time, or at the fallback's negative nice
//! level, until a revert puts it back at its own. The registrations read each thread as the fake
//! schedules it, as `it::endpoints` explains, since without privilege its calls change no thread.
//!
//! `LinuxAudioEndpoints` reads no endpoint until phase L2's audio-server client: the endpoint
//! methods answer `Unavailable`, so their cases are unchecked here, and the stage has no audio
//! server whose endpoints it could change.

use eileen_audio_linux::LinuxAudioEndpoints;
use eileen_dbus_linux::DEFAULT_DEADLINE;
use eileen_dbus_linux::testing::PrivateBus;

use super::suite::{self, AudioStage, Held};
use super::verdict::{Lacks, Verdict};
use crate::endpoints::{Fakes, as_the_fake_schedules, endpoints_on};
use crate::rtkit::{DEFAULTS, FakeRtkit, this_thread};

/// Why `LinuxAudioEndpoints` answers `Unavailable` for the default endpoints.
const NO_ENDPOINTS: &str = "the default endpoints: LinuxAudioEndpoints reads PipeWire's graph \
                            only with phase L2's audio-server client";

/// Why it answers `Unavailable` for the endpoint list and its changes, the trait's defaults.
const NO_LISTING: &str = "the endpoint list and its changes: LinuxAudioEndpoints has neither \
                          until phase L2's audio-server client";

/// What the stage lacks to change an endpoint.
const NO_AUDIO_SERVER: &str = "an audio server: the private bus has no PipeWire graph whose \
                               endpoints could change";

/// `LinuxAudioEndpoints` on a bridge to a private bus where the fake rtkit runs. Fields drop in
/// order: the bridge, then the fake's runtime and connection, then the bus.
struct OnTheBus {
    endpoints: LinuxAudioEndpoints,
    fake: FakeRtkit,
    _fakes: Fakes,
    _bus: PrivateBus,
}

impl OnTheBus {
    fn new() -> Self {
        let bus = PrivateBus::start();
        let (fake, reports) = FakeRtkit::new(DEFAULTS, None);
        // Nothing reads the fake's reports here: with their receiver gone each fails at once, so
        // a full channel never holds a call up.
        drop(reports);
        let fakes = Fakes::serve(&bus, fake.clone());
        let endpoints = as_the_fake_schedules(endpoints_on(&bus, DEFAULT_DEADLINE), &fake);
        Self { endpoints, fake, _fakes: fakes, _bus: bus }
    }
}

impl AudioStage for OnTheBus {
    type Endpoints = LinuxAudioEndpoints;

    fn endpoints(&self) -> &LinuxAudioEndpoints {
        &self.endpoints
    }

    fn held(&self) -> Result<Held, Lacks> {
        let raised = self.fake.raised();
        let threads = u32::try_from(raised.len()).unwrap();
        Ok(Held { threads, this_thread: Some(raised.contains(&this_thread())) })
    }

    fn endpoint_changes(&mut self) -> Result<(), Lacks> {
        Err(Lacks(NO_AUDIO_SERVER))
    }

    fn unserved(&self, method: &str) -> Option<Lacks> {
        match method {
            "default_capture" | "default_render_loopback" => Some(Lacks(NO_ENDPOINTS)),
            "endpoints" | "watch_endpoints" => Some(Lacks(NO_LISTING)),
            _ => None,
        }
    }
}

#[test]
fn a_registration_holds_the_calling_thread() {
    let verdict = suite::a_registration_holds_the_calling_thread(&mut OnTheBus::new());
    assert_eq!(verdict, Verdict::Kept, "rtkit made the calling thread real-time");
}

#[test]
fn dropping_the_ticket_reverts_the_thread() {
    let verdict = suite::dropping_the_ticket_reverts_the_thread(&mut OnTheBus::new());
    assert_eq!(verdict, Verdict::Kept, "the drop put the thread back at its own nice level");
}

#[test]
fn each_ticket_reverts_its_own_thread() {
    let verdict = suite::each_ticket_reverts_its_own_thread(&mut OnTheBus::new());
    assert_eq!(verdict, Verdict::Kept, "each revert names its own thread to rtkit");
}

#[test]
fn opting_out_of_ducking_answers_ok() {
    let verdict = suite::opting_out_of_ducking_answers_ok(&mut OnTheBus::new());
    assert_eq!(verdict, Verdict::Kept, "nothing ducks for Eileen");
}

#[test]
fn opting_back_into_ducking_answers_ok_or_unavailable() {
    let verdict = suite::opting_back_into_ducking_answers_ok_or_unavailable(&mut OnTheBus::new());
    assert_eq!(verdict, Verdict::Kept, "no ducking of the OS's to opt into: Unavailable");
}

#[test]
fn default_capture_gives_an_endpoint_with_a_mix_format() {
    let verdict = suite::default_capture_gives_an_endpoint_with_a_mix_format(&mut OnTheBus::new());
    assert_eq!(verdict, Verdict::Unchecked(NO_ENDPOINTS), "Unavailable until L2");
}

#[test]
fn default_render_loopback_gives_an_endpoint_with_a_mix_format() {
    let mut stage = OnTheBus::new();
    let verdict = suite::default_render_loopback_gives_an_endpoint_with_a_mix_format(&mut stage);
    assert_eq!(verdict, Verdict::Unchecked(NO_ENDPOINTS), "Unavailable until L2");
}

#[test]
fn endpoints_lists_its_defaults_and_their_mix_formats() {
    let mut stage = OnTheBus::new();
    let verdict = suite::endpoints_lists_its_defaults_and_their_mix_formats(&mut stage);
    assert_eq!(verdict, Verdict::Unchecked(NO_LISTING), "the trait's default, Unavailable");
}

#[test]
fn watch_endpoints_calls_the_sink_on_a_change() {
    let verdict = suite::watch_endpoints_calls_the_sink_on_a_change(&mut OnTheBus::new());
    assert_eq!(verdict, Verdict::Unchecked(NO_LISTING), "the trait's default, Unavailable");
}

#[test]
fn dropping_the_subscription_ends_its_calls() {
    let verdict = suite::dropping_the_subscription_ends_its_calls(&mut OnTheBus::new());
    assert_eq!(verdict, Verdict::Unchecked(NO_LISTING), "the trait's default, Unavailable");
}
