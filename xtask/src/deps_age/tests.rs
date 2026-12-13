use std::collections::BTreeMap;
use std::process::ExitCode;

use super::{
    COOLING_OFF_DAYS, DAY_SECONDS, Release, Sources, Update, Verdict, check, days_from_civil,
    fixed_by, matches, numbers, oldest_after, registry_versions, releases, requirements_in,
    unix_seconds, updates, verdict,
};

/// 2026-12-13T00:00:00Z.
const NOW: i64 = 1_797_120_000;

const CRATES_IO: &str = "registry+https://github.com/rust-lang/crates.io-index";

fn lock(packages: &[(&str, &str, Option<&str>)]) -> String {
    let entries: Vec<String> = packages
        .iter()
        .map(|(name, version, source)| {
            let source =
                source.map_or_else(String::new, |source| format!("source = \"{source}\"\n"));
            format!("\n[[package]]\nname = \"{name}\"\nversion = \"{version}\"\n{source}")
        })
        .collect();
    format!("version = 4\n{}", entries.concat())
}

/// crates.io's answer for a crate with these releases: version, days since it was published
/// (an hour more, so the count is whole days) and whether it is yanked.
fn crate_json(releases: &[(&str, i64, bool)]) -> String {
    let versions: Vec<String> = releases
        .iter()
        .map(|(num, days_ago, yanked)| {
            let at = NOW - days_ago * DAY_SECONDS - 3_600;
            let (y, m, d) = civil(at.div_euclid(DAY_SECONDS));
            format!(
                "{{\"num\":\"{num}\",\"created_at\":\"{y:04}-{m:02}-{d:02}T23:00:00.123456Z\",\
                 \"yanked\":{yanked}}}"
            )
        })
        .collect();
    format!("{{\"crate\":{{}},\"versions\":[{}]}}", versions.join(","))
}

/// The inverse of `days_from_civil`, for building fixtures.
fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

fn osv(id: &str, name: &str, fixed: &[&str]) -> String {
    let events: Vec<String> = std::iter::once("{\"introduced\":\"0\"}".to_owned())
        .chain(fixed.iter().map(|f| format!("{{\"fixed\":\"{f}\"}}")))
        .collect();
    format!(
        "{{\"vulns\":[{{\"id\":\"{id}\",\"affected\":[{{\"package\":{{\"name\":\"{name}\",\
         \"ecosystem\":\"crates.io\"}},\"ranges\":[{{\"type\":\"SEMVER\",\
         \"events\":[{}]}}]}}]}}]}}",
        events.join(",")
    )
}

/// Answers from fixtures; a question it has no answer for fails, so a test sees every request.
#[derive(Default)]
struct Fake {
    crates: BTreeMap<String, String>,
    advisories: BTreeMap<String, String>,
    required: BTreeMap<String, Vec<String>>,
    asked: Vec<String>,
}

impl Sources for Fake {
    fn releases(&mut self, name: &str) -> Result<String, String> {
        self.asked.push(format!("crates.io {name}"));
        self.crates.get(name).cloned().ok_or_else(|| format!("no fixture for {name}"))
    }

    fn advisories(&mut self, name: &str, version: &str) -> Result<String, String> {
        let key = format!("{name} {version}");
        self.asked.push(format!("osv {key}"));
        Ok(self.advisories.get(&key).cloned().unwrap_or_else(|| "{}".to_owned()))
    }

    fn requirements(&mut self, name: &str, version: &str) -> Result<Vec<String>, String> {
        self.asked.push(format!("metadata {name} {version}"));
        Ok(self.required.get(name).cloned().unwrap_or_default())
    }
}

fn update(name: &str, version: &str, previous: &[&str]) -> Update {
    Update {
        name: name.to_owned(),
        version: version.to_owned(),
        previous: previous.iter().map(|v| (*v).to_owned()).collect(),
    }
}

#[test]
fn only_crates_io_versions_the_lock_gains_are_updates() {
    let before = lock(&[
        ("serde", "1.0.226", Some(CRATES_IO)),
        ("windows", "0.61.0", Some(CRATES_IO)),
        ("windows", "0.62.0", Some(CRATES_IO)),
        ("gone", "1.0.0", Some(CRATES_IO)),
        ("eileen-core", "0.1.0", None),
    ]);
    let after = lock(&[
        ("serde", "1.0.228", Some("sparse+https://index.crates.io/")),
        ("windows", "0.61.0", Some(CRATES_IO)),
        ("windows", "0.62.2", Some(CRATES_IO)),
        ("fresh", "0.3.0", Some(CRATES_IO)),
        ("forked", "2.0.0", Some("git+https://example.com/forked?rev=abc#abc")),
        ("eileen-core", "0.2.0", None),
    ]);
    let found = updates(&registry_versions(&before).unwrap(), &registry_versions(&after).unwrap());
    assert_eq!(
        found,
        [
            update("fresh", "0.3.0", &[]),
            update("serde", "1.0.228", &["1.0.226"]),
            update("windows", "0.62.2", &["0.62.0"]),
        ],
        "the kept 0.61 line is not a previous version of the new 0.62 one"
    );
    assert_eq!(registry_versions("").unwrap(), BTreeMap::new(), "no lock at the base");
    assert!(registry_versions("[[package]]\nversion = \"1\"\n").is_err(), "a package without name");
    assert!(registry_versions("not toml [").is_err(), "not TOML");
}

#[test]
fn times_are_read_as_rfc_3339() {
    assert_eq!(days_from_civil(1970, 1, 1), 0);
    assert_eq!(days_from_civil(2000, 3, 1), 11_017);
    assert_eq!(unix_seconds("2026-12-13T00:00:00Z"), Some(NOW));
    assert_eq!(unix_seconds("2026-12-13T00:00:00.999999+00:00"), Some(NOW));
    assert_eq!(unix_seconds("2026-12-13T02:00:00+02:00"), Some(NOW), "an offset east");
    assert_eq!(unix_seconds("2026-12-12T19:30:00-04:30"), Some(NOW), "an offset west");
    assert_eq!(unix_seconds("2024-02-29T12:00:00Z"), Some(1_709_208_000), "a leap day");
    for bad in ["2026-13-01T00:00:00Z", "2026-12-13", "yesterday", "2026-12-13T25:00:00Z"] {
        assert_eq!(unix_seconds(bad), None, "{bad}");
    }
    for days in [-1, 0, 365, 20_000, 20_800] {
        let (y, m, d) = civil(days);
        assert_eq!(days_from_civil(y, m, d), days, "the fixture's inverse at {days}");
    }
}

#[test]
fn crates_io_and_osv_answers_are_read() {
    let read = releases(&crate_json(&[("1.0.0", 3, true), ("1.0.1", 0, false)])).unwrap();
    let at = |days: i64| NOW - days * DAY_SECONDS - 3_600;
    assert_eq!(read.get("1.0.0"), Some(&Release { published: at(3), yanked: true }));
    assert_eq!(read.get("1.0.1"), Some(&Release { published: at(0), yanked: false }));
    assert!(releases("{\"crate\":{}}").is_err(), "no versions");
    assert!(releases("{\"versions\":[{\"num\":\"1.0.0\",\"created_at\":\"soon\"}]}").is_err());
    assert_eq!(numbers("1.2.3+build.5"), Some((1, 2, 3)));
    assert_eq!(numbers("1.2.3-rc.1"), None, "a pre-release");
    assert_eq!(numbers("1.2"), None);
    let advisories = osv("RUSTSEC-2026-0001", "tokio", &["1.47.3", "1.53.3"]);
    assert_eq!(
        fixed_by(&advisories, "tokio", "1.53.3").unwrap().as_deref(),
        Some("RUSTSEC-2026-0001")
    );
    assert_eq!(fixed_by(&advisories, "tokio", "1.53.4").unwrap(), None, "a later release");
    assert_eq!(fixed_by(&advisories, "tokio-util", "1.53.3").unwrap(), None, "another crate");
    assert_eq!(fixed_by("{}", "tokio", "1.53.3").unwrap(), None, "no advisories");
    let edited = |id: &str, field: &str, value: serde_json::Value| {
        let mut record: serde_json::Value = serde_json::from_str(&osv(id, "tokio", &["1.53.3"]))
            .unwrap_or_else(|error| panic!("the fixture is JSON: {error}"));
        record["vulns"][0][field] = value;
        record.to_string()
    };
    let ghsa = edited("GHSA-aaaa-bbbb-cccc", "summary", "a GitHub record".into());
    assert_eq!(fixed_by(&ghsa, "tokio", "1.53.3").unwrap(), None, "not a RustSec advisory");
    let alias = edited("GHSA-aaaa-bbbb-cccc", "aliases", serde_json::json!(["RUSTSEC-2026-0002"]));
    assert_eq!(
        fixed_by(&alias, "tokio", "1.53.3").unwrap().as_deref(),
        Some("RUSTSEC-2026-0002"),
        "a record that names the RustSec advisory as an alias"
    );
    let withdrawn = edited("RUSTSEC-2026-0001", "withdrawn", "2026-12-01T00:00:00Z".into());
    assert_eq!(fixed_by(&withdrawn, "tokio", "1.53.3").unwrap(), None, "withdrawn");
    assert!(fixed_by("<html>", "tokio", "1.53.3").is_err(), "not JSON");
}

#[test]
fn a_version_waits_out_the_period_unless_it_is_an_advisorys_fix() {
    let mut fake = Fake::default();
    let days = COOLING_OFF_DAYS;
    let serde = [("1.0.226", 80, false), ("1.0.228", days, false), ("1.0.230", days - 1, false)];
    fake.crates.insert("serde".to_owned(), crate_json(&serde));
    let mut tokio = vec![("1.53.2", 30, false), ("1.53.3", 2, false), ("1.53.4", 1, false)];
    tokio.push(("1.54.1", 3, false));
    fake.crates.insert("tokio".to_owned(), crate_json(&tokio));
    fake.crates
        .insert("slab".to_owned(), crate_json(&[("0.4.11", 90, false), ("0.4.12", 40, true)]));
    let fixes = osv("RUSTSEC-2026-0001", "tokio", &["1.47.3", "1.53.3", "1.54.1"]);
    fake.advisories.insert("tokio 1.53.2".to_owned(), fixes);
    let mut settled = Fake { crates: fake.crates.clone(), ..Fake::default() };
    let found = verdict(&update("serde", "1.0.228", &["1.0.226"]), NOW, &mut settled);
    assert_eq!(found, Ok(Verdict::Settled { days }));
    let found = verdict(&update("slab", "0.4.12", &["0.4.11"]), NOW, &mut settled);
    assert_eq!(found, Ok(Verdict::Yanked));
    assert_eq!(
        settled.asked,
        ["crates.io serde", "crates.io slab"],
        "a settled or yanked version needs no advisory"
    );
    let mut judge = |u: Update| verdict(&u, NOW, &mut fake).unwrap();
    assert_eq!(judge(update("serde", "1.0.228", &["1.0.226"])), Verdict::Settled { days });
    let days = COOLING_OFF_DAYS - 1;
    assert_eq!(judge(update("serde", "1.0.230", &["1.0.226"])), Verdict::TooNew { days });
    assert_eq!(
        judge(update("tokio", "1.53.3", &["1.53.2"])),
        Verdict::Patch {
            days: 2,
            advisory: "RUSTSEC-2026-0001".to_owned(),
            against: "1.53.2".to_owned()
        }
    );
    assert_eq!(judge(update("tokio", "1.53.4", &["1.53.2"])), Verdict::TooNew { days: 1 });
    assert_eq!(
        judge(update("tokio", "1.54.1", &["1.53.2"])),
        Verdict::TooNew { days: 3 },
        "the 1.54 line's fix is not a step out of 1.53.2"
    );
    assert_eq!(judge(update("tokio", "1.53.3", &[])), Verdict::TooNew { days: 2 }, "new crate");
    assert!(verdict(&update("slab", "0.4.13", &[]), NOW, &mut fake).is_err(), "not on crates.io");
}

#[test]
fn a_yanked_lock_takes_the_oldest_unyanked_release_when_no_settled_one_will_do() {
    // pin-project-lite on 2026-12-12 (decision D93): every release from 0.2.7 to 0.2.18 is
    // yanked, and the lock's dependents need at least 0.2.11.
    let mut releases = vec![("0.2.6", 1_000, false), ("0.2.16", 300, true), ("0.2.17", 290, true)];
    releases.extend([("0.2.18", 24, true), ("0.2.19", 10, false), ("0.2.20", 5, false)]);
    releases.push(("0.3.0-rc.1", 12, false));
    let mut fake = Fake::default();
    fake.crates.insert("pin-project-lite".to_owned(), crate_json(&releases));
    let required = vec!["^0.2.11".to_owned(), "^0.2.13".to_owned()];
    fake.required.insert("pin-project-lite".to_owned(), required);
    let mut judge = |version: &str, previous: &str| {
        verdict(&update("pin-project-lite", version, &[previous]), NOW, &mut fake).unwrap()
    };
    let way_out = Verdict::WayOut { days: 10, yanked: "0.2.17".to_owned() };
    assert_eq!(judge("0.2.19", "0.2.17"), way_out);
    assert_eq!(judge("0.2.20", "0.2.17"), Verdict::TooNew { days: 5 }, "not the oldest after it");
    assert_eq!(judge("0.2.19", "0.2.6"), Verdict::TooNew { days: 10 }, "0.2.6 is not yanked");

    // serde on the same day: 1.0.229 yanked, 1.0.230 too new, and 1.0.228 meets every
    // requirement, so the lock moves back to it rather than forward.
    let serde = [("1.0.228", 440, false), ("1.0.229", 148, true), ("1.0.230", 5, false)];
    fake.crates.insert("serde".to_owned(), crate_json(&serde));
    fake.required.insert("serde".to_owned(), vec!["^1.0.228".to_owned(), "^1".to_owned()]);
    let found = verdict(&update("serde", "1.0.230", &["1.0.229"]), NOW, &mut fake);
    assert_eq!(found, Ok(Verdict::TooNew { days: 5 }));
    fake.required.insert("serde".to_owned(), vec!["^1.0.230".to_owned()]);
    let found = verdict(&update("serde", "1.0.230", &["1.0.229"]), NOW, &mut fake);
    let way_out = Verdict::WayOut { days: 5, yanked: "1.0.229".to_owned() };
    assert_eq!(found, Ok(way_out), "when a dependent needs 1.0.230 itself");
    fake.required.insert("serde".to_owned(), vec!["^1.0.228 || 2".to_owned()]);
    let found = verdict(&update("serde", "1.0.230", &["1.0.229"]), NOW, &mut fake);
    assert!(found.is_err(), "a requirement it cannot read: {found:?}");

    let map: BTreeMap<String, Release> = releases
        .iter()
        .map(|(n, d, y)| {
            ((*n).to_owned(), Release { published: NOW - d * DAY_SECONDS, yanked: *y })
        })
        .collect();
    assert_eq!(oldest_after(&map, "0.2.17").map(String::as_str), Some("0.2.19"));
    assert_eq!(oldest_after(&map, "0.2.20"), None, "nothing after the newest");
}

/// Versions as (major, minor, patch).
type Versions<'a> = &'a [(u64, u64, u64)];

#[test]
fn cargo_requirements_are_read_as_cargo_reads_them() {
    let cases: [(&str, Versions<'_>, Versions<'_>); 15] = [
        ("^1.2.3", &[(1, 2, 3), (1, 9, 0)], &[(1, 2, 2), (2, 0, 0)]),
        ("1.2.3", &[(1, 2, 3), (1, 3, 0)], &[(2, 0, 0)]),
        ("^0.2.3", &[(0, 2, 3), (0, 2, 9)], &[(0, 3, 0), (0, 2, 2)]),
        ("^0.0.3", &[(0, 0, 3)], &[(0, 0, 4)]),
        ("^0.2", &[(0, 2, 0), (0, 2, 9)], &[(0, 3, 0)]),
        ("^1", &[(1, 0, 0), (1, 9, 9)], &[(2, 0, 0), (0, 9, 0)]),
        ("~1.2.3", &[(1, 2, 3), (1, 2, 9)], &[(1, 3, 0)]),
        ("~1", &[(1, 5, 0)], &[(2, 0, 0)]),
        ("=0.25.17", &[(0, 25, 17)], &[(0, 25, 18), (0, 25, 16)]),
        (">=1.0, <2.0", &[(1, 0, 0), (1, 99, 0)], &[(2, 0, 0), (0, 9, 9)]),
        (">1.2", &[(1, 3, 0)], &[(1, 2, 9)]),
        ("<=1.2", &[(1, 2, 9)], &[(1, 3, 0)]),
        ("1.2.*", &[(1, 2, 0), (1, 2, 7)], &[(1, 3, 0)]),
        ("1.2.x", &[(1, 2, 0), (1, 2, 7)], &[(1, 3, 0)]),
        ("*", &[(0, 0, 1), (9, 0, 0)], &[]),
    ];
    for (requirement, inside, outside) in cases {
        for version in inside {
            assert_eq!(matches(requirement, *version), Some(true), "{requirement} {version:?}");
        }
        for version in outside {
            assert_eq!(matches(requirement, *version), Some(false), "{requirement} {version:?}");
        }
    }
    assert_eq!(matches("^one", (1, 0, 0)), None);
}

#[test]
fn requirements_come_from_the_resolved_dependents() {
    let metadata: serde_json::Value = serde_json::from_str(
        r#"{
        "packages": [
            {"id": "plite 0.2.19", "name": "pin-project-lite", "version": "0.2.19",
                "dependencies": []},
            {"id": "plite 0.1.12", "name": "pin-project-lite", "version": "0.1.12",
                "dependencies": []},
            {"id": "tokio 1.0", "name": "tokio", "dependencies": [
                {"name": "pin-project-lite", "req": "^0.2.11", "kind": null}]},
            {"id": "old 0.1", "name": "old", "dependencies": [
                {"name": "pin-project-lite", "req": "^0.1.10", "kind": null}]},
            {"id": "both 1.0", "name": "both", "dependencies": [
                {"name": "pin-project-lite", "req": "^0.1.12", "kind": null,
                    "rename": "plite01"},
                {"name": "pin-project-lite", "req": "^0.2.12", "kind": null}]},
            {"id": "futures 0.3", "name": "futures", "source": "registry+x", "dependencies": [
                {"name": "pin-project-lite", "req": "^0.2.13", "kind": null},
                {"name": "pin-project-lite", "req": "^0.2.4", "kind": "dev"}]},
            {"id": "unused 1.0", "name": "unused", "dependencies": [
                {"name": "pin-project-lite", "req": "^0.1", "kind": null}]},
            {"id": "eileen-rt 0.1", "name": "eileen-rt", "source": null, "dependencies": [
                {"name": "pin-project-lite", "req": "^0.2.15", "kind": "dev"}]}
        ],
        "resolve": {"nodes": [
            {"id": "tokio 1.0", "dependencies": ["plite 0.2.19"]},
            {"id": "old 0.1", "dependencies": ["plite 0.1.12"]},
            {"id": "both 1.0", "dependencies": ["plite 0.1.12", "plite 0.2.19"]},
            {"id": "futures 0.3", "dependencies": ["plite 0.2.19"]},
            {"id": "unused 1.0", "dependencies": []},
            {"id": "eileen-rt 0.1", "dependencies": ["plite 0.2.19"]}
        ]}
    }"#,
    )
    .unwrap();
    assert_eq!(
        requirements_in(&metadata, "pin-project-lite", "0.2.19"),
        ["^0.2.11", "^0.2.12", "^0.2.13", "^0.2.15"],
        "a workspace member's dev-dependency counts, a registry crate's does not, a dependent \
         left out of the resolve adds nothing, and neither do the requirements on 0.1.12"
    );
    assert_eq!(requirements_in(&metadata, "pin-project-lite", "0.1.12"), ["^0.1.10", "^0.1.12"]);
}

#[test]
fn the_report_names_each_version_and_fails_on_one_held_back() {
    let before =
        lock(&[("serde", "1.0.226", Some(CRATES_IO)), ("tokio", "1.53.2", Some(CRATES_IO))]);
    let after =
        lock(&[("serde", "1.0.230", Some(CRATES_IO)), ("tokio", "1.53.3", Some(CRATES_IO))]);
    let mut fake = Fake::default();
    fake.crates
        .insert("serde".to_owned(), crate_json(&[("1.0.226", 80, false), ("1.0.230", 5, false)]));
    fake.crates
        .insert("tokio".to_owned(), crate_json(&[("1.53.2", 40, false), ("1.53.3", 2, false)]));
    fake.advisories
        .insert("tokio 1.53.2".to_owned(), osv("RUSTSEC-2026-0001", "tokio", &["1.53.3"]));
    let mut out = Vec::new();
    let code = check(&before, &after, "abc1234", NOW, &mut fake, &mut out).unwrap();
    let text = String::from_utf8(out).unwrap();
    assert_eq!(code, ExitCode::from(crate::EXIT_FINDINGS), "{text}");
    assert!(text.contains("2 new crates.io versions since abc1234"), "{text}");
    assert!(text.contains("  held serde 1.0.230 (was 1.0.226): published 5 days ago"), "{text}");
    assert!(
        text.contains(
            "  ok tokio 1.53.3 (was 1.53.2): published 2 days ago, the fix \
                           RUSTSEC-2026-0001 lists for 1.53.2"
        ),
        "{text}"
    );
    assert!(text.ends_with("deps-age: 1 version held back\n"), "{text}");

    let mut out = Vec::new();
    let code = check(&before, &before, "abc1234", NOW, &mut Fake::default(), &mut out).unwrap();
    let text = String::from_utf8(out).unwrap();
    assert_eq!(code, ExitCode::SUCCESS, "{text}");
    assert_eq!(text, "deps-age: 0 new crates.io versions since abc1234\ndeps-age: passed\n");

    let mut out = Vec::new();
    let code = check(&before, &after, "abc1234", NOW, &mut Fake::default(), &mut out).unwrap();
    let text = String::from_utf8(out).unwrap();
    assert_eq!(code, ExitCode::from(crate::EXIT_ERROR), "a source that fails: {text}");
    assert!(text.contains("deps-age: serde 1.0.230: no fixture for serde"), "{text}");
}
