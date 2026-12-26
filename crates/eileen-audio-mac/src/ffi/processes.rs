//! The processes that use audio, and which of them capture or play now. Since macOS 14.2 Core Audio
//! keeps an object for each, beside the ones for its devices, and reading them asks for no
//! permission.

use super::code;
use super::hal::{Address, Plain, SYSTEM, global, read, read_list};
use super::objc::Text;
use crate::{AudioProcess, CoreAudioError, Status};

// CoreAudio/AudioHardware.h.
const LIST: Address = global(*b"prs#");
const PID: Address = global(*b"ppid");
const BUNDLE: Address = global(*b"pbid");
const RUNS_INPUT: Address = global(*b"piri");
const RUNS_OUTPUT: Address = global(*b"piro");

/// `kAudioHardwareBadObjectError`: the process ended since the list was read.
const GONE: Status = Status(code(*b"!obj").cast_signed());

/// The most processes read. A Mac in use has a few dozen that use audio.
const MAX_PROCESSES: usize = 4_096;

impl Plain for Text {}

/// Every process that captures or plays now, Eileen's own too. One that ends meanwhile is left
/// out.
pub(crate) fn processes() -> Result<Vec<AudioProcess>, CoreAudioError> {
    let mut running = Vec::new();
    for object in objects()? {
        match process(object) {
            Ok(process) => running.extend(process),
            Err(CoreAudioError::Refused { status: GONE, .. }) => {}
            Err(error) => return Err(error),
        }
    }
    Ok(running)
}

/// The process behind an object, if it captures or plays.
fn process(object: u32) -> Result<Option<AudioProcess>, CoreAudioError> {
    let input = read::<u32>(object, RUNS_INPUT, "say whether a process captures")? != 0;
    let output = read::<u32>(object, RUNS_OUTPUT, "say whether a process plays")? != 0;
    if !input && !output {
        return Ok(None);
    }
    let (pid, bundle) = who(object)?;
    Ok(Some(AudioProcess { pid, bundle, input, output }))
}

/// A process's id, and its bundle identifier if it has one.
fn who(object: u32) -> Result<(u32, Option<String>), CoreAudioError> {
    let pid = read::<u32>(object, PID, "give a process's id")?;
    Ok((pid, read::<Text>(object, BUNDLE, "name a process")?.read()))
}

fn objects() -> Result<Vec<u32>, CoreAudioError> {
    let mut objects = vec![0_u32; MAX_PROCESSES];
    let count = read_list(SYSTEM, LIST, &mut objects, "list the processes that use audio")?;
    objects.truncate(count);
    Ok(objects)
}

#[cfg(test)]
mod tests {
    use std::process;

    use super::{objects, processes, who};
    use crate::CoreAudioError;

    /// Nothing may be playing on a CI machine, so every process that ever used audio is asked who
    /// it is.
    #[test]
    fn every_process_that_uses_audio_says_who_it_is() {
        let there = objects().unwrap();
        assert!(!there.is_empty(), "asking makes this process one of them");
        let mut found = Vec::new();
        for object in there {
            match who(object) {
                Ok((pid, _)) => found.push(pid),
                Err(CoreAudioError::Refused { status: super::GONE, .. }) => {}
                Err(error) => panic!("{object}: {error}"),
            }
        }
        assert!(found.contains(&process::id()), "{found:?}");
    }

    #[test]
    fn a_process_that_only_asks_neither_captures_nor_plays() {
        let running = processes().unwrap();
        assert!(running.iter().all(|process| process.input || process.output), "{running:?}");
        assert!(running.iter().all(|process| process.pid != process::id()), "{running:?}");
    }
}
