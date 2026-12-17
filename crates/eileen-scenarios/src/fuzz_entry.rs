//! The `scenario_file` fuzz target and its corpus replay (`it::fuzz_corpus`) share this entry.
//! Malformed files and privacy violations are normal inputs. Only a broken invariant fails.

use eileen_contracts::record::RecordLine;
use eileen_contracts::scenario::{Expectation, Scenario};
use eileen_trace::Redactor;
use eileen_trace::privacy::{
    MAX_TEXT_BYTES, PiiKind, Problem, ScenarioFile, check_files, scan_line,
};

/// Check the same bytes as scenario TOML and replay JSON lines. Both file checks must agree
/// with the line scanner even when the file does not parse. Each scenario and replay
/// record that does parse must survive a round trip in its own format.
pub fn scenario_file(data: &[u8]) -> Result<(), &'static str> {
    reports(data).map(drop)
}

fn reports(data: &[u8]) -> Result<[Vec<Problem>; 2], &'static str> {
    // Keep the first excess byte so the size check runs, bounding the work on larger inputs.
    let bytes = data.get(..=MAX_TEXT_BYTES).unwrap_or(data);
    let redactor = Redactor::new();
    // Separate folders keep a scenario's custom `sim.inputs` from bypassing replay parsing.
    let reports = ["scenario.toml", "replay/inputs.jsonl"]
        .map(|path| check_files(&[ScenarioFile { path, bytes }], &redactor));

    let text = std::str::from_utf8(bytes).ok().filter(|s| !s.contains('\0'));
    let expected = findings(text.unwrap_or_default(), &redactor)?;
    for report in &reports {
        let binary = report.iter().any(|p| matches!(p, Problem::BinaryFile { .. }));
        if binary != text.is_none() {
            return Err("the binary file check disagrees with the input bytes");
        }
        let oversized = report.iter().any(|p| matches!(p, Problem::TooLarge { .. }));
        if oversized != text.is_some_and(|s| s.len() > MAX_TEXT_BYTES) {
            return Err("the size check disagrees with the text length");
        }
        let listed = report.iter().filter_map(|p| {
            if let Problem::Pii { line, kind, .. } = p { Some((*line, *kind)) } else { None }
        });
        if !listed.eq(expected.iter().copied()) {
            return Err("the file check and line scan disagree on personal data");
        }
    }
    if let Some(text) = text {
        round_trips(text, toml::to_string, serde_json::to_string)?;
    }
    Ok(reports)
}

/// The writers are arguments so tests can check that a lossy writer fails the target.
fn round_trips(
    text: &str,
    write_scenario: impl FnOnce(&Scenario) -> Result<String, toml::ser::Error>,
    write_record: impl Fn(&RecordLine) -> Result<String, serde_json::Error>,
) -> Result<(), &'static str> {
    if let Ok(scenario) = toml::from_str::<Scenario>(text) {
        let written = write_scenario(&scenario).map_err(|_| "a parsed scenario did not write")?;
        let again =
            toml::from_str::<Scenario>(&written).map_err(|_| "a written scenario did not parse")?;
        if !same_scenario(scenario, again) {
            return Err("the scenario changed through a TOML round trip");
        }
    }
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        let Ok(record) = parse_record(line) else { continue };
        let written = write_record(&record).map_err(|_| "a parsed replay record did not write")?;
        let again = parse_record(&written).map_err(|_| "a written replay record did not parse")?;
        if again != record {
            return Err("a replay record changed through a JSON round trip");
        }
    }
    Ok(())
}

/// TOML accepts NaN, which never compares equal to itself. Mask only pairs of
/// NaNs in corresponding fields before comparing the complete typed values.
fn same_scenario(mut before: Scenario, mut after: Scenario) -> bool {
    fn floats(scenario: &mut Scenario) -> impl Iterator<Item = &mut f64> {
        let factors = scenario.timing.values_mut().map(|budget| &mut budget.ci_factor);
        let positions = scenario.expect.iter_mut().filter_map(|expectation| {
            if let Expectation::MediaPosition { seconds, tolerance_s } = expectation {
                Some([seconds, tolerance_s])
            } else {
                None
            }
        });
        factors.chain(positions.flatten())
    }

    for (left, right) in floats(&mut before).zip(floats(&mut after)) {
        if left.is_nan() && right.is_nan() {
            *left = 0.0;
            *right = 0.0;
        }
    }
    before == after
}

/// The privacy check decodes a JSON value before checking its type.
fn parse_record(line: &str) -> serde_json::Result<RecordLine> {
    serde_json::from_value(serde_json::from_str(line)?)
}

/// A file reports each kind once per line, even when the scanner found several matches.
fn findings(text: &str, redactor: &Redactor) -> Result<Vec<(usize, PiiKind)>, &'static str> {
    let mut found = Vec::new();
    for (index, line) in text.lines().enumerate() {
        for hit in scan_line(line, redactor) {
            if hit.start >= hit.end || hit.end > line.len() {
                return Err("the line scan reported an empty or out-of-bounds byte range");
            }
            found.push((index + 1, hit.kind));
        }
    }
    found.sort_unstable();
    found.dedup();
    Ok(found)
}

#[cfg(test)]
mod tests {
    use eileen_trace::privacy::{MAX_TEXT_BYTES, Problem};

    use super::{reports, round_trips, scenario_file};

    const SCENARIO: &str =
        include_str!("../../../fuzz/corpus/scenario_file/resolve-goto-timecode.toml");
    const INPUTS: &str = include_str!("../../../fuzz/corpus/scenario_file/inputs.jsonl");

    #[test]
    fn scenario_round_trip_detects_a_dropped_replay() {
        let result = round_trips(
            SCENARIO,
            |scenario| {
                let mut changed = scenario.clone();
                changed.sim = None;
                toml::to_string(&changed)
            },
            serde_json::to_string,
        );
        assert_eq!(result, Err("the scenario changed through a TOML round trip"), "lost sim");
    }

    #[test]
    fn replay_round_trip_detects_a_changed_record_after_a_bad_line() {
        let (first, second) = INPUTS.split_once('\n').unwrap();
        let mixed = format!("{first}\n{{}}\n\n{second}");
        assert_eq!(scenario_file(mixed.as_bytes()), Ok(()), "a malformed line is normal");
        let result = round_trips(&mixed, toml::to_string, |_| Ok(first.to_owned()));
        assert_eq!(
            result,
            Err("a replay record changed through a JSON round trip"),
            "lost second record"
        );
    }

    #[test]
    fn toml_nan_survives_a_scenario_round_trip() {
        let text = include_str!("../../../fuzz/regressions/scenario_file/nan.toml");
        assert_eq!(scenario_file(text.as_bytes()), Ok(()), "matching NaNs are unchanged");
        let changed = round_trips(
            text,
            |_| Ok(text.replace("seconds = nan", "seconds = 0.0")),
            serde_json::to_string,
        );
        assert_eq!(
            changed,
            Err("the scenario changed through a TOML round trip"),
            "only one side held NaN"
        );
    }

    #[test]
    fn scenario_seeds_reach_the_personal_field_check() {
        let [clean, _] = reports(SCENARIO.as_bytes()).unwrap();
        assert!(clean.is_empty(), "the contracts example passes: {clean:?}");
        let [personal, _] =
            reports(include_bytes!("../../../fuzz/corpus/scenario_file/personal.toml")).unwrap();
        assert_eq!(
            personal,
            [Problem::NotPlaceholder {
                path: "scenario.toml".to_owned(),
                line: None,
                pointer: "/steps/0/hud/input/set_setting/value".to_owned(),
            }],
            "the HUD step sets a name"
        );
    }

    #[test]
    fn replay_checks_personal_fields_on_each_line() {
        let [_, replay] = reports(INPUTS.as_bytes()).unwrap();
        assert_eq!(
            replay,
            [Problem::NotPlaceholder {
                path: "replay/inputs.jsonl".to_owned(),
                line: Some(2),
                pointer: "/input/input/user/typed/text".to_owned(),
            }],
            "only the second line contains text besides a placeholder"
        );
    }

    #[test]
    fn the_target_stops_one_byte_past_the_text_cap() {
        let mut data = vec![b' '; MAX_TEXT_BYTES + 1];
        // Reading this byte would classify both files as binary instead of oversized text.
        data.push(0xff);
        for problems in reports(&data).unwrap() {
            assert!(
                problems.iter().any(|p| matches!(
                    p, Problem::TooLarge { bytes, .. } if *bytes == MAX_TEXT_BYTES + 1
                )),
                "the over-limit byte reached the size check: {problems:?}"
            );
        }
    }
}
