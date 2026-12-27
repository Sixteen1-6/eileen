use eileen_contracts::ids::SpeakId;
use eileen_contracts::speech::VoiceEvent;

use super::{
    Canceller, EnergyDetector, EnergyFallback, EnergyWindow, ONSET_WINDOWS, SILENCE_DBFS, WINDOW,
    WindowAssembler,
};
use crate::aec::{CHUNK, ChunkReport, Reference};
use crate::ring::CaptureFlags;

/// The reference level of a window the canceller ran against nothing that sounded.
const NO_REFERENCE: f32 = SILENCE_DBFS;

/// A window whose level is `dbfs`: a square wave, whose mean square is its amplitude squared.
fn at(dbfs: f32) -> [f32; WINDOW] {
    let amplitude = 10_f32.powf(dbfs / 20.0);
    std::array::from_fn(|n| if n % 2 == 0 { amplitude } else { -amplitude })
}

/// Feeds `windows`, each as the canceller passed it whole, and returns what the detector made
/// of each.
fn feed(
    detector: &mut EnergyDetector,
    windows: &[[f32; WINDOW]],
    other: bool,
) -> Vec<EnergyWindow> {
    windows
        .iter()
        .map(|window| detector.window(window, window, NO_REFERENCE, other, Canceller::Converged))
        .collect()
}

/// A detector whose floor settled on `dbfs`.
fn settled_on(dbfs: f32) -> EnergyDetector {
    let mut detector = EnergyDetector::new();
    let quiet = feed(&mut detector, &vec![at(dbfs); 10], false);
    assert!(quiet.iter().all(|window| !window.speech), "the floor itself is not speech");
    detector
}

#[test]
fn an_onset_comes_at_the_third_speech_window_and_once_per_run() {
    let mut detector = settled_on(-70.0);
    let mut windows = vec![at(-30.0); 6];
    windows.push(at(-70.0));
    windows.extend([at(-30.0); 4]);
    let seen = feed(&mut detector, &windows, false);

    let runs: Vec<u32> = seen.iter().map(|window| window.run).collect();
    assert_eq!(runs, [1, 2, 3, 4, 5, 6, 0, 1, 2, 3, 4], "speech windows in a row");
    let onsets: Vec<usize> =
        seen.iter().enumerate().filter(|(_, window)| window.onset).map(|(n, _)| n).collect();
    assert_eq!(onsets, [2, 9], "the third window of each run, once each");
    assert_eq!(ONSET_WINDOWS, 3, "96 ms, where barge-in pauses playback");
}

#[test]
fn other_audio_asks_six_more_decibels_over_the_floor() {
    // 15 dB over the floor: over the 12 dB margin, under the 18 dB one.
    let mut detector = settled_on(-52.0);
    let seen = feed(&mut detector, &[at(-37.0); 3], true);
    assert!(seen.iter().all(|window| !window.speech), "not speech while other audio plays");

    let mut detector = settled_on(-52.0);
    let seen = feed(&mut detector, &[at(-37.0); 3], false);
    assert!(seen.iter().all(|window| window.speech), "speech otherwise");
    assert!(seen[2].onset, "and an onset at the third");

    let mut detector = settled_on(-52.0);
    let seen = feed(&mut detector, &[at(-32.0); 3], true);
    assert!(seen[2].onset, "20 dB over the floor counts with other audio too");
}

#[test]
fn a_window_under_minus_40_dbfs_is_never_speech() {
    let mut detector = settled_on(-100.0);
    let seen = feed(&mut detector, &[at(-41.0); 5], false);
    assert!(seen.iter().all(|window| !window.speech), "59 dB over the floor, but too quiet");
    let seen = feed(&mut detector, &[at(-39.0); 3], false);
    assert!(seen[2].onset, "a voice at -39 dBFS counts");
}

#[test]
fn a_window_the_canceller_took_more_than_6_db_from_is_not_speech() {
    // A loud remainder of echo: -30 dBFS after the canceller, from -22 dBFS at the microphone.
    let mut detector = settled_on(-70.0);
    let (cancelled, heard) = (at(-30.0), at(-22.0));
    let seen: Vec<EnergyWindow> = (0..5)
        .map(|_| detector.window(&cancelled, &heard, NO_REFERENCE, false, Canceller::Converged))
        .collect();
    assert!(seen.iter().all(|window| !window.speech), "8 dB cancelled: echo, not a voice");

    // Bypassed, the 8 dB came off in noise suppression, which a voice can lose as it starts.
    let seen: Vec<EnergyWindow> = (0..3)
        .map(|_| detector.window(&cancelled, &heard, NO_REFERENCE, false, Canceller::Bypassed))
        .collect();
    assert!(seen[2].onset, "8 dB suppressed with AEC3 bypassed: a voice");

    // A voice over the echo, after a quiet window ends that run: -23 dBFS after the canceller,
    // from -21 dBFS.
    let quiet = at(-70.0);
    assert!(
        !detector.window(&quiet, &quiet, NO_REFERENCE, false, Canceller::Converged).speech,
        "a quiet window"
    );
    let (cancelled, heard) = (at(-23.0), at(-21.0));
    let seen: Vec<EnergyWindow> = (0..3)
        .map(|_| detector.window(&cancelled, &heard, NO_REFERENCE, false, Canceller::Converged))
        .collect();
    assert!(seen[2].onset, "2 dB cancelled: a voice");
}

#[test]
fn digital_silence_keeps_the_level_finite() {
    let mut detector = EnergyDetector::new();
    let seen = feed(&mut detector, &[[0.0; WINDOW]; 4], false);
    assert!(seen.iter().all(|window| !window.speech), "silence is not speech");
    let seen = feed(&mut detector, &[at(-30.0); 3], false);
    assert!(seen[2].onset, "and speech after it still counts");
}

#[test]
fn the_floor_rises_to_a_steady_noise_and_drops_at_once() {
    // A fan that starts at -35 dBFS over a quiet room counts once, then stops counting as the
    // floor rises 5 dB a second: 23 dB takes 4.6 s, 144 windows.
    let mut detector = settled_on(-70.0);
    let seen = feed(&mut detector, &vec![at(-35.0); 180], false);
    let onsets = seen.iter().filter(|window| window.onset).count();
    assert_eq!(onsets, 1, "one onset when the noise starts");
    let last_speech = seen.iter().rposition(|window| window.speech).unwrap();
    assert!((130..=150).contains(&last_speech), "speech until window {last_speech}");

    // The floor drops to a quieter window at once, so speech over the quiet room counts again.
    let seen = feed(&mut detector, &[at(-70.0), at(-35.0), at(-35.0), at(-35.0)], false);
    assert!(seen[3].onset, "an onset over the room's own floor");
}

#[test]
fn the_first_window_sets_the_floor() {
    // A noise present from the start never counts.
    let mut detector = EnergyDetector::new();
    let seen = feed(&mut detector, &vec![at(-35.0); 50], false);
    assert!(seen.iter().all(|window| !window.speech), "a noise from the start is the floor");
}

#[test]
fn no_window_is_speech_while_aec3_learns_the_room() {
    // Echo AEC3 has not learned yet: as loud as a voice, and little taken.
    let mut detector = settled_on(-70.0);
    let loud = at(-25.0);
    let seen: Vec<EnergyWindow> = (0..5)
        .map(|_| detector.window(&loud, &loud, NO_REFERENCE, false, Canceller::Learning))
        .collect();
    assert!(seen.iter().all(|window| !window.speech), "nothing counts while AEC3 learns");
    assert!(seen.iter().all(|window| window.short_db.is_infinite()), "and nothing comes close");

    // Once it has learned the room, the same windows count.
    let seen = feed(&mut detector, &[loud; 3], false);
    assert!(seen[2].onset, "an onset once AEC3 has converged");
    assert!(seen.iter().all(|window| window.short_db <= 0.0), "speech is short by nothing");
}

/// Feeds `count` windows of what the speakers play at `reference_dbfs`, which the room returns
/// `gain_db` down to the microphone and the canceller takes `taken_db` from, with other audio
/// playing.
fn echo(
    detector: &mut EnergyDetector,
    count: usize,
    reference_dbfs: f32,
    gain_db: f32,
    taken_db: f32,
) -> Vec<EnergyWindow> {
    let heard = at(reference_dbfs + gain_db);
    let cancelled = at(reference_dbfs + gain_db - taken_db);
    (0..count)
        .map(|_| detector.window(&cancelled, &heard, reference_dbfs, true, Canceller::Converged))
        .collect()
}

/// A detector that learned, over windows a converged AEC3 took 45 dB from, that the room
/// returns the speakers 10 dB down.
fn learned_a_room_10_db_down() -> EnergyDetector {
    let mut detector = EnergyDetector::new();
    let cancelled = echo(&mut detector, 20, -26.0, -10.0, 45.0);
    assert!(cancelled.iter().all(|window| !window.speech), "cancelled echo is not speech");
    detector
}

/// #316: AEC3 can lose the room for a moment over music, as at a loud attack, and pass the
/// echo nearly whole. The microphone then holds no more than the reference explains, which a
/// voice in the room would raise.
#[test]
fn a_window_the_reference_explains_is_not_speech_however_little_the_canceller_took() {
    let mut detector = learned_a_room_10_db_down();
    let lost = echo(&mut detector, 5, -19.0, -10.0, 2.0);
    assert!(lost.iter().all(|window| !window.speech), "echo AEC3 let through: {lost:?}");
    // Each window falls 3 dB short of the margin over the echo, less what the learned gain has
    // fallen since (0.1 dB a window).
    for (n, window) in (1_u8..).zip(&lost) {
        let short = 3.0 - 0.096 * f32::from(n);
        assert!((window.short_db - short).abs() < 0.01, "{short:.2} dB short: {window:?}");
    }

    // The speakers fall silent, but the last of the echo still reaches the microphone in the
    // next window: the previous window's reference explains it.
    let heard = at(-29.0);
    let cancelled = at(-31.0);
    let tail = detector.window(&cancelled, &heard, NO_REFERENCE, true, Canceller::Converged);
    assert!(!tail.speech, "the echo's tail after the speakers stopped: {tail:?}");

    // A voice over the same passage raises the microphone well over the echo, and counts.
    let mut detector = learned_a_room_10_db_down();
    let heard = at(-19.5);
    let cancelled = at(-20.0);
    let voice: Vec<EnergyWindow> = (0..3)
        .map(|_| detector.window(&cancelled, &heard, -19.0, true, Canceller::Converged))
        .collect();
    assert!(voice[2].onset, "a voice over the music: {voice:?}");
}

/// The echo's gain follows the room down by 3 dB a second, as when the user turns the speakers
/// down, and up by at most 1 dB a window, so one window of a voice AEC3 held back at its start
/// cannot make the detector deaf to the rest of it.
#[test]
fn the_echo_gain_falls_three_decibels_a_second_and_rises_one_decibel_a_window() {
    let mut detector = learned_a_room_10_db_down();
    // A second of windows that teach nothing: the reference silent.
    let quiet = at(-80.0);
    for _ in 0..31 {
        detector.window(&quiet, &quiet, NO_REFERENCE, false, Canceller::Converged);
    }
    // 31 windows of 32 ms fall 2.98 dB, and this window a further 0.1 dB, so a microphone the
    // room's old gain explains exactly now clears the 3 dB margin by 0.07 dB.
    let probe = detector.window(&at(-31.0), &at(-29.0), -19.0, true, Canceller::Converged);
    assert!((probe.short_db - (3.0 - 3.07)).abs() < 0.02, "fallen by 3.07 dB: {probe:?}");

    // Windows AEC3 took 45 dB from, with the room 4 dB louder than its old gain, raise the gain
    // by at most 1 dB a window. The first is judged against the probe's louder reference, still
    // in its lookback, so it teaches only -13 dB, 0.17 dB over the fallen gain; the second
    // teaches the new room and raises the gain 1 dB less the fall: 0.88 dB over both.
    echo(&mut detector, 2, -26.0, -6.0, 45.0);
    let probe = detector.window(&at(-27.0), &at(-25.0), -19.0, true, Canceller::Converged);
    assert!((probe.short_db - -3.19).abs() < 0.02, "risen by 0.88 dB: {probe:?}");

    // Windows that keep teaching the louder room bring the gain up to it within ten.
    echo(&mut detector, 10, -26.0, -6.0, 45.0);
    let probe = detector.window(&at(-27.0), &at(-25.0), -19.0, true, Canceller::Converged);
    assert!((probe.short_db - (3.0 - 0.1)).abs() < 0.02, "the room 6 dB down: {probe:?}");
}

/// Windows that hold the room's noise rather than echo teach nothing, though AEC3 and noise
/// suppression take 20 dB from them: in a fade or between words the reference is faint, and
/// the microphone's level over it would make the gain far too high.
#[test]
fn noise_under_a_faint_reference_teaches_no_echo_gain() {
    let mut detector = learned_a_room_10_db_down();
    for _ in 0..10 {
        detector.window(&at(-78.0), &at(-55.0), -75.0, true, Canceller::Converged);
    }
    let heard = at(-19.5);
    let cancelled = at(-20.0);
    let voice: Vec<EnergyWindow> = (0..3)
        .map(|_| detector.window(&cancelled, &heard, -19.0, true, Canceller::Converged))
        .collect();
    assert!(voice[2].onset, "a voice over the music after the quiet: {voice:?}");
}

/// Whatever the detector learned of the echo goes once AEC3 learns the room again, after its
/// reference changed.
#[test]
fn the_echo_gain_is_learned_again_with_the_room() {
    let mut detector = learned_a_room_10_db_down();
    let learning = at(-40.0);
    detector.window(&learning, &learning, -19.0, true, Canceller::Learning);
    // With nothing learned, only the other thresholds judge: AEC3 took 2 dB, so this is speech.
    let probe = detector.window(&at(-31.0), &at(-29.0), -19.0, true, Canceller::Converged);
    assert!(probe.speech, "nothing learned of the echo yet: {probe:?}");
}

/// A report of a chunk cancelled against the loopback.
const fn report(learning: bool, other_audio: bool) -> ChunkReport {
    ChunkReport {
        reference: Reference::Loopback,
        reference_power: 0.0,
        learning,
        repaired: false,
        flags: CaptureFlags { playback: false, other_audio },
    }
}

#[test]
fn a_window_pairs_its_samples_and_carries_the_flags_of_every_chunk_it_spans() {
    // Sixteen 10 ms chunks make five 32 ms windows. Chunk 3 (samples 480 to 640) spans windows 0
    // and 1, and chunk 9 (1,440 to 1,600) windows 2 and 3. The canceller passes each chunk at
    // half amplitude, 6.02 dB down.
    let mut assembler = WindowAssembler::new();
    let mut windows = Vec::new();
    for k in 0..16 {
        let mic: [f32; CHUNK] =
            std::array::from_fn(|n| if (k * CHUNK + n).is_multiple_of(2) { 0.1 } else { -0.1 });
        let out = mic.map(|sample| 0.5 * sample);
        let flags = report(k == 9, k == 3);
        windows.extend(assembler.push(&out, &mic, flags));
    }
    assert_eq!(windows.len(), 5, "a window every 512 samples");
    let other: Vec<bool> = windows.iter().map(|window| window.other_audio).collect();
    assert_eq!(other, [true, true, false, false, false], "chunk 3's other audio in both windows");
    let canceller: Vec<Canceller> = windows.iter().map(|window| window.canceller).collect();
    let (converged, learning) = (Canceller::Converged, Canceller::Learning);
    assert_eq!(
        canceller,
        [converged, converged, learning, learning, converged],
        "chunk 9's learning in both windows"
    );
    for window in &windows {
        let taken = window.heard_dbfs - window.level_dbfs;
        assert!((taken - 6.02).abs() < 0.01, "each window beside its own microphone samples");
        assert!((window.heard_dbfs + 20.0).abs() < 0.01, "the microphone at -20 dBFS");
    }
}

#[test]
fn a_bypassed_chunk_leaves_a_window_bypassed_only_if_all_its_chunks_were() {
    let bypassed = ChunkReport { reference: Reference::Bypassed, ..report(false, false) };
    let mut assembler = WindowAssembler::new();
    let silence = [0.0; CHUNK];
    let mut windows = Vec::new();
    for k in 0..16 {
        let chunk = if k == 10 { report(false, false) } else { bypassed };
        windows.extend(assembler.push(&silence, &silence, chunk));
    }
    let canceller: Vec<Canceller> = windows.iter().map(|window| window.canceller).collect();
    let (bypassed, converged) = (Canceller::Bypassed, Canceller::Converged);
    assert_eq!(
        canceller,
        [bypassed, bypassed, bypassed, converged, bypassed],
        "chunk 10's AEC3, inside window 3"
    );
}

#[test]
fn judging_a_window_allocates_nothing() {
    let mut detector = settled_on(-70.0);
    let loud = at(-30.0);
    let quiet = at(-70.0);
    let cancellers = [Canceller::Converged, Canceller::Bypassed, Canceller::Learning];
    let mut onsets = 0;
    let counted = allocation_counter::measure(|| {
        for n in 0..64 {
            let window = if n % 8 < 5 { &loud } else { &quiet };
            let canceller = cancellers[(n / 8) % 3];
            onsets += u32::from(
                detector.window(window, window, NO_REFERENCE, n % 16 < 8, canceller).onset,
            );
        }
    });
    assert_eq!(counted, allocation_counter::AllocationInfo::default(), "no allocation or free");
    assert!(onsets > 0, "the loop judged speech");
}

#[test]
fn assembling_windows_allocates_nothing() {
    let mut assembler = WindowAssembler::new();
    let loud: [f32; CHUNK] =
        std::array::from_fn(|n| if n.is_multiple_of(2) { 0.03 } else { -0.03 });
    let quiet = [0.0; CHUNK];
    let mut windows = 0;
    let counted = allocation_counter::measure(|| {
        for k in 0..200 {
            let chunk = if k % 40 < 20 { &loud } else { &quiet };
            let judged = assembler.push(chunk, chunk, report(k < 10, k % 50 < 25));
            windows += u32::from(judged.is_some());
        }
    });
    assert_eq!(counted, allocation_counter::AllocationInfo::default(), "no allocation or free");
    assert_eq!(windows, 62, "a window every 3.2 chunks");
}

#[test]
fn fallback_counts_quiet_windows_and_wraps_during_and_before_speech() {
    let speak = SpeakId::from_parts(1, 1);
    let mut fallback = EnergyFallback::new();
    // Two runs separated by a quiet window. Make the edges exact even where a chunk
    // straddles two windows. The first window of playback is numbered 1.
    let mut events = Vec::new();
    for chunk in 0..(265 * WINDOW / CHUNK) {
        let audio = std::array::from_fn(|i| {
            let window = (chunk * CHUNK + i) / WINDOW + 1;
            if matches!(window, 254..=257 | 259..=261) { 0.05 } else { 0.0 }
        });
        if let Some(event) = fallback.push(&audio, &audio, report(false, false), Some(speak), false)
        {
            events.push((chunk + 1, event));
        }
    }
    let expected = [(254, 254), (255, 255), (256, 0), (257, 1), (259, 3), (260, 4), (261, 5)].map(
        |(place, window)| {
            let at_chunk = (place * WINDOW).div_ceil(CHUNK);
            (at_chunk, VoiceEvent::BargeInWindow { speak, window, prob_pct: 100 })
        },
    );
    assert_eq!(events, expected, "each speech window as soon as its last sample arrives");
}

#[test]
fn fallback_tracks_playback_across_connections_but_starts_each_outage_fresh() {
    let speak = SpeakId::from_parts(1, 1);
    let mut fallback = EnergyFallback::new();
    let mut feed_chunk = |level, connected| {
        let audio = [level; CHUNK];
        fallback.push(&audio, &audio, report(false, false), Some(speak), connected)
    };
    // Start with a quiet floor and part of a loud window, then reconnect. Even the
    // partially filled window must be gone at the next disconnect.
    for chunk in 0..819 {
        let level = if chunk < 4 { 0.0 } else { 0.05 };
        assert_eq!(feed_chunk(level, chunk >= 6), None);
    }
    // Playback has lasted 8,190 ms (255 full windows and 30 ms). The next five windows
    // set a loud floor, then five quiet ones let it drop. Counting the entire last
    // chunk instead of just the completed window would put some events a window ahead.
    for chunk in 0..32 {
        assert_eq!(feed_chunk(if chunk < 16 { 0.05 } else { 0.0 }, false), None);
    }
    let events: Vec<_> = (0..16).filter_map(|_| feed_chunk(0.05, false)).collect();
    assert_eq!(
        events,
        [10, 11, 12, 13, 14].map(|window| VoiceEvent::BargeInWindow {
            speak,
            window,
            prob_pct: 100,
        })
    );
}

#[test]
fn fallback_only_interrupts_the_current_utterance() {
    let first = SpeakId::from_parts(1, 1);
    let next = SpeakId::from_parts(1, 2);
    let mut fallback = EnergyFallback::new();
    let mut feed_chunk = |playing, level, learning| {
        let audio = [level; CHUNK];
        fallback.push(&audio, &audio, report(learning, false), playing, false)
    };
    // The room sets the floor before playback. Speech without an utterance has no target.
    for chunk in 0..16 {
        assert_eq!(feed_chunk(None, if chunk < 8 { 0.0 } else { 0.05 }, false), None);
    }
    // Count the five windows while AEC3 learns, but report none. Leave a partial
    // window behind when the next utterance takes over.
    for _ in 0..16 {
        assert_eq!(feed_chunk(Some(first), 0.05, true), None);
    }
    let events: Vec<_> = (0..6).filter_map(|_| feed_chunk(Some(first), 0.05, false)).collect();
    assert_eq!(events, [VoiceEvent::BargeInWindow { speak: first, window: 6, prob_pct: 100 }]);
    for _ in 0..3 {
        assert_eq!(feed_chunk(Some(next), 0.05, false), None);
    }
    assert_eq!(
        feed_chunk(Some(next), 0.05, false),
        Some(VoiceEvent::BargeInWindow { speak: next, window: 1, prob_pct: 100 })
    );
    for _ in 0..8 {
        assert_eq!(feed_chunk(None, 0.05, false), None);
    }
    // The same utterance resumes 120 ms after it began. Its first complete window
    // after the pause ends at 152 ms, in place 4, with no samples from the pause.
    let resumed: Vec<_> = (0..4).filter_map(|_| feed_chunk(Some(next), 0.05, false)).collect();
    assert_eq!(resumed, [VoiceEvent::BargeInWindow { speak: next, window: 4, prob_pct: 100 }]);
}

#[test]
fn fallback_allocates_nothing_even_when_the_connection_changes() {
    let speak = SpeakId::from_parts(1, 1);
    let mut emitted = 0;
    let counted = allocation_counter::measure(|| {
        let mut fallback = EnergyFallback::new();
        for connected in [false, true, false] {
            for chunk in 0..32 {
                let audio = [if chunk < 16 { 0.0 } else { 0.05 }; CHUNK];
                let event =
                    fallback.push(&audio, &audio, report(false, false), Some(speak), connected);
                emitted += u32::from(event.is_some());
            }
        }
    });
    assert_eq!(counted, allocation_counter::AllocationInfo::default(), "no allocation or free");
    assert_eq!(emitted, 10, "five speech windows during each outage");
}
