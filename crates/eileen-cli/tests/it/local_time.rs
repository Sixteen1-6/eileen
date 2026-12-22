//! The zone the core speaks in on a Mac, from the zone reader through the composition root.

use std::time::Duration;

use eileen_cli::wiring;
use eileen_contracts::ids::{Date, WallTime};
use eileen_core::LocalTime;
use eileen_stdx::clock::Clock as _;
use eileen_supervisor::{ChildSpec, spawn};
use eileen_trace::{names, test_support};
use tokio::io::AsyncReadExt as _;
use tokio::time::timeout;

/// Set in the copy of a test that runs with a `TZ` of its own.
const IN_ZONE: &str = "EILEEN_TEST_IN_ZONE";

/// An hour and a quarter east of UTC, and an hour more from March to November: a rule of the
/// test's own, so no tzdata changes it and no default passes for it.
const ZONE: &str = "AAA-1:15BBB,M3.2.0,M11.1.0";

/// Whether this is the copy of the test `name` that runs with `TZ` set to `zone`. If not, starts
/// that copy, since a test may not change its own process's variables, and expects it to pass.
async fn in_zone(name: &str, zone: &str) -> bool {
    if std::env::var_os(IN_ZONE).is_some() {
        return true;
    }
    let spec = ChildSpec::new("test.local_time", std::env::current_exe().unwrap())
        .args([name, "--exact"])
        .envs([("TZ", zone), (IN_ZONE, "1")]);
    let mut child = spawn(&spec).unwrap();
    let mut said = String::new();
    let mut stdout = child.take_stdout().unwrap();
    let hang = Duration::from_secs(10);
    timeout(hang, stdout.read_to_string(&mut said)).await.expect("the copy hung").unwrap();
    let status = timeout(hang, child.wait()).await.expect("the copy did not exit").unwrap();
    assert!(status.success() && said.contains("1 passed"), "in {zone}: {said}");
    false
}

#[tokio::test]
async fn eileen_run_speaks_the_macs_own_time() {
    if in_zone("local_time::eileen_run_speaks_the_macs_own_time", ZONE).await {
        let local = wiring::core_config().local_time;
        let year = eileen_stdx::clock::system().wall().date().y;
        let on = |y, m| {
            local.offset_at(WallTime(Date { y, m, d: 1 }.days_since_epoch() * 86_400_000_000))
        };
        let read = [on(year, 1), on(year, 7), on(year, 12), on(year + 1, 7), on(year + 1, 12)];
        assert_eq!(read, [75, 135, 75, 135, 75], "this year and the next");
    }
}

#[tokio::test]
async fn a_zone_that_cannot_be_read_gives_utc_and_one_warning() {
    let name = "local_time::a_zone_that_cannot_be_read_gives_utc_and_one_warning";
    if in_zone(name, "Nowhere/City").await {
        let (config, logged) = test_support::capture(wiring::core_config);
        assert_eq!(config.local_time, LocalTime::default(), "UTC");
        let warnings = logged.events_named(names::LOCAL_TIME_UNREAD);
        assert_eq!(warnings.len(), 1, "one warning: {:?}", logged.events);
        assert_eq!(warnings[0].level, "WARN");
    }
}
