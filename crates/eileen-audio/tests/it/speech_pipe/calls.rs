//! A call's edges stamped in capture frames (decision D107): the component answers
//! `MicElsewhere` with `MicElsewhereAt`, stamped with the next frame it will capture, and sends it
//! in order with the speech process's events, before every event caused by that frame or a later
//! one.

use std::time::Duration;

use eileen_contracts::core_io::{AudioCmd, Effect};
use eileen_contracts::ids::SpeakId;
use eileen_contracts::speech::VoiceEvent;
use tokio::time::sleep;

use super::{FIRST, Rig, SECOND, Say, Setup, channel_full, clip, speak_cmd, voice};
use crate::support::{logged, ms};

/// What the core heard, cut down to what the order is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Heard {
    Start(u64),
    End(u64),
    Stamp { held: bool, frame: u64 },
}

fn heard(events: Vec<VoiceEvent>) -> Vec<Heard> {
    events
        .into_iter()
        .filter_map(|event| {
            if let VoiceEvent::SpeechStarted { frame, .. } = event {
                Some(Heard::Start(frame))
            } else if let VoiceEvent::EndOfTurn { frame, .. } = event {
                Some(Heard::End(frame))
            } else if let VoiceEvent::MicElsewhereAt { held, frame } = event {
                Some(Heard::Stamp { held, frame })
            } else {
                None
            }
        })
        .collect()
}

#[tokio::test(start_paused = true)]
async fn a_call_is_stamped_with_the_next_frame_and_comes_before_the_speech_it_caused() {
    let mut rig = Rig::start(clip(
        Duration::from_secs(10),
        &[
            Say { at: ms(1_000), len: ms(500), level: FIRST },
            Say { at: ms(3_000), len: ms(500), level: SECOND },
        ],
    ));
    sleep(ms(500)).await;
    let mut stand_in = rig.connect();
    stand_in.run_for(ms(2_000)).await.unwrap();
    let read_before_take = stand_in.newest;
    rig.effect(Effect::Audio(AudioCmd::MicElsewhere(true))).await;
    stand_in.run_for(ms(2_000)).await.unwrap();
    let read_before_release = stand_in.newest;
    rig.effect(Effect::Audio(AudioCmd::MicElsewhere(false))).await;
    stand_in.run_for(ms(500)).await.unwrap();

    let got = heard(voice(&rig.inputs()));
    let [
        Heard::Start(first),
        Heard::End(first_end),
        Heard::Stamp { held: true, frame: taken },
        Heard::Start(second),
        Heard::End(second_end),
        Heard::Stamp { held: false, frame: released },
    ] = got.as_slice()
    else {
        panic!("the stamps come in order with the speech: {got:?}")
    };
    assert!(first < first_end && *first_end < *taken, "{got:?}");
    assert!(*taken > read_before_take, "every frame already written was captured before it");
    // 2.5 s of 32 ms frames, give or take the last device buffer and the pump's 10 ms.
    assert!((76..=82).contains(taken), "the next frame captured, {taken}");
    assert!(*taken <= *second && second < second_end && *second_end < *released, "{got:?}");
    assert!(*released > read_before_release, "{got:?}");
    rig.stop().await;
}

/// The stamps among what the core heard.
fn stamps(rig: &mut Rig) -> Vec<Heard> {
    heard(voice(&rig.inputs()))
        .into_iter()
        .filter(|got| matches!(got, Heard::Stamp { .. }))
        .collect()
}

#[tokio::test(start_paused = true)]
async fn a_stamp_the_cores_full_queue_refused_is_sent_again_once_there_is_room() {
    // A lost release would leave the call open for the core, so every later command would be
    // judged call speech. The queue holds one input, and a `SpeakDone` fills it first.
    let mut rig = Rig::start_with(
        clip(Duration::from_secs(10), &[]),
        Setup { inputs: 1, ..Setup::default() },
    );
    sleep(ms(500)).await;
    rig.speech(speak_cmd(SpeakId::from_parts(1, 1))).await;
    rig.effect(Effect::Audio(AudioCmd::MicElsewhere(false))).await;
    assert_eq!(stamps(&mut rig), [], "the queue was full");
    sleep(ms(1_100)).await;
    let got = stamps(&mut rig);
    assert!(matches!(got.as_slice(), [Heard::Stamp { held: false, .. }]), "sent again: {got:?}");
    rig.stop().await;
}

#[tokio::test(start_paused = true)]
async fn a_call_is_stamped_when_its_edge_comes_though_a_write_is_waiting() {
    let mut rig = Rig::start(clip(Duration::from_secs(20), &[]));
    sleep(Duration::from_secs(6)).await;
    // The stand-in reads nothing, so the replay fills the pipe and the write waits up to its 2 s
    // deadline; the edge comes 100 ms into that wait.
    let _deaf = rig.connect();
    sleep(ms(100)).await;
    rig.effect(Effect::Audio(AudioCmd::MicElsewhere(true))).await;
    sleep(Duration::from_secs(3)).await;
    let got = stamps(&mut rig);
    let [Heard::Stamp { held: true, frame }] = got.as_slice() else { panic!("one stamp: {got:?}") };
    // 6.1 s of 32 ms frames is frame 190, give or take the last device buffer; a stamp read
    // only after the wait would be past 250.
    assert!((186..=194).contains(frame), "stamped when it came, {frame}");
    rig.stop().await;
}

#[test]
fn of_two_edges_that_come_while_the_queue_is_full_only_the_newer_arrives_and_each_counts_once() {
    let ((full, got), captured) = logged(async {
        // The queue holds one input, and a `SpeakDone` fills it first; the take and the release
        // both come before there is room, and the link tries the owed stamp on every turn.
        let mut rig = Rig::start_with(
            clip(Duration::from_secs(10), &[]),
            Setup { inputs: 1, ..Setup::default() },
        );
        sleep(ms(500)).await;
        rig.speech(speak_cmd(SpeakId::from_parts(1, 1))).await;
        rig.effect(Effect::Audio(AudioCmd::MicElsewhere(true))).await;
        rig.effect(Effect::Audio(AudioCmd::MicElsewhere(false))).await;
        sleep(ms(300)).await;
        let full = stamps(&mut rig);
        sleep(ms(1_100)).await;
        let got = stamps(&mut rig);
        rig.stop().await;
        (full, got)
    });
    assert_eq!(full, [], "the queue was full");
    assert!(matches!(got.as_slice(), [Heard::Stamp { held: false, .. }]), "the newer: {got:?}");
    assert_eq!(
        channel_full(&captured, "core.inputs"),
        [(Some(1), Some(2))],
        "each refused edge counted the first time only, however often it was tried"
    );
}
