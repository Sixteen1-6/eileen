//! The echo stage on its own, with no device: Eileen's reply handed to the tap as the render
//! callback hands it, the microphone hearing its echo 30 ms later at -10 dB, and frames taken as
//! the ring's reader takes them. The voices are `aec::tests`' synthetic ones, the same bits on
//! every platform.

use std::time::Duration;

use allocation_counter::AllocationInfo;
use eileen_contracts::speech::AUDIO_FRAME_SAMPLES;

use super::{Echo, Line, Tap, reference};
use crate::aec::tests::{command, db, eileen, mean_square};
use crate::aec::{CHUNK, Reference};
use crate::capture::to_i16;
use crate::ring::RingFrame;
use crate::stream::StreamFormat;

const MONO_16K: StreamFormat = StreamFormat { sample_rate_hz: 16_000, channels: 1 };
const RATE: usize = 16_000;
const ECHO_DELAY: usize = 480;
const ECHO_GAIN: f32 = 0.3;
const ERLE_FLOOR_DB: f32 = 20.0;

const fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// `samples` cut or padded with silence to `len`.
fn sized(mut samples: Vec<f32>, len: usize) -> Vec<f32> {
    samples.resize(len, 0.0);
    samples
}

/// What the microphone hears of `her` from the speakers, with `near` spoken in the room.
fn heard(her: &[f32], near: &[f32]) -> Vec<f32> {
    let mut mic = vec![0.0; her.len()];
    for (at, sample) in mic.iter_mut().enumerate() {
        let echo = at.checked_sub(ECHO_DELAY).and_then(|from| her.get(from)).copied();
        *sample = ECHO_GAIN * echo.unwrap_or_default() + near.get(at).copied().unwrap_or_default();
    }
    mic
}

/// A frame numbered `seq` of capture stream `stream`, captured `at`.
fn frame(seq: u64, stream: u64, at: Duration, samples: &[i16]) -> RingFrame {
    RingFrame::numbered(seq, stream, at, &samples.try_into().unwrap())
}

/// What came out of the stage, and what each chunk was cancelled against.
struct Out {
    samples: Vec<f32>,
    frames: Vec<RingFrame>,
    references: Vec<Option<Reference>>,
}

impl Out {
    /// The mean square of `samples` over seconds `from` to `to`.
    fn energy(samples: &[f32], from: usize, to: usize) -> f32 {
        mean_square(&samples[from * RATE..to * RATE])
    }
}

/// Runs the stage over `mic`, with `her` given to the tap 10 ms at a time at its own time, as
/// the render callback gives it, and `loopback` given to a loopback's tap the same way.
fn run(her: &[f32], mic: &[f32], loopback: Option<&[f32]>) -> Out {
    run_late(her, mic, loopback, 0)
}

/// [`run`] with each 10 ms of the loopback handed over `lag` ms after it ends, as a loopback
/// delivers a buffer once it has captured it: what came by a frame's end goes before the frame.
fn run_late(her: &[f32], mic: &[f32], loopback: Option<&[f32]>, lag: u64) -> Out {
    let (mut tap, own) = reference(MONO_16K).unwrap();
    let mut echo = Echo::new(own);
    let mut loopback_tap = loopback.map(|_| {
        let (tap, line) = reference(MONO_16K).unwrap();
        echo.set_loopback(Some(line));
        tap
    });
    let mut out = Out { samples: Vec::new(), frames: Vec::new(), references: Vec::new() };
    let mut pending = Vec::new();
    let mut seq = 0_u64;
    let mut delivered = 0_u64;
    for (k, chunk) in mic.chunks(CHUNK).enumerate() {
        let at = ms(u64::try_from(k).unwrap() * 10);
        tap.push(&her[k * CHUNK..(k + 1) * CHUNK], at);
        pending.extend_from_slice(chunk);
        if pending.len() >= AUDIO_FRAME_SAMPLES {
            let samples: Vec<i16> = pending.drain(..AUDIO_FRAME_SAMPLES).map(to_i16).collect();
            seq += 1;
            if let (Some(tap), Some(loopback)) = (loopback_tap.as_mut(), loopback) {
                while (delivered + 1) * 10 + lag <= seq * 32 {
                    let from = usize::try_from(delivered).unwrap() * CHUNK;
                    let Some(piece) = loopback.get(from..from + CHUNK) else { break };
                    tap.push(piece, ms(delivered * 10));
                    delivered += 1;
                }
            }
            let at = ms((seq - 1) * 32);
            echo.push(&frame(seq, 1, at, &samples));
            out.references.push(echo.last_reference());
            while let Some(frame) = echo.pop() {
                out.samples.extend(frame.samples.iter().map(|s| f32::from(*s) / 32_767.0));
                out.frames.push(frame);
            }
        }
    }
    out
}

/// The references AEC3 ran against, each once, in the order first used.
fn ran_against(out: &Out) -> Vec<Reference> {
    let mut used = Vec::new();
    for reference in out.references.iter().flatten() {
        if *reference != Reference::Bypassed && !used.contains(reference) {
            used.push(*reference);
        }
    }
    used
}

#[test]
fn her_reply_heard_by_the_microphone_is_taken_out_past_the_erle_floor() {
    let her = sized(eileen(), 10 * RATE);
    let mic = heard(&her, &[]);
    let out = run(&her, &mic, None);
    // From 4 s, once AEC3 has learned the room from 3 s of her voice.
    let erle = db(Out::energy(&mic, 4, 9) / Out::energy(&out.samples, 4, 9));
    assert!(erle >= ERLE_FLOOR_DB, "ERLE {erle:.1} dB, under the {ERLE_FLOOR_DB} dB floor");
    assert_eq!(ran_against(&out), [Reference::OwnPcm], "her own PCM, with no loopback");
    let sounding: Vec<bool> = (0..out.frames.len())
        .map(|k| {
            let (from, to) =
                (k * AUDIO_FRAME_SAMPLES / CHUNK, ((k + 1) * AUDIO_FRAME_SAMPLES).div_ceil(CHUNK));
            (from..to).any(|c| mean_square(&her[c * CHUNK..(c + 1) * CHUNK]) >= 1e-6)
        })
        .collect();
    let flagged: Vec<bool> = out.frames.iter().map(|f| f.flags.playback).collect();
    assert_eq!(flagged, sounding, "the playback flag on each frame in which she sounds");
    assert!(out.frames.iter().all(|f| !f.flags.other_audio), "her own voice is not other audio");
}

#[test]
fn a_voice_over_her_reply_keeps_its_energy() {
    let her = sized(eileen(), 10 * RATE);
    let mut near = vec![0.0; 6 * RATE];
    near.extend(command());
    let without = run(&her, &heard(&her, &[]), None);
    let with = run(&her, &heard(&her, &near), None);
    let spoken = Out::energy(&near, 6, 8);
    let kept =
        db((Out::energy(&with.samples, 6, 8) - Out::energy(&without.samples, 6, 8)) / spoken);
    assert!((-6.0..=1.0).contains(&kept), "the voice kept {kept:.1} dB of its energy");
}

#[test]
fn every_frame_comes_out_in_order_with_its_number_and_time_at_most_one_frame_late() {
    let her = sized(eileen(), 2 * RATE);
    let mic = heard(&her, &[]);
    let (mut tap, own) = reference(MONO_16K).unwrap();
    let mut echo = Echo::new(own);
    tap.push(&her, ms(0));
    let mut out = Vec::new();
    for (n, heard) in (1_u64..).zip(mic.as_chunks::<AUDIO_FRAME_SAMPLES>().0) {
        let samples: Vec<i16> = heard.iter().copied().map(to_i16).collect();
        echo.push(&frame(n, 1, ms((n - 1) * 32), &samples));
        while let Some(done) = echo.pop() {
            out.push((done.seq(), done.captured_at));
        }
        let held = n - u64::try_from(out.len()).unwrap();
        assert!(held <= 1, "frame {n}: {held} held");
        // Every fifth frame ends on a chunk's end, and none is held.
        assert_eq!(held == 0, n % 5 == 0, "frame {n}");
    }
    let expected: Vec<_> =
        (1..=u64::try_from(out.len()).unwrap()).map(|n| (n, ms((n - 1) * 32))).collect();
    assert_eq!(out, expected, "numbers and times as they were taken");
}

#[test]
fn a_frame_after_a_gap_completes_the_one_before_it() {
    let (_tap, own) = reference(MONO_16K).unwrap();
    let mut echo = Echo::new(own);
    let quiet = [100_i16; AUDIO_FRAME_SAMPLES];
    echo.push(&frame(1, 1, ms(0), &quiet));
    assert!(echo.pop().is_none(), "its last 32 samples wait for the next chunk");
    // A frame lost at the handoff: the next one comes 64 ms on.
    echo.push(&frame(3, 1, ms(64), &quiet));
    assert_eq!(echo.pop().map(|f| f.seq()), Some(1), "the first, completed with silence");
    // And a new stream after a mute starts afresh.
    echo.restart();
    assert!(echo.pop().is_none(), "nothing taken before the mute comes out");
    echo.push(&frame(4, 2, ms(0), &quiet));
    echo.push(&frame(5, 2, ms(32), &quiet));
    assert_eq!(echo.pop().map(|f| f.seq()), Some(4));
}

/// The 10 ms the line holds from sample `from`.
fn read(line: &mut Line, from: u64) -> [f32; CHUNK] {
    let mut out = [0.0; CHUNK];
    line.read(from, &mut out);
    out
}

#[test]
fn a_reference_is_placed_by_its_time_and_silence_fills_where_none_came() {
    let (mut tap, mut line) = reference(MONO_16K).unwrap();
    tap.push(&[0.5; CHUNK], ms(100));
    assert_eq!(read(&mut line, 1_600), [0.5; CHUNK], "at 100 ms");
    assert_eq!(read(&mut line, 4_800), [0.0; CHUNK], "nothing played at 300 ms");
    assert_eq!(read(&mut line, 0), [0.0; CHUNK], "nor before");
}

#[test]
fn stamps_within_5_ms_run_on_and_further_ones_move_the_line() {
    let (mut tap, mut line) = reference(MONO_16K).unwrap();
    tap.push(&[0.25; CHUNK], ms(0));
    // Stamped 4 ms late, as a late wakeup stamps it: it follows on at 10 ms.
    tap.push(&[0.5; CHUNK], ms(14));
    assert_eq!(read(&mut line, 160), [0.5; CHUNK], "runs on");
    // 6 ms late is past the tolerance: the line takes the stamp.
    tap.push(&[0.75; CHUNK], ms(26));
    assert_eq!(read(&mut line, 416), [0.75; CHUNK], "moved to its stamp");
    assert_eq!(read(&mut line, 320)[..96], [0.0; 96], "and the gap is silence");
}

#[test]
fn a_tap_allocates_nothing() {
    let format = StreamFormat { sample_rate_hz: 48_000, channels: 2 };
    let (mut tap, _line) = reference(format).unwrap();
    let buffer = vec![0.1_f32; 960];
    let counted = allocation_counter::measure(|| {
        for n in 0..1_000_u64 {
            tap.push(&buffer, ms(n * 10));
        }
    });
    assert_eq!(counted, AllocationInfo::default(), "no allocation, reallocation or free");
}

#[test]
fn a_running_loopback_is_the_reference_and_her_pcm_once_it_stops() {
    let her = sized(eileen(), 2 * RATE);
    let mic = heard(&her, &[]);
    let out = run(&her, &mic, Some(&her));
    assert_eq!(ran_against(&out), [Reference::Loopback], "the loopback, which carries her");

    let (mut tap, own) = reference(MONO_16K).unwrap();
    let mut echo = Echo::new(own);
    let (_loopback_tap, line) = reference(MONO_16K).unwrap();
    echo.set_loopback(Some(line));
    echo.loopback_runs(false);
    tap.push(&her, ms(0));
    let first: Vec<i16> = her[..AUDIO_FRAME_SAMPLES].iter().copied().map(to_i16).collect();
    echo.push(&frame(1, 1, ms(0), &first));
    assert_eq!(echo.last_reference(), Some(Reference::OwnPcm), "a loopback that gives nothing");
}

#[test]
fn a_tap_that_falls_behind_counts_what_it_lost() {
    let (mut tap, own): (Tap, Line) = reference(MONO_16K).unwrap();
    let mut echo = Echo::new(own);
    // The microphone gives a frame, then the reader falls behind.
    echo.push(&frame(1, 1, ms(0), &[0; AUDIO_FRAME_SAMPLES]));
    for n in 0..600_u64 {
        tap.push(&[0.1; CHUNK], ms(n * 10));
    }
    assert_eq!(echo.take_counts().lost, 88, "600 pieces into a queue of 512");
    assert_eq!(echo.take_counts().lost, 0, "counted once");
}

/// A 440 Hz tone at -10 dBFS, `len` samples at 16 kHz from sample `from`.
fn tone(from: usize, len: usize) -> Vec<f32> {
    (from..from + len)
        .map(|n| {
            // The phase of a 440 Hz tone repeats every 400 samples at 16 kHz.
            let phase = f32::from(u16::try_from(n % 400).unwrap()) / 400.0;
            0.3 * (std::f32::consts::TAU * 11.0 * phase).sin()
        })
        .collect()
}

#[test]
fn while_no_frame_comes_her_reference_is_thrown_away_uncounted_and_found_after() {
    let (mut tap, own) = reference(MONO_16K).unwrap();
    let mut echo = Echo::new(own);
    echo.restart();
    // Ten seconds muted: the render callback goes on, nothing reads her line, and the component
    // looks once a second.
    for second in 0..10_usize {
        for k in 0..100_usize {
            let n = (second * 100 + k) * CHUNK;
            tap.push(&tone(n, CHUNK), ms(u64::try_from(n / 16).unwrap()));
        }
        assert_eq!(echo.take_counts().lost, 0, "second {second}: nothing lost is counted");
    }
    // Unmuted: the first frame's time is 10 s, and her reference of it is there.
    let at = 10 * RATE;
    for k in 0..4_usize {
        let n = at + k * CHUNK;
        tap.push(&tone(n, CHUNK), ms(u64::try_from(n / 16).unwrap()));
    }
    let found = read(&mut echo.own, u64::try_from(at).unwrap());
    assert_eq!(found.to_vec(), tone(at, CHUNK), "her reference of the first frame");
}

#[test]
fn a_late_loopback_is_waited_for_and_stays_the_reference() {
    let her = sized(eileen(), 10 * RATE);
    let mic = heard(&her, &[]);
    for lag in [10, 20, 30] {
        let out = run_late(&her, &mic, Some(&her), lag);
        let erle = db(Out::energy(&mic, 4, 9) / Out::energy(&out.samples, 4, 9));
        assert!(erle >= ERLE_FLOOR_DB, "{lag} ms late: ERLE {erle:.1} dB");
        assert_eq!(ran_against(&out), [Reference::Loopback], "{lag} ms late");
    }
}

#[test]
fn a_loopback_that_gives_nothing_holds_a_frame_one_frame_at_most() {
    let (_tap, own) = reference(MONO_16K).unwrap();
    let mut echo = Echo::new(own);
    let (_loopback_tap, line) = reference(MONO_16K).unwrap();
    echo.set_loopback(Some(line));
    let quiet = [100_i16; AUDIO_FRAME_SAMPLES];
    let mut out = 0_u64;
    for n in 1..=20_u64 {
        echo.push(&frame(n, 1, ms((n - 1) * 32), &quiet));
        while echo.pop().is_some() {
            out += 1;
        }
        assert!(n - out <= 2, "frame {n}: {} held", n - out);
    }
}

#[test]
fn four_seconds_of_512_frame_buffers_fit_the_queue() {
    // Core Audio's usual buffer: 512 frames of 48 kHz stereo, 10.7 ms.
    let format = StreamFormat { sample_rate_hz: 48_000, channels: 2 };
    let (mut tap, mut line) = reference(format).unwrap();
    let buffers = 4 * 48_000 / 512;
    for n in 0..buffers {
        let buffer: Vec<f32> = (0..512).flat_map(|_| [0.25, 0.25]).collect();
        tap.push(&buffer, Duration::from_nanos(n * 512 * 1_000_000_000 / 48_000));
    }
    // The reader stalled the whole 4 s and now reads.
    assert_eq!(line.take_lost(), 0, "nothing lost");
    let late = read(&mut line, 3 * 16_000 + 15_000);
    assert!(late.iter().all(|s| (s - 0.25).abs() < 0.01), "the reference near 4 s: {late:?}");
}

#[test]
fn a_loopback_without_her_voice_is_told_once_she_has_sounded_for_2_s() {
    let her = tone(0, 3 * RATE);
    // The loopback runs and gives silence, as one that follows the wrong device does, then
    // nothing at all, as one whose device keeps failing does, then her voice, as it should.
    for (loopback, runs, told_at) in [
        (Some(vec![0.0; her.len()]), true, Some(2)),
        (None, false, Some(2)),
        (Some(her.clone()), true, None),
    ] {
        let (mut tap, own) = reference(MONO_16K).unwrap();
        let mut echo = Echo::new(own);
        let (mut loopback_tap, line) = reference(MONO_16K).unwrap();
        echo.set_loopback(Some(line));
        echo.loopback_runs(runs);
        let mut first = None;
        for (n, played) in her.as_chunks::<AUDIO_FRAME_SAMPLES>().0.iter().enumerate() {
            let at = ms(u64::try_from(n).unwrap() * 32);
            tap.push(played, at);
            if let Some(loopback) = &loopback {
                let from = n * AUDIO_FRAME_SAMPLES;
                loopback_tap.push(&loopback[from..from + AUDIO_FRAME_SAMPLES], at);
            }
            let number = u64::try_from(n).unwrap() + 1;
            echo.push(&frame(number, 1, at, &[100; AUDIO_FRAME_SAMPLES]));
            if echo.take_counts().without_her {
                first = first.or(Some((at + ms(32)).as_secs()));
            }
        }
        assert_eq!(first, told_at, "the second it was told in, running: {runs}");
    }
}

/// Core Audio's usual buffer, 512 frames of 48 kHz, stamped as it is asked for: the tap keeps its
/// last samples until the next one. A microphone with little delay then gives a frame that ends
/// among them.
#[test]
fn a_frame_that_ends_in_what_the_tap_still_holds_waits_for_it() {
    let format = StreamFormat { sample_rate_hz: 48_000, channels: 1 };
    let time = |frames: u64| Duration::from_nanos(frames * 1_000_000_000 / 48_000);
    // How far into a buffer the microphone's frames end, in device frames.
    for end in [1_u64, 100, 200, 300, 400, 511] {
        let (mut tap, own) = reference(format).unwrap();
        let mut echo = Echo::new(own);
        let mut buffers = 0_u64;
        for n in 1..=100_u64 {
            let now = n * 1_536 + end;
            while buffers * 512 <= now {
                tap.push(&[0.1; 512], time(buffers * 512));
                buffers += 1;
            }
            echo.push(&frame(n, 1, time(now - 1_536), &[0; AUDIO_FRAME_SAMPLES]));
            // Past the first frames, whose reference the converter's own delay cuts into.
            let found = echo.own_chunk;
            assert!(n < 4 || found.iter().all(|s| *s > 0.05), "{end} in, frame {n}: {found:?}");
        }
        let mut out = 0_u64;
        while echo.pop().is_some() {
            out += 1;
        }
        assert!(out >= 98, "{end} in: {out} of 100 frames out");
    }
}

/// A stream of hers that gives nothing holds nothing back: neither before it starts, nor from a
/// frame after it stopped.
#[test]
fn her_stream_that_gives_nothing_holds_no_frame_back() {
    let (mut tap, own) = reference(MONO_16K).unwrap();
    let mut echo = Echo::new(own);
    let quiet = [100_i16; AUDIO_FRAME_SAMPLES];
    let mut out = 0_u64;
    for n in 1..=20_u64 {
        if n == 5 {
            tap.push(&[0.1; CHUNK], ms(128));
        }
        echo.push(&frame(n, 1, ms((n - 1) * 32), &quiet));
        while echo.pop().is_some() {
            out += 1;
        }
        let held = n - out;
        assert!(held <= u64::from(n % 5 != 0) + u64::from(n == 5), "frame {n}: {held} held");
    }
}

/// Every fifth frame ends on a chunk's end. With a loopback that is waited for, the next frame is
/// in by the time that chunk runs, and none of its flags are the next frame's.
#[test]
fn a_chunk_that_ends_with_its_frame_flags_no_other() {
    let (mut tap, own) = reference(MONO_16K).unwrap();
    let mut echo = Echo::new(own);
    let (mut loopback_tap, line) = reference(MONO_16K).unwrap();
    echo.set_loopback(Some(line));
    // She sounds for the first five frames, 160 ms, to the sample.
    tap.push(&tone(0, 5 * AUDIO_FRAME_SAMPLES), ms(0));
    tap.push(&vec![0.0; 10 * AUDIO_FRAME_SAMPLES], ms(160));
    let mut flags = Vec::new();
    for n in 1..=12_u64 {
        echo.push(&frame(n, 1, ms((n - 1) * 32), &[100; AUDIO_FRAME_SAMPLES]));
        // The loopback comes a frame late.
        loopback_tap.push(&[0.0; AUDIO_FRAME_SAMPLES], ms((n - 1) * 32));
        flags.extend(std::iter::from_fn(|| echo.pop()).map(|frame| frame.flags.playback));
    }
    let sounded = flags.iter().filter(|flag| **flag).count();
    assert_eq!((sounded, flags.first(), flags.get(4)), (5, Some(&true), Some(&true)), "{flags:?}");
}

/// `len` samples of white noise up to 1.0.
fn noise(len: usize) -> Vec<f32> {
    let mut state = 1_u64;
    (0..len)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            f32::from(i16::from_le_bytes([state.to_le_bytes()[2], state.to_le_bytes()[3]])) / 3.3e4
        })
        .collect()
}

/// A quiet room's noise, at -60 dBFS.
fn room(len: usize) -> Vec<f32> {
    noise(len).iter().map(|sample| sample * 1.7e-3).collect()
}

/// [`command`] with breath in it, 17 dB under the voice. Without any, the two synthetic voices,
/// pure harmonics through the same five vowels, are more alike than two people ever are.
fn spoken() -> Vec<f32> {
    let command = command();
    let breath = noise(command.len());
    command.iter().zip(breath).map(|(sample, breath)| sample * (1.0 + 0.25 * breath)).collect()
}

/// `her` after a second of silence.
fn after_a_second(her: Vec<f32>, len: usize) -> Vec<f32> {
    let mut all = vec![0.0; RATE];
    all.extend(her);
    sized(all, len)
}

/// With headphones the microphone hears none of her voice, and AEC3 would take the user's for it.
/// A command over her reply comes through whole from its first tenth of a second, over the first
/// words she speaks in a run too when the user was talking as she began. One that begins in her
/// first half second may be her echo for all that is known, until its wave has shown that it is
/// not: it may lose its first 0.6 s, once in a run.
#[test]
fn with_headphones_a_voice_over_her_reply_comes_through_whole() {
    let her = after_a_second(eileen(), 11 * RATE);
    let room = room(her.len());
    let quiet = run(&her, &room, None);
    // In tenths of a second; she begins at 10.
    for at in [2, 5, 9, 10, 12, 14, 16, 20, 40, 60] {
        let mut near = vec![0.0; at * RATE / 10];
        near.extend(spoken());
        let mic: Vec<f32> =
            room.iter().enumerate().map(|(n, s)| s + near.get(n).unwrap_or(&0.0)).collect();
        let out = run(&her, &mic, None);
        let known = if (10..15).contains(&at) { 6 } else { 0 };
        // The command is quiet for 0.3 s in the middle, where there is nothing to keep.
        for tenth in (known..20).map(|k| (at + k) * RATE / 10) {
            let of = |samples: &[f32]| mean_square(&samples[tenth..tenth + RATE / 10]);
            if of(&near) < 1e-5 {
                continue;
            }
            let kept = db((of(&out.samples) - of(&quiet.samples)) / of(&near));
            assert!(kept >= -4.0, "at {at} tenths, sample {tenth}: {kept:.1} dB of it kept");
        }
    }
}

/// On open speakers the first words of a run are taken out too.
#[test]
fn on_open_speakers_the_first_words_of_a_run_are_taken_out() {
    let her = after_a_second(eileen(), 5 * RATE);
    let mic: Vec<f32> =
        heard(&her, &[]).iter().zip(room(her.len())).map(|(echo, noise)| echo + noise).collect();
    let out = run(&her, &mic, None);
    for tenth in (10..40).map(|k| k * RATE / 10) {
        let of = |samples: &[f32]| mean_square(&samples[tenth..tenth + RATE / 10]);
        let (left, was) = (of(&out.samples), of(&mic));
        assert!(left < 1e-5 || db(was / left) >= ERLE_FLOOR_DB, "sample {tenth}: {left} of {was}");
    }
}
