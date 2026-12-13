//! WP2 fuzz targets (BUILD.md section 4.7). The Windows path corpus replays through the same
//! entry in `it::fuzz_corpus`. The hook and HTTP entries are stubs until their parsers land.

use eileen_platform::{path_allow_listed, path_fully_qualified};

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
