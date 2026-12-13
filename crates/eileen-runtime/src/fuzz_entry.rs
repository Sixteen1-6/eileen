//! The entry points of the fuzz targets this crate owns (BUILD.md section 4.7): `incident_bundle`
//! (the incident reader's directory names, manifests and diagnostic lanes), `windows_path` (the
//! two path rules every probe applies), `worker_hook_payload` (hook bodies) and `http_request`
//! (the loopback HTTP parser, which fails closed). The last two are stubs until WP2 builds the
//! parsers. A rejected input is ordinary: an entry returns `Err` only for a broken invariant,
//! naming it, and its seed corpus replays as a test in `it::fuzz_corpus`.

use eileen_contracts::ids::IncidentId;
use eileen_platform::{path_allow_listed, path_fully_qualified};

use crate::cli::incident;

/// Try the bytes as a directory name, a manifest and a diagnostic lane independently.
/// A malformed name must never let a path separator or terminal control into the report.
pub fn incident_bundle(data: &[u8]) -> Result<(), &'static str> {
    if let Ok(name) = str::from_utf8(data)
        && let Some(id) = incident::bundle_id(name)
    {
        let stamp = name.strip_suffix(&format!("Z_{id}")).ok_or("incident ID changed")?;
        if stamp.len() != "YYYY-MM-DDThh-mm-ss".len()
            || !stamp.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'-' | b'T'))
        {
            return Err("unsafe incident name");
        }
    }
    // The seeds' manifests carry this ID, so the fuzzer reaches the trigger check.
    let id = IncidentId::from_parts(0, 0);
    if let Ok(Some(trigger)) = incident::manifest_trigger(id, data)
        && !trigger.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
    {
        return Err("unsafe incident trigger");
    }
    if let Ok(report) = incident::summary(data, incident::MAX_BYTES)
        && (report.lines().count() > 20
            || !report.bytes().all(|b| b.is_ascii_graphic() || matches!(b, b' ' | b'\n')))
    {
        return Err("incident summary exceeds one screen or contains unsafe text");
    }
    Ok(())
}

/// Both checks see the same worker path, including any embedded NUL. A refusal is normal.
/// Only the test and the fuzz target turn a broken invariant into a failure.
pub fn windows_path(data: &[u8]) -> Result<(), &'static str> {
    let path = String::from_utf8_lossy(data);
    let qualified = path_fully_qualified(&path).is_ok();
    let allowed = path_allow_listed(&path).is_ok();
    if (qualified || allowed) && path.contains('\0') {
        return Err("a path check accepted an embedded NUL");
    }
    if allowed && !qualified {
        return Err("an allowed path was not fully qualified");
    }
    // Under either exact prefix a slash is just another character. Substituting a letter
    // for it must never create or remove a separator between a UNC host and share.
    if (path.starts_with(r"\\?\") || path.starts_with(r"\??\"))
        && path.contains('/')
        && path_fully_qualified(&path.replace('/', "x")).is_ok() != qualified
    {
        return Err("a slash changed the components of a verbatim path");
    }
    if allowed && !drive_or_volume(&path) {
        return Err("the allow-list passed a path without a drive or volume root");
    }
    if allowed && path.starts_with(r"\\.\") && path.split(['\\', '/']).any(|part| part == "..") {
        return Err("a device path could climb past its drive");
    }
    Ok(())
}

/// Check the whole root component independently of the probe's byte offsets.
fn drive_or_volume(path: &str) -> bool {
    let rest = [r"\\?\", r"\??\", r"\\.\"]
        .into_iter()
        .find_map(|prefix| path.strip_prefix(prefix))
        .unwrap_or(path);
    let Some((root, _)) = rest.split_once('\\') else { return false };
    if matches!(root.as_bytes(), [letter, b':'] if letter.is_ascii_alphabetic()) {
        return true;
    }
    let Some((name, guid)) = root.split_once('{') else { return false };
    let Some(guid) = guid.strip_suffix('}') else { return false };
    path.starts_with(r"\\?\")
        && name.eq_ignore_ascii_case("volume")
        && guid.split('-').map(str::len).eq([8, 4, 4, 4, 12])
        && guid.bytes().all(|byte| byte == b'-' || byte.is_ascii_hexdigit())
}

/// One hook body from a worker. The stub accepts every input.
#[expect(
    clippy::missing_const_for_fn,
    clippy::unnecessary_wraps,
    reason = "a stub until WP2's hook endpoint, whose checks can fail"
)]
pub fn worker_hook_payload(_data: &[u8]) -> Result<(), &'static str> {
    Ok(())
}

/// One request to the loopback endpoint. The stub accepts every input.
#[expect(
    clippy::missing_const_for_fn,
    clippy::unnecessary_wraps,
    reason = "a stub until WP2's HTTP parser, whose checks can fail"
)]
pub fn http_request(_data: &[u8]) -> Result<(), &'static str> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use eileen_contracts::ids::IncidentId;

    use super::incident_bundle;
    use crate::cli::CliError;
    use crate::cli::incident::{MAX_BYTES, bundle_id, manifest_trigger, summary};

    fn corpus() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/corpus/incident_bundle")
    }

    fn seed(name: &str) -> Vec<u8> {
        std::fs::read(corpus().join(name)).unwrap()
    }

    // A rejected input is an ordinary fuzz case, so check that each seed still reaches the
    // branch it was written for.
    #[test]
    fn each_seed_reaches_the_parser_it_was_written_for() {
        let name = |file| String::from_utf8(seed(file)).unwrap();
        assert!(bundle_id(&name("leap-day")).is_some());
        for malformed in ["bad-date", "bad-time", "control-suffix"] {
            assert_eq!(bundle_id(&name(malformed)), None, "{malformed}");
        }

        let id = IncidentId::from_parts(0, 0);
        let trigger = |file| manifest_trigger(id, seed(file).as_slice());
        assert_eq!(trigger("manifest.toml"), Ok(Some("crash".to_owned())));
        assert_eq!(trigger("manifest-unknown-trigger"), Ok(None));
        assert_eq!(trigger("manifest-other-id"), Err(CliError::InvalidManifest));

        let report = summary(seed("ring-dump").as_slice(), MAX_BYTES).unwrap();
        for field in ["Turns 2", "Errors 1", "Restarts 1", "Stalls 1 (longest 730 ms)"] {
            assert!(report.contains(field), "{field} missing from {report}");
        }
        for route in ["replay", "worker"] {
            let row = report.lines().find(|line| line.contains(route)).unwrap();
            assert_eq!(row.matches(route).count(), 2, "route and outcome in {row}");
        }
        assert!(!report.contains("private"), "{report}");
        let report = summary(seed("truncated-event").as_slice(), MAX_BYTES).unwrap();
        assert!(report.contains("Errors 1") && report.contains("Skipped 1 unreadable line."));
    }

    // A capture cut short by a crash or a full disk ends at an arbitrary byte.
    #[test]
    fn every_seed_can_end_at_any_byte() {
        for entry in std::fs::read_dir(corpus()).unwrap() {
            let path = entry.unwrap().path();
            let bytes = std::fs::read(&path).unwrap();
            for end in 0..=bytes.len() {
                if let Err(broken) = incident_bundle(&bytes[..end]) {
                    panic!("{} cut at {end}: {broken}", path.display());
                }
            }
        }
    }
}
