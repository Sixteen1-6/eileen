use eileen_contracts::bus::SpeakCause;
use eileen_contracts::core_io::{AudioCmd, Earcon};
use eileen_contracts::ids::{MonoTime, SpeakId, TurnId};
use eileen_contracts::speech::SpeechCmd;

use super::{DECIDE_NS, DUCK_DB, Out, Phase, Turns, Verdict};

fn speak(n: u64) -> SpeakId {
    SpeakId::from_parts(n, u128::from(n))
}

fn turn(n: u64) -> TurnId {
    TurnId::from_parts(n, u128::from(n))
}

const fn ms(n: u64) -> MonoTime {
    MonoTime(n * 1_000_000)
}

/// A machine speaking `clauses` as utterance 1, every clause ready at 1,000 samples.
fn speaking(clauses: &[&str]) -> Turns {
    let mut turns = Turns::new(false);
    let mut out = Vec::new();
    let clauses: Vec<String> = clauses.iter().map(|c| (*c).to_owned()).collect();
    let count = clauses.len();
    assert!(turns.speak(speak(1), SpeakCause::Reply, "", clauses, &mut out), "it starts");
    for clause in 0..count {
        turns.clause_ready(speak(1), u16::try_from(clause).unwrap(), 1_000, &mut out);
    }
    turns
}

fn stopped(out: &[Out]) -> Option<(u32, bool, bool)> {
    out.iter().find_map(|o| {
        if let Out::Stopped { heard_chars, interrupted, resumed, .. } = o {
            Some((*heard_chars, *interrupted, *resumed))
        } else {
            None
        }
    })
}

#[test]
fn the_phase_follows_the_floor() {
    let mut turns = Turns::new(false);
    assert_eq!(turns.phase(), Phase::Idle, "nobody speaks");
    turns.speech_started(turn(1));
    assert_eq!(turns.phase(), Phase::Hearing, "the user speaks");
    turns.end_of_turn();
    turns.think(turn(1));
    assert_eq!(turns.phase(), Phase::Thinking, "a brain turn is pending");
    let mut out = Vec::new();
    assert!(turns.speak(speak(1), SpeakCause::Reply, "", vec!["Hi.".to_owned()], &mut out), "ok");
    assert_eq!(turns.phase(), Phase::Speaking, "Eileen speaks");
    turns.thought(turn(1));
    turns.close(speak(1), &mut out);
    turns.clause_ready(speak(1), 0, 500, &mut out);
    turns.drained(speak(1), &mut out);
    assert_eq!(turns.phase(), Phase::Idle, "drained and closed: the floor is free");
    assert!(turns.quiet(), "quiet");
}

#[test]
fn a_clone_shares_its_prefix_and_then_diverges() {
    let mut base = speaking(&["One two three.", "Four five six."]);
    let mut out = Vec::new();
    base.barge_in_window(ms(0), speak(1), 1, &mut out);
    let mut resumed = base.clone();
    let mut stopped_here = base.clone();
    assert_eq!(resumed, stopped_here, "clones start equal");
    resumed.resolve_barge_in(Verdict::Resume, &mut out);
    stopped_here.resolve_barge_in(Verdict::Stop, &mut out);
    assert_eq!(resumed.speaking(), Some(speak(1)), "the resumed clone still speaks");
    assert_eq!(stopped_here.speaking(), None, "the stopped clone is silent");
    assert!(base.barge_in(), "the original is untouched");
}

#[test]
fn barge_in_ducks_at_the_first_window_and_pauses_at_the_third_consecutive() {
    let mut turns = speaking(&["A long answer that goes on."]);
    let mut out = Vec::new();
    turns.barge_in_window(ms(1_000), speak(1), 4, &mut out);
    assert_eq!(
        out,
        [
            Out::BargeIn { speak: speak(1) },
            Out::Audio(AudioCmd::Duck { db: DUCK_DB }),
            Out::DecideBy(MonoTime(ms(1_000).0 + DECIDE_NS)),
        ],
        "duck at once and set the decision timer"
    );
    out.clear();
    turns.barge_in_window(ms(1_032), speak(1), 5, &mut out);
    assert!(out.is_empty(), "the second window changes nothing: {out:?}");
    turns.barge_in_window(ms(1_064), speak(1), 6, &mut out);
    assert_eq!(
        out,
        [
            Out::Audio(AudioCmd::Pause { speak: speak(1) }),
            Out::DecideBy(MonoTime(ms(1_064).0 + DECIDE_NS)),
        ],
        "the third consecutive window pauses and re-arms the decision"
    );
    assert!(turns.paused(), "paused");
}

#[test]
fn a_gap_in_the_windows_starts_the_count_again() {
    let mut turns = speaking(&["A long answer that goes on."]);
    let mut out = Vec::new();
    for window in [1, 2, 4, 5] {
        turns.barge_in_window(ms(0), speak(1), window, &mut out);
    }
    assert!(!turns.paused(), "1, 2, then 4, 5: never three in a row");
    turns.barge_in_window(ms(0), speak(1), 6, &mut out);
    assert!(turns.paused(), "4, 5, 6 pauses");
}

#[test]
fn a_duck_that_never_paused_is_undone_at_the_deadline() {
    let mut turns = speaking(&["A long answer."]);
    let mut out = Vec::new();
    turns.barge_in_window(ms(0), speak(1), 1, &mut out);
    out.clear();
    assert!(!turns.barge_in_deadline(&mut out), "nothing for the core to decide");
    assert_eq!(
        out,
        [Out::Audio(AudioCmd::Unduck), Out::BargeInEnded { speak: speak(1) }],
        "unducked"
    );
    assert!(!turns.barge_in(), "the barge-in is over");
}

#[test]
fn a_resume_continues_from_the_paused_sample_and_unducks() {
    let mut turns = speaking(&["One two three four.", "Five six."]);
    let mut out = Vec::new();
    turns.played(speak(1), 0, 600);
    for window in 1..=3 {
        turns.barge_in_window(ms(0), speak(1), window, &mut out);
    }
    turns.played(speak(1), 0, 640);
    assert!(turns.barge_in_deadline(&mut out), "a pause needs a verdict");
    out.clear();
    turns.resolve_barge_in(Verdict::Resume, &mut out);
    assert_eq!(
        out,
        [
            Out::Audio(AudioCmd::Resume { speak: speak(1) }),
            Out::Speech(SpeechCmd::Resume { speak: speak(1) }),
            Out::Audio(AudioCmd::Unduck),
            Out::BargeInEnded { speak: speak(1) },
        ],
        "resume playback and synthesis, then unduck"
    );
    out.clear();
    turns.played(speak(1), 1, 1_000);
    turns.close(speak(1), &mut out);
    turns.drained(speak(1), &mut out);
    assert_eq!(stopped(&out), Some((29, false, true)), "every character heard, resumed");
}

#[test]
fn a_stop_maps_the_samples_played_to_the_heard_prefix() {
    let mut turns = speaking(&["The weather today", "is sunny and warm."]);
    let mut out = Vec::new();
    turns.played(speak(1), 1, 500);
    turns.stop(true, &mut out);
    assert_eq!(
        out.first(),
        Some(&Out::Audio(AudioCmd::Stop { speak: speak(1) })),
        "playback stops first"
    );
    assert_eq!(
        out.get(1),
        Some(&Out::Speech(SpeechCmd::Cancel { speak: speak(1) })),
        "then synthesis is cancelled"
    );
    turns.device_stopped(speak(1), 1, 500, &mut out);
    // "The weather today" (17) plus half of "is sunny and warm." (18 chars, 9 heard).
    assert_eq!(turns.take_heard().as_deref(), Some("The weather today is sunny"), "prefix");
    assert_eq!(stopped(&out), Some((26, true, false)), "26 characters heard, interrupted");
    assert_eq!(turns.rest(), Some("and warm."), "the rest starts at the cut word");
    assert_eq!(turns.take_heard(), None, "the heard prefix is given once");
}

/// Her last word would not be worth a line of its own, nor "go on".
#[test]
fn nothing_is_left_of_a_clause_that_was_cut_at_its_full_stop() {
    let mut turns = speaking(&["It's 12:02 am.", "Rivers run."]);
    let mut out = Vec::new();
    turns.stop(true, &mut out);
    turns.device_stopped(speak(1), 0, 950, &mut out);
    assert_eq!(stopped(&out), Some((13, true, false)), "13 of 14 characters heard");
    assert_eq!(turns.rest(), Some("Rivers run."));
}

/// Her own newer words that stop older ones are no interruption: the stop is reported with what was
/// heard, but the next brain turn is not told of it and "go on" has nothing to go on with.
#[test]
fn only_an_interruption_leaves_the_heard_prefix_for_the_next_turn() {
    let mut turns = speaking(&["The weather today", "is sunny and warm."]);
    let mut out = Vec::new();
    turns.played(speak(1), 1, 500);
    turns.stop(false, &mut out);
    assert_eq!(stopped(&out), Some((26, false, false)), "26 characters heard, not interrupted");
    assert_eq!(turns.take_heard(), None, "nothing for the next turn");
    assert_eq!(turns.rest(), None, "nothing for go on");
}

#[test]
fn a_mute_mid_sentence_counts_through_the_stopped_sample() {
    let mut turns = speaking(&["Café noir."]);
    let mut out = Vec::new();
    turns.played(speak(1), 0, 300);
    turns.set_mute(true, &mut out);
    assert_eq!(turns.speaking(), None, "mute frees the floor at once");
    assert!(out.contains(&Out::Audio(AudioCmd::Stop { speak: speak(1) })));
    assert!(out.contains(&Out::Audio(AudioCmd::SetCapture(false))));
    assert_eq!(stopped(&out), None, "the last report is only a lower bound");
    assert_eq!(turns.take_heard(), None);
    assert_eq!(turns.rest(), None);
    turns.device_stopped(speak(1), 0, 500, &mut out);
    assert_eq!(stopped(&out), Some((4, true, false)), "five characters, trimmed");
    assert_eq!(turns.take_heard().as_deref(), Some("Café"));
    assert_eq!(turns.rest(), Some("noir."));
}

#[test]
fn a_stop_after_one_window_counts_into_the_next_clause() {
    let mut turns = speaking(&["First.", "Rivers run"]);
    let mut out = Vec::new();
    turns.played(speak(1), 0, 1_000);
    turns.barge_in_window(ms(32), speak(1), 1, &mut out);
    turns.resolve_barge_in(Verdict::Stop, &mut out);
    assert!(out.contains(&Out::Audio(AudioCmd::Unduck)));
    assert!(out.contains(&Out::BargeInEnded { speak: speak(1) }));
    turns.device_stopped(speak(2), 0, 0, &mut out);
    assert_eq!(stopped(&out), None, "another utterance cannot settle this one");
    turns.device_stopped(speak(1), 1, 100, &mut out);
    assert_eq!(turns.take_heard().as_deref(), Some("First. R"));
    assert_eq!(stopped(&out), Some((8, true, false)));
    assert_eq!(turns.rest(), Some("Rivers run"));
    out.clear();
    turns.device_stopped(speak(1), 1, 200, &mut out);
    assert!(out.is_empty(), "a duplicate stop cannot end it again");
    assert_eq!(turns.take_heard(), None);
}

#[test]
fn a_stop_at_the_last_sample_leaves_only_the_next_clause_for_go_on() {
    let mut turns = speaking(&["Rivers run.", "Lakes fill."]);
    let mut out = Vec::new();
    turns.played(speak(1), 0, 950);
    turns.stop(true, &mut out);
    turns.device_stopped(speak(1), 0, 1_000, &mut out);
    assert_eq!(turns.take_heard().as_deref(), Some("Rivers run."));
    assert_eq!(stopped(&out), Some((11, true, false)));
    assert_eq!(turns.rest(), Some("Lakes fill."));
}

#[test]
fn marks_that_the_voice_is_silent_on_leave_nothing_for_go_on() {
    let mut turns = speaking(&["Rivers run on ..."]);
    turns.stop(true, &mut Vec::new());
    turns.device_stopped(speak(1), 0, 900, &mut Vec::new());
    assert_eq!(turns.take_heard().as_deref(), Some("Rivers run on ."));
    assert_eq!(turns.rest(), None);
}

#[test]
fn a_stale_drain_cannot_count_a_clause_the_device_stopped_before() {
    let mut turns = speaking(&["Rivers run."]);
    let mut out = Vec::new();
    turns.played(speak(1), 0, 950);
    // Clause 0 ran dry, but its report is still in flight when clause 1 is queued.
    turns.append(speak(1), "", vec!["Lakes fill.".to_owned()], &mut out);
    turns.clause_ready(speak(1), 1, 1_000, &mut out);
    turns.close(speak(1), &mut out);
    turns.stop(true, &mut out);
    turns.drained(speak(1), &mut out);
    assert_eq!(stopped(&out), None, "the drain carries no position");
    turns.device_stopped(speak(1), 0, 1_000, &mut out);
    assert_eq!(stopped(&out), Some((11, true, false)));
    assert_eq!(turns.take_heard().as_deref(), Some("Rivers run."));
    assert_eq!(turns.rest(), Some("Lakes fill."));
}

#[test]
fn a_pause_report_in_flight_takes_precedence_over_a_drain_at_timeout() {
    let mut turns = speaking(&["Rivers run.", "Lakes fill."]);
    let mut out = Vec::new();
    for window in 1..=3 {
        turns.barge_in_window(ms(32 * u64::from(window)), speak(1), window, &mut out);
    }
    turns.stop(true, &mut out);
    turns.drained(speak(1), &mut out);
    turns.device_paused(speak(1), 0, 1_000);
    turns.complete_stop(&mut out);
    assert_eq!(stopped(&out), Some((11, true, false)));
    assert_eq!(turns.take_heard().as_deref(), Some("Rivers run."));
    assert_eq!(turns.rest(), Some("Lakes fill."));
}

#[test]
fn a_stop_between_batches_counts_the_drained_clause_without_a_stop_report() {
    let mut turns = speaking(&["Rivers run."]);
    let mut out = Vec::new();
    turns.played(speak(1), 0, 950);
    turns.drained(speak(1), &mut out);
    turns.append(speak(1), "", vec!["Lakes fill.".to_owned()], &mut out);
    turns.stop(true, &mut out);
    // The queue ran dry before the stop, so the device may have forgotten the utterance.
    turns.complete_stop(&mut out);
    assert_eq!(turns.take_heard().as_deref(), Some("Rivers run."));
    assert_eq!(stopped(&out), Some((11, true, false)));
    assert_eq!(turns.rest(), Some("Lakes fill."));
}

#[test]
fn an_utterance_waits_while_synthesis_is_behind() {
    let mut turns = Turns::new(false);
    let mut out = Vec::new();
    assert!(
        turns.speak(speak(1), SpeakCause::Reply, "", vec!["First.".to_owned()], &mut out),
        "ok"
    );
    turns.clause_ready(speak(1), 0, 100, &mut out);
    turns.drained(speak(1), &mut out);
    assert_eq!(turns.speaking(), Some(speak(1)), "open: more clauses may come");
    turns.append(speak(1), "", vec!["Second.".to_owned()], &mut out);
    turns.close(speak(1), &mut out);
    turns.drained(speak(1), &mut out);
    assert_eq!(turns.speaking(), Some(speak(1)), "the second clause is not ready yet");
    turns.clause_ready(speak(1), 1, 100, &mut out);
    turns.drained(speak(1), &mut out);
    assert_eq!(turns.speaking(), None, "closed, ready and drained: done");
}

#[test]
fn a_speak_done_with_no_clause_frees_the_floor() {
    let mut turns = Turns::new(false);
    let mut out = Vec::new();
    assert!(turns.speak(speak(1), SpeakCause::Reply, "", vec!["Hi.".to_owned()], &mut out), "ok");
    out.clear();
    turns.speak_done(speak(1), &mut out);
    assert_eq!(turns.speaking(), None, "speech was down: nothing will play");
    assert_eq!(stopped(&out), Some((0, false, false)), "ended unheard");
    assert!(
        out.contains(&Out::Unspoken { speak: speak(1), text: "Hi.".to_owned() }),
        "its text goes to the HUD: {out:?}"
    );
    assert_eq!(turns.rest(), None, "where \"go on\" leaves it");
    let mut ready = speaking(&["Played."]);
    ready.speak_done(speak(1), &mut out);
    assert_eq!(ready.speaking(), Some(speak(1)), "with its clauses ready it plays on");
}

/// A closed reply of `clauses`, with nothing synthesized yet.
fn closed(clauses: &[&str]) -> Turns {
    let mut turns = Turns::new(false);
    let mut out = Vec::new();
    let clauses = clauses.iter().map(|clause| (*clause).to_owned()).collect();
    assert!(turns.speak(speak(1), SpeakCause::Reply, "", clauses, &mut out), "it starts");
    turns.close(speak(1), &mut out);
    turns
}

/// What goes to the HUD, and the characters heard once the utterance has ended.
fn ended(out: &[Out]) -> (Vec<&str>, Option<u32>) {
    let unspoken = out
        .iter()
        .filter_map(|o| if let Out::Unspoken { text, .. } = o { Some(&**text) } else { None });
    (unspoken.collect(), stopped(out).map(|(heard, ..)| heard))
}

#[test]
fn a_clause_with_no_sound_never_holds_the_floor() {
    let mut turns = closed(&["One.", "Two.", "Three.", "..."]);
    let mut out = Vec::new();
    turns.clause_ready(speak(1), 0, 1_000, &mut out);
    let mut gap = turns.clone();
    for clause in [1, 2, 3] {
        turns.clause_ready(speak(1), clause, 0, &mut out);
    }
    assert_eq!(turns.speaking(), Some(speak(1)), "the first clause still plays");
    turns.drained(speak(1), &mut out);
    assert_eq!(ended(&out), (vec!["Two. Three."], Some(4)), "the words nobody heard are shown");

    out.clear();
    gap.drained(speak(1), &mut out);
    gap.clause_ready(speak(1), 1, 1_000, &mut out);
    gap.clause_ready(speak(1), 2, 1_000, &mut out);
    gap.clause_ready(speak(1), 3, 0, &mut out);
    assert_eq!(gap.speaking(), Some(speak(1)), "two clauses still play");
    let mut dry = gap.clone();
    gap.drained(speak(1), &mut out);
    assert_eq!(ended(&out), (vec![], Some(16)), "nothing to say in the last one, and no sound");

    out.clear();
    dry.stop(true, &mut out);
    dry.device_stopped(speak(1), 1, 1_000, &mut out);
    dry.clause_ready(speak(1), 3, 0, &mut out);
    assert_eq!(stopped(&out), Some((9, true, false)), "a late one does not end it again");
}

#[test]
fn a_clause_with_no_sound_after_the_queue_ran_dry_ends_a_closed_reply() {
    let mut turns = closed(&["One.", "Two."]);
    let mut out = Vec::new();
    turns.clause_ready(speak(1), 0, 1_000, &mut out);
    turns.drained(speak(1), &mut out);
    assert_eq!(out, [], "the second clause is not ready yet");
    turns.clause_ready(speak(1), 1, 0, &mut out);
    assert_eq!(ended(&out), (vec!["Two."], Some(4)), "no Drained will come for it");
}

#[test]
fn a_reply_with_no_sound_at_all_ends_unheard_and_goes_to_the_hud() {
    let mut turns = closed(&["One.", "Two."]);
    let mut out = Vec::new();
    turns.clause_ready(speak(1), 0, 0, &mut out);
    assert_eq!(turns.speaking(), Some(speak(1)), "the second clause may have some");
    let mut lost = turns.clone();
    turns.clause_ready(speak(1), 1, 0, &mut out);
    assert_eq!(ended(&out), (vec!["One. Two."], Some(0)), "nothing will play");

    out.clear();
    lost.speech_lost(&mut out);
    assert_eq!(ended(&out), (vec!["One. Two."], Some(0)), "nor with the speech process gone");
}

#[test]
fn a_silent_start_waits_for_the_rest_of_an_open_reply() {
    let mut turns = Turns::new(false);
    let mut out = Vec::new();
    assert!(turns.speak(speak(1), SpeakCause::Reply, "", vec!["One.".to_owned()], &mut out), "ok");
    out.clear();
    turns.clause_ready(speak(1), 0, 0, &mut out);
    turns.speak_done(speak(1), &mut out);
    assert_eq!(out, [], "more clauses may come");
    turns.close(speak(1), &mut out);
    assert_eq!(ended(&out), (vec!["One."], Some(0)), "none did");
}

#[test]
fn speech_lost_keeps_the_synthesized_clauses_and_sends_the_rest_to_the_hud() {
    let mut turns = Turns::new(false);
    let mut out = Vec::new();
    let clauses = vec!["One.".to_owned(), "Two.".to_owned(), "Three.".to_owned()];
    assert!(turns.speak(speak(1), SpeakCause::Reply, "", clauses, &mut out), "it starts");
    turns.clause_ready(speak(1), 0, 1_000, &mut out);
    turns.clause_ready(speak(1), 2, 1_000, &mut out);
    out.clear();
    turns.speech_lost(&mut out);
    assert_eq!(
        out,
        [Out::Unspoken { speak: speak(1), text: "Two. Three.".to_owned() }],
        "clause 2 was ready but plays only after clause 1, which never comes"
    );
    assert_eq!(turns.speaking(), Some(speak(1)), "the first clause still plays");
    out.clear();
    turns.drained(speak(1), &mut out);
    assert_eq!(stopped(&out), Some((4, false, false)), "it ends once the first clause played");
}

#[test]
fn speech_lost_before_any_clause_ends_the_utterance_unheard() {
    let mut turns = Turns::new(false);
    let mut out = Vec::new();
    assert!(turns.speak(speak(1), SpeakCause::Reply, "", vec!["Hi.".to_owned()], &mut out));
    out.clear();
    turns.speech_lost(&mut out);
    assert_eq!(turns.speaking(), None, "nothing will play");
    assert_eq!(stopped(&out), Some((0, false, false)), "ended unheard");
    assert!(out.contains(&Out::Unspoken { speak: speak(1), text: "Hi.".to_owned() }), "{out:?}");
    let mut drained = speaking(&["Done."]);
    drained.drained(speak(1), &mut out);
    out.clear();
    drained.speech_lost(&mut out);
    assert_eq!(stopped(&out), Some((5, false, false)), "every sample played: it ends");
}

#[test]
fn a_second_utterance_is_refused_while_one_holds_the_floor() {
    let mut turns = speaking(&["Busy."]);
    let mut out = Vec::new();
    assert!(
        !turns.speak(speak(2), SpeakCause::Announcement, "", vec!["Done.".to_owned()], &mut out),
        "two utterances never overlap"
    );
    assert!(out.is_empty(), "nothing emitted: {out:?}");
}

#[test]
fn muting_stops_speech_stops_capture_and_silences_everything() {
    let mut turns = speaking(&["Something long."]);
    let mut out = Vec::new();
    assert!(turns.set_mute(true, &mut out), "muted");
    assert!(out.contains(&Out::Audio(AudioCmd::SetCapture(false))), "capture stops: {out:?}");
    assert!(out.contains(&Out::Muted(true)), "announced");
    assert_eq!(turns.speaking(), None, "speech stopped");
    out.clear();
    assert!(
        !turns.speak(speak(2), SpeakCause::Reply, "", vec!["Hi.".to_owned()], &mut out),
        "nothing is spoken while muted"
    );
    turns.earcon(Earcon::Routed, &mut out);
    assert!(out.is_empty(), "no earcon while muted: {out:?}");
    assert!(!turns.set_mute(true, &mut out), "muting twice changes nothing");
    assert!(turns.set_mute(false, &mut out), "unmuted");
    assert_eq!(
        out,
        [
            Out::Audio(AudioCmd::SetCapture(true)),
            Out::Muted(false),
            Out::Audio(AudioCmd::Earcon(Earcon::Unmuted)),
        ],
        "capture first, then the change, then its earcon outside the mute"
    );
}

#[test]
fn a_call_cancels_a_pause_and_blocks_new_speech_and_earcons_until_release() {
    let mut turns = speaking(&["A long reply."]);
    let mut out = Vec::new();
    for window in 1..=3 {
        turns.barge_in_window(ms(32 * u64::from(window)), speak(1), window, &mut out);
    }
    assert!(turns.paused(), "paused for a barge-in");
    out.clear();
    turns.set_mic_in_use_elsewhere(true, &mut out);
    assert!(out.contains(&Out::Audio(AudioCmd::Stop { speak: speak(1) })), "stopped");
    assert!(out.contains(&Out::Speech(SpeechCmd::Cancel { speak: speak(1) })), "cancelled");
    assert_eq!(stopped(&out), None, "the device has not confirmed the pause");
    assert!(turns.waiting_for_stop(), "the final position is still owed");
    out.clear();
    turns.resolve_barge_in(Verdict::Resume, &mut out);
    assert!(!turns.barge_in_deadline(&mut out), "the timer can no longer resume it");
    turns.earcon(Earcon::Routed, &mut out);
    let reply = vec!["New reply.".to_owned()];
    assert!(!turns.speak(speak(2), SpeakCause::Reply, "", reply.clone(), &mut out), "blocked");
    turns.device_stopped(speak(1), 0, 400, &mut out);
    assert_eq!(stopped(&out), Some((5, true, false)), "the report settles it during the call");
    assert_eq!(turns.take_heard().as_deref(), Some("A lon"), "the exact prefix");
    assert_eq!(turns.rest(), Some("long reply."), "the rest for \"go on\"");
    out.clear();
    turns.set_mic_in_use_elsewhere(false, &mut out);
    assert!(out.is_empty(), "no resume, speech or earcon: {out:?}");
    assert!(turns.speak(speak(2), SpeakCause::Reply, "", reply, &mut out), "released");
}

#[test]
fn events_for_another_utterance_change_nothing() {
    let mut turns = speaking(&["Mine."]);
    let before = turns.clone();
    let mut out = Vec::new();
    turns.barge_in_window(ms(0), speak(9), 1, &mut out);
    turns.played(speak(9), 0, 10);
    turns.drained(speak(9), &mut out);
    turns.device_stopped(speak(9), 0, 10, &mut out);
    assert_eq!(turns, before, "only the utterance holding the floor counts");
    assert!(out.is_empty(), "nothing emitted: {out:?}");
}
