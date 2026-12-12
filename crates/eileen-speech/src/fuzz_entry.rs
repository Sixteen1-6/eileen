//! The `speech_frame` target exercises the shared frame decoder and the TOML next to an
//! external engine. It never starts a command.

use eileen_contracts::speech::{FrameReader, PCM_BODY_MAX};

use crate::engine::EngineManifest;

/// Feed the bytes from either end of a speech pipe, including the subset used over stdio.
/// Malformed data is expected. Only a broken parser invariant is a finding.
pub fn speech_frame(data: &[u8]) -> Result<(), &'static str> {
    if let Ok(text) = str::from_utf8(data)
        && let Ok(manifest) = EngineManifest::parse(text)
        && (manifest.name.trim().is_empty() || manifest.platforms.is_empty())
    {
        return Err("engine has no name or platform");
    }
    for mut reader in
        [FrameReader::for_core(), FrameReader::for_core_after_hello(), FrameReader::for_speech()]
    {
        let mut rest = data;
        while !rest.is_empty() {
            match reader.feed(rest) {
                Ok((taken, _)) => {
                    if taken == 0 || reader.needed() > PCM_BODY_MAX as usize {
                        return Err("frame reader stalled or exceeded its body bound");
                    }
                    rest = rest.get(taken..).ok_or("frame reader consumed past the input")?;
                }
                Err(error) => {
                    if reader.feed(&[]).err() != Some(error) {
                        return Err("frame reader recovered on a failed stream");
                    }
                    break;
                }
            }
        }
    }
    Ok(())
}
