//! Runtime fuzz targets (BUILD.md section 4.7). A rejected input is ordinary. Only a broken
//! invariant returns an error, both here and when the corpus replays as a test.

use eileen_contracts::ids::IncidentId;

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
    let id = IncidentId::from_parts(0, 0);
    if let Ok(trigger) = incident::manifest_trigger(id, data)
        && !trigger.bytes().all(|b| b.is_ascii_lowercase() || matches!(b, b'_' | b'-'))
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
