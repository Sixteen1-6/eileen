use std::cell::Cell;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use eileen_contracts::ids::WallTime;
use eileen_platform::PlatformError;
use eileen_stdx::clock::Clock as _;
use eileen_supervisor::{ChildSpec, spawn};
use tokio::io::AsyncReadExt as _;
use tokio::time::timeout;

use super::{
    DAY, DEADLINE, MICROS, ZoneOffsets, local_offsets, minutes, offsets, read, start_of, zone_file,
};

/// A zone's name in tzdata, the year read, the offset as it starts and the changes as (Unix
/// time, minutes).
type Case = (&'static str, u16, i32, &'static [(i64, i32)]);

/// Years already past, which no later tzdata changes, as tzdata 2026f has them.
const HISTORY: &[Case] = &[
    (
        "America/New_York",
        2024,
        -300,
        &[
            (1_710_054_000, -240),
            (1_730_613_600, -300),
            (1_741_503_600, -240),
            (1_762_063_200, -300),
        ],
    ),
    // South of the equator, daylight time is in force as the year starts.
    (
        "America/Santiago",
        2024,
        -180,
        &[
            (1_712_458_800, -240),
            (1_725_768_000, -180),
            (1_743_908_400, -240),
            (1_757_217_600, -180),
        ],
    ),
    // Morocco leaves +01:00 for the weeks of Ramadan.
    (
        "Africa/Casablanca",
        2024,
        60,
        &[(1_710_036_000, 0), (1_713_060_000, 60), (1_740_276_000, 0), (1_743_904_800, 60)],
    ),
    // A change of half an hour.
    (
        "Australia/Lord_Howe",
        2024,
        660,
        &[(1_712_415_600, 630), (1_728_142_200, 660), (1_743_865_200, 630), (1_759_591_800, 660)],
    ),
    // Offsets that end in 45 minutes, with changes and without.
    (
        "Pacific/Chatham",
        2024,
        825,
        &[(1_712_412_000, 765), (1_727_532_000, 825), (1_743_861_600, 765), (1_758_981_600, 825)],
    ),
    ("Asia/Kathmandu", 2024, 345, &[]),
    ("Asia/Kolkata", 2024, 330, &[]),
    ("UTC", 2024, 0, &[]),
    // A week of daylight time, the shortest a zone has kept an offset since 1970.
    (
        "America/Recife",
        2000,
        -120,
        &[(951_616_800, -180), (970_974_000, -120), (971_575_200, -180), (1_003_028_400, -120)],
    ),
    // Samoa crossed the date line: a whole day's change, and five in two years.
    (
        "Pacific/Apia",
        2011,
        -600,
        &[
            (1_301_752_800, -660),
            (1_316_872_800, -600),
            (1_325_239_200, 840),
            (1_333_202_400, 780),
            (1_348_927_200, 840),
        ],
    ),
];

/// Values of `TZ` that name no zone file: a misspelt name, one of no zone and a folder of zones.
/// libSystem answers UTC for each and says nothing.
const NO_ZONE: &[&str] = &["America/NewYork", "IST", "America"];

/// The place in [`HISTORY`], or past its end in [`NO_ZONE`], a copy of the test binary checks.
const CASE: &str = "EILEEN_TEST_ZONE";

fn zone(initial_min: i32, changes: &[(i64, i32)]) -> ZoneOffsets {
    let changes = changes.iter().map(|&(at, offset)| (WallTime(at * MICROS), offset)).collect();
    ZoneOffsets { initial_min, changes }
}

/// [`offsets`] over an offset that changes as `changes` says.
fn found(from: i64, until: i64, initial_min: i32, changes: &[(i64, i32)]) -> ZoneOffsets {
    let source = zone(initial_min, changes);
    offsets(from, until, |at| Ok(offset_at(&source, WallTime(at * MICROS)))).unwrap()
}

/// The offset in force at `at`, as `eileen-core`'s `LocalTime::offset_at` reads the pairs.
fn offset_at(zone: &ZoneOffsets, at: WallTime) -> i32 {
    let in_force = zone.changes.iter().take_while(|(from, _)| *from <= at).last();
    in_force.map_or(zone.initial_min, |&(_, offset)| offset)
}

/// Runs `program` with `vars` set to its end, expects it to succeed and returns its output.
async fn output(program: impl AsRef<Path>, args: &[&str], vars: &[(&str, &str)]) -> String {
    let spec = ChildSpec::new("test.zone", program.as_ref())
        .args(args.iter().copied())
        .envs(vars.iter().map(|&(name, value)| (OsString::from(name), OsString::from(value))));
    let mut child = spawn(&spec).unwrap();
    let mut said = String::new();
    let mut stdout = child.take_stdout().unwrap();
    let hang = Duration::from_secs(10);
    timeout(hang, stdout.read_to_string(&mut said)).await.expect("it hung").unwrap();
    let status = timeout(hang, child.wait()).await.expect("it did not exit").unwrap();
    assert!(status.success(), "{vars:?}: {said}");
    said
}

/// The test starts itself again for each zone with `TZ` set, since a test may not change its own
/// process's; each copy checks its zone.
#[tokio::test]
async fn each_zone_reads_as_its_history_was() {
    if let Some(case) = std::env::var_os(CASE) {
        let case = case.to_str().unwrap().parse::<usize>().unwrap();
        let Some(&(name, year, initial_min, changes)) = HISTORY.get(case) else {
            let answer = local_offsets(2026);
            assert!(matches!(answer, Err(PlatformError::Io { .. })), "no zone: {answer:?}");
            return;
        };
        assert_eq!(local_offsets(year), Ok(zone(initial_min, changes)), "{name} from {year}");
        return;
    }
    let program = std::env::current_exe().unwrap();
    let args = ["zone::tests::each_zone_reads_as_its_history_was", "--exact"];
    let names = HISTORY.iter().map(|(name, ..)| name).chain(NO_ZONE);
    for (case, name) in names.enumerate() {
        let said = output(&program, &args, &[("TZ", name), (CASE, &case.to_string())]).await;
        assert!(said.contains("1 passed"), "{name} was checked: {said}");
    }
}

#[tokio::test]
async fn this_mac_agrees_with_date_now() {
    let now = eileen_stdx::clock::system().wall();
    let zone = local_offsets(now.date().y).unwrap();
    // `date` writes the offset at an instant as +hhmm.
    let said = output("/bin/date", &["-r", &(now.0 / MICROS).to_string(), "+%z"], &[]).await;
    let hhmm: i32 = said.trim().parse().unwrap();
    assert_eq!(offset_at(&zone, now), hhmm / 100 * 60 + hhmm % 100, "date said {said}");
}

#[test]
fn a_change_at_the_years_start_is_its_first_and_one_at_the_end_is_the_next_years() {
    let (from, until) = (start_of(2026).unwrap(), start_of(2028).unwrap());
    let changes = [(from, 60), (until - 1, 120), (until, 180)];
    assert_eq!(found(from, until, 0, &changes), zone(0, &changes[..2]), "at both ends");
    let before = [(from - 1, 60), (from + 1, 0)];
    assert_eq!(found(from, until, 0, &before), zone(60, &before[1..]), "a second before the year");
}

#[test]
fn each_change_is_found_to_the_second_wherever_it_falls_in_the_day() {
    let from = start_of(2026).unwrap();
    for second in (0..DAY).step_by(997).chain([1, DAY - 2, DAY - 1]) {
        // The second change within a day of the first, to a third offset.
        let changes = [(from + 90 * DAY + second, 630), (from + 90 * DAY + second + 3_600, 645)];
        assert_eq!(found(from, from + 730 * DAY, 660, &changes), zone(660, &changes), "{second} s");
    }
}

#[test]
fn a_start_asks_under_a_thousand_times() {
    let asked = Cell::new(0);
    let (from, until) = (start_of(2024).unwrap(), start_of(2026).unwrap());
    let new_york = zone(HISTORY[0].2, HISTORY[0].3);
    let answer = offsets(from, until, |at| {
        asked.set(asked.get() + 1);
        Ok(offset_at(&new_york, WallTime(at * MICROS)))
    });
    assert_eq!(answer, Ok(new_york), "the zone");
    assert!(asked.get() < 1_000, "{} calls", asked.get());
}

#[test]
fn what_cannot_be_read_is_an_error() {
    let refused = Err(PlatformError::Unavailable { what: "the offset" });
    assert_eq!(
        offsets(0, DAY, |_| Err(PlatformError::Unavailable { what: "the offset" })),
        refused
    );
    let missing = read(Some("/etc/no-such-zone".into()), 2026, DEADLINE, |_| Ok(0));
    assert!(matches!(missing, Err(PlatformError::Io { .. })), "no zone file: {missing:?}");
    for year in [0, 9_998, u16::MAX] {
        let answer = local_offsets(year);
        assert!(matches!(answer, Err(PlatformError::Invalid { .. })), "{year}: {answer:?}");
    }
    assert!(local_offsets(9_997).is_ok(), "the last year with two years after it");
}

#[test]
fn the_file_checked_is_the_one_libsystem_reads() {
    let named = |name| Some(PathBuf::from("/var/db/timezone/zoneinfo").join(name));
    let cases = [
        (None, Some("/etc/localtime".into())),
        (Some("Asia/Tokyo"), named("Asia/Tokyo")),
        (Some(":Etc/GMT+5"), named("Etc/GMT+5")),
        (Some("/etc/localtime"), Some("/etc/localtime".into())),
        // UTC, and rules that need no file.
        (Some(""), None),
        (Some("EST5EDT"), None),
        (Some("<+0530>-5:30"), None),
    ];
    for (tz, file) in cases {
        assert_eq!(zone_file(tz), file, "TZ is {tz:?}");
    }
}

#[test]
fn a_zone_that_never_comes_is_given_up_at_the_deadline() {
    let (_held, released) = mpsc::sync_channel::<()>(0);
    let silent = move |_| {
        let _ended = released.recv();
        Ok(0)
    };
    let late = Err(PlatformError::DeadlineExceeded { call: "localtime_r" });
    assert_eq!(read(None, 2026, Duration::from_millis(20), silent), late);
}

#[test]
fn an_offset_with_seconds_is_rounded_to_the_nearest_minute() {
    // New York until 1883 and Amsterdam until 1937, then whole minutes.
    let cases = [(-17_762, -296), (1_172, 20), (20_700, 345), (-16_200, -270), (0, 0)];
    for (seconds, expected) in cases {
        assert_eq!(minutes(seconds), Ok(expected), "{seconds} s");
    }
}
