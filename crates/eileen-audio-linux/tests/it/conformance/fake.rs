//! The suite on `FakeAudioEndpoints`, which reads no OS: it answers the endpoints a test sets and
//! counts the threads registered, each until its ticket drops. So the stage stands in for an OS
//! with the microphone and speakers of `eileen-platform`'s desktop fixture machine, and sees only
//! how many threads are registered, not which: the cases of a thread's own registration are kept
//! here on that count alone, and on Linux (`linux`) on rtkit's record of each thread.

use eileen_platform::{EndpointInfo, FakeAudioEndpoints, FixtureMachine};

use super::suite::{self, AudioStage, Held};
use super::verdict::{Lacks, Verdict};

/// `FakeAudioEndpoints`, set up as the desktop fixture machine's audio is.
#[derive(Debug)]
struct OnTheFake {
    endpoints: FakeAudioEndpoints,
}

impl OnTheFake {
    fn new() -> Self {
        let audio = FixtureMachine::desktop().facts.audio;
        let capture = audio.default_capture.and_then(|at| audio.capture.get(usize::from(at)));
        let render = audio.default_render.and_then(|at| audio.render.get(usize::from(at)));
        let (capture, render) = (capture.unwrap(), render.unwrap());
        let capture = EndpointInfo {
            id: "fixture-capture".to_owned(),
            name: capture.name.clone(),
            sample_rate_hz: capture.mix_hz,
            channels: u16::from(capture.channels),
        };
        let loopback = EndpointInfo {
            id: "fixture-render".to_owned(),
            name: render.name.clone(),
            sample_rate_hz: render.mix_hz,
            channels: u16::from(render.channels),
        };
        let endpoints = FakeAudioEndpoints::default();
        endpoints.set_endpoints(Some(capture), Some(loopback));
        endpoints.set_listed(Some(audio));
        Self { endpoints }
    }
}

impl AudioStage for OnTheFake {
    type Endpoints = FakeAudioEndpoints;

    fn endpoints(&self) -> &FakeAudioEndpoints {
        &self.endpoints
    }

    fn held(&self) -> Result<Held, Lacks> {
        Ok(Held { threads: self.endpoints.registered_threads(), this_thread: None })
    }

    fn endpoint_changes(&mut self) -> Result<(), Lacks> {
        self.endpoints.endpoints_changed();
        Ok(())
    }

    fn unserved(&self, _method: &str) -> Option<Lacks> {
        None
    }
}

#[test]
fn a_registration_holds_the_calling_thread() {
    let verdict = suite::a_registration_holds_the_calling_thread(&mut OnTheFake::new());
    assert_eq!(verdict, Verdict::Kept, "the count rises by one");
}

#[test]
fn dropping_the_ticket_reverts_the_thread() {
    let verdict = suite::dropping_the_ticket_reverts_the_thread(&mut OnTheFake::new());
    assert_eq!(verdict, Verdict::Kept, "the count falls back when the ticket drops");
}

#[test]
fn each_ticket_reverts_its_own_thread() {
    let verdict = suite::each_ticket_reverts_its_own_thread(&mut OnTheFake::new());
    assert_eq!(verdict, Verdict::Kept, "each ticket's drop takes one off the count");
}

#[test]
fn opting_out_of_ducking_answers_ok() {
    let verdict = suite::opting_out_of_ducking_answers_ok(&mut OnTheFake::new());
    assert_eq!(verdict, Verdict::Kept, "the fake records the choice");
}

#[test]
fn opting_back_into_ducking_answers_ok_or_unavailable() {
    let verdict = suite::opting_back_into_ducking_answers_ok_or_unavailable(&mut OnTheFake::new());
    assert_eq!(verdict, Verdict::Kept, "the fake records the choice and answers Ok");
}

#[test]
fn default_capture_gives_an_endpoint_with_a_mix_format() {
    let verdict = suite::default_capture_gives_an_endpoint_with_a_mix_format(&mut OnTheFake::new());
    assert_eq!(verdict, Verdict::Kept, "the fixture's microphone, for both categories");
}

#[test]
fn default_render_loopback_gives_an_endpoint_with_a_mix_format() {
    let mut stage = OnTheFake::new();
    let verdict = suite::default_render_loopback_gives_an_endpoint_with_a_mix_format(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "the fixture's speakers");
}

#[test]
fn endpoints_lists_its_defaults_and_their_mix_formats() {
    let mut stage = OnTheFake::new();
    let verdict = suite::endpoints_lists_its_defaults_and_their_mix_formats(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "the fixture's endpoint list, as set");
}

#[test]
fn watch_endpoints_calls_the_sink_on_a_change() {
    let verdict = suite::watch_endpoints_calls_the_sink_on_a_change(&mut OnTheFake::new());
    assert_eq!(verdict, Verdict::Kept, "the fake tells each watcher of a change");
}

#[test]
fn dropping_the_subscription_ends_its_calls() {
    let verdict = suite::dropping_the_subscription_ends_its_calls(&mut OnTheFake::new());
    assert_eq!(verdict, Verdict::Kept, "the fake forgets a sink whose subscription dropped");
}
