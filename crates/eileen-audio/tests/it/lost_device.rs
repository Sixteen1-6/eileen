//! What the audio component does when the speakers' device is lost, comes back or changes while it
//! plays (BUILD.md section 6.6): the core hears `Stalled` and `DeviceChanged`, no reply holds the
//! floor unheard, and none of a stopped reply plays when a device is back. The device is
//! `playback_link`'s rig, whose sink a test takes away: its callbacks stop and its stream's health
//! says so, as a real one's does (`device::tests` checks that half).

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use eileen_audio::{
    AudioConfig, AudioError, AudioSource, AudioStream, CaptureCallback, StreamFormat, StreamHealth,
};
use eileen_contracts::core_io::{AudioCmd, PlaybackEvent};
use tokio::time::sleep;

use crate::playback_link::{BUFFER, Rig, bits, heard, playback, speak, tone};
use crate::support::{Running, logged, messages, ms};

/// Longer than the component's once-a-second look at a device while nothing plays.
const A_LOOK: u64 = 1_100;

fn lose(rig: &Rig, lost: bool) {
    rig.device.lost.store(lost, Ordering::Relaxed);
}

/// The events that are not about samples played.
fn told(rig: &mut Rig) -> Vec<PlaybackEvent> {
    let mut events = playback(&rig.inputs());
    events.retain(|event| !matches!(event, PlaybackEvent::Played { .. }));
    events
}

/// Checks that the first sound in `played` is `reply`, whole.
fn assert_first_sound(played: &[f32], reply: &[i16]) {
    let first = |samples: &[f32]| samples.iter().position(|sample| sample.to_bits() != 0).unwrap();
    let whole = heard(reply);
    let start = first(played) - first(&whole);
    assert_eq!(bits(&played[start..start + whole.len()]), bits(&whole), "the reply, whole");
}

#[tokio::test(start_paused = true)]
async fn a_device_lost_mid_reply_stalls_it_once_and_none_of_it_plays_when_a_device_is_back() {
    let mut rig = Rig::start("lost-mid-reply");
    rig.device.devices.store(1, Ordering::Relaxed);
    let mut stand_in = rig.connect();
    let (one, two) = (speak(1), speak(2));
    sleep(ms(5)).await;
    stand_in.pcm(one, 0, &tone(0, 24_000)).await;
    sleep(ms(100)).await;
    assert_eq!(told(&mut rig), [], "it plays");

    lose(&rig, true);
    sleep(ms(20)).await;
    assert_eq!(told(&mut rig), [PlaybackEvent::Stalled], "within a pump of the loss");
    // Synthesis runs ahead, so more of the reply still comes.
    stand_in.pcm(one, 1, &tone(24_000, 1_000)).await;
    sleep(ms(20)).await;
    assert_eq!(told(&mut rig), [], "the utterance is not reported again");
    // The core's answer to `Stalled`.
    rig.audio(AudioCmd::Stop { speak: one }).await;

    rig.device.devices.store(2, Ordering::Relaxed);
    sleep(ms(A_LOOK)).await;
    assert_eq!(told(&mut rig), [], "a device that opened and plays nothing is no news");
    lose(&rig, false);
    sleep(ms(A_LOOK)).await;
    let back = told(&mut rig);
    assert!(
        matches!(
            back.as_slice(),
            [PlaybackEvent::DeviceChanged, PlaybackEvent::Stopped { speak, clause: 0, .. }]
                | [PlaybackEvent::Stopped { speak, clause: 0, .. }, PlaybackEvent::DeviceChanged]
                if *speak == one
        ),
        "the new device, and the stop its first callback served: {back:?}"
    );
    let reply = tone(0, 500);
    stand_in.pcm(two, 0, &reply).await;
    sleep(ms(200)).await;
    assert_eq!(told(&mut rig), [PlaybackEvent::Drained { speak: two }], "the next reply plays");

    let speakers = rig.finish().await;
    // The loss was at 105 ms, so no more than the buffers up to 110 ms carried the first reply.
    assert_first_sound(&speakers[11 * BUFFER..], &reply);
}

#[tokio::test(start_paused = true)]
async fn a_reply_that_comes_just_after_the_device_is_back_plays_whole() {
    let mut rig = Rig::start("just-back");
    rig.device.devices.store(1, Ordering::Relaxed);
    let mut stand_in = rig.connect();
    lose(&rig, true);
    // Past the look that finds it lost and the pump after it, and well before the next look.
    sleep(ms(1_500)).await;
    assert_eq!(told(&mut rig), [PlaybackEvent::Stalled]);

    rig.device.devices.store(2, Ordering::Relaxed);
    lose(&rig, false);
    let (one, reply) = (speak(1), tone(0, 500));
    stand_in.pcm(one, 0, &reply).await;
    sleep(ms(200)).await;
    assert_eq!(
        told(&mut rig),
        [PlaybackEvent::DeviceChanged, PlaybackEvent::Drained { speak: one }],
        "a device that is back takes it, whatever the last look found"
    );
    assert_first_sound(&rig.finish().await, &reply);
}

#[tokio::test(start_paused = true)]
async fn while_the_device_is_lost_each_utterance_is_stalled_once_and_none_of_it_is_kept() {
    let mut rig = Rig::start("lost-idle");
    rig.device.devices.store(1, Ordering::Relaxed);
    let mut stand_in = rig.connect();
    let (one, two, three) = (speak(1), speak(2), speak(3));
    lose(&rig, true);
    sleep(ms(A_LOOK)).await;
    assert_eq!(told(&mut rig), [PlaybackEvent::Stalled], "lost while nothing plays");

    for speak in [one, two] {
        stand_in.pcm(speak, 0, &tone(0, 1_000)).await;
        stand_in.pcm(speak, 1, &tone(1_000, 1_000)).await;
        sleep(ms(5)).await;
        assert_eq!(told(&mut rig), [PlaybackEvent::Stalled], "at its first PCM only");
        rig.audio(AudioCmd::Stop { speak }).await;
        sleep(ms(A_LOOK)).await;
        assert_eq!(
            told(&mut rig),
            [PlaybackEvent::Stopped { speak, clause: 0, samples_played: 0 }],
            "its stop is answered at the first sample"
        );
    }

    lose(&rig, false);
    sleep(ms(A_LOOK)).await;
    assert_eq!(told(&mut rig), [], "the same device again, so none was changed");
    stand_in.pcm(three, 0, &tone(0, 500)).await;
    sleep(ms(200)).await;
    assert_eq!(told(&mut rig), [PlaybackEvent::Drained { speak: three }], "the next one plays");
    let speakers = rig.finish().await;
    let sounding = speakers.iter().filter(|sample| sample.to_bits() != 0).count();
    assert!(sounding <= heard(&tone(0, 500)).len(), "and only that one: {sounding} samples");
}

#[tokio::test(start_paused = true)]
async fn a_device_changed_mid_reply_is_reported_and_the_reply_plays_on() {
    let mut rig = Rig::start("changed");
    let mut stand_in = rig.connect();
    let one = speak(1);
    let reply = tone(0, 4_800);
    rig.device.devices.store(1, Ordering::Relaxed);
    sleep(ms(5)).await;
    stand_in.pcm(one, 0, &reply).await;
    sleep(ms(50)).await;
    assert_eq!(told(&mut rig), [], "the first device is no change");
    rig.device.devices.store(2, Ordering::Relaxed);
    sleep(ms(400)).await;
    assert_eq!(
        told(&mut rig),
        [PlaybackEvent::DeviceChanged, PlaybackEvent::Drained { speak: one }],
        "reported once, and the reply still plays to its end"
    );
    let speakers = rig.finish().await;
    let whole = heard(&reply);
    assert_eq!(bits(&speakers[BUFFER..BUFFER + whole.len()]), bits(&whole), "bit for bit");
}

/// A microphone whose device never gives a buffer, as one stuck in its driver does.
struct Stuck;

impl AudioSource for Stuck {
    fn format(&self) -> StreamFormat {
        StreamFormat { sample_rate_hz: 16_000, channels: 1 }
    }

    fn start(&mut self, _: CaptureCallback) -> Result<Box<dyn AudioStream>, AudioError> {
        Ok(Box::new(Self))
    }
}

impl AudioStream for Stuck {
    fn stop(self: Box<Self>) {}

    fn health(&mut self) -> StreamHealth {
        StreamHealth { stalled: true, ..StreamHealth::default() }
    }
}

#[test]
fn a_microphone_that_gives_nothing_is_logged_by_the_component_once() {
    let ((), captured) = logged(async {
        let config =
            AudioConfig { capture: Some(Arc::new(Mutex::new(Stuck))), ..AudioConfig::default() };
        let running = Running::start(&config, 8);
        sleep(ms(5_000)).await;
        running.stop().await;
    });
    let told = messages(&captured, "the microphone gives no audio");
    assert_eq!(told.len(), 1, "{captured:?}");
}

#[tokio::test(start_paused = true)]
async fn a_lost_device_with_audio_queued_does_not_keep_the_component_awake() {
    let mut rig = Rig::start("lost-quiet");
    let mut stand_in = rig.connect();
    sleep(ms(5)).await;
    stand_in.pcm(speak(1), 0, &tone(0, 24_000)).await;
    lose(&rig, true);
    // The loss is reported and the pump settles.
    sleep(ms(1_000)).await;
    let before = rig.device.asked.load(Ordering::Relaxed);
    sleep(ms(10_000)).await;
    let looks = rig.device.asked.load(Ordering::Relaxed) - before;
    assert!((9..=11).contains(&looks), "one look a second, not one a pump: {looks} in 10 s");
    rig.device.lost.store(false, Ordering::Relaxed);
    let _played = rig.finish().await;
}
