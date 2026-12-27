//! What the fuzz target `npm_lock` checks of npm's errors: that the reason Eileen reads from them
//! is one that npm gave, in whatever pieces it came.

use crate::install::failure::InstallFailure;
use crate::install::said::Said;

/// Checks what was made of `data`, written to stderr by an npm that failed and by one that did not.
pub(super) fn holds(data: &[u8]) -> Result<(), &'static str> {
    let ended = |data: &[u8], code, size: usize| {
        let mut said = Said::default();
        data.chunks(size.max(1)).for_each(|piece| said.hear(piece));
        said.ended(code)
    };
    let failed = ended(data, Some(1), data.len());
    let ended_well = ended(data, Some(0), data.len());
    let size = data.len() % 61 + 1;
    let in_pieces = (ended(data, Some(1), size), ended(data, Some(0), size));
    if in_pieces != (failed.clone(), ended_well.clone()) {
        return Err("the same words of npm's give another reason when they come in pieces");
    }
    let lines = || data.split(|byte| *byte == b'\n');
    let starts = |starts: [&'static str; 2]| {
        lines().filter(move |line| starts.iter().any(|start| line.starts_with(start.as_bytes())))
    };
    let error: Vec<&[u8]> = starts(["npm error ", "npm ERR! "]).take(2).collect();
    if !error.is_empty() && ended(&error.join(&b'\n'), Some(1), data.len()) != failed {
        return Err("more than the first two lines of npm's error decide what went wrong");
    }
    // Only a first line with a code can say more than that npm failed.
    let code = starts(["npm error code ", "npm ERR! code "]).next();
    let coded = code.is_some() && code == error.first().copied();
    let spoke = lines().any(|line| line.starts_with(b"npm "));
    let plain = if spoke { InstallFailure::Other } else { InstallFailure::NoNpm };
    if failed.is_ok() || !coded && failed != Err(plain) {
        return Err("a failed npm has no reason, or one that npm did not give");
    }
    let warned = starts(["npm warn tar TAR_ENTRY_ERROR ", "npm WARN tar TAR_ENTRY_ERROR "]).next();
    if ended_well != Ok(warned.is_some()) {
        return Err("a warning of npm's was missed, or read where there is none");
    }
    Ok(())
}
