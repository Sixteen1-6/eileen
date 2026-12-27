//! The processes that use audio, and which of them capture or play now. Since macOS 14.2 Core Audio
//! keeps an object for each, beside the ones for its devices, and reading them asks for no
//! permission.

use std::ffi::c_void;

use super::code;
use super::hal::{Address, Plain, SYSTEM, Way, global, layout, one_way, read, read_list};
use super::objc::Text;
use crate::{AudioProcess, CoreAudioError, Status};

// CoreAudio/AudioHardware.h.
const LIST: Address = global(*b"prs#");
const PID: Address = global(*b"ppid");
const BUNDLE: Address = global(*b"pbid");
const RUNS_INPUT: Address = global(*b"piri");
const RUNS_OUTPUT: Address = global(*b"piro");
/// The devices that a process captures from and plays on.
const CAPTURES_FROM: Address = one_way(Way::In, *b"pdv#");
const PLAYS_ON: Address = one_way(Way::Out, *b"pdv#");
const TRANSPORT: Address = global(*b"tran");
/// The devices that one put together from others is made of.
const PARTS: Address = global(*b"agrp");

/// `kAudioDeviceTransportTypeVirtual`: a device that a program makes, as sound tools do to take
/// what the computer plays.
const VIRTUAL: u32 = code(*b"virt");
/// `kAudioDeviceTransportTypeAggregate` and `...AutoAggregate`: devices put together from others.
const TOGETHER: [u32; 2] = [code(*b"grup"), code(*b"fgrp")];

/// The most devices of one process, and parts of one device, that are read.
const MAX_DEVICES: usize = 32;

/// `kAudioHardwareBadObjectError`: the process ended since the list was read.
const GONE: Status = Status(code(*b"!obj").cast_signed());

/// The most processes read. A Mac in use has a few dozen that use audio.
const MAX_PROCESSES: usize = 4_096;

/// `PROC_PIDPATHINFO_MAXSIZE`: the longest path `proc_pidpath` gives.
const MAX_PATH: u32 = 4 * 1024;

impl Plain for Text {}

// libproc.h, in libSystem, which every process links.
unsafe extern "C" {
    fn proc_pidpath(pid: i32, path: *mut c_void, size: u32) -> i32;
}

/// Every process that captures or plays now, Eileen's own too. One that ends meanwhile or cannot
/// be read is left out, so that it hides no other; when none can be read, that is the answer.
pub(crate) fn processes() -> Result<Vec<AudioProcess>, CoreAudioError> {
    let (mut running, mut read, mut refused) = (Vec::new(), false, None);
    for object in objects()? {
        match process(object) {
            Ok(process) => {
                read = true;
                running.extend(process);
            }
            Err(CoreAudioError::Refused { status: GONE, .. }) => {}
            Err(error) => refused = Some(error),
        }
    }
    match refused {
        Some(error) if !read => Err(error),
        _ => Ok(running),
    }
}

/// The process behind an object, if it captures or plays.
fn process(object: u32) -> Result<Option<AudioProcess>, CoreAudioError> {
    let input = read::<u32>(object, RUNS_INPUT, "say whether a process captures")? != 0;
    let output = read::<u32>(object, RUNS_OUTPUT, "say whether a process plays")? != 0;
    let microphone = input && from_a_microphone(object);
    if !microphone && !output {
        return Ok(None);
    }
    let (pid, bundle) = who(object)?;
    Ok(Some(AudioProcess { pid, bundle, program: program(pid), microphone, output }))
}

/// Whether one of the devices that a process captures from is a microphone, as far as is known: a
/// process whose devices cannot be read may be in a call. So may one that is said to capture from a
/// device it plays on, since macOS can name that one in place of the microphone, as it did for
/// `FaceTime` after a change of microphone (developer.apple.com/forums/thread/748257).
fn from_a_microphone(object: u32) -> bool {
    let step = "say which devices a process uses";
    let (Ok(from), Ok(on)) = (some(object, CAPTURES_FROM, step), some(object, PLAYS_ON, step))
    else {
        return true;
    };
    from.is_empty() || from.into_iter().any(|device| on.contains(&device) || is_microphone(device))
}

/// Whether a device can hear a room: not one that a program made, and one put together from others
/// when one of those can.
fn is_microphone(device: u32) -> bool {
    match read::<u32>(device, TRANSPORT, "say what kind of device it is") {
        Ok(VIRTUAL) => false,
        Ok(kind) if TOGETHER.contains(&kind) => some(device, PARTS, "say what it is made of")
            .map_or(true, |parts| {
                parts.into_iter().any(|part| {
                    read::<u32>(part, TRANSPORT, "say what kind of device it is") != Ok(VIRTUAL)
                        && layout(part, Way::In).is_ok_and(|layout| layout.channels > 0)
                })
            }),
        _ => true,
    }
}

/// A short list of objects.
fn some(object: u32, address: Address, step: &'static str) -> Result<Vec<u32>, CoreAudioError> {
    let mut found = vec![0_u32; MAX_DEVICES];
    let count = read_list(object, address, &mut found, step)?;
    found.truncate(count);
    Ok(found)
}

/// The file that a process runs, or `None` when there is no such process. The kernel knows it, for
/// other users' processes too, so this looks at no file.
fn program(pid: u32) -> Option<String> {
    let mut path = vec![0_u8; usize::try_from(MAX_PATH).ok()?];
    let pid = i32::try_from(pid).ok()?;
    // SAFETY: room for as many bytes as it says.
    let length = unsafe { proc_pidpath(pid, path.as_mut_ptr().cast(), MAX_PATH) };
    path.truncate(usize::try_from(length).ok()?);
    (!path.is_empty()).then(|| String::from_utf8_lossy(&path).into_owned())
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

    use super::{CAPTURES_FROM, is_microphone, objects, processes, program, some, who};
    use crate::ffi::hal::{Way, default_device};
    use crate::{AudioProcess, CoreAudioError};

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
        let used = |process: &AudioProcess| process.microphone || process.output;
        assert!(running.iter().all(used), "{running:?}");
        assert!(running.iter().all(|process| process.pid != process::id()), "{running:?}");
    }

    #[test]
    fn the_file_of_a_process_is_known_whoever_runs_it() {
        let own = std::env::current_exe().unwrap().canonicalize().unwrap();
        assert_eq!(program(process::id()).as_deref(), own.to_str());
        // launchd, which is root's.
        assert_eq!(program(1).as_deref(), Some("/sbin/launchd"));
        assert_eq!(program(u32::MAX), None);
    }

    #[test]
    fn a_process_that_does_not_capture_captures_from_nothing() {
        let own = objects()
            .unwrap()
            .into_iter()
            .find(|object| who(*object).is_ok_and(|(pid, _)| pid == process::id()));
        assert_eq!(some(own.unwrap(), CAPTURES_FROM, "say it"), Ok(Vec::new()));
    }

    #[test]
    fn a_device_that_cannot_be_read_may_be_a_microphone() {
        assert!(is_microphone(u32::MAX));
        // A CI machine may have no audio device, or a virtual one.
        let Some(device) = default_device(Way::In).unwrap() else { return };
        let _either = is_microphone(device);
    }
}
