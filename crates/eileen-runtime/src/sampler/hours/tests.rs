//! The hourly summaries and the first minute's stand-in, reading by reading.

use eileen_buildguard::clock::RealClock;
use eileen_buildguard::samples::{HourSummary, Source, Store};
use eileen_contracts::ids::MonoTime;
use eileen_contracts::machine::UsualMemory;

use super::{Closed, Hours, Kept, UsualDue};

/// 2026-01-01T00:00:00Z in milliseconds.
const EPOCH_MS: u64 = 1_767_225_600_000;

fn kept(available_mb: u32) -> Kept {
    Kept { available_mb, headroom_mb: 6_000, paging_kb_s: 0, plan_items_mb: 0, slot_held: false }
}

/// Adds a reading `ms` after the first, which came at `EPOCH_MS`.
fn add(hours: &mut Hours, ms: u64, kept: Kept) -> Closed {
    hours.add(MonoTime(ms * 1_000_000), EPOCH_MS + ms, kept)
}

#[test]
fn an_hour_of_readings_becomes_one_summary_stamped_with_its_end() {
    let mut hours = Hours::default();
    let first = add(&mut hours, 0, kept(9_999));
    assert_eq!(first, Closed { hour: None, usual: Some(UsualDue::Start) }, "starts the grid");
    let mut closed = Vec::new();
    for i in 1..=720_u32 {
        let reading = Kept {
            available_mb: 1_000 + i,
            headroom_mb: 6_000 - i,
            paging_kb_s: i * 10,
            plan_items_mb: 300 + i % 2,
            slot_held: i <= 180,
        };
        let result = add(&mut hours, u64::from(i) * 5_000, reading);
        if result != Closed::default() {
            closed.push((i, result));
        }
    }
    let hour = HourSummary {
        at_ms: EPOCH_MS + 3_600_000,
        avail_p10_mb: 1_072,
        avail_p50_mb: 1_360,
        avail_p90_mb: 1_648,
        headroom_p10_mb: 5_351,
        paging_p75_kb_s: 5_400,
        plan_items_mb: 300,
        slot_held_pct: 25,
        samples: 720,
        src: Source::Runtime,
    };
    assert_eq!(
        closed,
        [
            (12, Closed { hour: None, usual: Some(UsualDue::FirstMinute) }),
            (720, Closed { hour: Some(hour), usual: Some(UsualDue::Hour) }),
        ],
        "the first minute ends at 60 s; the hour holds the readings from 5 s to 3,600 s, \
         by the nearest rank, without the first",
    );
}

#[test]
fn the_first_minute_gives_its_highest_available_reading() {
    let mut hours = Hours::default();
    let available = [2_100, 900, 3_400, 2_000, 1_500, 2_800, 3_100, 1_200, 2_600, 3_000, 2_200];
    for (i, mb) in (0_u64..).zip(available) {
        // The plan's items grow as the speech models load.
        let n = u32::try_from(i).unwrap();
        let reading = Kept { headroom_mb: 5_000 + n * 100, plan_items_mb: n * 100, ..kept(mb) };
        add(&mut hours, i * 5_000, reading);
    }
    assert_eq!(hours.fallback, None, "50 s in, the minute is not over");
    let last = Kept { plan_items_mb: 1_100, ..kept(1_000) };
    assert_eq!(add(&mut hours, 57_600, last).usual, Some(UsualDue::FirstMinute), "within 2.5 s");
    assert_eq!(
        hours.fallback,
        Some(UsualMemory {
            hours: 0,
            available_mb: 3_400,
            plan_items_mb: 200,
            headroom_p10_mb: 5_100,
        }),
        "the minute's highest available reading with the plan's items at that same reading (the \
         median would be 500), and the 10th percentile of the minute's headroom",
    );
    let later = add(&mut hours, 62_600, kept(8_000));
    assert_eq!(later, Closed::default(), "a later reading changes nothing");
    assert_eq!(hours.fallback.map(|usual| usual.available_mb), Some(3_400), "kept");
}

#[test]
fn a_reading_after_a_gap_is_not_of_the_first_minute() {
    let mut hours = Hours::default();
    add(&mut hours, 0, kept(2_000));
    add(&mut hours, 5_000, kept(2_500));
    assert_eq!(add(&mut hours, 70_000, kept(9_000)).usual, Some(UsualDue::FirstMinute));
    assert_eq!(
        hours.fallback.map(|usual| usual.available_mb),
        Some(2_500),
        "the minute ended unseen; the reading 70 s in is not of it",
    );
}

#[test]
fn ticks_a_moment_early_or_late_close_hours_the_store_accepts() {
    let root = std::env::temp_dir().join(format!("eileen-hours-{}-grid", std::process::id()));
    drop(std::fs::remove_dir_all(&root));
    let store = Store::at(&root);
    let mut hours = Hours::default();
    // Early, late, and after a gap that skips a whole hour.
    let ticks =
        [0, 5_000, 3_599_998, 3_605_003, 7_200_002, 7_205_000, 14_500_000, 14_505_000, 18_000_001];
    let mut ends = Vec::new();
    for ms in ticks {
        if let Some(hour) = add(&mut hours, ms, kept(2_000)).hour {
            assert!(store.append_hour(&hour, &RealClock).unwrap(), "{} refused", hour.at_ms);
            ends.push(((hour.at_ms - EPOCH_MS) / 1_000, hour.samples));
        }
    }
    assert_eq!(
        ends,
        [(3_600, 2), (7_200, 2), (10_800, 1), (18_000, 3)],
        "stamped on the hour grid; the gap closes the hour being filled at its own end, and the \
         reading after it starts the hour to 18,000 s",
    );
    drop(std::fs::remove_dir_all(&root));
}

#[test]
fn an_hour_keeps_at_most_1000_readings() {
    let mut hours = Hours::default();
    add(&mut hours, 0, kept(2_000));
    for ms in 1..=1_500 {
        add(&mut hours, ms, kept(2_000));
    }
    let hour = add(&mut hours, 3_600_000, kept(2_000)).hour.unwrap();
    assert_eq!(hour.samples, 1_000, "bounded, whatever the ticks do");
}
